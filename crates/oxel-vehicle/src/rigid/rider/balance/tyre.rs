//! What is left of the two lateral forces, including the spin of a
//! driven wheel. No material names enter the rider's estimate.
use super::*;

#[derive(Clone, Copy, Default)]
pub(super) struct Tyre {
    pub load: f64,
    pub grip: f64,
    pub pull: f64,
    tread: f64,
    pub slope: f64,
    pub camber: f64,
    pub slip: f64,
    slide: f64,
    stiffness: f64,
    rolls: f64,
    pub shear: bool,
    curve: [f64; 3],
}

impl Tyre {
    pub(super) fn felt(w: &Wheel, r: &Rider, s: &Stance, i: usize, load: f64) -> Self {
        let curve = s.knows[i].unwrap_or([r.ways.bars.least; 3]);
        let [low, mid, high] = curve;
        let grip = low.max(mid).max(high).max(r.ways.bars.least);
        let shear = low != high || low != mid;
        let tyre = &w.mount.tyre;
        let mut slope = if shear { low / SHEAR[0] } else { tyre.corners };
        let forward = w.patch_speed.slip;
        let side = w.patch_speed.lateral;
        let slide = forward.hypot(side);
        let tread = w.torque / (tyre.radius - w.deflection).max(0.01);
        let stiffness = (forward * tread - side * w.lateral_force) / slide.powi(2).max(1e-6);
        // Camber as well as slip bends rubber. Project the measured
        // force onto the *whole* deformation. Using just sideways slip
        // here would count the camber force twice in the roll model.
        let mut camber = 0.;
        if w.bent != [0.; 2] {
            let [x, y] = w.bent;
            let strain = (tyre.pulls * x).hypot(tyre.corners * y) / tyre.relaxes;
            let force = tread.hypot(w.lateral_force);
            let share = (force / (w.normal_load * strain).max(1e-6)).min(1.);
            slope *= share;
            camber = tyre.cambers * share;
        }
        Self {
            load,
            grip,
            slide,
            stiffness: stiffness.max(0.),
            pull: w.tractive_force,
            // The traction used and the friction disc must belong
            // to the same load. A bump can double the instantaneous
            // force before the filtered normal load has caught up.
            tread: tread * load / w.normal_load.max(1.),
            slope: slope.max(r.ways.bars.least),
            rolls: (w.patch_speed.hub + forward).abs(),
            camber,
            slip: s.slips[i],
            shear,
            curve,
        }
    }

    /// Secant stiffness per m/s. With large spin the direction of slip
    /// rotates through dy/|spin| and so does the saturated force μN.
    pub fn stiff(self, v: f64) -> f64 {
        if self.camber > 0. {
            return self.load / (self.rolls.max(1.) / self.slope).max(self.slip / self.grip);
        }
        let nominal = self.load / (v / self.slope).hypot(self.slip / self.grip);
        // Resolve the tread force along the slip to read its stiffness.
        // Ploughing slows the hub directly and cannot turn with slip. On
        // a sliding, braked front its separate moment can reverse the
        // steering response. The current contact matters immediately.
        let slides = ease(self.slide * self.slope / (self.grip * v));
        nominal + (self.stiffness - nominal) * slides
    }

    /// Share of the disc that can point across the way at a tolerable
    /// drift. As the wheel spins, drive can only be exchanged for side force.
    pub fn reserve(self, v: f64, angle: f64) -> f64 {
        let across = v * angle.tan();
        if self.shear {
            self.soil_force(across, v)
        } else if self.slip == 0. {
            self.grip
        } else {
            self.grip * across / across.hypot(self.slip)
        }
    }

    /// Side force left without giving up drive. Only tread force spends
    /// the friction budget. Drag on the hub itself is separate.
    pub fn lateral(self) -> f64 {
        ((self.grip * self.load).powi(2) - self.tread.powi(2))
            .max(0.)
            .sqrt()
    }

    pub fn thrust(self, drift: f64, v: f64) -> f64 {
        if self.shear {
            self.load * self.soil_force(-drift, v)
        } else {
            let cap = self.load * self.grip;
            (-self.stiff(v) * drift).clamp(-cap, cap)
        }
    }

    /// One patch of soil moves along the whole slip vector. For its
    /// length s the share of the shear across the way is across / s.
    /// Both factors increase with across, up to a sliding plateau.
    fn soil_force(self, across: f64, v: f64) -> f64 {
        let slip = across.hypot(self.slip);
        if slip == 0. {
            return 0.;
        }
        let ratio = slip / self.rolls.max(v);
        let (mut force, mut last) = (0_f64, 0.);
        for (at, next) in SHEAR.into_iter().zip(self.curve) {
            let gain = (next - force).max(0.);
            if ratio < at {
                force += gain * ((ratio - last) / (at - last));
                break;
            }
            (force, last) = (force + gain, at);
        }
        force * (across / slip)
    }

    fn drift(self, need: f64, v: f64, limit: f64) -> f64 {
        if need == 0. {
            return 0.;
        }
        let (mut lo, mut hi) = (0., v * limit.tan());
        // Half a bin at the largest allowed drift is under 0.01°.
        for _ in 0..12 {
            let mid = 0.5 * (lo + hi);
            if self.soil_force(mid, v) < need.abs() {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        (0.5 * (lo + hi)).atan2(v).copysign(need)
    }

    /// Invert the measured force curve for the trim about which to balance.
    pub fn angle(self, wheel: &Wheel, need: f64, lean: f64, v: f64, r: &Rider) -> f64 {
        let most = r.most;
        let share = (need / self.grip).clamp(-most, most);
        let force = self.grip * share;
        if self.shear {
            self.drift(force, v, r.ways.bars.hangs)
        } else if self.camber > 0. {
            // A brush has a single force curve for both components.
            // Invert its magnitude and take the lateral projection.
            let tyre = &wheel.mount.tyre;
            let total = force.hypot(self.tread / self.load.max(1.));
            let bend = Rubber::angle(tyre, total.min(most * self.grip), 0., self.grip);
            let side = bend * force / total.max(1e-6) - tyre.cambers * lean.tan() / tyre.corners;
            side * self.rolls / v
        } else {
            (self.slip * share).atan2(v * (1. - share * share).max(0.).sqrt())
        }
    }
}

impl Vehicle {
    /// The player's throttle stays open while changing gear, so the
    /// engine gains speed under its own torque right up to the limiter.
    fn free_crank(&self, crank: f64) -> f64 {
        let engine = &self.build.engine;
        let torque = self.power.drive.made.torque.max(0.);
        (crank + self.build.gears.takes * torque / engine.inertia).min(engine.limit)
    }

    /// At full pull the next change cannot be postponed indefinitely.
    /// Anticipate it over one roll and one gear change. If the clutch
    /// rejoined before the patch could react, conservation of angular
    /// momentum would add Δω = Jg² (Ω/g − ω)/(I + Jg²) at the wheel.
    /// Budget the lateral force left with that much spin.
    pub(super) fn after_shift(&self, r: &Rider, ride: &Ride) -> f64 {
        let gears = &self.build.gears;
        let motor = &self.power.drive;
        let gear = motor.gear;
        let tyre = ride.rear;
        let room = tyre.lateral();
        if self.feels.gas <= 0. || gear < 1 || ride.leg == 1. || !gears.cuts {
            return room;
        }
        let wheel = &self.wheels[1];
        let radius = (wheel.mount.tyre.radius - wheel.deflection).max(0.01);
        let ratio = gears.ratio(gear, false);
        let inertia = self.build.engine.inertia;
        let spin = |g: f64, crank: f64, omega: f64| {
            let reflected = inertia * g * g;
            let rise = reflected * (crank / g - omega).max(0.) / (reflected + wheel.inertia());
            radius * rise
        };
        let mut slip = 0_f64;
        if gear > 1 {
            let taking = motor.ratio(gears, false) > ratio;
            let free = if taking {
                self.free_crank(motor.crank)
            } else {
                motor.crank
            };
            slip = spin(ratio, free, wheel.omega);
        }
        if (gear as usize) < gears.ratios.len() && ride.drive > 0. {
            let now = self.rolls(r).min(wheel.omega);
            let then = gears.shifts[1] / ratio;
            let horizon = ride.time() + gears.takes;
            let gain = ride.drive * horizon / (ride.mass * radius);
            let soon = ease(1. - (then - now) / gain);
            let next = gears.ratio(gear + 1, false);
            let free = self.free_crank(gears.shifts[1]);
            slip = slip.max(soon * spin(next, free, then));
        }
        if slip == 0. {
            return room;
        }
        let side = ride.v * r.ways.bars.hangs.tan();
        let left = tyre.load * tyre.grip * side / side.hypot(slip);
        room.min(left)
    }

    /// A faster crank must give angular impulse J Δω to the clutch
    /// on re-engagement. Budget its reflection at the wheel over
    /// the gear change. If that much drive would cost more than one
    /// tolerable yaw error, carry this gear through the bend. Always
    /// let it change up before the engine runs out of revs.
    pub(in crate::rigid::rider) fn keeps_gear(&self, r: &Rider, steer: f64) -> bool {
        let gears = &self.build.gears;
        let motor = &self.power.drive;
        let gear = motor.gear;
        if self.feels.gas <= 0.
            || gear < 1
            || gear as usize >= gears.ratios.len()
            || gears.takes <= 0.
        {
            return false;
        }
        let rear = &self.wheels[1];
        let radius = (rear.mount.tyre.radius - rear.deflection).max(0.01);
        let ratio = gears.ratio(gear, false);
        let speed = ratio * rear.omega;
        let gains = gears.takes * rear.tractive_force.max(0.) / (self.mass() * radius);
        if speed < gears.shifts[0] || speed + ratio * gains >= gears.shifts[1] {
            return false;
        }
        let Some(s) = self.stance.as_deref() else {
            return false;
        };
        let tyre = Tyre::felt(rear, r, s, 1, rear.normal_load);
        let next = gears.ratio(gear + 1, false);
        let free = self.free_crank(motor.crank);
        let extra = self.build.engine.inertia * next * (free - rear.omega * next).max(0.);
        let drive = tyre.tread + extra / (gears.takes * radius);
        let left = ((tyre.grip * tyre.load).powi(2) - drive.powi(2))
            .max(0.)
            .sqrt();
        // The rider may already have started a bend that is not
        // yet felt at the back. By the time the clutch rejoins
        // the rear has to support its share of that bend too.
        let trail = if tyre.camber == 0. { r.trail } else { 1. };
        let moves = (steer.clamp(-1., 1.) - self.feels.aims).abs().min(1.);
        let ask = moves * r.trusts * trail;
        let bend = ask * tyre.load * tyre.grip;
        let lost = (rear.lateral_force.abs().max(bend) - left).max(0.);
        let com = self.local_com();
        let [_, y, b] = sub(com, rear.local_position());
        let a = self.wheels[0].local_position()[2] - com[2];
        // On the approach to a lip the clutch impulse can lift the
        // front before the ramp does. Nf L = W b − X h. Keep this
        // gear through the climb if the tread could take that pull.
        let look = r.ways.ledge.sees * dot(self.velocity, self.forward());
        if tyre.grip * (y + radius) >= b && s.ahead.climbing(look, a + b) {
            return true;
        }
        let yaw = self.build.body.inertia[1] + self.wheels[0].mass() * a * a + rear.mass() * b * b;
        lost * gears.takes * b > yaw * r.ways.bars.turns
    }
}

#[test]
fn a_spinning_tread_shears_one_patch_in_the_direction_of_slip() {
    // Equal speeds along the surface and across it, 15 % total slip.
    let slip = 0.15 * std::f64::consts::FRAC_1_SQRT_2;
    let soil = Tyre {
        rolls: 1.,
        slip,
        curve: [0.15, 0.24, 0.37],
        grip: 0.37,
        shear: true,
        ..Tyre::default()
    };
    let v = 1. - slip;
    let held = 0.24 * std::f64::consts::FRAC_1_SQRT_2;
    let angle = slip.atan2(v);
    assert!((soil.reserve(v, angle) - held).abs() < 1e-12);
    for side in [-1., 1.] {
        let drift = soil.drift(side * held, v, 0.25);
        assert!((drift - side * angle).abs() < 1e-4);
    }
    assert_eq!(soil.drift(0., v, 0.25), 0.);
    assert_eq!(soil.drift(held, v, 0.), 0.);
}

#[test]
fn a_press_can_claim_the_rear_grip_before_the_tread_turns() {
    let mut v = Vehicle::new(crate::fleet::motorcycle());
    let r = v.build.rider.unwrap();
    let gears = &v.build.gears;
    let ratio = gears.ratio(2, false);
    v.power.drive.gear = 2;
    v.power.drive.crank = 48. * ratio;
    v.feels.gas = 0.35;
    v.stance.as_deref_mut().unwrap().knows[1] = Some([0.25, 0.5, 0.6]);
    let rear = &mut v.wheels[1];
    rear.omega = 48.;
    rear.normal_load = 2000.;
    rear.torque = 250.;
    rear.tractive_force = 750.;
    // No side force yet. In the next ratio the excess spin of
    // the crank would take all the side force the bend will need.
    assert!(!v.keeps_gear(&r, 0.));
    for turn in [-1., 1.] {
        assert!(v.keeps_gear(&r, turn));
        v.feels.aims = turn;
        assert!(!v.keeps_gear(&r, turn));
        v.feels.aims = 0.;
    }
    // A turn may postpone an upshift, never run it past redline.
    v.wheels[1].omega = gears.shifts[1] / ratio;
    assert!(!v.keeps_gear(&r, 1.));
}
