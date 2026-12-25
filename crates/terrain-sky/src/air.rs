//! The column of air above one place: pressure, density, temperature and speed
//! of sound from the ground to where a ship no longer feels it.
use crate::gas::{Gas, Mix, R};
use crate::planet::{Cover, Planet};

/// W/(m2 K4)
pub const SIGMA: f64 = 5.670_374e-8;

/// Air as it is without vapour, at rest. Any place in the engine that needs a
/// density, a viscosity or a speed of sound takes them from this one type.
pub use terrain_systems::Air;

/// Where the temperature comes from.
#[derive(Clone, Debug)]
pub enum Heat {
    /// Measured: (height m, K), straight lines between. The end values hold beyond.
    Nodes(Vec<(f64, f64)>),
    /// Made from sunlight.
    Made(Grey),
}

impl Heat {
    fn at(&self, z: f64, p: f64) -> f64 {
        match self {
            Heat::Made(grey) => grey.at(p),
            Heat::Nodes(n) => {
                let i = n.partition_point(|&(h, _)| h <= z).clamp(1, n.len() - 1);
                let ((a, ta), (b, tb)) = (n[i - 1], n[i]);
                ta + (tb - ta) * ((z - a) / (b - a)).clamp(0., 1.)
            }
        }
    }
}

/// Above `base` each gas thins out by its own weight, and the temperature runs
/// towards `t_far` as in US76 and MSIS. `slope` is K/m at the base.
#[derive(Clone, Debug)]
pub struct Upper {
    pub mixed_to: f64,
    pub base: f64,
    pub mix: Mix,
    pub t_far: f64,
    pub slope: f64,
}

const NODES: usize = 256;
/// Height in which a step of the table doubles, m.
const STRETCH: f64 = 20e3;
const PER_FOLD: f64 = 64.;

const STILL: Air = Air {
    axes: terrain_systems::ANY,
    wind: [0.; 3],
    pressure: 0.,
    temperature: 0.,
    humidity: 0.,
    gas: 287.05,
    gamma: 1.4,
    viscosity: 0.,
};

/// The table that everyone reads. One per weather column, or one per planet.
#[derive(Clone, Debug)]
pub struct Profile {
    rows: Vec<Row>,
    /// Power of the temperature that viscosity follows near the ground.
    thickens: f64,
}
#[derive(Clone, Copy, Debug)]
struct Row {
    z: f64,
    ln_p: f64,
    t: f64,
    molar: f64,
    warmth: f64,
    /// Viscosity over the root of the temperature.
    sticky: f64,
}

impl Profile {
    /// The air of a planet by itself.
    pub fn of(planet: &Planet) -> Option<Self> {
        Some(Self::new(planet, planet.air.as_ref()?))
    }
    /// The air of a planet with another ground pressure or other temperatures.
    pub fn new(planet: &Planet, air: &Cover) -> Self {
        let height = |i: usize| STRETCH * ((i as f64 / PER_FOLD).exp() - 1.);
        let r0 = planet.radius;
        let temperature = |z: f64, p: f64| match &air.upper {
            Some(u) if z > u.base => {
                let t0 = air.heat.at(u.base, p);
                let xi = (z - u.base) * (r0 + u.base) / (r0 + z);
                u.t_far - (u.t_far - t0) * (-u.slope / (u.t_far - t0) * xi).exp()
            }
            _ => air.heat.at(z, p),
        };
        let (low, far) = (
            air.mix.molar(),
            air.upper.as_ref().map_or(0., |u| u.mix.molar()),
        );
        let mass = |z: f64| match &air.upper {
            Some(u) if z > u.mixed_to => {
                let s = ((z - u.mixed_to) / (u.base - u.mixed_to)).min(1.).powi(2);
                low * (1. - s) + far * s
            }
            _ => low,
        };
        let mut p = air.p;
        // The pressure of each gas, once they go apart.
        let mut parts: Vec<(&'static Gas, f64)> = Vec::new();
        let mut rows = Vec::with_capacity(NODES);
        for i in 0..NODES {
            let (z, next) = (height(i), height(i + 1));
            let t = temperature(z, p);
            let apart = Some(&parts).filter(|a| !a.is_empty()).map(|a| Mix::new(a));
            let mix = apart.as_ref().unwrap_or(&air.mix);
            rows.push(Row {
                z,
                ln_p: p.ln(),
                t,
                molar: apart.as_ref().map_or_else(|| mass(z), Mix::molar),
                warmth: mix.warmth(t),
                sticky: mix.viscosity(t) / t.sqrt(),
            });
            const STEPS: usize = 32;
            let dz = (next - z) / STEPS as f64;
            for k in 0..STEPS {
                let mid = z + (k as f64 + 0.5) * dz;
                if let Some(u) = air
                    .upper
                    .as_ref()
                    .filter(|u| parts.is_empty() && mid >= u.base)
                {
                    parts = u.mix.parts().iter().map(|&(g, x)| (g, x * p)).collect();
                }
                let push = planet.pull(mid) * dz / (R * temperature(mid, p));
                if parts.is_empty() {
                    p *= (-mass(mid) * push).exp();
                } else {
                    for (g, q) in &mut parts {
                        *q *= (-g.molar * push).exp();
                    }
                    p = parts.iter().map(|(_, q)| q).sum();
                }
            }
        }
        let (cold, warm) = (0.9 * rows[0].t, 1.1 * rows[0].t);
        let thickens = (air.mix.viscosity(warm) / air.mix.viscosity(cold)).ln();
        Self {
            rows,
            thickens: thickens / (warm / cold).ln(),
        }
    }

    /// The air at `z` where the day, the night or the weather made it as warm
    /// as `to` and as moist as `humidity`.
    pub fn warmed(&self, z: f64, to: f64, humidity: f64) -> Air {
        let air = self.at(z);
        Air {
            temperature: to,
            humidity,
            viscosity: air.viscosity * (to / air.temperature).powf(self.thickens),
            ..air
        }
    }

    /// Dry air at `z` metres. About ten operations on two rows of the table.
    pub fn at(&self, z: f64) -> Air {
        let s = PER_FOLD * (1. + z.max(-0.5 * STRETCH) / STRETCH).ln();
        let i = (s.max(0.) as usize).min(NODES - 2);
        let (a, b) = (&self.rows[i], &self.rows[i + 1]);
        // Straight in height, not in s, so that a constant lapse rate stays exact.
        let w = (z - a.z) / (b.z - a.z);
        let mix = |k: fn(&Row) -> f64| k(a) + (k(b) - k(a)) * w;
        let (p, t, c) = (mix(|r| r.ln_p).exp(), mix(|r| r.t), mix(|r| r.warmth));
        Air {
            pressure: p,
            temperature: t,
            gas: R / mix(|r| r.molar),
            gamma: c / (c - 1.),
            viscosity: mix(|r| r.sticky) * t.sqrt(),
            ..STILL
        }
    }
    /// Height where the pressure is `p`, m.
    pub fn height(&self, p: f64) -> f64 {
        let goal = p.ln();
        let i = self
            .rows
            .partition_point(|r| r.ln_p > goal)
            .clamp(1, NODES - 1);
        let (a, b) = (&self.rows[i - 1], &self.rows[i]);
        a.z + (b.z - a.z) * (goal - a.ln_p) / (b.ln_p - a.ln_p)
    }
    /// Lowest temperature between two heights, in steps of 500 m.
    pub fn coldest(&self, from: f64, to: f64) -> f64 {
        let n = ((to - from) / 500.) as usize;
        (0..=n)
            .map(|i| self.at(from + 500. * i as f64).temperature)
            .fold(f64::INFINITY, f64::min)
    }
}

/// Temperature against pressure of a planet nobody has measured: sunlight on
/// top, grey gas that thickens downwards, and stirring below, where still air
/// would be unstable. Robinson and Catling 2012.
#[derive(Clone, Debug)]
pub struct Grey {
    pub p0: f64,
    /// Sunlight taken in, W/m2, and how fast the grey depth uses it up.
    pub sun: [(f64, f64); 2],
    /// Power of the pressure that the grey depth follows.
    pub power: f64,
    /// Temperature of stirred air, every 0.02 of ln(p0/p).
    stirred: Vec<f64>,
    tau0: f64,
    join: f64,
}
/// Slant of the mean ray of heat.
const SLANT: f64 = 1.66;

impl Grey {
    /// `lapse` is the share of the dry lapse rate that is reached, because
    /// vapour condenses or because air sinks elsewhere. It finds the grey depth
    /// that gives the ground the temperature `t0`.
    pub fn new(mix: &Mix, p0: f64, t0: f64, sun: [(f64, f64); 2], power: f64, lapse: f64) -> Self {
        // The heat capacity falls with the temperature, on Venus by a third.
        let cooler = |t: &f64| Some(t * (-0.02 * lapse / mix.warmth(*t)).exp());
        let mut g = Self {
            p0,
            sun,
            power,
            stirred: std::iter::successors(Some(t0), cooler).take(800).collect(),
            tau0: 0.,
            join: 0.,
        };
        let (mut low, mut high): (f64, f64) = (1e-3, 1e7);
        for _ in 0..80 {
            g.tau0 = (low * high).sqrt();
            g.join = g.meet();
            let ground = (g.still(g.join) / SIGMA).powf(0.25) * t0 / g.mixed(g.join);
            if ground < t0 {
                low = g.tau0
            } else {
                high = g.tau0
            }
        }
        g
    }
    /// sigma T^4 of air that only shines, at grey depth tau.
    fn still(&self, tau: f64) -> f64 {
        let one = |&(f, k): &(f64, f64)| {
            if k == 0. {
                f / 2. * (1. + SLANT * tau)
            } else {
                f / 2. * (1. + SLANT / k + (k / SLANT - SLANT / k) * (-k * tau).exp())
            }
        };
        self.sun.iter().map(one).sum()
    }
    /// Heat going up through still air at tau.
    fn rising(&self, tau: f64) -> f64 {
        let one = |&(f, k): &(f64, f64)| {
            if k == 0. {
                f / 2. * (2. + SLANT * tau)
            } else {
                f / 2. * (1. + SLANT / k + (1. - SLANT / k) * (-k * tau).exp())
            }
        };
        self.sun.iter().map(one).sum()
    }
    /// Temperature of stirred air at tau.
    fn mixed(&self, tau: f64) -> f64 {
        let s = (self.tau0 / tau).ln().max(0.) / self.power / 0.02;
        let i = (s as usize).min(self.stirred.len() - 2);
        self.stirred[i] + (self.stirred[i + 1] - self.stirred[i]) * (s - i as f64).min(1.)
    }
    /// Grey depth where stirred air and still air send up the same heat.
    fn meet(&self) -> f64 {
        let excess = |x: f64| {
            let s = self.still(x);
            let hotter = |tau: f64| (self.mixed(tau) / self.mixed(x)).powi(4);
            let n = 400;
            let span = self.tau0 - x;
            // Beyond a depth of 30 nothing shines through.
            let d = span.min(30.) / f64::from(n);
            let air: f64 = (0..n)
                .map(|i| {
                    let y = (f64::from(i) + 0.5) * d;
                    SLANT * d * hotter(x + y) * (-SLANT * y).exp()
                })
                .sum();
            s * (air + hotter(self.tau0) * (-SLANT * span).exp()) - self.rising(x)
        };
        let (mut low, mut high) = (self.tau0 * 1e-6, self.tau0 * 0.999_999);
        // Stirred air shines too much if the join is high up, too little if it is deep.
        for _ in 0..60 {
            let mid = (low * high).sqrt();
            if excess(mid) > 0. {
                low = mid
            } else {
                high = mid
            }
        }
        (low * high).sqrt()
    }
    pub fn at(&self, p: f64) -> f64 {
        let tau = self.tau0 * (p / self.p0).powf(self.power);
        if tau > self.join {
            self.mixed(tau)
        } else {
            (self.still(tau) / SIGMA).powf(0.25)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warmed_air_sticks_as_its_gases_do() {
        let earth = Profile::of(&Planet::earth()).unwrap();
        let mars = Profile::of(&Planet::mars(610., 240.)).unwrap();
        for (air, mix) in [(&earth, Mix::earth()), (&mars, Mix::mars())] {
            for share in [0.8, 0.9, 1.1, 1.15] {
                let t = share * air.at(0.).temperature;
                let off = air.warmed(0., t, 0.).viscosity / mix.viscosity(t) - 1.;
                assert!(off.abs() < 0.01, "{t} K: {off}");
            }
        }
        let air = earth.at(0.);
        assert!((air.gas - 287.05).abs() < 0.05 && (air.gamma - 1.4).abs() < 2e-3);
    }

    #[test]
    fn a_pressure_has_a_height() {
        let air = Profile::of(&Planet::earth()).unwrap();
        for z in [0., 120., 5500., 40e3] {
            assert!((air.height(air.at(z).pressure) - z).abs() < 1.);
        }
    }
}
