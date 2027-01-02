//! What moving costs a person, and how fast they choose to go. Metabolic W per kg of body mass.
use crate::person::nears;
use oxel_systems::{GRAVITY, params, params::unit};

params! {
    /// Metabolic power limits and reserve that shape walking, hiking and sprinting pace.
    #[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
    pub struct Effort {
        /// Standing metabolic power (Looney et al. 2019).
        pub standing: f64 = 1.44, "standing power" [0.5..=4.0, "W/kg", 0.05];
        /// Sustainable hiking power without hurry (Tobler 1993; Campbell et al. 2022).
        pub hiking: f64 = 9.8, "hiking power" [4.0..=20.0, "W/kg", 0.2];
        /// Downhill eccentric braking power absorbed comfortably by the legs.
        pub braking: f64 = 2.45, "downhill braking" [0.5..=8.0, "W/kg", 0.05];
        /// Critical power. Work above it consumes a finite reserve.
        pub lasting: f64 = 11.34, "sustainable power" [6.0..=25.0, "W/kg", 0.5];
        /// Anaerobic energy reserve above sustainable power.
        pub reserve: f64 = 396., "sprint reserve" [100.0..=2000., "J/kg", 20.];
        /// Extra sprint power available at the beginning of an all-out effort.
        pub extra: f64 = 24., "sprint burst" [5.0..=60.0, "W/kg", 1.];
        /// Fraction of the reserve usable at full power before the burst fades.
        pub fade: f64 = 0.2, "reserve fade" [0.05..=0.5, "", 0.05];
        /// Time constant for smoothing reported metabolic power.
        pub smooth_tau: f64 = 4., "power smoothing" [0.5..=15.0, "s", 0.5];
        /// How somebody tires over a long way.
        #[serde(skip)]
        pub tires: Tires = Tires::default(), "long runs";
    }
}
params! {
    /// How long hard work goes on, and what shows of it.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Tires {
        /// From a fresh start to the limit at the sustainable power.
        pub lasts: f64 = 1080., "to the limit in" [120.0..=7200., "s", 60.];
        /// Beyond this many times that power the limit comes no sooner.
        pub hardest: f64 = 1.15, "hardest that counts" [1.0..=2., "", 0.05];
        /// Share of it below which they recover.
        pub eases: f64 = 0.75, "recovers below" [0.2..=1., unit::PERCENT, 0.05];
        /// How long a rest takes for that.
        pub rests: f64 = 600., "recovers in" [30.0..=7200., "s", 30.];
        /// How long a rest takes to fill the reserve for a sprint.
        pub refills: f64 = 110., "sprint reserve back in" [10.0..=1200., "s", 10.];
        /// From this share of the way to the limit on they slow down.
        pub slows: f64 = 0.65, "slows down from" [0.0..=1.5, unit::PERCENT, 0.05];
        /// How much slower they get over as long again.
        pub slower: f64 = 0.23, "slows down by" [0.0..=0.5, unit::PERCENT, 0.01];
        /// The farthest past it that they get slower still.
        pub slowest: f64 = 1.35, "slowest after" [0.0..=2., unit::PERCENT, 0.05];
        /// Breaths of somebody who stands.
        pub breathes: f64 = 0.22, "breaths at rest" [0.05..=1., "1/s", 0.01];
        /// How many more at the sustainable power.
        pub pants: f64 = 0.49, "more breaths at work" [0.0..=2., "1/s", 0.01];
        /// Beyond this many times that power they breathe no quicker.
        pub quickest: f64 = 1.45, "quickest breath at" [1.0..=3., "", 0.05];
        /// How many more when they are spent.
        pub gasps: f64 = 0.16, "more breaths when spent" [0.0..=1., "1/s", 0.01];
        /// Two presses of the button within this time ask for a sprint.
        pub presses: f64 = 0.35, "double press within" [0.1..=1., "s", 0.05];
        /// Where a metre costs more than on a road they partly slow down and partly work harder,
        /// as far as the burst goes: at 0 they only slow down, at 100 % they keep the pace.
        pub digs: f64 = 0.6, "keeps the pace up" [0.0..=1., unit::PERCENT, 0.05];
        /// How much the last step counts when they judge what the ground takes. They find their
        /// pace over some steps, or it would swing.
        pub learns: f64 = 0.25, "learns from a step" [0.02..=1., unit::PERCENT, 0.01];
        /// How much more than the work of a comfortable descent the legs take up in a run.
        pub drops: f64 = 2., "brakes in a run" [1.0..=4., "", 0.1];
    }
}

/// What a metre of running costs on firm level ground, J/kg (Minetti et al. 2002).
const METRE: f64 = 3.6;

/// Work of muscles that shorten, over the energy they burn.
pub const MUSCLE: f64 = 0.25;

/// What the ground asks for besides the speed itself.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct Way {
    /// Rise over run along the way.
    pub grade: f64,
    /// Work in J per metre and kg that goes into the ground, lifted feet and the water.
    pub drag: f64,
    /// Carried mass over body mass.
    pub load: f64,
    /// Gravity over that of the Earth.
    pub weight: f64,
    /// How much more than on a floor. 0.3 on packed snow (Pandolf, Haisman and Goldman 1976).
    pub rough: f64,
}

/// Power of walking: Looney et al. 2019, equations for level ground and grade.
pub fn walking(v: f64, way: Way, e: &Effort) -> f64 {
    let g = 100. * way.grade.clamp(-0.6, 0.9);
    let slope = 0.34 * v * g * (1. - 1.05_f64.powf(1. - 1.1_f64.powf(g + 32.)));
    let level = 1.94 * v.powf(0.43) + 0.24 * v.powi(4);
    let level = level * (1. + way.rough);
    e.standing + ((level + slope) * way.weight.min(1.5) + way.drag * v / MUSCLE) * (1. + way.load)
}

/// Power of running: Minetti et al. 2002, cost per metre against grade.
pub fn running(v: f64, way: Way, e: &Effort) -> f64 {
    let i = way.grade.clamp(-0.45, 0.45);
    let cost = ((((155.4 * i - 30.4) * i - 43.3) * i + 46.3) * i + 19.5) * i + 3.6;
    e.standing
        + (cost * (1. + way.rough) * way.weight.min(1.5) + way.drag / MUSCLE) * v * (1. + way.load)
}

/// Power in deep water at `v` m/s: 23.2 ml of oxygen per kg and minute to tread (van Duijn et al.
/// 2021), and 2.56 l/min for men of 78.5 kg in clothes at 0.4 m/s (Barwood et al. 2016).
pub(crate) fn swimming(v: f64, flat: f64, e: &Effort) -> f64 {
    const OXYGEN: f64 = 0.349;
    let still = 23.2 * OXYGEN;
    let gone = e.standing + (2.56e3 / 78.5 * OXYGEN - e.standing) / 0.4 * v;
    still + (gone.max(0.6 * still) - still) * flat
}

/// The fastest speed up to `most` that stays within `power`.
fn within(power: f64, most: f64, cost: impl Fn(f64) -> f64) -> f64 {
    if cost(most) <= power {
        return most;
    }
    let (mut low, mut high) = (0., most);
    for _ in 0..24 {
        let mid = 0.5 * (low + high);
        if cost(mid) <= power {
            low = mid
        } else {
            high = mid
        }
    }
    low
}

/// As much of `most` as the legs brake with `power` on the way down.
fn descent(most: f64, way: Way, power: f64) -> f64 {
    let down = GRAVITY * way.weight * -way.grade;
    if down * most > power {
        power / down
    } else {
        most
    }
}
/// Speed a person walks at who would do `most` where nothing hinders them.
pub fn stroll(most: f64, way: Way, e: &Effort) -> f64 {
    let most = descent(most, way, e.braking);
    // Hard going slows people long before it is all they can do.
    let hard = within(e.hiking, 4., |v| walking(v, way, e));
    if most <= 0. || hard <= 0. {
        0.
    } else {
        (most.powi(-4) + hard.powi(-4)).powf(-0.25)
    }
}

impl Effort {
    /// Critical speed on a level, firm surface in the absence of drag (m/s).
    pub fn critical(&self) -> f64 {
        (self.lasting - self.standing) / METRE
    }
}

/// A held input travels with its pace: the host can miss both edges of a double press.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(into = "u8", try_from = "u8")]
pub enum Run {
    #[default]
    Walk,
    Distance,
    Sprint,
}

impl From<Run> for u8 {
    fn from(mode: Run) -> Self {
        mode as Self
    }
}
impl TryFrom<u8> for Run {
    type Error = &'static str;
    fn try_from(mode: u8) -> Result<Self, Self::Error> {
        match mode {
            0 => Ok(Self::Walk),
            1 => Ok(Self::Distance),
            2 => Ok(Self::Sprint),
            _ => Err("unknown run mode"),
        }
    }
}

/// Long hard efforts use up the ability to sustain a pace, even with the sprint reserve untouched.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Exertion {
    /// Accumulated hard work, in multiples of the time to exhaustion at CS.
    strain: f64,
    /// Breaths, integrated rather than multiplying a new rate by the whole run.
    phase: f64,
    /// Time of the last press of the run button in the person's own clock.
    pressed: Option<f64>,
    /// Holding run paces the effort. A double press asks for a sprint.
    held: bool,
    sprint: bool,
}

impl Exertion {
    pub(crate) fn button(&mut self, held: bool, tapped: bool, now: f64, how: &Tires) {
        if tapped || (held && !self.held) {
            self.sprint = self.pressed.is_some_and(|last| now - last <= how.presses);
            self.pressed = (!self.sprint).then_some(now);
        }
        self.held = held;
    }

    pub(crate) fn mode(self) -> Run {
        if !self.held {
            Run::Walk
        } else if self.sprint {
            Run::Sprint
        } else {
            Run::Distance
        }
    }

    pub(crate) fn request(&mut self, mode: Run) {
        self.held = mode != Run::Walk;
        self.sprint = mode == Run::Sprint;
        self.pressed = None;
    }

    pub(crate) fn advance(&mut self, wind: Wind, e: &Effort, dt: f64) {
        let effort = wind.intensity(e);
        let how = &e.tires;
        let hard = effort.min(how.hardest).powi(7);
        let rest = (1. - effort / how.eases).max(0.);
        let strain = self.strain + dt * hard / how.lasts;
        self.strain = (strain * (-dt * rest / how.rests).exp()).min(2.);
        let breaths =
            how.breathes + how.pants * effort.min(how.quickest) + how.gasps * self.fatigue(wind);
        self.phase = (self.phase + breaths * dt).fract();
    }

    pub(crate) fn breath(self) -> f64 {
        (std::f64::consts::TAU * self.phase).sin()
    }

    pub(crate) fn fatigue(self, wind: Wind) -> f64 {
        (1. - wind.left).max(self.strain.min(1.))
    }

    /// Share of the pace that is left after prolonged running.
    pub(crate) fn endurance(self, how: &Tires) -> f64 {
        1. - how.slower * (self.strain - how.slows).clamp(0., how.slowest)
    }

    pub(crate) fn valid(self, now: f64) -> bool {
        (0. ..=2.).contains(&self.strain)
            && (0. ..1.).contains(&self.phase)
            && self.pressed.is_none_or(|t| (0. ..=now).contains(&t))
    }
}

/// How much is left in the legs.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Wind {
    /// 1 fresh, 0 spent.
    pub left: f64,
    /// Smoothed power.
    pub power: f64,
}
impl Default for Wind {
    fn default() -> Self {
        Self {
            left: 1.,
            power: Effort::default().standing,
        }
    }
}
impl Wind {
    pub(crate) fn spend(&mut self, power: f64, dt: f64, e: &Effort) {
        self.power += (power - self.power) * nears(dt, e.smooth_tau);
        let over = power - e.lasting;
        if over > 0. {
            // On level ground every metre above critical speed costs METRE.
            self.left = (self.left - over * dt / e.reserve).max(0.);
        } else {
            // Recovery slows both near critical power and as the store fills.
            let rest = -over / (e.lasting - e.standing);
            self.left += (1. - self.left) * nears(dt * rest, e.tires.refills);
        }
    }
    pub(crate) fn intensity(self, e: &Effort) -> f64 {
        ((self.power - e.standing) / (e.lasting - e.standing)).max(0.)
    }
    /// Speed a person runs at who would do `most` when fresh.
    pub fn run(&self, most: f64, way: Way, e: &Effort) -> f64 {
        // Match the effort of a flat run at that speed, and work harder while they have the
        // reserve.
        let cost = (running(1., way, e) - e.standing).max(METRE);
        let fresh = METRE * most * (cost / METRE).powf(e.tires.digs);
        let critical = e.lasting - e.standing;
        let reserve = (self.left / (1. - e.fade)).min(1.);
        let extra = (fresh - critical).clamp(0., e.extra);
        let power = fresh.min(critical + extra * reserve * reserve.sqrt());
        // A cheap descent does not restore sprint power or the ability to brake every step.
        descent(most, way, e.tires.drops * e.braking).min(power / cost)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const FLAT: Way = Way {
        grade: 0.,
        drag: 0.,
        load: 0.,
        weight: 1.,
        rough: 0.,
    };

    #[test]
    fn a_sprint_ends_and_comes_back_after_a_rest() {
        let mut wind = Wind::default();
        let fresh = wind.run(6., FLAT, &Effort::default());
        assert_eq!(fresh, 6.);
        for _ in 0..240 {
            let v = wind.run(6., FLAT, &Effort::default());
            wind.spend(running(v, FLAT, &Effort::default()), 1., &Effort::default());
        }
        let tired = wind.run(6., FLAT, &Effort::default());
        assert!(
            (2.7..2.9).contains(&tired),
            "{tired} m/s after four minutes"
        );
        for _ in 0..300 {
            wind.spend(Effort::default().standing, 1., &Effort::default());
        }
        assert_eq!(wind.run(6., FLAT, &Effort::default()), 6.);
    }
    #[test]
    fn a_descent_does_not_grant_another_sprint() {
        let tired = Wind {
            left: 0.,
            power: 11.34,
        };
        let downhill = Way {
            grade: -0.2,
            ..FLAT
        };
        assert!(tired.run(5.8, downhill, &Effort::default()) <= Effort::default().critical());
        assert!(Wind::default().run(5.8, downhill, &Effort::default()) < 3.);
    }
    #[test]
    fn hills_and_snow_slow_a_walk_and_the_flat_does_not() {
        assert!((1.4..1.5).contains(&stroll(1.5, FLAT, &Effort::default())));
        let up = stroll(1.5, Way { grade: 0.3, ..FLAT }, &Effort::default());
        assert!((0.4..0.7).contains(&up), "{up}");
        assert!(stroll(1.5, Way { drag: 1.5, ..FLAT }, &Effort::default()) < 1.);
    }

    #[test]
    fn a_distance_run_gives_way_to_a_jog() {
        let e = Effort::default();
        let flat = Way {
            weight: 1.,
            ..Way::default()
        };
        let mut results = Vec::new();
        for hz in [30, 60, 144] {
            let mut effort = Exertion::default();
            let mut wind = Wind::default();
            let dt = 1. / f64::from(hz);
            let mut speed = 0.;
            let mut distance = 0.;
            for i in 0..1800 * hz {
                speed = wind.run(e.critical() + 0.07, flat, &Effort::default())
                    * effort.endurance(&e.tires);
                distance += speed * dt;
                wind.spend(
                    running(speed, flat, &Effort::default()),
                    dt,
                    &Effort::default(),
                );
                effort.advance(wind, &e, dt);
                if i == 120 * hz {
                    assert!((2.70..2.90).contains(&speed));
                }
            }
            eprintln!("{hz} Hz {distance:.1} m in half an hour, {speed:.2} m/s at the end");
            assert!((2.1..2.57).contains(&speed));
            results.push(distance);
        }
        assert!(results.iter().all(|&d| (d - results[0]).abs() < 0.2));
    }
}
