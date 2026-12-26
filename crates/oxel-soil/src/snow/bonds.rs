//! Bonds between the grains of snow: how they grow while it rests, and what they hold.
use super::{ICE, Snow};
use std::sync::LazyLock;

/// Pressure in Pa that breaks well bonded snow of 300 kg/m³ under a plate, and how it
/// grows with density. Plates of 10 to 25 cm on snow that had rested for more than two
/// weeks at -12 °C broke it at 55 to 70 kPa, at 80 to 100 with 350 kg/m³, 280 to 350 with
/// 430 and 900 to 1150 with 545 (Abele 1970, CRREL Research Report 273, fig. 26 and 27).
const HOLDS_PA: f64 = 60e3;
const DENSER: f64 = 5.;
const PLATES_KG_M3: f64 = 300.;
/// Warm bonds are soft. Packed snow of 450 to 550 kg/m³ yields at -1 °C at a quarter of
/// what it carries at -34, and all of that is lost above -10 (Abele and Gow 1976,
/// CRREL Report 76-21, fig. 18 and 20).
const WARM: f64 = 0.25;
/// Water between the grains loosens them by this much per percent of volume, and snow
/// of coarse grains that melted and froze has 0.53 of the strength of other snow
/// (Yamanoi and Endo 2002, shear frame, https://doi.org/10.5331/seppyo.64.443).
const WET: f64 = 0.235;
const COARSE: f64 = 0.53;
/// How many times larger than new ones those grains were. Not in the paper; coarse is
/// 1 to 2 mm in the classification of Fierz and others 2009.
const COARSE_AT: f64 = 4.;

/// Crystals also hook into each other, which needs no time. A cone met 0.02 exp(0.009
/// density) N in snow sieved a minute before, and new snow of 104 kg/m³ got only 1.5
/// times as hard in five hours, while old snow got 3 times as hard (van Herwijnen and
/// Miller 2013, https://doi.org/10.3189/2013JoG12J094). The amount is fitted to that.
const HOOKS_PA: f64 = 56.;
const HOOKS_DENSER: f64 = 0.009;
/// Tensile strength of snow layers in Pa over (density/ice)^2.39 (Jamieson and Johnston
/// 1990). They had bonded for days.
const PULLS_PA: f64 = 79_700.;
/// Hooked crystals pull apart at this share of the pressure that breaks them. It is that
/// of bonded snow of 300 kg/m³ by the two laws above. Nobody measured it.
const UNHOOKS: f64 = 0.09;

/// Bonds grow with this power of time, 0.34 to 0.40 from 0.1 to 30 days (Abele 1990,
/// CRREL Monograph 90-3, fig. 24).
const GROWS: f64 = 0.34;
/// Seconds after which snow at -12 °C counts as fully bonded, two weeks as above.
const GROWN_S: f64 = 14. * 86_400.;
/// Grains that were just torn apart hold on to each other at once like others after
/// this time in s. Fitted to pressed snow of 550 kg/m³ at -10 °C, 2.25 times as strong
/// after 5 hours, 4.4 after a day and 5.5 after four (Jellinek 1959, table II,
/// https://doi.org/10.3189/S0022143000017019).
const AT_ONCE_S: f64 = 1600.;
/// Cold slows it. Eight days gave a hardness of 450 at -10 °C, 200 at -20, 100 at -30
/// and 60 at -40 (Abele 1990, fig. 19). Fitted to the first three. In K.
const COLD_K: f64 = 11_500.;

/// Share of the strength of full bonds that just broken snow has.
pub fn broken() -> f64 {
    static BROKEN: LazyLock<f64> = LazyLock::new(|| (AT_ONCE_S / GROWN_S).powf(GROWS));
    *BROKEN
}

/// Bonds after some more seconds of rest at a temperature in °C.
pub fn grown(bond: f64, seconds: f64, celsius: f64) -> f64 {
    if seconds <= 0. || bond >= 1. {
        return bond.min(1.);
    }
    let pace = (COLD_K * (1. / 261.15 - 1. / (273.15 + celsius.min(0.)))).exp();
    let age = bond.max(broken()).powf(1. / GROWS) + seconds * pace / GROWN_S;
    age.powf(GROWS).min(1.)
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
        ((self.grain / super::GRAIN_M).max(1.).ln() / COARSE_AT.ln()).min(1.)
    }
    /// Strength that these bonds give, as a share of that of weeks in the cold.
    fn joined(&self, bond: f64) -> f64 {
        let warm = WARM.powf(((self.temperature.min(0.) + 10.) / 9.).max(0.));
        let coarse = COARSE.powf(self.coarse());
        bond * warm * coarse * (-WET * self.wet_percent()).exp()
    }
    /// Strength of the bonds, 1 for whole ones and the least for broken ones.
    fn bonds(&self) -> f64 {
        self.bond.clamp(broken(), 1.)
    }
    /// Share of its bonds that never broke or grew back.
    pub(super) fn whole(&self) -> f64 {
        (self.bonds() - broken()) / (1. - broken())
    }
    /// Pressure in Pa that crushes a free piece of this snow.
    pub fn hardness(&self) -> f64 {
        self.strength(self.density(), self.bonds())
    }
    /// Pressure in Pa at which snow of this density in kg/m³ breaks down in the pack.
    /// What broken bonds hold is part of the law of packing. A roller of 31 kPa packed
    /// snow to 445 kg/m³ and would have stopped at 410 with them.
    pub(super) fn breaks_at(&self, density: f64) -> f64 {
        self.strength(density, self.whole())
    }
    fn strength(&self, density: f64, bond: f64) -> f64 {
        let hooks = HOOKS_PA * (HOOKS_DENSER * density).exp();
        if bond <= 0. {
            return hooks;
        }
        hooks + self.joined(bond) * HOLDS_PA * (density / PLATES_KG_M3).powf(DENSER)
    }
    /// Pull in Pa that tears it apart.
    pub fn tensile_pa(&self) -> f64 {
        self.joined(self.bonds()) * PULLS_PA * (self.density() / ICE).powf(2.39)
    }
    /// The same a moment after its bonds broke, before they set again. Only those that
    /// stayed whole and the hooks of the crystals count.
    pub(super) fn clump_pa(&self) -> f64 {
        let hooks = HOOKS_PA * (HOOKS_DENSER * self.density()).exp();
        let bonds = self.joined(self.whole()) * PULLS_PA * (self.density() / ICE).powf(2.39);
        UNHOOKS * hooks + bonds
    }
    /// Break the bonds in a share of this snow.
    pub(super) fn break_bonds(&mut self, share: f64) {
        let bond = self.bonds();
        self.bond = bond + (broken() - bond) * share.clamp(0., 1.);
    }
}
