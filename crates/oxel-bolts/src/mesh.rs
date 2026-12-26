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
/// The inside of a nut, freshly cut.
pub const TAPPED: Look = look([0.33, 0.32, 0.31], 0.42, 1.);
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
    /// One triangle without a size.
    pub(crate) fn speck(&mut self) {
        let three = [0; 3].map(|_| self.corner(V::ZERO, V::Y, DARK));
        self.indices.extend(three);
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
    /// A short round bar that stands at a place.
    pub fn bar_at(&mut self, foot: V, radius: f64, high: f64, look: Look) {
        let mut bar = Self::default();
        bar.bar(radius, 0., high, 0.12 * radius, 32, look);
        self.add(&bar, foot, Q::IDENTITY);
    }
    /// A quarter of a bend from +Y to +Z, whose straight pieces would meet at
    /// `corner`.
    pub fn elbow(&mut self, corner: V, bend: f64, radius: f64, look: Look) {
        let middle = corner + V::new(0., -bend, bend);
        let at = |row: usize, side: usize| {
            let along = Q::from_rotation_x(row as f64 * PI / 20.);
            let (sin, cos) = (TAU * side as f64 / 20.).sin_cos();
            let out = along * V::new(cos, 0., -sin);
            (middle + along * V::NEG_Z * bend + out * radius, out)
        };
        self.weave(11, 20, at, look);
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
    /// Rows of corners from `at`, each a place and the way out there, joined to
    /// those of the next row. `turned` when the way round goes the other way.
    fn weave(
        &mut self,
        rows: usize,
        sides: usize,
        at: impl Fn(usize, usize) -> (V, V),
        look: Look,
    ) {
        let first = self.corners.len() as u32;
        for row in 0..rows {
            for side in 0..=sides {
                let (place, normal) = at(row, side);
                self.corner(place, normal, look);
            }
        }
        let wide = sides as u32 + 1;
        for row in 0..rows as u32 - 1 {
            for side in 0..sides as u32 {
                let a = first + row * wide + side;
                let four = [a, a + 1, a + wide + 1, a + wide];
                for three in [[four[0], four[1], four[2]], [four[0], four[2], four[3]]] {
                    let [p, q, r] =
                        three.map(|i| glam::Vec3::from_array(self.corners[i as usize].at));
                    let out = (q - p).cross(r - p);
                    if out.length() < 1e-12 {
                        continue;
                    }
                    let seen = glam::Vec3::from_array(self.corners[three[0] as usize].normal)
                        + glam::Vec3::from_array(self.corners[three[2] as usize].normal);
                    self.indices.extend(if out.dot(seen) >= 0. {
                        three
                    } else {
                        [three[0], three[2], three[1]]
                    });
                }
            }
        }
    }
    /// The flanks of a right-handed thread between two heights, its tooth over
    /// +Z at height zero. `cut` moves a place, given as height and radius, to
    /// where a chamfer or a countersink leaves it. With `inside` they are those
    /// of a nut, which fit into the ones of a bolt.
    fn flanks(
        &mut self,
        size: Size,
        heights: [f64; 2],
        inside: bool,
        cut: impl Fn(f64, f64) -> f64,
        look: Look,
    ) {
        const SIDES: usize = 40;
        let (r, p) = (0.5 * size.d, size.pitch);
        let [far, near] = if inside {
            [r + 0.03 * p, r - 0.541 * p]
        } else {
            [r, r - 0.613 * p]
        };
        // Tooth, flank, groove, flank, over one pitch.
        let steps = [(-0.0625, far), (0.0625, far), (0.375, near), (0.625, near)];
        let [low, high] = heights;
        let begins = (low / p).floor() as i64 - 1;
        let turns = ((high - low) / p).ceil() as usize + 3;
        let at = |k: usize, side: usize| {
            let (share, r) = steps[k % 4];
            let round = side as f64 / SIDES as f64;
            let y = ((begins + (k / 4) as i64) as f64 + share + round) * p;
            let y = y.clamp(low, high);
            (y, cut(y, r))
        };
        let sign = if inside { -1. } else { 1. };
        for k in 0..4 * turns - 1 {
            let place = |row: usize, side: usize| {
                let [(y0, r0), (y1, r1)] = [at(k, side), at(k + 1, side)];
                let (y, r) = if row == 0 { (y0, r0) } else { (y1, r1) };
                let (sin, cos) = (TAU * side as f64 / SIDES as f64).sin_cos();
                let (out, up) = ((y1 - y0) * sign, (r0 - r1) * sign);
                (
                    V::new(r * sin, y, r * cos),
                    V::new(out * sin, up, out * cos),
                )
            };
            let bare = (0..=SIDES).all(|side| at(k, side) == at(k + 1, side));
            if !bare {
                self.weave(2, SIDES, place, look);
            }
        }
    }
    /// A bolt without its head: a plain shank from `low`, a thread from `cut`
    /// up to `long` with a chamfer there. Its tooth is over +Z at height zero.
    pub fn thread(&mut self, size: Size, [low, cut, long]: [f64; 3], look: Look) {
        let r = 0.5 * size.d;
        let deep = r - 0.613 * size.pitch;
        self.lathe(
            &[(r, low), (r, cut), (deep, cut + 0.5 * size.pitch)],
            40,
            look,
        );
        let chamfer = |y: f64, r: f64| r.min(deep - 0.0004 + (long - y));
        self.flanks(size, [cut, long], false, chamfer, look);
        self.lathe(&[(deep - 0.0004, long), (0., long)], 40, look);
    }
    /// A hexagonal piece with both ends chamfered at 30 degrees, its middle at
    /// zero, and with a thread through it if it is a nut. `worn` is how much of
    /// its corners the tools have taken.
    pub fn nut(&mut self, joint: &Joint, worn: f64, look: Look) {
        self.hexagon(joint, worn, true, look);
    }
    /// The same without a hole: the head of a bolt.
    pub fn head(&mut self, joint: &Joint, look: Look) {
        self.hexagon(joint, 0., false, look);
    }
    fn hexagon(&mut self, joint: &Joint, worn: f64, bored: bool, look: Look) {
        const SIDES: usize = 6 * 12;
        let (flats, high) = (joint.flats, 0.5 * joint.height);
        let corner = 0.5 * flats * (1. + (1. - worn) * (2. / 3f64.sqrt() - 1.));
        let cone = joint.cone < 3.;
        // A cone nut ends below its flats.
        let slant = (0.5 * joint.cone).tan();
        let low = if cone {
            -high + (0.5 * flats - 0.55 * joint.hole) / slant
        } else {
            -high
        };
        // The chamfer leaves a round face, and arcs on the flats.
        let round = 0.468 * flats;
        let edge = |i: usize| {
            let past = (TAU * i as f64 / SIDES as f64) % (PI / 3.) - PI / 6.;
            let r = (0.5 * flats / past.cos()).min(corner);
            (r, (r - round).max(0.) * (PI / 6.).tan())
        };
        let ring = |i: usize, r: f64, y: f64| {
            let (sin, cos) = (TAU * i as f64 / SIDES as f64).sin_cos();
            V::new(r * sin, y, r * cos)
        };
        // The countersink is a little wider than the thread.
        let sink = if bored { 0.525 * joint.size.d } else { 0. };
        let foot = if cone { 0.55 * joint.hole } else { round };
        for i in 0..SIDES {
            let j = i + 1;
            let ([(r, cut), (s, less)], up) = ([edge(i), edge(j)], [low, high]);
            // A cone cuts into the flats, too.
            let [a, b] = if cone {
                [(r - 0.5 * flats) / slant, (s - 0.5 * flats) / slant]
            } else {
                [cut, less]
            };
            self.face(
                &[
                    ring(i, r, up[0] + a),
                    ring(j, s, up[0] + b),
                    ring(j, s, up[1] - less),
                    ring(i, r, up[1] - cut),
                ],
                look,
            );
            self.face(
                &[
                    ring(i, r, up[1] - cut),
                    ring(j, s, up[1] - less),
                    ring(j, round, high),
                    ring(i, round, high),
                ],
                look,
            );
            self.face(
                &[
                    ring(i, round, high),
                    ring(j, round, high),
                    ring(j, sink, high),
                    ring(i, sink, high),
                ],
                look,
            );
            self.face(
                &[
                    ring(i, foot, -high),
                    ring(j, foot, -high),
                    ring(j, s, up[0] + b),
                    ring(i, r, up[0] + a),
                ],
                look,
            );
            self.face(
                &[
                    ring(i, sink, -high),
                    ring(j, sink, -high),
                    ring(j, foot, -high),
                    ring(i, foot, -high),
                ],
                look,
            );
        }
        if bored {
            // 120 degrees.
            let cut = |y: f64, r: f64| r.max(sink - (high - y.abs()) * 3f64.sqrt());
            self.flanks(joint.size, [-high, high], true, cut, TAPPED);
        }
    }
    /// A solid along any way, from one section to the next, each with its
    /// middle and its half widths along the two axes. `square` is 1 for an
    /// ellipse and less for a box with round corners.
    pub fn loft(&mut self, sections: &[(V, [f64; 2])], axes: [V; 2], square: f64, look: Look) {
        const SIDES: usize = 28;
        let bend = |x: f64| x.signum() * x.abs().powf(square);
        let place = |row: usize, side: usize| {
            let (middle, [a, b]) = sections[row];
            let (sin, cos) = (TAU * side as f64 / SIDES as f64).sin_cos();
            middle + axes[0] * a * bend(cos) + axes[1] * b * bend(sin)
        };
        let last = sections.len() - 1;
        let at = |row: usize, side: usize| {
            let (sin, cos) = (TAU * side as f64 / SIDES as f64).sin_cos();
            let [a, b] = sections[row].1;
            // Out of a superellipse, and leaning where it grows.
            let flat = |x: f64| x.signum() * x.abs().powf(2. - square);
            let across = axes[0] * flat(cos) / a + axes[1] * flat(sin) / b;
            let along = place((row + 1).min(last), side) - place(row.max(1) - 1, side);
            let along = along.normalize_or_zero();
            let across = across.normalize_or_zero();
            (place(row, side), across - along * along.dot(across))
        };
        self.weave(last + 1, SIDES, at, look);
        for (row, next) in [(0, 1), (last, last - 1)] {
            let out = (sections[row].0 - sections[next].0).normalize_or_zero();
            let cap = |r: usize, side: usize| {
                let edge = if r == 0 {
                    place(row, side)
                } else {
                    sections[row].0
                };
                (edge, out)
            };
            self.weave(2, SIDES, cap, look);
        }
    }
    /// The head of an open spanner: jaws `wide` apart that open towards -Z and
    /// reach `ahead` beyond the middle, `half` as thick as the whole.
    pub fn jaws(&mut self, wide: f64, ahead: f64, half: f64, look: Look) {
        const STEPS: usize = 48;
        let (x, back, soft) = (0.5 * wide, 0.62 * wide, 0.0012);
        // From the tip of one jaw round the throat to the other tip.
        let inner = |k: usize| {
            let t = 2. * k as f64 / STEPS as f64 - 1.;
            let side = t.signum();
            let t = t.abs();
            if t > 0.4 {
                let far = (t - 0.4) / 0.6;
                V::new(side * x, 0., 0.33 * wide - far * (0.33 * wide + ahead))
            } else {
                V::new(
                    side * x * t / 0.4,
                    0.,
                    back - (back - 0.33 * wide) * t / 0.4,
                )
            }
        };
        let outer = |k: usize| {
            let t = 2. * k as f64 / STEPS as f64 - 1.;
            // Round, and the jaws taper towards their tips.
            let angle = t * 0.79 * PI;
            let r = wide * (1.03 - 0.10 * t.abs().powi(3));
            V::new(r * angle.sin(), 0., 0.12 * wide + r * angle.cos())
        };
        let way = |line: &dyn Fn(usize) -> V, k: usize| {
            let along = line((k + 1).min(STEPS)) - line(k.max(1) - 1);
            V::Y.cross(along).normalize_or_zero()
        };
        let up = V::Y;
        for side in [-1., 1.] {
            let flat = |row: usize, k: usize| {
                let (a, b) = (inner(k), outer(k) - way(&outer, k) * soft);
                (if row == 0 { a } else { b } + up * side * half, up * side)
            };
            self.weave(2, STEPS, flat, look);
            let bevel = |row: usize, k: usize| {
                let out = way(&outer, k);
                let (less, high) = if row == 0 {
                    (soft, half)
                } else {
                    (0., half - soft)
                };
                (outer(k) - out * less + up * side * high, out + up * side)
            };
            self.weave(2, STEPS, bevel, look);
        }
        let wall = |row: usize, k: usize| {
            let high = if row == 0 { -1. } else { 1. } * (half - soft);
            (outer(k) + up * high, way(&outer, k))
        };
        self.weave(2, STEPS, wall, look);
        for k in 0..STEPS {
            let (a, b) = (inner(k), inner(k + 1));
            let four = [a - up * half, a + up * half, b + up * half, b - up * half];
            let out = (four[1] - four[0]).cross(four[2] - four[0]);
            let to = way(&inner, k.max(1)) * -1.;
            let mut four = four;
            if out.dot(to) < 0. {
                four.reverse();
            }
            self.face(&four, look);
        }
        for k in [0, STEPS] {
            let (a, b) = (inner(k), outer(k));
            let mut four = [a - up * half, b - up * half, b + up * half, a + up * half];
            if (four[1] - four[0]).cross(four[2] - four[0]).z > 0. {
                four.reverse();
            }
            self.face(&four, look);
        }
    }
    /// A ring or a socket: an outer round of `wide` radius, its edges broken by
    /// `soft`, and a hexagonal hole.
    pub fn socket(&mut self, flats: f64, wide: f64, heights: [f64; 2], soft: f64, look: Look) {
        const SIDES: usize = 6 * 8;
        let [low, high] = heights;
        let edge: Vec<_> = (0..=4)
            .map(|k| {
                let (sin, cos) = (0.125 * PI * f64::from(k)).sin_cos();
                (wide - soft * (1. - sin), soft * (1. - cos))
            })
            .collect();
        let foot = edge.iter().map(|(r, y)| (*r, low + y));
        let top = edge.iter().rev().map(|(r, y)| (*r, high - y));
        let whole: Vec<_> = foot.chain(top).collect();
        self.lathe(&whole, SIDES, look);
        let at = |i: usize, out: bool, y: f64| {
            let angle = TAU * i as f64 / SIDES as f64;
            let past = (angle % (PI / 3.)) - PI / 6.;
            let r = if out {
                wide - soft
            } else {
                0.5 * flats / past.cos()
            };
            V::new(r * angle.sin(), y, r * angle.cos())
        };
        for i in 0..SIDES {
            let j = i + 1;
            let hole = [
                at(j, false, low),
                at(i, false, low),
                at(i, false, high),
                at(j, false, high),
            ];
            let top = [
                at(i, true, high),
                at(j, true, high),
                at(j, false, high),
                at(i, false, high),
            ];
            let foot = [
                at(i, false, low),
                at(j, false, low),
                at(j, true, low),
                at(i, true, low),
            ];
            [hole, top, foot].iter().for_each(|f| self.face(f, look));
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
