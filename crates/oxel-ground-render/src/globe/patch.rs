//! One square of the land of a planet, 32 by 32 pieces, with what the next
//! coarser square shows at each of its corners.
use super::Skin;
use bytemuck::{Pod, Zeroable};
use glam::{DVec2, DVec3, Vec3};
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};

/// Pieces along a side.
const SIDE: usize = 32;
/// Corners beyond the edge, for the slopes of the coarser square.
const RIM: usize = 2;
const WIDE: usize = SIDE + 1 + 2 * RIM;
/// Corners of the square, and of the four walls that hang from its edges and
/// close the gaps to its neighbours.
pub const VERTICES: usize = (SIDE + 1) * (SIDE + 1) + 4 * (SIDE + 1);
pub const INDICES: usize = 6 * SIDE * SIDE + 4 * 6 * SIDE;
/// Pieces of 1.2 m on the Earth.
pub const FINEST: u8 = 18;

/// A square of a face of the cube, halved so many times.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Key {
    pub level: u8,
    face: u8,
    at: [u32; 2],
}
impl Key {
    pub fn faces() -> [Self; 6] {
        std::array::from_fn(|i| Self {
            level: 0,
            face: i as u8,
            at: [0; 2],
        })
    }
    pub fn children(self) -> [Self; 4] {
        std::array::from_fn(|i| Self {
            level: self.level + 1,
            at: [
                2 * self.at[0] + (i as u32 & 1),
                2 * self.at[1] + (i as u32 >> 1),
            ],
            ..self
        })
    }
    /// Metres along the side of one piece, in the middle of a face.
    pub fn square(self, radius: f64) -> f64 {
        FRAC_PI_2 * radius / f64::from(1_u32 << self.level) / SIDE as f64
    }
    /// The way up at a corner, which may lie a little beyond the edge.
    fn up(self, i: usize, j: usize) -> DVec3 {
        let scale = f64::from(1_u32 << self.level);
        let along = |k: usize, at: u32| {
            ((f64::from(at) + (k as f64 - RIM as f64) / SIDE as f64) / scale * 2. - 1.) * FRAC_PI_4
        };
        let p = DVec2::new(along(i, self.at[0]), along(j, self.at[1])).map(f64::tan);
        // Two axes in the face, with the third one outwards.
        let (axis, sign) = (
            usize::from(self.face / 2),
            if self.face.is_multiple_of(2) { 1. } else { -1. },
        );
        let mut way = DVec3::ZERO;
        way[axis] = sign;
        way[(axis + 1) % 3] = p.x;
        way[(axis + 2) % 3] = sign * p.y;
        way.normalize()
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct Vertex {
    /// Metres from the middle of the patch in the axes of the planet.
    at: [f32; 3],
    /// Metres up to the coarser square.
    rise: f32,
    /// The last one is the share of water.
    normal: [i8; 4],
    coarse: [i8; 4],
    colour: [u8; 4],
    dim: [u8; 4],
}

pub struct Patch {
    pub middle: DVec3,
    pub reach: f64,
    pub vertices: Vec<Vertex>,
}

/// What stands at a corner.
#[derive(Clone, Copy, Default)]
struct Post {
    at: DVec3,
    colour: Vec3,
    water: f32,
}
impl Post {
    fn between(a: Self, b: Self) -> Self {
        Self {
            at: (a.at + b.at) / 2.,
            colour: (a.colour + b.colour) / 2.,
            water: (a.water + b.water) / 2.,
        }
    }
}

/// 0 for land and 1 for water. In between it grows evenly with the depth, so that
/// the coast runs through a square and not along its sides.
fn shore(depth: f64, square: f64) -> f32 {
    (0.5 + depth / (0.06 * square)).clamp(0., 1.) as f32
}

impl Patch {
    pub fn new(skin: &dyn Skin, key: Key) -> Self {
        let square = key.square(skin.radius());
        let ups: Vec<DVec3> = (0..WIDE * WIDE)
            .map(|k| key.up(k % WIDE, k / WIDE))
            .collect();
        let posts: Vec<Post> = ups
            .iter()
            .map(|&up| {
                let look = skin.look(up, square);
                Post {
                    at: skin.point(up, look.height),
                    colour: Vec3::from_array(look.colour),
                    water: shore(look.depth, square),
                }
            })
            .collect();
        let slope = |i: usize, j: usize, step: usize| {
            let at = |i: usize, j: usize| posts[j * WIDE + i].at;
            (at(i + step, j) - at(i - step, j))
                .cross(at(i, j + step) - at(i, j - step))
                .normalize()
        };
        let middle = posts[WIDE * WIDE / 2].at;
        let small = |v: DVec3, water: f32| {
            let [x, y, z] = v.to_array().map(|c| (c * 127.).round() as i8);
            [x, y, z, (water * 127.) as i8]
        };
        let paint = |c: Vec3| {
            let [r, g, b] = c
                .to_array()
                .map(|c| (c.clamp(0., 1.).sqrt() * 255.).round() as u8);
            [r, g, b, 255]
        };
        let mut vertices = Vec::with_capacity(VERTICES);
        for j in 0..=SIDE {
            for i in 0..=SIDE {
                let (x, y) = (i + RIM, j + RIM);
                let own = posts[y * WIDE + x];
                // The coarser square has every other corner, and cuts its pieces from
                // their first corner to the last.
                let (dx, dy) = (i % 2, j % 2);
                let ends = [[x - dx, y - dy], [x + dx, y + dy]];
                let coarse = Post::between(
                    posts[ends[0][1] * WIDE + ends[0][0]],
                    posts[ends[1][1] * WIDE + ends[1][0]],
                );
                let normal = (slope(ends[0][0], ends[0][1], 2) + slope(ends[1][0], ends[1][1], 2))
                    .normalize();
                vertices.push(Vertex {
                    at: (own.at - middle).as_vec3().to_array(),
                    rise: (coarse.at - own.at).dot(ups[y * WIDE + x]) as f32,
                    normal: small(slope(x, y, 1), own.water),
                    coarse: small(normal, coarse.water),
                    colour: paint(own.colour),
                    dim: paint(coarse.colour),
                });
            }
        }
        // Walls as deep as a neighbour of half the detail can lie below.
        let deep = square * 2.
            + vertices
                .iter()
                .map(|v| f64::from(v.rise.abs()))
                .fold(0., f64::max);
        for (k, up) in edge().map(|[i, j]| (j * (SIDE + 1) + i, ups[(j + RIM) * WIDE + i + RIM])) {
            let mut v = vertices[k];
            v.at = (DVec3::from(v.at.map(f64::from)) - up * deep)
                .as_vec3()
                .to_array();
            vertices.push(v);
        }
        let reach = vertices
            .iter()
            .map(|v| Vec3::from_array(v.at).length())
            .fold(0., f32::max);
        Self {
            middle,
            reach: f64::from(reach),
            vertices,
        }
    }
}

/// Corners along the four edges, each edge counter-clockwise from outside.
fn edge() -> impl Iterator<Item = [usize; 2]> {
    let n = SIDE;
    (0..4).flat_map(move |side| {
        (0..=n).map(move |k| match side {
            0 => [k, 0],
            1 => [n, k],
            2 => [n - k, n],
            _ => [0, n - k],
        })
    })
}

/// The same for every patch.
pub fn indices() -> Vec<u16> {
    let row = SIDE + 1;
    let mut all = Vec::with_capacity(INDICES);
    let mut quad =
        |a: usize, b: usize, c: usize, d: usize| all.extend([a, b, c, a, c, d].map(|v| v as u16));
    for j in 0..SIDE {
        for i in 0..SIDE {
            let a = j * row + i;
            quad(a, a + 1, a + row + 1, a + row);
        }
    }
    let top: Vec<usize> = edge().map(|[i, j]| j * row + i).collect();
    for k in (0..top.len()).filter(|k| k % row != SIDE) {
        let below = row * row + k;
        quad(below, below + 1, top[k + 1], top[k]);
    }
    all
}

#[cfg(test)]
mod tests {
    use super::super::Look;
    use super::*;

    struct Ball;
    impl Skin for Ball {
        fn radius(&self) -> f64 {
            1e6
        }
        fn point(&self, up: DVec3, height: f64) -> DVec3 {
            up * (1e6 + height)
        }
        fn look(&self, up: DVec3, _: f64) -> Look {
            Look {
                height: 3e3 * (40. * up.x).sin() * (31. * up.z).cos(),
                colour: [0.2; 3],
                depth: -1.,
            }
        }
    }

    #[test]
    fn faces_look_outwards_and_children_lie_where_their_parent_does() {
        let index = indices();
        assert_eq!(index.len(), INDICES);
        for face in Key::faces() {
            let key = face.children()[3].children()[1];
            let patch = Patch::new(&Ball, key);
            assert_eq!(patch.vertices.len(), VERTICES);
            for t in index[..6 * SIDE * SIDE].chunks(3) {
                let [a, b, c] = [t[0], t[1], t[2]]
                    .map(|i| DVec3::from(patch.vertices[usize::from(i)].at.map(f64::from)));
                assert!((b - a).cross(c - a).dot(patch.middle) > 0.);
            }
            // Fully drawn in, a child is its parent.
            let parent = Patch::new(&Ball, key);
            for (k, child) in key.children().into_iter().enumerate() {
                let child = Patch::new(&Ball, child);
                let first = child.vertices[0];
                let there = child.middle + DVec3::from(first.at.map(f64::from));
                let up = there.normalize();
                let own = parent.vertices[(k >> 1) * 16 * 33 + (k & 1) * 16];
                let here = parent.middle + DVec3::from(own.at.map(f64::from));
                assert!(
                    (there + up * f64::from(first.rise)).distance(here) < 0.5,
                    "{key:?}"
                );
                assert!(
                    first
                        .coarse
                        .iter()
                        .zip(own.normal)
                        .all(|(a, b)| a.abs_diff(b) < 3),
                    "{:?} {:?}",
                    first.coarse,
                    own.normal
                );
            }
        }
    }
}
