//! What time does to snow that rests, and how new snow lies.
use super::{
    G, ICE, Snow,
    bonds::{SnowBondParams, grown_with},
};

oxel_systems::params! {
    /// Snowpack viscous settling and wet grain coarsening parameters (Crocus, Vionnet et al. 2012).
    #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct SnowAgeParams {
        /// Base viscosity for snow settling at 250 kg/m³ (Schleef & Loewe 2013), Pa s.
        pub settles_pa_s: f64 = 1.35e7, "snow settling viscosity" [2e6..=5e7, "Pa s", 5e5];
        /// Metamorphic sintering stress pulling grains closer without external load, Pa.
        pub shrinks_pa: f64 = 95., "snow sintering stress" [10.0..=300.0, "Pa", 5.0];
        /// Viscosity reduction factor per liquid water volume fraction (Crocus eq. 8).
        pub wetter: f64 = 60., "wet snow settling boost" [10.0..=200.0, "", 5.0];
        /// Baseline wet grain volume growth rate (Brun 1989), m³/s.
        pub ripen_base: f64 = 1.28e-17, "wet grain base growth" [1e-18..=1e-16, "m³/s", 1e-18];
        /// Liquid-cubed wet grain volume growth coefficient (Brun 1989), m³/s.
        pub ripen_wet: f64 = 4.22e-19, "wet grain water growth" [1e-20..=5e-18, "m³/s", 5e-20];
    }
}

/// How fast settling viscosity grows with density, m³/kg.
pub const STIFFENS: f64 = 0.023;

/// Density of new snow in kg/m³ by air temperature in °C and wind in m/s (Pahaut 1976 at
/// Col de Porte, in Vionnet and others 2012, eq. 1).
pub fn new_density(celsius: f64, wind_mps: f64) -> f64 {
    (109. + 6. * celsius.min(2.) + 26. * wind_mps.max(0.).sqrt()).max(50.)
}

impl Snow {
    /// Let it rest for some seconds at its temperature. Bonds grow, its own weight
    /// presses it together and wet grains grow. One long step comes out like many
    /// short ones as long as its density changes little.
    pub fn rest(&mut self, seconds: f64) {
        self.rest_under(0., seconds);
    }
    /// Rest with caller-supplied snow ageing and bond parameters.
    pub fn rest_with(&mut self, seconds: f64, age: &SnowAgeParams, bonds: &SnowBondParams) {
        self.rest_under_with(0., seconds, age, bonds);
    }
    /// The same below other snow that weighs so many Pa.
    pub fn rest_under(&mut self, load_pa: f64, seconds: f64) {
        self.rest_under_with(
            load_pa,
            seconds,
            &SnowAgeParams::default(),
            &SnowBondParams::default(),
        );
    }
    /// Rest below overburden using caller-supplied snow ageing and bond parameters.
    pub fn rest_under_with(
        &mut self,
        load_pa: f64,
        seconds: f64,
        p: &SnowAgeParams,
        bonds: &SnowBondParams,
    ) {
        if !(seconds > 0. && self.swe > 0. && self.depth > 0.) {
            return;
        }
        self.bond = grown_with(self.bond, seconds, self.temperature, bonds);
        let density = self.density();
        let mean_load = load_pa + 0.5 * G * self.mass_per_area();
        let wet = 0.01 * self.wet_percent();
        let stiff = p.settles_pa_s
            * (density / 250.)
            * (-0.1 * self.temperature.min(0.) + STIFFENS * density).exp()
            / (1. + p.wetter * wet);
        // Integrated with the growth of that resistance over the step.
        let pace = (mean_load + p.shrinks_pa) / stiff * seconds;
        let stiffens = 1. + STIFFENS * density;
        let keeps = (1. + stiffens * pace).powf(-1. / stiffens);
        let least = 1000. * self.swe / ICE;
        let keeps = keeps.max(least / self.depth).min(1.);
        self.depth *= keeps;
        self.pressed *= keeps;
        if self.liquid > 0. {
            let percent = 100. * self.liquid / (self.liquid + self.swe);
            let size = self.grain.max(super::GRAIN_M).powi(3) * std::f64::consts::FRAC_PI_6;
            let gains = (p.ripen_base + p.ripen_wet * percent.powi(3)) * seconds;
            self.grain = ((size + gains) / std::f64::consts::FRAC_PI_6).cbrt();
        }
    }
}
