//! The loaded arc can bend over terrain creases. On the rigid arc the
//! original positions, normals and UVs are affine over each imported face.
use super::pickup::{Pickup, Point};
use glam::{Quat, Vec3};
use std::{collections::HashMap, ops::Range};

const SECTORS: usize = 16;
type Triangle = [u32; 3];

#[derive(Clone, Copy)]
struct Bounds {
    low: Vec3,
    high: Vec3,
}
impl Bounds {
    fn min_dot(&self, axis: Vec3) -> f32 {
        let corner = Vec3::select(axis.cmplt(Vec3::ZERO), self.high, self.low);
        corner.dot(axis)
    }
}

pub struct Wheel {
    sectors: [Bounds; SECTORS],
    reach: f32,
}

impl Default for Wheel {
    fn default() -> Self {
        Self {
            sectors: [Bounds {
                low: Vec3::INFINITY,
                high: Vec3::NEG_INFINITY,
            }; SECTORS],
            reach: 0.,
        }
    }
}

/// Longest edge of refined rubber in metres, finest first. Each one is made of
/// the same midpoints as the next, so a level only leaves some out.
pub const EDGES: [f32; 3] = [FINEST, 2. * FINEST, 4. * FINEST];
const FINEST: f32 = oxel_ground::CELL as f32 / 34.;

/// The refinement whose edges stay under two pixels.
pub fn level(pixel_m: f32) -> usize {
    EDGES.iter().rposition(|e| *e <= 2. * pixel_m).unwrap_or(0)
}

// Start of each group in the index buffer, per level of refinement. Grouping
// before subdivision keeps the angular extent of every piece fixed through all
// of them.
#[derive(Clone)]
pub struct Arcs([[[u32; SECTORS + 1]; 2]; EDGES.len()]);
impl Arcs {
    pub fn ranges(
        &self,
        level: usize,
        mask: u16,
        original: &Range<u32>,
        mut emit: impl FnMut(Range<u32>, bool),
    ) {
        if mask == 0 {
            emit(original.clone(), false);
            return;
        }
        let mut first = 0;
        while first < SECTORS {
            let dense = ((mask >> first) & 1) as usize;
            let mut end = first + 1;
            while end < SECTORS && ((mask >> end) & 1) as usize == dense {
                end += 1;
            }
            let row = &self.0[level][dense];
            if row[first] < row[end] {
                emit(row[first]..row[end], dense == 1);
            }
            first = end;
        }
    }
}

impl Wheel {
    pub fn radius(&self) -> f32 {
        self.reach
    }
    // Only skip refinement where even the most exposed point cannot
    // trigger any of rubber_point's swelling, plane or ground responses.
    pub fn loaded(
        &self,
        rotation: Quat,
        offset: [f32; 4],
        planes: [[f32; 4]; 2],
        top: Option<f32>,
    ) -> u16 {
        let Some(top) = top else { return u16::MAX };
        if !top.is_finite()
            || !rotation.is_finite()
            || !offset.iter().all(|x| x.is_finite())
            || offset[3] <= 0.
            || !planes.iter().flatten().all(|x| x.is_finite())
        {
            return u16::MAX;
        }
        let inv = rotation.conjugate();
        let scale = offset[3];
        let down = inv * Vec3::Y;
        let supports = planes.map(|a| (inv * Vec3::from_slice(&a), a[3]));
        let mut mask = 0;
        for (i, sector) in self.sectors.iter().enumerate() {
            let floor = sector.min_dot(down) * scale + offset[1];
            let clear = floor - top > 1e-4
                && supports.iter().all(|&(n, d)| {
                    let reach = -sector.min_dot(n) * scale + 1e-4;
                    n == Vec3::ZERO || (reach < d && reach < 0.18 * scale)
                });
            if !clear {
                mask |= 1 << i;
            }
        }
        mask
    }
}

impl Pickup {
    pub fn refine_rubber(&mut self) {
        let mut edges = HashMap::new();
        let mut pending = vec![];
        for part in self.pieces.iter_mut().filter(|p| p.wheel) {
            let ids = &self.indices[part.original.start as usize..part.original.end as usize];
            if !matches!(
                self.points[ids[0] as usize].finish[3] as u32,
                19 | 20 | 48 | 49
            ) {
                continue;
            }
            let mut arcs: [Vec<Triangle>; SECTORS] = std::array::from_fn(|_| vec![]);
            for &tri in ids.as_chunks::<3>().0 {
                let pos = tri.map(|j| Vec3::from(self.points[j as usize].position));
                let mid = pos[0] + pos[1] + pos[2];
                let angle = mid.z.atan2(mid.y) / std::f32::consts::TAU;
                let k = ((angle.rem_euclid(1.) * SECTORS as f32) as usize) % SECTORS;
                let sector = &mut self.wheel.sectors[k];
                for v in pos {
                    sector.low = sector.low.min(v);
                    sector.high = sector.high.max(v);
                    self.wheel.reach = self.wheel.reach.max(v.length());
                }
                arcs[k].push(tri);
            }
            let mut groups = Arcs([[[0; SECTORS + 1]; 2]; EDGES.len()]);
            for (rows, longest) in groups.0.iter_mut().zip(EDGES) {
                for (dense, bounds) in rows.iter_mut().enumerate() {
                    for (k, arc) in arcs.iter().enumerate() {
                        bounds[k] = self.indices.len() as u32;
                        pending.extend(arc.iter().map(|&tri| (tri, [true; 3])));
                        split(
                            &mut self.points,
                            &mut self.indices,
                            &mut edges,
                            &mut pending,
                            longest,
                            dense != 0,
                        );
                    }
                    bounds[SECTORS] = self.indices.len() as u32;
                }
            }
            part.indices = groups.0[0][1][0]..groups.0[0][1][SECTORS];
            part.arcs = Some(Box::new(groups));
        }
    }
}

// Every original edge keeps the same fine subdivisions across neighbouring
// sectors, material changes and UV seams. Only interior diagonals can relax.
fn split(
    points: &mut Vec<Point>,
    indices: &mut Vec<u32>,
    edges: &mut HashMap<(u32, u32), u32>,
    pending: &mut Vec<(Triangle, [bool; 3])>,
    edge: f32,
    dense: bool,
) {
    while let Some((mut tri, mut border)) = pending.pop() {
        let pos = tri.map(|j| Vec3::from(points[j as usize].position));
        let lengths = [0, 1, 2].map(|i| {
            let a = pos[i];
            let b = pos[(i + 1) % 3];
            let r = |v: Vec3| v.y * v.y + v.z * v.z;
            let outer = r(a).max(r(b));
            let scale = if outer < 0.266 * 0.266 {
                0.
            } else if outer < 0.390 * 0.390 {
                0.16
            } else {
                1.
            };
            let weight = if dense || border[i] { 1. } else { 1. / 64. };
            a.distance_squared(b) * scale * weight
        });
        let k = if lengths[1].max(lengths[2]) <= lengths[0] {
            0
        } else if lengths[1] >= lengths[2] {
            1
        } else {
            2
        };
        if lengths[k] <= edge * edge {
            indices.extend(tri);
            continue;
        }
        tri.rotate_left(k);
        border.rotate_left(k);
        let [a, b, c] = tri;
        let mid = *edges.entry((a.min(b), a.max(b))).or_insert_with(|| {
            let (mut v, w) = (points[a as usize], points[b as usize]);
            v.position = std::array::from_fn(|i| (v.position[i] + w.position[i]) * 0.5);
            v.normal = std::array::from_fn(|i| (v.normal[i] + w.normal[i]) * 0.5);
            v.uv = std::array::from_fn(|i| (v.uv[i] + w.uv[i]) * 0.5);
            points.push(v);
            points.len() as u32 - 1
        });
        let [ab, bc, ca] = border;
        pending.extend([
            ([a, mid, c], [ab, false, ca]),
            ([mid, b, c], [ab, bc, false]),
        ]);
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    // Any unmatched split leaves at least one extra oriented edge. Compare
    // every arc boundary independently, including UV and material seams.
    fn perimeter(faces: &[u32]) -> HashMap<(u32, u32), i32> {
        let mut edges = HashMap::new();
        for &[a, b, c] in faces.as_chunks::<3>().0 {
            for (i, j) in [(a, b), (b, c), (c, a)] {
                *edges.entry((i.min(j), i.max(j))).or_default() += if i < j { 1 } else { -1 };
            }
        }
        edges.retain(|_, n| *n != 0);
        edges
    }

    #[test]
    fn rigid_arc_and_loaded_arc_have_the_same_edges() -> anyhow::Result<()> {
        let pickup = Pickup::load()?;
        let mut counts = [[0usize; 2]; EDGES.len()];
        for arcs in pickup.pieces.iter().filter_map(|p| p.arcs.as_deref()) {
            for (rows, counts) in arcs.0.iter().zip(&mut counts) {
                for k in 0..SECTORS {
                    let [lo, hi] =
                        rows.map(|row| &pickup.indices[row[k] as usize..row[k + 1] as usize]);
                    assert!(perimeter(lo) == perimeter(hi), "unmatched edge on arc {k}");
                    counts[0] += lo.len() / 3;
                    counts[1] += hi.len() / 3;
                }
            }
        }
        eprintln!("Rigid and dense triangle counts per level: {counts:?}");
        assert!(counts.iter().all(|n| n[0] > 0 && n[0] < n[1]));
        assert!(counts.windows(2).all(|w| 3 * w[1][1] < w[0][1]));
        Ok(())
    }

    #[test]
    fn refined_edges_never_span_more_than_two_pixels_unless_nothing_is_finer() {
        for (pixel, expected) in [(1e-4, 0), (0.002, 0), (0.0042, 1), (0.0083, 2), (0.1, 2)] {
            assert_eq!(level(pixel), expected, "pixels of {pixel} m");
        }
    }

    #[test]
    fn ranges_match_the_mask_and_merge_neighbours() {
        let arcs = Arcs(std::array::from_fn(|level| {
            let shift = 1000 * level as u32;
            [
                std::array::from_fn(|k| shift + 3 * k as u32),
                std::array::from_fn(|k| shift + 48 + 6 * k as u32),
            ]
        }));
        let mut coarse = vec![];
        arcs.ranges(2, u16::MAX, &(0..0), |r, _| coarse.push(r));
        assert_eq!((coarse.len(), &coarse[0]), (1, &(2048..2144)));
        let ranges = |mask| {
            let mut out = vec![];
            arcs.ranges(0, mask, &(144..147), |r, dense| out.push((r, dense)));
            out
        };
        assert_eq!(ranges(0), [(144..147, false)]);
        assert_eq!(ranges(u16::MAX), [(48..144, true)]);
        assert_eq!(
            ranges(0xc003),
            [(48..60, true), (6..42, false), (132..144, true)]
        );
        let alternating = ranges(0x5555);
        assert_eq!(alternating.len(), 16);
        for (i, (r, dense)) in alternating.into_iter().enumerate() {
            assert_eq!(dense, i % 2 == 0);
            let row = arcs.0[0][usize::from(dense)];
            assert_eq!(r, row[i]..row[i + 1]);
        }
    }

    #[test]
    fn invalid_support_never_discards_a_dense_arc() -> anyhow::Result<()> {
        let wheel = Pickup::load()?.wheel;
        let q = Quat::IDENTITY;
        let hub = [0., 1., 0., 1.];
        let none = [[0.; 4]; 2];
        let flat = [0., 1., 0., 0.315];
        let ground = Some(0.);
        assert_eq!(wheel.loaded(q, hub, none, ground), 0);
        let signed = wheel.loaded(q, hub, [[0., 1., 0., -0.05], none[0]], ground);
        let ordinary = wheel.loaded(q, hub, [flat, none[0]], ground);
        assert!(signed.count_ones() > ordinary.count_ones());
        assert_eq!(wheel.loaded(q, hub, [none[0], flat], ground), ordinary);
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            for j in 0..4 {
                let mut support = flat;
                support[j] = bad;
                assert_eq!(wheel.loaded(q, hub, [none[0], support], ground), u16::MAX);
                let mut offset = hub;
                offset[j] = bad;
                assert_eq!(wheel.loaded(q, offset, none, ground), u16::MAX);
            }
            assert_eq!(wheel.loaded(q, hub, none, Some(bad)), u16::MAX);
        }
        for scale in [0., -1.0e-5, -1.] {
            assert_eq!(wheel.loaded(q, [0., 1., 0., scale], none, ground), u16::MAX);
        }
        Ok(())
    }

    #[test]
    fn every_simplified_triangle_stays_clear_of_both_contacts_and_the_ground() -> anyhow::Result<()>
    {
        let pickup = Pickup::load()?;
        let sectors = &pickup.wheel;
        assert_eq!(
            sectors.loaded(Quat::IDENTITY, [0., 0.4, 0., 1.], [[0.; 4]; 2], None),
            u16::MAX
        );
        let planes = [[0., 0.8, 0.6, 0.36], [0.6, 0.8, 0., 0.35]];
        for k in 0..16 {
            let q = Quat::from_rotation_z(0.35) * Quat::from_rotation_x(k as f32 * 0.421);
            let s = 0.95;
            let offset = [0., 0.41, 0., s];
            let top = 0.14;
            let mask = sectors.loaded(q, offset, planes, Some(top));
            assert_ne!(mask, 0);
            assert_ne!(mask, u16::MAX);
            for arcs in pickup.pieces.iter().filter_map(|p| p.arcs.as_deref()) {
                let rigid = arcs
                    .0
                    .iter()
                    .flat_map(|rows| rows[0].windows(2).enumerate());
                for (j, pair) in rigid {
                    if mask & (1 << j) != 0 {
                        continue;
                    }
                    for &i in &pickup.indices[pair[0] as usize..pair[1] as usize] {
                        let r = q * (Vec3::from(pickup.points[i as usize].position) * s);
                        assert!(r.y + offset[1] > top);
                        for p in planes {
                            let reach = -r.dot(Vec3::from_slice(&p));
                            assert!(reach < 0.18 * s && reach < p[3]);
                        }
                    }
                }
            }
        }
        Ok(())
    }
}
