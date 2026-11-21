use oxel_core::glam::{DVec2, DVec3};
use oxel_core::water::{Area, Water, WaterBody, WaterLook, WaterWaveKind, WaterWaves};

use super::{WaterVertex, vertex};

const CELL: f64 = 8.0;

pub(crate) fn mesh_center(eye: DVec3) -> DVec2 {
    (DVec2::new(eye.x, eye.z) / CELL).round() * CELL
}

#[derive(Clone, Copy)]
pub(super) struct Vertex {
    pub pos: DVec3,
    pub uv: DVec2,
    pub normal: DVec3,
    pub tangent: DVec2,
}

impl Vertex {
    pub fn pool(pos: DVec3) -> Self {
        Self {
            pos,
            uv: DVec2::ZERO,
            normal: DVec3::Y,
            tangent: DVec2::X,
        }
    }
}

fn range(waves: WaterWaves) -> f64 {
    // Add room for the eye's full travel within the snapped mesh tile.
    match waves.kind {
        WaterWaveKind::Ocean => 112.0 + CELL,
        WaterWaveKind::Lake => 42.0 + CELL,
        WaterWaveKind::River => 48.0 + CELL,
    }
}

// Split an edge from its endpoints alone. Neighboring triangles then split
// their shared edge identically even if their other edges have different LOD.
pub(super) fn triangle(
    vertices: [Vertex; 3],
    center: DVec2,
    waves: Option<WaterWaves>,
    emit: &mut impl FnMut(Vertex),
) {
    let split = waves.and_then(|w| {
        (0..3)
            .filter_map(|i| {
                let a = vertices[i].pos;
                let b = vertices[(i + 1) % 3].pos;
                let a = DVec2::new(a.x, a.z);
                let b = DVec2::new(b.x, b.z);
                let len = a.distance(b);
                let distance = center.distance(center.clamp(a.min(b), a.max(b)));
                (len > 0.8 && distance <= range(w) + len).then_some((i, len))
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))
    });
    if let Some((i, _)) = split {
        let [a, b, c] = [vertices[i], vertices[(i + 1) % 3], vertices[(i + 2) % 3]];
        let mid = Vertex {
            pos: (a.pos + b.pos) * 0.5,
            uv: (a.uv + b.uv) * 0.5,
            normal: (a.normal + b.normal) * 0.5,
            tangent: (a.tangent + b.tangent) * 0.5,
        };
        triangle([a, mid, c], center, waves, emit);
        triangle([mid, b, c], center, waves, emit);
    } else {
        vertices.into_iter().for_each(emit);
    }
}

pub(super) fn rect_edges(water: &Water, looks: &[WaterLook]) -> [Vec<f64>; 2] {
    let mut axes = [Vec::new(), Vec::new()];
    for (body, look) in water.bodies.iter().zip(looks) {
        if let WaterBody::Pool(pool) = body
            && look.waves.is_some_and(|w| w.amplitude > 0.0)
            && let Area::Rect { min, max } | Area::TerrainRect { min, max } = pool.area
        {
            axes[0].extend([min.x, max.x]);
            axes[1].extend([min.y, max.y]);
        }
    }
    for axis in &mut axes {
        axis.sort_unstable_by(f64::total_cmp);
        axis.dedup();
    }
    axes
}

pub(super) fn pool_grid(
    out: &mut Vec<WaterVertex>,
    [min, max]: [DVec2; 2],
    height: f64,
    eye: DVec3,
    center: DVec2,
    look: WaterLook,
    rect_edges: &[Vec<f64>; 2],
) {
    let distance = range(look.waves.expect("the pool grid is used for waves"));
    let lo = min.max(center - distance);
    let hi = max.min(center + distance);
    let mut quad = |a: DVec2, b: DVec2| {
        let [a, b, c, d] = [a, DVec2::new(b.x, a.y), b, DVec2::new(a.x, b.y)].map(|p| {
            vertex(
                Vertex::pool(DVec3::new(p.x, height, p.y)),
                eye,
                -1.0,
                look,
                0.0,
            )
        });
        out.extend([a, c, b, a, d, c]);
    };
    if !lo.cmplt(hi).all() {
        quad(min, max);
        return;
    }
    // Outside the wave range the four strips share the flat edge of the grid.
    if min.y < lo.y {
        quad(min, DVec2::new(max.x, lo.y));
    }
    if hi.y < max.y {
        quad(DVec2::new(min.x, hi.y), max);
    }
    if min.x < lo.x {
        quad(DVec2::new(min.x, lo.y), DVec2::new(lo.x, hi.y));
    }
    if hi.x < max.x {
        quad(DVec2::new(hi.x, lo.y), DVec2::new(max.x, hi.y));
    }
    let axis = |lo: f64, hi: f64, edges: &[f64]| {
        let mut points = vec![lo, hi];
        for p in lo.ceil() as i64..=hi.floor() as i64 {
            points.push(p as f64);
        }
        // Include adjacent rectangle endpoints so borders can be stitched
        // even when the generator's world cell is not a whole metre.
        let first = edges.partition_point(|&v| v <= lo);
        let last = edges.partition_point(|&v| v < hi);
        points.extend_from_slice(&edges[first..last]);
        points.sort_unstable_by(f64::total_cmp);
        points.dedup();
        points
    };
    let xs = axis(lo.x, hi.x, &rect_edges[0]);
    let zs = axis(lo.y, hi.y, &rect_edges[1]);
    for z in zs.windows(2) {
        for x in xs.windows(2) {
            quad(DVec2::new(x[0], z[0]), DVec2::new(x[1], z[1]));
        }
    }
}

pub(crate) fn ocean_grid(level: f64, look: WaterLook) -> (Vec<WaterVertex>, Vec<u32>) {
    const HORIZON: f64 = 1_000_000.0;
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut push = |p: DVec2| {
        let i = u32::try_from(vertices.len()).expect("ocean grid fits u32");
        vertices.push(vertex(
            Vertex::pool(DVec3::new(p.x, level, p.y)),
            DVec3::ZERO,
            -4.0,
            look,
            0.0,
        ));
        i
    };
    if look.waves.is_none_or(|w| w.amplitude <= 0.0) {
        let [a, b, c, d] = [
            (-HORIZON, -HORIZON),
            (HORIZON, -HORIZON),
            (HORIZON, HORIZON),
            (-HORIZON, HORIZON),
        ]
        .map(|(x, z)| push(DVec2::new(x, z)));
        // Calm fields retain the original world-centred surface.
        for v in &mut vertices {
            v.depth = 200.0;
        }
        return (vertices, vec![a, c, b, a, d, c]);
    }
    let (mut inner, mut radius, mut step) = (0.0, 16.0, 0.5);
    for _ in 0..4 {
        let start = push(DVec2::splat(-radius));
        let cells = (2.0 * radius / step) as u32;
        for z in 0..=cells {
            for x in 0..=cells {
                if x != 0 || z != 0 {
                    push(DVec2::new(f64::from(x), f64::from(z)) * step - radius);
                }
            }
        }
        let index = |x, z| start + z * (cells + 1) + x;
        for z in 0..cells {
            for x in 0..cells {
                let min = DVec2::new(f64::from(x), f64::from(z)) * step - radius;
                let max = min + step;
                if inner > 0.0
                    && min.cmpge(DVec2::splat(-inner)).all()
                    && max.cmple(DVec2::splat(inner)).all()
                {
                    continue;
                }
                let corners = [
                    index(x, z),
                    index(x, z + 1),
                    index(x + 1, z + 1),
                    index(x + 1, z),
                ];
                let mut mids = [None; 4];
                if inner > 0.0 {
                    let half = step * 0.5;
                    if min.y >= -inner && max.y <= inner {
                        if min.x == inner {
                            mids[0] = Some(DVec2::new(min.x, min.y + half));
                        }
                        if max.x == -inner {
                            mids[2] = Some(DVec2::new(max.x, min.y + half));
                        }
                    }
                    if min.x >= -inner && max.x <= inner {
                        if max.y == -inner {
                            mids[1] = Some(DVec2::new(min.x + half, max.y));
                        }
                        if min.y == inner {
                            mids[3] = Some(DVec2::new(min.x + half, min.y));
                        }
                    }
                }
                let [a, b, c, d] = corners;
                if mids.iter().all(Option::is_none) {
                    indices.extend([a, b, c, a, c, d]);
                } else {
                    let center = push((min + max) * 0.5);
                    for (i, mid) in mids.into_iter().enumerate() {
                        let a = corners[i];
                        let b = corners[(i + 1) % 4];
                        if let Some(p) = mid {
                            let m = push(p);
                            indices.extend([center, a, m, center, m, b]);
                        } else {
                            indices.extend([center, a, b]);
                        }
                    }
                }
            }
        }
        inner = radius;
        radius *= 2.0;
        step *= 2.0;
    }
    // Connect every outer grid edge to the flat horizon as four fans.
    let rotate = |p: DVec2| p.perp();
    let mut side = [DVec2::new(-inner, inner), DVec2::new(inner, inner)];
    let mut far = [DVec2::new(-HORIZON, HORIZON), DVec2::splat(HORIZON)];
    let segments = (4.0 * inner / step) as u32;
    for _ in 0..4 {
        let start = push(far[0]);
        let end = push(far[1]);
        let mut prev = push(side[0]);
        for i in 1..=segments {
            let next = push(side[0].lerp(side[1], f64::from(i) / f64::from(segments)));
            indices.extend([start, next, prev]);
            prev = next;
        }
        indices.extend([start, end, prev]);
        side = side.map(rotate);
        far = far.map(rotate);
    }
    (vertices, indices)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lake_rectangles_share_vertices_under_waves() {
        let a = DVec2::new(-8.5, -6.25);
        let b = DVec2::new(2.25, 6.5);
        let c = DVec2::new(2.25, -3.5);
        let d = DVec2::new(9.0, 5.5);
        let water = Water {
            bodies: [[a, b], [c, d]]
                .into_iter()
                .map(|[min, max]| {
                    WaterBody::Pool(oxel_core::water::Pool {
                        area: Area::TerrainRect { min, max },
                        surface: 2.0,
                    })
                })
                .collect(),
        };
        let look = WaterLook {
            waves: Some(WaterWaves::LAKE),
            ..Default::default()
        };
        let edges = rect_edges(&water, &[look; 2]);
        let seam = |bounds| {
            let mut vertices = Vec::new();
            pool_grid(
                &mut vertices,
                bounds,
                2.0,
                DVec3::ZERO,
                DVec2::ZERO,
                look,
                &edges,
            );
            let mut border = vertices
                .into_iter()
                .filter_map(|v| {
                    (v.pos[0] == 2.25 && (-3.5..=5.5).contains(&v.pos[2])).then_some(v.pos[2])
                })
                .collect::<Vec<_>>();
            border.sort_unstable_by(f32::total_cmp);
            border.dedup();
            border
        };
        let shared = seam([a, b]);
        assert_eq!(shared.len(), 11);
        assert_eq!(shared, seam([c, d]));
    }

    #[test]
    fn river_subdivision_preserves_the_shared_shading_frame() {
        let a = Vertex::pool(DVec3::ZERO);
        let mut b = Vertex::pool(DVec3::new(0.0, 0.25, 6.0));
        b.uv = DVec2::new(0.4, 6.0);
        b.normal = DVec3::new(-0.1, 1.0, 0.0).normalize();
        b.tangent = DVec2::new(1.0, 0.25).normalize();
        let seam = |vertices| {
            let mut result = Vec::<Vertex>::new();
            triangle(vertices, DVec2::ZERO, Some(WaterWaves::RIVER), &mut |v| {
                if v.pos.x == 0.0 {
                    result.push(v);
                }
            });
            result.sort_unstable_by(|a, b| a.pos.z.total_cmp(&b.pos.z));
            result.dedup_by(|a, b| a.pos == b.pos);
            result
        };
        let left = seam([a, b, Vertex::pool(DVec3::new(-2.0, 0.0, 1.0))]);
        let right = seam([b, a, Vertex::pool(DVec3::new(9.0, 0.0, 3.0))]);
        assert_eq!(left.len(), 9);
        assert_eq!(left.len(), right.len());
        for (a, b) in left.into_iter().zip(right) {
            assert_eq!(a.pos, b.pos);
            assert_eq!(a.uv, b.uv);
            assert_eq!(a.normal, b.normal);
            assert_eq!(a.tangent, b.tangent);
        }
    }

    #[test]
    fn all_ocean_ring_edges_are_stitched_to_the_horizon() {
        let look = WaterLook {
            waves: Some(WaterWaves::OCEAN),
            ..WaterLook::default()
        };
        let (vertices, indices) = ocean_grid(0.0, look);
        // Coordinates are multiples of a quarter metre and the range is
        // bounded, so integer keys preserve exact shared-edge positions.
        let mut edges = std::collections::BTreeMap::new();
        for triangle in indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|i| {
                let p = vertices[i as usize].pos;
                [(p[0] * 4.0) as i32, (p[2] * 4.0) as i32]
            });
            assert!(
                (i64::from(b[0] - a[0]) * i64::from(c[1] - a[1])
                    - i64::from(b[1] - a[1]) * i64::from(c[0] - a[0]))
                    < 0
            );
            for (v, w) in [(a, b), (b, c), (c, a)] {
                let (edge, sign) = if v < w { ((v, w), 1) } else { ((w, v), -1) };
                let (count, winding) = edges.entry(edge).or_insert((0, 0));
                *count += 1;
                *winding += sign;
            }
        }
        let mut open = 0;
        for ((v, w), (count, winding)) in edges {
            if count == 1 {
                open += 1;
                assert!(
                    v.into_iter()
                        .zip(w)
                        .any(|(a, b)| a == b && a.abs() == 4_000_000)
                );
            } else {
                assert_eq!((count, winding), (2, 0), "edge {v:?} to {w:?}");
            }
        }
        assert_eq!(open, 4);
    }
}
