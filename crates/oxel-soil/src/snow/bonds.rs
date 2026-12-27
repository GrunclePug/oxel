//! Bonds between the grains of snow: how they grow while it rests, and what they hold.
use super::{ICE, Snow};
use std::sync::LazyLock;

oxel_systems::params! {
    /// Snow sintering, hardness and tensile bond parameters (Abele 1970, 1990; Yamanoi & Endo 2002).
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct SnowBondParams {
        /// Bearing pressure breaking well-bonded 300 kg/m³ snow (Abele 1970), Pa.
        pub holds_pa: f64 = 60e3, "bonded snow strength" [10e3..=200e3, "Pa", 2e3];
        /// Density exponent of bonded snow bearing strength.
        pub denser: f64 = 5., "snow strength density power" [2.0..=8.0, "", 0.1];
        /// Reference density for `holds_pa`, kg/m³.
        pub plates_kg_m3: f64 = 300., "reference bond density" [150.0..=500.0, "kg/m³", 10.0];
        /// Strength multiplier of warm bonds near -1 °C relative to -10 °C (Abele & Gow 1976).
        pub warm: f64 = 0.25, "warm snow bond factor" [0.05..=1.0, "", 0.05];
        /// Exponential weakening per volume percent of liquid water (Yamanoi & Endo 2002).
        pub wet: f64 = 0.235, "wet snow bond decay" [0.05..=1.0, "", 0.01];
        /// Strength factor of coarse melt-freeze grains relative to fine snow.
        pub coarse: f64 = 0.53, "coarse snow bond factor" [0.1..=1.0, "", 0.02];
        /// Grain size ratio at which snow counts as fully coarse.
        pub coarse_at: f64 = 4., "coarse grain ratio" [1.5..=10.0, "", 0.5];
        /// Unbonded crystal interlocking prefactor (van Herwijnen & Miller 2013), Pa.
        pub hooks_pa: f64 = 56., "crystal interlock base" [5.0..=300.0, "Pa", 5.0];
        /// Exponential density rate of crystal interlocking, m³/kg.
        pub hooks_denser: f64 = 0.009, "crystal interlock density rate" [0.002..=0.02, "m³/kg", 0.001];
        /// Tensile strength scale over `(density / ice)^2.39` (Jamieson & Johnston 1990), Pa.
        pub pulls_pa: f64 = 79_700., "snow tensile scale" [10e3..=200e3, "Pa", 1e3];
        /// Share of compressive interlock strength retained in tension.
        pub unhooks: f64 = 0.09, "interlock tensile share" [0.01..=0.5, "", 0.01];
        /// Time exponent of sintering bond growth (Abele 1990).
        pub grows: f64 = 0.34, "sintering time power" [0.1..=0.7, "", 0.02];
        /// Equivalent sintering age of freshly disturbed snow (Jellinek 1959), s.
        pub at_once_s: f64 = 1600., "initial bond age" [100.0..=10_000.0, "s", 100.0];
        /// Arrhenius activation temperature for snow sintering (Abele 1990), K.
        pub cold_k: f64 = 11_500., "sintering activation K" [4000.0..=20_000.0, "K", 500.0];
    }
}

/// Seconds after which snow at -12 °C counts as fully bonded, two weeks.
const GROWN_S: f64 = 14. * 86_400.;

/// Share of the strength of full bonds that just broken snow has.
pub fn broken() -> f64 {
    static BROKEN: LazyLock<f64> = LazyLock::new(|| broken_with(&SnowBondParams::default()));
    *BROKEN
}

/// Share of the strength of full bonds that just broken snow has, using caller-supplied bond parameters.
pub fn broken_with(p: &SnowBondParams) -> f64 {
    (p.at_once_s / GROWN_S).powf(p.grows)
}

/// Bonds after some more seconds of rest at a temperature in °C.
pub fn grown(bond: f64, seconds: f64, celsius: f64) -> f64 {
    grown_with(bond, seconds, celsius, &SnowBondParams::default())
}

/// Bonds after rest using caller-supplied bond parameters.
pub fn grown_with(bond: f64, seconds: f64, celsius: f64, p: &SnowBondParams) -> f64 {
    if seconds <= 0. || bond >= 1. {
        return bond.min(1.);
    }
    let pace = (p.cold_k * (1. / 261.15 - 1. / (273.15 + celsius.min(0.)))).exp();
    let age = bond.max(broken_with(p)).powf(1. / p.grows) + seconds * pace / GROWN_S;
    age.powf(p.grows).min(1.)
}

impl Snow {
    pub fn density(&self) -> f64 {
        if self.depth > 0. {
            (1000. * self.swe / self.depth).min(ICE)
        } else {
            0.
        }
    }
    /// Water in percent of the volume.
    pub fn wet_percent(&self) -> f64 {
        if self.depth > 0. {
            100. * self.liquid / self.depth
        } else {
            0.
        }
    }
    /// Whether its grains are new and full of corners, 0, or old, large and round, 1.
    pub fn coarse(&self) -> f64 {
        self.coarse_with(&SnowBondParams::default())
    }
    /// Coarseness share using caller-supplied bond parameters.
    pub fn coarse_with(&self, p: &SnowBondParams) -> f64 {
        ((self.grain / super::GRAIN_M).max(1.).ln() / p.coarse_at.ln()).min(1.)
    }
    /// Strength that these bonds give, as a share of that of weeks in the cold.
    fn joined_with(&self, bond: f64, p: &SnowBondParams) -> f64 {
        let warm = p.warm.powf(((self.temperature.min(0.) + 10.) / 9.).max(0.));
        let coarse = p.coarse.powf(self.coarse_with(p));
        bond * warm * coarse * (-p.wet * self.wet_percent()).exp()
    }
    /// Strength of the bonds, 1 for whole ones and the least for broken ones.
    fn bonds_with(&self, p: &SnowBondParams) -> f64 {
        self.bond.clamp(broken_with(p), 1.)
    }
    /// Share of its bonds that never broke or grew back.
    pub(super) fn whole(&self) -> f64 {
        self.whole_with(&SnowBondParams::default())
    }
    pub(super) fn whole_with(&self, p: &SnowBondParams) -> f64 {
        let b = broken_with(p);
        (self.bonds_with(p) - b) / (1. - b)
    }
    /// Pressure in Pa that crushes a free piece of this snow.
    pub fn hardness(&self) -> f64 {
        self.hardness_with(&SnowBondParams::default())
    }
    /// Crushing pressure using caller-supplied bond parameters, Pa.
    pub fn hardness_with(&self, p: &SnowBondParams) -> f64 {
        self.strength_with(self.density(), self.bonds_with(p), p)
    }
    /// Pressure in Pa at which snow of this density in kg/m³ breaks down in the pack.
    /// What broken bonds hold is part of the law of packing. A roller of 31 kPa packed
    /// snow to 445 kg/m³ and would have stopped at 410 with them.
    pub(super) fn breaks_at_with(&self, density: f64, p: &SnowBondParams) -> f64 {
        self.strength_with(density, self.whole_with(p), p)
    }
    fn strength_with(&self, density: f64, bond: f64, p: &SnowBondParams) -> f64 {
        let hooks = p.hooks_pa * (p.hooks_denser * density).exp();
        if bond <= 0. {
            return hooks;
        }
        hooks + self.joined_with(bond, p) * p.holds_pa * (density / p.plates_kg_m3).powf(p.denser)
    }
    /// Pull in Pa that tears it apart.
    pub fn tensile_pa(&self) -> f64 {
        self.tensile_pa_with(&SnowBondParams::default())
    }
    /// Tensile strength using caller-supplied bond parameters, Pa.
    pub fn tensile_pa_with(&self, p: &SnowBondParams) -> f64 {
        self.joined_with(self.bonds_with(p), p) * p.pulls_pa * (self.density() / ICE).powf(2.39)
    }
    /// The same a moment after its bonds broke, before they set again. Only those that
    /// stayed whole and the hooks of the crystals count.
    pub(super) fn clump_pa_with(&self, p: &SnowBondParams) -> f64 {
        let hooks = p.hooks_pa * (p.hooks_denser * self.density()).exp();
        let bonds = self.joined_with(self.whole_with(p), p)
            * p.pulls_pa
            * (self.density() / ICE).powf(2.39);
        p.unhooks * hooks + bonds
    }
    /// Break the bonds in a share of this snow.
    pub(super) fn break_bonds_with(&mut self, share: f64, p: &SnowBondParams) {
        let bond = self.bonds_with(p);
        self.bond = bond + (broken_with(p) - bond) * share.clamp(0., 1.);
    }
}
