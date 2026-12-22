//! Per-chunk fine sampling: the global grid interpolated (Catmull-Rom),
//! small-scale detail, river channels carved along smoothed river curves,
//! road beds and verges cut and filled, normals, water, surface masks and
//! road masks.
//!
//! Every sample is a pure function of its world position, so samples on a
//! shared edge are identical in both chunks.

use oxel_core::glam::{DVec2, DVec3};
use oxel_core::{CHUNK_SIZE, libm};
use oxel_water::{River, RiverPoint};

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

    /// Returns true if `(x, z)` is dry (`WaterKind::None`) using pre-fetched river/road candidates.
    fn is_dry_with(&self, x: f64, z: f64, river_cand: &[u32], road_cand: &[u32]) -> bool {
        let f = self.fine(x, z, river_cand, road_cand);
        let (r0, c0, r1, c1, _, _) = self.corners(x, z);
        let nx = self.nx;
        let cells = [r0 * nx + c0, r0 * nx + c1, r1 * nx + c0, r1 * nx + c1];
        let sea = self.recipe.sea_level_m;
        if cells.iter().any(|&idx| self.kind[idx] == CellKind::Ocean) && f.h < sea {
            return false;
        }
        if let Some(id) = cells
            .iter()
            .filter(|&&idx| self.kind[idx] == CellKind::Lake)
            .map(|&idx| self.lake[idx])
            .min()
            && f.h < f64::from(self.lakes[id as usize - 1].level)
        {
            return false;
        }
        if let Some(r) = f.river.as_ref()
            && r.d < r.half
            && f.h < r.surface
        {
            return false;
        }
        true
    }

    /// Builds a column-shared terrain-lattice dry mask, exact 2D nearest-dry EDT, and
    /// row-indexed shore-edge dry list over `[cx*64 - pad ..= cx*64 + 64 + pad]` so
    /// per-column shoreline queries reproduce [`World::shore_info`] bit-for-bit at
    /// minimal per-candidate cost.
    pub(crate) fn shore_lattice(&self, cx: i32, cz: i32) -> ShoreLattice {
        let step = self.recipe.sample_m.max(0.25);
        let pad_cells = (SHORE_REFINE_RAD_M / step).ceil() as i64 + 2;
        let col_cells = (CHUNK_SIZE / step).round() as i64;
        let x0_idx = i64::from(cx) * col_cells - pad_cells;
        let z0_idx = i64::from(cz) * col_cells - pad_cells;
        let side = (col_cells + 1 + 2 * pad_cells) as usize;
        let min_x = x0_idx as f64 * step;
        let min_z = z0_idx as f64 * step;
        let max_x = (x0_idx + side as i64 - 1) as f64 * step;
        let max_z = (z0_idx + side as i64 - 1) as f64 * step;
        let river_cand = self.pieces_in(min_x, min_z, max_x, max_z);
        let road_cand = self.road_pieces_in_box(min_x, min_z, max_x, max_z);

        let n = side * side;
        let mut dry = vec![0_u8; n];
        let mut grid = vec![f64::INFINITY; n];
        let mut any_dry = false;
        for iz in 0..side {
            let z = (z0_idx + iz as i64) as f64 * step;
            for ix in 0..side {
                let x = (x0_idx + ix as i64) as f64 * step;
                if self.cell_at(x, z).is_some() && self.is_dry_with(x, z, &river_cand, &road_cand) {
                    let idx = iz * side + ix;
                    dry[idx] = 1;
                    grid[idx] = 0.0;
                    any_dry = true;
                }
            }
        }
        if !any_dry {
            return ShoreLattice {
                x0_idx,
                z0_idx,
                step,
                side,
                dry: Vec::new(),
                nearest_dry: Vec::new(),
                edge_row_offsets: Vec::new(),
                edge_ix: Vec::new(),
                river_cand,
                road_cand,
            };
        }

        // Collect only shore-edge dry cells per row (dry cells with at least one wet
        // cardinal neighbor or on the lattice border). An interior dry cell whose 4
        // cardinal neighbors are all dry can never be the closest dry cell to a wet
        // query point whose nearest lattice node is wet.
        let mut edge_row_offsets = Vec::with_capacity(side + 1);
        let mut edge_ix = Vec::new();
        edge_row_offsets.push(0_u32);
        for iz in 0..side {
            let row = iz * side;
            let on_z_border = iz == 0 || iz + 1 == side;
            for ix in 0..side {
                if dry[row + ix] == 0 {
                    continue;
                }
                let on_edge = on_z_border
                    || ix == 0
                    || ix + 1 == side
                    || dry[row + ix - 1] == 0
                    || dry[row + ix + 1] == 0
                    || dry[row - side + ix] == 0
                    || dry[row + side + ix] == 0
                    || dry[row - side + ix - 1] == 0
                    || dry[row - side + ix + 1] == 0
                    || dry[row + side + ix - 1] == 0
                    || dry[row + side + ix + 1] == 0;
                if on_edge {
                    edge_ix.push(x0_idx + ix as i64);
                }
            }
            edge_row_offsets.push(edge_ix.len() as u32);
        }

        let mut tmp = vec![f64::INFINITY; n];
        let mut arg_x = vec![u32::MAX; n];
        let mut col_in = vec![0.0_f64; side];
        let mut col_out = vec![0.0_f64; side];
        let mut col_arg = vec![u32::MAX; side];
        let mut v = vec![0_usize; side];
        let mut z_buf = vec![0.0_f64; side + 1];
        for iz in 0..side {
            let row = iz * side;
            edt_1d_arg(
                &grid[row..row + side],
                &mut tmp[row..row + side],
                &mut arg_x[row..row + side],
                &mut v,
                &mut z_buf,
            );
        }
        let mut nearest_dry = vec![(u32::MAX, u32::MAX); n];
        for ix in 0..side {
            for iz in 0..side {
                col_in[iz] = tmp[iz * side + ix];
            }
            edt_1d_arg(&col_in, &mut col_out, &mut col_arg, &mut v, &mut z_buf);
            for iz in 0..side {
                let jz = col_arg[iz];
                if col_out[iz].is_finite() && jz != u32::MAX {
                    let jx = arg_x[jz as usize * side + ix];
                    if jx != u32::MAX {
                        nearest_dry[iz * side + ix] = (jx, jz);
                    }
                }
            }
        }
        ShoreLattice {
            x0_idx,
            z0_idx,
            step,
            side,
            dry,
            nearest_dry,
            edge_row_offsets,
            edge_ix,
            river_cand,
            road_cand,
        }
    }

    /// Fast hydrological, slope, climate and shoreline sample using coarse distance fields.
    pub(crate) fn shore_info_coarse(&self, x: f64, z: f64) -> ShoreInfo {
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
        let to_land = self.lerp_field(&d.to_land, x, z);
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

    /// Hydrological, slope, climate and shoreline sample at `(x, z)` for ecology
    /// scatter, aquatic zoning and settlement layout.
    ///
    /// For shallow sea or lake samples (`depth <= 4 m`), refines `to_land` against
    /// the fine terrain lattice wet/dry contour so littoral queries stay accurate
    /// even on coarse macro grids.
    pub fn shore_info(&self, x: f64, z: f64) -> ShoreInfo {
        let mut info = self.shore_info_coarse(x, z);
        if x.is_finite()
            && z.is_finite()
            && matches!(info.water, WaterKind::Sea | WaterKind::Lake)
            && info.depth <= 4.0
        {
            let step = self.recipe.sample_m.max(0.25);
            let rad = SHORE_REFINE_RAD_M;
            let max_shell = (rad / step).ceil() as i64;
            let river_cand = self.pieces_in(x - rad, z - rad, x + rad, z + rad);
            let road_cand = self.road_pieces_in_box(x - rad, z - rad, x + rad, z + rad);
            let bx = (x / step).round() as i64;
            let bz = (z / step).round() as i64;
            let mut best_d = (info.to_land + 2.0 * step).min(rad);
            let mut best_pt: Option<(f64, f64)> = None;
            let test_pt = |ix: i64, iz: i64, best_d: &mut f64, best_pt: &mut Option<(f64, f64)>| {
                let px = ix as f64 * step;
                let pz = iz as f64 * step;
                let dist = libm::hypot(px - x, pz - z);
                if dist >= *best_d {
                    return;
                }
                if self.cell_at(px, pz).is_some()
                    && self.is_dry_with(px, pz, &river_cand, &road_cand)
                {
                    *best_d = dist;
                    *best_pt = Some((px, pz));
                }
            };
            test_pt(bx, bz, &mut best_d, &mut best_pt);
            for shell in 1_i64..=max_shell {
                if ((shell - 1) as f64) * step >= best_d {
                    break;
                }
                for k in -shell..=shell {
                    test_pt(bx + shell, bz + k, &mut best_d, &mut best_pt);
                    test_pt(bx - shell, bz + k, &mut best_d, &mut best_pt);
                    if k > -shell && k < shell {
                        test_pt(bx + k, bz + shell, &mut best_d, &mut best_pt);
                        test_pt(bx + k, bz - shell, &mut best_d, &mut best_pt);
                    }
                }
            }
            if let Some((dx_pt, dz_pt)) = best_pt {
                let mut lo = 0.0_f64;
                let mut hi = 1.0_f64;
                for _ in 0..6 {
                    let mid = 0.5 * (lo + hi);
                    let mx = x + (dx_pt - x) * mid;
                    let mz = z + (dz_pt - z) * mid;
                    if self.is_dry_with(mx, mz, &river_cand, &road_cand) {
                        hi = mid;
                    } else {
                        lo = mid;
                    }
                }
                best_d *= hi;
                info.to_land = info.to_land.min(best_d);
            }
        }
        info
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

/// Maximum search radius (metres) for fine wet-side littoral shore refinement.
pub(crate) const SHORE_REFINE_RAD_M: f64 = 42.0;

/// Exact 1D squared Euclidean distance transform (Felzenszwalb & Huttenlocher),
/// recording the winning index (`u32::MAX` when infinite).
fn edt_1d_arg(f: &[f64], out: &mut [f64], arg: &mut [u32], v: &mut [usize], z: &mut [f64]) {
    let n = f.len();
    let mut k = 0_usize;
    v[0] = 0;
    z[0] = f64::NEG_INFINITY;
    z[1] = f64::INFINITY;
    for q in 1..n {
        if !f[q].is_finite() {
            continue;
        }
        let qf = q as f64;
        loop {
            let vk = v[k] as f64;
            let s = if !f[v[k]].is_finite() {
                f64::NEG_INFINITY
            } else {
                ((f[q] + qf * qf) - (f[v[k]] + vk * vk)) / (2.0 * (qf - vk))
            };
            if s <= z[k] {
                if k == 0 {
                    v[0] = q;
                    z[0] = f64::NEG_INFINITY;
                    z[1] = f64::INFINITY;
                    break;
                }
                k -= 1;
            } else {
                k += 1;
                v[k] = q;
                z[k] = s;
                z[k + 1] = f64::INFINITY;
                break;
            }
        }
    }
    let mut k = 0_usize;
    for q in 0..n {
        let qf = q as f64;
        while z[k + 1] < qf {
            k += 1;
        }
        let d = qf - v[k] as f64;
        let val = d * d + f[v[k]];
        out[q] = val;
        arg[q] = if val.is_finite() {
            v[k] as u32
        } else {
            u32::MAX
        };
    }
}

/// Exact lexicographic visit order of `(ix, iz)` in [`World::shore_info`]'s expanding
/// Chebyshev shell loop centered on `(bx, bz)`, so distance ties pick the exact same node.
#[inline]
fn shore_visit_rank(bx: i64, bz: i64, ix: i64, iz: i64) -> (i64, i64, u8) {
    let dx = ix - bx;
    let dz = iz - bz;
    let shell = dx.abs().max(dz.abs());
    if shell == 0 {
        (0, 0, 0)
    } else if dx == shell {
        (shell, dz, 0)
    } else if dx == -shell {
        (shell, dz, 1)
    } else if dz == shell {
        (shell, dx, 2)
    } else {
        (shell, dx, 3)
    }
}

/// Column-shared terrain-lattice dry mask, exact EDT seed, and row-indexed shore-edge list.
pub(crate) struct ShoreLattice {
    x0_idx: i64,
    z0_idx: i64,
    step: f64,
    side: usize,
    dry: Vec<u8>,
    nearest_dry: Vec<(u32, u32)>,
    edge_row_offsets: Vec<u32>,
    edge_ix: Vec<i64>,
    river_cand: Vec<u32>,
    road_cand: Vec<u32>,
}

impl ShoreLattice {
    /// Refined Euclidean distance (metres) to the wet/dry contour at `(x, z)`, reproducing
    /// [`World::shore_info`]'s search bound, exact nearest dry node, tie-breaking, and
    /// 6-step contour bisection using the EDT upper bound and row-indexed shore-edge cells.
    pub(crate) fn to_dry_m(&self, world: &World, x: f64, z: f64, coarse_to_land: f64) -> f64 {
        if !x.is_finite() || !z.is_finite() || self.nearest_dry.is_empty() {
            return f64::INFINITY;
        }
        let step = self.step;
        let rad = SHORE_REFINE_RAD_M;
        let bx = (x / step).round() as i64;
        let bz = (z / step).round() as i64;
        let lx = bx - self.x0_idx;
        let lz = bz - self.z0_idx;
        let side_i = self.side as i64;
        if lx < 0 || lz < 0 || lx >= side_i || lz >= side_i {
            return f64::INFINITY;
        }
        let limit = (coarse_to_land + 2.0 * step).min(rad);
        let (qx, qz) = self.nearest_dry[lz as usize * self.side + lx as usize];
        if qx == u32::MAX {
            return f64::INFINITY;
        }
        let qx_i = i64::from(qx);
        let qz_i = i64::from(qz);
        let d0_dx = (qx_i - lx) as f64;
        let d0_dz = (qz_i - lz) as f64;
        let d0_sq = d0_dx * d0_dx + d0_dz * d0_dz;
        // Triangle inequality from P0 = (bx*step, bz*step): |P0 - (x, z)| < step.
        if d0_sq.sqrt() * step - step >= limit {
            return f64::INFINITY;
        }

        let mut best_d = limit;
        let mut best_pt: Option<(f64, f64)> = None;
        let mut best_rank = (i64::MAX, i64::MAX, u8::MAX);

        if d0_sq == 0.0 {
            // P0 itself is dry (distance <= 0.71 * step), so only shell 0 and shell 1
            // (at most 9 cells) can ever tie or beat P0.
            let mut consider = |ix: i64, iz: i64| {
                let rx = ix - self.x0_idx;
                let rz = iz - self.z0_idx;
                if rx < 0 || rz < 0 || rx >= side_i || rz >= side_i {
                    return;
                }
                if self.dry[rz as usize * self.side + rx as usize] == 0 {
                    return;
                }
                let px = ix as f64 * step;
                let pz = iz as f64 * step;
                let dist = libm::hypot(px - x, pz - z);
                if dist < best_d {
                    best_d = dist;
                    best_pt = Some((px, pz));
                }
            };
            consider(bx, bz);
            for k in -1_i64..=1 {
                consider(bx + 1, bz + k);
                consider(bx - 1, bz + k);
                if k == 0 {
                    consider(bx, bz + 1);
                    consider(bx, bz - 1);
                }
            }
        } else {
            // Seed with P0's exact EDT nearest dry node Q0 (already within 0.71 * step of
            // the true optimum), shrinking the search window to a tight band around Q0.
            let q_ix = self.x0_idx + qx_i;
            let q_iz = self.z0_idx + qz_i;
            let q_px = q_ix as f64 * step;
            let q_pz = q_iz as f64 * step;
            let q_d = libm::hypot(q_px - x, q_pz - z);
            if q_d < best_d {
                best_d = q_d;
                best_pt = Some((q_px, q_pz));
                best_rank = shore_visit_rank(bx, bz, q_ix, q_iz);
            }

            // Squared-distance gate (with tiny slack) avoids calling libm::hypot except on
            // the 1-3 shore-edge cells actually competing with Q0.
            let mut best_d2_gate = (best_d + 1e-9) * (best_d + 1e-9);
            let iz_lo = (((z - best_d) / step).floor() as i64 - self.z0_idx).clamp(0, side_i - 1);
            let iz_hi = (((z + best_d) / step).ceil() as i64 - self.z0_idx).clamp(0, side_i - 1);
            for row_i in iz_lo..=iz_hi {
                let row_u = row_i as usize;
                let start = self.edge_row_offsets[row_u] as usize;
                let end = self.edge_row_offsets[row_u + 1] as usize;
                if start == end {
                    continue;
                }
                let iz_world = self.z0_idx + row_i;
                let pz = iz_world as f64 * step;
                let dz = pz - z;
                let dz2 = dz * dz;
                if dz2 > best_d2_gate {
                    continue;
                }
                let rem_x = (best_d2_gate - dz2).sqrt();
                let ix_lo = ((x - rem_x) / step).floor() as i64;
                let ix_hi = ((x + rem_x) / step).ceil() as i64;
                let xs = &self.edge_ix[start..end];
                let lo_pos = xs.partition_point(|&ix| ix < ix_lo);
                for &ix_world in &xs[lo_pos..] {
                    if ix_world > ix_hi {
                        break;
                    }
                    let px = ix_world as f64 * step;
                    let dx = px - x;
                    let d2 = dx * dx + dz2;
                    if d2 > best_d2_gate {
                        continue;
                    }
                    let dist = libm::hypot(dx, dz);
                    if dist < best_d
                        || (best_pt.is_some()
                            && dist == best_d
                            && shore_visit_rank(bx, bz, ix_world, iz_world) < best_rank)
                    {
                        best_d = dist;
                        best_d2_gate = (best_d + 1e-9) * (best_d + 1e-9);
                        best_pt = Some((px, pz));
                        best_rank = shore_visit_rank(bx, bz, ix_world, iz_world);
                    }
                }
            }
        }

        let Some((dx_pt, dz_pt)) = best_pt else {
            return f64::INFINITY;
        };
        let mut lo = 0.0_f64;
        let mut hi = 1.0_f64;
        for _ in 0..6 {
            let mid = 0.5 * (lo + hi);
            let mx = x + (dx_pt - x) * mid;
            let mz = z + (dz_pt - z) * mid;
            if world.is_dry_with(mx, mz, &self.river_cand, &self.road_cand) {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        best_d * hi
    }
}
