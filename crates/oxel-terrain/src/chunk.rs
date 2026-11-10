//! Per-chunk fine sampling: the global grid interpolated (Catmull-Rom),
//! small-scale detail, river channels carved along smoothed river curves,
//! normals, water and surface masks.
//!
//! Every sample is a pure function of its world position, so samples on a
//! shared edge are identical in both chunks.

use oxel_core::CHUNK_SIZE;

use crate::flow::{Grid, fu};
use crate::noise::{Noise, hash2, signed_unit};
use crate::shape::{noise_seed, segment_distance, smoothstep, stream};
use crate::{CellKind, World, generate, par};

/// Number of surface masks per sample.
pub const SURFACES: usize = 9;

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
    /// Volcanic ash cover per cell, 0 to 1.
    ash: Vec<f32>,
    pieces: Vec<Piece>,
    /// Piece ids per 256 m block, ascending.
    blocks: Vec<Vec<u32>>,
    blocks_side: usize,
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
}

struct Fine {
    h: f64,
    river: Option<RiverHit>,
}

impl World {
    fn grid(&self) -> Grid {
        Grid {
            n: self.n,
            cell: self.cell,
            half: self.half,
        }
    }

    /// Builds the derived data (slopes, river curves, their index).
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
                i64::from(crate::flow::u(i / g.n)),
                i64::from(crate::flow::u(i % g.n)),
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
        let mut has_donor = vec![false; g.len()];
        for (i, &r) in self.receiver.iter().enumerate() {
            let r = r as usize;
            if r != i && is_river(i) {
                has_donor[r] = true;
            }
        }
        let mid = |a: (f64, f64), b: (f64, f64)| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
        let avg = |a: (f64, f64, f64), b: (f64, f64, f64)| {
            ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0, (a.2 + b.2) / 2.0)
        };
        let mut pieces = Vec::new();
        let mut push = |a: (f64, f64), b: (f64, f64), sa: (f64, f64, f64), sb: (f64, f64, f64)| {
            let reach = sa.1.max(sb.1) / 2.0 + bank(sa.1.max(sb.1));
            pieces.push(Piece {
                a,
                b,
                surface: (sa.0, sb.0),
                width: (sa.1, sb.1),
                depth: (sa.2, sb.2),
                reach,
                bbox: [
                    a.0.min(b.0) - reach,
                    a.1.min(b.1) - reach,
                    a.0.max(b.0) + reach,
                    a.1.max(b.1) + reach,
                ],
            });
        };
        for (i, &donor) in has_donor.iter().enumerate() {
            let r = self.receiver[i] as usize;
            if !is_river(i) || r == i {
                continue;
            }
            let attr = |j: usize| {
                if is_river(j) {
                    (
                        surface(j),
                        f64::from(self.river_width[j]),
                        f64::from(self.river_depth[j]),
                    )
                } else {
                    (
                        surface(j),
                        f64::from(self.river_width[i]),
                        f64::from(self.river_depth[i]),
                    )
                }
            };
            let (pi, pr) = (point(i), point(r));
            let (ai, ar) = (attr(i), attr(r));
            let m1 = mid(pi, pr);
            let a1 = avg(ai, ar);
            if !donor {
                push(pi, m1, ai, a1);
            }
            let rr = self.receiver[r] as usize;
            if is_river(r) && rr != r {
                // Quadratic Bezier through the corner at r, in four pieces.
                let prr = point(rr);
                let m2 = mid(pr, prr);
                let a2 = avg(ar, attr(rr));
                let at = |t: f64| {
                    let (u0, u1, u2) = ((1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t), t * t);
                    (
                        (
                            u0 * m1.0 + u1 * pr.0 + u2 * m2.0,
                            u0 * m1.1 + u1 * pr.1 + u2 * m2.1,
                        ),
                        (
                            a1.0 + (a2.0 - a1.0) * t,
                            a1.1 + (a2.1 - a1.1) * t,
                            a1.2 + (a2.2 - a1.2) * t,
                        ),
                    )
                };
                for k in 0..4 {
                    let (p0, s0) = at(f64::from(k) / 4.0);
                    let (p1, s1) = at(f64::from(k + 1) / 4.0);
                    push(p0, p1, s0, s1);
                }
            } else {
                push(m1, pr, a1, (ar.0, ai.1, ai.2));
            }
        }
        let blocks_side = (2.0 * self.half / BLOCK_M) as usize;
        let mut blocks = vec![Vec::new(); blocks_side * blocks_side];
        let cell_of =
            |v: f64| (((v + self.half) / BLOCK_M).floor().max(0.0) as usize).min(blocks_side - 1);
        for (id, p) in pieces.iter().enumerate() {
            for bz in cell_of(p.bbox[1])..=cell_of(p.bbox[3]) {
                for bx in cell_of(p.bbox[0])..=cell_of(p.bbox[2]) {
                    blocks[bz * blocks_side + bx].push(crate::flow::u(id));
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
        let to_ocean = distance_to(CellKind::Ocean);
        let to_lake = distance_to(CellKind::Lake);
        let ash = generate::ash(&self.recipe, g, &self.kind);
        self.derived = Derived {
            slope,
            to_ocean,
            to_lake,
            ash,
            pieces,
            blocks,
            blocks_side,
            detail: Some((n(stream::DETAIL), n(stream::ROCK), n(stream::PATCH))),
        };
    }

    /// Ids of every river piece whose reach overlaps `[x0, z0]..[x1, z1]`, ascending.
    fn pieces_in(&self, x0: f64, z0: f64, x1: f64, z1: f64) -> Vec<u32> {
        let d = &self.derived;
        let side = d.blocks_side;
        let cell_of =
            |v: f64| (((v + self.half) / BLOCK_M).floor().max(0.0) as usize).min(side - 1);
        let mut ids = Vec::new();
        for bz in cell_of(z0)..=cell_of(z1) {
            for bx in cell_of(x0)..=cell_of(x1) {
                for &id in &d.blocks[bz * side + bx] {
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

    /// The river pieces whose water reaches into `[x0, z0]..[x1, z1]`, as
    /// `(piece id, from, to, half width)`, ascending by id. `from` and `to`
    /// are `(x, surface, z)`, upstream first.
    pub(crate) fn river_pieces_in(
        &self,
        x0: f64,
        z0: f64,
        x1: f64,
        z1: f64,
    ) -> Vec<(u32, [f64; 3], [f64; 3], f64)> {
        let d = &self.derived;
        self.pieces_in(x0, z0, x1, z1)
            .into_iter()
            .filter_map(|id| {
                let p = &d.pieces[id as usize];
                let half = p.width.0.max(p.width.1) / 2.0;
                let wet = p.a.0.min(p.b.0) - half <= x1
                    && p.a.0.max(p.b.0) + half >= x0
                    && p.a.1.min(p.b.1) - half <= z1
                    && p.a.1.max(p.b.1) + half >= z0;
                (wet && half > 0.0).then_some((
                    id,
                    [p.a.0, p.surface.0, p.a.1],
                    [p.b.0, p.surface.1, p.b.1],
                    half,
                ))
            })
            .collect()
    }

    /// Catmull-Rom sample of the global height grid.
    fn bicubic(&self, x: f64, z: f64) -> f64 {
        let n = self.n;
        let gx = (x + self.half) / self.cell - 0.5;
        let gz = (z + self.half) / self.cell - 0.5;
        let (x0, z0) = (gx.floor(), gz.floor());
        let (wx, wz) = (catmull(gx - x0), catmull(gz - z0));
        let max = i64::from(crate::flow::u(n - 1));
        let (ix, iz) = (x0 as i64, z0 as i64);
        let mut sum = 0.0;
        for (a, wzk) in wz.iter().enumerate() {
            let r = (iz + i64::from(crate::flow::u(a)) - 1).clamp(0, max) as usize;
            let mut row = 0.0;
            for (b, wxk) in wx.iter().enumerate() {
                let c = (ix + i64::from(crate::flow::u(b)) - 1).clamp(0, max) as usize;
                row += wxk * f64::from(self.height[r * n + c]);
            }
            sum += wzk * row;
        }
        sum
    }

    /// Bilinear sample of a cell-centred f32 field.
    fn lerp_field(&self, v: &[f32], x: f64, z: f64) -> f64 {
        let (r0, c0, r1, c1, fx, fz) = self.corners(x, z);
        let n = self.n;
        let at = |r: usize, c: usize| f64::from(v[r * n + c]);
        let a = at(r0, c0) + (at(r0, c1) - at(r0, c0)) * fx;
        let b = at(r1, c0) + (at(r1, c1) - at(r1, c0)) * fx;
        a + (b - a) * fz
    }

    /// The four cells around `(x, z)` and the blend fractions.
    fn corners(&self, x: f64, z: f64) -> (usize, usize, usize, usize, f64, f64) {
        let max = fu(self.n - 1);
        let gx = ((x + self.half) / self.cell - 0.5).clamp(0.0, max);
        let gz = ((z + self.half) / self.cell - 0.5).clamp(0.0, max);
        let (x0, z0) = (gx.floor(), gz.floor());
        let (c0, r0) = (x0 as usize, z0 as usize);
        (
            r0,
            c0,
            (r0 + 1).min(self.n - 1),
            (c0 + 1).min(self.n - 1),
            gx - x0,
            gz - z0,
        )
    }

    fn fine(&self, x: f64, z: f64, cand: &[u32]) -> Fine {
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
        let river = best.map(|(dist, id, t)| {
            let p = &d.pieces[id as usize];
            let w = p.width.0 + (p.width.1 - p.width.0) * t;
            (
                RiverHit {
                    d: dist,
                    half: w / 2.0,
                    surface: p.surface.0 + (p.surface.1 - p.surface.0) * t,
                },
                p.depth.0 + (p.depth.1 - p.depth.0) * t,
                bank(w),
            )
        });
        if let Some((hit, _, b)) = &river {
            calm *= smoothstep(hit.half, hit.half + b, hit.d);
        }
        let s = det.scale_m;
        let rock = smoothstep(0.45, 0.9, slope_c);
        let detail = det.amplitude_m * soft.fbm(x / s, z / s, 4)
            + det.rock_amplitude_m * rock * (rough.ridged(x / (0.6 * s), z / (0.6 * s), 4) - 0.4);
        let mut h = base + calm * detail;
        if let Some((hit, depth, b)) = &river {
            if hit.d < hit.half {
                let q = hit.d / hit.half;
                h = hit.surface - depth * (1.0 - q * q);
            } else {
                let t = smoothstep(hit.half, hit.half + b, hit.d);
                h = hit.surface + (h - hit.surface) * t + 0.6 * t * (1.0 - t);
            }
        }
        Fine {
            h,
            river: river.map(|(hit, _, _)| hit),
        }
    }

    /// Ground height at any world point, as chunk samples compute it.
    pub fn height_at(&self, x: f64, z: f64) -> f64 {
        let cand = self.pieces_in(x, z, x, z);
        self.fine(x, z, &cand).h
    }

    /// Chunk indices `lo..hi` covering the world along each axis.
    pub fn chunk_range(&self) -> (i32, i32) {
        let k = (self.half / CHUNK_SIZE) as i32;
        (-k, k)
    }

    /// Samples chunk `(cx, cz)`.
    pub fn chunk(&self, cx: i32, cz: i32) -> Chunk {
        let s = self.recipe.sample_m;
        let per = (CHUNK_SIZE / s) as usize;
        let side = per + 1;
        let ps = side + 2;
        let x0 = f64::from(cx) * CHUNK_SIZE;
        let z0 = f64::from(cz) * CHUNK_SIZE;
        let cand = self.pieces_in(x0 - s, z0 - s, x0 + CHUNK_SIZE + s, z0 + CHUNK_SIZE + s);
        // Padded positions: index k sits at origin + (k - 1) * s, exactly.
        let pos = |k: usize| fu(k) * s - s;
        let mut fine = Vec::with_capacity(ps * ps);
        for j in 0..ps {
            for i in 0..ps {
                fine.push(self.fine(x0 + pos(i), z0 + pos(j), &cand));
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
                let n = self.n;
                let cells = [r0 * n + c0, r0 * n + c1, r1 * n + c0, r1 * n + c1];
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
                let layers = [
                    (Surface::Bed, bed),
                    (Surface::Lava, smoothstep(0.35, 0.6, lava + 0.15 * n1)),
                    (
                        Surface::Ash,
                        smoothstep(0.2, 0.6, self.lerp_field(&d.ash, x, z) + 0.15 * n2)
                            * (1.0 - smoothstep(0.9, 1.3, slope)),
                    ),
                    (Surface::Sand, sand),
                    (
                        Surface::Snow,
                        smoothstep(snow + 1.5, snow - 1.5, temp + 2.0 * n1)
                            * (1.0 - smoothstep(0.9, 1.4, slope)),
                    ),
                    (Surface::Rock, smoothstep(0.7, 1.0, slope + 0.1 * n1)),
                    (
                        Surface::Scree,
                        smoothstep(0.45, 0.7, slope) * smoothstep(0.5, 0.8, slope_c),
                    ),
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
