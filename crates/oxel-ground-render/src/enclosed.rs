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
