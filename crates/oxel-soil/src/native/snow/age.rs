//! What time does to snow that rests, and how new snow lies.
use super::{G, ICE, Snow, bonds::grown};

/// Resistance to settling in Pa s: `SETTLES (density/250) exp(0.1 cold + 0.023 density)`,
/// with cold in degrees below zero (Vionnet and others 2012, the model Crocus, eq. 7,
/// https://doi.org/10.5194/gmd-5-773-2012). Theirs is 7.6e6 and up to four times as much
/// for angular grains. This one and the pull below are fitted to snow of 105 kg/m³ at
/// -20 °C, which gained 3.3 kg/m³ in 45 hours by itself and 13.8 under 318 Pa (Schleef
/// and Loewe 2013, https://doi.org/10.3189/2013JoG12J076).
const SETTLES: f64 = 1.35e7;
/// How fast that grows with density, m³/kg.
pub const STIFFENS: f64 = 0.023;
/// Pull in Pa with which crystals round off and draw closer without any load.
const SHRINKS_PA: f64 = 95.;
/// Water makes it settle this much faster per share of volume (Crocus, eq. 8).
const WETTER: f64 = 60.;
/// Volume in m³/s that a grain gains in wet snow, plus so much per cube of the percent
/// of water by mass (Brun 1989, as used in Crocus).
const RIPENS: [f64; 2] = [1.28e-17, 4.22e-19];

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
    /// The same below other snow that weighs so many Pa.
    pub fn rest_under(&mut self, load_pa: f64, seconds: f64) {
        if !(seconds > 0. && self.swe > 0. && self.depth > 0.) {
            return;
        }
        self.bond = grown(self.bond, seconds, self.temperature);
        let density = self.density();
        let mean_load = load_pa + 0.5 * G * self.mass_per_area();
        let wet = 0.01 * self.wet_percent();
        let stiff = SETTLES
            * (density / 250.)
            * (-0.1 * self.temperature.min(0.) + STIFFENS * density).exp()
            / (1. + WETTER * wet);
        // Integrated with the growth of that resistance over the step.
        let pace = (mean_load + SHRINKS_PA) / stiff * seconds;
        let stiffens = 1. + STIFFENS * density;
        let keeps = (1. + stiffens * pace).powf(-1. / stiffens);
        let least = 1000. * self.swe / ICE;
        let keeps = keeps.max(least / self.depth).min(1.);
        self.depth *= keeps;
        self.pressed *= keeps;
        if self.liquid > 0. {
            let percent = 100. * self.liquid / (self.liquid + self.swe);
            let size = self.grain.max(super::GRAIN_M).powi(3) * std::f64::consts::FRAC_PI_6;
            let gains = (RIPENS[0] + RIPENS[1] * percent.powi(3)) * seconds;
            self.grain = ((size + gains) / std::f64::consts::FRAC_PI_6).cbrt();
        }
    }
}
