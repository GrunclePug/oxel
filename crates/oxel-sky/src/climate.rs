//! A normal year before weather starts. A belt of latitude takes in sunlight,
//! radiates heat and trades heat with the rest of the planet (Budyko 1969).
//! Only the annual harmonic is kept for air. Snow sees the full path of the sun.
use crate::{Orbit, air::SIGMA, ground::ZERO, planet::EARTH, plot::Lie};
use oxel_systems::params;
use std::f64::consts::{PI, TAU};

mod snow;
pub use snow::{Pack, Snow, Winter};

/// Rolland (2003), annual lapse rates in the Alps, K/m.
pub const LAPSE: f64 = 0.0054;

params! {
    /// Heat balance of an atmosphere. Defaults fit the Earth.
    #[derive(Clone, Copy, Debug)]
    pub struct Balance {
        /// Bond albedo, including clouds and ice.
        pub albedo: f64 = 0.3, "reflected sunlight" [0.0..=1., "", 0.01];
        /// Extra reflection near the poles, relative to the tropics.
        pub polar: f64 = 0.34, "polar reflection" [0.0..=0.6, "", 0.01];
        /// Difference in absorbed light between cloudy tropics and clearer subtropics.
        pub clear: f64 = 0.021, "clear belts" [0.0..=0.1, "", 0.001];
        /// Effective extinction of a vertical beam in clear air.
        pub depth: f64 = 0.3, "optical depth" [0.0..=2., "", 0.01];
        /// Surface warming over radiative equilibrium.
        pub greenhouse: f64 = 33.5, "greenhouse warming" [0.0..=500., "K", 1.];
        /// Change in outgoing longwave with temperature.
        pub loss: f64 = 2., "radiative cooling" [0.1..=10., "W/m²/K", 0.1];
        /// Heat sent to colder latitudes per degree of difference.
        pub transport: f64 = 3., "poleward transport" [0.0..=20., "W/m²/K", 0.1];
        /// Heat stored per degree at the sea and deep inland.
        pub coast: f64 = 76e6, "coast heat capacity" [1e5..=3e8, "J/m²/K", 1e6];
        /// Heat stored per degree away from the sea.
        pub land: f64 = 37e6, "land heat capacity" [1e5..=3e8, "J/m²/K", 1e6];
        /// Distance over which the influence of the sea falls away.
        pub reach: f64 = 9e5, "ocean reach" [1e3..=5e6, "m", 1e4];
    }
}

/// Temperature of a uniformly radiating sphere, K. The time mean of
/// (a/r)² is 1/sqrt(1-e²) by Kepler's law of areas.
pub fn effective(orbit: Orbit, albedo: f64) -> f64 {
    ((1. - albedo) * mean_flux(orbit) / SIGMA).sqrt().sqrt()
}
fn mean_flux(o: Orbit) -> f64 {
    o.sun * 0.25 / (1. - o.stretch * o.stretch).sqrt()
}

fn smooth(a: f64, b: f64, x: f64) -> f64 {
    let u = ((x - a) / (b - a)).clamp(0., 1.);
    u * u * (3. - 2. * u)
}

/// A latitude at sea level. Time is in seconds from the orbit's epoch.
#[derive(Clone, Copy, Debug)]
pub struct Belt {
    orbit: Orbit,
    latitude: f64,
    /// Annual mean at sea level, °C.
    pub mean: f64,
    forcing: f64,
    phase: f64,
    air: Balance,
}

impl Balance {
    /// Thin, dry air. Albedo and warming from the NASA Mars Fact Sheet.
    /// Weak transport and a small thermal reservoir are estimates.
    pub fn mars() -> Self {
        Self {
            albedo: 0.25,
            greenhouse: 4.,
            polar: 0.,
            clear: 0.,
            transport: 1.,
            coast: 3e6,
            land: 3e6,
            ..Self::default()
        }
    }

    /// Daily mean flux above the atmosphere integrated over the year.
    /// Sunrise and sunset are exact even in polar night.
    pub fn belt(self, orbit: Orbit, latitude: f64) -> Belt {
        let (sl, cl) = latitude.to_radians().sin_cos();
        let (mut sum, mut sin, mut cos) = (0., 0., 0.);
        const N: usize = 48;
        for k in 0..N {
            let year = (k as f64 + 0.5) / N as f64;
            let (beam, s, c) = orbit.light(orbit.season(year * orbit.year));
            let (a, b) = (sl * s, cl * c);
            let noon = (-a / b.max(f64::EPSILON)).clamp(-1., 1.).acos();
            let flux = beam * (a * noon + b * noon.sin()) / (PI * N as f64);
            let (u, v) = (TAU * year).sin_cos();
            sum += flux;
            sin += flux * u;
            cos += flux * v;
        }
        // Redistribute reflection about its solar-weighted mean on Earth.
        let dark = 1. - self.albedo;
        let absorbs = (dark - self.polar * (sl.powi(10) - 0.063)
            + self.clear * ((PI * sl).sin().powi(2) - 0.5))
            .clamp(0., 1.);
        let extra = absorbs * sum - dark * mean_flux(orbit);
        Belt {
            orbit,
            latitude,
            mean: effective(orbit, self.albedo) + self.greenhouse - ZERO
                + extra / (self.loss + self.transport),
            forcing: 2. * absorbs * sin.hypot(cos),
            phase: sin.atan2(cos),
            air: self,
        }
    }
}

/// Annual mean air temperature in °C, half range in K and time of the
/// maximum in seconds. No hemispheric calendar is assumed.
#[derive(Clone, Copy, Debug)]
pub struct Year {
    pub mean: f64,
    pub swing: f64,
    pub peak: f64,
    period: f64,
}
impl Year {
    pub fn temperature(self, time: f64) -> f64 {
        self.mean + self.swing * (TAU * (time - self.peak) / self.period).cos()
    }

    /// Köppen–Geiger main groups (Kottek et al. 2006, table 1). Assume
    /// neither half-year gets 70% of the precipitation. Blend across 2 K.
    pub fn biome(self, rain: f64) -> Biome {
        let warm = self.mean + self.swing;
        let cold = self.mean - self.swing;
        let above = |x, limit| smooth(limit - 1., limit + 1., x);
        let thaw = above(warm, 0.);
        let forest = above(warm, 10.);
        let dry = (20. * self.mean + 140.).max(0.);
        let water = if dry > 0. { rain * 1e3 / dry } else { 2. };
        let desert = smooth(0.6, 0.4, water);
        let arid = smooth(1.1, 0.9, water);
        let mild = above(cold, -3.);
        let tropical = above(cold, 18.);
        let wet = forest * (1. - arid);
        Biome {
            ice: 1. - thaw,
            tundra: thaw - forest,
            desert: forest * arid * desert,
            steppe: forest * arid * (1. - desert),
            continental: wet * (1. - mild),
            temperate: wet * (mild - tropical),
            tropical: wet * tropical,
        }
    }
}

/// Shares of climate zones, summing to one.
#[derive(Clone, Copy, Debug)]
pub struct Biome {
    pub ice: f64,
    pub tundra: f64,
    pub desert: f64,
    pub steppe: f64,
    pub continental: f64,
    pub temperate: f64,
    pub tropical: f64,
}
impl Biome {
    pub fn woodland(self) -> f64 {
        self.continental + self.temperate + self.tropical
    }
}

impl Belt {
    /// Metres from the sea and above it. Solve C dT/dt + B T = Q for
    /// sinusoidal Q, keeping the delay as well as the amplitude.
    pub fn year(&self, inland: f64, height: f64) -> Year {
        let a = self.air;
        let capacity = a.coast + (a.land - a.coast) * smooth(0., a.reach, inland);
        let storage = TAU * capacity / self.orbit.year;
        let loss = a.loss + a.transport;
        Year {
            mean: self.mean - LAPSE * height.max(0.),
            swing: self.forcing / loss.hypot(storage),
            peak: (self.phase + storage.atan2(loss)).rem_euclid(TAU) * self.orbit.year / TAU,
            period: self.orbit.year,
        }
    }

    /// Mean direct light across a whole rotation, W/m² of horizontal map in clear
    /// air (Beer’s law). Rise towards east and north in m/m.
    pub fn sunlight(&self, time: f64, rise: [f64; 2]) -> f64 {
        let [x, y, z] = Lie::slope(rise).normal;
        let season = self.orbit.season(time);
        const N: usize = 32;
        (0..N)
            .map(|k| {
                let sun = self
                    .orbit
                    .stands(self.latitude, season, (k as f64 + 0.5) / N as f64);
                let [e, u, n] = sun.at;
                if u > 0. {
                    sun.beam * (-self.air.depth / u).exp() * (x * e + y * u + z * n).max(0.) / y
                } else {
                    0.
                }
            })
            .sum::<f64>()
            / N as f64
    }
}

/// Surface of an airless body in K. A fraction of the absorbed energy
/// returns through the regolith over a rotation, the rest radiates at once.
/// The conducted fraction falls as 1/sqrt(day) for a thermal skin depth.
pub fn airless(orbit: Orbit, albedo: f64, latitude: f64, time: f64) -> f64 {
    let sun = orbit.sun(latitude, 0., time);
    let stored = (0.1 * (EARTH.day / orbit.day.abs()).sqrt()).min(1.);
    let flux = (1. - stored) * sun.beam * sun.at[1].max(0.) + stored * mean_flux(orbit);
    ((1. - albedo) * flux / SIGMA).sqrt().sqrt()
}

#[cfg(test)]
mod tests;
