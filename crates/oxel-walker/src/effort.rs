//! What moving costs a person, and how fast they choose to go for it. Powers are
//! metabolic, in W per kg of body mass.
use oxel_systems::{GRAVITY, params};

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
    }
}

/// Work of muscles that shorten, over the energy they burn.
pub const MUSCLE: f64 = 0.25;

/// What the ground asks for besides the speed itself.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct Way {
    /// Rise over run along the way.
    pub grade: f64,
    /// Work in J per metre and kg of body mass that goes into the ground, into
    /// lifting the feet out of their holes and into the water.
    pub drag: f64,
    /// Carried mass over body mass.
    pub load: f64,
    /// Gravity over that of the Earth.
    pub weight: f64,
    /// How much more it takes than on a floor, whatever the depth. 0.3 on packed
    /// snow (Pandolf, Haisman and Goldman 1976).
    pub rough: f64,
}

/// Power of walking: Looney et al. 2019, equations for level ground and grade.
pub fn walking(v: f64, way: Way) -> f64 {
    walking_with(v, way, &Effort::default())
}
/// Power of walking using live metabolic settings.
pub fn walking_with(v: f64, way: Way, e: &Effort) -> f64 {
    let g = 100. * way.grade.clamp(-0.6, 0.9);
    let slope = 0.34 * v * g * (1. - 1.05_f64.powf(1. - 1.1_f64.powf(g + 32.)));
    let level = 1.94 * v.powf(0.43) + 0.24 * v.powi(4);
    let level = level * (1. + way.rough);
    e.standing + ((level + slope) * way.weight.min(1.5) + way.drag * v / MUSCLE) * (1. + way.load)
}

/// Power of running: Minetti et al. 2002, cost per metre against grade.
pub fn running(v: f64, way: Way) -> f64 {
    running_with(v, way, &Effort::default())
}
/// Power of running using live metabolic settings.
pub fn running_with(v: f64, way: Way, e: &Effort) -> f64 {
    let i = way.grade.clamp(-0.45, 0.45);
    let cost = ((((155.4 * i - 30.4) * i - 43.3) * i + 46.3) * i + 19.5) * i + 3.6;
    e.standing
        + (cost * (1. + way.rough) * way.weight.min(1.5) + way.drag / MUSCLE) * v * (1. + way.load)
}

/// Power in deep water at `v` m/s through it. Somebody who treads water in the
/// cheapest of four ways takes 23.2 ml of oxygen per kg and minute (van Duijn et
/// al. 2021, Front Physiol 12). Men of 78.5 kg in clothes take 2.56 l/min at
/// 0.4 m/s (Barwood et al. 2016), and a metre costs about the same at any pace.
pub fn swimming(v: f64, flat: f64) -> f64 {
    swimming_with(v, flat, &Effort::default())
}
/// Power in deep water using live metabolic settings.
pub fn swimming_with(v: f64, flat: f64, e: &Effort) -> f64 {
    const OXYGEN: f64 = 0.349;
    let still = 23.2 * OXYGEN;
    let standing = e.standing;
    let gone = standing + (2.56e3 / 78.5 * OXYGEN - standing) / 0.4 * v;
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

/// Speed a person walks at who would do `most` where nothing hinders them.
pub fn stroll(most: f64, way: Way) -> f64 {
    stroll_with(most, way, &Effort::default())
}
/// Work that the legs take up on the way down, J/kg for each metre along it.
fn descent(way: Way) -> f64 {
    GRAVITY * way.weight * -way.grade
}
/// Speed a person walks at using live metabolic settings.
pub fn stroll_with(most: f64, way: Way, e: &Effort) -> f64 {
    let down = descent(way);
    let most = if down * most > e.braking {
        e.braking / down
    } else {
        most
    };
    // Hard going slows people long before it is all they can do.
    let hard = within(e.hiking, 4., |v| walking_with(v, way, e));
    if most <= 0. || hard <= 0. {
        0.
    } else {
        (most.powi(-4) + hard.powi(-4)).powf(-0.25)
    }
}

impl Effort {
    /// Critical speed on a level, firm surface in the absence of drag (m/s).
    pub fn critical(&self) -> f64 {
        (self.lasting - self.standing) / 3.6
    }
}

/// A held input travels with its requested pace. The host can miss
/// both edges of a double press between successive pictures.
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
        match mode {
            Run::Walk => 0,
            Run::Distance => 1,
            Run::Sprint => 2,
        }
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

/// A critical speed describes the last minutes of an all-out test. It is
/// not a speed that lasts all day. Long hard efforts gradually use up the
/// ability to sustain that pace, even when the sprint reserve is untouched.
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
    pub(crate) fn button(&mut self, held: bool, tapped: bool, now: f64) {
        if tapped || (held && !self.held) {
            self.sprint = self.pressed.is_some_and(|last| now - last <= 0.35);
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
        // About 18 minutes to the limit at critical speed. At 85% the
        // corresponding duration is nearly an hour. Ease up to recover.
        let hard = effort.min(1.15).powi(7);
        let rest = (1. - effort / 0.75).max(0.);
        self.strain = ((self.strain + dt * hard / 1080.) * (-dt * rest / 600.).exp()).min(2.);
        let breaths = 0.22 + 0.49 * effort.min(1.45) + 0.16 * self.fatigue(wind);
        self.phase = (self.phase + breaths * dt).fract();
    }

    pub(crate) fn breath(self) -> f64 {
        (std::f64::consts::TAU * self.phase).sin()
    }

    pub(crate) fn fatigue(self, wind: Wind) -> f64 {
        (1. - wind.left).max(self.strain.min(1.))
    }

    /// Fall back towards a jog after prolonged running. Only the last part
    /// of a hard effort affects the pace chosen, so starting stays responsive.
    pub(crate) fn endurance(self) -> f64 {
        1. - 0.23 * (self.strain - 0.65).clamp(0., 1.35)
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
    pub fn spend(&mut self, power: f64, dt: f64) {
        self.spend_with(power, dt, &Effort::default());
    }
    pub fn spend_with(&mut self, power: f64, dt: f64, e: &Effort) {
        self.power += (power - self.power) * -(-dt / e.smooth_tau).exp_m1();
        let over = power - e.lasting;
        if over > 0. {
            // On level ground every metre above critical speed costs 3.6 J/kg.
            self.left = (self.left - over * dt / e.reserve).max(0.);
        } else {
            // Recovery slows both near critical power and as the store fills.
            let rest = -over / (e.lasting - e.standing);
            self.left += (1. - self.left) * -(-dt * rest / 110.).exp_m1();
        }
    }
    pub(crate) fn intensity(self, e: &Effort) -> f64 {
        ((self.power - e.standing) / (e.lasting - e.standing)).max(0.)
    }
    /// Speed a person runs at who would do `most` when fresh.
    pub fn run(&self, most: f64, way: Way) -> f64 {
        self.run_with(most, way, &Effort::default())
    }
    pub fn run_with(&self, most: f64, way: Way, e: &Effort) -> f64 {
        // Match the effort of a flat run at the requested speed. Steep
        // grades, a load, soft ground and water all use part of that budget.
        let fresh = 3.6 * most;
        let critical = e.lasting - e.standing;
        let reserve = (self.left / (1. - e.fade)).min(1.);
        let extra = (fresh - critical).clamp(0., e.extra);
        let power = fresh.min(critical + extra * reserve * reserve.sqrt());
        let cost = running_with(1., way, e) - e.standing;
        // A downhill discount in oxygen cost does not restore sprint
        // power or the ability to brake every step. At speed allow twice
        // the eccentric work of a comfortable downhill walk.
        let downhill = descent(way);
        let limit = if downhill * most > 2. * e.braking {
            2. * e.braking / downhill
        } else {
            most
        };
        limit.min(power / cost.max(3.6))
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
        let fresh = wind.run(6., FLAT);
        assert_eq!(fresh, 6.);
        for _ in 0..240 {
            let v = wind.run(6., FLAT);
            wind.spend(running(v, FLAT), 1.);
        }
        let tired = wind.run(6., FLAT);
        assert!(
            (2.7..2.9).contains(&tired),
            "{tired} m/s after four minutes"
        );
        for _ in 0..300 {
            wind.spend(Effort::default().standing, 1.);
        }
        assert_eq!(wind.run(6., FLAT), 6.);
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
        assert!(tired.run(5.8, downhill) <= Effort::default().critical());
        assert!(Wind::default().run(5.8, downhill) < 3.);
    }
    #[test]
    fn hills_and_snow_slow_a_walk_and_the_flat_does_not() {
        assert!((1.4..1.5).contains(&stroll(1.5, FLAT)));
        let up = stroll(1.5, Way { grade: 0.3, ..FLAT });
        assert!((0.4..0.7).contains(&up), "{up}");
        assert!(stroll(1.5, Way { drag: 1.5, ..FLAT }) < 1.);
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
                speed = wind.run(e.critical() + 0.07, flat) * effort.endurance();
                distance += speed * dt;
                wind.spend(running(speed, flat), dt);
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
