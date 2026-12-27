//! Adaptive columns in a tangent chart. The directory stays fixed while the
//! pages change. A column extends down through the solid planet.
use crate::surface::{Page, Pages};

pub const HORIZON_WGSL: &str = include_str!("horizon.wgsl");

/// First fine cell and stride, in the generator's integer coordinate system.
#[derive(Clone, Copy, Debug)]
pub struct Tile {
    pub first: [i128; 2],
    pub step: u32,
}
impl Tile {
    pub fn cell(self, x: u32, y: u32) -> [i128; 2] {
        [0, 1].map(|i| self.first[i] + i128::from([x, y][i]) * i128::from(self.step))
    }
    /// Sample the same lattice at every scale. The low bit tags open water.
    pub fn generate(self, mut read: impl FnMut([i128; 2]) -> (f32, bool)) -> Page {
        std::array::from_fn(|k| {
            let (height, water) = read(self.cell(k as u32 % 16, k as u32 / 16));
            assert!(height.is_finite());
            height.to_bits() & !1 | u32::from(water)
        })
    }
}

/// Width is the narrowest requested pixel cone. Both eye and input rays use
/// metres relative to the corner of the integer anchor.
pub struct Horizon {
    nodes: Vec<[u32; 8]>,
    tiles: Vec<Tile>,
}
impl Horizon {
    /// The upper and lower bounds in metres must enclose every surface in
    /// [lo, hi) including curvature. `visible` may cull outside a view only.
    pub fn new(
        anchor: [i128; 2],
        pitch: f32,
        radius_log2: u32,
        eye: [f32; 3],
        width: f32,
        bounds: impl FnMut([i128; 2], [i128; 2]) -> [f32; 2],
        visible: impl Fn([f32; 2], [f32; 2]) -> bool,
    ) -> Self {
        Self::cover(anchor, pitch, radius_log2, [eye; 2], width, bounds, visible)
    }

    /// Build one directory for a moving observer. Select page pitch from
    /// the closest point of the eye box, sample pitch from each actual ray.
    pub fn cover(
        anchor: [i128; 2],
        pitch: f32,
        radius_log2: u32,
        eyes: [[f32; 3]; 2],
        width: f32,
        mut bounds: impl FnMut([i128; 2], [i128; 2]) -> [f32; 2],
        visible: impl Fn([f32; 2], [f32; 2]) -> bool,
    ) -> Self {
        assert!((0..3).all(|k| eyes[0][k] <= eyes[1][k]));
        assert!((4..=23).contains(&radius_log2) && pitch > 0. && width > 0.);
        let radius = 1i32 << radius_log2;
        let mut nodes = vec![[0; 8]];
        let mut tiles = vec![];
        let mut pending = vec![(0, [-radius; 2], (radius * 2) as u32)];
        while let Some((index, xy, span)) = pending.pop() {
            let low = xy.map(|v| v as f32 * pitch);
            let high = xy.map(|v| (v + span as i32) as f32 * pitch);
            if !visible(low, high) {
                continue;
            }
            let first = [0, 1].map(|i| anchor[i] + i128::from(xy[i]));
            let [min, max] = bounds(first, first.map(|v| v + i128::from(span)));
            assert!(min <= max);
            let step = span / 16;
            let gap2 = |i: usize, a: f32, b: f32| {
                let gap = (a - eyes[1][i]).max(eyes[0][i] - b).max(0.);
                gap * gap
            };
            let dist2 = gap2(0, low[0], high[0]) + gap2(1, low[1], high[1]) + gap2(2, min, max);
            let dx = step as f32 * pitch;
            let (child, id) = if step > 1 && dx * dx > dist2 * width * width {
                let next = nodes.len();
                nodes.extend([[0; 8]; 4]);
                for q in 0..4 {
                    let corner = [0, 1].map(|i| xy[i] + ((q >> i) & 1) as i32 * (span / 2) as i32);
                    pending.push((next + q, corner, span / 2));
                }
                (next as u32, 0)
            } else {
                tiles.push(Tile { first, step });
                (0, tiles.len() as u32)
            };
            nodes[index] = [
                (xy[0] as f32).to_bits(),
                (xy[1] as f32).to_bits(),
                pitch.to_bits(),
                child,
                min.to_bits(),
                max.to_bits(),
                step,
                id,
            ];
        }
        Self { nodes, tiles }
    }
    pub fn tiles(&self) -> &[Tile] {
        &self.tiles
    }
    pub fn nodes(&self) -> &[[u32; 8]] {
        &self.nodes
    }

    /// Measure a bounds-only index against the best possible bounds for
    /// these samples. Use only on a frozen working set, never after edits.
    pub fn tighten(&mut self, pages: &Pages) -> (usize, f64) {
        let mut count = 0;
        let mut excess = 0.;
        for i in (0..self.nodes.len()).rev() {
            let n = self.nodes[i];
            if n[6] == 0 {
                continue;
            }
            let mut lo = f32::INFINITY;
            let mut hi = f32::NEG_INFINITY;
            if n[3] != 0 {
                for c in &self.nodes[n[3] as usize..n[3] as usize + 4] {
                    if c[6] != 0 {
                        lo = lo.min(f32::from_bits(c[4]));
                        hi = hi.max(f32::from_bits(c[5]));
                    }
                }
                if lo > hi {
                    continue;
                }
            } else {
                let p = pages.offset(n[7] - 1);
                if p == 0 {
                    continue;
                }
                for &v in &pages.words()[p..p + 256] {
                    let z = f32::from_bits(v & !1);
                    lo = lo.min(z);
                    hi = hi.max(z);
                }
                let [a, b] = [n[4], n[5]].map(f32::from_bits);
                assert!(
                    a <= lo && hi <= b,
                    "tile {:?}: {lo}..{hi} outside {a}..{b}",
                    self.tiles[(n[7] - 1) as usize]
                );
                excess += f64::from((b - hi) + (lo - a));
                count += 1;
            }
            self.nodes[i][4] = lo.to_bits();
            self.nodes[i][5] = hi.to_bits();
        }
        (count, excess / count.max(1) as f64)
    }

    /// Input: local eye, width, direction, far in metres. Output: one-based
    /// tile, local x/y, material, distance bits, fine-cell stride, nearest
    /// missing tile (one-based), node tests and samples packed in two u16s.
    pub fn walk(&self, pages: &Pages, r: [f32; 8]) -> [u32; 8] {
        self.visit(pages, r, |_| {})
    }

    /// As walk, also report every resident tile read so the next picture
    /// can protect intervening pages as well as the final hit.
    pub fn visit(&self, pages: &Pages, r: [f32; 8], mut used: impl FnMut(u32)) -> [u32; 8] {
        let mut out = [0; 8];
        let length = (r[4] * r[4] + r[5] * r[5] + r[6] * r[6]).sqrt();
        let order = u32::from(r[4] < 0.) | u32::from(r[5] < 0.) << 1;
        let mut stack = [0u32; 64];
        let mut size = 1;
        let words = pages.words();
        while size > 0 {
            size -= 1;
            let node = self.nodes[stack[size] as usize];
            if node[6] == 0 {
                continue;
            }
            if out[7] >> 16 < 65535 {
                out[7] += 65536;
            }
            let [x, y, pitch, _, _, high, _, _] = node.map(f32::from_bits);
            // Compute a shared plane only once in integer lattice units.
            let base = [x, y];
            let dx = pitch * node[6] as f32;
            let plane = |k: usize, i: i32| (base[k] + (i * node[6] as i32) as f32) * pitch;
            let (mut near, mut far) = (0f32, r[7] / length);
            for k in 0..2 {
                let low = plane(k, 0);
                let upper = plane(k, 16);
                let d = r[k + 4];
                if d == 0. {
                    if r[k] < low || r[k] >= upper {
                        far = 0.;
                    }
                } else {
                    let a = (low - r[k]) / d;
                    let b = (upper - r[k]) / d;
                    near = near.max(a.min(b));
                    far = far.min(a.max(b));
                }
            }
            let horizontal_entry = near;
            if r[6] < 0. {
                near = near.max((high - r[2]) / r[6]);
            } else if r[6] > 0. {
                far = far.min((high - r[2]) / r[6]);
            } else if r[2] > high {
                continue;
            }
            if near >= far {
                continue;
            }
            if node[3] != 0 {
                for q in (0..4).rev() {
                    stack[size] = node[3] + (q ^ order);
                    size += 1;
                }
                continue;
            }
            let id = node[7];
            let p = pages.offset(id - 1);
            if p == 0 {
                out[6] = id;
                return out;
            }
            used(id - 1);
            let mut s = 1;
            while s < 16 && (2 * s) as f32 * dx <= horizontal_entry * length * r[3] {
                s *= 2;
            }
            let edge = s as f32 * dx;
            let cells = 16 / s;
            let mut ij = [0i32; 2];
            let mut next = [f32::INFINITY; 2];
            for k in 0..2 {
                let d = r[k + 4];
                let coord = ((r[k] - plane(k, 0)) + near * d) / edge;
                let cell = if d < 0. {
                    coord.ceil() as i32 - 1
                } else {
                    coord.floor() as i32
                };
                ij[k] = cell.clamp(0, cells - 1);
                if d != 0. {
                    next[k] = (plane(k, (ij[k] + i32::from(d > 0.)) * s) - r[k]) / d;
                }
            }
            loop {
                let end = far.min(next[0]).min(next[1]);
                let [u, v] = ij.map(|i| (i * s) as u32);
                if out[7] & 65535 < 65535 {
                    out[7] += 1;
                }
                let w = words[p + (u + v * 16) as usize];
                let top = f32::from_bits(w & !1);
                let hit = if r[6] < 0. {
                    near.max((top - r[2]) / r[6])
                } else if r[2] + near * r[6] <= top {
                    near
                } else {
                    far
                };
                if hit < end {
                    out[..6].copy_from_slice(&[
                        id,
                        u,
                        v,
                        if w & 1 == 1 { 255 } else { 1 },
                        (hit * length).to_bits(),
                        node[6] * s as u32,
                    ]);
                    return out;
                }
                if end >= far {
                    break;
                }
                near = near.max(end);
                // Step both axes at corners, with no distance epsilon.
                for k in 0..2 {
                    if next[k] <= end {
                        let d = r[k + 4];
                        ij[k] += if d > 0. { 1 } else { -1 };
                        next[k] = (plane(k, (ij[k] + i32::from(d > 0.)) * s) - r[k]) / d;
                    }
                }
                if ij.iter().any(|&i| i < 0 || i >= cells) {
                    break;
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_entire_eye_track_keeps_fine_pages_and_known_sky() {
        let eyes = [[-480., 0., 1.], [480., 0., 3.]];
        let chart = Horizon::cover([0; 2], 1., 10, eyes, 0.0625, |_, _| [-1., 1.], |_, _| true);
        let mut pages = Pages::with_limit(3, chart.tiles().len());
        for x in [-480., 0., 480.] {
            let sky = [x, 0., 2., 0.0625, 1., 0., 0., 200.];
            let clear = chart.visit(&pages, sky, |_| panic!("sky read a page"));
            assert_eq!((clear[0], clear[6], clear[7]), (0, 0, 1 << 16));
            let ground = [x, 0., 2., 0.0625, 0., 0., -1., 5.];
            let cold = chart.walk(&pages, ground);
            assert_eq!(cold[0], 0);
            let id = cold[6] - 1;
            let tile = chart.tiles()[id as usize];
            assert_eq!(tile.step, 1);
            pages.install(id, &tile.generate(|_| (0., false))).unwrap();
            let hot = chart.walk(&pages, ground);
            assert_eq!((hot[0], hot[4], hot[6]), (id + 1, 2f32.to_bits(), 0));
        }
    }

    #[test]
    fn wide_ray_reads_more_than_one_pitch_in_a_single_walk() {
        let mut view = Horizon::new(
            [0; 2],
            1.,
            10,
            [0., 0., 10.],
            0.0625,
            |_, _| [-1., 12.],
            |_, _| true,
        );
        let mut pages = Pages::with_limit(view.tiles().len(), view.tiles().len());
        for (id, tile) in view.tiles().iter().enumerate() {
            pages
                .install(id as u32, &tile.generate(|_| (0., false)))
                .unwrap();
        }
        let mut levels = std::collections::BTreeSet::new();
        let ray = [0., 0., 10., 0.0625, 1., 0., -0.05, 500.];
        let hit = view.visit(&pages, ray, |id| {
            levels.insert(view.tiles()[id as usize].step);
        });
        assert_ne!(hit[0], 0);
        assert!(levels.contains(&1) && levels.len() >= 3 && hit[5] >= 4);
        let (loaded, excess) = view.tighten(&pages);
        assert_eq!((loaded, excess), (view.tiles().len(), 13.));
        assert_eq!(hit[..7], view.walk(&pages, ray)[..7]);
    }
}
