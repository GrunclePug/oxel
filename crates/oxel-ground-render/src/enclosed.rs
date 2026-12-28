//! Exterior triangles of an opaque rigid shape. Keep the original indices for
//! glass, cutaways and views whose near plane can enter the shape.
use crate::SolidVertex;
use glam::{DVec3, Vec3};

const BLOCK: usize = 6 * 2 * 3;

/// Check the six quads of a block, in axis order, as made by the lab's
/// Shape::block. Matching the bounds alone would seal windows and open hulls.
fn block(indices: &[u32; BLOCK], at: impl Fn(u32) -> Vec3) -> Option<[Vec3; 2]> {
    // Opposite ends of the diagonals on the first two sides.
    let (low, high) = (at(indices[0]), at(indices[8]));
    if !low.cmplt(high).all() || !low.is_finite() || !high.is_finite() {
        return None;
    }
    for (side, face) in indices.as_chunks::<6>().0.iter().enumerate() {
        let axis = side / 2;
        let mut a = low;
        let mut c = high;
        a[axis] = [low, high][side % 2][axis];
        c[axis] = a[axis];
        let (mut b, mut d) = (a, c);
        let u = (axis + 1) % 3;
        std::mem::swap(&mut b[u], &mut d[u]);
        let corners = face.map(&at);
        if corners != [a, b, c, a, c, d] && corners != [a, d, c, a, c, b] {
            return None;
        }
    }
    Some([low, high])
}

fn degenerate([a, b, c]: [Vec3; 3]) -> bool {
    if a == b || b == c || c == a {
        return true;
    }
    // Products of f32 edges are exact in f64. Check the differences too:
    // rounding off a short edge of a long sliver must not erase it.
    let (u, v) = ((b - a).as_dvec3(), (c - a).as_dvec3());
    if u.cross(v) != DVec3::ZERO {
        return false;
    }
    let [a, b, c] = [a, b, c].map(|p| p.as_dvec3());
    a + u == b && b - u == a && a + v == c && c - v == a
}

/// Only use for opaque draws viewed from outside the entire shape.
/// Store the exterior first, then the rest. This needs only one index
/// buffer even when cameras disagree about which triangles to keep.
pub(crate) fn partition(vertices: &[SolidVertex], indices: &[u32]) -> (Vec<u32>, u32) {
    let (triangles, rest) = indices.as_chunks::<3>();
    if !rest.is_empty() || indices.iter().any(|&i| i as usize >= vertices.len()) {
        return (indices.to_vec(), indices.len() as u32);
    }
    let at = |i: u32| Vec3::from(vertices[i as usize].position);
    // Bound the pairwise work to small assemblies. Ships and other large
    // meshes get just the linear pass for collapsed triangles.
    let mut boxes = Vec::new();
    if indices.len() <= 128 * BLOCK {
        let mut tail = indices;
        while let Some((candidate, next)) = tail.split_first_chunk::<BLOCK>() {
            if let Some(bounds) = block(candidate, at) {
                boxes.push(((indices.len() - tail.len()) / 3, bounds));
                tail = next;
            } else {
                tail = &tail[3..];
            }
        }
    }
    let mut kept = Vec::with_capacity(indices.len());
    let mut inside = Vec::new();
    // At a shared end both blocks close the same rectangle. Restrict this
    // to certified faces, so paint or a sheet on the same plane survives.
    let mut joined = vec![false; if boxes.len() > 1 { triangles.len() } else { 0 }];
    if boxes.len() > 1 {
        for &(first, [low, high]) in &boxes {
            for axis in 0..3 {
                let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                for &(_, [other_low, other_high]) in &boxes {
                    if [u, v]
                        .into_iter()
                        .all(|k| low[k] == other_low[k] && high[k] == other_high[k])
                    {
                        for (side, touches) in
                            [low[axis] == other_high[axis], high[axis] == other_low[axis]]
                                .into_iter()
                                .enumerate()
                        {
                            if touches {
                                let start = first + axis * 4 + side * 2;
                                joined[start..start + 2].fill(true);
                            }
                        }
                    }
                }
            }
        }
    }
    for (i, triangle) in triangles.iter().enumerate() {
        let points = triangle.map(at);
        // A box is convex. Strict inclusion keeps seams and coplanar paint.
        if joined.get(i) == Some(&true)
            || degenerate(points)
            || boxes.iter().any(|&(_, [low, high])| {
                points
                    .iter()
                    .all(|p| low.cmplt(*p).all() && high.cmpgt(*p).all())
            })
        {
            inside.extend_from_slice(triangle);
            continue;
        }
        kept.extend_from_slice(triangle);
    }
    let outside = kept.len() as u32;
    kept.append(&mut inside);
    (kept, outside)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Mesh {
        vertices: Vec<SolidVertex>,
        indices: Vec<u32>,
    }

    impl Mesh {
        fn add(&mut self, position: [f32; 3]) -> u32 {
            let index = self.vertices.len() as u32;
            self.vertices.push(SolidVertex {
                position,
                ..Default::default()
            });
            index
        }

        // Separate vertices per side, like craft::Shape::block.
        fn plank(&mut self, low: [f32; 3], high: [f32; 3]) {
            for axis in 0..3 {
                for side in 0..2 {
                    let first = self.vertices.len() as u32;
                    for (a, b) in [(0, 0), (side, 1 - side), (1, 1), (1 - side, side)] {
                        let mut p = [low, high][side];
                        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                        p[u] = [low, high][a][u];
                        p[v] = [low, high][b][v];
                        self.add(p);
                    }
                    self.indices.extend([0, 1, 2, 0, 2, 3].map(|i| first + i));
                }
            }
        }

        fn exposed(&self) -> Vec<u32> {
            {
                let (mut all, n) = partition(&self.vertices, &self.indices);
                assert_eq!(all.len(), self.indices.len());
                all.truncate(n as usize);
                all
            }
        }
    }

    #[test]
    fn crate_corner_hides_just_the_end_of_the_beam() {
        // cargo::planks, half size (0.75, 0.55, 0.75), beam 0.0495 m.
        let mut mesh = Mesh::default();
        mesh.plank([-0.75, 0.451, 0.651], [0.75, 0.55, 0.75]);
        mesh.plank([0.6045, 0.4045, 0.6045], [0.753, 0.553, 0.753]);
        let mut expected = mesh.indices.clone();
        expected.drain(6..12);
        assert_eq!(mesh.exposed(), expected);
    }

    #[test]
    fn a_missing_or_repeated_half_face_leaves_a_window() {
        let mut mesh = Mesh::default();
        mesh.plank([-1.; 3], [1.; 3]);
        mesh.plank([-2.; 3], [2.; 3]);
        assert_eq!(mesh.exposed(), mesh.indices[BLOCK..]);
        mesh.indices.copy_within(BLOCK..BLOCK + 3, BLOCK + 3);
        assert_eq!(mesh.exposed(), mesh.indices);
        mesh.indices.drain(BLOCK..BLOCK + 3);
        assert_eq!(mesh.exposed(), mesh.indices);
    }

    #[test]
    fn keep_partial_intersections_and_paint_on_a_surface() {
        let mut mesh = Mesh::default();
        mesh.plank([-1.; 3], [1.; 3]);
        let [a, b, c, d, e, f] = [
            [0., 0., 0.],
            [0., 0.5, 0.],
            [2., 0., 0.],
            [1., 0., 0.],
            [1., 1., 0.],
            [1., 1., 1.],
        ]
        .map(|p| mesh.add(p));
        mesh.indices.extend([a, b, c, a, b, d, d, e, f]);
        assert_eq!(mesh.exposed(), mesh.indices);
    }

    #[test]
    fn remove_only_the_shared_end_of_two_closed_blocks() {
        let mut mesh = Mesh::default();
        mesh.plank([0.; 3], [1.; 3]);
        mesh.plank([1., 0., 0.], [2., 1., 1.]);
        let mut expected = mesh.indices.clone();
        expected.drain(BLOCK..BLOCK + 6);
        expected.drain(6..12);
        assert_eq!(mesh.exposed(), expected);
        mesh.indices.truncate(BLOCK);
        mesh.plank([1., 0., 0.], [2., 1., 0.9]);
        assert_eq!(mesh.exposed(), mesh.indices);
    }

    #[test]
    fn large_meshes_only_lose_degenerates() {
        let mut mesh = Mesh::default();
        mesh.plank([-1.; 3], [1.; 3]);
        mesh.plank([-2.; 3], [2.; 3]);
        let expected = mesh.indices.clone();
        mesh.indices.resize(129 * BLOCK, 0);
        assert_eq!(mesh.exposed(), expected);
    }

    #[test]
    fn keep_slivers_even_when_an_edge_rounds_away() {
        let mut mesh = Mesh::default();
        let [a, b, c, d, e] =
            [[0.; 3], [1.; 3], [2.; 3], [0.; 3], [1e-30, 0., 0.]].map(|p| mesh.add(p));
        mesh.indices.extend([a, b, c, a, b, d, b, a, e]);
        assert_eq!(mesh.exposed(), [b, a, e]);
    }
}
