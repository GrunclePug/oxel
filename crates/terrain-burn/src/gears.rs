//! From a crank to wheels: a converter that slips, a gearbox that shifts by
//! itself, and the axle. It lets an engine idle while the car stands, start it,
//! and be turned by it downhill.
use crate::piston::{Made, Make, Motor, Pedal, rpm};
use std::f64::consts::PI;
use terrain_systems::Air;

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
/// Share of the torque that comes through gears while the converter is locked,
/// measured at 0.915 to 0.963 above 150 N m.
const KEEPS: f64 = 0.94;
/// The same for an axle with bevel gears (from memory, 0.95 to 0.97).
const AXLE: f64 = 0.96;
/// The clutch that locks it: N m per rad/s of slip, and at most. A choice: about
/// 20 rev/min of slip at 200 N m.
const GRIP: [f64; 2] = [100., 600.];
/// Pedal from which it opens again, for the engine then turns faster and gives
/// more. People who tune this gearbox say that it does. The number is a choice.
const OPENS: f64 = 0.7;

/// The torques in N m that a converter takes from a crank and gives on, both
/// speeds in rad/s.
fn slips(crank: f64, out: f64) -> [f64; 2] {
    let (fast, slow) = (crank.max(out).max(0.), crank.min(out).max(0.));
    if fast <= 0. {
        return [0.; 2];
    }
    let x = slow / fast;
    let i = SLIPS[1..10].iter().take_while(|p| p[0] <= x).count();
    let (a, b) = (SLIPS[i], SLIPS[i + 1]);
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
#[derive(Clone, Debug, PartialEq)]
pub struct Gears {
    /// Turns of the converter's far side for one of the axle's shaft.
    pub ratios: Vec<f64>,
    pub reverse: f64,
    pub axle: f64,
    /// Of the transfer case in low range.
    pub low: f64,
    /// rad/s of the crank at which it shifts up, with a closed throttle and an
    /// open one. It shifts down at 0.48 times that. A choice.
    pub shifts: [f64; 2],
}
impl Gears {
    /// The pickup's: GM 6L80, ratios measured from second to sixth.
    pub fn six(limit: f64) -> Self {
        Self {
            ratios: vec![4.03, 2.365, 1.532, 1.152, 0.852, 0.667],
            reverse: 3.06,
            axle: 3.23,
            low: 2.72,
            shifts: [rpm(1700.), 0.95 * limit],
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

/// Torque on all driven wheels together at their mean speed: `torque` N m at `at`
/// rad/s, and `slope` more for each rad/s faster, never above 0. Settle a step
/// with the slope, or a stiff clutch swings.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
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
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drive {
    pub motor: Motor,
    /// rad/s
    pub crank: f64,
    /// 0 in neutral, -1 in reverse.
    pub gear: i32,
    /// The converter is bridged.
    pub locked: bool,
    /// Seconds since the last shift.
    since: f64,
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
            locked: false,
            since: 0.,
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
    /// In neutral nothing reaches the wheels, and an engine that is off and cold
    /// stays so.
    pub fn rests(&self) -> bool {
        self.gear == 0 && self.motor.rests(self.crank)
    }
    /// Turns of the crank's side for one of the wheels.
    pub fn ratio(&self, gears: &Gears, low: bool) -> f64 {
        let all = gears.axle * if low { gears.low } else { 1. };
        match self.gear {
            0 => 0.,
            g if g < 0 => -gears.reverse * all,
            g => gears.ratios[g as usize - 1] * all,
        }
    }
    /// One step with the driven wheels at a mean speed of `wheels` rad/s, forwards
    /// positive. `gas` is the pedal, 0 to 1. An engine that is `on` and stands is
    /// started. Returns what pulls at the wheels until the next step.
    #[expect(
        clippy::too_many_arguments,
        reason = "drivetrain and driver inputs for one step"
    )]
    pub fn step(
        &mut self,
        make: &Make,
        gears: &Gears,
        lever: Lever,
        gas: f64,
        on: bool,
        low: bool,
        air: Air,
        wheels: f64,
        dt: f64,
    ) -> Pull {
        // The wheels have moved on since, and the crank with them.
        self.crank = (self.crank + self.tied * (wheels - self.saw)).max(0.);
        (self.saw, self.tied) = (wheels, 0.);
        self.shift(gears, lever, gas, low, wheels, dt);
        let ratio = self.ratio(gears, low);
        let pedal = Pedal {
            gas,
            on,
            starter: on && !self.motor.fires && self.crank < make.starter[1],
        };
        self.made = self.motor.step(make, pedal, air, self.crank, dt);
        let out = wheels * ratio;
        // Where the wheels push, what the gears lose helps to hold.
        let kept = |torque: f64, share: f64| if torque > 0. { share } else { 1. / share };
        // What the crank gives and what comes out behind the gears.
        let locked = self.locked;
        let through = |crank: f64, out: f64| {
            let held = if locked {
                (GRIP[0] * (crank - out)).clamp(-GRIP[1], GRIP[1])
            } else {
                0.
            };
            let [takes, gives] = slips(crank, out);
            [takes + held, gives + held * kept(held, KEEPS)]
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
    fn shift(&mut self, gears: &Gears, lever: Lever, gas: f64, low: bool, wheels: f64, dt: f64) {
        self.since += dt;
        let was = self.gear;
        let up = gears.shifts[0] + (gears.shifts[1] - gears.shifts[0]) * gas.clamp(0., 1.);
        let turns = |gear: i32| wheels * Self { gear, ..*self }.ratio(gears, low);
        let last = gears.ratios.len() as i32;
        self.gear = match lever {
            Lever::Neutral => 0,
            Lever::Reverse => -1,
            // Out of neutral it takes the gear that fits at once.
            Lever::Drive if was < 1 => (1..last).find(|&g| turns(g) < up).unwrap_or(last),
            Lever::Drive if self.since < 0.5 => was,
            Lever::Drive if turns(was) > up => (was + 1).min(last),
            Lever::Drive if turns(was) < 0.48 * up => (was - 1).max(1),
            Lever::Drive => was,
        };
        if self.gear != was {
            self.since = 0.;
        }
        let out = wheels * self.ratio(gears, low);
        let eager = gas > OPENS;
        self.locked = self.gear > 1 && self.since > 0.4 && out > rpm(1000.) && !eager;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_converter_makes_no_work() {
        for i in 0..=100 {
            for k in 0..=100 {
                let (crank, out) = (3. * f64::from(i), 3. * f64::from(k));
                let [takes, gives] = slips(crank, out);
                assert!(takes * crank >= gives * out - 1e-9, "{crank} to {out}");
            }
        }
    }
    #[test]
    fn it_takes_hold_smoothly_through_equal_speeds() {
        let mut last = slips(200., 150.)[1];
        for i in 0..1000 {
            let now = slips(200., 150. + 0.1 * f64::from(i))[1];
            assert!((now - last).abs() < 1.5, "{last} to {now}");
            last = now;
        }
    }
}
