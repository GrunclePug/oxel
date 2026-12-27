//! What the boat looks like. The outside of the hull follows the same lines as
//! its physics, the blades the same table as the propeller. Everything else is
//! built on it from plates, tubes and turned parts. Axes of the hull: +Z ahead
//! of the stern, +Y up from the keel, +X to port, metres.
pub mod skiff;

use crate::{
    craft::Pose,
    designs,
    limbs::{CASE, OVER, Wing, along, foil, wings},
    prop::Propeller,
    shapes::Workboat,
    vessel::{Drive, Vessel},
};
use glam::{DQuat, DVec2, DVec3, dvec2, dvec3};
use oxel_ground::Location;
use std::f64::consts::{PI, TAU};

/// A corner of a triangle. Colours are linear.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Corner {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub colour: [f32; 3],
    pub rough: f32,
    pub metal: f32,
    /// Light of its own, as a multiple of its colour.
    pub glow: f32,
}
/// Triangles that move as one, wound counter-clockwise from outside.
#[derive(Clone, Debug, Default)]
pub struct Shape {
    pub corners: Vec<Corner>,
    pub triangles: Vec<u32>,
    /// Writes depth and no colour: it covers the open well, so that the lake is
    /// not drawn inside the boat.
    pub lid: bool,
}
/// One shape at a place.
#[derive(Clone, Copy, Debug)]
pub struct Part {
    /// Index into [`shapes`].
    pub shape: usize,
    pub at: Location,
    pub turn: DQuat,
}

/// Colour, how rough it is and how much of a metal.
#[derive(Clone, Copy)]
pub struct Paint(pub [f32; 3], pub f32, pub f32);
const METAL: Paint = Paint([0.50, 0.51, 0.52], 0.42, 0.85);
const WELD: Paint = Paint([0.36, 0.37, 0.38], 0.55, 0.8);
const BOTTOM: Paint = Paint([0.035, 0.05, 0.075], 0.6, 0.);
const HULL: Paint = Paint([0.60, 0.13, 0.025], 0.32, 0.);
const WHITE: Paint = Paint([0.74, 0.75, 0.74], 0.35, 0.);
const DECK: Paint = Paint([0.17, 0.175, 0.18], 0.85, 0.1);
const RUBBER: Paint = Paint([0.018, 0.018, 0.02], 0.8, 0.);
const GLASS: Paint = Paint([0.012, 0.018, 0.022], 0.06, 0.);
const COWL: Paint = Paint([0.028, 0.030, 0.034], 0.22, 0.1);
const STEEL: Paint = Paint([0.55, 0.55, 0.56], 0.25, 1.);
const RING: Paint = Paint([0.78, 0.16, 0.02], 0.6, 0.);

/// From the transom to the pin of an engine that is clamped on it, m.
const CLAMP: f64 = 0.15;

impl Shape {
    fn corner(&mut self, p: DVec3, n: DVec3, paint: Paint) -> u32 {
        let Paint(colour, rough, metal) = paint;
        self.corners.push(Corner {
            position: p.as_vec3().to_array(),
            normal: n.normalize_or(DVec3::Y).as_vec3().to_array(),
            colour,
            rough,
            metal,
            glow: 0.,
        });
        self.corners.len() as u32 - 1
    }
    /// A flat plate through points that run counter-clockwise seen from outside.
    pub fn plate(&mut self, points: &[DVec3], paint: Paint) {
        let n = (points[1] - points[0]).cross(points[2] - points[0]);
        let first = self.corners.len() as u32;
        for p in points {
            self.corner(*p, n, paint);
        }
        for i in 1..points.len() as u32 - 1 {
            self.triangles.extend([first, first + i, first + i + 1]);
        }
    }
    /// Rows of points joined to a smooth skin. `closed` joins the ends of each
    /// row. Seen from outside, rows run on to the left of the way along a row.
    fn skin(&mut self, rows: &[Vec<DVec3>], closed: bool, paint: impl Fn(DVec3) -> Paint) {
        let (n, m) = (rows.len(), rows[0].len());
        let first = self.corners.len() as u32;
        for i in 0..n {
            for j in 0..m {
                let (up, down) = (&rows[(i + 1).min(n - 1)], &rows[i.saturating_sub(1)]);
                let row = &rows[i];
                let (next, last) = if closed {
                    (row[(j + 1) % m], row[(j + m - 1) % m])
                } else {
                    (row[(j + 1).min(m - 1)], row[j.saturating_sub(1)])
                };
                let mut normal = (next - last).cross(up[j] - down[j]);
                if normal.length() < 1e-9 {
                    // A pole: the way the skin closes.
                    normal = if i == 0 {
                        rows[0][0] - rows[1][0]
                    } else {
                        rows[n - 1][0] - rows[n - 2][0]
                    };
                }
                self.corner(row[j], normal, paint(row[j]));
            }
        }
        let across = if closed { m } else { m - 1 };
        for i in 0..n as u32 - 1 {
            for j in 0..across as u32 {
                let k = (j + 1) % m as u32;
                let [a, b] = [first + i * m as u32, first + (i + 1) * m as u32];
                self.triangles
                    .extend([a + j, a + k, b + k, a + j, b + k, b + j]);
            }
        }
    }
    /// A box with its edges cut by `cut`, from its middle, half sizes and turn.
    pub fn block(&mut self, middle: DVec3, half: DVec3, cut: f64, turn: DQuat, paint: Paint) {
        let cut = cut.min(half.min_element() * 0.9);
        let axes = [DVec3::X, DVec3::Y, DVec3::Z];
        let place = |p: DVec3| middle + turn * p;
        for i in 0..3 {
            let (u, v) = (axes[(i + 1) % 3], axes[(i + 2) % 3]);
            let (hu, hv) = (half.dot(u) - cut, half.dot(v) - cut);
            for s in [1., -1.] {
                let out = axes[i] * (s * half.dot(axes[i]));
                let ring = [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)];
                let mut face: Vec<_> = ring
                    .iter()
                    .map(|(a, b)| place(out + u * (a * hu) + v * (b * hv)))
                    .collect();
                if s < 0. {
                    face.reverse();
                }
                self.plate(&face, paint);
            }
            // The four cut edges along this axis.
            let long = axes[i] * (half.dot(axes[i]) - cut);
            for (a, b) in [(1., 1.), (-1., 1.), (-1., -1.), (1., -1.)] {
                let near = u * (a * half.dot(u)) + v * (b * hv);
                let far = u * (a * hu) + v * (b * half.dot(v));
                let mut face = vec![
                    place(near - long),
                    place(far - long),
                    place(far + long),
                    place(near + long),
                ];
                let n = (face[1] - face[0]).cross(face[2] - face[0]);
                if n.dot(turn * (u * a + v * b)) < 0. {
                    face.reverse();
                }
                self.plate(&face, paint);
            }
        }
        if cut <= 0. {
            return;
        }
        // The cut corners, where three cut edges meet.
        for i in 0..8 {
            let side = |k: usize| if i >> k & 1 == 0 { 1. } else { -1. };
            let sides = DVec3::from_array(std::array::from_fn(side));
            let mut face = axes.map(|a| place(sides * (half - DVec3::splat(cut) + a * cut)));
            if sides.x * sides.y * sides.z < 0. {
                face.reverse();
            }
            self.plate(&face, paint);
        }
    }
    pub fn boxed(&mut self, low: DVec3, high: DVec3, cut: f64, paint: Paint) {
        self.block(
            0.5 * (low + high),
            0.5 * (high - low),
            cut,
            DQuat::IDENTITY,
            paint,
        );
    }
    /// A round bar through points, with flat ends.
    pub fn tube(&mut self, path: &[DVec3], radius: f64, paint: Paint) {
        const ROUND: usize = 10;
        let n = path.len();
        let along = |i: usize| (path[(i + 1).min(n - 1)] - path[i.saturating_sub(1)]).normalize();
        let mut side = along(0).any_orthonormal_vector();
        let rows: Vec<Vec<DVec3>> = (0..n)
            .map(|i| {
                let t = along(i);
                side = (side - t * side.dot(t)).normalize();
                let up = t.cross(side);
                (0..ROUND)
                    .map(|k| {
                        let (s, c) = (TAU * k as f64 / ROUND as f64).sin_cos();
                        path[i] + (side * c + up * s) * radius
                    })
                    .collect()
            })
            .collect();
        self.skin(&rows, true, |_| paint);
        let mut back = rows[0].clone();
        back.reverse();
        self.plate(&back, paint);
        self.plate(&rows[n - 1], paint);
    }
    /// A body turned about an axis: way along it and radius, from its start.
    pub fn turned(&mut self, start: DVec3, axis: DVec3, profile: &[[f64; 2]], paint: Paint) {
        const ROUND: usize = 20;
        let side = axis.any_orthonormal_vector();
        let up = axis.cross(side);
        let rows: Vec<Vec<DVec3>> = profile
            .iter()
            .map(|[way, r]| {
                (0..ROUND)
                    .map(|k| {
                        let (s, c) = (TAU * k as f64 / ROUND as f64).sin_cos();
                        start + axis * *way + (side * c + up * s) * *r
                    })
                    .collect()
            })
            .collect();
        self.skin(&rows, true, |_| paint);
    }
    /// Rounded sections one over the other: middle, half sizes along X and Z,
    /// and how square they are (2 is round).
    fn stack(&mut self, sections: &[(DVec3, DVec2, f64)], paint: impl Fn(DVec3) -> Paint) {
        const ROUND: usize = 28;
        let rows: Vec<Vec<DVec3>> = sections
            .iter()
            .map(|(c, half, square)| {
                (0..ROUND)
                    .map(|k| {
                        // From above, so that the skin faces outwards.
                        let (s, x) = (-TAU * k as f64 / ROUND as f64).sin_cos();
                        let round = |v: f64| v.abs().powf(2. / square).copysign(v);
                        *c + dvec3(half.x * round(x), 0., half.y * round(s))
                    })
                    .collect()
            })
            .collect();
        self.skin(&rows, true, &paint);
        let top = rows.last().expect("a stack has sections").clone();
        self.plate(&top, paint(top[0]));
        let mut foot = rows[0].clone();
        foot.reverse();
        self.plate(&foot, paint(foot[0]));
    }
}

const FLOOR: f64 = 0.46;
/// Thickness of side and cap, m.
const WALL: f64 = 0.09;

fn mirror(p: DVec3, side: f64) -> DVec3 {
    dvec3(p.x * side, p.y, p.z)
}

/// Radius of the rubber rubbing strake, m. The same rail meets other bodies.
pub const FENDER_RADIUS: f64 = 0.062;

/// Centre of the rubber on the port sheer, in hull axes.
pub fn fender(lines: &Workboat, z: f64) -> DVec3 {
    let [x, y] = lines.section(z).side[2];
    dvec3(x + 0.035, y - 0.05, z)
}

/// The hull with everything that is welded to it. Its engines stand up to `reach` from
/// the middle and `hang` behind the transom.
fn hull(lines: &Workboat, [reach, hang]: [f64; 2]) -> Shape {
    let mut s = Shape::default();
    const N: usize = 48;
    let at = |i: usize| lines.length * i as f64 / N as f64;
    let corner = |z: f64, k: usize| {
        let p = lines.section(z).side[k];
        dvec3(p[0], p[1], z)
    };
    // The floor climbs with the bottom towards the ramp.
    let floor = |z: f64| FLOOR.max(corner(z, 1).y + 0.03);
    for side in [1., -1.] {
        let strip = |from: &dyn Fn(f64) -> DVec3,
                     to: &dyn Fn(f64) -> DVec3,
                     cuts: usize|
         -> Vec<Vec<DVec3>> {
            (0..=cuts)
                .map(|j| {
                    let t = j as f64 / cuts as f64;
                    let mut row: Vec<_> = (0..=N)
                        .map(|i| mirror(from(at(i)).lerp(to(at(i)), t), side))
                        .collect();
                    if side < 0. {
                        row.reverse();
                    }
                    row
                })
                .collect()
        };
        // Bottom, with a spray rail half way up and one at the chine.
        s.skin(
            &strip(&|z| corner(z, 0), &|z| corner(z, 1), 2),
            false,
            |_| BOTTOM,
        );
        // Side: the coats meet a hand over the water line of the loaded boat.
        let boot = |z: f64| {
            let (c, g) = (corner(z, 1), corner(z, 2));
            c.lerp(g, ((0.5 - c.y) / (g.y - c.y)).clamp(0., 0.98))
        };
        s.skin(&strip(&|z| corner(z, 1), &boot, 1), false, |_| BOTTOM);
        s.skin(&strip(&boot, &|z| corner(z, 2), 1), false, |_| HULL);
        let rail = |share: f64, out: f64, length: f64| {
            let rows: Vec<DVec3> = (0..=N)
                .map(&at)
                .filter(|z| *z < length)
                .map(|z| {
                    let (k, c) = (corner(z, 0), corner(z, 1));
                    mirror(k.lerp(c, share) + dvec3(out, -0.008, 0.), side)
                })
                .collect();
            rows
        };
        s.tube(&rail(0.5, 0., 8.2), 0.022, BOTTOM);
        s.tube(&rail(1., 0.012, 9.4), 0.028, BOTTOM);
        // A white band under the rubber.
        let line = |t: f64, out: f64| {
            move |z: f64| corner(z, 1).lerp(corner(z, 2), t) + dvec3(out, 0., 0.)
        };
        s.skin(
            &strip(&line(0.70, 0.004), &line(0.80, 0.004), 1),
            false,
            |_| WHITE,
        );
        // Rubber all along the sheer.
        let fender: Vec<_> = (0..=N)
            .map(|i| mirror(fender(lines, at(i)), side))
            .collect();
        s.tube(&fender, FENDER_RADIUS, RUBBER);
        // Cap and inner side down to the floor.
        let inner = |z: f64| corner(z, 2) - dvec3(WALL, 0., 0.);
        s.skin(&strip(&|z| corner(z, 2), &inner, 1), false, |_| METAL);
        let foot = |z: f64| dvec3(inner(z).x - 0.03, floor(z) - 0.02, z);
        s.skin(&strip(&inner, &foot, 1), false, |_| WHITE);
        // Frames inside, and a hand rail over them.
        for i in 0..8 {
            let z = 2.4 + 0.8 * i as f64;
            let p = inner(z);
            let low = mirror(dvec3(p.x - 0.05, floor(z), z), side);
            let high = mirror(dvec3(p.x - 0.01, p.y - 0.02, z), side);
            s.block(
                0.5 * (low + high),
                dvec3(0.022, 0.5 * (high.y - low.y), 0.03),
                0.006,
                DQuat::IDENTITY,
                WELD,
            );
        }
        let over = |z: f64, up: f64| mirror(corner(z, 2) + dvec3(-0.05, up, 0.), side);
        let mut path = vec![over(2.2, 0.), over(2.25, 0.2), over(2.4, 0.3)];
        path.extend((0..=14).map(|i| over(2.7 + 0.35 * i as f64, 0.32)));
        path.extend([over(7.85, 0.3), over(8., 0.2), over(8.05, 0.)]);
        s.tube(&path, 0.021, STEEL);
        for i in 1..5 {
            let z = 2.2 + 1.17 * i as f64;
            s.tube(&[over(z, 0.), over(z, 0.32)], 0.017, STEEL);
        }
        // Tyres hang over the side.
        for z in [2.6, 5.2, 7.4] {
            let p = mirror(
                corner(z, 1).lerp(corner(z, 2), 0.42) + dvec3(0.1, 0., 0.),
                side,
            );
            wheel(&mut s, p, DVec3::X * side, 0.24, 0.085, RUBBER);
            s.tube(&[p + dvec3(0., 0.2, 0.), over(z, 0.02)], 0.012, WHITE);
        }
        // Cleats and a bollard forward.
        for z in [0.35, 4.4, 8.75] {
            let p = mirror(corner(z, 2) - dvec3(0.045, -0.045, 0.), side);
            s.tube(&[p - DVec3::Z * 0.12, p + DVec3::Z * 0.12], 0.016, STEEL);
            s.tube(&[p - DVec3::Y * 0.045, p], 0.018, STEEL);
        }
    }
    // Stern: a flat plate, and the bracket that carries the engines.
    let (k, c, g) = (corner(0., 0), corner(0., 1), corner(0., 2));
    let boot = c.lerp(g, (0.5 - c.y) / (g.y - c.y));
    let back = |p: DVec3| mirror(p, -1.);
    s.plate(
        &[k, back(c), back(boot), boot, c].map(|p| p - DVec3::Z * 0.002),
        BOTTOM,
    );
    s.plate(
        &[boot, back(boot), back(g), g].map(|p| p - DVec3::Z * 0.002),
        HULL,
    );
    s.boxed(
        dvec3(-g.x + 0.05, FLOOR, 0.),
        dvec3(g.x - 0.05, g.y, 0.09),
        0.02,
        METAL,
    );
    let wide = reach + 0.45;
    s.boxed(
        dvec3(-wide, 0.16, -CLAMP - hang),
        dvec3(wide, 0.66, 0.02),
        0.03,
        METAL,
    );
    // Bow: under the ramp the hull closes with a plate.
    let l = lines.length;
    let (k, c, g) = (corner(l, 0), corner(l, 1), corner(l, 2));
    s.plate(&[k, c, back(c)], BOTTOM);
    s.plate(&[back(c), c, g, back(g)], HULL);
    // The ramp leans back on it, folded up, with ribs and treads inside.
    let wide = g.x - WALL - 0.03;
    let (hinge, top) = (
        dvec3(0., floor(l - 0.62) + 0.05, l - 0.62),
        dvec3(0., g.y + 0.36, l - 0.1),
    );
    let lean = DQuat::from_rotation_arc(DVec3::Y, (top - hinge).normalize());
    let tall = 0.5 * (top - hinge).length();
    s.block(
        0.5 * (hinge + top),
        dvec3(wide, tall, 0.028),
        0.01,
        lean,
        METAL,
    );
    for i in 0..7 {
        let y = tall * (-0.86 + 1.72 * i as f64 / 6.);
        s.block(
            0.5 * (hinge + top) + lean * dvec3(0., y, -0.045),
            dvec3(wide - 0.06, 0.018, 0.02),
            0.006,
            lean,
            WELD,
        );
    }
    for side in [1., -1.] {
        let edge = 0.5 * (hinge + top) + lean * dvec3(side * (wide - 0.02), 0., 0.03);
        s.block(edge, dvec3(0.03, tall, 0.045), 0.01, lean, HULL);
        let post = dvec3(side * (wide + 0.02), g.y, l - 0.62);
        s.tube(
            &[top + dvec3(side * (wide - 0.05), -0.03, 0.), post],
            0.009,
            STEEL,
        );
        s.boxed(
            post - dvec3(0.05, 0.3, 0.08),
            post + dvec3(0.05, 0.09, 0.08),
            0.015,
            METAL,
        );
    }
    // Floor, with ribs across that keep wheels from sliding.
    let half = |z: f64| corner(z, 2).x - WALL - 0.02;
    let rows: Vec<Vec<DVec3>> = (0..=30)
        .map(|i| {
            let z = 0.05 + (l - 0.35 - 0.05) * i as f64 / 30.;
            vec![dvec3(half(z), floor(z), z), dvec3(-half(z), floor(z), z)]
        })
        .collect();
    let mut rows = rows;
    rows.reverse();
    s.skin(&rows, false, |_| DECK);
    for i in 0..26 {
        let z = 2.35 + 0.25 * i as f64;
        let y = floor(z);
        s.boxed(
            dvec3(-half(z) + 0.1, y, z - 0.012),
            dvec3(half(z) - 0.1, y + 0.011, z + 0.012),
            0.004,
            WELD,
        );
    }
    for x in [-0.95, 0.95] {
        for z in [2.9, 4.4, 5.9, 7.4] {
            wheel(
                &mut s,
                dvec3(x, FLOOR + 0.03, z),
                DVec3::Z,
                0.045,
                0.011,
                STEEL,
            );
        }
    }
    house(&mut s);
    s
}

/// A ring: middle, axis, radius to the middle of its tube, radius of the tube.
fn wheel(s: &mut Shape, middle: DVec3, axis: DVec3, radius: f64, thick: f64, paint: Paint) {
    let side = axis.any_orthonormal_vector();
    let up = axis.cross(side);
    let rows: Vec<Vec<DVec3>> = (0..=24)
        .map(|i| {
            let (a, b) = (TAU * i as f64 / 24.).sin_cos();
            let out = side * b + up * a;
            (0..10)
                .map(|k| {
                    let (a, b) = (-TAU * k as f64 / 10.).sin_cos();
                    middle + out * (radius + thick * b) + axis * (thick * a)
                })
                .collect()
        })
        .collect();
    s.skin(&rows, true, |_| paint);
}

/// The wheelhouse aft, with its mast.
fn house(s: &mut Shape) {
    let (back, front) = (0.55, 1.95);
    let (low, sill, head) = (FLOOR, 1.42, 2.22);
    let wide = 0.78;
    s.boxed(
        dvec3(-wide, low, back),
        dvec3(wide, sill, front),
        0.04,
        WHITE,
    );
    s.boxed(
        dvec3(-wide - 0.008, low + 0.1, back - 0.008),
        dvec3(wide + 0.008, low + 0.2, front + 0.008),
        0.01,
        HULL,
    );
    // Panes lean back at the front. Posts stand between them.
    let lean = 0.16;
    let top = |x: f64, z: f64| dvec3(x * 0.95, head, if z > 1. { z - lean } else { z + 0.03 });
    let foot = |x: f64, z: f64| dvec3(x, sill, z);
    let around = [
        (wide, front),
        (0.26, front),
        (-0.26, front),
        (-wide, front),
        (-wide, 1.25),
        (-wide, back),
        (wide, back),
        (wide, 1.25),
    ];
    let shrink = |x: f64, z: f64| (x * 0.965, 1.25 + (z - 1.25) * 0.965);
    for i in 0..around.len() {
        let (a, b) = (around[i], around[(i + 1) % around.len()]);
        let ((ax, az), (bx, bz)) = (shrink(a.0, a.1), shrink(b.0, b.1));
        s.plate(
            &[foot(bx, bz), foot(ax, az), top(ax, az), top(bx, bz)],
            GLASS,
        );
        s.tube(&[foot(ax, az), top(ax, az)], 0.03, WHITE);
    }
    s.boxed(
        dvec3(-wide - 0.1, head, back - 0.12),
        dvec3(wide + 0.1, head + 0.07, front + 0.06),
        0.03,
        WHITE,
    );
    s.boxed(
        dvec3(-wide - 0.105, head + 0.018, back - 0.125),
        dvec3(wide + 0.105, head + 0.045, front + 0.065),
        0.008,
        HULL,
    );
    // A door in the back, and a life ring beside it.
    s.boxed(
        dvec3(-0.62, low + 0.06, back - 0.015),
        dvec3(-0.02, sill + 0.62, back + 0.02),
        0.012,
        METAL,
    );
    s.boxed(
        dvec3(-0.54, sill - 0.02, back - 0.02),
        dvec3(-0.1, sill + 0.54, back + 0.02),
        0.02,
        GLASS,
    );
    wheel(s, dvec3(0.42, 1.12, back - 0.05), DVec3::Z, 0.2, 0.05, RING);
    // Mast: radar, lights, aerials, horn.
    let roof = head + 0.07;
    for x in [-0.22, 0.22] {
        s.tube(
            &[dvec3(x, roof, 0.75), dvec3(x * 0.6, roof + 0.55, 0.85)],
            0.024,
            METAL,
        );
    }
    s.boxed(
        dvec3(-0.26, roof + 0.55, 0.68),
        dvec3(0.26, roof + 0.58, 1.05),
        0.01,
        METAL,
    );
    s.turned(
        dvec3(0., roof + 0.58, 0.87),
        DVec3::Y,
        &[
            [0., 0.],
            [0., 0.2],
            [0.03, 0.23],
            [0.13, 0.22],
            [0.18, 0.16],
            [0.195, 0.],
        ],
        WHITE,
    );
    s.tube(
        &[dvec3(0., roof + 0.55, 0.72), dvec3(0., roof + 1.05, 0.7)],
        0.014,
        METAL,
    );
    s.turned(
        dvec3(0., roof + 1.05, 0.7),
        DVec3::Y,
        &[[0., 0.], [0., 0.035], [0.08, 0.035], [0.09, 0.]],
        Paint([0.9, 0.9, 0.85], 0.2, 0.),
    );
    for (x, z) in [(-0.68, 0.7), (0.68, 0.7)] {
        s.tube(
            &[dvec3(x, roof, z), dvec3(x * 1.02, roof + 1.5, z - 0.22)],
            0.008,
            WHITE,
        );
    }
    for (x, colour) in [(0.8, [0.55, 0.01, 0.01]), (-0.8, [0.01, 0.4, 0.08])] {
        s.boxed(
            dvec3(x - 0.04, roof, 1.6),
            dvec3(x + 0.04, roof + 0.08, 1.74),
            0.015,
            Paint(colour, 0.2, 0.),
        );
    }
    for x in [-0.5, 0.5] {
        s.turned(
            dvec3(x, roof + 0.08, 1.86),
            DVec3::Z,
            &[[0., 0.], [0., 0.07], [0.09, 0.09], [0.1, 0.082]],
            COWL,
        );
        s.turned(
            dvec3(x, roof + 0.08, 1.955),
            DVec3::Z,
            &[[0., 0.082], [0.008, 0.]],
            Paint([0.85, 0.85, 0.8], 0.1, 0.),
        );
    }
}

/// An outboard about its pivot, without the propeller. What is above the water grows with
/// the engine, the leg with its propeller.
fn engine(drive: &Drive) -> Shape {
    let mut s = Shape::default();
    let d = drive.prop.diameter;
    let plate = 0.5 * d + OVER;
    let leg = d / designs::FIRST_PROPELLER;
    // The plate lies deeper on a longer shaft, and a bracket reaches back to one that
    // is set back.
    let drop = drive.hub.y + plate;
    let big = drive.size;
    // From the hull to the pivot.
    let base = dvec3(0., drive.pivot.y, -CLAMP);
    let p = |x: f64, y: f64, z: f64| dvec3(x, y, z) - base;
    // About the middle of the clamp, which stays where it is.
    let clamp = dvec2(0.6, -0.19);
    let grown = |y: f64, z: f64| {
        let q = clamp + (dvec2(y, z) - clamp) * big;
        p(0., q.x, q.y)
    };
    // Under the water everything lies about the shaft of the propeller.
    let below = |q: DVec3| dvec3(q.x * leg, q.y + drop, along(q.z, leg));
    // Cowling, higher at the back, with a light band.
    let aft = -0.52;
    let tone = |q: DVec3| {
        if (0.70..0.745).contains(&(clamp.x + (q.y + base.y - clamp.x) / big)) {
            METAL
        } else {
            COWL
        }
    };
    let rows = [
        (0.60, 0.19, 0.27, 0.00),
        (0.68, 0.235, 0.36, 0.),
        (0.70, 0.24, 0.365, 0.),
        (0.702, 0.241, 0.366, 0.),
        (0.743, 0.243, 0.368, 0.),
        (0.745, 0.243, 0.368, 0.),
        (0.95, 0.24, 0.37, -0.01),
        (1.12, 0.225, 0.35, -0.03),
        (1.22, 0.19, 0.30, -0.05),
        (1.275, 0.13, 0.22, -0.07),
        (1.29, 0.05, 0.10, -0.08),
    ];
    let rows: Vec<_> = rows
        .iter()
        .map(|&(y, x, z, back)| (grown(y, aft + back), dvec2(x, z) * big, 3.4))
        .collect();
    s.stack(&rows, tone);
    // Trunk down to the leg.
    let rows = [
        (0.62, 0.15, 0.20, -0.46),
        (0.45, 0.105, 0.17, -0.47),
        (0.2, 0.075, 0.15, -0.50),
        (0.02, 0.055, 0.15, -0.53),
    ];
    let rows: Vec<_> = rows
        .iter()
        .enumerate()
        .rev()
        .map(|(i, &(y, x, z, at))| {
            // From the size of the engine at its top to that of the leg at its foot.
            let t = i as f64 / 3.;
            let foot = below(dvec3(0., y, at));
            let middle = grown(y, at).lerp(foot - base, t);
            (middle, dvec2(x, z) * (big + (leg - big) * t), 2.4)
        })
        .collect();
    s.stack(&rows, |_| COWL);
    // Bracket.
    for x in [-0.13, 0.13] {
        s.block(
            p(x, 0.5, -0.19),
            dvec3(0.022, 0.2, 0.06),
            0.01,
            DQuat::IDENTITY,
            COWL,
        );
    }
    s.block(
        p(0., 0.52, -0.27),
        dvec3(0.1, 0.13, 0.07),
        0.02,
        DQuat::IDENTITY,
        COWL,
    );
    s.tube(&[p(-0.17, 0.6, -0.2), p(0.17, 0.6, -0.2)], 0.025, STEEL);
    // Plate over the propeller, leg, gearcase and skeg.
    let hub = -plate;
    for Wing { ends, thick } in wings(d) {
        let rows: Vec<Vec<DVec3>> = ends
            .iter()
            .map(|&[y, chord, nose]| {
                (0..24)
                    .map(|k| {
                        let round = foil(-TAU * k as f64 / 24., y, chord, nose, thick);
                        round + DVec3::Y * drop - base
                    })
                    .collect()
            })
            .collect();
        s.skin(&rows, true, |_| COWL);
        s.plate(&rows[1], COWL);
    }
    let fin: Vec<DVec3> = [(0.03, -0.36), (0.1, -0.45), (0.105, -0.72), (0.06, -0.78)]
        .iter()
        .map(|(x, z)| below(dvec3(*x, 0., *z)) - base)
        .collect();
    let mut flat = fin.clone();
    flat.extend(fin.iter().rev().map(|q| dvec3(-q.x, q.y, q.z)));
    let under: Vec<_> = flat.iter().map(|q| *q - DVec3::Y * 0.012).collect();
    let mut over = flat.clone();
    over.reverse();
    let up = (over[1] - over[0]).cross(over[2] - over[0]).y > 0.;
    let (over, under) = if up {
        (over, under)
    } else {
        (flat, under.into_iter().rev().collect())
    };
    s.plate(&over, COWL);
    s.plate(&under, COWL);
    let r = CASE * d;
    s.turned(
        below(dvec3(0., hub, -0.27)) - base,
        DVec3::NEG_Z,
        &[
            [0., 0.],
            [0.02 * leg, 0.45 * r],
            [0.07 * leg, 0.8 * r],
            [0.13 * leg, r],
            [0.2 * leg, r],
            [0.23 * leg, 0.95 * r],
        ],
        COWL,
    );
    // Hoses to the boat.
    s.tube(
        &[
            p(0.05, 0.66, -0.26),
            p(0.07, 0.74, -0.12),
            p(0.06, 0.72, 0.05),
            p(0.05, 0.6, 0.16),
        ],
        0.02,
        RUBBER,
    );
    s
}

/// The propeller about its hub, from the table of its blades.
fn propeller(prop: &Propeller) -> Shape {
    let mut s = Shape::default();
    let radius = 0.5 * prop.diameter;
    let hub = 0.3 * radius;
    let count = prop.blades as usize;
    for blade in 0..count {
        let turn = DQuat::from_rotation_z(TAU * blade as f64 / count as f64);
        let mut rows: Vec<Vec<DVec3>> = vec![];
        for side in [1., -1.] {
            let mut rings: Vec<(f64, f64, f64, f64)> = vec![];
            let first = prop.stations[0];
            rings.push((0.8 * hub, first.chord, first.pitch, first.thick));
            rings.extend(
                prop.stations
                    .iter()
                    .filter(|q| q.r > hub)
                    .map(|q| (q.r, q.chord, q.pitch, q.thick)),
            );
            let last = *rings.last().expect("the first ring is pushed above");
            rings.push((radius, 0.25 * last.1, last.2, last.3));
            rows = rings
                .iter()
                .map(|&(r, chord, pitch, thick)| {
                    (0..=8)
                        .map(|k| {
                            let x = k as f64 / 8. - 0.5;
                            let bulge = side * 0.5 * thick * chord * (1. - 4. * x * x)
                                + 0.03 * chord * (1. - 4. * x * x);
                            turn * prop.blade(r, chord, pitch, x, bulge)
                        })
                        .collect()
                })
                .collect();
            if (side > 0.) != (prop.hand > 0.) {
                rows.iter_mut().for_each(|r| r.reverse());
            }
            s.skin(&rows, false, |_| STEEL);
        }
        let _ = rows;
    }
    s.turned(
        dvec3(0., 0., 0.09),
        DVec3::NEG_Z,
        &[
            [0., 0.],
            [0., 0.9 * hub],
            [0.03, hub],
            [0.16, 0.95 * hub],
            [0.17, 0.8 * hub],
            [0.15, 0.7 * hub],
            [0.15, 0.],
        ],
        STEEL,
    );
    s
}

/// Over the open well, from cap to cap.
fn lid(lines: &Workboat) -> Shape {
    let mut s = Shape {
        lid: true,
        ..Shape::default()
    };
    let rows: Vec<Vec<DVec3>> = (0..=24)
        .rev()
        .map(|i| {
            let z = 0.02 + (lines.length - 0.04) * i as f64 / 24.;
            let g = lines.section(z).side[2];
            [1., -1.]
                .map(|side| dvec3(side * (g[0] - 0.02), g[1] - 0.012, z))
                .to_vec()
        })
        .collect();
    s.skin(&rows, false, |_| METAL);
    s
}

/// The shapes of a boat like the first one with whatever drives it: hull, engine, the
/// propeller for each hand, lid.
pub fn shapes_of(boat: &Vessel) -> Vec<Shape> {
    let lines = &designs::FIRST;
    let drives = &boat.drives;
    let reach = drives.iter().map(|d| d.pivot.x.abs()).fold(0., f64::max);
    let back = -CLAMP - drives[0].pivot.z;
    let mut all = vec![hull(lines, [reach, back.max(0.)]), engine(&drives[0])];
    all.extend([1., -1.].map(|hand| {
        propeller(&Propeller {
            hand,
            ..drives[0].prop.clone()
        })
    }));
    all.push(lid(lines));
    all
}
/// Those of the first boat as it is made.
pub fn shapes() -> Vec<Shape> {
    shapes_of(&designs::first(false))
}

/// Where each shape is when the boat is at `pose`.
pub fn parts(pose: &Pose) -> Vec<Part> {
    let hull = |shape| Part {
        shape,
        at: pose.place(DVec3::ZERO),
        turn: pose.turn,
    };
    let mut out = vec![hull(0)];
    for leg in pose.legs.iter().flatten() {
        let lean = DQuat::from_rotation_y(-leg.steer) * DQuat::from_rotation_x(leg.tilt);
        out.push(Part {
            shape: 1,
            at: pose.place(leg.pivot),
            turn: pose.turn * lean,
        });
        out.push(Part {
            shape: if leg.hand > 0. { 2 } else { 3 },
            at: pose.place(leg.pivot + lean * (leg.hub - leg.pivot)),
            turn: pose.turn * lean * DQuat::from_rotation_z(leg.shaft % (2. * PI)),
        });
    }
    out.push(hull(4));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whatever faces away from what it encloses is lit from the wrong side.
    #[test]
    fn shapes_are_sound() {
        let boat = crate::skiff::Design::example().launch(Location::ZERO, 0.);
        let all = shapes().into_iter().chain(skiff::shapes(&boat));
        for (i, s) in all.enumerate() {
            assert!(!s.triangles.is_empty() && s.triangles.len().is_multiple_of(3));
            assert!(s.triangles.iter().all(|&t| (t as usize) < s.corners.len()));
            assert!(
                s.corners
                    .iter()
                    .all(|c| c.position.iter().chain(&c.normal).all(|v| v.is_finite())),
                "shape {i}"
            );
            let p = |t: u32| glam::Vec3::from(s.corners[t as usize].position).as_dvec3();
            let n = |t: u32| glam::Vec3::from(s.corners[t as usize].normal).as_dvec3();
            let (mut wrong, mut all) = (0., 0.);
            for t in s.triangles.chunks(3) {
                let face = (p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0]));
                all += face.length();
                if face.dot(n(t[0]) + n(t[1]) + n(t[2])) < 0. {
                    wrong += face.length();
                }
            }
            println!(
                "shape {i}: {} corners, {} triangles, {wrong:.4} of {all:.2} m2 wound backwards",
                s.corners.len(),
                s.triangles.len() / 3
            );
            assert!(
                wrong < 0.01 * all,
                "shape {i} is inside out over {wrong} of {all}"
            );
        }
    }
    /// Each edge of a box belongs to two triangles, which run along it in opposite ways.
    #[test]
    fn a_block_is_closed() {
        let mut s = Shape::default();
        let half = DVec3::new(0.5, 1., 2.);
        s.block(DVec3::ONE, half, 0.25, DQuat::IDENTITY, WHITE);
        let at = |t: u32| s.corners[t as usize].position.map(f32::to_bits);
        let mut edges = std::collections::HashMap::new();
        for t in s.triangles.chunks(3) {
            for k in 0..3 {
                *edges.entry((at(t[k]), at(t[(k + 1) % 3]))).or_insert(0) += 1;
            }
        }
        for ((a, b), n) in &edges {
            assert!(
                *n == 1 && edges.get(&(*b, *a)) == Some(&1),
                "{a:?} to {b:?}"
            );
        }
    }
    /// The hull that is seen is the hull that floats.
    #[test]
    fn the_hull_ends_where_the_water_does() {
        let hull = &shapes()[0];
        let low = hull
            .corners
            .iter()
            .map(|c| c.position[1])
            .fold(f32::MAX, f32::min);
        let long = hull
            .corners
            .iter()
            .map(|c| c.position[2])
            .fold(f32::MIN, f32::max);
        assert!((-0.05..=0.).contains(&low), "keel at {low}");
        assert!(
            (long - designs::FIRST.length as f32).abs() < 0.06,
            "bow at {long}"
        );
    }
}
