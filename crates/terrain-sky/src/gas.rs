//! Gases and what a mix of them is like.
use terrain_systems::{ANY, Air};

/// Gas constant, J/(mol K).
pub const R: f64 = 8.314_462_618;

/// One gas. `vibrations` are (temperature K, how many), and carry the change of
/// its heat capacity between Titan and a reentry. `sticky` is Sutherland's law:
/// Pa s at K, and his constant in K.
#[derive(Debug, PartialEq)]
pub struct Gas {
    /// kg/mol
    pub molar: f64,
    rigid: f64,
    vibrations: &'static [(f64, f64)],
    sticky: [f64; 3],
}

const fn gas(molar: f64, rigid: f64, vibrations: &'static [(f64, f64)], sticky: [f64; 3]) -> Gas {
    Gas {
        molar: molar * 1e-3,
        rigid,
        vibrations,
        sticky,
    }
}
pub static N2: Gas = gas(28.0134, 3.5, &[(3374., 1.)], [1.781e-5, 300.55, 111.]);
pub static O2: Gas = gas(31.9988, 3.5, &[(2256., 1.)], [2.018e-5, 292.25, 127.]);
pub static AR: Gas = gas(39.948, 2.5, &[], [2.125e-5, 273.15, 144.]);
pub static CO2: Gas = gas(
    44.0095,
    3.5,
    &[(960., 2.), (1932., 1.), (3380., 1.)],
    [1.48e-5, 293.15, 240.],
);
pub static CH4: Gas = gas(
    16.043,
    4.,
    &[(1880., 3.), (2207., 2.), (4196., 1.), (4344., 3.)],
    [1.1e-5, 293.15, 198.],
);
pub static O: Gas = gas(15.9994, 2.5, &[], [2.0e-5, 300., 110.]);
pub static HE: Gas = gas(4.0026, 2.5, &[], [1.9e-5, 273., 79.4]);
pub static H: Gas = gas(1.00797, 2.5, &[], [8.4e-6, 273., 72.]);

/// Gases by their share of the volume.
#[derive(Clone, Debug, PartialEq)]
pub struct Mix(Vec<(&'static Gas, f64)>);

impl Mix {
    /// Published shares never add up to one. They are scaled so that they do.
    ///
    /// # Panics
    /// Where a share is negative or all are zero.
    pub fn new(shares: &[(&'static Gas, f64)]) -> Self {
        let all: f64 = shares.iter().map(|s| s.1).sum();
        assert!(all > 0. && shares.iter().all(|s| s.1 >= 0.));
        Self(shares.iter().map(|&(g, x)| (g, x / all)).collect())
    }
    pub fn earth() -> Self {
        Self::new(&[
            (&N2, 0.78084),
            (&O2, 0.209476),
            (&AR, 0.00934),
            (&CO2, 0.000314),
        ])
    }
    pub fn mars() -> Self {
        Self::new(&[(&CO2, 0.955), (&N2, 0.027), (&AR, 0.016)])
    }
    pub fn venus() -> Self {
        Self::new(&[(&CO2, 0.965), (&N2, 0.035)])
    }
    pub fn titan() -> Self {
        Self::new(&[(&N2, 0.985), (&CH4, 0.015)])
    }
    pub fn parts(&self) -> &[(&'static Gas, f64)] {
        &self.0
    }
    /// Whether it is air like that of Earth, whose vapour and ozone decide what
    /// light comes through.
    pub(crate) fn breathes(&self) -> bool {
        let share = |gas: &Gas| {
            let mut parts = self.0.iter();
            parts.find(|p| std::ptr::eq(p.0, gas)).map_or(0., |p| p.1)
        };
        share(&O2) > 0.1
    }
    fn mean(&self, of: impl Fn(&Gas) -> f64) -> f64 {
        self.0.iter().map(|(g, x)| x * of(g)).sum()
    }
    /// kg/mol
    pub fn molar(&self) -> f64 {
        self.mean(|g| g.molar)
    }
    /// Heat capacity at constant pressure over the gas constant, per mole.
    pub fn warmth(&self, t: f64) -> f64 {
        self.mean(|g| {
            let shake = |&(theta, n): &(f64, f64)| {
                let half = theta / 2. / t;
                n * (half / half.sinh()).powi(2)
            };
            g.rigid + g.vibrations.iter().map(shake).sum::<f64>()
        })
    }
    /// J/(kg K) at constant pressure.
    pub fn capacity(&self, t: f64) -> f64 {
        self.warmth(t) * R / self.molar()
    }
    /// Air of these gases at rest.
    pub fn air(&self, pressure: f64, temperature: f64, humidity: f64) -> Air {
        let c = self.warmth(temperature);
        Air {
            axes: ANY,
            wind: [0.; 3],
            pressure,
            temperature,
            humidity,
            gas: R / self.molar(),
            gamma: c / (c - 1.),
            viscosity: self.viscosity(temperature),
        }
    }
    /// Pa s, a mean by volume. Within 3 % of the exact rule for air, Mars,
    /// Venus and Titan.
    pub fn viscosity(&self, t: f64) -> f64 {
        self.mean(|g| {
            let [mu, t0, s] = g.sticky;
            mu * (t / t0).powf(1.5) * (t0 + s) / (t + s)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shares_add_up_to_one() {
        for mix in [Mix::earth(), Mix::mars(), Mix::venus(), Mix::titan()] {
            let all: f64 = mix.parts().iter().map(|p| p.1).sum();
            assert!((all - 1.).abs() < 1e-12);
        }
        // The published shares of Mars miss 0.2 %, and its molar mass with them.
        assert!((Mix::mars().molar() * 1e3 * 0.998 - 43.425).abs() < 0.002);
    }
}
