//! Drive, travel constraints and integration at a bounded mechanical substep.
use super::contact::Contacts;
use super::dynamics::*;
use super::power::Around;
use super::rider::Hands;
use super::sizes::*;
use super::*;
use crate::build::{Aids, Axle};
use std::array::from_fn;

/// Traction control. It brakes the faster wheel of a driven axle, and the
/// open differential then gives the other one the same torque.
struct Traction<const W: usize> {
    fast: Constraint<W>,
    slow: Row<W>,
    limit: f64,
}
impl<const W: usize> Traction<W> {
    /// None while the wheels of the axle turn at speeds a corner explains.
    fn new([a, b]: [Row<W>; 2], m: &Motion<W>, h: f64, aids: &Aids, brake: f64) -> Option<Self> {
        let [a, b] = [a, b].map(|row| Constraint::new(m, row));
        let [u, v] = [&a, &b].map(|c| c.speed(m));
        let (fast, slow) = if u.abs() > v.abs() {
            (a, b.row)
        } else {
            (b, a.row)
        };
        let beyond = (u - v).abs() - aids.corner;
        let torque = (aids.catches * beyond).clamp(0., aids.share * brake);
        (torque > 0.).then_some(Self {
            fast,
            slow,
            limit: h * torque,
        })
    }
    fn solve(&mut self, m: &mut Motion<W>) {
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
/// does not take over their spin. Below walking pace they lock.
pub(super) fn release_speed(aids: &Aids, forward: f64, w: &Wheel) -> f64 {
    if !aids.holds_free {
        return 0.;
    }
    let slip = aids.slip[0] + aids.slip[1] * (w.sinkage / aids.ploughs).clamp(0., 1.);
    let [walks, whole] = aids.walks;
    let t = ((forward.abs() - walks) / (whole - walks)).clamp(0., 1.);
    (1. - slip) * forward / w.mount.tyre.radius * t * t * (3. - 2. * t)
}
/// Mobile obstacle normal velocity and extra effective inverse mass seen at a wheel contact.
#[derive(Clone, Copy)]
pub(super) struct BodyNormal {
    pub(super) vn: f64,
    pub(super) drift: f64,
    pub(super) extra_k: f64,
}

pub(super) struct Guide<const W: usize> {
    pub(super) way: Vec3,
    damper: Constraint<W>,
    pub(super) shaft: Constraint<W>,
    pub(super) brake: f64,
    /// Shaft speed the brake holds, zero for a locked wheel.
    pub(super) hold: f64,
    start: f64,
    softness: f64,
    stop: Constraint<W>,
    lo: f64,
    hi: f64,
}
impl<const W: usize> Guide<W> {
    pub(super) fn rate(&self, m: &Motion<W>) -> f64 {
        self.stop.speed(m)
    }
    /// Project normal force, rim and suspension travel together. The stop
    /// and rim both accelerate the unsprung mass, so solving each on its
    /// own makes a hard landing converge at the hub/body mass ratio.
    pub(super) fn contact(
        &mut self,
        m: &mut Motion<W>,
        normal: &mut Constraint<W>,
        target: f64,
        softness: f64,
        body: BodyNormal,
        rim_limit: f64,
    ) {
        let a = normal.k + body.extra_k;
        let b = product(&normal.row, &self.stop.delta);
        let c = self.stop.k;
        let u = normal.speed(m) - normal.k * normal.impulse - b * self.stop.impulse;
        let v = self.stop.speed(m) - c * self.stop.impulse - b * normal.impulse;
        let impulse = |speed: f64, k: f64| {
            let rel = speed - body.vn;
            // A support can stop a moving obstacle before the end of the tick.
            // The rubber feels its speed. The rim must clear the distance
            // the surface actually sweeps, even if it ends the tick at rest.
            let closing = body.drift - speed;
            ((target - rel) / (k + softness))
                .max((rim_limit.min(closing.max(0.)) + closing) / k)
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
    pub(super) fn loose(i: usize, w: &Wheel, m: &Motion<W>) -> Self {
        let row = travel_row(i, w);
        Self {
            way: w.mount.way,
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
        m: &Motion<W>,
        h: f64,
        supported: bool,
        [brake, hold]: [f64; 2],
    ) -> Self {
        let shaft = Constraint::new(m, spin_row(i, w));
        // A wheel that turns against the travel has to stop first.
        let hold = if shaft.speed(m) * hold < 0. { 0. } else { hold };
        let spring = &w.mount.spring;
        Self {
            way: w.mount.way,
            damper: Constraint::new(m, travel_row(i, w)),
            shaft,
            brake,
            hold,
            start: w.travel_rate,
            softness: 2. / (h * spring.damps(w.travel_rate)),
            stop: Constraint::new(m, travel_row(i, w)),
            lo: if supported {
                (spring.shortest - w.travel).min(0.) / h
            } else if w.travel <= spring.shortest {
                0.
            } else {
                f64::NEG_INFINITY
            },
            hi: if supported {
                (spring.longest - w.travel).max(0.) / h
            } else if w.travel >= spring.longest {
                0.
            } else {
                f64::INFINITY
            },
        }
    }
    fn solve(&mut self, m: &mut Motion<W>, damp: bool) {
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

/// Pedal share and clutch capacity at the measured multiple of the
/// target slip speed. Both solvers use the same traction controller.
pub(super) fn traction(excess: f64, capacity: f64) -> [f64; 2] {
    if excess > 1. {
        let share = (2. - excess).max(0.);
        [share, capacity * share]
    } else {
        [1., f64::INFINITY]
    }
}

/// A tick divided by elapsed time exactly as in [`Vehicle::step`].
/// Finish each round of deliveries before preparing the next one.
#[must_use]
pub struct FullStep<'a> {
    vehicle: &'a mut Vehicle,
    build: Arc<Build>,
    controls: Controls,
    h: f64,
    total: usize,
    remaining: usize,
    driven: f64,
}

struct Kick<const W: usize> {
    /// Most wheel torque the clutch can take on overrun, N m.
    drag: f64,
    motion: Motion<W>,
    brakes: [f64; W],
    free_guides: [bool; W],
    input: Controls,
    h: f64,
}
struct Loads<const W: usize> {
    motion: Motion<W>,
    brakes: [f64; W],
    free_guides: [bool; W],
    contacts: Contacts<W>,
    h: f64,
}

/// Midpoint after turning and exchanging water, before contact search.
#[must_use]
pub struct Prepared<'a>(&'a mut Vehicle, Midpoint);

/// Solved wheel loads awaiting delivery to their original road.
#[must_use]
pub struct Solved<'a>(&'a mut Vehicle, Delivery);

// Keep all wheel sizes on the same work list without a heap allocation
// per vehicle per substep. The solver still uses rows sized for exactly W wheels.
macro_rules! stages {
    ($($name:ident: $n:literal),*) => {
        #[expect(clippy::large_enum_variant, reason = "keep midpoint dynamics inline on the serial path")]
        enum Midpoint { $($name(Kick<$n>)),* }
        #[expect(clippy::large_enum_variant, reason = "keep solved dynamics inline on the serial path")]
        enum Delivery { $($name(Loads<$n>)),* }

        impl FullStep<'_> {
            /// Run turns, water and rider exchanges serially. Return None
            /// after the last substep. Do not drop an unfinished midpoint.
            pub fn prepare(&mut self, road: &mut impl Road) -> Option<Prepared<'_>> {
                self.remaining = self.remaining.checked_sub(1)?;
                if let Some((_, solids)) = road.obstacles() {
                    let done = (self.total - self.remaining) as f64 - 0.5;
                    solids.advance((done / self.total as f64).clamp(0., 1.));
                }
                let mid = match self.vehicle.wheels.len() {
                    $($n => Midpoint::$name(self.vehicle.midpoint(
                        self.h, self.controls, &self.build, self.driven, road,
                    )),)*
                    _ => unreachable!("unsupported wheel count"),
                };
                Some(Prepared(self.vehicle, mid))
            }
        }
        impl<'a> Prepared<'a> {
            /// Only this phase can run concurrently on disjoint ground.
            /// The view must see the preceding water exchanges.
            pub fn solve(self, road: &impl Road) -> Solved<'a> {
                let delivery = match self.1 {
                    $(Midpoint::$name(kick) => Delivery::$name(self.0.solve(kick, road))),*
                };
                Solved(self.0, delivery)
            }
        }
        impl Solved<'_> {
            /// In stable vehicle order, write wheel loads, update contact
            /// memory and complete the second half of the drift.
            pub fn deliver(self, road: &mut impl Road) {
                match self.1 {
                    $(Delivery::$name(loads) => self.0.deliver(loads, road)),*
                }
            }
        }
    };
}
stages!(One:1, Two:2, Three:3, Four:4, Six:6, Eight:8);

impl Vehicle {
    pub fn step(&mut self, dt: f64, controls: Controls, ground: &mut impl Road) {
        self.step_at(Detail::Full, dt, controls, ground);
    }
    /// Advance by elapsed seconds. Unsupported standing conditions keep full detail.
    pub fn step_at(&mut self, detail: Detail, dt: f64, controls: Controls, ground: &mut impl Road) {
        if !dt.is_finite() || dt <= 0. {
            return;
        }
        let decision = self.prepare(detail, dt, controls, ground);
        self.finish(dt, decision, ground);
    }

    /// Far vehicles can read the same ground in parallel. A rejected step
    /// keeps its processed controls so a pedal tap is counted only once.
    pub(crate) fn prepare(
        &mut self,
        detail: Detail,
        dt: f64,
        mut controls: Controls,
        ground: &impl Road,
    ) -> Result<Reaction, Controls> {
        if !controls.steer.is_finite() {
            controls.steer = 0.;
        }
        if !controls.throttle.is_finite() {
            controls.throttle = 0.;
        }
        if self.build.rider.is_some() {
            // The rider always has the same controls, clutch and brake valves.
            // A second press changes neither the gearing nor the hand on the lever.
            controls.help = DrivingHelp::Some;
            self.seat_rider(controls.engine_off);
        } else {
            self.pedal.read(&mut controls, &self.build.aids, dt);
        }
        self.tyre = controls.tyre;
        let reaction = if detail == Detail::Far && self.can_simplify() {
            self.far(dt, controls, ground)
        } else {
            None
        };
        self.distant = reaction.is_some();
        reaction.ok_or(controls)
    }

    pub(crate) fn finish(
        &mut self,
        dt: f64,
        decision: Result<Reaction, Controls>,
        ground: &mut impl Road,
    ) {
        let controls = match decision {
            Ok(reaction) => return self.stamp(ground, dt, reaction),
            Err(controls) => controls,
        };
        if let Some(mut tick) = self.start_full(dt, controls, ground) {
            while let Some(mid) = tick.prepare(ground) {
                mid.solve(ground).deliver(ground);
            }
        }
    }

    /// Start one full-detail tick for a group of independent vehicles.
    /// Use the same local road frame throughout the tick. Only the vehicle
    /// stays borrowed. An invalid interval is ignored and a test carriage
    /// runs serially here. In either case there is no work left to return.
    pub fn begin_full(
        &mut self,
        dt: f64,
        controls: Controls,
        ground: &mut impl Road,
    ) -> Option<FullStep<'_>> {
        if !dt.is_finite() || dt <= 0. {
            return None;
        }
        let controls = self.prepare(Detail::Full, dt, controls, ground).err()?;
        self.start_full(dt, controls, ground)
    }

    fn start_full(
        &mut self,
        dt: f64,
        controls: Controls,
        ground: &mut impl Road,
    ) -> Option<FullStep<'_>> {
        ground.support(self);
        let steps = (dt / MAX_STEP).ceil() as usize;
        let h = dt / steps as f64;
        if self.carriage.is_some() {
            let mut sum = [0.; 2];
            for _ in 0..steps {
                let read = sized!(self, W => self.carry::<W>(h, ground));
                sum = [sum[0] + read[0], sum[1] + read[1]];
            }
            let c = self
                .carriage
                .as_mut()
                .expect("no step takes the carriage away");
            [c.pull, c.torque] = sum.map(|v| v / dt);
            return None;
        }
        for w in &mut self.wheels {
            let way = &w.mount.spring;
            w.travel = w.travel.clamp(way.shortest, way.longest);
        }
        geometry::set_down(self, ground);
        self.sync_wheels();
        self.gravity = ground.gravity();
        sized!(self, W => {
            let mut m = Motion::<W>::from_body(self);
            m.stop_limits(self, self.travels());
            m.store(self);
        });
        let driven = self
            .build
            .axles
            .iter()
            .filter(|a| a.pulls(controls.four_wheel_drive))
            .flat_map(Axle::all)
            .count()
            .max(1) as f64;
        Some(FullStep {
            driven,
            build: self.build.clone(),
            vehicle: self,
            controls,
            h,
            total: steps,
            remaining: steps,
        })
    }

    fn midpoint<const W: usize>(
        &mut self,
        h: f64,
        controls: Controls,
        build: &Build,
        count: f64,
        ground: &mut impl Road,
    ) -> Kick<W> {
        let pulled = |a: &&Axle| a.pulls(controls.four_wheel_drive);
        let driven = || build.axles.iter().filter(pulled).flat_map(Axle::all);
        self.swing_stand(h);
        let mut hands = self.drives(controls);
        let riding = match &build.rider {
            Some(rider) => self.takes_bars(rider, &mut hands, h).then_some(rider),
            None => {
                hands = self.loose_help(hands, driven()).0;
                None
            }
        };
        let pressed = f64::from(u8::from(hands.controls.brake));
        if build.rider.is_some() {
            self.braking = pressed;
        } else {
            let bites = h / build.aids.bites.max(h);
            self.braking += (pressed - self.braking).clamp(-bites, bites);
        }
        self.pressed = hands.controls.brake || hands.controls.handbrake;
        let mean = driven().map(|i| self.wheels[i].omega).sum::<f64>() / count;
        let around = Around {
            air: self.air,
            intake_flow: self.intake_flow(ground),
            walking_back: build.rider.is_some() && hands.controls.throttle < 0.,
            eases: hands.eases,
            bears: hands.bears,
            wheels: mean,
            dries: build.aids.dries,
            idle_release: build.aids.idle_release,
            unhurried: controls.help.shifts(controls.keys, &build.aids),
            rider_roll: build.rider.as_ref().map(|r| self.rolls(r)),
            keeps: build
                .rider
                .as_ref()
                .is_some_and(|r| self.shaken(r, hands.controls.steer)),
        };
        self.power.step(hands.controls, around, h);
        if let Some(rider) = riding {
            hands = self.rides(rider, hands, ground, h);
        }
        self.substep::<W>(h, hands, build, ground)
    }
    /// Steering and throttle on loose ground, and whether to keep controlling
    /// shaft speed between ground readings in the distant solver.
    pub(super) fn loose_help(
        &self,
        mut hands: Hands,
        driven: impl Iterator<Item = usize>,
    ) -> (Hands, bool) {
        let aids = self.build.aids;
        let input = hands.controls;
        if !input.help.traction(&aids) || !aids.limits_spin || input.throttle == 0. {
            return (hands, false);
        }
        // The reduction lets the lugs spin clear without losing steering
        // help. Asking for low at speed or in a car without it does not count.
        let cut = !(input.low_gear && self.power.is_low() && self.build.gears.low > 1.);
        if !cut && aids.corrects == 0. {
            return (hands, false);
        }
        // Braking the faster half-shaft cannot catch two wheels spinning together.
        // Judge excess tread speed at each loaded patch, allowing for cornering.
        let direction = hands.controls.throttle.signum();
        let mut load = 0.;
        let mut excess = 0.;
        let mut torque = 0.;
        for i in driven {
            let w = &self.wheels[i];
            if !w.grounded || w.material == 0 {
                continue;
            }
            let radius = w.mount.tyre.radius - w.deflection;
            let road = w.patch_speed.hub;
            let slip = direction * w.patch_speed.slip;
            let target = aids.launch.max(road.abs() * aids.overspeed);
            excess += w.normal_load * (slip / target).max(0.);
            load += w.normal_load;
            torque += w.normal_load * radius;
        }
        if hands.controls.help == DrivingHelp::Full && load > 0. && direction > 0. {
            // As the tail breaks away, steer back into the slide. Fade out when the
            // driver is already asking for lock or when the vehicle is barely rolling.
            let ahead = dot(self.velocity, self.forward());
            let slide = dot(self.velocity, rotate(self.orientation, X));
            let straight = (1. - hands.controls.steer.abs()).max(0.);
            let lock = self.build.steering.lock;
            let turn = slide.atan2(ahead.max(aids.slide_speed));
            hands.angle = (hands.angle + straight * aids.corrects * turn).clamp(-lock, lock);
        }
        if cut && excess > load {
            [hands.eases, hands.bears] = traction(excess / load, torque);
        }
        (hands, cut)
    }
    /// Water through the submerged part of the air duct, m³/s. A splash
    /// over a wheel or the tailpipe alone cannot reach this point.
    fn intake_flow(&self, ground: &impl Road) -> f64 {
        let intake = rotate(self.orientation, self.build.body.intake);
        let [x, y, z] = add(self.position, intake);
        let s = ground.sample(x, z);
        if s.water_depth <= 0. {
            return 0.;
        }
        let head = s.height + s.water_depth + ground.wave(x, z).height - y;
        if head <= 0. {
            return 0.;
        }
        // Torricelli at the centre of the wetted opening. Estimate a
        // 70 × 60 mm duct with a sharp-edged entrance (Cd ≈ 0.62).
        let height = head.min(0.06);
        0.62 * 0.07 * height * (2. * self.gravity * (head - 0.5 * height)).sqrt()
    }
    /// What somebody at the wheel does with what is asked of them.
    pub(super) fn drives(&self, mut controls: Controls) -> Hands {
        let ahead = dot(self.velocity, self.forward());
        // Nobody throws a gearbox into reverse on the move. In the air there is no move.
        let rolls = self.wheels.iter().any(|w| w.grounded);
        let against = controls.throttle * ahead < 0.;
        let back = rolls && against && ahead.abs() > self.build.aids.turns_back;
        let rides = self.build.rider.is_some();
        if back && rides && controls.throttle < 0. {
            // Who balances takes both brakes.
            (controls.throttle, controls.brake) = (0., true);
        } else if back && controls.throttle < 0. {
            // The pedal for the way back holds the rear axle until it nearly stands.
            (controls.throttle, controls.handbrake) = (0., true);
        } else if back && !rides {
            // The brakes help an engine that pulls against the roll.
            controls.brake = true;
        }
        // The way that the front of it goes.
        let arm = rotate(self.orientation, [0., 0., self.build.mounts[0].at[2]]);
        let goes = add(self.velocity, cross(self.angular_velocity, arm));
        let aside = dot(goes, rotate(self.orientation, X));
        let way = if ahead > 0. { aside.atan2(ahead) } else { 0. };
        let speed = ahead.max(0.);
        Hands {
            controls,
            angle: if controls.help == DrivingHelp::Full {
                self.build.steering.asks(controls.steer, way, speed)
            } else {
                self.build.steering.lock * controls.steer.clamp(-1., 1.)
            },
            brakes: 1.,
            eases: 1.,
            bears: f64::INFINITY,
            posture: [0.; 3],
            leg: Default::default(),
        }
    }
    /// Whether nothing holds a wheel up, neither the ground nor a body that lies on it. The
    /// weight of wheels on a body that lies upside down has to reach the ground in the same
    /// step, or it sinks in.
    pub(super) fn hangs(&self, i: usize) -> bool {
        !(self.wheels[i].grounded || self.chassis_grounded)
    }
    fn substep<const W: usize>(
        &mut self,
        h: f64,
        hands: Hands,
        build: &Build,
        ground: &mut impl Road,
    ) -> Kick<W> {
        let input = hands.controls;
        // Drift-kick-drift. All reactions act on the common midpoint
        // geometry, so a resting support has zero translational drift.
        // In air the loads evolve continuously through each travel
        // stop. Under support put both spring and damper at the same
        // time as the normal impulse, keeping static equilibrium exact.
        let bites = self.braking * hands.brakes * h;
        let mut brakes: [f64; W] = from_fn(|i| {
            let w = &self.wheels[i];
            let rolls = w.mount.tyre.loss * w.normal_load * w.mount.tyre.radius;
            (w.mount.brake * bites).max((w.mount.drags - rolls) * h)
        });
        if input.handbrake {
            let [_, rear] = build.end_axles();
            for i in rear.all() {
                brakes[i] = self.wheels[i].mount.brake * h;
            }
        }
        let free_guides: [bool; W] = from_fn(|i| self.hangs(i));
        self.drift(0.5 * h, &mut brakes, free_guides);
        let mut motion = self.steer(hands, h);
        if hands.leg.pedal > 0. {
            brakes[1] = brakes[1].max(self.rear_pedal(hands.leg.pedal) * h);
        }
        ground.turns(self, h);
        super::water::exchange(self, &mut motion, ground, h);
        super::drag::exchange(self, &mut motion, h);
        if let Some(rider) = &build.rider
            && !input.engine_off
        {
            let gas = if input.brake { 0. } else { input.throttle };
            self.stands_by(rider, &mut motion, gas.clamp(-1., 1.), hands.leg, ground, h);
        }
        Kick {
            drag: if build.rider.is_some() {
                hands.bears
            } else {
                f64::INFINITY
            },
            motion,
            brakes,
            free_guides,
            input,
            h,
        }
    }

    fn solve<const W: usize>(&mut self, kick: Kick<W>, ground: &impl Road) -> Loads<W> {
        let Kick {
            drag,
            mut motion,
            mut brakes,
            free_guides,
            input,
            h,
        } = kick;
        let build = &self.build;
        let shafts: [Row<W>; W] = from_fn(|i| spin_row(i, &self.wheels[i]));
        let pulls = |a: &&Axle| a.pulls(input.four_wheel_drive);
        // A transfer case without a differential gives all driven axles one speed.
        let mut pulling = build.axles.iter().filter(pulls);
        if let Some(first) = pulling.next() {
            for other in pulling {
                motion.connect(apart(&shafts, first, other));
            }
        }
        if input.diff_lock {
            for axle in build.axles.iter().rev().filter(pulls) {
                if let [a, b] = &shafts[axle.all()] {
                    motion.connect(a.plus(-1., b));
                }
            }
        }
        // Work is measured across the complete kick. At rest on a slope
        // the contact cancels gravity without any displacement.
        let initial = motion.q;
        motion.gravity(self, h);
        for (i, (w, force)) in self.wheels.iter().zip(self.pushes::<W>()).enumerate() {
            if !free_guides[i] {
                motion.impulse(&travel_row(i, w).map(|x| x * h * force));
            }
        }
        let mut contacts = Contacts::build(self, &motion, &initial, ground, h);
        contacts.recall(&mut motion, self, h);
        let forward = dot(self.velocity, rotate(self.orientation, Z));
        let mut guides: [Guide<W>; W] = from_fn(|i| {
            let w = &self.wheels[i];
            // The valve only lets go of a brake that somebody holds.
            let hold = if self.braking > 0. && input.help.abs(&build.aids) {
                release_speed(&build.aids, forward, w)
            } else {
                0.
            };
            let holds = contacts.supported(i) || !free_guides[i];
            Guide::new(i, w, &motion, h, holds, [brakes[i], hold])
        });
        // An open differential applies equal torques and senses the mean
        // relative shaft speed. The carrier also receives engine drag.
        let mut carrier_row = Row::ZERO;
        let mut n = 0.;
        for i in build.axles.iter().filter(pulls).flat_map(Axle::all) {
            carrier_row.take(1., &shafts[i]);
            n += 1.;
        }
        let mut carrier = (n > 0.).then(|| Constraint::new(&motion, carrier_row.map(|x| x / n)));
        let mut traction: [Option<Traction<W>>; W] = from_fn(|k| {
            let axle = build.axles.get(k).filter(pulls)?;
            if !input.help.traction(&build.aids) || input.throttle == 0. || input.brake {
                return None;
            }
            let [a, b] = &shafts[axle.all()] else {
                return None;
            };
            let brake = self.wheels[axle.first].mount.brake;
            Traction::new([*a, *b], &motion, h, &build.aids, brake)
        });
        // What the last pass leaves over is a creep once the truck stands, and wheels
        // that lean on the walls of their ruts take many passes to agree: with 48 the
        // truck still pitched for half a minute.
        let slow = |v: f64| v.abs() < super::contact::REST;
        let rolls = |w: &Wheel| slow(w.omega * w.mount.tyre.radius);
        let stands = slow(norm(self.velocity)) && self.wheels.iter().all(rolls);
        // So do the places of a body that lies on the ground, with wheels that lean on it.
        let lies = self.chassis_grounded && slow(norm(self.velocity));
        let passes = if lies || stands && contacts.in_ruts() {
            192
        } else if contacts.bottoming(h, &motion) {
            48
        } else {
            12
        };
        // Either lever or the rear pedal can leave torque on a shaft
        // even when the contact lets go during this step.
        let braking = brakes.iter().any(|&limit| limit > 0.);
        for pass in 0..passes {
            let before = motion.q;
            contacts.solve(&mut motion, &mut guides, pass % 2 == 1, ground, h);
            for (g, impacted) in guides.iter_mut().zip(free_guides) {
                g.solve(&mut motion, !impacted);
            }
            if braking {
                for g in &mut guides {
                    let [lo, hi] = g.brake_range();
                    g.shaft.project(&mut motion, g.hold, 0., lo, hi);
                }
            }
            if let Some(carrier) = &mut carrier {
                self.power.solve(carrier, &mut motion, h, drag);
            }
            for axle in traction.iter_mut().flatten() {
                axle.solve(&mut motion);
            }
            // Nothing moves any more. What is left over is far below a creep that anybody
            // could see.
            let left = before.iter().zip(motion.q.iter());
            if pass >= 11 && left.into_iter().all(|(a, b)| (a - b).abs() < 1e-9) {
                break;
            }
        }
        for (b, g) in brakes.iter_mut().zip(&guides) {
            *b = (*b - g.shaft.impulse.abs()).max(0.);
        }
        Loads {
            motion,
            contacts,
            brakes,
            free_guides,
            h,
        }
    }

    fn deliver<const W: usize>(&mut self, loads: Loads<W>, ground: &mut impl Road) {
        let Loads {
            motion,
            mut contacts,
            mut brakes,
            free_guides,
            h,
        } = loads;
        contacts.send(&motion, self, ground, h);
        motion.store(self);
        self.drift(0.5 * h, &mut brakes, free_guides);
    }
    /// Turn the wheels towards an angle of the steering, and say how all of it moves
    /// then.
    fn steer<const W: usize>(&mut self, hands: Hands, h: f64) -> Motion<W> {
        let angle = hands.angle;
        let build = self.build.clone();
        let wanted = |w: &Wheel| build.steering.turns(angle, &build.mounts[0], &w.mount);
        if self.stance.is_none() && self.wheels.iter().all(|w| w.steer == wanted(w)) {
            return Motion::from_body(self);
        }
        // The canonical spin includes orbital momentum of carried mass.
        // Steer in the assembly's own translational frame, as in drift.
        let (p, l) = self.momenta();
        let vcm = scale(p, 1. / self.mass());
        let joint = self.joint_speeds(vcm);
        let old_com = self.com_offset();
        self.move_rider(hands.posture, h);
        let most = build.steering.rate * h;
        let old = self.wheels[0].steer;
        for w in &mut self.wheels {
            w.steer += (wanted(w) - w.steer).clamp(-most, most);
        }
        if let Some(s) = self.stance.as_deref_mut() {
            // The rate changes only between measuring and transporting
            // momentum, so the frame takes the opposite reaction.
            s.fork = (self.wheels[0].steer - old) / h;
        }
        self.position = add(self.position, sub(old_com, self.com_offset()));
        let moved = Motion::transport(self, vcm, l, joint);
        moved.store(self);
        self.bear_rider();
        moved
    }
}
/// How much faster the carrier of one axle turns than that of another.
fn apart<const W: usize>(shafts: &[Row<W>; W], one: &Axle, other: &Axle) -> Row<W> {
    let mut row = Row::ZERO;
    for shaft in &shafts[one.all()] {
        row.take(1., shaft);
    }
    let share = one.wheels as f64 / other.wheels as f64;
    for shaft in &shafts[other.all()] {
        row.take(-share, shaft);
    }
    row.map(|x| x / one.wheels as f64)
}

#[test]
fn turning_a_motionless_wheel_in_air_moves_the_frame_the_other_way() {
    let mut v = Vehicle::new(crate::fleet::motorcycle());
    let (p, l) = v.momenta();
    let mut hands = v.drives(Controls::default());
    hands.angle = 0.1;
    v.steer::<2>(hands, 1. / 240.);
    assert!(v.wheels[0].steer > 0.);
    assert!(dot(v.angular_velocity, v.wheels[0].mount.kingpin) < 0.);
    let (next_p, next_l) = v.momenta();
    assert!(norm(sub(next_p, p)) < 1e-9);
    assert!(norm(sub(next_l, l)) < 1e-9);
}

/// A turn of the fork sweeps the hub even when the frame stands.
/// Stopping the whole machine must stop the fork as well.
#[test]
fn a_stopped_fork_keeps_no_momentum() {
    let mut v = Vehicle::new(crate::fleet::motorcycle());
    v.stance.as_mut().unwrap().fork = 1.;
    v.sync_wheels();
    let w = &v.wheels[0];
    let expected = cross(w.mount.kingpin, sub(w.local_position(), w.mount.pivot));
    assert!(norm(expected) > 0.);
    assert!(norm(sub(expected, w.velocity)) < 1e-12);
    v.halt();
    assert_eq!(v.momenta(), ([0.; 3], [0.; 3]));
}

#[test]
fn the_moving_fork_carries_the_mud_on_the_tread() {
    let mut v = Vehicle::new(crate::fleet::motorcycle());
    v.wears(
        0,
        CoatLoad {
            kg: 1.,
            first: [0., 0.3, 0.],
            second: [0., 0.09, 0., 0., 0., 0.],
        },
        0.3,
    );
    v.velocity = [0.1, -0.1, 1.];
    v.angular_velocity = [0.2, 0.1, -0.1];
    v.wheels[0].omega = 4.;
    v.sync_wheels();
    let mut hands = v.drives(Controls::default());
    for angle in [0.1, -0.1, 0.] {
        let (p, l) = v.momenta();
        let com = scale(p, 1. / v.mass());
        let joints = v.joint_speeds::<2>(com);
        hands.angle = angle;
        v.steer::<2>(hands, 1. / 240.);
        let (after_p, after_l) = v.momenta();
        assert!(norm(sub(after_p, p)) < 1e-9);
        assert!(norm(sub(after_l, l)) < 1e-9);
        let after = v.joint_speeds::<2>(com);
        for (a, b) in joints
            .into_iter()
            .flatten()
            .zip(after.into_iter().flatten())
        {
            assert!((a - b).abs() < 1e-9);
        }
    }
}
