//! Snow that leaves the ground: which wind lifts it, and what a tear leaves of it.
use super::{G, GRAIN_M, ICE, Snow, bonds::SnowBondParams};

oxel_systems::params! {
    /// Wind entrainment and wheel-throw breakup parameters for snow.
    #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct SnowLoftParams {
        /// Bagnold friction-speed coefficient for drifting ice grains (Clifton et al. 2006).
        pub rolls: f64 = 0.18, "snow drift Bagnold factor" [0.05..=0.5, "", 0.01];
        /// Reference cold air density for snow lofting, kg/m³.
        pub air_kg_m3: f64 = 1.3, "snow loft air density" [0.8..=1.6, "kg/m³", 0.05];
        /// Hardness-to-friction-speed divisor for bonded snow (Liston et al. 2007), Pa·s/m.
        pub holds_on: f64 = 267e3, "snow hardness drag scale" [50e3..=1e6, "Pa·s/m", 5e3];
        /// Temperature above which snow clings into balls (Steinkogler et al. 2015), °C.
        pub clings_c: f64 = -1., "snow clinging temp" [-5.0..=0.0, "°C", 0.1];
        /// Temperature transition width for snow clinging, °C.
        pub clings_over: f64 = 0.2, "snow clinging span" [0.05..=2.0, "°C", 0.05];
        /// Typical snowball diameter formed by warm clinging snow, m.
        pub balls_m: f64 = 0.025, "warm snowball size" [0.005..=0.1, "m", 0.005];
        /// Share of loose thrown snow shattered into suspended fine grains.
        pub chips: f64 = 0.1, "thrown snow fine share" [0.0..=0.5, "", 0.02];
        /// Characteristic thrown snow lump size at unit aerodynamic pull, m.
        pub lumps_m: f64 = 0.02, "thrown snow lump scale" [0.005..=0.1, "m", 0.005];
        /// Diameter of fine drifting snow grains (Clifton et al. 2006), m.
        pub hangs_m: f64 = 0.15e-3, "drifting grain diameter" [0.05e-3..=0.5e-3, "m", 0.01e-3];
    }
}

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
        self.dry_with(&SnowLoftParams::default())
    }

    /// Dryness share using caller-supplied snow-loft parameters.
    pub fn dry_with(&self, p: &SnowLoftParams) -> f64 {
        if self.liquid > 0. {
            return 0.;
        }
        (0.5 - (self.temperature - p.clings_c) / p.clings_over).clamp(0., 1.)
    }

    /// Friction speed of the wind in m/s from which this snow drifts.
    pub fn drifts_at(&self) -> f64 {
        self.drifts_at_with(&SnowLoftParams::default(), &SnowBondParams::default())
    }

    /// Threshold friction speed using caller-supplied snow loft and bond parameters, m/s.
    pub fn drifts_at_with(&self, p: &SnowLoftParams, bonds: &SnowBondParams) -> f64 {
        let grains = p.rolls * (ICE * G * self.grain.max(GRAIN_M) / p.air_kg_m3).sqrt();
        // Cold snow drifts sooner, and snow with water in it needs 9.9 m/s where dry snow
        // needs 7.7 (Li and Pomeroy 1997, eq. 3 and abstract).
        let t = self.temperature.clamp(-27., 0.);
        let warm = (9.43 + 0.18 * t + 0.0033 * t * t) / 7.7;
        let factor = if self.liquid > 0. {
            warm.max(9.9 / 7.7)
        } else {
            warm
        };
        (grains + self.hardness_with(bonds) / p.holds_on) * factor
    }

    /// What is left of it when something throws it at a speed in m/s. It comes apart where
    /// the air pulls harder than it holds together. So new snow smokes, settled snow
    /// flies in lumps, and wet snow makes balls. A road blower that lets settled snow go
    /// at 20 m/s throws lumps too (Shimoda and Sato 1969).
    pub fn torn(&self, speed: f64) -> Torn {
        self.torn_with(
            speed,
            &SnowLoftParams::default(),
            &SnowBondParams::default(),
        )
    }

    /// Aerodynamic breakup of thrown snow using caller-supplied loft and bond parameters.
    pub fn torn_with(&self, speed: f64, p: &SnowLoftParams, bonds: &SnowBondParams) -> Torn {
        let pull = 0.5 * p.air_kg_m3 * speed * speed;
        let holds = self.clump_pa_with(bonds) / pull.max(f64::MIN_POSITIVE);
        let grain = self.grain.max(GRAIN_M);
        let dry = self.dry_with(p);
        // Coarse grains fall like sand and only their chips hang.
        let fine = -(-1. / holds).exp_m1() * (GRAIN_M / grain).powi(2);
        let lump = (p.lumps_m * holds * holds)
            .max(grain)
            .max((1. - dry) * p.balls_m);
        Torn {
            dust: dry * p.chips * fine,
            grain: p.hangs_m,
            lump,
            clings: dry < 0.5,
        }
    }
}
