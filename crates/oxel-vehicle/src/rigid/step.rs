//! Drive, travel constraints and integration at a bounded mechanical substep.
use super::dynamics::*;
use super::*;

/// Long-travel coils: 1.3 Hz in ride and about a third of critical damping,
/// the usual choice for an off-road pickup. Rubber takes over near the end.
const SUSPENSION_K: f64 = 24_000.;
const PRELOAD: f64 = SPRUNG_MASS * GRAVITY / 4.;
pub(super) const DAMPING: f64 = 2300.;
const BUMP_RUBBER_K: f64 = 150_000.;
const BUMP_RUBBER_M: f64 = 0.05;

pub(super) const BRAKE_TORQUE: f64 = 2300.;

pub(super) fn spring_force(travel: f64) -> f64 {
    let rubber = (MIN_TRAVEL + BUMP_RUBBER_M - travel).max(0.);
    PRELOAD + SUSPENSION_K * (STATIC_TRAVEL - travel) + BUMP_RUBBER_K * rubber
}
/// Energy in J stored in one coil and its bump rubber, zero when it hangs free.
pub fn spring_energy(travel: f64) -> f64 {
    let rubber = (MIN_TRAVEL + BUMP_RUBBER_M - travel).max(0.);
    0.5 * (SUSPENSION_K * (travel - FREE_TRAVEL).powi(2) + BUMP_RUBBER_K * rubber * rubber)
}
/// Travel in m at which an unloaded wheel hangs.
pub const FREE_TRAVEL: f64 = STATIC_TRAVEL + PRELOAD / SUSPENSION_K;
/// Traction control. It brakes the faster wheel of a driven axle, and the
/// open differential then gives the other one the same torque.
struct Traction {
    fast: Constraint,
    slow: Row,
    limit: f64,
}
impl Traction {
    /// None while the wheels of the axle turn at speeds a corner explains.
    fn new([a, b]: [Row; 2], m: &Motion, h: f64) -> Option<Self> {
        let [a, b] = [a, b].map(|row| Constraint::new(m, row));
        let [u, v] = [&a, &b].map(|c| c.speed(m));
        let (fast, slow) = if u.abs() > v.abs() {
            (a, b.row)
        } else {
            (b, a.row)
        };
        // In the tightest corner the difference reaches 4.5 rad/s.
        let torque = (150. * ((u - v).abs() - 5.)).clamp(0., 0.5 * BRAKE_TORQUE);
        (torque > 0.).then_some(Self {
            fast,
            slow,
            limit: h * torque,
        })
    }
    fn solve(&mut self, m: &mut Motion) {
        let speed = self.fast.speed(m) - self.fast.k * self.fast.impulse;
        let slow = product(&self.slow, &m.q);
        // Friction can stop a wheel, not turn it round.
        let (target, lo, hi) = if speed > 0. {
            (slow.max(0.), -self.limit, 0.)
        } else {
            (slow.min(0.), 0., self.limit)
        };
        self.fast.project(m, target, 0., lo, hi);
    }
}
/// Shaft speed in rad/s at which the anti-lock valve lets go of a wheel.
/// The wheels keep turning, so they still steer, and in the air the body
/// does not take over their spin. Below walking pace they lock. Loose
/// ground only brakes well once the tyre ploughs, so an off-road valve
/// waits longer where the wheel sinks in.
fn release_speed(forward: f64, sinkage: f64) -> f64 {
    let slip = 0.15 + 0.55 * (sinkage / 0.02).clamp(0., 1.);
    let t = ((forward.abs() - 2.) / 2.).clamp(0., 1.);
    (1. - slip) * forward / RADIUS * t * t * (3. - 2. * t)
}
pub(super) struct Guide {
    damper: Constraint,
    pub(super) shaft: Constraint,
    pub(super) brake: f64,
    /// Shaft speed the brake holds, zero for a locked wheel.
    pub(super) hold: f64,
    start: f64,
    softness: f64,
    stop: Constraint,
    lo: f64,
    hi: f64,
}
impl Guide {
    pub(super) fn rate(&self, m: &Motion) -> f64 {
        self.stop.speed(m)
    }
    /// Project normal force, rim and suspension travel together. The stop
    /// and rim both accelerate the unsprung mass, so solving each on its
    /// own makes a hard landing converge at the hub/body mass ratio.
    pub(super) fn contact(
        &mut self,
        m: &mut Motion,
        normal: &mut Constraint,
        target: f64,
        softness: f64,
        rim_limit: f64,
    ) {
        let a = normal.k;
        let b = product(&normal.row, &self.stop.delta);
        let c = self.stop.k;
        let u = normal.speed(m) - a * normal.impulse - b * self.stop.impulse;
        let v = self.stop.speed(m) - c * self.stop.impulse - b * normal.impulse;
        let impulse = |speed: f64, k: f64| {
            ((target - speed) / (k + softness))
                .max((rim_limit.min((-speed).max(0.)) - speed) / k)
                .max(0.)
        };
        let mut j = impulse(u, a);
        let rate = v + b * j;
        let mut stop = 0.;
        let bound = rate.clamp(self.lo, self.hi);
        if bound != rate {
            // Eliminate the active travel row. The ring meets the
            // substrate only after all available pneumatic travel.
            j = impulse(u + b * (bound - v) / c, a - b * b / c);
            stop = (bound - v - b * j) / c;
        }
        normal.set(m, j);
        self.stop.set(m, stop);
    }

    /// Friction only slows a shaft down. It cannot drive a wheel that turns
    /// slower than the speed at which the valve opens.
    pub(super) fn brake_range(&self) -> [f64; 2] {
        [
            if self.hold < 0. { 0. } else { -self.brake },
            if self.hold > 0. { 0. } else { self.brake },
        ]
    }

    /// A hub that nothing but its load holds down.
    pub(super) fn loose(i: usize, w: &Wheel, m: &Motion) -> Self {
        let row = travel_row(i, w);
        Self {
            damper: Constraint::new(m, row),
            shaft: Constraint::new(m, spin_row(i, w)),
            brake: 0.,
            hold: 0.,
            start: 0.,
            softness: 0.,
            stop: Constraint::new(m, row),
            lo: f64::NEG_INFINITY,
            hi: f64::INFINITY,
        }
    }

    fn new(
        i: usize,
        w: &Wheel,
        m: &Motion,
        h: f64,
        supported: bool,
        [brake, hold]: [f64; 2],
    ) -> Self {
        let shaft = Constraint::new(m, spin_row(i, w));
        // A wheel that turns against the travel has to stop first.
        let hold = if shaft.speed(m) * hold < 0. { 0. } else { hold };
        Self {
            damper: Constraint::new(m, travel_row(i, w)),
            shaft,
            brake,
            hold,
            start: w.travel_rate,
            softness: 2. / (h * DAMPING),
            stop: Constraint::new(m, travel_row(i, w)),
            lo: if supported {
                (MIN_TRAVEL - w.travel).min(0.) / h
            } else if w.travel <= MIN_TRAVEL {
                0.
            } else {
                f64::NEG_INFINITY
            },
            hi: if supported {
                (MAX_TRAVEL - w.travel).max(0.) / h
            } else if w.travel >= MAX_TRAVEL {
                0.
            } else {
                f64::INFINITY
            },
        }
    }
    fn solve(&mut self, m: &mut Motion, damp: bool) {
        if damp {
            self.damper.project(
                m,
                -self.start,
                self.softness,
                f64::NEG_INFINITY,
                f64::INFINITY,
            );
        }
        let unrestrained = self.stop.speed(m) - self.stop.k * self.stop.impulse;
        let j = (unrestrained.clamp(self.lo, self.hi) - unrestrained) / self.stop.k;
        self.stop.set(m, j);
    }
}

impl Vehicle {
    pub fn step(&mut self, dt: f64, controls: Controls, ground: &mut impl Road) {
        if !dt.is_finite() || dt <= 0. {
            return;
        }
        let mut controls = controls;
        if !controls.steer.is_finite() {
            controls.steer = 0.;
        }
        if !controls.throttle.is_finite() {
            controls.throttle = 0.;
        }
        let steps = (dt / MAX_STEP).ceil() as usize;
        let h = dt / steps as f64;
        self.tyre = controls.tyre;
        if self.carriage.is_some() {
            let mut sum = [0.; 2];
            for _ in 0..steps {
                let read = self.carry(h, ground);
                sum = [sum[0] + read[0], sum[1] + read[1]];
            }
            let c = self
                .carriage
                .as_mut()
                .expect("no step takes the carriage away");
            [c.pull, c.torque] = sum.map(|v| v / dt);
            return;
        }
        for w in &mut self.wheels {
            w.travel = w.travel.clamp(MIN_TRAVEL, MAX_TRAVEL);
        }
        self.sync_wheels();
        let mut m = Motion::from_body(self);
        m.stop_limits(self, self.wheels.map(|w| w.travel));
        m.store(self);
        let driven = if controls.four_wheel_drive { 0 } else { 2 };
        for _ in 0..steps {
            let turns = self.wheels[driven..].iter().map(|w| w.omega).sum::<f64>();
            let mean = turns / (4 - driven) as f64;
            self.power.step(controls, self.air, mean, h);
            self.substep(h, controls, ground);
        }
    }
    fn substep(&mut self, h: f64, input: Controls, ground: &mut impl Road) {
        // Drift-kick-drift. All reactions act on the common midpoint
        // geometry, so a resting support has zero translational drift.
        // In air the loads evolve continuously through each travel
        // stop. Under support put both spring and damper at the same
        // time as the normal impulse, keeping static equilibrium exact.
        let mut brakes = [if input.brake { BRAKE_TORQUE * h } else { 0. }; 4];
        let free_guides = self.wheels.map(|w| !w.grounded);
        self.drift(0.5 * h, &mut brakes, free_guides);
        let steer = input.steer.clamp(-1., 1.) * 0.56;
        let mut motion = if self.wheels[..2].iter().all(|w| w.steer == steer) {
            Motion::from_body(self)
        } else {
            // The canonical spin includes orbital momentum of carried mass.
            // Steer in the assembly's own translational frame, as in drift.
            let (p, l) = self.momenta();
            let vcm = scale(p, 1. / self.mass());
            let joint = self.joint_speeds(vcm);
            let old_com = self.com_offset();
            for w in &mut self.wheels[..2] {
                w.steer += (steer - w.steer).clamp(-2.8 * h, 2.8 * h);
            }
            self.position = add(self.position, sub(old_com, self.com_offset()));
            let moved = Motion::transport(self, vcm, l, joint);
            moved.store(self);
            moved
        };
        ground.turns(self, h);
        super::water::exchange(self, &mut motion, ground, h);
        super::drag::exchange(self, &mut motion, h);
        let shafts: [Row; 4] = std::array::from_fn(|i| spin_row(i, &self.wheels[i]));
        // Part-time 4H/4L connects the two carrier averages. Each axle
        // can still turn its half-shafts at different speeds in a corner.
        if input.four_wheel_drive {
            motion.connect(std::array::from_fn(|i| {
                0.5 * (shafts[0][i] + shafts[1][i] - shafts[2][i] - shafts[3][i])
            }));
        }
        if input.diff_lock {
            motion.connect(difference(shafts[2], shafts[3]));
            if input.four_wheel_drive {
                motion.connect(difference(shafts[0], shafts[1]));
            }
        }
        // Work is measured across the complete kick. At rest on a slope
        // the contact cancels gravity without any displacement.
        let initial = motion.q;
        motion.gravity(self, h);
        for (i, w) in self.wheels.iter().enumerate() {
            if !free_guides[i] {
                let force = spring_force(w.travel);
                motion.impulse(&travel_row(i, w).map(|x| x * h * force));
            }
        }
        let mut contacts = super::contact::Contacts::build(self, &motion, &initial, ground, h);
        let forward = dot(self.velocity, rotate(self.orientation, Z));
        let mut guides: [Guide; 4] = std::array::from_fn(|i| {
            Guide::new(
                i,
                &self.wheels[i],
                &motion,
                h,
                contacts.supported(i),
                [brakes[i], release_speed(forward, self.wheels[i].sinkage)],
            )
        });
        let driven = if input.four_wheel_drive { 0 } else { 2 };
        let n = 4. - driven as f64;
        // An open differential applies equal torques and senses the mean
        // relative shaft speed. The carrier also receives engine drag.
        let carrier_row =
            std::array::from_fn(|i| shafts[driven..].iter().map(|s| s[i]).sum::<f64>() / n);
        let mut carrier = Constraint::new(&motion, carrier_row);
        let mut traction = [0, 2].map(|i| {
            let pulls = i >= driven && input.throttle != 0. && !input.brake;
            pulls
                .then(|| Traction::new([shafts[i], shafts[i + 1]], &motion, h))
                .flatten()
        });
        // What the last pass leaves over is a creep once the truck stands, and wheels
        // that lean on the walls of their ruts take many passes to agree: with 48 the
        // truck still pitched for half a minute.
        let slow = |v: f64| v.abs() < super::contact::REST;
        let stands =
            slow(norm(self.velocity)) && self.wheels.iter().all(|w| slow(w.omega * RADIUS));
        let passes = if stands && contacts.in_ruts() {
            192
        } else if contacts.bottoming(h, &motion) {
            48
        } else {
            12
        };
        for pass in 0..passes {
            contacts.solve(&mut motion, &mut guides, pass % 2 == 1, ground, h);
            for (g, impacted) in guides.iter_mut().zip(free_guides) {
                g.solve(&mut motion, !impacted);
            }
            if input.brake {
                for g in &mut guides {
                    let [lo, hi] = g.brake_range();
                    g.shaft.project(&mut motion, g.hold, 0., lo, hi);
                }
            } else {
                self.power.solve(&mut carrier, &mut motion, h);
                for axle in traction.iter_mut().flatten() {
                    axle.solve(&mut motion);
                }
            }
        }
        for (b, g) in brakes.iter_mut().zip(&guides) {
            *b = (*b - g.shaft.impulse.abs()).max(0.);
        }
        contacts.send(&motion, self, ground, h);
        motion.store(self);
        self.exchange_stock(ground, h);
        self.drift(0.5 * h, &mut brakes, free_guides);
    }
}
