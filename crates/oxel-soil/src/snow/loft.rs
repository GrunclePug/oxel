//! Snow that leaves the ground: which wind lifts it, and what a tear leaves of it.
use super::{G, GRAIN_M, ICE, Snow};

/// Friction speed in m/s at which air moves grains of ice: this times the square root of
/// `ICE g d / air` (Bagnold's form, fitted by Clifton and others 2006 to nine kinds of
/// snow in a wind tunnel, https://doi.org/10.3189/172756506781828430).
const ROLLS: f64 = 0.18;
const AIR_KG_M3: f64 = 1.3;
/// Hard snow holds on. Kotlyakov's fit, in Liston and others 2007: so many Pa of hardness
/// need one m/s more, https://doi.org/10.3189/172756507782202865.
const HOLDS_ON: f64 = 267e3;

/// Snow at or above this temperature in °C clings together and makes balls, and below it
/// stays fine however long it tumbles (Steinkogler and others 2015,
/// https://doi.org/10.1002/2014JF003294).
const CLINGS_C: f64 = -1.;
/// Width in °C over which that changes in one lump. Their thermometer was good to 0.1.
const CLINGS_OVER: f64 = 0.2;
/// Balls that clinging snow makes, m. Theirs measured 1 to 4 cm without visible water.
const BALLS_M: f64 = 0.025;
/// Share of loose snow that is single grains after a lug threw it. Drifting snow has this
/// size, but nobody weighed the smoke behind a tyre, so a tenth is an estimate.
const CHIPS: f64 = 0.1;
/// Lumps in m of snow that the air can just pull apart. The depth of a lug, which is an
/// estimate as well.
const LUMPS_M: f64 = 0.02;

/// Grains that drift, whatever lies on the ground: 0.10 to 0.18 mm (Clifton, table 3).
const HANGS_M: f64 = 0.15e-3;

/// What a tear makes of snow.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Torn {
    /// Share of its mass that ends as single grains, small enough to hang in the air.
    pub dust: f64,
    /// Diameter of those grains, m.
    pub grain: f64,
    /// Largest lumps that hold together, m.
    pub lump: f64,
    /// Whether it makes balls instead of coming apart.
    pub clings: bool,
}

impl Snow {
    /// How dry it is to the touch, 0 for snow that clings together.
    pub fn dry(&self) -> f64 {
        if self.liquid > 0. {
            return 0.;
        }
        (0.5 - (self.temperature - CLINGS_C) / CLINGS_OVER).clamp(0., 1.)
    }

    /// Friction speed of the wind in m/s from which this snow drifts.
    pub fn drifts_at(&self) -> f64 {
        let grains = ROLLS * (ICE * G * self.grain.max(GRAIN_M) / AIR_KG_M3).sqrt();
        // Cold snow drifts sooner, and snow with water in it needs 9.9 m/s where dry snow
        // needs 7.7 (Li and Pomeroy 1997, eq. 3 and abstract).
        let t = self.temperature.clamp(-27., 0.);
        let warm = (9.43 + 0.18 * t + 0.0033 * t * t) / 7.7;
        let wet = if self.liquid > 0. { 9.9 / 7.7 } else { 1. };
        (grains + self.hardness() / HOLDS_ON) * warm.max(wet)
    }

    /// What is left of it when something throws it at a speed in m/s. It comes apart where
    /// the air pulls harder than it holds together. So new snow smokes, settled snow
    /// flies in lumps, and wet snow makes balls. A road blower that lets settled snow go
    /// at 20 m/s throws lumps too (Shimoda and Sato 1969).
    pub fn torn(&self, speed: f64) -> Torn {
        let pull = 0.5 * AIR_KG_M3 * speed * speed;
        let holds = self.clump_pa() / pull.max(f64::MIN_POSITIVE);
        let grain = self.grain.max(GRAIN_M);
        let dry = self.dry();
        // Coarse grains fall like sand and only their chips hang.
        let fine = -(-1. / holds).exp_m1() * (GRAIN_M / grain).powi(2);
        let lump = (LUMPS_M * holds * holds)
            .max(grain)
            .max((1. - dry) * BALLS_M);
        Torn {
            dust: dry * CHIPS * fine,
            grain: HANGS_M,
            lump,
            clings: dry < 0.5,
        }
    }
}
