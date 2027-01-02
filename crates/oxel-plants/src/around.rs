//! What a moving tree meets: the ground below it, the water and the air around
//! it, and bodies that somebody else simulates. Whoever steps a tree looks these
//! up once a tick at the places that the tree names.
use crate::{math::*, moving::Moving};
use oxel_soil::Plate;
use oxel_systems::pieces::{Gives, Piece, Shape as Solid};

/// The ground below one point, as a plane.
#[derive(Clone, Copy, Debug)]
pub struct Bed {
    pub at: DVec3,
    pub normal: DVec3,
    /// Friction of wood on it.
    pub grip: f64,
    /// Depth of the rut that is already there, m.
    pub rut: f64,
    /// Half the distance between the stones or bumps on which a log comes to lie.
    /// It has to climb them to roll, m.
    pub rough: f64,
    /// How it gives way under a trunk.
    pub soft: Plate,
}
impl Bed {
    /// Firm level ground at a height.
    pub fn flat(height: f64) -> Self {
        Self {
            at: dvec3(0., height, 0.),
            normal: DVec3::Y,
            grip: crate::moving::SLIDES,
            rut: 0.,
            rough: 0.01,
            soft: Plate::through(1e5, 0.05),
        }
    }
    /// Pressure that it bears once something is `deep` in it, Pa.
    pub fn bears(&self, deep: f64) -> f64 {
        self.soft.pressure(self.rut + deep.max(0.))
    }
}
/// Water at one place: the height of its surface and its velocity.
#[derive(Clone, Copy, Debug)]
pub struct Flow {
    pub level: f64,
    pub speed: DVec3,
}

/// What lies around a tree during a tick, spot by spot.
#[derive(Clone, Debug)]
pub struct Around {
    beds: Vec<Bed>,
    water: Vec<Option<Flow>>,
    wind: Vec<DVec3>,
    /// How strongly the place pulls down, m/s².
    pub gravity: f64,
}
impl Around {
    /// Look up everything for a tree where it is now.
    pub fn of(
        tree: &Moving,
        bed: impl FnMut(DVec3) -> Bed,
        water: impl FnMut(DVec3) -> Option<Flow>,
        wind: impl FnMut(DVec3) -> DVec3,
    ) -> Self {
        let [spots, mids] = tree.spots();
        Self {
            beds: spots.into_iter().map(bed).collect(),
            water: mids.iter().copied().map(water).collect(),
            wind: mids.into_iter().map(wind).collect(),
            gravity: STANDARD_GRAVITY,
        }
    }
    /// The same from answers to [`Moving::spots`].
    pub fn from(beds: Vec<Bed>, water: Vec<Option<Flow>>, wind: Vec<DVec3>) -> Self {
        Self {
            beds,
            water,
            wind,
            gravity: STANDARD_GRAVITY,
        }
    }
    /// The same where something else pulls at it, m/s².
    pub fn under(self, gravity: f64) -> Self {
        Self { gravity, ..self }
    }
    pub fn bed(&self, spot: usize) -> &Bed {
        &self.beds[spot]
    }
    pub fn water(&self, link: usize) -> Option<Flow> {
        self.water[link]
    }
    pub fn wind(&self, link: usize) -> DVec3 {
        self.wind[link]
    }
    /// Add local wind, such as engine exhaust, to one link, m/s.
    pub fn add_wind(&mut self, link: usize, extra: DVec3) {
        self.wind[link] += extra;
    }
}

/// Part of a body.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    pub form: Form,
    /// How the axes of `form` lie in those of the body, about the same origin.
    pub turn: DQuat,
    /// N per metre that it gives way, for a box if a stem lies on all of its length.
    pub stiff: f64,
    /// Share of the way that springs back once the push falls.
    pub springs: f64,
    /// Friction of bark on it.
    pub grip: f64,
}
#[derive(Clone, Copy, Debug)]
pub enum Form {
    Ball {
        at: DVec3,
        radius: f64,
    },
    /// Between two corners.
    Box {
        low: DVec3,
        high: DVec3,
    },
    /// All that is closer than this to the box between two corners. If that is only
    /// a line, this is a tube with round ends.
    Round {
        low: DVec3,
        high: DVec3,
        radius: f64,
    },
}
impl Form {
    /// The box that it is built around, and how far it reaches beyond that.
    fn core(&self) -> (DVec3, DVec3, f64) {
        match *self {
            Self::Ball { at, radius } => (at, at, radius),
            Self::Box { low, high } => {
                let round = ROUND.min(0.5 * (high - low).min_element());
                (low + round, high - round, round)
            }
            Self::Round { low, high, radius } => (low, high, radius),
        }
    }
    /// A ball that holds all of it.
    fn around(&self) -> (DVec3, f64) {
        match *self {
            Self::Ball { at, radius } => (at, radius),
            Self::Box { low, high } => (0.5 * (low + high), 0.5 * (high - low).length()),
            Self::Round { low, high, radius } => {
                (0.5 * (low + high), 0.5 * (high - low).length() + radius)
            }
        }
    }
    /// No part of it is farther from the origin, m.
    pub fn reach(&self) -> f64 {
        let (at, radius) = self.around();
        at.length() + radius
    }
}
/// Rounding of the edges of a box, so that a stem that is pressed in still has
/// a way out.
const ROUND: f64 = 0.2;
impl Shape {
    /// A piece of a body as a trunk finds it. A drum and a hull are boxes, and what is long
    /// and round has round ends.
    pub fn of(piece: &Piece) -> Self {
        let turn = DQuat::from_array(piece.turn);
        let at = turn.inverse() * DVec3::from_array(piece.at);
        let tube = |half: f64, radius: f64| Form::Round {
            low: at - half * DVec3::Y,
            high: at + half * DVec3::Y,
            radius,
        };
        let form = match piece.shape {
            Solid::Ball { radius } => Form::Ball { at, radius },
            Solid::Capsule { radius, half } => tube(half, radius),
            Solid::Cylinder { radius, half } if half > radius => tube(half - radius, radius),
            _ => {
                let [low, high] = piece.shape.bounds().map(|end| at + DVec3::from_array(end));
                Form::Box { low, high }
            }
        };
        let Gives {
            stiff,
            springs,
            grip,
        } = piece.gives;
        Self {
            form,
            turn,
            stiff,
            springs,
            grip,
        }
    }
    /// Whether a stem from `a` to `b` can come closer than `reach` at all.
    pub fn is_near(&self, g: &Guest, a: DVec3, b: DVec3, reach: f64) -> bool {
        let (at, size) = self.form.around();
        let from = g.at + g.turn * (self.turn * at) - a;
        let way = b - a;
        let s = (from.dot(way) / way.length_squared()).clamp(0., 1.);
        (from - s * way).length() < size + reach
    }
    /// Where a stem from `a` to `b` comes closest: the share of the way along it,
    /// the point on the shape, the direction from there to the stem and the gap.
    pub fn near(&self, g: &Guest, a: DVec3, b: DVec3) -> (f64, DVec3, DVec3, f64) {
        let turn = g.turn * self.turn;
        let back = turn.conjugate();
        let [a, b] = [a, b].map(|p| back * (p - g.at));
        let (low, high, round) = self.form.core();
        let gap = |s: f64| {
            let p = a.lerp(b, s);
            (p - p.clamp(low, high), p)
        };
        let s = nearest(a, b, low, high);
        let (way, p) = gap(s);
        let far = way.length();
        let way = if far > 1e-9 {
            way / far
        } else {
            (p - 0.5 * (low + high)).normalize_or(DVec3::Y)
        };
        let on = p - (far - round) * way;
        (s, g.at + turn * on, turn * way, far - round)
    }
    /// The lowest share of the way from `a` to `b` that it will press if it comes on along the
    /// shortest way to the share that is nearest. A flat front touches a stem all along.
    pub fn lowest(&self, g: &Guest, a: DVec3, b: DVec3, nearest: f64) -> f64 {
        /// Sheet metal gives way by this before a trunk does, and a car that pitches by some
        /// degrees leaves as much between the lower and the upper edge of its front, m.
        const HARDLY: f64 = 0.05;
        let back = (g.turn * self.turn).conjugate();
        let (low, high, _) = self.form.core();
        let place = |s: f64| back * (a.lerp(b, s) - g.at);
        let off = |p: DVec3| p - p.clamp(low, high);
        // As if it had come so far already.
        let gap = off(place(nearest));
        let meets = |s: f64| off(place(s) - gap).length() < HARDLY;
        if meets(0.) {
            return 0.;
        }
        let (mut out, mut near) = (0., nearest);
        for _ in 0..12 {
            let mid = 0.5 * (out + near);
            if meets(mid) {
                near = mid;
            } else {
                out = mid;
            }
        }
        near
    }
    /// Where a limb meets it that goes from `a` along `way`, of length 1: how far out that
    /// is, m, and the way out of the shape there.
    pub fn enters(&self, g: &Guest, a: DVec3, way: DVec3, reach: f64) -> Option<(f64, DVec3)> {
        /// Closer than this it touches, m.
        const TOUCHES: f64 = 0.005;
        let turn = g.turn * self.turn;
        let back = turn.conjugate();
        let (a, way) = (back * (a - g.at), back * way);
        let (low, high, round) = self.form.core();
        let mut out = 0.;
        // Nothing of it is closer than the gap, so that is a safe step.
        for _ in 0..16 {
            let p = a + out * way;
            let from = p - p.clamp(low, high);
            let far = from.length();
            let gap = far - round;
            if gap < TOUCHES {
                let own = if far > 1e-9 {
                    from / far
                } else {
                    let half = (0.5 * (high - low)).max(DVec3::splat(1e-6));
                    let off = (p - 0.5 * (low + high)) / half;
                    let side = off.abs().cmpge(DVec3::splat(off.abs().max_element()));
                    DVec3::select(side, off.signum(), DVec3::ZERO).normalize()
                };
                return Some((out, turn * own));
            }
            out += gap;
            if out >= reach {
                break;
            }
        }
        None
    }
    /// How far the axis of a stem from `a` to `b` is from the core of a box, and the way
    /// out to it, in the axes of the box. That stays the same where a stem leans to the
    /// other side of a face, though the nearest place goes to the other end of it.
    pub(crate) fn way_out(&self, g: &Guest, ends: [DVec3; 2]) -> (f64, DVec3) {
        let back = (g.turn * self.turn).conjugate();
        let [a, b] = ends.map(|p| back * (p - g.at));
        let (low, high, _) = self.form.core();
        let p = a.lerp(b, nearest(a, b, low, high));
        let out = p - p.clamp(low, high);
        let far = out.length();
        if far > 1e-9 {
            return (far, out / far);
        }
        (0., (p - 0.5 * (low + high)).normalize_or(DVec3::Y))
    }
    /// Add up over a link of a stem, whose foot is so high on that, how deep it and a
    /// box are pressed into each other. All of it leaves by the way `out`. If the box
    /// `holds` its axis, it is as deep in there as that way is long, also behind the box.
    pub(crate) fn press(
        &self,
        g: &Guest,
        ends: [DVec3; 2],
        foot: f64,
        radius: f64,
        (out, holds): (DVec3, bool),
        sum: &mut Press,
    ) {
        let back = (g.turn * self.turn).conjugate();
        let [a, b] = ends.map(|p| back * (p - g.at));
        let (low, high, round) = self.form.core();
        let size = high - low + 2. * round;
        // Behind the faces that it can have come through, a box that holds it has no end.
        let through = out.abs().cmpgt(DVec3::splat(if holds { 0.5 } else { 2. }));
        let low = DVec3::select(through & out.cmpgt(DVec3::ZERO), DVec3::NEG_INFINITY, low);
        let high = DVec3::select(through & out.cmplt(DVec3::ZERO), DVec3::INFINITY, high);
        let (way, thick) = (b - a, round + radius);
        let (mut from, mut to) = (0f64, 1f64);
        for k in 0..3 {
            let [x, y] = [low[k] - thick - a[k], high[k] + thick - a[k]];
            if way[k] != 0. {
                let [x, y] = [x / way[k], y / way[k]];
                (from, to) = (from.max(x.min(y)), to.min(x.max(y)));
            } else if x > 0. || y < 0. {
                return;
            }
        }
        let long = way.length();
        if from >= to || long == 0. {
            return;
        }
        let deep = |s: f64| {
            let p = a + s * way;
            let on = p.clamp(low, high);
            let deep = thick - (p - on).length();
            if !holds {
                return deep;
            }
            let ends = DVec3::select(out.cmpgt(DVec3::ZERO), high, low);
            let left = (0..3)
                .filter(|&k| through.test(k))
                .map(|k| (ends[k] - on[k]) / out[k]);
            deep + left.fold(f64::INFINITY, f64::min)
        };
        // Eight places on the stretch that can touch at all.
        let part = (to - from) / 8.;
        let all = [0, 1, 2, 3, 4, 5, 6, 7]
            .map(|k| from + part * (k as f64 + 0.5))
            .map(|s| (s, deep(s)));
        let deepest = all
            .into_iter()
            .fold(all[0], |a, b| if b.1 > a.1 { b } else { a });
        // One that comes end on touches with its end, whatever its length.
        let along = way / long;
        let on_end = along.dot(out).powi(2);
        let size = size.dot(along.abs());
        let mut add = |(s, deep): (f64, f64), share: f64| {
            if deep > 0. {
                sum.deep += share * deep;
                sum.squares += share * deep * deep;
                sum.height += (foot + s * long) * share * deep;
            }
        };
        add(deepest, on_end);
        for place in all {
            add(place, (1. - on_end) * part * long / size);
        }
    }
}
/// How a stem is pressed into a box: sums over the length of the stem, which count as 1
/// where it is as long as the box. A thick stem touches a little beyond the edges.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Press {
    deep: f64,
    squares: f64,
    height: f64,
}
impl Press {
    /// How deep on average, the share of the box on which that is so, and the height on
    /// the stem in the middle of the push. A stem that leans a little more changes them
    /// a little, unlike the place that is deepest.
    pub fn mean(&self) -> Option<[f64; 3]> {
        let share = self.deep * self.deep / self.squares;
        (self.deep > 1e-9).then_some([self.squares / self.deep, share, self.height / self.deep])
    }
}

/// The share of the way from `a` to `b` that is nearest to a box, or the middle
/// of the stretch where all are.
pub(crate) fn nearest(a: DVec3, b: DVec3, low: DVec3, high: DVec3) -> f64 {
    let way = b - a;
    // The distance squared falls and then rises. Its slope is a straight line
    // between the places where the way enters or leaves one of the three slabs.
    let slope = |s: f64| {
        let p = a + s * way;
        (p - p.clamp(low, high)).dot(way)
    };
    let mut ends = [0., 1., 0., 0., 0., 0., 0., 0.];
    for k in 0..3 {
        if way[k] != 0. {
            ends[2 + 2 * k] = ((low[k] - a[k]) / way[k]).clamp(0., 1.);
            ends[3 + 2 * k] = ((high[k] - a[k]) / way[k]).clamp(0., 1.);
        }
    }
    ends.sort_unstable_by(f64::total_cmp);
    let level = 1e-12 * way.length_squared();
    let (mut last, mut flat) = ([0., slope(0.)], None);
    for s in ends {
        let is = slope(s);
        if is > level {
            let far = is - last[1];
            return match flat {
                Some(from) => 0.5 * (from + last[0]),
                None if last[1] < 0. && far > 0. => last[0] - last[1] / far * (s - last[0]),
                None => last[0],
            };
        }
        if is >= -level && flat.is_none() {
            flat = Some(s);
        }
        last = [s, is];
    }
    flat.map_or(1., |from| 0.5 * (from + 1.))
}

/// A body that somebody else simulates, for the time of a tick. Metres from the
/// origin of the tree's own numbers.
#[derive(Clone, Debug)]
pub struct Guest {
    /// Trees remember by it how far each body was pressed into them.
    pub name: u64,
    pub at: DVec3,
    pub turn: DQuat,
    pub speed: DVec3,
    pub spin: DVec3,
    /// Change of speed and spin per unit of impulse.
    pub mobility: [Six; 6],
    pub shapes: Vec<Shape>,
    /// No shape reaches farther from `at`.
    pub size: f64,
    /// Impulse and its moment about `at` that it got from trees.
    pub got: [DVec3; 2],
}
impl Guest {
    /// A piece of another tree has this in its name.
    pub const TREE: u64 = 1 << 63;
    /// And this where the other tree works out how the two stems meet, and only limbs are left.
    pub const LIMBS: u64 = 1 << 62;
    /// This guest runs the wheel and chassis contact solver.
    pub(crate) const WHEELS: u64 = 1 << 61;
    pub fn is_tree(&self) -> bool {
        self.name & Self::TREE != 0
    }
    pub fn speed(&self, point: DVec3) -> DVec3 {
        self.speed + self.spin.cross(point - self.at)
    }
    /// Mass that answers a push, about.
    pub fn mass(&self) -> f64 {
        1. / self.mobility[0][0].max(1e-9)
    }
    /// How the impulse changes the speed and spin of this body.
    pub(crate) fn response(&self, [push, moment]: [DVec3; 2]) -> [DVec3; 2] {
        let j = six(push, moment);
        let change: Six =
            std::array::from_fn(|i| self.mobility[i].iter().zip(j).map(|(m, j)| m * j).sum());
        halves(&change)
    }
    pub fn take(&mut self, [push, moment]: [DVec3; 2]) {
        self.got = [self.got[0] + push, self.got[1] + moment];
        let [v, w] = self.response([push, moment]);
        self.speed += v;
        self.spin += w;
    }
    /// Go on for a while as it moves now.
    pub fn drift(&mut self, dt: f64) {
        self.at += dt * self.speed;
        self.turn = (DQuat::from_scaled_axis(dt * self.spin) * self.turn).normalize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The front of a car presses a trunk from its lower edge on, however far it is still.
    #[test]
    fn a_front_presses_from_its_lower_edge_on() {
        let shape = Shape::of(&Piece::block([[-1., -0.3, -2.], [1., 0.6, 2.3]]));
        for (far, pitch) in [(0.02, 0.), (0.5, 0.05), (4., 0.), (4., -0.05), (4., 0.05)] {
            let guest = Guest {
                name: 0,
                at: 0.72 * DVec3::Y,
                turn: DQuat::from_rotation_x(pitch),
                speed: DVec3::ZERO,
                spin: DVec3::ZERO,
                mobility: [[0.; 6]; 6],
                shapes: vec![shape],
                size: 3.,
                got: [DVec3::ZERO; 2],
            };
            let foot = dvec3(0.1, 0., 2.3 + far);
            let top = foot + 20. * DVec3::Y;
            let nearest = shape.near(&guest, foot, top).0;
            let height = 20. * shape.lowest(&guest, foot, top, nearest);
            assert!(
                (0.4..0.85).contains(&height),
                "{height:.2} m at {far} m, pitched by {pitch}"
            );
        }
    }
    /// The exact answer is the best of many tries.
    #[test]
    fn nearest_is_nearest() {
        let mut draw = Draw(5);
        let (low, high) = (dvec3(-1., -0.3, -2.), dvec3(1., 0.4, 2.));
        for _ in 0..2000 {
            let [a, b] = [0; 2].map(|_| {
                let v = [0; 3].map(|_| 6. * draw.next() - 3.);
                dvec3(v[0], v[1], v[2])
            });
            let far = |s: f64| {
                let p = a.lerp(b, s);
                (p - p.clamp(low, high)).length()
            };
            let best = (0..=400)
                .map(|i| far(i as f64 / 400.))
                .fold(f64::INFINITY, f64::min);
            let got = far(nearest(a, b, low, high));
            assert!(got <= best + 1e-9 && got > best - 0.03, "{got} {best}");
        }
    }
}
