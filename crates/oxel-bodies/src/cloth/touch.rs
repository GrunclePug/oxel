//! Contacts: of layers with each other, and of cloth with bodies. All of them are
//! solved together, so that a layer between a body and another layer feels both.
use crate::cloth::wide::Trio;
use glam::{DQuat, DVec3, Mat3A, Quat, Vec3A};
use std::sync::Arc;

/// No body.
pub const NONE: usize = usize::MAX;

/// Something that presses along a normal and rubs across it.
#[derive(Clone, Copy, Debug)]
pub struct Touch {
    /// Points of the cloth and their shares, negative for those on the other side.
    pub at: [usize; 4],
    pub by: [f32; 4],
    pub normal: Vec3A,
    /// How far it would be apart, less than what it shall be, if no point had
    /// gone anywhere since the tick began.
    pub base: f32,
    /// How far the points went from there until the step began, and the body in
    /// this step.
    pub was: Vec3A,
    pub grip: f32,
    /// The body, and the way from its middle.
    pub body: usize,
    pub arm: Vec3A,
    /// N, along the normal and across it.
    pub load: f32,
    pub rub: Vec3A,
    /// Who keeps its load for the next step.
    pub from: u32,
}

/// A body near the cloth. It goes on its way, and what the cloth does to it adds
/// up here.
#[derive(Clone, Debug)]
pub struct Solid {
    pub form: Form,
    /// Its middle, how it is turned, m/s and rad/s, all when the tick begins.
    pub at: DVec3,
    pub turn: DQuat,
    pub speed: Vec3A,
    pub spin: Vec3A,
    /// 1/kg and 1/(kg m²) along the axes of the world. 0 for what does not give way.
    pub light: Vec3A,
    pub loose: Mat3A,
    pub grip: f32,
    /// What else speeds it up, m/s², for a body that nobody else moves meanwhile.
    pub fall: Vec3A,
    /// N/m that shakes it if it feels its pushes only after the tick.
    pub firm: f32,
    /// N s and N m s about its middle, from the cloth in this tick.
    pub push: Vec3A,
    pub twist: Vec3A,
    /// m and rad in this step because of the cloth.
    pub slide: Vec3A,
    pub roll: Vec3A,
    /// Its way since the tick began.
    pub gone: Vec3A,
    pub turned: Quat,
}
impl Solid {
    pub fn fixed(form: Form, at: DVec3) -> Self {
        Self {
            form,
            at,
            turn: DQuat::IDENTITY,
            speed: Vec3A::ZERO,
            spin: Vec3A::ZERO,
            light: Vec3A::ZERO,
            loose: Mat3A::ZERO,
            grip: 0.3,
            fall: Vec3A::ZERO,
            firm: f32::INFINITY,
            push: Vec3A::ZERO,
            twist: Vec3A::ZERO,
            slide: Vec3A::ZERO,
            roll: Vec3A::ZERO,
            gone: Vec3A::ZERO,
            turned: Quat::IDENTITY,
        }
    }
    /// A body of `mass` kg with these moments of inertia about its own axes.
    pub fn free(form: Form, at: DVec3, turn: DQuat, mass: f32, inertia: Vec3A) -> Self {
        let axes = Mat3A::from_quat(turn.as_quat());
        Self {
            turn,
            light: Vec3A::splat(1. / mass),
            loose: axes * Mat3A::from_diagonal((1. / inertia).into()) * axes.transpose(),
            ..Self::fixed(form, at)
        }
    }
    /// How far a place on it goes in `h` seconds.
    pub fn goes(&self, arm: Vec3A, h: f32) -> Vec3A {
        (self.speed + self.spin.cross(arm)) * h
    }
    /// Its middle, from `mid`, and how it is turned.
    pub fn pose(&self, mid: DVec3) -> (Vec3A, Quat) {
        (
            (self.at - mid).as_vec3a() + self.gone,
            self.turned * self.turn.as_quat(),
        )
    }
    /// Its way since the tick began and how it has turned, `h` seconds from now.
    fn after(&self, h: f32) -> (Vec3A, Quat) {
        let turn = Quat::from_scaled_axis((self.spin * h).into());
        (self.gone + self.speed * h, (turn * self.turned).normalize())
    }
    /// The body goes on for `h` seconds.
    pub fn go(&mut self, h: f32) {
        (self.gone, self.turned) = self.after(h);
    }
    /// Where [`Solid::pose`] will be if it goes on for `h` seconds.
    pub fn pose_after(&self, mid: DVec3, h: f32) -> (Vec3A, Quat) {
        let (gone, turned) = self.after(h);
        (
            (self.at - mid).as_vec3a() + gone,
            turned * self.turn.as_quat(),
        )
    }
    /// How far a push at a place on it moves that place at most, 1/kg.
    pub fn gives(&self, arm: Vec3A) -> f32 {
        let axes = [Vec3A::X, Vec3A::Y, Vec3A::Z].map(|n| arm.cross(n));
        self.light.max_element() + axes.iter().map(|r| r.dot(self.loose * *r)).sum::<f32>()
    }
    fn take(&mut self, push: Vec3A, arm: Vec3A) {
        self.slide += push * self.light;
        self.roll += self.loose * arm.cross(push);
    }
}

/// The shape of a body about its middle, m.
#[derive(Clone, Debug)]
pub enum Form {
    /// Nothing that cloth can touch: a post far away, a ring.
    None,
    /// Below y = 0.
    Floor,
    Ball(f32),
    Box(Vec3A),
    /// Radius and half the length along y, round ends not counted.
    Capsule(f32, f32),
    Cylinder(f32, f32),
    /// Sides of a body without hollows, normals and how far they are out, and its
    /// corners.
    Hull(Vec<(Vec3A, f32)>, Vec<Vec3A>),
    /// Ground, by its heights above the middle.
    Relief(Arc<Relief>),
}
/// Heights on a square lattice, in rows along x, one row for each step along z.
#[derive(Clone, Debug, PartialEq)]
pub struct Relief {
    /// Where the first one is, m, and how far it is from one to the next.
    pub corner: [f32; 2],
    pub cell: f32,
    pub wide: usize,
    pub heights: Vec<f32>,
}
impl Relief {
    /// How far a place is above it, and the way out. A single row of heights goes on
    /// level to both sides. Without any there is no ground.
    pub fn gap(&self, p: Vec3A) -> (f32, Vec3A) {
        let rows = self.heights.len().checked_div(self.wide).unwrap_or(0);
        if rows == 0 {
            return (f32::INFINITY, Vec3A::Y);
        }
        let split = |x: f32, corner: f32, n: usize| {
            let x = ((x - corner) / self.cell).clamp(0., n as f32 - 1.);
            let whole = (x as usize).min(n.saturating_sub(2));
            ([whole, (whole + 1).min(n - 1)], x - whole as f32)
        };
        let (([i, k], s), ([j, l], t)) = (
            split(p.x, self.corner[0], self.wide),
            split(p.z, self.corner[1], rows),
        );
        let at = |i: usize, j: usize| self.heights[j * self.wide + i];
        let [a, b, c, d] = [at(i, j), at(k, j), at(i, l), at(k, l)];
        let (low, high) = (a + (b - a) * s, c + (d - c) * s);
        let along = (b - a) * (1. - t) + (d - c) * t;
        let n = Vec3A::new(-along, self.cell, low - high).normalize();
        ((p.y - low - (high - low) * t) * n.y, n)
    }
}
impl Form {
    /// How far a place is outside, and which way out is. Edges are round by
    /// `round`, which lets cloth slip over them. A body thinner than that has rounder
    /// edges than it has room for, so its own half thickness is the most.
    pub fn gap(&self, p: Vec3A, round: f32) -> (f32, Vec3A) {
        let from = |core: Vec3A, inside: (f32, Vec3A), radius: f32| {
            let off = p - core;
            let len = off.length();
            if len > 1e-6 {
                (len - radius, off / len)
            } else {
                (inside.0 - radius, inside.1)
            }
        };
        match self {
            Form::None => (f32::INFINITY, Vec3A::Y),
            Form::Floor => (p.y, Vec3A::Y),
            Form::Relief(r) => r.gap(p),
            Form::Ball(r) => from(Vec3A::ZERO, (0., Vec3A::Y), *r),
            Form::Box(half) => {
                let round = round.min(half.min_element().max(0.));
                let core = *half - round;
                let near = p.clamp(-core, core);
                let out = p.abs() - core;
                let k = if out.x > out.y && out.x > out.z {
                    0
                } else if out.y > out.z {
                    1
                } else {
                    2
                };
                let mut n = Vec3A::ZERO;
                n[k] = 1f32.copysign(p[k]);
                from(near, (out[k], n), round)
            }
            Form::Capsule(r, half) => from(Vec3A::Y * p.y.clamp(-half, *half), (0., Vec3A::X), *r),
            Form::Cylinder(r, half) => {
                let round = round.min(r.min(*half).max(0.));
                let (r, half) = (r - round, half - round);
                let flat = Vec3A::new(p.x, 0., p.z);
                let wide = flat.length();
                let out = if wide > 1e-6 { flat / wide } else { Vec3A::X };
                let near = out * wide.min(r) + Vec3A::Y * p.y.clamp(-half, half);
                let (side, end) = (wide - r, p.y.abs() - half);
                let inside = if side > end {
                    (side, out)
                } else {
                    (end, Vec3A::Y * 1f32.copysign(p.y))
                };
                from(near, inside, round)
            }
            Form::Hull(sides, _) if sides.is_empty() => (f32::INFINITY, Vec3A::Y),
            Form::Hull(sides, _) => sides.iter().map(|(n, out)| (n.dot(p) - out, *n)).fold(
                (f32::NEG_INFINITY, Vec3A::Y),
                |a, b| if b.0 > a.0 { b } else { a },
            ),
        }
    }
    /// The place between `a` and `b` that is deepest in the body or nearest to it:
    /// its share of `b`, how far it is outside, and which way out is. None where
    /// that is one of the two.
    pub fn over(&self, [a, b]: [Vec3A; 2], round: f32) -> Option<(f32, f32, Vec3A)> {
        // Distance to a body without hollows is itself without hollows, so on a line
        // it has one lowest place. Two slopes that meet over it close in on it.
        let along = b - a;
        let long = along.length();
        let look = |s: f32| {
            let (gap, n) = self.gap(a + along * s, round);
            (s, gap, n, n.dot(along))
        };
        let (mut low, mut high) = (look(0.), look(1.));
        let flat = 0.1 * round;
        if low.3 > -flat || high.3 < flat {
            return None;
        }
        let meet = |low: (f32, f32, Vec3A, f32), high: (f32, f32, Vec3A, f32)| {
            let s = (low.1 - high.1 + high.3 * high.0 - low.3 * low.0) / (high.3 - low.3);
            s.clamp(low.0, high.0)
        };
        for k in 0..8 {
            let s = meet(low, high);
            let next = look(if k % 2 == 0 {
                s
            } else {
                0.5 * (low.0 + high.0)
            });
            if next.3.abs() < 0.01 * long {
                return Some((next.0, next.1, next.2));
            }
            let done =
                (next.0 - s).abs() < 1e-6 && next.1 - (low.1 + low.3 * (s - low.0)) < 1e-3 * round;
            if next.3 < 0. {
                low = next
            } else {
                high = next
            }
            if done {
                break;
            }
        }
        // Across the line, between the two sides that it lies over.
        let n = (low.2 * high.3 - high.2 * low.3).try_normalize()?;
        let s = meet(low, high);
        let gap = low.1 + low.3 * (s - low.0);
        Some((s, gap / n.dot(low.2).max(0.1), n))
    }
    /// Corners that can come through between the points of a cloth.
    pub fn corners(&self) -> usize {
        match self {
            Form::Box(_) => 8,
            Form::Hull(_, corners) => corners.len(),
            _ => 0,
        }
    }
    pub fn corner(&self, k: usize) -> Vec3A {
        match self {
            Form::Box(half) => Vec3A::from_array(std::array::from_fn(|i| {
                if k >> i & 1 == 1 { half[i] } else { -half[i] }
            })),
            Form::Hull(_, corners) => corners[k],
            _ => Vec3A::ZERO,
        }
    }
    /// Where a corner comes through a triangle or is about to: shares of the
    /// corners of the triangle, how far it is away, and which way out is. None where a
    /// side of the triangle gets it off the body: what lies beside an edge of that would
    /// else be pushed around its end.
    pub fn through(
        &self,
        k: usize,
        [a, b, c]: [Vec3A; 3],
        round: f32,
    ) -> Option<(Vec3A, f32, Vec3A)> {
        let corner = self.corner(k);
        let n = (b - a).cross(c - a).try_normalize()?;
        let n = if n.dot(corner) < 0. { -n } else { n };
        // What is behind the middle of the body or deep in it did not come over this
        // corner. Whether other corners are beyond the triangle as well tells nothing: a
        // sag of 2 mm is enough for that, 60 cm further on.
        let gap = n.dot(a - corner);
        let long = (b - a).length().max((c - a).length());
        if n.dot(a) <= 0. || gap < -0.5 * long {
            return None;
        }
        let shares = |corner: Vec3A| {
            let by = shares(corner - a, b - a, c - a);
            (by.min_element() > 0.).then_some(by)
        };
        let by = shares(corner)?;
        // What has come out stands on the triangle with a part of the body.
        if gap < 0. && self.gap(corner + n * gap, 0.).0 > 0.1 * round {
            return None;
        }
        let frees = |side: [Vec3A; 2]| {
            let ends = side.map(|p| self.gap(p, round));
            let between = self.over(side, round).map(|(_, gap, n)| (gap, n));
            let all = ends.into_iter().chain(between);
            let (gap, n) = all.min_by(|a, b| a.0.total_cmp(&b.0)).expect("two ends");
            gap < 0.5 * round && shares(corner - n * (round - gap)).is_none()
        };
        let sides = [[a, b], [b, c], [c, a]];
        (!sides.into_iter().any(frees)).then_some((by, gap, n))
    }
    /// How far the body has come through a triangle, m, for a picture and for tests.
    /// Less than 0 is how near it is.
    pub fn shows(&self, [a, b, c]: [Vec3A; 3]) -> f32 {
        let at = |i: i32, j: i32| a + (b - a) * (0.25 * i as f32) + (c - a) * (0.25 * j as f32);
        let on = (0..=4).flat_map(|i| (0..=4 - i).map(move |j| (i, j)));
        let deep = on.map(|(i, j)| -self.gap(at(i, j), 0.).0);
        let deep = deep.fold(f32::NEG_INFINITY, f32::max);
        // Next to an edge a side of the body is nearer to the triangle than its corner has
        // come out. That stands out if the way back from it leads through the body to a
        // place within the triangle.
        let Some(n) = (b - a).cross(c - a).try_normalize() else {
            return deep;
        };
        let n = if n.dot(a) < 0. { -n } else { n };
        let out = (0..self.corners()).filter_map(|k| {
            let corner = self.corner(k);
            let out = n.dot(corner - a);
            let within = shares(corner - a, b - a, c - a).min_element() > 0.;
            let own = self.gap(corner - n * out, 0.).0 < 1e-4;
            (out > 0. && within && own).then_some(out)
        });
        out.fold(deep, f32::max)
    }
    /// A ball around the middle that holds all of it.
    pub fn reach(&self) -> f32 {
        match self {
            Form::None => 0.,
            Form::Floor | Form::Relief(_) => f32::INFINITY,
            Form::Ball(r) => *r,
            Form::Box(half) => half.length(),
            Form::Capsule(r, half) => r + half,
            Form::Cylinder(r, half) => r.hypot(*half),
            Form::Hull(_, corners) => corners.iter().map(|c| c.length()).fold(0., f32::max),
        }
    }
}

/// Shares in the place of a triangle that is nearest to `p`, all from corner a.
pub(crate) fn shares(p: Vec3A, ab: Vec3A, ac: Vec3A) -> Vec3A {
    let (aa, bb, ab_ac) = (ab.dot(ab), ac.dot(ac), ab.dot(ac));
    let (x, y) = (ab.dot(p), ac.dot(p));
    let den = (aa * bb - ab_ac * ab_ac).max(1e-20);
    let (v, w) = ((bb * x - ab_ac * y) / den, (aa * y - ab_ac * x) / den);
    if v >= 0. && w >= 0. && v + w <= 1. {
        return Vec3A::new(1. - v - w, v, w);
    }
    let bc = ac - ab;
    let t = [x / aa, y / bb, (p - ab).dot(bc) / bc.dot(bc)].map(|t| t.clamp(0., 1.));
    let all = [
        Vec3A::new(1. - t[0], t[0], 0.),
        Vec3A::new(1. - t[1], 0., t[1]),
        Vec3A::new(0., 1. - t[2], t[2]),
    ];
    let far = |s: &Vec3A| (ab * s.y + ac * s.z - p).length_squared();
    all.into_iter()
        .min_by(|a, b| far(a).total_cmp(&far(b)))
        .expect("three sides")
}

/// How often all contacts are gone through in a step.
const ROUNDS: usize = 2;

/// Solves all contacts. `touches` come with the loads of the last step, in N, and
/// leave with those of this one. `go` is moved along.
pub fn solve(touches: &mut [Touch], go: &mut Trio, light: &[f32], solids: &mut [Solid], h: f32) {
    solve_with(touches, go, light, solids, h, &mut vec![]);
}
/// The same with room to work in, for who solves in every step.
pub fn solve_with(
    touches: &mut [Touch],
    go: &mut Trio,
    light: &[f32],
    solids: &mut [Solid],
    h: f32,
    gives: &mut Vec<f32>,
) {
    solve_with_rounds(touches, go, light, solids, h, ROUNDS, gives);
}
/// The same with a configurable sweep count.
pub fn solve_with_rounds(
    touches: &mut [Touch],
    go: &mut Trio,
    light: &[f32],
    solids: &mut [Solid],
    h: f32,
    rounds: usize,
    gives: &mut Vec<f32>,
) {
    let hh = h * h;
    for t in &mut *touches {
        (t.load, t.rub) = (t.load * hh, t.rub * hh);
        t.push(t.normal * t.load + t.rub, go, light, solids);
    }
    gives.clear();
    gives.extend(touches.iter().map(|t| t.gives(light, solids)));
    for _ in 0..rounds.max(1) {
        for (t, give) in touches.iter_mut().zip(&*gives) {
            if *give <= 0. {
                continue;
            }
            let to: Vec3A = (0..4).map(|i| go.get(t.at[i]) * t.by[i]).sum();
            let to = match solids.get(t.body) {
                Some(b) => to - b.slide - b.roll.cross(t.arm),
                None => to,
            };
            let gap = t.base + t.normal.dot(to);
            let load = (t.load - gap / give).max(0.);
            let slip = to - t.was;
            let slip = slip - t.normal * t.normal.dot(slip);
            let rub = (t.rub - slip / *give).clamp_length_max(t.grip * load);
            let more = t.normal * (load - t.load) + rub - t.rub;
            (t.load, t.rub) = (load, rub);
            t.push(more, go, light, solids);
        }
    }
    for t in touches {
        (t.load, t.rub) = (t.load / hh, t.rub / hh);
    }
}
impl Touch {
    #[inline(always)]
    fn push(&self, by: Vec3A, go: &mut Trio, light: &[f32], solids: &mut [Solid]) {
        for i in 0..4 {
            let k = self.at[i];
            go.set(k, go.get(k) + by * (self.by[i] * light[k]));
        }
        if let Some(b) = solids.get_mut(self.body) {
            b.take(-by, self.arm);
        }
    }
    /// m along the normal per N s².
    fn gives(&self, light: &[f32], solids: &[Solid]) -> f32 {
        let own: f32 = (0..4)
            .map(|i| self.by[i] * self.by[i] * light[self.at[i]])
            .sum();
        let body = solids.get(self.body).map_or(0., |b| {
            let round = self.arm.cross(self.normal);
            self.normal.dot(b.light * self.normal) + round.dot(b.loose * round)
        });
        own + body
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_corner_leaves_cloth_beyond_the_body_alone() {
        let form = Form::Box(Vec3A::new(0.3, 0.15, 0.3));
        let (corner, k) = (form.corner(7), 7);
        let out = corner.normalize();
        let across = out.cross(Vec3A::Y).normalize();
        let up = across.cross(out);
        // A triangle across the way out, `deep` within the corner.
        let gap = |deep: f32| {
            let at = corner - out * deep;
            let side = |a: f32| at + 0.1 * (across * a.cos() + up * a.sin());
            let found = form.through(k, [side(0.), side(2.1), side(4.2)], 2e-3);
            found.map(|(_, gap, _)| gap)
        };
        assert!((gap(0.01).unwrap() + 0.01).abs() < 1e-4);
        assert!((gap(-0.01).unwrap() - 0.01).abs() < 1e-4);
        // Behind the next corner, and behind the whole box.
        assert_eq!((gap(0.2), gap(1.2)), (None, None));
    }
    /// Cloth that comes down over a corner and almost along an edge. All of its points
    /// and sides keep their distance, and the corner is 4 mm through between them.
    #[test]
    fn a_corner_that_no_side_feels_is_felt() {
        const THICK: f32 = 2e-3;
        let form = Form::Box(Vec3A::new(0.3, 0.15, 0.3));
        let at = [
            Vec3A::new(0.2249, 0.1587, 0.2818),
            Vec3A::new(0.3245, 0.1501, 0.2791),
            Vec3A::new(0.2897, 0.1230, 0.3754),
        ];
        for (i, p) in at.into_iter().enumerate() {
            let next = at[(i + 1) % 3];
            let gaps = (0..=100).map(|s| form.gap(p.lerp(next, s as f32 / 100.), THICK).0);
            assert!(gaps.fold(f32::INFINITY, f32::min) > THICK);
        }
        let (by, gap, n) = form.through(7, at, THICK).expect("the corner is through");
        assert!((gap + 0.004).abs() < 2e-4, "{gap}");
        assert!(by.min_element() > 0.1 && n.y > 0.9, "{by} {n}");
    }
    /// Cloth that hangs over a corner and sags beside it. Its plane goes below the next
    /// corner, which is 60 cm away and has nothing to do with that.
    #[test]
    fn a_corner_under_cloth_that_sags_is_felt() {
        let form = Form::Box(Vec3A::new(0.3, 0.15, 0.3));
        let at = [
            Vec3A::new(-0.3050, 0.1539, 0.2986),
            Vec3A::new(-0.2052, 0.1520, 0.3002),
            Vec3A::new(-0.3026, 0.0848, 0.3766),
        ];
        let (_, gap, n) = form.through(6, at, 2e-3).expect("the corner is felt");
        assert!((gap - 0.002).abs() < 5e-4, "{gap}");
        assert!(n.dot(at[0] - form.corner(7)) < 0.);
    }
    /// The edge of a plate is shorter than a triangle is wide. Both of its corners are
    /// through the same one, and no side feels them.
    #[test]
    fn both_corners_of_a_thin_plate_are_felt() {
        let form = Form::Box(Vec3A::new(0.3, 0.01, 0.3));
        let (n, along) = (Vec3A::new(1., 0., 1.), Vec3A::new(1., 0., -1.));
        let foot = Vec3A::new(0.3, 0., 0.3) - n.normalize() * 0.005;
        let at = [[-0.05, -0.03], [0.05, -0.03], [0., 0.06]];
        let at = at.map(|[x, y]| foot + along.normalize() * x + Vec3A::Y * y);
        for k in [5, 7] {
            let (_, gap, _) = form.through(k, at, 2e-3).expect("the corner is felt");
            assert!((gap + 0.005).abs() < 1e-4, "{gap}");
        }
    }
    /// Cloth that lies beside an edge of the body and almost flat, higher than its end.
    /// The side next to the edge leans on it, and nothing may push it down under there.
    #[test]
    fn cloth_beside_an_edge_stays_there() {
        const THICK: f32 = 2e-3;
        let form = Form::Box(Vec3A::new(0.4, 0.3, 0.5));
        let (out, along) = (Vec3A::new(1., 0., 1.), Vec3A::new(1., 0., -1.));
        let [out, along] = [out, along].map(Vec3A::normalize);
        for slope in [-0.2, -0.1, -0.03, -0.01, 0.01, 0.03, 0.1, 0.2] {
            for high in [0.002, 0.005, 0.012] {
                for outside in [-1e-3, -1e-4, 1e-4, 5e-4, 1e-3, 3e-3] {
                    let edge = Vec3A::new(0.4, high - 0.3, 0.5) + out * outside;
                    let far = edge + (out + Vec3A::Y * slope) * 0.08;
                    let at = [edge - along * 0.05, edge + along * 0.05, far];
                    assert_eq!(
                        form.through(5, at, THICK),
                        None,
                        "{outside} m, {high} m up, {slope}"
                    );
                }
            }
        }
    }
    /// A corner 5 mm out of a triangle across an edge, where no place on the triangle is
    /// a millimetre deep in the body.
    #[test]
    fn a_corner_shows_as_far_as_it_stands_out() {
        let form = Form::Box(Vec3A::new(0.4, 0.3, 0.5));
        let n = Vec3A::new(0.63, 0.03, 0.78).normalize();
        let foot = form.corner(7) - n * 0.005;
        let up = (Vec3A::Y - n * n.y).normalize();
        let side = up.cross(n);
        let at = [[-0.05, -0.002], [0.05, -0.002], [0., 0.06]];
        let at = at.map(|[x, y]| foot + side * x + up * y);
        let deep = form.shows(at);
        assert!((deep - 0.005).abs() < 1e-4, "{deep}");
        assert!(form.shows(at.map(|p| p + n * 0.007)) < 0.);
    }
}
