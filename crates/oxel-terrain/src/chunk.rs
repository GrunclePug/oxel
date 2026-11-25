//! Per-chunk fine sampling: the global grid interpolated (Catmull-Rom),
//! small-scale detail, river channels carved along smoothed river curves,
//! road beds and verges cut and filled, normals, water, surface masks and
//! road masks.
//!
//! Every sample is a pure function of its world position, so samples on a
//! shared edge are identical in both chunks.

use oxel_core::glam::{DVec2, DVec3};
use oxel_core::{CHUNK_SIZE, River, RiverPoint, libm};

use crate::flow::{Grid, fu};
use crate::noise::{Noise, hash2, signed_unit};
use crate::road::RoadPiece;
use crate::shape::{noise_seed, segment_distance, smoothstep, stream};
use crate::{CellKind, World, generate, par};

/// Number of surface masks per sample.
pub const SURFACES: usize = 13;

/// Surface materials, in mask order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    /// Bare rock on steep ground.
    Rock = 0,
    /// Loose stone below cliffs.
    Scree = 1,
    /// Grass and low plants.
    Grass = 2,
    /// Forest floor.
    Forest = 3,
    /// Sand: beaches, lake shores, the sea floor.
    Sand = 4,
    /// Snow.
    Snow = 5,
    /// River and lake beds.
    Bed = 6,
    /// Lava rock.
    Lava = 7,
    /// Volcanic ash and cinders on a volcano's upper flanks.
    Ash = 8,
    /// Lush damp moss in wetlands and humid forests.
    Moss = 9,
    /// Wet mud and silt on marshes, riverbanks and lake margins.
    Mud = 10,
    /// Smooth cobbles and gravel on riverbeds and shingle shores.
    Gravel = 11,
    /// Stratified terracotta red-rock mesas and canyon slopes.
    Redrock = 12,
}

/// Hydrological, slope, climate and shoreline context at one world point `(x, z)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShoreInfo {
    /// Sampled ground height (bed height underwater), metres.
    pub elevation: f64,
    /// Unit ground normal.
    pub normal: [f32; 3],
    /// Water kind covering this point, if any.
    pub water: WaterKind,
    /// Water surface height (0.0 when dry).
    pub water_level: f64,
    /// Water depth above bed (`(water_level - elevation).max(0.0)`, 0.0 when dry).
    pub depth: f64,
    /// Distance to nearest ocean cell (metres).
    pub to_ocean: f64,
    /// Distance to nearest lake cell (metres).
    pub to_lake: f64,
    /// Distance to nearest dry land cell (metres; 0.0 on dry land).
    pub to_land: f64,
    /// Distance from nearest river channel centerline, if within bank reach (metres).
    pub river_dist: Option<f64>,
    /// Half-width of that river channel (metres; 0.0 if no river nearby).
    pub river_half_width: f64,
    /// Unit downstream flow direction of that river, or zero.
    pub river_flow: DVec2,
    /// Local fine slope (rise / run).
    pub slope: f64,
    /// Interpolated moisture (0..=1).
    pub moisture: f64,
    /// Interpolated temperature (°C).
    pub temperature: f64,
    /// Authored desert weight (0..=1).
    pub desert: f64,
    /// Authored badlands weight (0..=1).
    pub badlands: f64,
    /// Volcanic ash cover (0..=1).
    pub ash: f64,
    /// Lava cover (0..=1).
    pub lava: f64,
    /// Road masks `[road_surface, verge]`.
    pub road_masks: [u8; 2],
}

impl ShoreInfo {
    /// Approximate horizontal distance in metres to the nearest wet/dry shore boundary.
    pub fn nearest_shore_m(&self) -> f64 {
        match self.water {
            WaterKind::None => {
                let mut d = self.to_ocean.min(self.to_lake);
                if let Some(rd) = self.river_dist {
                    d = d.min((rd - self.river_half_width).max(0.0));
                }
                d
            }
            WaterKind::Sea | WaterKind::Lake => self.to_land,
            WaterKind::River => self
                .river_dist
                .map_or(self.to_land, |rd| (self.river_half_width - rd).max(0.0)),
        }
    }
}

/// What water, if any, lies over a sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaterKind {
    /// Dry ground.
    None = 0,
    /// The sea.
    Sea = 1,
    /// A lake.
    Lake = 2,
    /// A river channel.
    River = 3,
}

/// One 64 m chunk column of terrain samples.
///
/// Samples are row-major (`z` rows, `x` columns), `side` per row, at
/// `origin + (col, row) * spacing`, including both edges.
#[derive(Clone, Debug, PartialEq)]
pub struct Chunk {
    /// Chunk x index: the chunk spans `x` from `cx * 64` to `cx * 64 + 64`.
    pub cx: i32,
    /// Chunk z index.
    pub cz: i32,
    /// Samples per side (64 / spacing + 1).
    pub side: usize,
    /// Metres between samples.
    pub spacing: f64,
    /// Ground height of each sample (river and lake beds under water).
    pub heights: Vec<f32>,
    /// Unit ground normals.
    pub normals: Vec<[f32; 3]>,
    /// Surface weights in [`Surface`] order; each sample's weights sum to 255.
    pub masks: Vec<[u8; SURFACES]>,
    /// Road mask channels: `[road_surface, verge]`, each 0 to 255.
    pub road_masks: Vec<[u8; 2]>,
    /// Water over each sample.
    pub water: Vec<WaterKind>,
    /// Water surface height where `water` is not `None`, else 0.
    pub water_level: Vec<f32>,
}

impl Chunk {
    /// World `(x, z)` of the chunk's first sample.
    pub fn origin(&self) -> (f64, f64) {
        (
            f64::from(self.cx) * CHUNK_SIZE,
            f64::from(self.cz) * CHUNK_SIZE,
        )
    }

    /// FNV-1a hash of every field, for determinism checks.
    pub fn hash(&self) -> u64 {
        let mut h = Fnv::new();
        h.bytes(&self.cx.to_le_bytes());
        h.bytes(&self.cz.to_le_bytes());
        for v in &self.heights {
            h.bytes(&v.to_le_bytes());
        }
        for n in &self.normals {
            for v in n {
                h.bytes(&v.to_le_bytes());
            }
        }
        for m in &self.masks {
            h.bytes(m);
        }
        for rm in &self.road_masks {
            h.bytes(rm);
        }
        for (w, l) in self.water.iter().zip(&self.water_level) {
            h.bytes(&[*w as u8]);
            h.bytes(&l.to_le_bytes());
        }
        h.0
    }
}

/// 64-bit FNV-1a.
pub(crate) struct Fnv(pub u64);

impl Fnv {
    pub(crate) fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
    pub(crate) fn bytes(&mut self, b: &[u8]) {
        for &x in b {
            self.0 ^= u64::from(x);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }
}

/// A straight piece of a smoothed river curve, with surface height, width
/// and depth interpolated from `a` to `b`.
#[derive(Clone, Debug)]
struct Piece {
    a: (f64, f64),
    b: (f64, f64),
    surface: (f64, f64),
    width: (f64, f64),
    depth: (f64, f64),
    /// Furthest distance at which the piece shapes the ground.
    reach: f64,
    /// Index in the world's river courses.
    course: usize,
    /// `[min x, min z, max x, max z]` expanded by `reach`.
    bbox: [f64; 4],
}

const BLOCK_M: f64 = 256.0;

/// Data derived from the global grid when a world is built or loaded.
#[derive(Clone, Debug, Default)]
pub(crate) struct Derived {
    slope: Vec<f32>,
    /// Distance from each cell to the nearest ocean cell, metres.
    to_ocean: Vec<f32>,
    /// Distance from each cell to the nearest lake cell, metres.
    to_lake: Vec<f32>,
    /// Distance from each cell to the nearest dry land cell, metres.
    to_land: Vec<f32>,
    /// Volcanic ash cover per cell, 0 to 1.
    ash: Vec<f32>,
    /// Desert sand cover per cell, 0 to 1 (non-zero only when regions are defined).
    desert: Vec<f32>,
    /// Badlands rock/scree cover per cell, 0 to 1 (non-zero only when regions are defined).
    badlands: Vec<f32>,
    pieces: Vec<Piece>,
    rivers: Vec<(u32, River)>,
    /// Piece ids per 256 m block, ascending.
    blocks: Vec<Vec<u32>>,
    blocks_x: usize,
    blocks_z: usize,
    road_pieces: Vec<RoadPiece>,
    road_blocks: Vec<Vec<u32>>,
    detail: Option<(Noise, Noise, Noise)>,
}

/// Bank width beside a channel of width `w`.
fn bank(w: f64) -> f64 {
    4.0 + 1.5 * w
}

struct RiverHit {
    d: f64,
    half: f64,
    surface: f64,
    flow: DVec2,
}

struct Fine {
    h: f64,
    river: Option<RiverHit>,
    road_masks: [u8; 2],
}

impl World {
    fn grid(&self) -> Grid {
        Grid {
            nx: self.nx,
            nz: self.nz,
            cell: self.cell,
            half_x: self.half_x,
            half_z: self.half_z,
        }
    }

    /// Builds the derived data (slopes, river curves, road pieces, spatial index).
    pub(crate) fn derive(&mut self, threads: usize) {
        let g = self.grid();
        let h: Vec<f64> = self.height.iter().map(|&v| f64::from(v)).collect();
        let slope = generate::slope(&h, g, threads)
            .iter()
            .map(|&v| v as f32)
            .collect();
        let seed = self.recipe.seed;
        let jseed = noise_seed(seed, stream::JITTER);
        let point = |i: usize| {
            let (x, z) = g.centre(i);
            let (r, c) = (
                i64::from(crate::flow::u(i / g.nx)),
                i64::from(crate::flow::u(i % g.nx)),
            );
            (
                x + 0.3 * g.cell * signed_unit(hash2(jseed, c, r)),
                z + 0.3 * g.cell * signed_unit(hash2(jseed ^ 0x5555, c, r)),
            )
        };
        let sea = self.recipe.sea_level_m;
        let surface = |i: usize| match self.kind[i] {
            CellKind::Land => f64::from(self.height[i]),
            CellKind::Lake => f64::from(self.lakes[self.lake[i] as usize - 1].level),
            CellKind::Ocean => sea,
        };
        let is_river = |i: usize| self.kind[i] == CellKind::Land && self.river_width[i] > 0.0;
        let mut primary = vec![None; g.len()];
        for (i, &receiver) in self.receiver.iter().enumerate() {
            let r = receiver as usize;
            if r != i
                && is_river(i)
                && primary[r].is_none_or(|donor| self.river_width[i] > self.river_width[donor])
            {
                primary[r] = Some(i);
            }
        }
        let station = |i, fallback| {
            let (x, z) = point(i);
            let width = if is_river(i) {
                self.river_width[i]
            } else {
                self.river_width[fallback]
            };
            RiverPoint {
                position: DVec3::new(x, surface(i), z),
                half_width: f64::from(width) / 2.0,
            }
        };
        let depth = |half_width| 0.3 + 2.0 * half_width * self.recipe.rivers.depth_per_width;
        let mut rivers = Vec::new();
        let mut pieces = Vec::new();
        for (head, donor) in primary.iter().enumerate() {
            if donor.is_some() || !is_river(head) || self.receiver[head] as usize == head {
                continue;
            }
            let mut i = head;
            let mut points = vec![station(i, i)];
            loop {
                let r = self.receiver[i] as usize;
                if r == i {
                    break;
                }
                let at = station(r, i);
                points.push(at);
                if !is_river(r) {
                    break;
                }
                if primary[r] != Some(i) {
                    // The tributary ends inside the trunk at its downstream
                    // midpoint, which is shared by both courses.
                    let next = self.receiver[r] as usize;
                    if next != r {
                        let to = station(next, r);
                        points.push(RiverPoint {
                            position: at.position.midpoint(to.position),
                            half_width: f64::midpoint(at.half_width, to.half_width),
                        });
                    }
                    break;
                }
                i = r;
            }
            let length: f64 = points
                .windows(2)
                .map(|pair| {
                    let delta = pair[1].position - pair[0].position;
                    libm::hypot(delta.x, delta.z)
                })
                .sum();
            let drop = points[0].position.y - points[points.len() - 1].position.y;
            let speed = (0.3 + 30.0 * drop.max(0.0) / length).min(2.0);
            let river = River::new(points, speed);
            for pair in river.sections().windows(2) {
                let (a, b) = (pair[0], pair[1]);
                let width = (a.half_width * 2.0, b.half_width * 2.0);
                let reach = a.half_width.max(b.half_width) + bank(width.0.max(width.1));
                pieces.push(Piece {
                    a: (a.center.x, a.center.z),
                    b: (b.center.x, b.center.z),
                    surface: (a.center.y, b.center.y),
                    width,
                    depth: (depth(a.half_width), depth(b.half_width)),
                    reach,
                    course: rivers.len(),
                    bbox: [
                        a.center.x.min(b.center.x) - reach,
                        a.center.z.min(b.center.z) - reach,
                        a.center.x.max(b.center.x) + reach,
                        a.center.z.max(b.center.z) + reach,
                    ],
                });
            }
            rivers.push((crate::flow::u(head), river));
        }
        let blocks_x = (2.0 * self.half_x / BLOCK_M) as usize;
        let blocks_z = (2.0 * self.half_z / BLOCK_M) as usize;
        let mut blocks = vec![Vec::new(); blocks_x * blocks_z];
        let cell_x =
            |v: f64| (((v + self.half_x) / BLOCK_M).floor().max(0.0) as usize).min(blocks_x - 1);
        let cell_z =
            |v: f64| (((v + self.half_z) / BLOCK_M).floor().max(0.0) as usize).min(blocks_z - 1);
        for (id, p) in pieces.iter().enumerate() {
            for bz in cell_z(p.bbox[1])..=cell_z(p.bbox[3]) {
                for bx in cell_x(p.bbox[0])..=cell_x(p.bbox[2]) {
                    blocks[bz * blocks_x + bx].push(crate::flow::u(id));
                }
            }
        }

        let n = |s| Noise::new(noise_seed(seed, s));
        let distance_to = |kind: CellKind| {
            let is: Vec<bool> = self.kind.iter().map(|&k| k == kind).collect();
            crate::flow::distance(g, &is)
                .iter()
                // Capped, so a world without lakes interpolates finite values.
                .map(|&v| v.min(1e6) as f32)
                .collect::<Vec<f32>>()
        };
        let (desert, badlands) = if self.recipe.regions.is_empty() {
            (vec![0.0; g.len()], vec![0.0; g.len()])
        } else {
            let desert = self
                .biome
                .iter()
                .map(|&b| if b == crate::Biome::Desert { 1.0 } else { 0.0 })
                .collect();
            let badlands = self
                .biome
                .iter()
                .map(|&b| {
                    if b == crate::Biome::Badlands {
                        1.0
                    } else {
                        0.0
                    }
                })
                .collect();
            (desert, badlands)
        };
        self.derived = Derived {
            slope,
            to_ocean: distance_to(CellKind::Ocean),
            to_lake: distance_to(CellKind::Lake),
            to_land: distance_to(CellKind::Land),
            ash: generate::ash(&self.recipe, g, &self.kind),
            desert,
            badlands,
            pieces,
            rivers,
            blocks,
            blocks_x,
            blocks_z,
            road_pieces: Vec::new(),
            road_blocks: Vec::new(),
            detail: Some((n(stream::DETAIL), n(stream::ROCK), n(stream::PATCH))),
        };
        self.derive_roads();
    }

    /// Builds the road pieces and their spatial index from `self.roads`.
    pub(crate) fn derive_roads(&mut self) {
        let bx_max = self.derived.blocks_x;
        let bz_max = self.derived.blocks_z;
        let half_x = self.half_x;
        let half_z = self.half_z;
        let cell_x = |v: f64| (((v + half_x) / BLOCK_M).floor().max(0.0) as usize).min(bx_max - 1);
        let cell_z = |v: f64| (((v + half_z) / BLOCK_M).floor().max(0.0) as usize).min(bz_max - 1);
        let road_pieces = crate::road::build_road_pieces(&self.roads);
        let mut road_blocks = vec![Vec::new(); bx_max * bz_max];
        for (id, p) in road_pieces.iter().enumerate() {
            for bz in cell_z(p.bbox[1])..=cell_z(p.bbox[3]) {
                for bx in cell_x(p.bbox[0])..=cell_x(p.bbox[2]) {
                    road_blocks[bz * bx_max + bx].push(crate::flow::u(id));
                }
            }
        }
        self.derived.road_pieces = road_pieces;
        self.derived.road_blocks = road_blocks;
    }

    /// The highest surface of the river channels whose water comes within
    /// `margin` of `(x, z)`, if any.
    pub(crate) fn river_within(&self, x: f64, z: f64, margin: f64) -> Option<f64> {
        let d = &self.derived;
        let mut out: Option<f64> = None;
        for id in self.pieces_in(x - margin, z - margin, x + margin, z + margin) {
            let p = &d.pieces[id as usize];
            let (dist, t) = segment_distance((x, z), p.a, p.b);
            let w = p.width.0 + (p.width.1 - p.width.0) * t;
            if w > 0.0 && dist <= w / 2.0 + margin {
                let s = p.surface.0 + (p.surface.1 - p.surface.0) * t;
                out = Some(out.map_or(s, |o| o.max(s)));
            }
        }
        out
    }

    /// The highest water surface chunk sampling could put over `(x, z)`:
    /// the sea level if a cell around it is sea, a lake's level if one is a
    /// lake, a river's surface inside its channel. `None` where no water can be.
    pub fn water_surface_at(&self, x: f64, z: f64) -> Option<f64> {
        let (r0, c0, r1, c1, _, _) = self.corners(x, z);
        let nx = self.nx;
        let mut out = self.river_within(x, z, 0.0);
        for c in [r0 * nx + c0, r0 * nx + c1, r1 * nx + c0, r1 * nx + c1] {
            let level = match self.kind[c] {
                CellKind::Ocean => self.recipe.sea_level_m,
                CellKind::Lake => f64::from(self.lakes[self.lake[c] as usize - 1].level),
                CellKind::Land => continue,
            };
            out = Some(out.map_or(level, |o| o.max(level)));
        }
        out
    }

    /// Ids of every river piece whose reach overlaps `[x0, z0]..[x1, z1]`, ascending.
    fn pieces_in(&self, x0: f64, z0: f64, x1: f64, z1: f64) -> Vec<u32> {
        let d = &self.derived;
        let (bx_max, bz_max) = (d.blocks_x, d.blocks_z);
        if bx_max == 0 || bz_max == 0 {
            return Vec::new();
        }
        let cell_x =
            |v: f64| (((v + self.half_x) / BLOCK_M).floor().max(0.0) as usize).min(bx_max - 1);
        let cell_z =
            |v: f64| (((v + self.half_z) / BLOCK_M).floor().max(0.0) as usize).min(bz_max - 1);
        let mut ids = Vec::new();
        for bz in cell_z(z0)..=cell_z(z1) {
            for bx in cell_x(x0)..=cell_x(x1) {
                for &id in &d.blocks[bz * bx_max + bx] {
                    let b = &d.pieces[id as usize].bbox;
                    if b[0] <= x1 && b[2] >= x0 && b[1] <= z1 && b[3] >= z0 {
                        ids.push(id);
                    }
                }
            }
        }
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    /// Ids of every road piece whose reach overlaps `[x0, z0]..[x1, z1]`, ascending.
    pub(crate) fn road_pieces_in_box(&self, x0: f64, z0: f64, x1: f64, z1: f64) -> Vec<u32> {
        let d = &self.derived;
        let (bx_max, bz_max) = (d.blocks_x, d.blocks_z);
        if bx_max == 0 || bz_max == 0 {
            return Vec::new();
        }
        let cell_x =
            |v: f64| (((v + self.half_x) / BLOCK_M).floor().max(0.0) as usize).min(bx_max - 1);
        let cell_z =
            |v: f64| (((v + self.half_z) / BLOCK_M).floor().max(0.0) as usize).min(bz_max - 1);
        let mut ids = Vec::new();
        for bz in cell_z(z0)..=cell_z(z1) {
            for bx in cell_x(x0)..=cell_x(x1) {
                for &id in &d.road_blocks[bz * bx_max + bx] {
                    let b = &d.road_pieces[id as usize].bbox;
                    if b[0] <= x1 && b[2] >= x0 && b[1] <= z1 && b[3] >= z0 {
                        ids.push(id);
                    }
                }
            }
        }
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    /// The road pieces reaching into `[x0, z0]..[x1, z1]`.
    pub fn road_pieces_in(&self, x0: f64, z0: f64, x1: f64, z1: f64) -> Vec<RoadPiece> {
        self.road_pieces_in_box(x0, z0, x1, z1)
            .into_iter()
            .map(|id| self.derived.road_pieces[id as usize].clone())
            .collect()
    }

    /// Whole river courses touching the given xz rectangle, in stable id order.
    /// A course's id is the index of its upstream grid cell.
    pub fn river_courses_in(&self, min: DVec2, max: DVec2) -> Vec<(u32, River)> {
        let d = &self.derived;
        let mut ids: Vec<_> = self
            .pieces_in(min.x, min.y, max.x, max.y)
            .into_iter()
            .map(|id| d.pieces[id as usize].course)
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids.into_iter()
            .filter_map(|id| {
                let (key, river) = &d.rivers[id];
                river.touches(min, max).then(|| (*key, river.clone()))
            })
            .collect()
    }

    /// Catmull-Rom sample of the global height grid.
    fn bicubic(&self, x: f64, z: f64) -> f64 {
        let nx = self.nx;
        let gx = (x + self.half_x) / self.cell - 0.5;
        let gz = (z + self.half_z) / self.cell - 0.5;
        let (x0, z0) = (gx.floor(), gz.floor());
        let (wx, wz) = (catmull(gx - x0), catmull(gz - z0));
        let max_x = i64::from(crate::flow::u(nx - 1));
        let max_z = i64::from(crate::flow::u(self.nz - 1));
        let (ix, iz) = (x0 as i64, z0 as i64);
        let mut sum = 0.0;
        for (a, wzk) in wz.iter().enumerate() {
            let r = (iz + i64::from(crate::flow::u(a)) - 1).clamp(0, max_z) as usize;
            let mut row = 0.0;
            for (b, wxk) in wx.iter().enumerate() {
                let c = (ix + i64::from(crate::flow::u(b)) - 1).clamp(0, max_x) as usize;
                row += wxk * f64::from(self.height[r * nx + c]);
            }
            sum += wzk * row;
        }
        sum
    }

    /// Bilinear sample of a cell-centred f32 field.
    fn lerp_field(&self, v: &[f32], x: f64, z: f64) -> f64 {
        let (r0, c0, r1, c1, fx, fz) = self.corners(x, z);
        let nx = self.nx;
        let at = |r: usize, c: usize| f64::from(v[r * nx + c]);
        let a = at(r0, c0) + (at(r0, c1) - at(r0, c0)) * fx;
        let b = at(r1, c0) + (at(r1, c1) - at(r1, c0)) * fx;
        a + (b - a) * fz
    }

    /// The four cells around `(x, z)` and the blend fractions.
    fn corners(&self, x: f64, z: f64) -> (usize, usize, usize, usize, f64, f64) {
        let max_x = fu(self.nx - 1);
        let max_z = fu(self.nz - 1);
        let gx = ((x + self.half_x) / self.cell - 0.5).clamp(0.0, max_x);
        let gz = ((z + self.half_z) / self.cell - 0.5).clamp(0.0, max_z);
        let (x0, z0) = (gx.floor(), gz.floor());
        let (c0, r0) = (x0 as usize, z0 as usize);
        (
            r0,
            c0,
            (r0 + 1).min(self.nz - 1),
            (c0 + 1).min(self.nx - 1),
            gx - x0,
            gz - z0,
        )
    }

    fn fine(&self, x: f64, z: f64, cand: &[u32], road_cand: &[u32]) -> Fine {
        let d = &self.derived;
        let (soft, rough, _) = d.detail.expect("derive() ran");
        let base = self.bicubic(x, z);
        let slope_c = self.lerp_field(&d.slope, x, z);
        let mut best: Option<(f64, u32, f64)> = None;
        for &id in cand {
            let p = &d.pieces[id as usize];
            if x < p.bbox[0] || x > p.bbox[2] || z < p.bbox[1] || z > p.bbox[3] {
                continue;
            }
            let (dist, t) = segment_distance((x, z), p.a, p.b);
            if dist <= p.reach && best.is_none_or(|(bd, _, _)| dist < bd) {
                best = Some((dist, id, t));
            }
        }
        let det = &self.recipe.detail;
        let sea = self.recipe.sea_level_m;
        // Detail fades near the sea and lake shores, smoothly in position.
        let to_lake = self.lerp_field(&d.to_lake, x, z);
        let mut calm = smoothstep(sea + 0.5, sea + 8.0, base)
            * (0.25 + 0.75 * smoothstep(0.5 * self.cell, 2.5 * self.cell, to_lake));

        // Detail fades over settlement platforms and their blends so building pads
        // and graded embankments remain smooth and walkable.
        for s in &self.sites {
            let (dx, dz) = (x - s.centre.0, z - s.centre.1);
            let reach = s.radius_m + s.blend_m;
            let fade_outer = reach + 40.0;
            if dx * dx + dz * dz < fade_outer * fade_outer {
                let dist = libm::hypot(dx, dz);
                calm *= smoothstep(reach, fade_outer, dist);
            }
        }

        let river = best.map(|(dist, id, t)| {
            let p = &d.pieces[id as usize];
            let w = p.width.0 + (p.width.1 - p.width.0) * t;
            let flow = DVec2::new(p.b.0 - p.a.0, p.b.1 - p.a.1).normalize_or_zero();
            (
                RiverHit {
                    d: dist,
                    half: w / 2.0,
                    surface: p.surface.0 + (p.surface.1 - p.surface.0) * t,
                    flow,
                },
                p.depth.0 + (p.depth.1 - p.depth.0) * t,
                bank(w),
            )
        });
        if let Some((hit, _, b)) = &river {
            calm *= smoothstep(hit.half, hit.half + b, hit.d);
        }

        // Road hit: find the nearest land road piece.
        let mut best_road: Option<(f64, u32, f64)> = None;
        for &id in road_cand {
            let p = &d.road_pieces[id as usize];
            if p.is_bridge {
                continue; // Bridge deck spans overhead; ground below stays intact.
            }
            if x < p.bbox[0] || x > p.bbox[2] || z < p.bbox[1] || z > p.bbox[3] {
                continue;
            }
            let (dist, t) = segment_distance((x, z), (p.from[0], p.from[2]), (p.to[0], p.to[2]));
            if dist <= p.reach && best_road.is_none_or(|(bd, _, _)| dist < bd) {
                best_road = Some((dist, id, t));
            }
        }

        if let Some((dist, id, _)) = best_road {
            let p = &d.road_pieces[id as usize];
            let half_w = p.width_m / 2.0;
            let verge = p.verge_m;
            calm *= smoothstep(half_w, half_w + verge, dist);
        }

        let s = det.scale_m;
        let rock = smoothstep(0.45, 0.9, slope_c);
        let mut detail = det.amplitude_m * soft.fbm(x / s, z / s, 4)
            + det.rock_amplitude_m * rock * (rough.ridged(x / (0.6 * s), z / (0.6 * s), 4) - 0.4);
        if det.micro_amplitude_m > 0.0 {
            let m = det.micro_amplitude_m;
            // Short-wavelength hummocks (9.5 m) and rocky micro-crags (4.2 m) break up flat planes.
            detail += m * soft.fbm(x / 9.5 + 17.3, z / 9.5 - 11.7, 3)
                + m * (0.35 + 1.15 * rock) * (rough.ridged(x / 4.2, z / 4.2, 2) - 0.45);
        }
        let mut h = base + calm * detail;
        if det.micro_amplitude_m > 0.0 && base < sea - 0.8 {
            // Smoothly fade in seabed ripples and sandbars below the coastal wave zone.
            let bed_fade = smoothstep(sea - 0.8, sea - 2.8, base);
            h += 0.35 * bed_fade * det.micro_amplitude_m * soft.fbm(x / 11.0, z / 11.0, 2);
        }
        if let Some((hit, depth, b)) = &river {
            if hit.d < hit.half {
                let q = hit.d / hit.half;
                h = hit.surface - depth * (1.0 - q * q);
            } else {
                let t = smoothstep(hit.half, hit.half + b, hit.d);
                h = hit.surface + (h - hit.surface) * t + 0.6 * t * (1.0 - t);
            }
        }

        // Carve settlement platforms and blend smoothly into surrounding terrain:
        for s in &self.sites {
            let (dx, dz) = (x - s.centre.0, z - s.centre.1);
            let reach = s.radius_m + s.blend_m;
            let dist_sq = dx * dx + dz * dz;
            if dist_sq < reach * reach {
                let dist = libm::hypot(dx, dz);
                let plane_h = s.platform_height_at(x, z);
                if dist <= s.radius_m {
                    h = plane_h;
                } else {
                    let u = (dist - s.radius_m) / s.blend_m;
                    let blend = smoothstep(0.0, 1.0, u);
                    h = plane_h + (h - plane_h) * blend;
                }
            }
        }

        // Cut and fill road bed with banked shoulders:
        let mut road_masks = [0u8, 0u8];
        if let Some((dist, id, t)) = best_road {
            let p = &d.road_pieces[id as usize];
            let half_w = p.width_m / 2.0;
            let verge = p.verge_m;
            let h_bed = p.from[1] + (p.to[1] - p.from[1]) * t;
            if dist <= half_w {
                h = h_bed;
                road_masks = [255, 0];
            } else if dist <= half_w + verge {
                let u = (dist - half_w) / verge;
                let blend = smoothstep(0.0, 1.0, u);
                h = h_bed + (h - h_bed) * blend;
                let verge_val = ((1.0 - blend) * 255.0).clamp(0.0, 255.0) as u8;
                road_masks = [0, verge_val];
            }
        }

        Fine {
            h,
            river: river.map(|(hit, _, _)| hit),
            road_masks,
        }
    }

    /// Ground height at any world point, as chunk samples compute it.
    pub fn height_at(&self, x: f64, z: f64) -> f64 {
        let river_cand = self.pieces_in(x, z, x, z);
        let road_cand = self.road_pieces_in_box(x, z, x, z);
        self.fine(x, z, &river_cand, &road_cand).h
    }

    /// Ground height at any world point without the road beds cut into it:
    /// the natural ground (platforms included) a road's cut and fill is
    /// measured from.
    pub fn ground_height_at(&self, x: f64, z: f64) -> f64 {
        let river_cand = self.pieces_in(x, z, x, z);
        self.fine(x, z, &river_cand, &[]).h
    }

    /// Hydrological, slope, climate and shoreline sample at `(x, z)` for ecology
    /// scatter, aquatic zoning and settlement layout.
    pub fn shore_info(&self, x: f64, z: f64) -> ShoreInfo {
        let d = &self.derived;
        let s = 1.0;
        let river_cand = self.pieces_in(x - s, z - s, x + s, z + s);
        let road_cand = self.road_pieces_in_box(x - s, z - s, x + s, z + s);
        let c = self.fine(x, z, &river_cand, &road_cand);
        let hx0 = self.fine(x - s, z, &river_cand, &road_cand).h;
        let hx1 = self.fine(x + s, z, &river_cand, &road_cand).h;
        let hz0 = self.fine(x, z - s, &river_cand, &road_cand).h;
        let hz1 = self.fine(x, z + s, &river_cand, &road_cand).h;
        let dx = (hx1 - hx0) / (2.0 * s);
        let dz = (hz1 - hz0) / (2.0 * s);
        let len = (dx * dx + 1.0 + dz * dz).sqrt();
        let normal = [(-dx / len) as f32, (1.0 / len) as f32, (-dz / len) as f32];
        let slope = (dx * dx + dz * dz).sqrt();

        let (r0, c0, r1, c1, _, _) = self.corners(x, z);
        let nx = self.nx;
        let cells = [r0 * nx + c0, r0 * nx + c1, r1 * nx + c0, r1 * nx + c1];
        let sea = self.recipe.sea_level_m;
        let sea_near = cells.iter().any(|&idx| self.kind[idx] == CellKind::Ocean);
        let lake_level = cells
            .iter()
            .filter(|&&idx| self.kind[idx] == CellKind::Lake)
            .map(|&idx| self.lake[idx])
            .min()
            .map(|id| f64::from(self.lakes[id as usize - 1].level));
        let (water, water_level) = if sea_near && c.h < sea {
            (WaterKind::Sea, sea)
        } else if let Some(l) = lake_level.filter(|&l| c.h < l) {
            (WaterKind::Lake, l)
        } else if let Some(r) = c.river.as_ref().filter(|r| r.d < r.half && c.h < r.surface) {
            (WaterKind::River, r.surface)
        } else {
            (WaterKind::None, 0.0)
        };
        let depth = if water == WaterKind::None {
            0.0
        } else {
            (water_level - c.h).max(0.0)
        };
        let (river_dist, river_half_width, river_flow) = match &c.river {
            Some(r) => (Some(r.d), r.half, r.flow),
            None => (None, 0.0, DVec2::ZERO),
        };
        let mut to_land = self.lerp_field(&d.to_land, x, z);
        if matches!(water, WaterKind::Sea | WaterKind::Lake) && depth <= 4.0 {
            // Coarse distance-to-land cells can overestimate shore distance by up to a full
            // grid cell right at the waterline; search the fine wet/dry contour in 2D.
            let mut best_d = to_land.min(42.0);
            let mut best_pt: Option<(f64, f64)> = None;
            let test_pt = |px: f64, pz: f64, best_d: &mut f64, best_pt: &mut Option<(f64, f64)>| {
                let dist = libm::hypot(px - x, pz - z);
                if dist >= *best_d {
                    return;
                }
                if self.height_at(px, pz) >= water_level {
                    *best_d = dist;
                    *best_pt = Some((px, pz));
                }
            };
            // Fine 8-way rings catch nearby peninsulas or diagonal shores immediately.
            let diag = std::f64::consts::FRAC_1_SQRT_2;
            let ring_dirs = [
                (1.0, 0.0),
                (-1.0, 0.0),
                (0.0, 1.0),
                (0.0, -1.0),
                (diag, diag),
                (diag, -diag),
                (-diag, diag),
                (-diag, -diag),
            ];
            for r in [0.5_f64, 1.5, 3.0] {
                if r >= best_d {
                    break;
                }
                for &(ux, uz) in &ring_dirs {
                    test_pt(x + ux * r, z + uz * r, &mut best_d, &mut best_pt);
                }
            }
            // 2D expanding square shells at 2 m spacing up to 40 m cover every angle.
            let step = 2.0_f64;
            for shell in 1_i32..=20 {
                let min_r = f64::from(shell) * step;
                if min_r >= best_d {
                    break;
                }
                for k in -shell..=shell {
                    let s = f64::from(shell) * step;
                    let t = f64::from(k) * step;
                    test_pt(x + s, z + t, &mut best_d, &mut best_pt);
                    test_pt(x - s, z + t, &mut best_d, &mut best_pt);
                    if k > -shell && k < shell {
                        test_pt(x + t, z + s, &mut best_d, &mut best_pt);
                        test_pt(x + t, z - s, &mut best_d, &mut best_pt);
                    }
                }
            }
            if let Some((bx, bz)) = best_pt {
                let mut lo = 0.0_f64;
                let mut hi = 1.0_f64;
                for _ in 0..7 {
                    let mid = 0.5 * (lo + hi);
                    if self.height_at(x + (bx - x) * mid, z + (bz - z) * mid) >= water_level {
                        hi = mid;
                    } else {
                        lo = mid;
                    }
                }
                to_land = to_land.min(best_d * hi);
            }
        }
        ShoreInfo {
            elevation: c.h,
            normal,
            water,
            water_level,
            depth,
            to_ocean: self.lerp_field(&d.to_ocean, x, z),
            to_lake: self.lerp_field(&d.to_lake, x, z),
            to_land,
            river_dist,
            river_half_width,
            river_flow,
            slope,
            moisture: self.lerp_field(&self.moisture, x, z),
            temperature: self.lerp_field(&self.temperature, x, z),
            desert: if self.recipe.regions.is_empty() {
                0.0
            } else {
                self.lerp_field(&d.desert, x, z)
            },
            badlands: if self.recipe.regions.is_empty() {
                0.0
            } else {
                self.lerp_field(&d.badlands, x, z)
            },
            ash: self.lerp_field(&d.ash, x, z),
            lava: self.lerp_field(&self.lava, x, z),
            road_masks: c.road_masks,
        }
    }

    /// Chunk indices `lo..hi` covering the world along the east-west (X) axis.
    pub fn chunk_range_x(&self) -> (i32, i32) {
        let k = (self.half_x / CHUNK_SIZE) as i32;
        (-k, k)
    }

    /// Chunk indices `lo..hi` covering the world along the north-south (Z) axis.
    pub fn chunk_range_z(&self) -> (i32, i32) {
        let k = (self.half_z / CHUNK_SIZE) as i32;
        (-k, k)
    }

    /// Samples chunk `(cx, cz)`.
    pub fn chunk(&self, cx: i32, cz: i32) -> Chunk {
        let s = self.recipe.sample_m;
        let per = (CHUNK_SIZE / s) as usize;
        let x0 = f64::from(cx) * CHUNK_SIZE;
        let z0 = f64::from(cz) * CHUNK_SIZE;
        self.sample_block(cx, cz, x0, z0, s, per + 1)
    }

    /// Samples a square block of `side` x `side` samples at any `spacing`,
    /// first sample at world `(x0, z0)`: the same per-sample function as
    /// [`World::chunk`], so a block's samples equal a chunk's where their
    /// positions and spacing coincide. Far terrain levels sample at coarse
    /// spacing; the returned `cx`, `cz` name the chunk holding the first
    /// sample.
    ///
    /// # Panics
    /// If `side` is less than 2.
    pub fn patch(&self, x0: f64, z0: f64, spacing: f64, side: usize) -> Chunk {
        assert!(side >= 2, "a patch needs at least two samples per side");
        let cx = libm::floor(x0 / CHUNK_SIZE) as i32;
        let cz = libm::floor(z0 / CHUNK_SIZE) as i32;
        self.sample_block(cx, cz, x0, z0, spacing, side)
    }

    fn sample_block(&self, cx: i32, cz: i32, x0: f64, z0: f64, s: f64, side: usize) -> Chunk {
        let ps = side + 2;
        let span = fu(side - 1) * s;
        let river_cand = self.pieces_in(x0 - s, z0 - s, x0 + span + s, z0 + span + s);
        let road_cand = self.road_pieces_in_box(x0 - s, z0 - s, x0 + span + s, z0 + span + s);
        // Padded positions: index k sits at origin + (k - 1) * s, exactly.
        let pos = |k: usize| fu(k) * s - s;
        let mut fine = Vec::with_capacity(ps * ps);
        for j in 0..ps {
            for i in 0..ps {
                fine.push(self.fine(x0 + pos(i), z0 + pos(j), &river_cand, &road_cand));
            }
        }
        let mut chunk = Chunk {
            cx,
            cz,
            side,
            spacing: s,
            heights: Vec::with_capacity(side * side),
            normals: Vec::with_capacity(side * side),
            masks: Vec::with_capacity(side * side),
            road_masks: Vec::with_capacity(side * side),
            water: Vec::with_capacity(side * side),
            water_level: Vec::with_capacity(side * side),
        };
        let d = &self.derived;
        let (_, _, patch) = d.detail.expect("derive() ran");
        let sea = self.recipe.sea_level_m;
        let snow = self.recipe.climate.snow_temp_c;
        for j in 1..=side {
            for i in 1..=side {
                let f = &fine[j * ps + i];
                let (x, z) = (x0 + pos(i), z0 + pos(j));
                let dx = (fine[j * ps + i + 1].h - fine[j * ps + i - 1].h) / (2.0 * s);
                let dz = (fine[(j + 1) * ps + i].h - fine[(j - 1) * ps + i].h) / (2.0 * s);
                let len = (dx * dx + 1.0 + dz * dz).sqrt();
                let normal = [(-dx / len) as f32, (1.0 / len) as f32, (-dz / len) as f32];
                let (r0, c0, r1, c1, _, _) = self.corners(x, z);
                let nx = self.nx;
                let cells = [r0 * nx + c0, r0 * nx + c1, r1 * nx + c0, r1 * nx + c1];
                let sea_near = cells.iter().any(|&c| self.kind[c] == CellKind::Ocean);
                let lake_level = cells
                    .iter()
                    .filter(|&&c| self.kind[c] == CellKind::Lake)
                    .map(|&c| self.lake[c])
                    .min()
                    .map(|id| f64::from(self.lakes[id as usize - 1].level));
                let (water, level) = if sea_near && f.h < sea {
                    (WaterKind::Sea, sea)
                } else if let Some(l) = lake_level.filter(|&l| f.h < l) {
                    (WaterKind::Lake, l)
                } else if let Some(r) = f.river.as_ref().filter(|r| r.d < r.half && f.h < r.surface)
                {
                    (WaterKind::River, r.surface)
                } else {
                    (WaterKind::None, 0.0)
                };

                // Surface layers, highest precedence first; grass takes the rest.
                let slope = (dx * dx + dz * dz).sqrt();
                let slope_c = self.lerp_field(&d.slope, x, z);
                let temp = self.lerp_field(&self.temperature, x, z);
                let moist = self.lerp_field(&self.moisture, x, z);
                let lava = self.lerp_field(&self.lava, x, z);
                let n1 = patch.fbm(x / 30.0, z / 30.0, 3);
                let n2 = patch.fbm(x / 90.0 + 41.0, z / 90.0, 3);
                let bed = match water {
                    WaterKind::Lake | WaterKind::River => 1.0,
                    WaterKind::Sea => 0.0,
                    WaterKind::None => f
                        .river
                        .as_ref()
                        .map_or(0.0, |r| smoothstep(r.half + 1.0, r.half, r.d)),
                };
                let mut sand = if water == WaterKind::Sea {
                    1.0
                } else {
                    // A beach band behind the shore, from the smooth
                    // distance-to-ocean field so it follows the coast.
                    let shore = self.lerp_field(&d.to_ocean, x, z);
                    smoothstep(2.5, 1.0, f.h - sea + n1)
                        * smoothstep(5.0 * self.cell, 2.0 * self.cell, shore + 10.0 * n2)
                };
                if let Some(l) = lake_level {
                    // Fades with distance from the lake so it ends before
                    // the last cell with a lake corner does.
                    let shore = smoothstep(
                        1.2 * self.cell,
                        0.4 * self.cell,
                        self.lerp_field(&d.to_lake, x, z),
                    );
                    sand = sand.max(0.7 * shore * smoothstep(1.2, 0.3, f.h - l + 0.5 * n1));
                }
                let desert = if self.recipe.regions.is_empty() {
                    0.0
                } else {
                    self.lerp_field(&d.desert, x, z)
                };
                if desert > 0.0 {
                    sand = sand.max(
                        smoothstep(0.25, 0.65, desert + 0.15 * n2)
                            * (1.0 - smoothstep(0.85, 1.25, slope)),
                    );
                }
                let badlands = if self.recipe.regions.is_empty() {
                    0.0
                } else {
                    self.lerp_field(&d.badlands, x, z)
                };
                let rich = self.recipe.detail.rich_surfaces;
                let rock = if badlands > 0.0 && !rich {
                    smoothstep(0.7, 1.0, slope + 0.1 * n1).max(
                        smoothstep(0.25, 0.65, badlands + 0.15 * n2)
                            * smoothstep(0.35, 0.65, slope + 0.08 * n1),
                    )
                } else {
                    smoothstep(0.7, 1.0, slope + 0.1 * n1)
                };
                let scree = if badlands > 0.0 && !rich {
                    (smoothstep(0.45, 0.7, slope) * smoothstep(0.5, 0.8, slope_c))
                        .max(0.9 * smoothstep(0.25, 0.65, badlands + 0.15 * n2))
                } else {
                    smoothstep(0.45, 0.7, slope) * smoothstep(0.5, 0.8, slope_c)
                };
                let (redrock, gravel, mud, moss) = if rich {
                    let red = if badlands > 0.0 {
                        smoothstep(0.22, 0.62, badlands + 0.15 * n2)
                    } else {
                        0.0
                    };
                    let river_edge = f
                        .river
                        .as_ref()
                        .map_or(0.0, |r| smoothstep(r.half + 5.5, r.half + 0.2, r.d));
                    let lake_edge = if let Some(l) = lake_level {
                        smoothstep(
                            1.3 * self.cell,
                            0.3 * self.cell,
                            self.lerp_field(&d.to_lake, x, z),
                        ) * smoothstep(1.8, 0.2, (f.h - l).abs() + 0.4 * n1)
                    } else {
                        0.0
                    };
                    let coast_shingle = smoothstep(3.2, 0.6, f.h - sea + 0.8 * n1)
                        * smoothstep(
                            2.8 * self.cell,
                            0.8 * self.cell,
                            self.lerp_field(&d.to_ocean, x, z),
                        )
                        * smoothstep(0.18, 0.45, slope + 0.1 * n1);
                    let grav = if water == WaterKind::River {
                        0.82
                    } else {
                        (river_edge * smoothstep(0.08, 0.32, slope + 0.12 * n1)).max(coast_shingle)
                    };
                    let wet_flat = smoothstep(0.76, 0.92, moist + 0.10 * n1)
                        * (1.0 - smoothstep(0.06, 0.22, slope));
                    let m = (river_edge * (1.0 - smoothstep(0.12, 0.35, slope)) * 0.78)
                        .max(lake_edge * 0.65 * (1.0 - desert))
                        .max(wet_flat * 0.65);
                    let ms = smoothstep(0.56, 0.80, moist + 0.16 * n1)
                        * smoothstep(snow + 1.5, snow + 4.5, temp)
                        * smoothstep(23.0, 18.0, temp)
                        * (1.0 - smoothstep(0.45, 0.78, slope))
                        * (1.0 - desert)
                        * (1.0 - badlands)
                        * (0.45 + 0.55 * smoothstep(-0.1, 0.35, n2));
                    (red, grav, m, ms)
                } else {
                    (0.0, 0.0, 0.0, 0.0)
                };
                let layers = [
                    (Surface::Gravel, gravel),
                    (Surface::Bed, bed),
                    (Surface::Lava, smoothstep(0.35, 0.6, lava + 0.15 * n1)),
                    (
                        Surface::Ash,
                        smoothstep(0.2, 0.6, self.lerp_field(&d.ash, x, z) + 0.15 * n2)
                            * (1.0 - smoothstep(0.9, 1.3, slope)),
                    ),
                    (Surface::Redrock, redrock),
                    (Surface::Mud, mud),
                    (Surface::Sand, sand),
                    (
                        Surface::Snow,
                        smoothstep(snow + 1.5, snow - 1.5, temp + 2.0 * n1)
                            * (1.0 - smoothstep(0.9, 1.4, slope)),
                    ),
                    (Surface::Rock, rock),
                    (Surface::Scree, scree),
                    (Surface::Moss, moss),
                    (
                        Surface::Forest,
                        smoothstep(0.42, 0.55, moist + 0.15 * n2)
                            * smoothstep(snow + 2.5, snow + 4.5, temp)
                            * smoothstep(26.0, 23.0, temp)
                            * (1.0 - smoothstep(0.55, 0.8, slope)),
                    ),
                ];
                let mut mask = [0u8; SURFACES];
                let mut covered = 0.0;
                let mut given = 0u32;
                for (surface, w) in layers {
                    covered += (1.0 - covered) * w.clamp(0.0, 1.0);
                    let total = (covered * 255.0 + 0.5).floor() as u32;
                    mask[surface as usize] = u8::try_from(total - given).expect("at most 255");
                    given = total;
                }
                mask[Surface::Grass as usize] = u8::try_from(255 - given).expect("at most 255");

                chunk.heights.push(f.h as f32);
                chunk.normals.push(normal);
                chunk.masks.push(mask);
                chunk.road_masks.push(f.road_masks);
                chunk.water.push(water);
                chunk.water_level.push(level as f32);
            }
        }
        chunk
    }

    /// Samples many chunks on up to `threads` threads; results are in input order.
    pub fn chunks(&self, coords: &[(i32, i32)], threads: usize) -> Vec<Chunk> {
        let mut out: Vec<Option<Chunk>> = vec![None; coords.len()];
        par::rows(&mut out, 1, threads, |k, slot| {
            slot[0] = Some(self.chunk(coords[k].0, coords[k].1));
        });
        out.into_iter()
            .map(|c| c.expect("every slot filled"))
            .collect()
    }
}

fn catmull(t: f64) -> [f64; 4] {
    let (t2, t3) = (t * t, t * t * t);
    [
        0.5 * (-t + 2.0 * t2 - t3),
        0.5 * (2.0 - 5.0 * t2 + 3.0 * t3),
        0.5 * (t + 4.0 * t2 - 3.0 * t3),
        0.5 * (-t2 + t3),
    ]
}
