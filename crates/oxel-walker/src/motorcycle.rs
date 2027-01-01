//! Walking beside a motorcycle. One hand takes the end of the bar and the
//! other the rail beside the saddle. The walker has to stay within reach.
//! Pushes go through the hands, and back to the walker's boots.
use crate::{Intent, Person, Touch};
use glam::{DQuat, DVec3};
use oxel_ground::{Location, Vehicle, VehicleControls};
use oxel_systems::{params, params::unit};

params! {
    /// How somebody walks beside a motorcycle, picks it up and pushes it.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Leads {
        /// How far they stand from the middle between the bar and the saddle, for a
        /// person of ordinary height.
        pub beside: f64 = 0.43, "stands beside it by" [0.2..=1., unit::CENTIMETRE, 0.01];
        /// How far behind the middle of its grips they walk when they push it ahead. They are
        /// turned to the way then, and the arm at the handrail would not reach.
        pub behind: f64 = 0.04, "walks behind the middle by" [0.0..=0.3, unit::CENTIMETRE, 0.01];
        /// How far a hand reaches from the hips.
        pub arms: f64 = 1.06, "reach of the arms" [0.5..=1.5, unit::CENTIMETRE, 0.01];
        /// They take hold of it from this far.
        pub from: f64 = 2.8, "takes hold within" [0.5..=5., "m", 0.1];
        /// Of one that rolls no faster.
        pub catches: f64 = 3., "holds on up to" [0.5..=8., unit::KMH, 0.1];
        /// Time for the shoulders to come over it and the fingers to close.
        pub grasps: f64 = 0.35, "takes hold in" [0.05..=2., "s", 0.05];
        /// Who cannot get to the bars, because a rock is in the way, gives up after this
        /// long.
        pub patience: f64 = 1.5, "gives up after" [0.2..=10., "s", 0.1];
        /// Who parks it where no stand holds it lets go of it after this long.
        pub gives_up: f64 = 4., "parks it for at most" [1.0..=20., "s", 0.5];
        /// Coming nearer by less than this does not count.
        pub nears: f64 = 0.02, "gets nearer by" [0.0..=0.2, unit::CENTIMETRE, 0.01];
        /// How eagerly they go to their place beside it.
        pub goes: f64 = 4., "goes to it" [0.5..=12., "1/s", 0.1];
        /// No faster than this.
        pub steps: f64 = 1.55, "walks beside it at" [0.3..=3., unit::KMH, 0.05];
        /// They crouch for a grip so far below the hips.
        pub crouches: f64 = 0.32, "crouches for a grip below" [0.0..=0.8, unit::CENTIMETRE, 0.02];
        /// Beyond this lean they pick it up from the side on which it lies.
        pub lies: f64 = 0.6, "lies from a lean of" [0.1..=1.4, unit::DEGREE, 0.05];
        /// It is up again below this one.
        pub stands: f64 = 0.4, "is up from a lean of" [0.1..=1., unit::DEGREE, 0.05];
        /// Share of the steering that they use.
        pub steers: f64 = 0.85, "steers" [0.1..=1., unit::PERCENT, 0.05];
        /// How far they tilt it towards themselves to push it.
        pub tilts: f64 = 0.025, "tilts it towards them" [0.0..=0.3, unit::DEGREE, 0.005];
        /// They put the stand down when it leans no more and goes no faster than this.
        pub parks: [f64; 2] = [0.25, 0.8];
        /// How far they tilt it while the stand comes out.
        pub waits: f64 = 0.1, "tilts it for the stand" [0.0..=0.3, unit::DEGREE, 0.005];
        /// How fast they let it down on the stand, as the lean ahead of the present one.
        pub lowers: f64 = 0.12, "lets it down" [0.01..=0.5, unit::DEGREE, 0.01];
        /// The farthest they let it down.
        pub lowest: f64 = 0.4, "lets it down to" [0.1..=0.8, unit::DEGREE, 0.02];
        /// How eagerly they bring it to the lean that they want.
        pub rights: f64 = 3.5, "rights it" [0.5..=12., "1/s", 0.1];
        /// How well they damp that.
        pub damps: f64 = 5., "steadies it" [0.5..=20., "1/s", 0.5];
        /// Over this last part of their reach they pull less and less.
        pub gives: f64 = 0.15, "gives near the end of the reach" [0.02..=0.5, unit::CENTIMETRE, 0.01];
        /// What they lift, in their own weights.
        pub lifts: f64 = 1.9, "lifts" [0.2..=3., "× weight", 0.1];
        /// How fast they push it.
        pub pushes: f64 = 1.25, "pushes it at" [0.3..=3., unit::KMH, 0.05];
        /// How eagerly they bring it to that speed.
        pub eager: f64 = 2.5, "gets it going" [0.2..=10., "1/s", 0.1];
        /// How far the hips may fall behind their place beside it before the arms are
        /// straight.
        pub lag: f64 = 0.48, "may fall behind by" [0.1..=1., unit::CENTIMETRE, 0.02];
        /// The hardest they push and pull along the ground.
        pub force: f64 = 600., "pushes with" [100.0..=1500., "N", 10.];
    }
}

/// The walker owns this grip. Letting go never deploys a hidden support.
#[derive(Clone, Copy, Default)]
pub struct Hold {
    side: f64,
    reach: f64,
    closing: bool,
    /// How near they have come to their place beside it so far, m, and for how long they have
    /// come no nearer, s.
    nearest: Option<f64>,
    waits: f64,
    /// For how long they have been parking it, s.
    parks: f64,
}

impl Hold {
    pub fn active(&self) -> bool {
        self.side != 0.
    }

    /// The walker reaches for the grip, then can push with both feet on
    /// the ground. Bike and hips are in chart coordinates, forces in N.
    pub fn guide(
        &mut self,
        who: &mut Person,
        bike: &mut Vehicle,
        here: Location,
        input: VehicleControls,
        take: bool,
        dt: f64,
    ) {
        let Some(rider) = bike.build.rider else {
            return;
        };
        let how = who.leads;
        let [lean, fall] = bike.lean();
        let yaw = bike.yaw();
        let (s, c) = yaw.sin_cos();
        let ahead = DVec3::new(s, 0., c);
        let left = DVec3::new(c, 0., -s);
        let up = DVec3::Y;
        let hips = DVec3::from(who.hips().relative_to(here));
        let hold = self;
        let hands_busy = who.shovel.is_some() || who.hands.iter().any(Option::is_some);
        if who.lies()
            || who.swims()
            || hands_busy
            || bike.speed() > how.catches
            || hips.length() > how.from
        {
            *hold = Hold::default();
        } else if take {
            if hold.side != 0. {
                let [leans, rolls] = how.parks;
                if bike.speed() < rolls && lean.abs() < leans {
                    hold.closing = true;
                } else {
                    *hold = Hold::default();
                }
            } else {
                let side = if lean.abs() > how.lies {
                    lean.signum()
                } else {
                    hips.dot(left).signum()
                };
                *hold = Hold {
                    side,
                    ..Hold::default()
                };
            }
        }
        let side = hold.side;
        bike.lead_bars(None);
        if side == 0. {
            return;
        }
        let turn = (input.steer * how.steers).clamp(-1., 1.);
        let throttle = if hold.closing || bike.fallen || input.brake {
            0.
        } else {
            input.throttle.clamp(-1., 1.)
        };
        let grips = bike.handholds(side).map(DVec3::from);
        let arms = grips.map(|p| p - hips);
        let centre = 0.5 * (grips[0] + grips[1]);
        let spacing = how.beside * who.stature.scale();
        let beside = centre + left * (side * spacing) - ahead * (how.behind * throttle.max(0.));
        let gap = beside - hips;
        let error = gap - up * gap.y;
        let speed = ahead.dot(DVec3::from(bike.velocity));
        // Step with the bar as it arcs up off the ground. Matching only
        // the forward speed leaves the walker an arm's length behind.
        let drift = DVec3::from(bike.velocity) + DVec3::from(bike.angular_velocity).cross(centre);
        let walking = (how.goes * error + drift - up * drift.y).clamp_length_max(how.steps);
        who.intent = Intent {
            go: [walking.x, walking.z].map(|v| v / who.build.walk),
            // Square to the bike to lift it. To push, they turn halfway
            // into the way they go: nobody keeps up with a sidestep.
            face: Some(yaw - side * std::f64::consts::FRAC_PI_2 * (1. - 0.5 * throttle.max(0.))),
            crouch: arms.iter().any(|p| p.y < -how.crouches),
            ..Default::default()
        };
        let span = arms.map(|v| v.length()).into_iter().fold(0., f64::max);
        let farthest = how.arms * who.stature.scale();
        // A fallen bike keeps them off with its bars, so only the arms count.
        if span > farthest {
            let gap = error.length();
            if hold.nearest.is_none_or(|nearest| gap < nearest - how.nears) {
                (hold.nearest, hold.waits) = (Some(gap), 0.);
            } else {
                hold.waits += dt;
            }
            if hold.reach >= 1. || hold.waits > how.patience {
                *hold = Hold::default();
            }
            return;
        }
        let palm = -left * side;
        who.hands = arms.map(|arm| {
            Some(Touch {
                at: arm.to_array(),
                palm: palm.to_array(),
                along: (-up).to_array(),
                curl: 1.,
            })
        });
        // Give the shoulders time to come over the bike and the fingers
        // to close. Do not send a grip to a visitor before it bears.
        hold.reach = (hold.reach + dt / how.grasps).min(1.);
        if !who.grounded() || hold.reach < 1. {
            return;
        }
        bike.lead_bars(Some((turn, throttle == 0.)));
        bike.side_stand(hold.closing);
        if hold.closing && bike.stand_shoe().is_some() && bike.can_dismount() {
            bike.lead_bars(None);
            *hold = Hold::default();
            return;
        }
        if hold.closing {
            // Over a ditch or on too steep a slope no stand bears. Then it lies down.
            hold.parks += dt;
            if hold.parks > how.gives_up {
                bike.lead_bars(None);
                bike.side_stand(false);
                *hold = Hold::default();
                return;
            }
        }
        // About the line of tyre contacts, the effort needed to pick up
        // the weight changes with both the bank and the hand position.
        let origin = DVec3::from(bike.position);
        // While it lies on its side a tyre can be clear of the
        // ground. Locate the rolling line of the unloaded rubber there.
        let foot = |i: usize| {
            let w = &bike.wheels[i];
            if w.grounded {
                return DVec3::from(w.point);
            }
            let axle = DQuat::from_array(w.orientation) * DVec3::X;
            let down = bike.moulds[i].support(axle.to_array(), (-up).to_array());
            DVec3::from(w.position) + DVec3::from(down)
        };
        let bottom = 0.5 * (foot(0) + foot(1)) - origin;
        let com = DVec3::from(bike.center_of_mass()) - origin - bottom;
        let height = com.dot(up);
        let reach = centre - bottom;
        let length2 = reach.dot(left).powi(2) + reach.y * reach.y;
        let towards = if !hold.closing {
            side * how.tilts
        } else if bike.stand_shoe().is_some() {
            // On until the stand bears. How far that is depends on the ground below it.
            let lowest = how.lowest.max(bike.leans_on_stand() + how.lowers);
            (lean + how.lowers).min(lowest)
        } else {
            how.waits
        };
        // They bring it up no faster than they can follow the bars with
        // their feet, and hold it where the arms are nearly straight.
        let follows = ((farthest - span) / how.gives).clamp(0., 1.);
        let correction = (how.rights * (lean - towards)).clamp(-1.0, 1.0) * follows;
        let mass = bike.mass();
        let inertia = bike.build.body.inertia[2] + mass * (height * height + com.dot(left).powi(2));
        let lift = mass * bike.gravity * com.dot(left) + how.damps * inertia * (fall + correction);
        let force = lift / length2.max(0.2);
        let press = (force * reach.dot(left))
            .clamp(0., rider.leg.min(how.lifts * who.mass() * who.gravity));
        let brace = who.withstands(dt) / dt;
        let sideways = (-force * reach.y).clamp(-brace, brace);
        let stride = (throttle * how.pushes - speed) * mass * how.eager;
        // Arms push no further than they reach. A walker whom the bike
        // leaves behind pushes less and less, until both go as fast.
        let lag = error.dot(ahead) * stride.signum();
        let push = stride.clamp(-rider.paddles, rider.paddles) * (1. - lag / how.lag).clamp(0., 1.);
        let along = (left * sideways + ahead * push).clamp_length_max(brace.min(how.force));
        let effort = along + up * press;
        let j = effort * dt;
        bike.apply_impulse_at_point(j.to_array(), (centre + origin).to_array());
        who.brace = [effort.x, effort.z];
        let rest = who.brace((-j).to_array(), dt);
        who.shove(rest, centre.y - hips.y);
        if bike.fallen && lean.abs() < how.stands && !bike.chassis_grounded {
            bike.fallen = false;
        }
    }
}

/// World position and turn of one hand. The palm faces forward and
/// the curled fingers point down in the local grip frame.
pub type Grip = (Location, [f64; 4]);

impl Hold {
    pub fn grips(&self, bike: &Vehicle, at: Location) -> Option<[Grip; 2]> {
        if self.reach < 1. || !self.active() {
            return None;
        }
        let palm = bike.yaw() - self.side * std::f64::consts::FRAC_PI_2;
        let turn = DQuat::from_rotation_y(palm).to_array();
        Some(bike.handholds(self.side).map(|p| (at.translated(p), turn)))
    }
}

impl crate::Shown {
    /// Receive a complete pair. An ordinary gait or a fall has its own pose.
    pub fn remote_grips(&mut self, hands: &[Grip; 2]) {
        self.grasps = hands.map(|(at, turn)| {
            let q = DQuat::from_array(turn);
            (
                1.,
                Touch {
                    at: at.relative_to(self.place),
                    palm: (q * DVec3::Z).to_array(),
                    along: (q * -DVec3::Y).to_array(),
                    curl: 1.,
                },
            )
        });
    }
}

/// The last seated pose is needed even on a host with no renderer.
pub fn astride(v: &Vehicle) -> crate::seat::Seat {
    let [lean, _] = v.lean();
    let [hips, left, right, peg_l, peg_r] = v.saddle().map(DVec3::from);
    let steer = v.wheels[0].steer;
    let vec = DVec3::from_array;
    let turn = DQuat::from_axis_angle(vec(v.wheels[0].mount.kingpin), steer);
    let mut feet = [peg_l, peg_r];
    let out = v.feet();
    for (i, goal) in v.feels.soles.into_iter().enumerate() {
        if let Some(sole) = goal {
            feet[i] = feet[i].lerp(vec(sole), out[i]);
        }
    }
    let shift = v.stance.as_deref().map_or(0., |s| s.shift);
    let size = v.stance.as_deref().map_or(1., |s| s.person.scale());
    let [across, ..] = v.stance.as_deref().map_or([0.; 3], |s| s.rider_offset());
    let (offset, folds) = v.hips();
    let speed = v.speed();
    let ways = v.build.rider.map_or_else(Default::default, |r| r.ways);
    let how = &ways.seat;
    // The hands follow the real bar, even for the brief press
    // away from the bend. The eyes and shoulders lead into it.
    let lead = v.feels.aims;
    let free = (1. - steer.abs() / v.build.steering.lock).max(0.);
    crate::seat::Seat {
        hips: hips + vec(offset),
        // They duck from the wind, keep their head up in a bend, and follow
        // bars that they turn far, or one of them would be out of reach.
        // When sliding a hip off the saddle at a stop, counter-lean the
        // shoulders back over the bars so both hands stay on the grips.
        leans: [
            how.stoops
                + how.ducks * speed.min(how.fast)
                + how.follows * steer.abs()
                + folds
                + (1. - size).max(0.) * how.reaches,
            // The measured weight shift includes the hips. Keep the
            // remaining upper-body reach within the span of the bars.
            how.leads * free * lead - how.turns * steer
                + (across - shift) / (ways.trunk.high * size),
        ],
        hands: [left, right],
        palms: [turn * -DVec3::Y; 2],
        feet,
        toes: [0.; 2],
        gaze: DQuat::from_rotation_z(how.head * lean)
            * DQuat::from_rotation_y(how.looks * lead + how.sees * lean)
            * DVec3::Z,
    }
}

mod impact;
pub use impact::{Impact, Spill};
