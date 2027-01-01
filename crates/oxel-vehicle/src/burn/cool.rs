//! What the wall of an engine bears: heat from the gas after Bartz, fuel that
//! cools it, and a skirt that glows where no fuel reaches.
use crate::burn::engine::{Design, Engine};
use crate::burn::nozzle::{Nozzle, viscosity};
use crate::burn::table::Chamber;
use std::f64::consts::PI;

const RADIATES: f64 = 5.670_374e-8;
/// Share that a coated metal or carbon skirt radiates of what a black one would.
const DULL: f64 = 0.8;
/// J/(m² K) of a skirt: 1 mm of niobium or 2 mm of carbon.
const SKIN: f64 = 2.5e3;
/// Prandtl number of exhaust, and its ratio of specific heats while it does not
/// burn on.
const PRANDTL: f64 = 0.6;
const FROZEN: f64 = 1.19;
/// Far behind the throat the layer of slow gas has grown, and less heat gets
/// through. Fitted to a hydrogen engine at area ratios of 50 to 975 (NASA
/// TP-1999-208522).
const GROWN: f64 = 0.53;

/// W/(m² K) from the gas to a wall of `wall` K at an area ratio, and the K that
/// the gas has where that wall stops it (Bartz 1957, with the constants of NASA
/// CR-62615). Measured throats lie up to 60 % above it.
pub fn carries(nozzle: Nozzle, pc: f64, gas: &Chamber, area: f64, wall: f64) -> [f64; 2] {
    let d = nozzle.throat_d();
    let cp = FROZEN * gas.r() / (FROZEN - 1.);
    let throat = 0.026 / d.powf(0.2) * viscosity(gas.t).powf(0.2) * cp / PRANDTL.powf(0.6)
        * (pc / gas.cstar).powf(0.8);
    // A wall that bends as sharply as the throat is wide.
    let warm = 1. + 0.5 * (FROZEN - 1.) * mach(FROZEN, area).powi(2);
    let m = 0.65;
    let layer = (0.5 * wall / gas.t * warm + 0.5).powf(0.8 - 0.2 * m) * warm.powf(0.2 * m);
    let still = gas.t * (1. + PRANDTL.cbrt() * (warm - 1.)) / warm;
    let grown = GROWN + (1. - GROWN) / area.sqrt();
    [throat * grown * area.powf(-0.9) / layer, still]
}
/// Mach number of a perfect gas at an area ratio behind the throat.
fn mach(g: f64, area: f64) -> f64 {
    let (mut low, mut high) = (1., 40.);
    for _ in 0..40 {
        let m: f64 = 0.5 * (low + high);
        let wide =
            (2. / (g + 1.) * (1. + 0.5 * (g - 1.) * m * m)).powf(0.5 * (g + 1.) / (g - 1.)) / m;
        if wide < area { low = m } else { high = m }
    }
    low
}

/// A fuel that runs through the wall before it burns.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coolant {
    /// J/(kg K) from the tank to `hot`.
    pub heat: f64,
    /// K in the tank, and K at which it leaves soot, decays or weakens the wall.
    pub cold: f64,
    pub hot: f64,
    /// Pa below which it can boil on the wall, which then burns through.
    pub critical: f64,
}
/// NIST WebBook for heat and the critical point. Methane lays down soot above
/// about 900 K.
pub const METHANE_COOLS: Coolant = Coolant {
    heat: 3.9e3,
    cold: 112.,
    hot: 900.,
    critical: 45.99e5,
};
pub const HYDROGEN_COOLS: Coolant = Coolant {
    heat: 14.9e3,
    cold: 21.,
    hot: 900.,
    critical: 12.96e5,
};

/// How the wall stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cooling {
    /// W/m² into the throat.
    pub throat: f64,
    /// W into chamber and nozzle, as far as fuel cools them.
    pub heat: f64,
    /// K at which the fuel comes out of the wall. It should stay below
    /// [`Coolant::hot`].
    pub fuel: f64,
    /// The fuel can boil on the wall. An engine behind pumps must not be throttled
    /// so far. One that its tanks push always does, and spends a part of its fuel
    /// on a film along the wall instead.
    pub boils: bool,
}
/// Heat into a running engine whose wall is kept at 800 K.
pub fn cooling(d: &Design, e: &Engine, coolant: &Coolant) -> Cooling {
    const WALL: f64 = 800.;
    let q = |area: f64| {
        let [h, still] = carries(d.nozzle, e.pc, &e.gas, area, WALL);
        h * (still - WALL)
    };
    if !e.lit {
        return Cooling {
            throat: 0.,
            heat: 0.,
            fuel: coolant.cold,
            boils: false,
        };
    }
    // A chamber of 1 m³ for each m² of throat, three times as wide in area.
    let wide = d.nozzle.throat_d();
    let chamber = 4. * d.nozzle.throat / (3f64.sqrt() * wide) * q(3.);
    // A bell is 0.8 times as long as a cone of 15 degrees.
    let (n, end) = (24, d.cooled.min(e.jet.full).max(1.).sqrt());
    let ring = |i: i32| {
        let [a, b] = [i, i + 1].map(|i| 1. + (end - 1.) * f64::from(i) / f64::from(n));
        let long = 0.4 * (b - a) * wide / 15f64.to_radians().tan();
        PI * 0.5 * (a + b) * wide * long * q(0.25 * (a + b) * (a + b))
    };
    let heat = chamber + (0..n).map(ring).sum::<f64>();
    Cooling {
        throat: q(1.),
        heat,
        fuel: coolant.cold + heat / (e.flow[1] * coolant.heat).max(1e-9),
        boils: e.pc * (1. + d.injector) < coolant.critical,
    }
}

/// K after `dt` seconds of the nozzle where its cooling ends, from `t` K. It only
/// radiates, to both sides. Space is cold.
pub(crate) fn skirt(d: &Design, e: &Engine, t: f64, dt: f64) -> f64 {
    if dt <= 0. || t <= 0. {
        return t;
    }
    if !(e.lit && e.jet.full >= d.cooled) {
        // Exact solution of dT/dt = -(2 * DULL * RADIATES / SKIN) * T^4.
        let cool = f64::from(6) * DULL * RADIATES * t.powi(3) * dt / SKIN;
        return t / (1. + cool).cbrt();
    }
    let one = |t: f64, h: f64, still: f64, dt: f64| {
        // Settled with the slope of what it radiates.
        let glows = 2. * DULL * RADIATES * t.powi(3);
        let k = dt / SKIN;
        (t + k * (h * still + f64::from(3) * glows * t)) / (1. + k * (h + f64::from(4) * glows))
    };
    let [h, still] = carries(d.nozzle, e.pc, &e.gas, d.cooled, t);
    let glows = 2. * DULL * RADIATES * t.powi(3);
    let rate = dt / SKIN * (h + f64::from(4) * glows);
    if rate <= 0.5 {
        return one(t, h, still, dt);
    }
    let n = (2. * rate).ceil().min(1e4) as u32;
    let sub = dt / f64::from(n);
    let mut t = one(t, h, still, sub);
    for _ in 1..n {
        let [h, still] = carries(d.nozzle, e.pc, &e.gas, d.cooled, t);
        t = one(t, h, still, sub);
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::burn::gas::{Gas, METHANE, OXYGEN};
    use crate::burn::table::Table;
    use std::sync::Arc;

    #[test]
    fn unheated_skirt_cooling_is_step_size_invariant() {
        let table = Arc::new(Table::pair(&Gas::nasa(), METHANE, OXYGEN));
        let d = Design::liquid(table, 12e3, 10e5, 3., 60.);
        let e = Engine::default();
        let big = skirt(&d, &e, 1600., 60.);
        let mut small = 1600.;
        for _ in 0..60 * 60 {
            small = skirt(&d, &e, small, 1. / 60.);
        }
        assert!((big - small).abs() < 1e-9, "big={big}, small={small}");
        assert!(big < 1000., "skirt failed to cool on large dt: {big}");
    }

    #[test]
    fn heated_skirt_large_dt_matches_small_steps() {
        let table = Arc::new(Table::pair(&Gas::nasa(), METHANE, OXYGEN));
        let d = Design::liquid(table.clone(), 12e3, 10e5, 3., 60.);
        let mut e = Engine::default();
        e.lit = true;
        e.pc = d.pc;
        e.gas = table.chamber(table.place(3., 1.), d.pc);
        e.jet.full = d.nozzle.area;
        let big = skirt(&d, &e, 700., 30.);
        let mut small = 700.;
        for _ in 0..30 * 60 {
            small = skirt(&d, &e, small, 1. / 60.);
        }
        assert!(
            (big - small).abs() < 10.,
            "heated skirt large dt={big} diverged from small steps={small}"
        );
    }
}
