//! Shapes to draw, as triangles with a colour. They know no renderer. Along
//! the bolt is Y, as everywhere here.
use crate::hex::Hex;
use crate::joint::Joint;
use crate::thread::Size;
use glam::{DQuat as Q, DVec3 as V};
use std::f64::consts::{PI, TAU};

/// What a face looks like: linear colour, roughness, and whether it is metal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub colour: [f32; 3],
    pub rough: f32,
    pub metal: f32,
}
pub const fn look(colour: [f32; 3], rough: f32, metal: f32) -> Look {
    Look {
        colour,
        rough,
        metal,
    }
}
pub const ZINC: Look = look([0.55, 0.55, 0.53], 0.34, 1.);
pub const STEEL: Look = look([0.42, 0.41, 0.40], 0.45, 1.);
pub const CHROME: Look = look([0.62, 0.62, 0.62], 0.16, 1.);
pub const DARK: Look = look([0.03, 0.03, 0.032], 0.6, 0.);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corner {
    pub at: [f32; 3],
    pub normal: [f32; 3],
    pub look: Look,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shape {
    pub corners: Vec<Corner>,
    /// Three for each triangle, against the clock seen from outside.
    pub indices: Vec<u32>,
}

impl Shape {
    fn corner(&mut self, at: V, normal: V, look: Look) -> u32 {
        self.corners.push(Corner {
            at: at.as_vec3().to_array(),
            normal: normal.normalize_or_zero().as_vec3().to_array(),
            look,
        });
        self.corners.len() as u32 - 1
    }
    /// A flat piece, given against the clock.
    pub fn face(&mut self, corners: &[V], look: Look) {
        let normal = (1..corners.len() - 1).fold(V::ZERO, |sum, i| {
            sum + (corners[i] - corners[0]).cross(corners[i + 1] - corners[0])
        });
        if normal.length() < 1e-14 {
            return;
        }
        let first = self.corners.len() as u32;
        for at in corners {
            self.corner(*at, normal, look);
        }
        (1..corners.len() as u32 - 1)
            .for_each(|i| self.indices.extend([first, first + i, first + i + 1]));
    }
    /// Everything in `other`, moved.
    pub fn add(&mut self, other: &Self, at: V, turn: Q) {
        let first = self.corners.len() as u32;
        let vec = |v: [f32; 3]| glam::Vec3::from_array(v).as_dvec3();
        self.corners.extend(other.corners.iter().map(|c| Corner {
            at: (at + turn * vec(c.at)).as_vec3().to_array(),
            normal: (turn * vec(c.normal)).as_vec3().to_array(),
            ..*c
        }));
        self.indices.extend(other.indices.iter().map(|i| first + i));
    }
    pub fn moved(&self, at: V, turn: Q) -> Self {
        let mut out = Self::default();
        out.add(self, at, turn);
        out
    }
    /// A box with its edges broken by `soft`.
    pub fn block(&mut self, middle: V, half: V, soft: f64, look: Look) {
        let soft = soft.min(half.min_element() * 0.5);
        for axis in 0..3 {
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            for side in [-1., 1.] {
                let place = |a: f64, b: f64| {
                    let mut p = V::ZERO;
                    p[axis] = side * half[axis];
                    p[u] = a * (half[u] - soft);
                    p[v] = side * b * (half[v] - soft);
                    middle + p
                };
                let square = [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)];
                self.face(&square.map(|(a, b)| place(a, b)), look);
            }
            // The four edges along this axis.
            for (a, b) in [(1., 1.), (-1., 1.), (-1., -1.), (1., -1.)] {
                let place = |along: f64, on_u: bool| {
                    let mut p = V::ZERO;
                    p[axis] = along * (half[axis] - soft);
                    p[u] = a * (half[u] - if on_u { 0. } else { soft });
                    p[v] = b * (half[v] - if on_u { soft } else { 0. });
                    middle + p
                };
                let mut four = [
                    place(-1., true),
                    place(1., true),
                    place(1., false),
                    place(-1., false),
                ];
                if a * b < 0. {
                    four.reverse();
                }
                // Along, then from u to v, looks inwards.
                four.reverse();
                self.face(&four, look);
            }
        }
    }
    /// A profile of radius and height that goes round the Y axis, with what
    /// lies to its right outside as it goes on. `None` begins a new crease.
    pub fn lathe(&mut self, profile: &[(f64, f64)], sides: usize, look: Look) {
        for pair in profile.windows(2) {
            let [(r0, y0), (r1, y1)] = [pair[0], pair[1]];
            let (out, up) = (y1 - y0, r0 - r1);
            let rows: Vec<[u32; 2]> = (0..=sides)
                .map(|i| {
                    let (sin, cos) = (TAU * i as f64 / sides as f64).sin_cos();
                    let normal = V::new(out * sin, up, out * cos);
                    [(r0, y0), (r1, y1)]
                        .map(|(r, y)| self.corner(V::new(r * sin, y, r * cos), normal, look))
                })
                .collect();
            for two in rows.windows(2) {
                let ([a, b], [c, d]) = (two[0], two[1]);
                self.indices.extend([a, c, d, a, d, b]);
            }
        }
    }
    /// A round bar along Y between two heights, with broken edges.
    pub fn bar(&mut self, radius: f64, low: f64, high: f64, soft: f64, sides: usize, look: Look) {
        self.lathe(
            &[
                (0., low),
                (radius - soft, low),
                (radius, low + soft),
                (radius, high - soft),
                (radius - soft, high),
                (0., high),
            ],
            sides,
            look,
        );
    }
    /// A round bar between two places.
    pub fn rod(&mut self, from: V, to: V, radius: f64, look: Look) {
        let mut bar = Self::default();
        let long = from.distance(to);
        bar.bar(radius, 0., long, 0.2 * radius, 20, look);
        self.add(&bar, from, Q::from_rotation_arc(V::Y, (to - from) / long));
    }
    /// A flat ring that looks up from height `y`, with `n` round holes in it.
    pub fn sieve(&mut self, ring: [f64; 2], holes: (usize, f64, f64), y: f64, look: Look) {
        let (n, circle, hole) = holes;
        let half = PI / n as f64;
        // Rays go to the corners of a piece too, or bits of it would be missing.
        let mut ways: Vec<f64> = (0..48).map(|k| TAU * f64::from(k) / 48. - PI).collect();
        for r in ring {
            for side in [-half, half] {
                ways.push((r * side.sin()).atan2(r * side.cos() - circle));
            }
        }
        ways.sort_by(f64::total_cmp);
        let side = ways.len();
        for i in 0..n {
            let (sin, cos) = (TAU * i as f64 / n as f64).sin_cos();
            // Every ray from the middle of the hole ends on the edge of the
            // piece that belongs to it.
            let ray = |k: usize| {
                let (dx, dz) = ways[k].sin_cos();
                let inside = |t: f64| {
                    let (x, z) = (dx * t, circle + dz * t);
                    let r = x.hypot(z);
                    r <= ring[1] + 1e-9 && r >= ring[0] - 1e-9 && x.atan2(z).abs() <= half + 1e-9
                };
                let (mut low, mut high) = (hole, 2. * ring[1]);
                let coarse = (0..400).map(|j| hole + f64::from(j) * 0.0025 * ring[1]);
                if let Some(first) = coarse.into_iter().find(|t| !inside(*t)) {
                    (low, high) = ((first - 0.0025 * ring[1]).max(hole), first);
                }
                for _ in 0..30 {
                    let middle = 0.5 * (low + high);
                    *(if inside(middle) { &mut low } else { &mut high }) = middle;
                }
                [hole, low].map(|t| {
                    let (x, z) = (dx * t, circle + dz * t);
                    V::new(x * cos + z * sin, y, z * cos - x * sin)
                })
            };
            for k in 0..side {
                let ([a, b], [c, d]) = (ray(k), ray((k + 1) % side));
                self.face(&[a, b, d, c], look);
            }
        }
    }
    /// The wall of those holes from one height to another, with a radius each.
    pub fn bores(&mut self, n: usize, circle: f64, ends: [(f64, f64); 2], look: Look) {
        let mut one = Self::default();
        one.lathe(&ends, 32, look);
        for i in 0..n {
            let turn = Q::from_rotation_y(TAU * i as f64 / n as f64);
            self.add(&one, turn * V::Z * circle, turn);
        }
    }
    /// A threaded bar from height zero up to `long`, with a chamfer there.
    pub fn thread(&mut self, size: Size, long: f64, look: Look) {
        let (r, p) = (0.5 * size.d, size.pitch);
        let deep = r - 0.613 * p;
        // Crest, down the flank, root, up the flank, over one pitch.
        let steps = [(0., r), (0.125, r), (0.4375, deep), (0.6875, deep)];
        let sides = 36;
        let turns = (long / p).ceil() as usize + 1;
        let at = |i: usize, k: usize| {
            let angle = TAU * i as f64 / sides as f64;
            let (share, r) = steps[k % 4];
            let y = ((k / 4) as f64 - 1. + share + i as f64 / sides as f64) * p;
            let y = y.clamp(0., long);
            // The chamfer takes the thread off towards the end.
            let r = r.min(deep + (long - y));
            // Right-handed: with more angle from +Z to +X it goes up.
            V::new(r * angle.sin(), y, r * angle.cos())
        };
        for i in 0..sides {
            for k in 0..4 * turns + 3 {
                self.face(
                    &[at(i, k), at(i + 1, k), at(i + 1, k + 1), at(i, k + 1)],
                    look,
                );
            }
        }
        self.lathe(&[(deep, long), (0., long)], sides, look);
    }
    /// A hexagonal piece with chamfered corners and a hole, its middle at zero.
    /// `outline` is what the tools have left of the flats.
    pub fn nut(&mut self, joint: &Joint, worn: f64, look: Look) {
        let (flats, high) = (joint.flats, 0.5 * joint.height);
        let hole = 0.5 * joint.size.d - 0.54 * joint.size.pitch;
        let corner = 0.5 * flats * (1. + (1. - worn) * (2. / 3f64.sqrt() - 1.));
        // A cone nut ends below its flats.
        let slant = (0.5 * joint.cone).tan();
        let low = if joint.cone < 3. {
            -high + (0.5 * flats - 0.55 * joint.hole) / slant
        } else {
            -high
        };
        let lines = [0., 0.06, 0.94, 1.].map(|s| low + s * (high - low));
        let sides = 6 * 12;
        let edge = |i: usize, k: usize| {
            let angle = TAU * i as f64 / sides as f64;
            let past = (angle % (PI / 3.)) - PI / 6.;
            let mut r = (0.5 * flats / past.cos()).min(corner);
            if k == 0 || k == 3 {
                r = r.min(0.485 * flats);
            }
            V::new(r * angle.sin(), lines[k], r * angle.cos())
        };
        for i in 0..sides {
            for k in 0..3 {
                self.face(
                    &[
                        edge(i, k),
                        edge(i + 1, k),
                        edge(i + 1, k + 1),
                        edge(i, k + 1),
                    ],
                    look,
                );
            }
            // Top and bottom as far as the hole.
            let ring = |i: usize, r: f64, y: f64| {
                let (sin, cos) = (TAU * i as f64 / sides as f64).sin_cos();
                V::new(r * sin, y, r * cos)
            };
            let sink = hole + 0.6 * joint.size.pitch;
            self.face(
                &[
                    edge(i, 3),
                    edge(i + 1, 3),
                    ring(i + 1, sink, high),
                    ring(i, sink, high),
                ],
                look,
            );
            let foot = if joint.cone < 3. {
                0.55 * joint.hole
            } else {
                sink
            };
            self.face(
                &[
                    ring(i, foot, -high),
                    ring(i + 1, foot, -high),
                    edge(i + 1, 0),
                    edge(i, 0),
                ],
                look,
            );
        }
        let sink = hole + 0.6 * joint.size.pitch;
        let into = 0.6 * joint.size.pitch;
        self.lathe(
            &[(sink, high), (hole, high - into), (hole, into - high)],
            36,
            DARK,
        );
        self.lathe(&[(hole, into - high), (sink, -high)], 36, look);
        if joint.cone < 3. {
            self.lathe(&[(sink, -high), (0.55 * joint.hole, -high)], 36, look);
        }
    }
    /// A jaw or a ring: an outer round of `wide` radius and a hexagonal hole.
    pub fn socket(&mut self, flats: f64, wide: f64, heights: [f64; 2], look: Look) {
        let sides = 6 * 8;
        let [low, high] = heights;
        let at = |i: usize, out: bool, y: f64| {
            let angle = TAU * i as f64 / sides as f64;
            let past = (angle % (PI / 3.)) - PI / 6.;
            let r = if out { wide } else { 0.5 * flats / past.cos() };
            V::new(r * angle.sin(), y, r * angle.cos())
        };
        for i in 0..sides {
            let j = i + 1;
            self.face(
                &[
                    at(i, true, low),
                    at(j, true, low),
                    at(j, true, high),
                    at(i, true, high),
                ],
                look,
            );
            self.face(
                &[
                    at(j, false, low),
                    at(i, false, low),
                    at(i, false, high),
                    at(j, false, high),
                ],
                look,
            );
            self.face(
                &[
                    at(i, true, high),
                    at(j, true, high),
                    at(j, false, high),
                    at(i, false, high),
                ],
                look,
            );
            self.face(
                &[
                    at(i, false, low),
                    at(j, false, low),
                    at(j, true, low),
                    at(i, true, low),
                ],
                look,
            );
        }
    }
    /// Its corners as a hull for an engine, thinned to a few dozen points.
    pub fn hull(&self) -> Vec<[f64; 3]> {
        let mut out: Vec<[f64; 3]> = vec![];
        for i in (0..27).filter(|i| *i != 13) {
            let way = V::new(f64::from(i % 3), f64::from(i / 3 % 3), f64::from(i / 9)) - V::ONE;
            let far = |c: &&Corner| {
                let at = glam::Vec3::from_array(c.at).as_dvec3();
                at.dot(way.normalize_or_zero())
            };
            let most = self.corners.iter().max_by(|a, b| far(a).total_cmp(&far(b)));
            let most = most.map(|c| c.at.map(f64::from));
            out.extend(most.filter(|p| !out.contains(p)));
        }
        out
    }
}

/// Share by which the corners of this nut are gone, 0 to 1.
pub fn worn(joint: &Joint, outline: &[V]) -> f64 {
    let far = |points: &[V]| points.iter().map(|p| p.x.hypot(p.z)).sum::<f64>();
    let new = Hex::outline(joint.flats, joint.height);
    let mut round = new.clone();
    Hex::round_off(&mut round, joint.flats, 1.);
    ((far(&new) - far(outline)) / (far(&new) - far(&round))).clamp(0., 1.)
}
