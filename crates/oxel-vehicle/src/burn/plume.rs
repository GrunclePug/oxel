//! The exhaust outside the nozzle: how it widens, and what it does to the
//! ground it meets.
//!
//! Where there is no air it flies on in straight lines and gathers around its
//! axis. In air it is a jet that keeps its speed for a while, then drags along
//! more and more air and slows. A shock lies between the two. On the ground all
//! of its momentum becomes pressure. The gas then runs outwards along the
//! ground, which gives the shear, and warms it.
use crate::burn::nozzle::{Jet, viscosity};
use crate::burn::table::Chamber;
use oxel_systems::{Air, keep};
use std::f64::consts::PI;

/// Ratio of specific heats of exhaust that has cooled.
const COOLED: f64 = 1.25;
/// Pressure in the middle under a jet far above a plate: this times momentum
/// over the square of the height (Beltaos and Rajaratnam 1974: 50 times the
/// dynamic pressure at the nozzle times the square of width over height).
const MIDDLE: f64 = 31.8;
/// How much harder it presses on water in the middle, over a smaller part: the
/// 282 tests of Banks and Chandrasekhara (1963) ask for 125/π in place of
/// [`MIDDLE`], and the water that a jet pushes away weighs what the jet pushes
/// (the same, and Cheslak and others 1969).
pub(crate) const DENTS: f64 = 125. / PI / MIDDLE;
/// Speed of the gas that runs outwards, times distance, over the root of
/// momentum over density (the same: 1.03 times speed times width).
const OUTWARDS: f64 = 1.16;
/// Widths of a jet of air over which warmth keeps, as [`MIDDLE`] for pressure.
pub(crate) const WARMTH: f64 = 5.3;

/// What a flow along a wall carries to it as heat, over what it carries as
/// momentum. It is 1.25 for air along a plate. A jet that dragged in air is so
/// restless that it is more, here and in [`Plume::below`]. Both were fitted to
/// Donaldson (1967).
const STIRS: f64 = 2.3;

/// Exhaust as it leaves a nozzle.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Plume {
    /// N, the momentum that the ground must take.
    pub force: f64,
    /// kg/s
    pub flow: f64,
    /// K in the chamber.
    pub t0: f64,
    /// J/(kg K)
    pub r: f64,
    /// K at the exit.
    pub t: f64,
    pub mach: f64,
    /// m, width of the exhaust there.
    pub exit: f64,
    /// m, width of the throat.
    pub throat: f64,
    /// Pa in the chamber.
    pub pc: f64,
    /// Ratio of specific heats outside.
    pub gamma: f64,
}
keep!(Plume {
    force,
    flow,
    t0,
    r,
    t,
    mach,
    exit,
    throat,
    pc,
    gamma
});
/// The exhaust once its pressure is that of the air.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stream {
    pub speed: f64,
    pub mach: f64,
    pub t: f64,
    pub dense: f64,
    /// m
    pub width: f64,
    /// m from the nozzle over which the middle keeps its speed.
    pub core: f64,
    /// Pa above the air where the middle meets a wall.
    pub stop: f64,
}
/// The exhaust at one height above flat ground.
#[derive(Clone, Copy, Debug)]
pub struct Footprint {
    /// Pa above the outside in the middle.
    pub top: f64,
    /// It falls with the cosine of the angle to this power.
    pub narrow: f64,
    /// m from which that angle counts.
    pub height: f64,
    /// K and J/(kg K) where the gas stands still, thinned by air.
    pub t0: f64,
    pub r: f64,
    gamma: f64,
    /// N and kg/s
    force: f64,
    flow: f64,
    air: Air,
    /// Height of the sand grains or stones that make the ground rough, m.
    rough: f64,
    /// Heat that the middle carries over that of an orderly layer.
    stir: f64,
}
/// What gas does to one place of the ground. Whoever blows gives this: an
/// engine, a rotor, a storm.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Touch {
    /// Pa above the air, into the ground.
    pub p: f64,
    /// Pa along the ground, the way the gas runs.
    pub shear: f64,
    /// m/s of the gas just above the ground.
    pub speed: f64,
    /// K and kg/m³ of that gas.
    pub t: f64,
    pub dense: f64,
    /// W/(m² K) that it brings to ground colder than `still`, which is what the
    /// gas has where the ground stops it, in K.
    pub carries: f64,
    pub still: f64,
}
impl Touch {
    /// The same gas, this many times as dense.
    fn grown(self, by: f64) -> Self {
        Self {
            p: self.p * by,
            shear: self.shear * by,
            dense: self.dense * by,
            carries: self.carries * by,
            ..self
        }
    }
}

impl Plume {
    /// Behind a nozzle with this throat width, from its chamber.
    pub fn of(jet: &Jet, throat: f64, pc: f64, gas: &Chamber) -> Self {
        Self {
            force: jet.thrust,
            flow: jet.flow,
            t0: gas.t,
            r: gas.r(),
            t: jet.t,
            mach: jet.mach,
            exit: throat * jet.full.sqrt(),
            throat,
            pc,
            gamma: if gas.t > 600. { COOLED } else { gas.gamma },
        }
    }
    /// Part of the way to another state of the same engine.
    pub(crate) fn toward(&self, to: &Self, s: f64) -> Self {
        // One that starts or stops keeps its shape and loses its strength.
        let (a, b) = (
            if self.force > 0. { self } else { to },
            if to.force > 0. { to } else { self },
        );
        let m = |a: f64, b: f64| a + (b - a) * s;
        Self {
            force: m(self.force, to.force),
            flow: m(self.flow, to.flow),
            t0: m(a.t0, b.t0),
            r: m(a.r, b.r),
            t: m(a.t, b.t),
            mach: m(a.mach, b.mach),
            exit: m(a.exit, b.exit),
            throat: m(a.throat, b.throat),
            pc: m(self.pc, to.pc),
            gamma: m(a.gamma, b.gamma),
        }
    }
    /// This one and a neighbour as one jet.
    pub(crate) fn with(&self, o: &Self) -> Self {
        let s = o.flow / (self.flow + o.flow).max(1e-12);
        let m = |a: f64, b: f64| a + (b - a) * s;
        Self {
            force: self.force + o.force,
            flow: self.flow + o.flow,
            t0: m(self.t0, o.t0),
            r: m(self.r, o.r),
            t: m(self.t, o.t),
            mach: m(self.mach, o.mach),
            exit: self.exit.hypot(o.exit),
            throat: self.throat.hypot(o.throat),
            pc: m(self.pc, o.pc),
            gamma: m(self.gamma, o.gamma),
        }
    }
    /// A plain pipe that blows gas as warm and as dense as `gas` tells.
    pub fn pipe(width: f64, speed: f64, gamma: f64, gas: &Air) -> Self {
        let (r, sound) = (gas.gas, (gamma * gas.gas * gas.temperature).sqrt());
        let flow = gas.density() * 0.25 * PI * width * width * speed;
        let warm = 1. + 0.5 * (gamma - 1.) * (speed / sound).powi(2);
        Self {
            force: flow * speed,
            flow,
            t0: gas.temperature * warm,
            r,
            t: gas.temperature,
            mach: speed / sound,
            exit: width,
            throat: width,
            pc: gas.pressure * warm.powf(gamma / (gamma - 1.)),
            gamma,
        }
    }
    /// Pa in the exhaust as it leaves the nozzle.
    pub(crate) fn exit_pressure(&self) -> f64 {
        let speed = self.mach * (self.gamma * self.r * self.t).sqrt();
        let area = 0.25 * PI * self.exit * self.exit;
        self.flow * self.r * self.t / (area * speed).max(1e-9)
    }
    /// How strongly free exhaust gathers around its axis (Roberts, 1963).
    fn gather(&self) -> f64 {
        self.gamma * (self.gamma - 1.) * self.mach * self.mach
    }
    /// Distance to the shock that ends the free expansion (Ashkenas and Sherman, 1966).
    pub fn disk(&self, air: &Air) -> f64 {
        0.67 * self.throat * (self.pc / air.pressure.max(1e-9)).sqrt()
    }
    /// The jet it becomes in air.
    pub fn stream(&self, air: &Air) -> Stream {
        let g = self.gamma;
        let p = air.pressure.max(1e-9);
        let speed = self.force / self.flow;
        // It goes on expanding, or is pressed together, from what it is at the exit.
        let t = self.t * (p / self.exit_pressure()).powf((g - 1.) / g);
        let (mach, dense) = (speed / (g * self.r * t).sqrt(), p / (self.r * t));
        let width = (4. * self.flow / (PI * dense * speed)).sqrt();
        // Length of the core, from tests up to Mach 3 (Witze, 1974).
        let thick = (p / (air.gas * air.temperature) / dense).sqrt();
        let slow = 0.08 * (1. - 0.16 * mach) * thick.powf(-0.44);
        let fast = if mach > 1.1 {
            0.063 * (mach * mach - 1.).powf(-0.15)
        } else {
            slow
        };
        let core = 0.35 * width / (slow.max(0.).min(fast).max(0.01) * thick);
        // Behind a shock where it is faster than sound (Rayleigh).
        let warm = 1. + 0.5 * (g - 1.) * mach * mach;
        let rise = if mach <= 1. {
            warm.powf(g / (g - 1.))
        } else {
            let m2 = mach * mach;
            let shock = (1. + g * (2. * m2 - 1.)) / (g + 1.);
            let after =
                ((g + 1.) * (g + 1.) * m2 / (4. * g * m2 - 2. * (g - 1.))).powf(g / (g - 1.));
            shock * after
        };
        Stream {
            speed,
            mach,
            t,
            dense,
            width,
            core,
            stop: p * (rise - 1.),
        }
    }
    /// Metres by which it starts to slow later than a jet of plain air.
    pub(crate) fn keeps(&self, air: &Air, s: &Stream) -> f64 {
        (s.core - 0.35 * s.width / (0.08 * (air.density() / s.dense).sqrt())).max(0.)
    }
    /// Width of a jet of air with the same speed and force.
    pub(crate) fn same_width(&self, air: &Air) -> f64 {
        (4. * self.force / (PI * air.density())).sqrt() * self.flow / self.force
    }
    /// What arrives `height` metres below the nozzle, on ground with grains of
    /// this size.
    pub fn below(&self, height: f64, air: &Air, grain: f64) -> Footprint {
        let k = self.gather();
        // In a vacuum: rays, far away from a point at the exit, where the force
        // is spread over its width.
        let z = height.hypot(self.exit * ((k + 2.) / 8.).sqrt());
        let free = self.force * (k + 2.) / (2. * PI * z * z);
        // Up to the shock the air plays no part. Three times as far it rules.
        let w = ((height / self.disk(air) - 1.) / 3.).clamp(0., 1.);
        let w = w * w * (3. - 2. * w);
        let (mut top, mut from, mut left) = (free, z, 1.);
        if w > 0. {
            let s = self.stream(air);
            // Far away only momentum counts. A fast jet starts to slow later,
            // which moves the place that it seems to come from.
            let late = self.keeps(air, &s);
            let far = (height - late).max(0.);
            let kept = (MIDDLE * self.force / s.stop).sqrt();
            let jet = s.stop / (1. + (far / kept).powi(6)).cbrt();
            let same = self.same_width(air);
            let warm = (1. + (far / (WARMTH * same)).powi(6)).powf(-1. / 6.);
            top = free + (jet - free) * w;
            from = z + (height - z) * w;
            left = 1. + (warm - 1.) * w;
        }
        Footprint {
            top,
            narrow: 2. * PI * top * from * from / self.force + 2.,
            height: from,
            t0: air.temperature + (self.t0 - air.temperature) * left,
            r: air.gas + (self.r - air.gas) * left,
            gamma: self.gamma + (1.4 - self.gamma) * (1. - left),
            force: self.force,
            flow: self.flow / left,
            air: *air,
            rough: 2.5 * grain,
            stir: 0.95 + 0.4 * w,
        }
    }
}

/// `r`-invariant constants for repeated [`Footprint::touch`] evaluations.
struct TouchPrep {
    e: f64,
    cp: f64,
    inv_2cp: f64,
    inv_h: f64,
    neg_half_n: f64,
    sheet_base: f64,
    sheet_exp: f64,
    inv_top: f64,
    top_p: f64,
    two_cp_t0: f64,
    held_k: f64,
    dt0: f64,
    t_floor: f64,
    rough_30: f64,
}
impl TouchPrep {
    fn at(&self, f: &Footprint, r: f64) -> Touch {
        let r = r.max(1e-3 * f.height);
        let rr = (r * self.inv_h).powi(2);
        let p_ratio = (1. + rr).powf(self.neg_half_n);
        let p = f.top * p_ratio;
        let within = (1. - (1. + rr) * p_ratio).max(0.);
        // In a vacuum all that came down within r must pass there. The sheet
        // thickens as fast as its molecules move, which leaves this pressure
        // when the gas has cooled by as much as it expanded.
        let sheet = if f.top > 0. {
            let s = self.sheet_base * within / (r * r);
            f.top * (s * self.inv_top).powf(self.sheet_exp)
        } else {
            0.
        };
        let local = (p + f.air.pressure).max(sheet);
        // The gas runs outwards from the highest pressure to the one here.
        let cooled = (local / self.top_p).powf(self.e).clamp(0.02, 1.);
        let free = (self.two_cp_t0 * (1. - cooled)).sqrt();
        // It drags air along, and what it has is shared by a longer and longer ring.
        let held = self.held_k / r;
        let slowed = (held / free.max(1e-9)).min(1.);
        let speed = free * slowed;
        let still = f.air.temperature + self.dt0 * slowed;
        let t = (still - speed * speed * self.inv_2cp).max(self.t_floor);
        let dense = local / (f.r * t);
        let viscosity = viscosity(t);
        // An orderly layer (Homann 1936; at its peak as Phares and others 2000
        // measured), or a mixed one over rough ground (Colebrook).
        let calm = (dense * viscosity * speed / r).sqrt();
        let deep = 0.006 * f.height.max(2. * r);
        let mut rub = 0.05 * speed;
        for _ in 0..3 {
            let smooth = 0.11 * viscosity / (dense * rub).max(1e-12);
            rub = 0.4 * speed / (deep / (self.rough_30 + smooth)).ln().max(2.);
        }
        let mixed = if dense * speed * r / viscosity > 1e4 {
            dense * rub * rub
        } else {
            0.
        };
        let shear = (calm * speed).max(mixed);
        let carried = (f.stir * calm).max(STIRS * mixed / speed.max(1e-9));
        Touch {
            p,
            shear,
            speed,
            t,
            dense,
            carries: carried * self.cp,
            still,
        }
    }
}

impl Footprint {
    fn prep(&self) -> TouchPrep {
        let e = (self.gamma - 1.) / self.gamma;
        let cp = self.r / e;
        TouchPrep {
            e,
            cp,
            inv_2cp: 0.5 / cp,
            inv_h: 1. / self.height,
            neg_half_n: -0.5 * self.narrow,
            sheet_base: self.flow * (self.r * self.t0).sqrt() / (2. * PI * (0.5 * PI).sqrt()),
            sheet_exp: 1. / (1. - 0.5 * e),
            inv_top: if self.top > 0. { 1. / self.top } else { 0. },
            top_p: (self.top + self.air.pressure).max(1e-12),
            two_cp_t0: 2. * cp * self.t0,
            held_k: OUTWARDS * (self.force / self.air.density().max(1e-12)).sqrt(),
            dt0: self.t0 - self.air.temperature,
            t_floor: 0.02 * self.t0,
            rough_30: self.rough / 30.,
        }
    }
    pub fn p(&self, r: f64) -> f64 {
        self.top * (1. + (r / self.height).powi(2)).powf(-0.5 * self.narrow)
    }
    /// Share of the force that lands within a distance.
    pub fn within(&self, r: f64) -> f64 {
        1. - (1. + (r / self.height).powi(2)).powf(1. - 0.5 * self.narrow)
    }
    pub fn touch(&self, r: f64) -> Touch {
        self.prep().at(self, r)
    }
    /// The touch of ground that stands `up` metres above that in the middle.
    /// Far from the nozzle every section of the jet looks the same.
    pub fn higher(&self, up: f64, r: f64) -> Touch {
        let s = self.height / (self.height - up).max(0.2 * self.height);
        self.touch(r * s).grown(s * s)
    }
    /// Metres from the middle beyond which shear stays below a limit in Pa.
    pub fn reach(&self, shear: f64) -> f64 {
        self.reach_with(&self.prep(), shear)
    }
    fn reach_with(&self, prep: &TouchPrep, shear: f64) -> f64 {
        // Shear peaks near the edge of the impact and falls from there on.
        let peak = self.height / (0.5 * self.narrow).sqrt();
        let (mut low, mut high) = (peak, 100. * self.height);
        if prep.at(self, low).shear < shear {
            return peak;
        }
        // To a thousandth.
        for _ in 0..12 {
            let m = (low * high).sqrt();
            if prep.at(self, m).shear > shear {
                low = m
            } else {
                high = m
            }
        }
        high
    }
}

/// The touch of one plume by distance. All cells below it read this.
#[derive(Clone, Debug)]
pub struct Fan {
    pub reach: f64,
    /// One over the metres that count as the middle, and over the size of a step.
    core: f64,
    step: f64,
    at: [Touch; STEPS + 1],
}
const STEPS: usize = 48;
impl Fan {
    /// Of a jet that is off.
    pub(crate) fn none() -> Self {
        Self {
            reach: 0.,
            core: 0.,
            step: 0.,
            at: [Touch::default(); STEPS + 1],
        }
    }
    /// Out to where the shear falls below a limit in Pa.
    pub fn new(f: &Footprint, shear: f64) -> Self {
        // Even steps close to the middle and even ratios far from it.
        let prep = f.prep();
        let (reach, core) = (f.reach_with(&prep, shear), 0.5 * f.height / f.narrow.sqrt());
        let step = folds(reach / core) / STEPS as f64;
        let at = std::array::from_fn(|i| prep.at(f, core * unfolds(step * i as f64)));
        Self {
            reach,
            core: 1. / core,
            step: 1. / step,
            at,
        }
    }
    /// Where a distance lies among the steps. None where nothing happens.
    fn find(&self, r: f64) -> Option<(&Touch, &Touch, f64)> {
        if !r.is_finite() || r >= self.reach {
            return None;
        }
        let r = r.max(0.);
        let x = folds(r * self.core) * self.step;
        let i = (x as usize).min(STEPS - 1);
        Some((&self.at[i], &self.at[i + 1], x - i as f64))
    }
    pub fn touch(&self, r: f64) -> Touch {
        let Some((a, b, f)) = self.find(r) else {
            return Touch::default();
        };
        let m = |a: f64, b: f64| a + (b - a) * f;
        Touch {
            p: m(a.p, b.p),
            shear: m(a.shear, b.shear),
            speed: m(a.speed, b.speed),
            t: m(a.t, b.t),
            dense: m(a.dense, b.dense),
            carries: m(a.carries, b.carries),
            still: m(a.still, b.still),
        }
    }
    /// Only some of it, which is all that most need.
    pub fn some<const N: usize>(&self, r: f64, of: impl Fn(&Touch) -> [f64; N]) -> [f64; N] {
        let Some((a, b, f)) = self.find(r) else {
            return [0.; N];
        };
        let (a, b) = (of(a), of(b));
        std::array::from_fn(|i| a[i] + (b[i] - a[i]) * f)
    }
}
/// How often 1 + x can be halved, on straight lines between the whole numbers.
/// The bits of a float are just that, so it costs nothing.
fn folds(x: f64) -> f64 {
    (1. + x).to_bits() as i64 as f64 * (1. / (1u64 << 52) as f64) - 1023.
}
fn unfolds(y: f64) -> f64 {
    f64::from_bits(((y + 1023.) * (1u64 << 52) as f64) as u64) - 1.
}

/// Depth of the hollow that a pressure `top` at `height` presses into water,
/// after Banks and Chandrasekhara (1963): the surface sinks away from the jet,
/// which weakens it.
pub fn hollow(top: f64, height: f64, density: f64, pull: f64) -> f64 {
    let push = DENTS * top / (density * pull * height);
    let mut x = push.min(1.);
    for _ in 0..30 {
        x -= (x * (1. + x) * (1. + x) - push) / ((1. + x) * (1. + 3. * x));
    }
    x * height
}

/// Pa in the middle of still water at which a jet from this height tears off
/// drops: 100 Pa over open water (Papadales 1978, 96 to 105 Pa). Close to the
/// water its skin holds better: there the momentum of the jet must reach 0.4 N
/// for each metre of height (fitted to Liu 2020, six heights up to 0.2 m). How
/// much water then flies was measured by nobody that we found.
pub fn spray_onset(height: f64) -> f64 {
    (MIDDLE * 0.4 / height).max(100.)
}

/// kg/s of drops that a jet tears off water where it presses with `top` Pa in
/// the middle (Subagyo and others 2003, ISIJ Int. 43, 983). They blew at water,
/// mercury and steel. It is the only law we found, from tests with a pressure of
/// 50 Pa to some kPa. Real converters spray more than it says.
pub fn torn(plume: &Plume, top: f64) -> f64 {
    // m³/s at 0 °C and 1 atm.
    let gas = plume.flow * plume.r * 273.15 / 101_325.;
    // Pressure of the gas that runs over the water, a fifth of that in the
    // middle, over twice the root of density, tension and gravity: 26.7 Pa.
    let blows = 0.447 * 0.447 * top / 26.7;
    gas * blows.powf(3.2) / (2.6e6 + 2e-4 * blows.powi(12)).powf(0.2)
}
/// m across of the drops that gas of this dynamic pressure in Pa leaves whole:
/// it pulls them apart from 12 times what their skin holds.
pub fn drop_size(push: f64) -> f64 {
    (12. * 0.0728 / (2. * push.max(1e-9))).clamp(5e-5, 5e-3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fan_touch_guards_negative_radius_and_matches_within() {
        let plume = Plume::pipe(0.05, 120., 1.4, &Air::default());
        let f = plume.below(2., &Air::default(), 1e-4);
        let fan = Fan::new(&f, 0.1);
        assert_eq!(fan.touch(-0.5), fan.touch(0.));
        assert_eq!(fan.touch(-100.), fan.touch(0.));
        // Verify hoisted within identity against Footprint::within.
        for r in [0.01, 0.2, 1.0, 5.0] {
            let rr = (r / f.height).powi(2);
            let p_ratio = f.p(r) / f.top;
            let fast_within = 1. - (1. + rr) * p_ratio;
            assert!((fast_within - f.within(r)).abs() < 1e-12);
        }
    }
}
