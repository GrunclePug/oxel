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
        /// Highest metabolic power that lasts indefinitely.
        pub lasting: f64 = 13., "sustainable power" [6.0..=25.0, "W/kg", 0.5];
        /// Anaerobic energy reserve above sustainable power.
        pub reserve: f64 = 720., "sprint reserve" [100.0..=2000., "J/kg", 20.];
        /// Extra sprint power available while the reserve is above the fade threshold.
        pub extra: f64 = 24., "sprint burst" [5.0..=60.0, "W/kg", 1.];
        /// Reserve fraction below which sprint burst fades smoothly.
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
    e.standing + (cost * way.weight.min(1.5) + way.drag / MUSCLE) * v * (1. + way.load)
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
/// Speed a person walks at using live metabolic settings.
pub fn stroll_with(most: f64, way: Way, e: &Effort) -> f64 {
    let down = GRAVITY * way.weight * -way.grade;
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
        // Rest fills the reserve again at about half the pace at which hard work
        // empties it (Skiba et al. 2012).
        let rate = if over > 0. { over } else { 0.5 * over };
        self.left = (self.left - rate * dt / e.reserve).clamp(0., 1.);
    }
    /// Speed a person runs at who would do `most` when fresh.
    pub fn run(&self, most: f64, way: Way) -> f64 {
        self.run_with(most, way, &Effort::default())
    }
    pub fn run_with(&self, most: f64, way: Way, e: &Effort) -> f64 {
        // The last fifth of the reserve fades instead of ending at once.
        let extra = e.extra * (self.left / e.fade).min(1.);
        within(e.lasting + extra, most, |v| running_with(v, way, e))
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
            (3.0..4.0).contains(&tired),
            "{tired} m/s after four minutes"
        );
        for _ in 0..300 {
            wind.spend(Effort::default().standing, 1.);
        }
        assert_eq!(wind.run(6., FLAT), 6.);
    }
    #[test]
    fn hills_and_snow_slow_a_walk_and_the_flat_does_not() {
        assert!((1.4..1.5).contains(&stroll(1.5, FLAT)));
        let up = stroll(1.5, Way { grade: 0.3, ..FLAT });
        assert!((0.4..0.7).contains(&up), "{up}");
        assert!(stroll(1.5, Way { drag: 1.5, ..FLAT }) < 1.);
    }
}
