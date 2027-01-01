//! Balance about the line joining the two contacts. At walking pace the
//! rider has a second, independent roll input, the normal force at a boot.
//! With speed this authority goes to zero and the bars have to do both jobs.
use super::*;
use fork::Fork;
use stance::ease;
use std::array::from_fn;
use tyre::Tyre;

mod feedback;
mod fork;
mod intent;
mod model;
mod pitch;
mod support;
mod tyre;

struct Ride {
    front: Tyre,
    rear: Tyre,
    fork: Fork,
    road: Under,
    crown: Crown,
    mass: f64,
    g: f64,
    high: f64,
    roll: f64,
    yaw: f64,
    a: f64,
    b: f64,
    spin: f64,
    total: f64,
    drive: f64,
    v: f64,
    speed: f64,
    lean: f64,
    bank: f64,
    rate: f64,
    across: f64,
    turns: f64,
    leg: f64,
    // Acceleration while a foot could still help set up a turn.
    gain: f64,
    carrying: f64,
    lifts: f64,
    drag: f64,
}

impl Ride {
    fn weight(&self) -> f64 {
        self.g * self.mass * self.crown.arm
    }

    fn time(&self) -> f64 {
        ((self.roll + self.mass * self.high.powi(2)) / self.weight()).sqrt()
    }

    /// Vertical distance between mass and support at the current lean.
    fn height(&self) -> f64 {
        self.crown.arm * (self.bank - self.road.slope).cos() + self.crown.radius
    }

    fn command(
        &self,
        v: &Vehicle,
        r: &Rider,
        bend: &intent::Bend,
        peg: bool,
        ground: &impl Road,
        trunk: &mut f64,
    ) -> [f64; 3] {
        let bars = r.ways.bars;
        let s = v.stance.as_deref().expect("a rider on two wheels");
        let target = v.feels.wanted;
        let prop = self.prop(r, target, bend.grip, v.feels.aims, bend.slide.share);
        let dab = self.leg * prop;
        let [across, turns, course] = self.trim(v, r, target - dab, &bend.slide);
        // M y' = (Af + Ar)(hp − y) for a change in roll rate p.
        // Count only the fraction of it the tyres can take up in
        // one interval. A planted boot gives the other support.
        let stiffness = self.front.stiff(self.v) + self.rear.stiff(self.v);
        let settled = -(-0.5 * self.time() * stiffness / self.mass).exp_m1();
        let rolls = s.rolling * (self.leg + (1. - self.leg) * settled);
        let error = [
            self.bank - target,
            self.rate - rolls,
            self.across - across - self.height() * rolls,
            self.turns - turns,
            self.fork.course - course,
        ];
        let scale = [
            r.tips,
            bars.rolls,
            bars.drifts,
            bars.turns,
            bars.hangs.max(r.tips),
            bars.swings,
            self.effort(v, r, error[3]),
        ];
        // A boot has to take weight before its rider can feel the
        // pressure. Commit to that share for one feel of the load.
        let support = self.shifting(r);
        let action = if support > 0. && r.ways.trunk.most > 0. {
            self.with_trunk(v, r, support, error, scale)
        } else {
            let commit = self.leg * bars.feels;
            feedback::command(self.model(), scale, 0.5 * self.time(), commit, error)
        };
        // With a pinned contact line, T d′ = d − B/K. Under a steady
        // push the growing error reaches zero in t if B = Kd/(1−exp(−t/T)).
        // Leave enough time for the opposite boot to get to the ground.
        let d = error[0] + self.time() * error[1];
        let reach = r.ways.feet.reaches[1].max(bars.feels);
        // If a spinning rear cannot oppose yaw, the front impulse
        // J Δr / a that arrests it also imparts roll momentum h J Δr / a.
        // The leg must be able to oppose this impulse *even when level*.
        // The rear patch recovers at its stiffness times its mobility.
        let h = self.height();
        let mobility = self.mass.recip() + self.b * self.b / self.yaw + h * h / self.roll;
        let remains = (-0.5 * self.time() * mobility * self.rear.stiff(self.v)).exp();
        let reserve =
            remains * self.time() * h * self.yaw * error[3] / (self.a.max(0.1) * self.roll);
        let limit = self.weight() / -(-reach / self.time()).exp_m1();
        let hands = self.hands(v, r);
        let strength = r.leg.min(r.ways.feet.dabs) * r.foot[0];
        let boot = [
            (limit * (d + reserve.min(0.))).clamp(-strength, 0.),
            (limit * (d + reserve.max(0.))).clamp(0., strength),
        ];
        let [u, press] = action.within(hands, boot);
        // Send the full request to the leg so the boot can still come
        // down. Until it gets there, ask the hands to make up the part
        // missing from the ground, including the steady prop in a bend.
        let prop = self.weight() * prop;
        let demand = press + prop;
        let u = if self.leg == 0. || demand == 0. {
            u
        } else {
            let side = demand.signum();
            let landed = if side < 0. && peg {
                0.
            } else {
                v.bearing(r, side, ground)
            };
            let actual = demand * landed - prop;
            action.within(hands, [actual; 2])[0]
        };
        *trunk += support * (r.ways.trunk.hips * s.shift - *trunk) + action.shift(u, press);
        [u, self.leg * press + self.weight() * dab, reserve]
    }
}

impl Vehicle {
    /// What is felt at the two patches, the grips and seat, and the side
    /// requested by the player, give a fork angle, posture and leg loads.
    pub(super) fn balance(
        &mut self,
        r: &Rider,
        input: Controls,
        sees: looks::Sees,
        ground: &impl Road,
        dt: f64,
    ) -> (f64, Vec3, Leg) {
        let falls = self.topples(self.gravity);
        let ride = Ride::feel(self, r, ground, dt, &falls);
        let steer = input.steer.clamp(-1., 1.);
        let steering = self.build.steering;
        let s = self.stance.as_deref_mut().expect("a rider on two wheels");
        let speed = self.velocity[0].hypot(self.velocity[2]);
        let rest = s.lean_on(
            r,
            stance::Support {
                speed,
                steer,
                leaves: self.feels.gas > 0. && !input.brake,
                lean: ride.lean,
                falling: ride.rate,
                slope: ride.road.slope,
                level: ride.road.level,
                clear: ride.road.clear,
                stands: self.wheels[0].grounded && self.wheels[1].grounded,
            },
            &falls,
            crate::fleet::MOTORCYCLE_SEAT,
        );
        // At walking pace get the same moment from the tightest turn
        // as from leaning to the point where a boot comes off the peg.
        let tight = (r.ways.bars.locks * steering.lock).tan().max(0.01);
        let walk = (ride.g * (ride.a + ride.b) * r.tips.tan() / tight).sqrt();
        let rolling = ease(ride.speed / walk - 0.5);
        let spin_up = ease(self.feels.gas / r.effort);
        let stand = if s.steps.walks() {
            1.
        } else {
            (1. - rolling) * (1. - spin_up)
        };
        let turn = steering.rate * dt;
        self.feels.aims += (steer - self.feels.aims).clamp(-turn, turn);
        let bend = ride.bend(self, r, self.feels.aims);
        let s = self.stance.as_deref_mut().expect("a rider at the bars");
        let dab = r.tips * ride.leg * self.feels.aims;
        let rest = rest + ride.road.level;
        // Only the propping foot and hips aim at the resting lean.
        // As soon as drive takes up, that lean needs to be caught.
        let moving = bend.bank + dab;
        let wanted = moving + stand * (rest - moving);
        let (angle, rate) = ride.plan(r, self.feels.wanted, s.rolling, moving, bend.grip, dt);
        self.feels.wanted = angle;
        s.rolling = rate;
        let mut leg = Leg::default();
        let mut posture = ride.posture(self, r, sees, ride.lean - wanted);
        let heaves = self.stance.as_deref().expect("a rider").steps.heaves();
        if !heaves && !input.brake && !input.handbrake {
            ride.cover(self, r, &mut posture, &mut leg);
        }
        let [rate, press, reserve] = ride.command(self, r, &bend, leg.peg, ground, &mut posture[0]);
        leg = Leg {
            peg: leg.peg,
            pedal: leg.pedal,
            ..ride.foot(self, r, stand, rest, press)
        };
        leg.catch += reserve * rolling * ride.leg;
        leg.falls += reserve * rolling * ride.leg;
        if let Some((rise, ahead)) = self.gets_up(r, leg.press, ground) {
            posture[1] = rise;
            posture[2] = ahead;
        }
        let point = |angle: f64| {
            if steering.lock == 0. {
                0.
            } else {
                (angle - ride.fork.course) * steering.rate / steering.lock
            }
        };
        // While leaving a stop the fork has a finite way to go
        // before it can carry the lean. In the time to take the
        // bars off the stop it can gain most of a walking speed.
        // Roll ahead to the curvature supported by the present bank.
        let turn_time = steering.lock / steering.rate + r.ways.bars.feels;
        let pull = (ride.drive / ride.mass).max(0.);
        let rolls_at = ride.speed + pull * turn_time;
        let bank = (ride.bank - ride.road.level).abs().max(r.tips);
        let curve = (ride.g * (ride.a + ride.b) * bank.tan()).atan2(rolls_at.powi(2));
        let direct = point(self.feels.aims * steering.lock.min(curve.max(0.)));
        // Below a walk, point into the turn. An unloaded front wheel
        // aligns with the way its patch will be moving on landing.
        let way = (ride.across - ride.height() * ride.rate + ride.a * ride.turns).atan2(ride.v);
        // As the fork extends the current load is already less than
        // the one the hands have felt. Do not bank on the old support.
        let now = self.wheels[0].normal_load;
        let lift = (ride.drive * ride.height() / (ride.mass * ride.g * ride.b)).clamp(0., 1.);
        // The filtered load lags a ramp by one feel of the load.
        // Extrapolate that fall to the end of the next bar movement.
        let load = ride.front.load.min(now + lift * (now - ride.front.load));
        let steers =
            ease(load * (ride.a + ride.b) / (r.ways.bars.needs * ride.mass * ride.g * ride.b));
        // As drive consumes the front normal load, a final steer
        // also leaves yaw momentum which the rear wheel alone cannot
        // take out. Give up the same share of steering impulse early.
        let steers = steers * ease((1. - lift) / r.ways.bars.needs);
        let land = point(way);
        let ahead = land + (rate - land) * steers;
        let course = ride.fork.course + dt * (direct + rolling * (ahead - direct));
        let angle = ride.fork.turn(self, r, course, dt);
        (angle, posture, leg)
    }
}

#[test]
fn zero_lock_stiffness_and_drift_remain_finite() {
    use oxel_systems::ground::{Ground, Surface};
    struct Flat;
    impl Ground for Flat {
        fn sample(&self, _: f64, _: f64) -> Surface {
            Surface::default()
        }
    }
    impl Road for Flat {}
    let mut build = crate::fleet::motorcycle();
    let edit = std::sync::Arc::make_mut(&mut build);
    edit.steering.lock = 0.;
    let r = edit.rider.as_mut().unwrap();
    r.holds = 0.;
    r.ways.bars.hangs = 0.;
    let r = *r;
    let mut v = Vehicle::new(build).put(0., 0., 0., &Flat);
    let input = Controls {
        steer: 1.,
        ..Controls::default()
    };
    for speed in [0., 3., 17.] {
        v.velocity = scale(Z, speed);
        v.sync_wheels();
        let (angle, body, leg) = v.balance(&r, input, looks::Sees::default(), &Flat, 1. / 240.);
        assert_eq!(angle, 0.);
        assert!(body.into_iter().all(f64::is_finite));
        assert!(leg.press.is_finite() && leg.catch.is_finite());
        let falls = v.topples(v.gravity);
        let mut ride = Ride::feel(&mut v, &r, &Flat, 1. / 240., &falls);
        ride.bank = std::f64::consts::PI;
        assert_eq!(ride.plan(&r, 0., 0., 0.5, 0.1, 1. / 240.), (0., 0.));
    }
}
