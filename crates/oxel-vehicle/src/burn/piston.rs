//! Fuel burnt in cylinders: torque, exhaust and heat of a petrol engine, from
//! the same gas as a rocket's.
//!
//! A piston pumps in air, whose pressure the throttle sets. Each kg of air burns
//! its share of fuel. A perfect cycle tells how much of that heat becomes work, a
//! fixed share of it is kept, friction and pumping take their part, and what is
//! left turns the crank. So power falls in thin air by itself, a closed throttle
//! brakes, and an engine that turns too slowly to compress its next breath dies.
//!
//! [`Motor::torque`] tells what it gives at any speed until the next step, for a
//! solver of whatever it turns. [`Motor::step`] then moves air and heat on.
use crate::burn::gas::{AIR, Gas, Hold, PETROL, R, mix};
use oxel_systems::Air;
use std::f64::consts::PI;

/// J/kg of petrol.
pub const HEAT: f64 = 42.9e6;
/// kg of air that one kg of petrol can burn.
pub const FULL: f64 = 14.6;
/// Range of the mixtures in a [`Cycle`]: air over the air that the fuel can burn.
const RICHEST: f64 = 0.6;
const LEANEST: f64 = 1.6;
const N: usize = 21;

/// Specific gas constant of dry air, J/(kg K), and reference temperature, K.
const AIR_R: f64 = 287.;
const ROOM: f64 = 298.15;

/// What a perfect cycle makes of the fuel, for one compression ratio.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct Cycle {
    pub ratio: f64,
    /// Share of the heat of the fuel that becomes work.
    work: [f64; N],
    /// J per kg of charge left in the exhaust, above 298 K, and what warms it.
    left: [f64; N],
    cp: [f64; N],
}
impl Cycle {
    pub fn new(gas: &Gas, ratio: f64) -> Self {
        let mut c = Self {
            ratio,
            work: [0.; N],
            left: [0.; N],
            cp: [0.; N],
        };
        for i in 0..N {
            let air = RICHEST + (LEANEST - RICHEST) * i as f64 / (N - 1) as f64;
            let m = mix(&[(PETROL, 1.), (AIR, air * FULL)]);
            // Fresh charge: compressed without heat, then burnt in no time.
            let (r, t1, p1) = (R / 29.6, 330., 0.9e5);
            let cv = r / SQUEEZE;
            let u1 = m.enthalpy - r * ROOM + cv * (t1 - ROOM);
            let u2 = u1 + cv * t1 * (ratio.powf(SQUEEZE) - 1.);
            let v1 = r * t1 / p1;
            let burnt = gas.solve(&m, Hold::Uv(ratio / v1, u2), None);
            // Expands in equilibrium back to the first volume.
            let mut p = burnt.p / ratio.powf(1.22);
            let mut end = gas.solve(&m, Hold::Sp(p, burnt.s), Some(&burnt));
            for _ in 0..20 {
                p *= (1. / v1 / end.density()).powf(1.2);
                end = gas.solve(&m, Hold::Sp(p, burnt.s), Some(&end));
            }
            c.work[i] = (u1 - end.u()) * (1. + air * FULL) / HEAT;
            let cold = gas.frozen(&end, ROOM, 1e5);
            c.left[i] = end.u() + p1 * v1 - cold.h;
            c.cp[i] = (gas.frozen(&end, 1100., 1e5).h - cold.h) / (1100. - ROOM);
        }
        c
    }
    fn read(of: &[f64; N], air: f64) -> f64 {
        let x = ((air - RICHEST) / (LEANEST - RICHEST)).clamp(0., 1.) * (N - 1) as f64;
        let i = (x as usize).min(N - 2);
        of[i] + (of[i + 1] - of[i]) * (x - i as f64)
    }
}
/// Fresh charge grows warmer by its volume to this power as it is squeezed.
const SQUEEZE: f64 = 0.35;

/// How much of the perfect work is left, and what walls take of it at 100 kg/s of
/// charge for each m³ of cylinder. A slow engine loses more of it, as in
/// [`WALLS`]. Then friction in Pa over the swept volume, at rest and per 1000
/// rev/min. Fitted to the 4.3 L engine, which burns and is turned from outside.
const KEPT: [f64; 2] = [0.98316, 0.09221];
const RUB: [f64; 2] = [0.02566e5, 0.22177e5];
/// Air drawn in, over what the cylinders hold at the pressure of the manifold:
/// at rest and per 1000 rev/min. Fitted to the same engine at full load.
const FILL: [f64; 2] = [0.84204, 0.05246];
/// Beyond the tests, above 3500 rev/min, the valves let less and less through:
/// share lost per square of 1000 rev/min. Fitted to the rated power of the 4.3 L
/// engine and of a 5.3 L one of the same make.
const CHOKES: [f64; 2] = [0.0215, 3.5];
/// The smallest volume over the swept one. Gas of the stroke before stays there
/// at the pressure of the exhaust.
const STAYS: f64 = 0.0816;
/// Share of the heat of the fuel that goes to the walls at 100 kg/s of charge for
/// each m³ of cylinder, and how it falls with that flow. Fitted to the 2.5 L engine.
const WALLS: [f64; 2] = [0.17796, 0.31950];
/// Cold oil rubs more: viscosity to this power (Shayler and others 1997, from
/// memory).
const OIL: f64 = 0.24;
/// K at which the thermostat opens.
const WARM: f64 = 363.;

/// [`Make::rich`] of an outboard: fitted to what a Yamaha F115 burns at 6000 rev/min
/// with the throttle open, the only point there. It counts near that speed.
const RICH: f64 = 0.78;

/// One make of engine.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct Make {
    pub cycle: Cycle,
    /// m³ swept, and how many cylinders share it.
    pub size: f64,
    pub cylinders: f64,
    /// m³ between throttle and valves.
    pub manifold: f64,
    /// m² of a hole that lets as much air in as the open throttle with filter and
    /// ducts. The 2.5 L engine loses 2.4 kPa there at 4000 rev/min.
    pub throttle: f64,
    /// Share of the air that its valves hold back per square of 1000 rev/min above
    /// the second number, in 1000 rev/min. Large valves let an engine rev higher.
    pub chokes: [f64; 2],
    /// kg m² of crank and flywheel.
    pub inertia: f64,
    /// rad/s that the controller holds without a load, and that it never passes.
    pub idle: f64,
    pub limit: f64,
    /// Air over what its fuel could burn with the throttle wide open.
    pub rich: f64,
    /// N m of the starter as it grips, and rad/s at which it gives no more.
    pub starter: [f64; 2],
    /// J/K of metal and water, and W/K of the cooler once the thermostat is open.
    pub block: f64,
    pub cooler: f64,
}
/// rad/s of a speed in rev/min.
pub const fn rpm(n: f64) -> f64 {
    n * PI / 30.
}
impl Make {
    /// A petrol engine. What the arguments leave open grows with its size from
    /// the tested 4.3 L engine.
    pub fn petrol(gas: &Gas, size: f64, cylinders: f64, ratio: f64, limit: f64) -> Self {
        let share = size / 4.3e-3;
        Self {
            cycle: Cycle::new(gas, ratio),
            size,
            cylinders,
            manifold: 1.4 * size,
            throttle: 2e-3 * share,
            chokes: CHOKES,
            inertia: 0.25 * share,
            idle: rpm(600.),
            limit,
            rich: 0.88,
            starter: [160. * share, 42.],
            block: 130e3 * share,
            cooler: 2.2e3 * share,
        }
    }
    /// The pickup's: 4.3 L, 6 cylinders, 11:1, 5800 rev/min (GM LV3).
    pub fn v6(gas: &Gas) -> Self {
        Self::petrol(gas, 4.3e-3, 6., 11., rpm(5800.))
    }
    /// An outboard's. It idles faster, and the sea cools it. With the throttle open it
    /// gets more fuel than a car's: fitted to what a Yamaha F115 burns at 6000 rev/min.
    pub fn marine(gas: &Gas, size: f64, cylinders: f64, ratio: f64, limit: f64) -> Self {
        Self {
            idle: rpm(700.),
            cooler: 10e3,
            rich: RICH,
            ..Self::petrol(gas, size, cylinders, ratio, limit)
        }
    }
    /// An outboard of 115 hp: 1.8 L, 4 cylinders, 10:1, 6300 rev/min (Yamaha F115).
    pub fn outboard(gas: &Gas) -> Self {
        Self::marine(gas, 1.832e-3, 4., 10., rpm(6300.))
    }
    /// The same engine with ducts and a throttle that let it make `power` in W at
    /// `speed` in rad/s and no more, warm, on a usual day. Makers sell one block at
    /// many powers.
    pub fn rated(mut self, power: f64, speed: f64) -> Self {
        let mut open = Motor::running(Air::default());
        open.pedal.gas = 1.;
        let outside = open.air.pressure;
        let (mut low, mut high) = (0.1, 0.99);
        for _ in 0..50 {
            open.p = 0.5 * (low + high) * outside;
            if open.torque(&self, speed) * speed < power {
                low = open.p / outside;
            } else {
                high = open.p / outside;
            }
        }
        let full = outside / (AIR_R * open.warmed()).sqrt() * through(open.p / outside);
        self.throttle = open.at(&self, speed).air / full;
        self
    }
    /// kg of charge without fuel that one turn draws in from a manifold at `p`
    /// and `t`.
    fn breath(&self, p: f64, t: f64, back: f64, speed: f64) -> f64 {
        let n = speed / rpm(1000.);
        let [share, from] = self.chokes;
        let past = 1. - share * (n - from).max(0.).powi(2);
        let held = (FILL[0] + FILL[1] * n) * past.max(0.) * p - STAYS * back;
        held.max(0.) * self.size / (2. * AIR_R * t)
    }
    /// The whole law at one speed, with the pressures before and behind the
    /// cylinders and the temperature of the metal.
    fn make(&self, charge: Charge, p: f64, back: f64, metal: f64, speed: f64) -> Made {
        let Charge { air, ratio, fires } = charge;
        let turns = speed / (2. * PI);
        let fuel = air / (ratio * FULL) * fires;
        let heat = fuel * HEAT;
        let perfect = heat * Cycle::read(&self.cycle.work, ratio);
        let n = speed / rpm(1000.);
        let rub = (RUB[0] + RUB[1] * n) * oil(metal) * self.size / 2.;
        let pump = (back - p) * self.size / 2.;
        let charge = fuel + air;
        let flow = charge * turns / self.size / 100.;
        let slow = flow.max(0.003).powf(-WALLS[1]);
        // What the perfect cycle would have made and did not turns to heat.
        let work = (KEPT[0] - KEPT[1] * slow) * perfect;
        let lost = perfect - work;
        let walls = heat * ratio.min(1.) * (WALLS[0] * slow).min(0.6);
        let cp = Cycle::read(&self.cycle.cp, ratio);
        let warm = metal.max(ROOM);
        let trapped = STAYS * back * self.size / (2. * AIR_R * warm);
        let cold = warm + (pump.max(0.) / charge.max(trapped) / cp).min(100.);
        let exhaust = if fires > 0. && charge > 1e-6 {
            let full_left = Cycle::read(&self.cycle.left, ratio);
            let raw = ROOM + (fires * full_left + (lost - walls + pump) / charge) / cp;
            let capped = raw.clamp(warm, ROOM + 2. * full_left / cp);
            cold + fires * (capped - cold)
        } else {
            cold
        };
        Made {
            torque: (work - rub - pump) / (2. * PI),
            fuel: fuel * turns,
            air: air * turns,
            exhaust,
            coolant: (walls + rub) * turns,
        }
    }
    /// On a stand that holds the pressure in the manifold in Pa and the speed in
    /// rad/s, warm, on a usual day.
    pub fn at(&self, p: f64, ratio: f64, speed: f64) -> Made {
        let air = self.breath(p, 303., BACK, speed);
        self.make(
            Charge {
                air,
                ratio,
                fires: 1.,
            },
            p,
            BACK,
            WARM,
            speed,
        )
    }
    /// The same from measured fuel in kg/s, 0 where it is turned from outside.
    pub fn burning(&self, fuel: f64, ratio: f64, p: f64, speed: f64) -> Made {
        let air = fuel * ratio * FULL * 2. * PI / speed;
        let fires = f64::from(fuel > 0.);
        self.make(Charge { air, ratio, fires }, p, BACK, WARM, speed)
    }
    /// rad/s at which the turning crank just carries a cylinder over its next
    /// compression.
    fn carries(&self, p: f64, back: f64) -> f64 {
        let one = self.size / self.cylinders;
        let full = one * self.cycle.ratio / (self.cycle.ratio - 1.);
        let squeezed = p * full / SQUEEZE * (self.cycle.ratio.powf(SQUEEZE) - 1.);
        (2. * (squeezed - back * one).max(0.) / self.inertia).sqrt()
    }
}
/// What one turn draws in.
#[derive(Clone, Copy)]
struct Charge {
    /// kg
    air: f64,
    /// Air over what the fuel could burn, and the share of it that gets fuel.
    ratio: f64,
    fires: f64,
}
/// Pa behind the valves on a usual day.
const BACK: f64 = 0.98e5;
/// Friction over that of a warm engine. A 5W-30 oil has 65 mm²/s at 40 °C and 11
/// at 100 °C.
fn oil(metal: f64) -> f64 {
    let thick = |t: f64| 779. / (t.max(233.) - 178.);
    (OIL * (thick(metal) - thick(WARM))).exp()
}

/// What an engine makes at one speed.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct Made {
    /// N m on the crank.
    pub torque: f64,
    /// kg/s
    pub fuel: f64,
    pub air: f64,
    /// K of the exhaust.
    pub exhaust: f64,
    /// W into metal and water, with friction.
    pub coolant: f64,
}

/// What the driver asks for.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct Pedal {
    /// 0 to 1.
    pub gas: f64,
    /// The ignition is on and there is fuel.
    pub on: bool,
    pub starter: bool,
}

/// An engine that runs, or does not.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Motor {
    /// Pa in the manifold.
    pub p: f64,
    /// K of metal and water.
    pub metal: f64,
    /// How far the idle valve is open, as a share of the throttle.
    pub trim: f64,
    pub pedal: Pedal,
    /// It turned fast enough at the last step to fire.
    pub fires: bool,
    pub air: Air,
}
impl Motor {
    /// Cold and at rest.
    pub fn new(air: Air) -> Self {
        Self {
            p: air.pressure,
            metal: air.temperature,
            trim: 0.045,
            pedal: Pedal::default(),
            fires: false,
            air,
        }
    }
    /// Warm and at idle.
    pub fn running(air: Air) -> Self {
        Self {
            p: 0.35 * air.pressure,
            metal: WARM,
            fires: true,
            pedal: Pedal {
                on: true,
                ..Pedal::default()
            },
            ..Self::new(air)
        }
    }
    /// Nothing changes until somebody turns it or asks for something.
    pub fn rests(&self, speed: f64) -> bool {
        speed == 0. && !self.pedal.starter && (self.metal - self.air.temperature).abs() < 0.5
    }
    /// What it gives at a speed in rad/s until the next step. The starter's push
    /// is in it.
    pub fn at(&self, make: &Make, speed: f64) -> Made {
        let turned = speed.abs();
        // Full throttle runs rich, which gives the most torque and cools.
        let rich = ((self.pedal.gas - 0.8) / 0.15).clamp(0., 1.);
        let ratio = 1. - (1. - make.rich) * rich;
        let past = |from: f64, to: f64| ((turned - from) / (to - from)).clamp(0., 1.);
        // Fuel stops at the limit, and where the car pushes a closed throttle.
        let mut burns = 1. - past(0.99 * make.limit, 1.01 * make.limit);
        if self.pedal.gas <= 0. {
            burns *= 1. - past(1.8 * make.idle, 2.2 * make.idle);
        }
        let fires = self.fires && speed > 0.;
        let burns = if fires { burns } else { 0. };
        let air = make.breath(self.p, self.warmed(), self.air.pressure, turned);
        let mut made = make.make(
            Charge {
                air,
                ratio,
                fires: burns,
            },
            self.p,
            self.air.pressure,
            self.metal,
            turned,
        );
        // At rest friction holds and does not push, and turning backwards resists.
        made.torque = if fires {
            made.torque
        } else {
            made.torque * (speed / 2.).clamp(-1., 1.)
        };
        if self.pedal.starter {
            made.torque += make.starter[0] * (1. - speed / make.starter[1]).clamp(0., 1.);
        }
        made
    }
    /// At this speed in rad/s it goes on without a starter.
    pub fn carries(&self, make: &Make, speed: f64) -> bool {
        speed > make.carries(self.p, self.air.pressure).max(1.)
    }
    pub fn torque(&self, make: &Make, speed: f64) -> f64 {
        self.at(make, speed).torque
    }
    /// The manifold warms the air a little.
    fn warmed(&self) -> f64 {
        self.air.temperature + 9.
    }
    /// The crank has turned at `speed` for `dt` seconds. Moves air and heat on and
    /// returns what it made.
    pub fn step(&mut self, make: &Make, pedal: Pedal, air: Air, speed: f64, dt: f64) -> Made {
        (self.pedal, self.air) = (pedal, air);
        let turned = speed.abs();
        // Whoever turns the crank starts it: a starter, or a car that rolls.
        let fast = if pedal.starter {
            speed > 0.4 * make.starter[1]
        } else {
            self.carries(make, speed)
        };
        self.fires = pedal.on && fast;
        // The controller holds the idle with a valve of its own.
        let short = 1. - turned / make.idle;
        if self.fires && pedal.gas <= 0. {
            self.trim = (self.trim + 0.07 * short.clamp(-0.5, 0.5) * dt).clamp(0.0045, 0.18);
        }
        let valve = (self.trim + 0.14 * short).clamp(0.0045, 0.27);
        let open = make.throttle * (valve + (1. - valve) * pedal.gas.clamp(0., 1.).powi(2));
        let outside = air.pressure.max(1.);
        let t = self.warmed();
        // kg/s that the cylinders draw: `gains * p - keeps`.
        let turns = turned / (2. * PI);
        let probe = if outside > 2. * 1e5 { outside } else { 1e5 };
        let gains = turns
            * (make.breath(2. * probe, t, outside, turned)
                - make.breath(probe, t, outside, turned))
            / probe;
        let keeps = gains * probe - turns * make.breath(probe, t, outside, turned);
        let k = AIR_R * t / make.manifold * dt;
        let lets = k * open * outside / (AIR_R * t).sqrt();
        self.p = settle(self.p, outside, lets, k * gains, k * keeps);
        let made = self.at(make, speed);
        let open = ((self.metal - WARM + 5.) / 10.).clamp(0.02, 1.);
        let cool = make.cooler * open * dt / make.block;
        self.metal =
            (self.metal + made.coolant * dt / make.block + cool * air.temperature) / (1. + cool);
        made
    }
    /// The speed after `dt` seconds of a crank that turns nothing but `load`, in
    /// N m at a speed.
    pub fn turn(&self, make: &Make, speed: f64, load: impl Fn(f64) -> f64, dt: f64) -> f64 {
        if dt <= 0. || !dt.is_finite() {
            return speed;
        }
        let off = |w: f64| make.inertia * (w - speed) / dt - self.torque(make, w) + load(w);
        let (mut low, mut high) = (speed - 1., speed + 1.);
        let (mut under, mut over) = (off(low), off(high));
        for _ in 0..60 {
            if under <= 0. {
                break;
            }
            low -= 2. * (speed - low);
            under = off(low);
        }
        for _ in 0..60 {
            if over >= 0. {
                break;
            }
            high += 2. * (high - speed);
            over = off(high);
        }
        if !(under <= 0. && over >= 0.) {
            return speed;
        }
        // Where a straight line between both crosses 0. The side that stays twice
        // counts half, or it would stay for good.
        let mut kept = 0;
        for _ in 0..60 {
            let m = (low * over - high * under) / (over - under).max(1e-300);
            let m = m.clamp(low, high);
            let v = off(m);
            if v.abs() < 1e-9 || high - low < 1e-9 {
                return m;
            }
            if v > 0. {
                (high, over) = (m, v);
                under *= if kept == 1 { 0.5 } else { 1. };
                kept = 1;
            } else {
                (low, under) = (m, v);
                over *= if kept == -1 { 0.5 } else { 1. };
                kept = -1;
            }
        }
        0.5 * (low + high)
    }
}

/// Pressure ratio at which air in a throttle is as fast as sound, and what flows then
/// for each m² over the pressure and the root of R T.
const SOUND: f64 = 0.528;
const CHOKED: f64 = 0.6847;
/// The same at any pressure behind the throttle over that before it: an ellipse, within
/// 1 %.
fn through(x: f64) -> f64 {
    let past = (x.max(SOUND) - SOUND) / (1. - SOUND);
    CHOKED * (1. - past * past).max(0.).sqrt()
}

/// Pa in a manifold after a step in which `lets` of flow come in through the
/// throttle and `gains * p - keeps` leave, all as Pa. What comes in follows the ellipse
/// of [`through`], and so the pressure at the end of the step follows from a square
/// root. Near the pressure outside, any step from the pressure before it swings.
fn settle(p: f64, outside: f64, lets: f64, gains: f64, keeps: f64) -> f64 {
    let choked = lets * CHOKED;
    let (a, b) = ((1. + gains) * outside, p + keeps);
    let fast = (b + choked) / a;
    let x = if fast <= SOUND {
        fast
    } else if b >= a {
        1.
    } else {
        let q = choked * choked / (1. - SOUND).powi(2);
        let (two, one) = (a * a + q, a * b + q * SOUND);
        let none = b * b + q * SOUND * SOUND - choked * choked;
        (one + (one * one - two * none).max(0.).sqrt()) / two
    };
    if gains * x * outside < keeps {
        // Nothing leaves backwards.
        return settle(p, outside, lets, 0., 0.);
    }
    (x * outside).min(outside)
}

/// One point of a test on a stand. The columns are those of `data/epa-*.tsv`.
#[derive(Clone, Copy, Debug)]
pub struct Test {
    /// rad/s
    pub speed: f64,
    pub torque: f64,
    /// kg/s
    pub fuel: f64,
    pub ratio: f64,
    /// Pa
    pub p: f64,
    pub exhaust: f64,
    /// Some cylinders were off.
    pub part: bool,
}
impl Test {
    pub fn read(text: &str) -> Vec<Self> {
        let line = |l: &str| {
            let v: Vec<f64> = l
                .split('\t')
                .map(|x| x.parse().expect("a number in every column"))
                .collect();
            Self {
                speed: rpm(v[0]),
                torque: v[1],
                fuel: v[2] / 1e3,
                ratio: v[3],
                p: v[4] * 1e3,
                exhaust: v[6],
                part: v[7] != 0.,
            }
        };
        text.lines().skip(1).map(line).collect()
    }
    /// It burns in all cylinders.
    pub fn burns(&self) -> bool {
        !self.part && self.ratio > 0.5 && self.torque > 10.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Least squares: `rows` of N factors and the value that they should give.
    fn least<const N: usize>(rows: impl Iterator<Item = ([f64; N], f64)>) -> [f64; N] {
        let (mut m, mut y) = ([[0.; N]; N], [0.; N]);
        for (row, value) in rows {
            for a in 0..N {
                for b in 0..N {
                    m[a][b] += row[a] * row[b];
                }
                y[a] += row[a] * value;
            }
        }
        for c in 0..N {
            for r in 0..N {
                if r != c {
                    let f = m[r][c] / m[c][c];
                    for i in c..N {
                        m[r][i] -= f * m[c][i];
                    }
                    y[r] -= f * y[c];
                }
            }
        }
        std::array::from_fn(|i| y[i] / m[i][i])
    }

    /// The constants above are what the tests ask for.
    #[test]
    fn a_manifold_comes_to_rest_at_what_flows_through() {
        let make = Make::v6(&Gas::nasa());
        let day = Air::default();
        for gas in [0., 0.05, 0.3, 1.] {
            for n in [700., 2000., 5500.] {
                let pedal = Pedal {
                    gas,
                    on: true,
                    starter: false,
                };
                let mut k = Motor::running(day);
                // A closed throttle hunts for the idle, so hold its valve.
                let go = |k: &mut Motor| {
                    k.trim = 0.045;
                    k.step(&make, pedal, day, rpm(n), 1. / 60.)
                };
                for _ in 0..600 {
                    go(&mut k);
                }
                let before = k.p;
                let made = go(&mut k);
                assert!((k.p / before - 1.).abs() < 1e-9, "{before} to {}", k.p);
                let short = 1. - rpm(n) / make.idle;
                let valve = (0.045 + 0.14 * short).clamp(0.0045, 0.27);
                let open = make.throttle * (valve + (1. - valve) * gas * gas);
                let x = (k.p / day.pressure).max(0.528);
                let through = open * day.pressure / (287. * k.warmed()).sqrt()
                    * (7. * (x.powf(1.4286) - x.powf(1.7143))).sqrt();
                assert!(
                    (through / made.air - 1.).abs() < 0.03,
                    "{through} {}",
                    made.air
                );
            }
        }
    }

    /// Two outboards of Yamaha, 110 and 26 kW: their size, cylinders and compression.
    #[test]
    fn a_rated_engine_gives_its_power_and_no_more() {
        let gas = Gas::nasa();
        let day = Air::default();
        for (size, cylinders, ratio, power) in
            [(2.785e-3, 4., 9., 110e3), (0.747e-3, 3., 9.5, 26.1e3)]
        {
            let make =
                Make::marine(&gas, size, cylinders, ratio, rpm(6200.)).rated(power, rpm(5500.));
            let gives = |n: f64| {
                let mut k = Motor::running(day);
                let pedal = Pedal {
                    gas: 1.,
                    on: true,
                    starter: false,
                };
                (0..600).fold(0., |_, _| {
                    k.step(&make, pedal, day, rpm(n), 1. / 120.).torque * rpm(n)
                })
            };
            assert!(
                (gives(5500.) / power - 1.).abs() < 0.01,
                "{} W of {power}",
                gives(5500.)
            );
            // Within the range of its maker, 5000 to 6000, it never passes that by much.
            assert!(
                (5000..6000)
                    .step_by(100)
                    .all(|n| gives(n as f64) < 1.03 * power)
            );
        }
    }

    #[test]
    fn constants_follow_from_the_tests() {
        let gas = Gas::nasa();
        let big = Make::v6(&gas);
        let small = Make::petrol(&gas, 2.488e-3, 4., 13., rpm(6000.));
        let lv3 = Test::read(include_str!("../../data/burn/epa-lv3.tsv"));
        let mazda = Test::read(include_str!("../../data/burn/epa-mazda.tsv"));
        // Points without fire are few, so each counts four times.
        let turned = lv3.iter().filter(|t| t.torque < -30.).flat_map(|t| [t; 4]);
        let work = lv3.iter().filter(|t| t.burns()).chain(turned).map(|t| {
            let heat = if t.torque < 0. {
                0.
            } else {
                t.fuel * HEAT * 4. * PI / t.speed / big.size
            };
            let n = t.speed / rpm(1000.);
            let made = t.torque * 4. * PI / big.size + BACK - t.p;
            let heat = heat * Cycle::read(&big.cycle.work, t.ratio);
            let flow = t.fuel * (1. + t.ratio * FULL) / big.size / 100.;
            let cooled = if heat > 0. { flow.powf(-WALLS[1]) } else { 0. };
            ([heat, -heat * cooled, -1e5, -1e5 * n], made)
        });
        let work = least(work);
        let fill = least(
            lv3.iter()
                .filter(|t| t.burns() && t.torque * 4. * PI / big.size > 8e5)
                .map(|t| {
                    let drawn =
                        t.fuel * t.ratio * FULL * 287. * 303. * 4. * PI / t.speed / big.size;
                    ([t.p, t.p * t.speed / rpm(1000.)], drawn + STAYS * BACK)
                }),
        );
        let walls = least(
            mazda
                .iter()
                .filter(|t| t.burns() && t.exhaust > 400.)
                .filter_map(|t| {
                    let flow = t.fuel * (1. + t.ratio * FULL);
                    let pump = (BACK - t.p) * small.size * t.speed / (4. * PI);
                    let read = |of| Cycle::read(of, t.ratio);
                    let spare =
                        read(&small.cycle.left) - read(&small.cycle.cp) * (t.exhaust - 298.15);
                    let walls = flow * spare
                        + t.fuel
                            * HEAT
                            * (1. - KEPT[0] + KEPT[1] * (flow / small.size / 100.).powf(-WALLS[1]))
                            * read(&small.cycle.work)
                        + pump;
                    let share = walls / (t.fuel * HEAT * t.ratio.min(1.));
                    (walls > 0.).then(|| ([1., -(flow / small.size / 100.).ln()], share.ln()))
                }),
        );
        let near = |got: f64, is: f64, by: f64| {
            assert!(
                (got - is).abs() <= by,
                "{got} in the tests, {is} in the code; {work:?} {fill:?} {walls:?}"
            )
        };
        for i in 0..2 {
            near(work[i], KEPT[i], 1e-3);
            near(work[i + 2] * 1e5, RUB[i], 100.);
        }
        near(fill[0], FILL[0], 1e-3);
        near(fill[1], FILL[1], 1e-3);
        near(walls[0].exp(), WALLS[0], 1e-3);
        near(walls[1], WALLS[1], 1e-3);
    }

    #[test]
    fn cold_oil_turn_never_panics_and_guards_non_positive_dt() {
        let make = Make::v6(&Gas::nasa());
        let cold = Air::earth(101_325., 233., 0.);
        let mut motor = Motor::running(cold);
        motor.metal = 233.;
        motor.p = 0.2 * cold.pressure;
        // Large dt with cold oil and firing motor must converge cleanly without panicking.
        let next = motor.turn(&make, rpm(800.), |_| 200., 2.);
        assert!(next.is_finite(), "non-finite speed: {next}");
        assert!(motor.torque(&make, -100.) > 0.);
        assert_eq!(motor.turn(&make, rpm(800.), |_| 0., 0.), rpm(800.));
        assert_eq!(motor.turn(&make, rpm(800.), |_| 0., -0.1), rpm(800.));
        assert_eq!(motor.turn(&make, rpm(800.), |_| 0., f64::NAN), rpm(800.));
    }

    #[test]
    fn fuel_cut_and_coasting_exhaust_stays_physical() {
        let make = Make::v6(&Gas::nasa());
        let dry = make.burning(0., 1., 0.3e5, rpm(2000.));
        assert!(
            dry.exhaust.is_finite() && dry.exhaust < 600. && dry.exhaust >= 298.,
            "unexpected fuel-cut exhaust: {}",
            dry.exhaust
        );
        let day = Air::default();
        let mut motor = Motor::running(day);
        let coast = Pedal {
            gas: 0.,
            on: true,
            starter: false,
        };
        let mut made = Made::default();
        for _ in 0..120 {
            made = motor.step(&make, coast, day, rpm(5000.), 1. / 60.);
        }
        assert!(
            made.exhaust.is_finite() && made.exhaust < 600. && made.exhaust >= 298.,
            "5000 rpm coasting exhaust exploded: {}",
            made.exhaust
        );
    }

    #[test]
    fn high_ambient_pressure_manifold_draws_air() {
        let make = Make::v6(&Gas::nasa());
        let dense = Air::earth(20e5, 300., 0.);
        let mut motor = Motor::running(dense);
        let pedal = Pedal {
            gas: 0.5,
            on: true,
            starter: false,
        };
        let mut made = Made::default();
        for _ in 0..120 {
            made = motor.step(&make, pedal, dense, rpm(2000.), 1. / 60.);
        }
        assert!(motor.p < dense.pressure && motor.p > 0.1 * dense.pressure);
        assert!(made.air > 0. && made.torque > 0.);
    }
}
