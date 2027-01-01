//! From a crank to wheels: a converter or a clutch that slips, a gearbox that shifts
//! by itself, and the axle. It lets an engine idle while the car stands, start it,
//! and be turned by it downhill.
use crate::burn::piston::{Made, Make, Motor, Pedal, rpm};
use oxel_systems::Air;
use std::f64::consts::PI;

/// Converter of a GM 6L80: K in rev/min per root of a N m, and torque out over
/// torque in, at each speed out over speed in (EPA, 2018). Below 0.55 nothing was
/// measured. There K stays and the torque follows the line of the first five
/// points. The loss of the gearbox is in it.
const SLIPS: [[f64; 3]; 11] = [
    [0., 139.7, 2.04],
    [0.55, 139.7, 1.341],
    [0.6, 141.5, 1.278],
    [0.65, 143.9, 1.21],
    [0.7, 148.7, 1.151],
    [0.75, 153.4, 1.101],
    [0.8, 161.7, 1.041],
    [0.85, 169.7, 0.987],
    [0.9, 184.9, 0.932],
    [0.95, 260., 0.816],
    [1., f64::INFINITY, 0.816],
];
/// The same for an axle with bevel gears (from memory, 0.95 to 0.97).
pub const AXLE: f64 = 0.96;

/// What slips between a crank and its gears while the car moves off.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub struct Coupling {
    /// Whether fluid couples the shafts, independent of the shift schedule.
    pub converter: bool,
    /// K in rev/min per root of a N m, and torque out over torque in, at each speed
    /// out over speed in, from 0 to 1.
    pub slips: Vec<[f64; 3]>,
    /// The clutch that locks it: N m per rad/s of slip, and at most.
    pub grip: [f64; 2],
    /// Share of the torque that comes through the gears while it is locked.
    pub keeps: f64,
    /// It locks from this gear on, once the far side turns this fast in rad/s.
    pub locks: (i32, f64),
    /// Pedal from which it opens again, for the engine then turns faster and gives
    /// more.
    pub opens: f64,
}
impl Coupling {
    /// The converter of a GM 6L80, of whose lock 0.915 to 0.963 were measured above
    /// 150 N m. Its clutch is a choice: about 20 rev/min of slip at 200 N m. People who
    /// tune this gearbox say that it opens under the pedal. The number is a choice.
    pub fn converter() -> Self {
        Self {
            converter: true,
            slips: SLIPS.to_vec(),
            grip: [100., 600.],
            keeps: 0.94,
            locks: (2, rpm(1000.)),
            opens: 0.7,
        }
    }
    /// Plates that somebody lets in with a feeling for it: they hold the crank at the
    /// speed at which it gives `torque` N m, `at` rad/s, until the wheels have caught
    /// up. From then on they bear up to twice as much.
    pub fn clutch(torque: f64, at: f64) -> Self {
        let k = at * 30. / PI / torque.sqrt();
        let row = |x: f64, more: f64| [x, k * more, 1.];
        Self {
            converter: false,
            // It lets go of an engine that turns as fast as its gears.
            slips: vec![
                row(0., 1.),
                row(0.8, 1.),
                row(0.9, 1.3),
                row(0.97, 2.5),
                [1., f64::INFINITY, 1.],
            ],
            grip: [0.1 * torque, 2. * torque],
            keeps: 0.97,
            locks: (1, 0.9 * at),
            opens: f64::INFINITY,
        }
    }
    /// The torques in N m that it takes from a crank and gives on, both speeds in
    /// rad/s.
    fn slips(&self, crank: f64, out: f64) -> [f64; 2] {
        slips(&self.slips, crank, out)
    }
}
fn slips(table: &[[f64; 3]], crank: f64, out: f64) -> [f64; 2] {
    let (fast, slow) = (crank.max(out).max(0.), crank.min(out).max(0.));
    if fast <= 0. {
        return [0.; 2];
    }
    let x = slow / fast;
    let inner = &table[1..table.len() - 1];
    let i = inner.iter().take_while(|p| p[0] <= x).count();
    let (a, b) = (table[i], table[i + 1]);
    let f = (x - a[0]) / (b[0] - a[0]);
    // K turned round, so that nothing is left at the same speed.
    let holds = |k: f64| (30. / PI / k).powi(2);
    let takes = (holds(a[1]) * (1. - f) + holds(b[1]) * f) * fast * fast;
    if crank >= out {
        [takes, takes * (a[2] + (b[2] - a[2]) * f)]
    } else {
        // Wheels that turn the crank. Nobody measured it: as a plain coupling.
        [-takes, -takes]
    }
}

/// A gearbox and an axle.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub struct Gears {
    /// Turns of the converter's far side for one of the axle's shaft.
    pub ratios: Vec<f64>,
    pub reverse: f64,
    pub axle: f64,
    /// Of the transfer case in low range.
    pub low: f64,
    /// rad/s of the crank at which it shifts up, with a closed throttle and an
    /// open one, and at which share of that it shifts down. A choice.
    pub shifts: [f64; 2],
    pub drops: f64,
    /// Seconds from one gear to the next. The clutches of an automatic hand the
    /// engine over from one to the other. Somebody who uses the clutch cuts it off.
    pub takes: f64,
    pub cuts: bool,
    pub coupling: Coupling,
}
impl Gears {
    /// Turns of the crank's side for one of the wheels, in this gear.
    pub fn ratio(&self, gear: i32, low: bool) -> f64 {
        let all = self.axle * if low { self.low } else { 1. };
        match gear {
            0 => 0.,
            g if g < 0 => -self.reverse * all,
            g => self.ratios[g as usize - 1] * all,
        }
    }
    /// The pickup's: GM 6L80, ratios measured from second to sixth.
    pub fn six(limit: f64) -> Self {
        Self {
            ratios: vec![4.03, 2.365, 1.532, 1.152, 0.852, 0.667],
            reverse: 3.06,
            axle: 3.23,
            low: 2.72,
            shifts: [rpm(1700.), 0.95 * limit],
            drops: 0.48,
            takes: 0.,
            cuts: false,
            coupling: Coupling::converter(),
        }
    }
}

/// Where the lever stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lever {
    #[default]
    Neutral,
    Drive,
    Reverse,
}

/// What a driver does with pedal and clutch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Feel {
    /// The throttle, 0 to 1, and where they would like to have it: by that the gears
    /// change, though a wheel that lifts or slips takes the gas away.
    pub gas: f64,
    pub asks: f64,
    /// N m on the wheels up to which they let the clutch bite. What the engine has beyond
    /// that slips.
    pub bears: f64,
    /// Wheel torque allowed to turn a slower crank, N m. This bound
    /// applies only to drag, even if the clutch changes direction
    /// during the implicit engine step.
    pub drags: f64,
    /// How fast the vehicle itself goes, in rad/s of its wheels. Somebody who feels their wheel
    /// spin stays in the gear.
    pub goes: f64,
    /// The driver lifts off while the clutch is open for a shift.
    pub lifts: bool,
    /// Their hands are busy holding on, and the gear stays where it is.
    pub keeps: bool,
}
/// Only a throttle: the driver gets what they ask for, and lets the clutch bite as it will.
impl From<f64> for Feel {
    fn from(gas: f64) -> Self {
        Self {
            gas,
            asks: gas,
            bears: f64::INFINITY,
            goes: f64::INFINITY,
            drags: f64::INFINITY,
            lifts: true,
            keeps: false,
        }
    }
}

/// Torque on all driven wheels together at their mean speed: `torque` N m at `at`
/// rad/s, and `slope` more for each rad/s faster, never above 0. Settle a step
/// with the slope, or a stiff clutch swings.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct Pull {
    pub torque: f64,
    pub slope: f64,
    pub at: f64,
}
impl Pull {
    pub fn torque(&self, speed: f64) -> f64 {
        self.torque + self.slope * (speed - self.at)
    }
}

/// An engine with its gearbox, as they stand.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Drive {
    pub motor: Motor,
    /// rad/s
    pub crank: f64,
    /// 0 in neutral, -1 in reverse.
    pub gear: i32,
    /// Failed engagements since this gearbox started. Compare successive readings.
    pub missed_shifts: u64,
    /// Crank minus requested input shaft speed at the last miss, rad/s.
    pub miss_speed: f64,
    /// Time the driver needs to try another gear, s.
    retry: f64,
    /// The converter is bridged.
    pub locked: bool,
    /// Seconds since the last shift, and the gear that was in before.
    since: f64,
    left: i32,
    /// Smooth lockup clutch engagement, 0 to 1.
    lock: f64,
    /// Mean speed of the wheels that the last step reckoned with, and how far the
    /// crank goes along with each rad/s that they have more.
    saw: f64,
    tied: f64,
    /// What the engine made in the last step.
    pub made: Made,
}
impl Drive {
    /// Cold and off.
    pub fn new(air: Air) -> Self {
        Self {
            motor: Motor::new(air),
            crank: 0.,
            gear: 0,
            missed_shifts: 0,
            miss_speed: 0.,
            retry: 0.,
            locked: false,
            since: 0.,
            left: 0,
            lock: 0.,
            saw: 0.,
            tied: 0.,
            made: Made::default(),
        }
    }
    /// Warm, at idle and in neutral.
    pub fn running(make: &Make, air: Air) -> Self {
        Self {
            motor: Motor::running(air),
            crank: make.idle,
            ..Self::new(air)
        }
    }
    /// Go on with another gearbox. One that has fewer gears stands in its last one.
    pub fn refit(&mut self, gears: &Gears) {
        self.gear = self.gear.min(gears.ratios.len() as i32);
        self.left = 0;
        self.retry = 0.;
    }
    /// In neutral nothing reaches the wheels, and an engine that is off and cold
    /// stays so.
    pub fn rests(&self) -> bool {
        self.gear == 0 && self.motor.rests(self.crank)
    }
    /// Turns of the crank's side for one of the wheels. In the middle of a shift it is
    /// on its way from one gear to the next.
    pub fn ratio(&self, gears: &Gears, low: bool) -> f64 {
        let now = gears.ratio(self.gear, low);
        if self.since >= gears.takes || self.gear < 1 || self.left < 1 {
            return now;
        }
        let was = gears.ratio(self.left, low);
        let t = self.since / gears.takes;
        was + (now - was) * t * t * (3. - 2. * t)
    }
    /// Whether the clutch is out for a shift.
    fn cut(&self, gears: &Gears) -> bool {
        gears.cuts && self.since < gears.takes && self.gear != 0 && self.left != 0
    }
    /// One step with the driven wheels at a mean speed of `wheels` rad/s, forwards
    /// positive. An engine that is `on` and stands is started. Returns what pulls at the
    /// wheels until the next step.
    #[expect(
        clippy::too_many_arguments,
        reason = "drivetrain and driver inputs for one step"
    )]
    pub fn step(
        &mut self,
        make: &Make,
        gears: &Gears,
        lever: Lever,
        feel: impl Into<Feel>,
        on: bool,
        low: bool,
        air: Air,
        wheels: f64,
        dt: f64,
    ) -> Pull {
        let feel = feel.into();
        // The wheels have moved on since, and the crank with them. The
        // linear response of a locked converter ends when the turbine
        // falls below its release speed, e.g. when spinning tyres bite.
        if gears.coupling.converter
            && self.lock > 0.
            && wheels * self.ratio(gears, low) <= gears.coupling.locks.1
        {
            self.lock = 0.;
        } else {
            self.crank = (self.crank + self.tied * (wheels - self.saw)).max(0.);
        }
        (self.saw, self.tied) = (wheels, 0.);
        let shifting = self.cut(gears);
        let was = self.gear;
        self.retry = (self.retry - dt).max(0.);
        let lever = if self.retry > 0. {
            Lever::Neutral
        } else {
            lever
        };
        self.shift(gears, lever, feel, low, wheels, dt);
        // The road can spin the wheels up while the clutch is open. If the
        // selected gear would now drive the engine past redline, abandon
        // the shift and let the unloaded crank respond to the pedal. A
        // converter shift, a fuel cut or neutral alone is never a miss.
        if shifting && !gears.coupling.converter && !self.cut(gears) && self.gear == was && was > 0
        {
            let shaft = wheels * gears.ratio(was, low);
            if shaft > make.limit {
                self.missed_shifts = self.missed_shifts.wrapping_add(1);
                self.miss_speed = self.crank - shaft;
                self.retry = gears.takes;
                self.shift(gears, Lever::Neutral, feel, low, wheels, 0.);
            }
        }
        let cut = self.cut(gears);
        let gas = if cut && feel.lifts { 0. } else { feel.gas };
        let ratio = if cut { 0. } else { self.ratio(gears, low) };
        let coupling = &gears.coupling;
        // It takes hold of an engine that is out, and turns it until that goes on by itself,
        // which a light one does late.
        let [strong, fast] = make.starter;
        let turns = self.motor.pedal.starter || (!self.motor.fires && self.crank < fast);
        let pedal = Pedal {
            gas,
            on,
            starter: on && strong > 0. && turns && !self.motor.carries(make, self.crank),
        };
        self.made = self.motor.step(make, pedal, air, self.crank, dt);
        let out = wheels * ratio;
        // Where the wheels push, what the gears lose helps to hold.
        let kept = |torque: f64, share: f64| if torque > 0. { share } else { 1. / share };
        // What the crank gives and what comes out behind the gears.
        let lock = self.lock;
        let reduction = ratio.abs().max(1e-3);
        let bears = feel.bears / reduction;
        // The axle loses power even on overrun. To bound the torque at
        // the wheel, the slower crank can take only the part that reaches it.
        let drags = (feel.drags * AXLE).min(feel.bears) / reduction;
        let through = |crank: f64, out: f64| {
            let held = if lock > 0. {
                lock * (coupling.grip[0] * (crank - out)).clamp(-coupling.grip[1], coupling.grip[1])
            } else {
                0.
            };
            let [takes, gives] = coupling.slips(crank, out);
            let all = [takes + held, gives + held * kept(held, coupling.keeps)];
            let limit = if all[1] < 0. { drags } else { bears };
            let share = (limit / all[1].abs().max(1e-9)).min(1.);
            all.map(|torque| torque * share)
        };
        let load = |crank: f64| {
            if ratio == 0. {
                0.
            } else {
                through(crank, out)[0]
            }
        };
        let crank = self.motor.turn(make, self.crank, load, dt);
        // Friction stops it, and does not turn it back.
        self.crank = if crank < 1e-3 { 0. } else { crank };
        if ratio == 0. {
            return Pull::default();
        }
        // Wheels that turn faster by the end of the step take the crank along, so
        // they feel its inertia and not only the clutch.
        const BY: f64 = 0.25;
        let here = through(self.crank, out);
        let by_crank = through(self.crank + BY, out).map(|v| v / BY);
        let by_out = through(self.crank, out + BY).map(|v| v / BY);
        let grows = |i: usize| (by_crank[i] - here[i] / BY, by_out[i] - here[i] / BY);
        let own = |by: f64| self.motor.torque(make, self.crank + by) / (2. * BY);
        let stiff = make.inertia / dt - own(BY) + own(-BY) + grows(0).0;
        let along = if self.crank > 0. {
            (-grows(0).1 / stiff.max(1e-9)).clamp(0., 1.)
        } else {
            0.
        };
        self.tied = along * ratio;
        let slope = (grows(1).1 + along * grows(1).0).min(0.);
        let axle = kept(here[1], AXLE);
        Pull {
            torque: here[1] * ratio * axle,
            slope: slope * ratio * ratio * axle,
            at: wheels,
        }
    }
    fn shift(&mut self, gears: &Gears, lever: Lever, feel: Feel, low: bool, wheels: f64, dt: f64) {
        let gas = feel.asks;
        self.since += dt.max(0.);
        let was = self.gear;
        // The low range is there to crawl: it keeps its gear, and so the engine brakes
        // downhill.
        let late = if low { 1. } else { gas.clamp(0., 1.) };
        let up = gears.shifts[0] + (gears.shifts[1] - gears.shifts[0]) * late;
        let turns = |gear: i32| wheels * gears.ratio(gear, low);
        let last = gears.ratios.len() as i32;
        self.gear = match lever {
            Lever::Neutral => 0,
            Lever::Reverse => -1,
            // Out of neutral it takes the gear that fits at once.
            Lever::Drive if was < 1 => (1..last).find(|&g| turns(g) < up).unwrap_or(last),
            Lever::Drive if feel.keeps => was,
            // If the turbine is already below lock speed under load,
            // choose a usable ratio now even during a previous upshift.
            Lever::Drive
                if was > 1
                    && gas > 0.
                    && gears.coupling.converter
                    && turns(was) < gears.coupling.locks.1 =>
            {
                (1..was).find(|&g| turns(g) < up).unwrap_or(was)
            }
            Lever::Drive if self.since < 0.5_f64.max(2. * gears.takes) => was,
            Lever::Drive if turns(was).min(feel.goes * gears.ratio(was, low)) > up => {
                (was + 1).min(last)
            }
            Lever::Drive if turns(was) < gears.drops * up => {
                if gas > gears.coupling.opens {
                    (1..was).find(|&g| turns(g) < up).unwrap_or(was)
                } else {
                    (was - 1).max(1)
                }
            }
            Lever::Drive => was,
        };
        if self.gear != was {
            (self.since, self.left) = (0., was);
        }
        let out = wheels * self.ratio(gears, low);
        let (from, fast) = gears.coupling.locks;
        let eager = gas > gears.coupling.opens;
        // Plates that lock before the gear is in would jerk.
        let settled = self.since
            > if gears.cuts {
                gears.takes
            } else {
                gears.takes.max(0.4)
            };
        self.locked = self.gear >= from && settled && out > fast && !eager;
        if self.gear < 1 || gears.cuts {
            self.lock = if self.locked && self.gear >= 1 {
                1.
            } else {
                0.
            };
        } else {
            let aim = if self.locked { 1. } else { 0. };
            let step = (dt / 1e-1).max(0.);
            self.lock += (aim - self.lock).clamp(-step, step);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clutch_can_limit_engine_drag_without_cutting_drive() {
        let make = Make::v6(&crate::burn::gas::Gas::nasa());
        let mut gears = Gears::six(make.limit);
        gears.coupling = Coupling::clutch(100., rpm(2400.));
        gears.cuts = true;
        let air = Air::default();
        let step = |shaft: f64, drags: f64| {
            let mut drive = Drive::running(&make, air);
            drive.gear = 1;
            drive.crank = rpm(2500.);
            let feel = Feel {
                drags,
                keeps: true,
                lifts: false,
                ..Feel::from(1.)
            };
            let wheels = shaft / gears.ratio(1, false);
            let pull = drive.step(
                &make,
                &gears,
                Lever::Drive,
                feel,
                true,
                false,
                air,
                wheels,
                1. / 240.,
            );
            (pull, drive.crank)
        };
        let driven = step(rpm(1600.), f64::INFINITY);
        assert!(driven.0.torque > 0.);
        assert_eq!(step(rpm(1600.), 0.), driven);
        let overrun = rpm(3200.);
        assert!(step(overrun, f64::INFINITY).0.torque < -100.);
        assert!((step(overrun, 40.).0.torque + 40.).abs() < 1e-9);
        assert_eq!(step(overrun, 0.).0.torque, 0.);
    }

    #[test]
    fn a_converter_makes_no_work() {
        for i in 0..=100 {
            for k in 0..=100 {
                let (crank, out) = (3. * f64::from(i), 3. * f64::from(k));
                let [takes, gives] = slips(&SLIPS, crank, out);
                assert!(takes * crank >= gives * out - 1e-9, "{crank} to {out}");
            }
        }
    }
    #[test]
    fn a_starter_turns_an_engine_that_is_out_and_leaves_one_that_runs_alone() {
        let make = Make::v6(&crate::burn::gas::Gas::nasa());
        let gears = Gears::six(make.limit);
        let air = Air::default();
        let step = |drive: &mut Drive, make: &Make| {
            drive.step(
                make,
                &gears,
                Lever::Neutral,
                0.,
                true,
                false,
                air,
                0.,
                1. / 60.,
            );
        };
        let mut drive = Drive::new(air);
        (0..180).for_each(|_| step(&mut drive, &make));
        assert!(drive.motor.fires && !drive.motor.pedal.starter);
        // Something holds it so low that it is about to stall.
        drive.crank = 1.05 * make.starter[1];
        step(&mut drive, &make);
        assert!(!drive.motor.pedal.starter);
        // Nothing turns without a starter.
        let none = Make {
            starter: [0., make.starter[1]],
            ..make
        };
        let mut drive = Drive::new(air);
        (0..180).for_each(|_| step(&mut drive, &none));
        assert_eq!(drive.crank, 0.);
    }
    #[test]
    fn it_takes_hold_smoothly_through_equal_speeds() {
        let mut last = slips(&SLIPS, 200., 150.)[1];
        for i in 0..1000 {
            let now = slips(&SLIPS, 200., 150. + 0.1 * f64::from(i))[1];
            assert!((now - last).abs() < 1.5, "{last} to {now}");
            last = now;
        }
    }

    #[test]
    fn lockup_avoids_torque_spikes() {
        let make = Make::v6(&crate::burn::gas::Gas::nasa());
        let gears = Gears::six(make.limit);
        let air = Air::default();
        let dt = 1. / 60.;
        let (mass, wheel) = (2200., 0.367);
        // Moderate-throttle lockup engagement must ramp without a sudden 2x jump.
        let mut drive = Drive::running(&make, air);
        let mut speed = 0.;
        let mut was_locked = false;
        let mut pre_lock: f64 = 0.;
        let mut lock_ticks = 0usize;
        let mut saw_lockup = false;
        for _ in 0..60 * 10 {
            let pull = drive.step(
                &make,
                &gears,
                Lever::Drive,
                0.4,
                true,
                false,
                air,
                speed / wheel,
                dt,
            );
            if drive.locked && !was_locked {
                lock_ticks = 20;
                saw_lockup = true;
            }
            if lock_ticks > 0 {
                assert!(
                    pull.torque < 2. * pre_lock.max(500.),
                    "lockup ramped from {pre_lock:.0} to {:.0} N m",
                    pull.torque
                );
                lock_ticks -= 1;
            } else if drive.gear > 1 {
                pre_lock = pull.torque;
            }
            was_locked = drive.locked;
            let soft = -pull.slope / (wheel * wheel) * dt / mass;
            let push = pull.torque / wheel / (1. + soft);
            let drag = 0.5 * 1.2 * 1.25 * speed * speed;
            speed += (push - drag) * dt / mass;
        }
        assert!(saw_lockup, "expected lockup engagement");
    }

    #[test]
    fn a_shift_that_would_overrev_misses_once_and_leaves_the_crank_free() {
        let make = Make::v6(&crate::burn::gas::Gas::nasa());
        let air = Air::default();
        for (manual, cuts, overspeed) in [
            (true, true, true),
            (true, true, false),
            (false, false, true),
            (false, true, true),
        ] {
            let mut gears = Gears::six(make.limit);
            gears.cuts = cuts;
            gears.takes = 0.125;
            if manual {
                gears.coupling = Coupling::clutch(400., rpm(1500.));
            }
            let mut drive = Drive::running(&make, air);
            let dt = 1. / 128.;
            let step = |d: &mut Drive, lever, speed| {
                d.step(&make, &gears, lever, 1., true, false, air, speed, dt)
            };
            // From first, ask for second on the upshift line. The driven
            // wheels then speed up as the truck comes down from a jump.
            drive.gear = 1;
            drive.since = 1.;
            let start = make.limit / gears.ratio(1, false);
            step(&mut drive, Lever::Drive, start);
            assert_eq!(drive.gear, 2);
            let shaft = if overspeed { 1.1 } else { 0.8 } * make.limit;
            let speed = shaft / gears.ratio(2, false);
            for _ in 0..15 {
                step(&mut drive, Lever::Drive, speed);
                assert_eq!(drive.missed_shifts, 0);
            }
            let crank = drive.crank;
            let pull = step(&mut drive, Lever::Drive, speed);
            if manual && overspeed {
                assert_eq!(drive.gear, 0);
                assert_eq!(pull.torque, 0.);
                assert!((drive.miss_speed - (crank - shaft)).abs() < 1e-8);
                for _ in 0..15 {
                    assert_eq!(step(&mut drive, Lever::Drive, speed).torque, 0.);
                    assert_eq!(drive.gear, 0);
                }
                assert!(drive.crank > crank);
                step(&mut drive, Lever::Drive, speed);
                assert!(drive.gear > 2);
            } else {
                assert_eq!(drive.gear, 2);
            }
            step(&mut drive, Lever::Neutral, speed);
            assert_eq!(drive.missed_shifts, u64::from(manual && overspeed));
        }
    }

    #[test]
    fn hard_throttle_kicks_down_multiple_gears() {
        let make = Make::v6(&crate::burn::gas::Gas::nasa());
        let gears = Gears::six(make.limit);
        let air = Air::default();
        let mut drive = Drive::running(&make, air);
        drive.gear = 6;
        drive.since = 1.;
        // 70 mph on 0.367 m wheels -> ~85 rad/s.
        let wheels = 70. * 0.447_04 / 0.367;
        drive.step(
            &make,
            &gears,
            Lever::Drive,
            1.,
            true,
            false,
            air,
            wheels,
            1. / 60.,
        );
        assert!(
            drive.gear <= 4,
            "expected multi-gear kickdown from 6th, got gear {}",
            drive.gear
        );
    }

    #[test]
    fn a_sudden_load_releases_the_converter_before_the_engine_stalls() {
        let make = Make::v6(&crate::burn::gas::Gas::nasa());
        let mut gears = Gears::six(make.limit);
        gears.takes = 0.3;
        let air = Air::default();
        for hz in [240, 288] {
            let dt = 1. / f64::from(hz);
            let mut drive = Drive::running(&make, air);
            for _ in 0..2 * hz {
                drive.step(&make, &gears, Lever::Drive, 0.3, true, false, air, 40., dt);
            }
            assert!(drive.locked && drive.gear > 1);
            // Spinning wheels find purchase. The driver still wants to
            // accelerate but traction control has just lifted the pedal.
            let limited = Feel {
                gas: 0.1,
                asks: 0.55,
                bears: f64::INFINITY,
                goes: f64::INFINITY,
                drags: f64::INFINITY,
                lifts: true,
                keeps: false,
            };
            for _ in 0..hz {
                drive.step(
                    &make,
                    &gears,
                    Lever::Drive,
                    limited,
                    true,
                    false,
                    air,
                    0.,
                    dt,
                );
                assert!(
                    drive.motor.fires && drive.crank > 0.5 * make.idle,
                    "{} rpm in gear {}",
                    drive.crank * 30. / PI,
                    drive.gear
                );
                assert_eq!(drive.gear, 1, "still lugging in a cruising gear");
            }
        }
    }

    #[test]
    fn reverse_while_rolling_opens_lockup_immediately() {
        let make = Make::v6(&crate::burn::gas::Gas::nasa());
        let gears = Gears::six(make.limit);
        let air = Air::default();
        let dt = 1. / 60.;
        let mut drive = Drive::running(&make, air);
        let wheels = 40.;
        // Cruise in a locked forward gear.
        for _ in 0..90 {
            drive.step(
                &make,
                &gears,
                Lever::Drive,
                0.3,
                true,
                false,
                air,
                wheels,
                dt,
            );
        }
        assert!(drive.gear > 1 && drive.locked && drive.lock > 0.9);
        let mut unlocked = drive;
        unlocked.locked = false;
        unlocked.lock = 0.;
        // Selecting Reverse while rolling forward must open lockup on the same tick.
        let first = drive.step(
            &make,
            &gears,
            Lever::Reverse,
            0.2,
            true,
            false,
            air,
            wheels,
            dt,
        );
        let plain = unlocked.step(
            &make,
            &gears,
            Lever::Reverse,
            0.2,
            true,
            false,
            air,
            wheels,
            dt,
        );
        assert_eq!(drive.gear, -1);
        assert_eq!(drive.lock, 0.);
        assert!(
            (first.torque - plain.torque).abs() < 1e-6,
            "locked reverse jolted: {:.1} vs {:.1} N m",
            first.torque,
            plain.torque
        );
        for _ in 0..10 {
            drive.step(
                &make,
                &gears,
                Lever::Reverse,
                0.2,
                true,
                false,
                air,
                wheels,
                dt,
            );
        }
        assert!(
            drive.crank > 0.9 * make.idle,
            "engine nearly stalled at {:.0} rpm",
            drive.crank * 30. / PI
        );
    }
}
