//! What flies meets every body beside the pickup: a person in the spray of a wheel, a boat,
//! a crate. Each of them is its [`Pieces`], and between two ticks it goes from one pose to
//! the next. In its own axes a grain comes along a line meanwhile, and that line is followed
//! to the first piece that it touches. So nothing gets through, however fast either of them
//! is and however long a tick.
use crate::{
    Location,
    hull::Near,
    solid::{Reactions, Wrench},
};
use oxel_systems::math::*;
use oxel_systems::{
    Body, Look, Push, Slot, Time,
    pieces::{Pieces, Seen, Shape, Solids},
};
use std::{collections::BTreeMap, sync::Arc};

/// What stops lies this far before the side that it met, m.
const SKIN_M: f64 = 1e-6;

/// A shape as the way out of it.
#[derive(Clone, Debug)]
enum Form {
    /// All that is no farther than this from a box, a line or a point.
    Round {
        half: Vec3,
        radius: f64,
    },
    Drum {
        radius: f64,
        half: f64,
    },
    /// Behind all of these planes: the way out of each, and where it lies along that.
    Hull(Vec<(Vec3, f64)>),
}
impl Form {
    fn of(shape: &Shape) -> Self {
        match shape {
            Shape::Ball { radius } => Self::Round {
                half: [0.; 3],
                radius: *radius,
            },
            Shape::Cuboid { half } => Self::Round {
                half: *half,
                radius: 0.,
            },
            Shape::Capsule { radius, half } => Self::Round {
                half: [0., *half, 0.],
                radius: *radius,
            },
            Shape::Cylinder { radius, half } => Self::Drum {
                radius: *radius,
                half: *half,
            },
            Shape::Hull { points } => Self::Hull(sides(points)),
        }
    }
    /// How far a point is outside, less than nothing within, and the way out. Along any line
    /// the first of them bends up alone, so its tangent never leads past the side.
    fn gap(&self, p: Vec3) -> (f64, Vec3) {
        match self {
            Self::Round { half, radius } => {
                let away: Vec3 = std::array::from_fn(|k| p[k] - p[k].clamp(-half[k], half[k]));
                let far = norm(away);
                if far > 0. {
                    return (far - radius, scale(away, 1. / far));
                }
                let k = (0..3)
                    .max_by(|&a, &b| (p[a].abs() - half[a]).total_cmp(&(p[b].abs() - half[b])))
                    .unwrap_or(1);
                let mut out = [0.; 3];
                out[k] = 1_f64.copysign(p[k]);
                (p[k].abs() - half[k] - radius, out)
            }
            Self::Drum { radius, half } => {
                let round = p[0].hypot(p[2]);
                let wide = if round > 0. {
                    [p[0] / round, 0., p[2] / round]
                } else {
                    [1., 0., 0.]
                };
                let (side, end) = (round - radius, p[1].abs() - half);
                let up = [0., 1_f64.copysign(p[1]), 0.];
                if side > 0. && end > 0. {
                    let far = side.hypot(end);
                    (far, add(scale(wide, side / far), scale(up, end / far)))
                } else if side > end {
                    (side, wide)
                } else {
                    (end, up)
                }
            }
            Self::Hull(sides) => sides
                .iter()
                .map(|(out, at)| (dot(*out, p) - at, *out))
                .max_by(|a, b| a.0.total_cmp(&b.0))
                .unwrap_or((f64::INFINITY, [0., 1., 0.])),
        }
    }
}
/// The planes around some points, each of which has all of them on one side.
fn sides(points: &[Vec3]) -> Vec<(Vec3, f64)> {
    let mut all: Vec<(Vec3, f64)> = vec![];
    let size = points.iter().map(|p| norm(*p)).fold(0., f64::max);
    for (i, a) in points.iter().enumerate() {
        for (j, b) in points.iter().enumerate().skip(i + 1) {
            for c in &points[j + 1..] {
                let out = cross(sub(*b, *a), sub(*c, *a));
                let long = norm(out);
                if long <= 1e-9 * size * size {
                    continue;
                }
                let out = scale(out, 1. / long);
                let from = points
                    .iter()
                    .map(|p| dot(sub(*p, *a), out))
                    .fold([0_f64; 2], |[low, high], d| [low.min(d), high.max(d)]);
                let out = match from {
                    [_, high] if high <= 1e-9 * size => out,
                    [low, _] if low >= -1e-9 * size => scale(out, -1.),
                    _ => continue,
                };
                if all.iter().all(|(other, _)| dot(*other, out) < 1. - 1e-9) {
                    all.push((out, dot(out, *a)));
                }
            }
        }
    }
    all
}

#[derive(Clone, Debug)]
struct Wall {
    form: Form,
    at: Vec3,
    turn: Quat,
    /// The ball around it.
    reach: f64,
}
/// A body as grains know it from tick to tick.
#[derive(Clone, Debug)]
struct Known {
    walls: Arc<[Wall]>,
    reach: f64,
}
impl Known {
    fn of(pieces: &Pieces) -> Option<Self> {
        let walls: Arc<[Wall]> = pieces
            .iter()
            .filter(|p| p.meets.grains)
            .map(|p| {
                let [low, high] = p.shape.bounds();
                let middle = scale(add(low, high), 0.5);
                let form = match Form::of(&p.shape) {
                    Form::Hull(sides) => Form::Hull(
                        sides
                            .into_iter()
                            .map(|(out, at)| (out, at - dot(out, middle)))
                            .collect(),
                    ),
                    form => form,
                };
                Wall {
                    form,
                    at: p.place(middle),
                    turn: p.turn,
                    reach: norm(scale(sub(high, low), 0.5)),
                }
            })
            .collect();
        let reach = walls
            .iter()
            .map(|w| norm(w.at) + w.reach)
            .fold(0., f64::max);
        (!walls.is_empty()).then_some(Self { walls, reach })
    }
}

/// The bodies beside the pickup, for what flies.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Others {
    /// The last pose survives a restart. The pieces rebuild the walls on the next look.
    stood: BTreeMap<Slot, (Location, Quat)>,
    #[serde(skip)]
    known: Seen<Known>,
    /// Where they are at the end of this tick, and how fast.
    #[serde(skip)]
    here: Vec<(Slot, Body)>,
    /// What each got in the last tick.
    #[serde(skip)]
    pub blows: Vec<(Slot, Push)>,
}
impl Others {
    /// Look where they are at the end of a tick of `dt` seconds, all `but` one. One of
    /// several parts is where its first one is.
    pub fn look(&mut self, solids: &Solids, bodies: &Look<Body>, but: Slot, (to, dt): (Time, f64)) {
        self.known.look(solids, |slot, pieces, _| {
            Known::of(pieces).filter(|_| slot != but)
        });
        self.stood.retain(|slot, _| self.known.get(*slot).is_some());
        let there = |(slot, _)| {
            let mut body = bodies.at(slot, 0, to)?;
            // Who moves itself only says where it was before the tick.
            let ahead = bodies
                .until(slot)
                .map_or(dt, |t| Time(to.0 - t.0).seconds());
            if ahead > 0. {
                let [x, y, z, a, b, c] = body.twist;
                body.at.local = add(body.at.local, scale([x, y, z], ahead));
                body.turn = compose(increment([a, b, c], ahead), body.turn);
            }
            Some((slot, body))
        };
        self.here = self.known.iter().filter_map(there).collect();
    }
    /// Keep both ends of the next sweep even when nothing flies this tick.
    pub fn remember(&mut self) {
        for (slot, body) in &self.here {
            self.stood.insert(*slot, (body.at, body.turn));
        }
        self.blows.clear();
    }
    /// Those of them that something can meet in a tick, in metres from `origin`.
    pub fn around(&mut self, origin: Location, dt: f64) -> Around {
        let mut all = vec![];
        for (slot, body) in &self.here {
            let Some(known) = self.known.get(*slot) else {
                continue;
            };
            let at = body.at;
            let now = Pose {
                at: at.relative_to(origin),
                turn: body.turn,
            };
            let [x, y, z, a, b, c] = body.twist;
            let (velocity, spin) = ([x, y, z], [a, b, c]);
            let was = self
                .stood
                .insert(*slot, (at, body.turn))
                .map(|(at, turn)| Pose {
                    at: at.relative_to(origin),
                    turn,
                });
            // Somebody may have put it elsewhere, or turned it round.
            let goes = |w: &Pose| {
                norm(sub(w.at, now.at)) < 0.3 + 2. * dt * (5. + norm(velocity))
                    && w.angle(&now) < 0.3 + 2. * dt * (5. + norm(spin))
            };
            let was = was.filter(goes).unwrap_or(now);
            let ends = |pick: fn(f64, f64) -> f64, by: f64| {
                std::array::from_fn(|k| pick(was.at[k], now.at[k]) + by)
            };
            let bounds = [ends(f64::min, -known.reach), ends(f64::max, known.reach)];
            all.push(Thing {
                slot: *slot,
                walls: known.walls.clone(),
                bounds,
                was,
                now,
                velocity,
                spin,
            });
        }
        Around::new(all, dt)
    }
    /// Keep what they got for whoever hands it to them.
    pub fn book(&mut self, around: &Around, got: Reactions) {
        let slot = |i: u32| around.all[i as usize].slot;
        self.blows = got
            .others
            .into_iter()
            .map(|(i, w)| (slot(i), w))
            .map(|(slot, w)| (slot, push(w)))
            .collect();
    }
}
fn push(w: Wrench) -> Push {
    let ([x, y, z], [a, b, c]) = (w.linear, w.couple);
    Push {
        axes: 0,
        six: [x, y, z, a, b, c],
    }
}

#[derive(Clone, Copy, Debug)]
struct Pose {
    at: Vec3,
    turn: Quat,
}
impl Pose {
    fn own(&self, p: Vec3) -> Vec3 {
        inverse(self.turn, sub(p, self.at))
    }
    /// By how much it is turned against another one, rad.
    fn angle(&self, o: &Self) -> f64 {
        2. * (0..4)
            .map(|k| self.turn[k] * o.turn[k])
            .sum::<f64>()
            .abs()
            .min(1.)
            .acos()
    }
    /// On the way to another one.
    fn toward(&self, o: &Self, share: f64) -> Self {
        // The same turn has two signs.
        let same = 1_f64.copysign((0..4).map(|k| self.turn[k] * o.turn[k]).sum());
        let turn: Quat =
            std::array::from_fn(|k| self.turn[k] + share * (same * o.turn[k] - self.turn[k]));
        let one = 1. / turn.iter().map(|v| v * v).sum::<f64>().sqrt();
        Self {
            at: add(self.at, scale(sub(o.at, self.at), share)),
            turn: turn.map(|v| one * v),
        }
    }
}
struct Thing {
    slot: Slot,
    walls: Arc<[Wall]>,
    /// The box around all of its way through the tick.
    bounds: [Vec3; 2],
    was: Pose,
    now: Pose,
    velocity: Vec3,
    spin: Vec3,
}
impl Thing {
    /// The first piece that something `r` wide meets on a way in the axes of the body: the
    /// share of the way until there, and the way out. Where it lies in one already, that is
    /// 0, with how deep.
    fn first(&self, from: Vec3, way: Vec3, r: f64) -> Option<(f64, Vec3, f64)> {
        let long = dot(way, way);
        let mut first: Option<(f64, Vec3, f64)> = None;
        for wall in self.walls.iter() {
            // The nearest place of the way to the ball around it.
            let to = sub(wall.at, from);
            let share = if long > 0. {
                (dot(to, way) / long).clamp(0., 1.)
            } else {
                0.
            };
            let miss = sub(to, scale(way, share));
            if dot(miss, miss) >= (wall.reach + r).powi(2) {
                continue;
            }
            let (start, along) = (scale(inverse(wall.turn, to), -1.), inverse(wall.turn, way));
            let until = first.map_or(1., |f| f.0);
            let (mut t, mut deep) = (0., 0.);
            let hit = 'way: {
                for turn in 0..32 {
                    let (gap, out) = wall.form.gap(add(start, scale(along, t)));
                    let gap = gap - r;
                    if turn == 0 && gap < 0. {
                        deep = -gap;
                        break 'way Some(out);
                    }
                    let closing = -dot(along, out);
                    if closing <= 0. {
                        break 'way None;
                    }
                    if gap <= 0.5 * SKIN_M {
                        break 'way Some(out);
                    }
                    t += gap / closing;
                    if t > until {
                        break 'way None;
                    }
                }
                Some(wall.form.gap(add(start, scale(along, t))).1)
            };
            if let Some(out) = hit.filter(|_| first.is_none_or(|f| t < f.0 || deep > f.2)) {
                first = Some((t, rotate(wall.turn, out), deep));
            }
        }
        first
    }
}

/// The bodies beside the pickup around what flies in a tick.
#[derive(Default)]
pub(crate) struct Around {
    all: Vec<Thing>,
    /// Which of them are near, 64 at a time.
    near: Vec<Near>,
    bounds: [Vec3; 2],
    dt: f64,
}
/// Something small on its way through a tick.
pub(crate) struct Flying {
    pub from: Vec3,
    pub to: Vec3,
    pub velocity: Vec3,
    pub mass: f64,
    /// Half its width, m.
    pub r: f64,
    /// Share of the speed at which it comes back.
    pub bounces: f64,
    /// How long it flies, s, and how much of the tick is left then.
    pub dt: f64,
    pub late: f64,
}
impl Around {
    fn new(all: Vec<Thing>, dt: f64) -> Self {
        let boxes: Vec<_> = all.iter().map(|t| t.bounds).collect();
        let bounds = boxes.iter().fold(
            [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]],
            |[low, high], b| {
                [
                    std::array::from_fn(|k| low[k].min(b[0][k])),
                    std::array::from_fn(|k| high[k].max(b[1][k])),
                ]
            },
        );
        Self {
            near: boxes
                .chunks(64)
                .map(|some| Near::of(some, bounds))
                .collect(),
            all,
            bounds,
            dt,
        }
    }
    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }
    /// Which of them it meets first, but for some, and after which share of its way.
    pub fn first(&self, f: &Flying, but: &[usize]) -> Option<(f64, usize)> {
        let low: Vec3 = std::array::from_fn(|k| f.from[k].min(f.to[k]) - f.r);
        let high: Vec3 = std::array::from_fn(|k| f.from[k].max(f.to[k]) + f.r);
        let apart = |[from, to]: &[Vec3; 2]| (0..3).any(|k| low[k] > to[k] || high[k] < from[k]);
        if apart(&self.bounds) {
            return None;
        }
        let mut first: Option<(f64, usize)> = None;
        for (from, near) in (0..).step_by(64).zip(&self.near) {
            for i in crate::hull::each(near.around(low, high)).map(|i| from + i) {
                let thing = &self.all[i];
                if apart(&thing.bounds) || but.contains(&i) {
                    continue;
                }
                let (_, at, way) = self.way(thing, f);
                let share = thing.first(at, way, f.r).map(|hit| hit.0);
                first = share
                    .filter(|s| first.is_none_or(|f| *s < f.0))
                    .map(|s| (s, i))
                    .or(first);
            }
        }
        first
    }
    /// Stop something at the bodies in its way, one after the other. It slides on along
    /// them, and each gets the blow. Returns whether it has met any.
    pub fn stop(&self, f: &mut Flying, out: &mut Reactions, mut on_hit: impl FnMut(Vec3)) -> bool {
        let mut met = vec![];
        while let Some((_, i)) = self.first(f, &met) {
            met.push(i);
            out.give(i as u32, self.stop_at(&self.all[i], f, &mut on_hit));
        }
        !met.is_empty()
    }
    /// The body at the end of its flight, and that flight in the axes of the body: from
    /// where, and how far.
    fn way(&self, thing: &Thing, f: &Flying) -> (Pose, Vec3, Vec3) {
        let pose = |left: f64| match left / self.dt {
            share if share <= 0. => thing.now,
            share if share < 1. => thing.was.toward(&thing.now, 1. - share),
            _ => thing.was,
        };
        let (was, now) = (pose(f.late + f.dt), pose(f.late));
        let at = was.own(f.from);
        (now, at, sub(now.own(f.to), at))
    }
    fn stop_at(&self, thing: &Thing, f: &mut Flying, on_hit: &mut impl FnMut(Vec3)) -> Wrench {
        let (now, mut at, mut way) = self.way(thing, f);
        let mut left = f.dt;
        let mut wrench = Wrench::default();
        for last in [false, false, false, true] {
            let Some((share, out, deep)) = thing.first(at, way, f.r) else {
                break;
            };
            at = add(at, add(scale(way, share), scale(out, deep + SKIN_M)));
            left *= 1. - share;
            let (arm, normal) = (
                rotate(now.turn, sub(at, scale(out, f.r))),
                rotate(now.turn, out),
            );
            let side = add(thing.velocity, cross(thing.spin, arm));
            let closing = -dot(sub(f.velocity, side), normal);
            let back = f.bounces * closing.max(0.);
            if closing > 0. {
                let more = scale(normal, closing + back);
                f.velocity = add(f.velocity, more);
                let j = scale(more, -f.mass);
                wrench.linear = add(wrench.linear, j);
                wrench.couple = add(wrench.couple, cross(arm, j));
            }
            wrench.hits += 1;
            on_hit(normal);
            way = scale(way, 1. - share);
            way = add(way, scale(out, back * left - dot(way, out).min(0.)));
            if last {
                way = [0.; 3];
            }
        }
        f.to = add(now.at, rotate(now.turn, add(at, way)));
        wrench
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_systems::pieces::Piece;

    #[test]
    fn restart_rebuilds_the_walls_but_keeps_the_previous_pose() {
        let mut bodies = Look::default();
        let slot = bodies.enter(vec![Body::default()]);
        let mut solids = Solids::default();
        solids.set(slot, Pieces::new([Piece::new(Shape::ball(0.2))]));
        let mut live = Others::default();
        let dt = 1. / 60.;
        let but = Slot::fixed(1);
        live.look(&solids, &bodies, but, (Time(1), dt));
        live.remember();
        let saved = postcard::to_allocvec(&live).unwrap();
        let mut back: Others = postcard::from_bytes(&saved).unwrap();
        bodies.set(
            slot,
            vec![Body {
                at: Location::new(0.125, 0., 0.),
                ..Body::default()
            }],
        );
        back.look(&solids, &bodies, but, (Time(2), dt));
        let around = back.around(Location::ZERO, dt);
        assert_eq!(around.all[0].was.at, [0.; 3]);
        assert_eq!(around.all[0].now.at, [0.125, 0., 0.]);
    }

    fn shapes() -> [Shape; 5] {
        let corner = |i: usize| [0, 1, 2].map(|k| if i >> k & 1 == 0 { -0.3 } else { 0.4 });
        [
            Shape::ball(0.5),
            Shape::cuboid([0.3, 0.5, 0.7]),
            Shape::Cylinder {
                radius: 0.5,
                half: 0.2,
            },
            Shape::Capsule {
                radius: 0.2,
                half: 0.4,
            },
            Shape::Hull {
                points: (0..8).map(corner).collect(),
            },
        ]
    }
    struct Dice(u64);
    impl Dice {
        fn throw(&mut self, low: f64, high: f64) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            low + (high - low) * (self.0 >> 11) as f64 / (1_u64 << 53) as f64
        }
        fn way(&mut self, long: f64) -> Vec3 {
            let one = std::array::from_fn(|_| self.throw(-1., 1.));
            scale(unit_or(one, [0., 1., 0.]), long)
        }
    }
    /// A body that turns and flies past, for as long as the grains do.
    struct Course {
        at: Vec3,
        speed: Vec3,
        spin: Vec3,
    }
    impl Course {
        fn body(&self, t: f64) -> Body {
            let ([x, y, z], [a, b, c]) = (self.speed, self.spin);
            let at = Location::default().translated(add(self.at, scale(self.speed, t)));
            Body {
                at,
                turn: increment(self.spin, t),
                twist: [x, y, z, a, b, c],
                ..Body::default()
            }
        }
    }

    /// Whatever its shape, however fast it comes and turns, and at any rate: a grain that
    /// began outside is outside after every tick, and the body got what the grain lost.
    #[test]
    fn nothing_gets_through_at_any_speed_or_rate() {
        let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
        let mut bodies = Look::<Body>::default();
        let slots = [0, 1].map(|_| bodies.enter(vec![Body::default()]));
        let mut struck = 0;
        for round in 0..3000 {
            let shape = shapes()[round % 5].clone();
            let mut solids = Solids::default();
            let piece = Piece::new(shape)
                .at(dice.way(0.3))
                .turned(turn(dice.way(1.), dice.throw(0., 3.)));
            solids.set(slots[1], Pieces::new([piece]));
            let course = Course {
                at: dice.way(3.),
                speed: dice.way([0., 5., 67.][round % 3]),
                spin: dice.way(dice_spin(round)),
            };
            let dt = 1. / [15., 60., 240.][round / 3 % 3];
            let (mass, r) = (0.01, [1e-4, 0.02][round % 2]);
            let mut others = Others::default();
            let show = |bodies: &mut Look<Body>, k: i64| {
                bodies
                    .step(
                        slots[1],
                        oxel_systems::Span {
                            from: Time(k),
                            to: Time(k + 1),
                        },
                    )
                    .unwrap()
                    .1[0] = course.body(k as f64 * dt);
            };
            show(&mut bodies, 0);
            others.look(&solids, &bodies, slots[0], (Time(1), dt));
            let around = others.around(Location::default(), dt);
            let gap = |around: &Around, p: Vec3| {
                let (pose, wall) = (&around.all[0].now, &around.all[0].walls[0]);
                wall.form
                    .gap(inverse(wall.turn, sub(pose.own(p), wall.at)))
                    .0
                    - r
            };
            let mut at = add(course.at, dice.way(2.5));
            // At the body, from anywhere.
            let mut velocity = add(course.speed, scale(sub(course.at, at), dice.throw(1., 25.)));
            if gap(&around, at) < 0. {
                continue;
            }
            for k in 1..20 {
                show(&mut bodies, k);
                others.look(&solids, &bodies, slots[0], (Time(k + 1), dt));
                let around = others.around(Location::default(), dt);
                let to = add(at, scale(velocity, dt));
                let mut out = Reactions::default();
                let mut flying = Flying {
                    from: at,
                    to,
                    velocity,
                    mass,
                    r,
                    bounces: 0.3,
                    dt,
                    late: 0.,
                };
                let hit = around.stop(&mut flying, &mut out, |_| {});
                let inside = gap(&around, flying.to);
                assert!(inside > -1e-7, "round {round}, tick {k}: {inside} m inside");
                let got = out
                    .others
                    .iter()
                    .fold([0.; 3], |sum, o| add(sum, o.1.linear));
                let lost = scale(sub(velocity, flying.velocity), mass);
                assert!(norm(sub(got, lost)) < 1e-12, "{got:?} for {lost:?}");
                assert!(hit || (flying.to == to && out.others.is_empty()));
                struck += usize::from(hit);
                (at, velocity) = (flying.to, flying.velocity);
            }
        }
        assert!(struck > 2000, "only {struck} blows");
    }
    fn dice_spin(round: usize) -> f64 {
        [0., 3., 12.][round / 9 % 3]
    }
    /// Two crates in a row, and a grain that flies through both places within one tick. The
    /// first gets all of it, whichever of them came into the world before the other.
    #[test]
    fn who_stands_in_front_gets_the_blow() {
        for (front, behind) in [(1, 2), (2, 1)] {
            let mut bodies = Look::<Body>::default();
            let mut solids = Solids::default();
            let slots = [0; 3].map(|_| bodies.enter(vec![Body::default()]));
            for (which, x) in [(front, 1.1), (behind, 1.6)] {
                let at = Location::default().translated([x, 0., 0.]);
                bodies.set(
                    slots[which],
                    vec![Body {
                        at,
                        ..Body::default()
                    }],
                );
                solids.set(
                    slots[which],
                    Pieces::new([Piece::new(Shape::cuboid([0.1; 3]))]),
                );
            }
            let mut others = Others::default();
            let dt = 1. / 60.;
            others.look(&solids, &bodies, slots[0], (Time(1), dt));
            let around = others.around(Location::default(), dt);
            let (from, velocity) = ([0.8, 0., 0.], [60., 0., 0.]);
            let to = add(from, scale(velocity, dt));
            let mut flying = Flying {
                from,
                to,
                velocity,
                mass: 0.1,
                r: 0.01,
                bounces: 0.2,
                dt,
                late: 0.,
            };
            let mut out = Reactions::default();
            assert!(around.stop(&mut flying, &mut out, |_| {}));
            assert!(
                (flying.velocity[0] + 12.).abs() < 1e-9 && flying.to[0] < 0.99,
                "{:?}",
                flying.to
            );
            others.book(&around, out);
            assert_eq!(others.blows.len(), 1);
            let (slot, push) = others.blows[0];
            assert!(
                slot == slots[front] && (push.six[0] - 7.2).abs() < 1e-9,
                "{push:?}"
            );
        }
    }
    /// A box among fifty others that are elsewhere costs what is near it, and is found.
    #[test]
    fn each_of_many_bodies_is_found() {
        let mut bodies = Look::<Body>::default();
        let mut solids = Solids::default();
        let place = |i: usize| [3. * (i % 10) as f64, 0., 3. * (i / 10) as f64];
        for i in 0..150 {
            let at = Location::default().translated(place(i));
            let slot = bodies.enter(vec![Body {
                at,
                ..Body::default()
            }]);
            solids.set(slot, Pieces::new([Piece::new(Shape::cuboid([0.5; 3]))]));
        }
        let first = solids.iter().next().unwrap().0;
        let mut others = Others::default();
        others.look(&solids, &bodies, first, (Time(1), 0.1));
        let around = others.around(Location::default(), 0.1);
        assert_eq!(around.near.len(), 3);
        for i in 1..150 {
            let from = add(place(i), [0., 2., 0.]);
            let to = add(place(i), [0., -2., 0.]);
            let mut flying = Flying {
                from,
                to,
                velocity: [0., -40., 0.],
                mass: 1.,
                r: 0.1,
                bounces: 0.,
                dt: 0.1,
                late: 0.,
            };
            let mut out = Reactions::default();
            assert!(around.stop(&mut flying, &mut out, |_| {}));
            assert!(
                (flying.to[1] - 0.6).abs() < 1e-5 && flying.velocity[1] == 0.,
                "{:?}",
                flying.to
            );
            assert_eq!(out.others.len(), 1);
            // The first one is left out.
            assert_eq!(
                (out.others[0].0, out.others[0].1.linear),
                (i as u32 - 1, [0., -40., 0.])
            );
        }
    }
}
