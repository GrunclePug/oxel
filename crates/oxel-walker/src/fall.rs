//! Somebody who fell. The body tips as one piece over what it touches, with its real
//! length and inertia, and slides or rolls off whatever does not hold it. Then it gets
//! up at the nearest place that has the room.
use crate::{footing::Bed, person::*, swim::Swim, water};
use oxel_ground::Ground;
use oxel_systems::{GRAVITY, math::*};
use std::f64::consts::{PI, TAU};

/// The body of somebody who fell.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub(crate) struct Fall {
    /// From upright and facing +Z, and rad/s about the axes of the world.
    pub turn: Quat,
    pub spin: Vec3,
    /// A released body already lost its footing before the free fall began.
    #[serde(skip)]
    pub released: bool,
    pub time: f64,
    /// Seconds for which something has held it up.
    pub calm: f64,
    /// Elevation of what is under the chest.
    pub floor: f64,
    pub rise: Option<Rise>,
}

/// Getting up: from where, to which place for the soles, and which way to face.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rise {
    pub time: f64,
    /// Seconds that all of it takes.
    pub whole: f64,
    pub from: Vec3,
    pub lay: Quat,
    pub to: Vec3,
    pub yaw: f64,
}

/// Where a body touches the ground: metres from the middle between the hips while it is
/// upright, to the left, up and ahead, and how thick it is there. The first is the chest,
/// the second the pack. Arms are left out, they give way.
const TOUCHES: [(Vec3, f64); 11] = [
    ([0., 0.42, 0.], 0.12),
    ([0., 0.36, -0.16], 0.10),
    ([0., 0.70, 0.05], 0.10),
    ([0.17, 0.46, 0.], 0.09),
    ([-0.17, 0.46, 0.], 0.09),
    ([0.12, 0., -0.01], 0.12),
    ([-0.12, 0., -0.01], 0.12),
    ([0.11, -0.42, 0.02], 0.06),
    ([-0.11, -0.42, 0.02], 0.06),
    ([0.11, -0.88, 0.03], 0.05),
    ([-0.11, -0.88, 0.03], 0.05),
];
/// Radii of gyration about the axes to the left, up and ahead, m. An adult upright has
/// 13, 1.3 and 14 kg m² with 80 kg (Santschi, DuBois and Omoto 1963, on 66 men).
const GYRATION: [f64; 3] = [0.40, 0.13, 0.42];
/// Half the thickness of somebody who lies, m, and their area seen from above, m²:
/// 1.78 m by the breadth of a body with its arms, 0.4 m.
const FLAT: f64 = 0.14;
const LYING: f64 = 0.7;
/// Speed at which the ground pushes out what is in it, m/s.
const OUT: f64 = 0.8;
/// Height of the hips over the soles at which getting up ends and the legs take over.
const SQUAT: f64 = 0.62;
/// The same on hands and knees, m, and how far the trunk is bent forward then, rad.
const KNEE: f64 = 0.51;
const KNEELS: f64 = 1.3;
/// Room that somebody needs to stand: how far to each side, and from the knee to the hat.
const ROOM: f64 = 0.24;
const TALL: [f64; 2] = [0.5, 1.75];

fn smooth(t: f64) -> f64 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// How the limbs of somebody are placed who falls or gets up.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Limp {
    /// How far each leg trails behind the body, and how far it kneels. What lacks to 1
    /// stands on its sole.
    pub trails: [f64; 2],
    pub kneels: [f64; 2],
    /// How far the hands hold the body off the ground, and where that is over the hips.
    pub props: f64,
    pub floor: f64,
}
impl Limp {
    pub fn blend(&self, to: &Self, s: f64) -> Self {
        let mix = |a: f64, b: f64| a + (b - a) * s;
        Self {
            trails: std::array::from_fn(|i| mix(self.trails[i], to.trails[i])),
            kneels: std::array::from_fn(|i| mix(self.kneels[i], to.kneels[i])),
            props: mix(self.props, to.props),
            floor: mix(self.floor, to.floor),
        }
    }
}

impl Rise {
    /// How far a part of getting up is that goes from one share of the time to another.
    fn part(&self, from: f64, to: f64) -> f64 {
        smooth((self.time / self.whole - from) / (to - from))
    }
}
impl Fall {
    fn begun(&self) -> f64 {
        if self.released {
            1.
        } else {
            smooth(self.time / 0.3)
        }
    }

    /// How much of a fall there is to see: 0 upright, 1 lying or on the way there.
    pub fn shows(&self) -> f64 {
        self.begun() * self.rise.map_or(1., |r| 1. - r.part(0.4, 1.))
    }
    /// The turn of the whole body: over onto hands and knees, then up.
    pub fn lies(&self) -> Quat {
        self.rise.map_or(self.turn, |r| {
            let up = turn(Y, r.yaw);
            // Flat on the front first, then the trunk comes up over the arms.
            let bent = 0.5 * PI + (KNEELS - 0.5 * PI) * r.part(0.28, 0.5);
            let kneels = compose(up, turn(X, bent));
            slerp(
                slerp(r.lay, kneels, r.part(0., 0.3)),
                up,
                r.part(0.45, 0.95),
            )
        })
    }
    /// The first foot comes down while the other leg still kneels (VanSant 1988).
    pub fn limp(&self, hip: Vec3) -> Limp {
        let begun = self.begun();
        // Hands go to the ground before the body does. On the back they find little to do.
        let back = smooth(2. * rotate(self.turn, Z)[1]);
        let catches = begun * (0.95 - 0.95 * back);
        let floor = self.floor - hip[1];
        self.rise.map_or(
            Limp {
                trails: [begun; 2],
                kneels: [0.; 2],
                props: catches,
                floor,
            },
            |r| Limp {
                trails: [1. - r.part(0.44, 0.64), 1. - r.part(0.3, 0.5)],
                kneels: [0., 1. - r.part(0.6, 0.85)],
                props: (catches + (1. - catches) * r.part(0.18, 0.38)) * (1. - r.part(0.47, 0.67)),
                floor,
            },
        )
    }
}

impl Person {
    /// Moments of inertia of the whole body about its own axes to the left, up and ahead.
    pub fn inertia(&self) -> Vec3 {
        let base = self.build.mass + self.build.load;
        let extra = if self.coat_inertia == [0.; 3] {
            GYRATION.map(|r| self.coat_kg * r * r)
        } else {
            self.coat_inertia
        };
        std::array::from_fn(|i| base * GYRATION[i] * GYRATION[i] + extra[i].max(0.))
    }
    /// The turn of the whole body of somebody who swims.
    pub fn floats(&self) -> Option<Quat> {
        self.swims().then(|| self.swim.body(self.yaw))
    }
    /// The turn and the spin of somebody who lies or falls.
    pub fn tumbles(&self) -> Option<(Quat, Vec3)> {
        self.fall
            .map(|f| (f.lies(), if f.rise.is_some() { [0.; 3] } else { f.spin }))
    }
    /// A blow about the centre of mass, N s and N m s, on somebody who lies or falls.
    pub fn strike(&mut self, impulse: Vec3, moment: Vec3) {
        self.still = 0.;
        self.velocity = add(self.velocity, scale(impulse, 1. / self.mass()));
        let inertia = self.inertia();
        if let Some(fall) = &mut self.fall {
            let own = inverse(fall.turn, moment);
            fall.spin = add(
                fall.spin,
                rotate(fall.turn, std::array::from_fn(|k| own[k] / inertia[k])),
            );
        }
    }

    /// Start to fall over to one side.
    pub(crate) fn topple(&mut self, way: [f64; 2]) {
        if self.fall.is_some() {
            return;
        }
        self.books.falls += 1;
        self.mount = None;
        self.prep = Default::default();
        self.roof = 0.;
        let off = self.sway[0].hypot(self.sway[1]);
        let axis = [way[1], 0., -way[0]];
        self.fall = Some(Fall {
            turn: compose(turn(axis, (1.1 * off).clamp(0.12, 0.6)), turn(Y, self.yaw)),
            spin: scale(axis, 1.2),
            released: false,
            time: 0.,
            calm: 0.,
            floor: self.level,
            rise: None,
        });
        self.sway = [0.; 2];
        self.spring = None;
        self.hard = false;
        for i in 0..2 {
            self.leave(i);
        }
    }

    /// The ground or a deck under a place, but not what the engine lets bodies run into:
    /// that pushes by itself.
    fn below(
        &self,
        ground: &dyn Ground,
        [x, y, z]: Vec3,
        ahead: f64,
    ) -> (Option<usize>, f64, Vec3) {
        let s = ground.sample(x, z);
        let mut best = (None, s.height, s.normal);
        for (i, d) in self.decks.iter().enumerate().filter(|(_, d)| d.sides) {
            if let Some((top, normal)) = d.top([x, y, z], self.origin, ahead)
                && top > best.1
            {
                best = (Some(i), top, normal);
            }
        }
        best
    }

    /// Falling, lying and getting up.
    pub(crate) fn tumble(&mut self, ground: &mut dyn Ground, ahead: f64, h: f64) {
        let Some(mut fall) = self.fall else { return };
        let (g, m) = (self.gravity, self.mass());
        fall.time += h;
        let inertia = self.inertia();
        let mut force = [0.; 3];
        let mut moment = [0.; 3];
        let mut touches = 0;
        let lies = fall.lies();
        for (k, (own, thick)) in TOUCHES.into_iter().enumerate() {
            let arm = rotate(lies, own);
            let at = add(self.hip, arm);
            let (deck, top, normal) = self.below(ground, [at[0], at[1] + 0.3, at[2]], ahead);
            if k == 0 {
                fall.floor = top;
            }
            let deep = (top - at[1]) * normal[1] + thick;
            if deep <= 0. {
                continue;
            }
            touches += 1;
            let carried = deck.map_or([0.; 3], |d| {
                let deck = &self.decks[d];
                deck.velocity_at(sub(at, deck.world([0.; 3], self.origin, ahead)))
            });
            // From now on they go with what they lie on.
            self.carried = carried;
            let v = sub(add(self.velocity, cross(fall.spin, arm)), carried);
            // The mass that answers there. Flesh gives way and does not bounce.
            let own = inverse(lies, cross(arm, normal));
            let turns: f64 = (0..3).map(|k| own[k] * own[k] / inertia[k]).sum();
            let heavy = 1. / (1. / m + turns);
            let into = dot(v, normal);
            // Half of it in one substep, so that several of them never push too much. Nor
            // does it throw out whoever starts to fall with their knees bent.
            let most = 0.5 * heavy * (OUT - into).max(0.) / h;
            let n = (heavy * (450. * deep - 26. * into)).clamp(0., most);
            let grip = match deck {
                Some(d) => self.decks[d].grip,
                None if ground.sample(at[0], at[2]).snow_depth > 0.01 => 0.25,
                None => 0.55,
            };
            let slide = sub(v, scale(normal, into));
            let fast = norm(slide);
            let stop = (grip * n).min(0.3 * heavy * fast / h);
            let push = add(scale(normal, n), scale(slide, -stop / fast.max(1e-9)));
            force = add(force, push);
            moment = add(moment, cross(arm, push));
            let back = scale(push, -h);
            match deck {
                Some(d) => self.decks[d].push(at, back, self.origin, ahead),
                None => self.lay([at[0], top, at[2]], normal, back),
            }
        }
        self.books.feet = add(self.books.feet, scale(force, h));

        let (blow, wade, _) = self.around();
        let sunk = if self.wet.depth > 0. {
            ((self.wet.top - self.hip[1] + FLAT) / (2. * FLAT)).clamp(0., 1.)
        } else {
            0.
        };
        let lifted = water::lift(self.build.mass, sunk, g);
        // The water holds a body that sinks or rises lying by its whole length.
        let v = sub(self.velocity, self.carried);
        let broad = scale(water::drag(LYING, [0., -v[1], 0.]), sunk);
        if self.wet.depth > 0. {
            let up = rotate(lies, Y);
            let area = 0.16 + (LYING - 0.16) * (1. - up[1].abs());
            let v_rel = sub(self.velocity, [self.wet.flow[0], 0., self.wet.flow[1]]);
            let drag = norm(add(wade, broad));
            self.body_entry.go(
                &crate::swim::Edge {
                    at: [0.; 3],
                    velocity: v_rel,
                    long: up,
                    shadow: area,
                    opens: area,
                    wet: sunk,
                    drag,
                },
                self.hip,
                g,
                h,
            );
            if sunk > 0. && sunk < 1. && v_rel[1] < 0. && broad[1] > 0. {
                self.plunge[0] += broad[1] * h;
                self.plunge[1] += broad[1] * (-v_rel[1]) * h;
                self.plunge[2] = self.plunge[2].max(area);
            }
        }
        let mut total = add(
            add(force, [0., lifted - m * g, 0.]),
            add(blow, add(wade, broad)),
        );
        let mut lost = false;
        if let Some(rise) = &mut fall.rise {
            rise.time += h;
            // The place goes with what they lie on.
            let moved = scale(self.carried, h);
            (rise.from, rise.to) = (add(rise.from, moved), add(rise.to, moved));
            for f in &mut self.feet {
                f.at = add(f.at, moved);
            }
            // Over onto the front first, with straight legs. Then hands and knees take the hips
            // over the place for the feet, and up.
            let on = rise.part(0., 0.6);
            let height = rise.from[1] + (rise.to[1] + KNEE - rise.from[1]) * rise.part(0.28, 0.5);
            let goal = [
                rise.from[0] + (rise.to[0] - rise.from[0]) * on,
                height + (SQUAT - KNEE) * rise.part(0.5, 0.95),
                rise.from[2] + (rise.to[2] - rise.from[2]) * on,
            ];
            let pull = sub(scale(sub(goal, self.hip), 90.), scale(v, 17.));
            let most = 2.2 * GRAVITY;
            let pull = add(pull, [0., g, 0.]);
            let pull = scale(pull, (most / norm(pull).max(1e-9)).min(1.));
            // All they do goes into the ground below them.
            let push = sub(scale(pull, m), add(force, [0., lifted, 0.]));
            total = add(total, push);
            self.books.feet = add(self.books.feet, scale(push, h));
            let [x, y, z] = rise.to;
            let (deck, bed) = self.under(ground, x, y + 0.54, z, ahead);
            // What they were getting up on is no longer there, or they are not.
            let off = (self.hip[0] - x).hypot(self.hip[2] - z);
            lost = y - bed.top > 0.54 || off > 2.5;
            match deck {
                Some(d) => {
                    let at = [x, bed.top, z];
                    self.decks[d].push(at, scale(push, -h), self.origin, ahead);
                }
                None => self.lay([x, bed.top, z], bed.normal, scale(push, -h)),
            }
            fall.spin = [0.; 3];
        } else {
            let own = inverse(fall.turn, moment);
            let more = rotate(fall.turn, std::array::from_fn(|k| own[k] / inertia[k]));
            fall.spin = add(fall.spin, scale(more, h));
            // Limbs that lie about brake a roll, water brakes all of it.
            let brake = if touches > 0 { 2.5 } else { 0.2 } + 6. * sunk;
            fall.spin = scale(fall.spin, 1. / (1. + brake * h));
            let fast = norm(fall.spin);
            fall.spin = scale(fall.spin, (14. / fast.max(1e-9)).min(1.));
            fall.turn = normalized(compose(increment(fall.spin, h), fall.turn));
        }
        self.velocity = add(self.velocity, scale(total, h / m));
        self.hip = add(self.hip, scale(self.velocity, h));
        self.books.wind = add(self.books.wind, scale(blow, h));
        self.books.water = add(
            self.books.water,
            scale(add(wade, add(broad, [0., lifted, 0.])), h),
        );
        self.books.weight = add(self.books.weight, [0., -m * g * h, 0.]);
        self.stirred = sub(self.stirred, scale(wade, h));
        self.pull = [0.; 2];
        if lost {
            (fall.turn, fall.rise) = (fall.lies(), None);
        }

        // Water breaks the fall, and somebody it carries swims on from there.
        let up = rotate(fall.turn, Y);
        if self.floating && fall.time > 0.45 {
            let ahead = up[0] * self.yaw.sin() + up[2] * self.yaw.cos();
            self.swim = Swim {
                tilt: ahead.clamp(-1., 1.).asin(),
                ..Swim::default()
            };
            self.fall = None;
            return;
        }
        // Whatever holds them up, ground, water or the top of some thing: once they come to
        // rest on it, they get up. Who wants to go somewhere does so at once.
        let slow = norm(sub(self.velocity, self.carried)) < 0.8 && norm(fall.spin) < 1.5;
        fall.calm = if slow { fall.calm + h } else { 0. };
        let eager = self.wish != [0.; 2] || self.intent.jump;
        if fall.rise.is_none() && fall.calm > if eager { 0.35 } else { 1. } {
            let to = self.room(ground, self.hip[1] - FLAT, ahead);
            // Face the way that the head lies.
            let yaw = if up[0].hypot(up[2]) > 0.3 {
                up[0].atan2(up[2])
            } else {
                self.yaw
            };
            // The left foot will stand in front of the right one.
            let [hx, hz] = heading(yaw);
            for (i, f) in self.feet.iter_mut().enumerate() {
                let (out, on) = (side(yaw, i), [0.16, -0.12][i]);
                *f = Foot {
                    at: [
                        to[0] + 0.5 * self.habit.beside * out[0] + on * hx,
                        to[1],
                        to[2] + 0.5 * self.habit.beside * out[1] + on * hz,
                    ],
                    yaw: yaw + [self.habit.toe_out, -self.habit.toe_out][i],
                    normal: Y,
                    given: f.given,
                    pressed: f.pressed,
                    ..Foot::default()
                };
            }
            self.yaw = between(0., yaw);
            fall.rise = Some(Rise {
                time: 0.,
                whole: if eager {
                    self.habit.hurry
                } else {
                    self.habit.rise
                },
                from: self.hip,
                lay: fall.turn,
                to,
                yaw,
            });
        }
        self.fall = Some(fall);
        if let Some(rise) = fall.rise.filter(|r| r.time > r.whole) {
            // Something in between may be in the way. Then they look for a place nearer by.
            // If there is none, they are past it.
            let far = (self.hip[0] - rise.to[0]).hypot(self.hip[2] - rise.to[2]);
            let blocked = far >= 0.12;
            let late = rise.time > 1.1 * rise.whole;
            let to = if blocked && late {
                self.room(ground, rise.to[1], ahead)
            } else {
                rise.to
            };
            let by = sub(to, rise.to);
            if norm(by) > 0.1 && fall.time < 5. {
                for f in &mut self.feet {
                    f.at = add(f.at, by);
                }
                let time = 0.7 * rise.whole;
                fall.rise = Some(Rise { to, time, ..rise });
                self.fall = Some(fall);
            } else if !blocked || late {
                self.fall = None;
                self.yaw = between(0., rise.yaw);
                self.hip = [rise.to[0], self.hip[1].max(rise.to[1] + 0.5), rise.to[2]];
                self.level = rise.to[1];
                for f in &mut self.feet {
                    (f.down, f.time) = (true, 1.);
                }
                self.settle(ground, ahead);
            }
        }
        self.collide(ground, ahead, h);
    }

    /// The nearest place where somebody has room to stand, for the soles. They are at the
    /// height `base` now.
    pub(crate) fn room(&self, ground: &dyn Ground, base: f64, ahead: f64) -> Vec3 {
        let [x, _, z] = self.hip;
        let mut best: Option<(f64, Vec3)> = None;
        for ring in 0..9 {
            let far = 0.25 * f64::from(ring);
            let count = if ring == 0 { 1 } else { 4 + 2 * ring };
            for k in 0..count {
                let (sin, cos) = (TAU * f64::from(k) / f64::from(count) + self.yaw).sin_cos();
                let at = [x + far * sin, z + far * cos];
                let bed = self.under(ground, at[0], base + 0.54, at[1], ahead).1;
                let price = far + 0.6 * (bed.top - base).abs();
                if best.is_some_and(|(least, _)| least <= price)
                    || !self.clear(ground, at, &bed, ahead)
                {
                    continue;
                }
                best = Some((price, [at[0], bed.floor(), at[1]]));
            }
            // Farther ones cost more than this one.
            if best.is_some_and(|(least, _)| least < far + 0.25) {
                break;
            }
        }
        best.map_or_else(
            || [x, self.under(ground, x, base + 0.54, z, ahead).1.floor(), z],
            |(_, to)| to,
        )
    }

    /// Whether both feet have a floor there and nothing is where the body would be.
    pub(crate) fn clear(
        &self,
        ground: &dyn Ground,
        [x, z]: [f64; 2],
        bed: &Bed,
        ahead: f64,
    ) -> bool {
        if bed.normal[1] < 0.75 {
            return false;
        }
        let low = [x, bed.top + TALL[0], z];
        let blocked = |d: &crate::Deck| d.reaches(low, ROOM, TALL[1] - TALL[0], self.origin, ahead);
        if self.decks.iter().any(blocked) {
            return false;
        }
        (0..6).all(|k| {
            let (sin, cos) = (PI / 3. * f64::from(k)).sin_cos();
            let at = [x + 0.8 * ROOM * sin, z + 0.8 * ROOM * cos];
            let top = self
                .under(ground, at[0], bed.top + TALL[0], at[1], ahead)
                .1
                .top;
            (top - bed.top).abs() < 0.35
        })
    }
}

pub(crate) fn slerp(a: Quat, b: Quat, s: f64) -> Quat {
    let near = (0..4).map(|k| a[k] * b[k]).sum::<f64>();
    let b = if near < 0. { b.map(|v| -v) } else { b };
    let angle = near.abs().min(1.).acos();
    if angle < 1e-4 {
        return normalized(std::array::from_fn(|k| a[k] + (b[k] - a[k]) * s));
    }
    let [p, q] = [((1. - s) * angle).sin(), (s * angle).sin()].map(|v| v / angle.sin());
    normalized(std::array::from_fn(|k| p * a[k] + q * b[k]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_ground::Location;

    /// The world counts its places from near the player and moves that point along. Whoever
    /// was getting up then went for a place 2 m away, at 8 m/s.
    #[test]
    fn who_gets_up_does_so_where_they_are_wherever_places_are_counted_from() {
        let mut who = Person::new(Location::ZERO, 0.3);
        who.topple([0., 1.]);
        let fall = who.fall.as_mut().expect("they fall");
        fall.rise = Some(Rise {
            time: 0.2,
            whole: 2.,
            from: [0.1, 0.2, 0.3],
            lay: fall.turn,
            to: [0.4, 0., 0.1],
            yaw: 0.3,
        });
        let places = |who: &Person| {
            let fall = who.fall.expect("they fall");
            let rise = fall.rise.expect("they get up");
            [rise.from, rise.to, [0., fall.floor, 0.], who.hip]
                .map(|at| who.origin.translated(at).relative_to(Location::ZERO))
        };
        let before = places(&who);
        let above = |who: &Person| who.feet.map(|f| [f.at[1] - f.bed.top, f.at[1] - f.seen]);
        let stood = above(&who);
        who.rebase(Location::new(2.25, 0.5, -2.25));
        for (a, b) in stood.into_iter().zip(above(&who)) {
            assert!(
                norm([a[0] - b[0], a[1] - b[1], 0.]) < 1e-9,
                "{a:?} became {b:?}"
            );
        }
        for (a, b) in before.into_iter().zip(places(&who)) {
            assert!((a[1] - b[1]).abs() < 1e-9, "{a:?} became {b:?}");
        }
        let flat = |v: [Vec3; 4]| [v[0], v[1], v[3]];
        for (a, b) in flat(before).into_iter().zip(flat(places(&who))) {
            assert!(norm(sub(a, b)) < 1e-9, "{a:?} became {b:?}");
        }
    }
}
