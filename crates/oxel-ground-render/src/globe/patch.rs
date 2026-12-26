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
    /// The way up in its middle.
    pub fn middle(self) -> DVec3 {
        self.up(WIDE / 2, WIDE / 2)
    }
    /// About how far its corners are from its middle on flat land, m.
    pub fn half(self, radius: f64) -> f64 {
        self.square(radius) * SIDE as f64 * std::f64::consts::FRAC_1_SQRT_2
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
    /// The last one is the depth of the water over the width of a piece, below zero on
    /// land, see [`shore`]. The last ones of the colours are the rest of it.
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

/// Depth of water over the width of a piece, -1 to 1. The coast is where it goes through
/// zero, so it runs through a piece wherever the land does and not along its sides.
fn shore(depth: f64, square: f64) -> f32 {
    (depth / square).clamp(-1., 1.) as f32
}
/// Of shallow sea. Every corner under water has it that lies beside dry land, so that the
/// shader can tell the two colours of a piece apart. `GLOBE_SHALLOWS` is the root of it.
const SHALLOWS: Vec3 = Vec3::new(0.02, 0.09, 0.12);
/// Steps of 1/127, and what is left of it in steps of 1/255 of one. Each can be
/// interpolated alone, and together they are 0.03 mm on a metre. The least water is one
/// step, because a corner of the sea must not turn into one of the land.
fn split(water: f32) -> (i8, u8) {
    let whole = (water * 127.).floor().clamp(-127., 126.);
    let rest = ((water * 127. - whole) * 255.).round() as u8;
    let wet = water > 0. && whole == 0.;
    (whole as i8, rest.max(u8::from(wet)))
}

impl Patch {
    pub fn new(skin: &dyn Skin, key: Key) -> Self {
        let square = key.square(skin.radius());
        let ups: Vec<DVec3> = (0..WIDE * WIDE)
            .map(|k| key.up(k % WIDE, k / WIDE))
            .collect();
        let post = |up: DVec3, square: f64| {
            let look = skin.look(up, square);
            Post {
                at: skin.point(up, look.height),
                colour: Vec3::from_array(look.colour),
                water: shore(look.depth, square),
            }
        };
        let posts: Vec<Post> = ups.iter().map(|&up| post(up, square)).collect();
        // Every other one as the coarser square has it, which knows less of the land.
        // Both have the same place in their list.
        let mut wide = vec![Post::default(); WIDE * WIDE];
        for k in (0..WIDE * WIDE)
            .filter(|k| (k % WIDE).is_multiple_of(2) && (k / WIDE).is_multiple_of(2))
        {
            wide[k] = post(ups[k], 2. * square);
        }
        // The corner of a square whose corners are `step` apart.
        let corner = |x: usize, y: usize, step: usize| {
            let posts = if step == 1 { &posts } else { &wide };
            let own = posts[y * WIDE + x];
            let near = |v: usize| [v - step, v, v + step];
            let coast = own.water > 0.
                && near(y)
                    .into_iter()
                    .flat_map(|j| near(x).map(|i| posts[j * WIDE + i]))
                    .any(|p| p.water <= 0.);
            Post {
                colour: if coast { SHALLOWS } else { own.colour },
                ..own
            }
        };
        let slope = |i: usize, j: usize, step: usize| {
            let posts = if step == 1 { &posts } else { &wide };
            let at = |i: usize, j: usize| posts[j * WIDE + i].at;
            (at(i + step, j) - at(i - step, j))
                .cross(at(i, j + step) - at(i, j - step))
                .normalize()
        };
        let middle = posts[WIDE * WIDE / 2].at;
        let small = |v: DVec3, water: f32| {
            let [x, y, z] = v.to_array().map(|c| (c * 127.).round() as i8);
            [x, y, z, split(water).0]
        };
        let paint = |c: Vec3, water: f32| {
            let [r, g, b] = c
                .to_array()
                .map(|c| (c.clamp(0., 1.).sqrt() * 255.).round() as u8);
            [r, g, b, split(water).1]
        };
        let mut vertices = Vec::with_capacity(VERTICES);
        for j in 0..=SIDE {
            for i in 0..=SIDE {
                let (x, y) = (i + RIM, j + RIM);
                let own = corner(x, y, 1);
                // The coarser square has every other corner, and cuts its pieces from
                // their first corner to the last.
                let (dx, dy) = (i % 2, j % 2);
                let ends = [[x - dx, y - dy], [x + dx, y + dy]];
                let [a, b] = ends.map(|[x, y]| corner(x, y, 2));
                let mut coarse = Post::between(a, b);
                if (a.water > 0.) != (b.water > 0.) {
                    // Between land and sea it is one of the two.
                    let [sea, land] = if a.water > 0. { [a, b] } else { [b, a] };
                    coarse.colour = if coarse.water > 0. { sea } else { land }.colour;
                }
                let normal = (slope(ends[0][0], ends[0][1], 2) + slope(ends[1][0], ends[1][1], 2))
                    .normalize();
                vertices.push(Vertex {
                    at: (own.at - middle).as_vec3().to_array(),
                    rise: (coarse.at - own.at).dot(ups[y * WIDE + x]) as f32,
                    normal: small(slope(x, y, 1), own.water),
                    coarse: small(normal, coarse.water),
                    colour: paint(own.colour, own.water),
                    dim: paint(coarse.colour, coarse.water),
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

    /// A steep coast that runs askew through the pieces, with deep sea right beside it.
    struct Cliffs;
    const LAND: [f32; 3] = [0.3, 0.2, 0.1];
    impl Skin for Cliffs {
        fn radius(&self) -> f64 {
            1e6
        }
        fn point(&self, up: DVec3, height: f64) -> DVec3 {
            up * (1e6 + height)
        }
        fn look(&self, up: DVec3, _: f64) -> Look {
            let depth = 3e4 * (up.y + 0.37 * up.z + 0.1);
            Look {
                height: (-depth).max(0.),
                colour: if depth > 0. {
                    [0.004, 0.017, 0.05]
                } else {
                    LAND
                },
                depth,
            }
        }
    }
    /// What the shader makes of two corners must be land where it is dry, and shallow sea
    /// where it is wet, however deep the sea is behind.
    #[test]
    fn a_coast_has_two_colours_and_no_third() {
        let root = |c: [f32; 3]| c.map(f32::sqrt);
        let shallow = root(SHALLOWS.to_array());
        let key = Key::faces()[0].children()[0].children()[3].children()[3];
        let patch = Patch::new(&Cliffs, key);
        let (mut coasts, row) = (0, SIDE + 1);
        for (which, step) in [(0, 1), (1, 2)] {
            let corner = |i: usize, j: usize| {
                let v = &patch.vertices[j * row + i];
                let (n, c) = if which == 0 {
                    (v.normal, v.colour)
                } else {
                    (v.coarse, v.dim)
                };
                let water = f32::from(n[3]) + f32::from(c[3]) / 255.;
                (water, [0, 1, 2].map(|k| f32::from(c[k]) / 255.))
            };
            for j in (0..SIDE).step_by(step) {
                for i in (0..SIDE).step_by(step) {
                    let (a, b) = (corner(i, j), corner(i + step, j));
                    if (a.0 > 0.) == (b.0 > 0.) {
                        continue;
                    }
                    coasts += 1;
                    let (sea, land) = if a.0 > 0. { (a.1, b.1) } else { (b.1, a.1) };
                    for k in 0..3 {
                        assert!((sea[k] - shallow[k]).abs() < 0.01, "{sea:?} at {i} {j}");
                        assert!(
                            (land[k] - root(LAND)[k]).abs() < 0.01,
                            "{land:?} at {i} {j}"
                        );
                    }
                }
            }
        }
        assert!(coasts > 20, "{coasts}");
    }

    /// The shader takes this colour out of the land beside the sea, so it needs the very
    /// steps that a corner has, and it must know each corner that has it.
    #[test]
    fn the_shader_knows_shallow_sea_to_the_last_bit() {
        let shader = include_str!("../../shaders/globe_land.wgsl");
        let steps = SHALLOWS.to_array().map(|v| (v.sqrt() * 255.).round() as u8);
        let [r, g, b] = steps;
        let line = format!("const GLOBE_SHALLOWS=vec3f({r}.,{g}.,{b}.)/255.;");
        assert!(shader.contains(&line), "{line}");
        for water in [1e-9_f32, 1e-6, 1e-5, 1e-3, 0.3, 1.] {
            let (whole, rest) = split(water);
            assert!(f32::from(whole) / 127. + f32::from(rest) / 255. / 127. > 1e-6);
            let (whole, rest) = split(-water);
            assert!(f32::from(whole) / 127. + f32::from(rest) / 255. / 127. < 1e-6);
        }
    }

    /// Land that shows more hills the closer one asks, as real land does.
    struct Hills;
    impl Skin for Hills {
        fn radius(&self) -> f64 {
            1e6
        }
        fn point(&self, up: DVec3, height: f64) -> DVec3 {
            up * (1e6 + height)
        }
        fn look(&self, up: DVec3, detail: f64) -> Look {
            let fine = f64::from(u8::from(detail < 100.));
            let height = 900. * (40. * up.x).sin() + fine * 70. * (4e3 * up.y).sin();
            Look {
                height,
                colour: [0.2 + 0.1 * fine as f32; 3],
                depth: 40. - height,
            }
        }
    }
    /// It went to a mean of its own fine corners, so a child that came stepped away from
    /// its parent wherever that knows less of the land.
    #[test]
    fn a_child_begins_as_the_parent_that_was_drawn() {
        // The first level finer than 100 m, below one that is not.
        let mut key = Key::faces()[2];
        while key.square(1e6) >= 200. {
            key = key.children()[1];
        }
        let child = key.children()[2];
        assert!(key.square(1e6) >= 100. && child.square(1e6) < 100.);
        let (own, parent) = (Patch::new(&Hills, child), Patch::new(&Hills, key));
        let row = SIDE + 1;
        let place = |p: &Patch, v: &Vertex| p.middle + DVec3::from(v.at.map(f64::from));
        for j in (0..=SIDE).step_by(2) {
            for i in (0..=SIDE).step_by(2) {
                let mine = &own.vertices[j * row + i];
                let there = &parent.vertices[(SIDE / 2 + j / 2) * row + i / 2];
                let at = place(&own, mine);
                let gone = at + at.normalize() * f64::from(mine.rise);
                let off = gone.distance(place(&parent, there));
                assert!(off < 0.1, "{off} m at {i} {j}");
                let near = |a: [i8; 4], b: [i8; 4]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) < 3);
                assert!(near(mine.coarse, there.normal), "a slope at {i} {j}");
                assert_eq!(mine.dim[..3], there.colour[..3], "a colour at {i} {j}");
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
