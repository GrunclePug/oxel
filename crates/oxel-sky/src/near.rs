//! The lowest few kilometres of air above one place: how day and night change
//! wind, temperature and moisture against height. It sits below the lowest
//! layer of the weather and is what cars, grass and people feel.
//!
//! Steps: measured from 15 to 120 s, where `sky/leipzig-wind` and the days of
//! `sky/` agree within 2 %. At 240 s a strong wind over rough land swings by 13
//! degrees from one step to the next, so [`Sky`](crate::Sky) splits longer ones.
use crate::air::Air;
use crate::ground::{Crossed, Lowest, SUBLIME};

const KARMAN: f64 = 0.4;
/// Largest eddies, m (Blackadar 1962), the same as in the weather.
const EDDY: f64 = 150.;
/// Most layers of air.
const MOST: usize = 32;
/// Middles of the layers, m.
pub const LEVELS: [f64; 12] = [
    1.5, 5., 13., 30., 65., 130., 250., 450., 800., 1400., 2400., 4000.,
];

/// How strongly air mixes, over its value without heat, from the Richardson
/// number: Holtslag and Boville 1993. The weather uses the same two curves.
pub fn stirs(ri: f64) -> f64 {
    if ri < 0. {
        (1. - 18. * ri).sqrt()
    } else {
        1. / (1. + 10. * ri * (1. + 8. * ri))
    }
}

/// What a surface does to the wind over it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rough {
    /// m
    pub wind: f64,
    /// Over it, the roughness that heat and vapour feel. Plants have about 0.1.
    /// None is bare ground, where air that stands between the stones holds the
    /// heat back (Brutsaert 1982).
    pub heat_share: Option<f64>,
}
impl Default for Rough {
    fn default() -> Self {
        Self {
            wind: 0.01,
            heat_share: None,
        }
    }
}
impl Rough {
    /// Wind 10 m up where it blows with `speed` at the lowest of the [`LEVELS`].
    pub fn breeze(&self, speed: f64) -> f64 {
        speed * (10. / self.wind).ln() / (LEVELS[0] / self.wind).ln()
    }
    /// Exchange speeds, m/s, for momentum and for heat, between a surface and
    /// the air at `z` metres that moves with `speed` and is warmer by `warmer`
    /// than it. `lift` is gravity over the temperature, `nu` viscosity over density.
    pub fn rub(&self, z: f64, speed: f64, warmer: f64, lift: f64, nu: f64) -> [f64; 2] {
        // Rising bubbles stir calm air: 1.2 times their speed for a layer of 1 km.
        let rise = (lift * 1000. * (-warmer).max(0.) * 0.002).cbrt();
        let speed = speed.hypot(1.2 * rise).max(0.1);
        let m = (1. + z / self.wind).ln();
        let share = self.heat_share.unwrap_or_else(|| {
            let re = self.wind * KARMAN * speed / m / nu;
            (2. - 2.46 * re.powf(0.25)).min(0.).exp()
        });
        let h = (1. + z / (self.wind * share)).ln();
        let ri = lift * z * warmer / (speed * speed);
        let f = stirs(ri.max(-10.)) * speed * KARMAN * KARMAN / m;
        [f / m, f / h]
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Near {
    /// Middle of each layer, m, lowest first.
    pub z: Vec<f64>,
    pub(crate) thick: Vec<f64>,
    /// K, reduced to the ground by the dry lapse rate.
    pub theta: Vec<f64>,
    pub q: Vec<f64>,
    /// m/s, along two level axes at a right angle, the second one 90 degrees to
    /// the left of the first as seen from above.
    pub u: Vec<[f64; 2]>,
    pub rho: f64,
    pub cp: f64,
    pub p: f64,
    pub gravity: f64,
    /// Wind that pressure would drive without friction, m/s.
    pub free: [f64; 2],
    /// Twice the spin around the vertical, 1/s.
    pub coriolis: f64,
    pub rough: Rough,
    /// Viscosity over density, m2/s.
    pub nu: f64,
    /// Elimination of the last call of `lowest`, for `finish`.
    swept: Vec<[f64; 4]>,
}
impl Near {
    /// Air at rest over ground with the air `at` it, whose temperature, reduced
    /// to the ground, rises by `warming` K/m.
    pub fn new(z: &[f64], at: &Air, gravity: f64, warming: f64) -> Self {
        let n = z.len();
        assert!((2..=MOST).contains(&n));
        let edge = |i: usize| match i {
            0 => 0.,
            i if i == n => z[n - 1] + 0.5 * (z[n - 1] - z[n - 2]),
            i => 0.5 * (z[i - 1] + z[i]),
        };
        Self {
            z: z.to_vec(),
            thick: (0..n).map(|i| edge(i + 1) - edge(i)).collect(),
            theta: z.iter().map(|z| at.temperature + warming * z).collect(),
            q: vec![at.humidity; n],
            u: vec![[0.; 2]; n],
            rho: at.density(),
            cp: at.capacity(),
            p: at.pressure,
            gravity,
            free: [0.; 2],
            coriolis: 0.,
            rough: Rough::default(),
            nu: at.viscosity / at.density(),
            swept: vec![[0.; 4]; n],
        }
    }
    pub fn t(&self, i: usize) -> f64 {
        self.theta[i] - self.gravity / self.cp * self.z[i]
    }
    pub fn speed(&self, i: usize) -> f64 {
        self.u[i][0].hypot(self.u[i][1])
    }
    /// J/m2, with vapour as in the ground.
    pub fn heat(&self) -> f64 {
        let one = |i| self.thick[i] * (self.cp * self.theta[i] + SUBLIME * self.q[i]);
        (0..self.z.len()).map(|i| self.rho * one(i)).sum()
    }
    /// kg/m2
    pub fn vapour(&self) -> f64 {
        let one = |i| self.rho * self.thick[i] * self.q[i];
        (0..self.z.len()).map(one).sum()
    }

    /// Momentum moves, then heat and vapour are swept from the top down, so
    /// that the ground can solve for both together.
    pub fn lowest(&mut self, surface: f64, dt: f64) -> Lowest {
        let n = self.z.len();
        let rub = self.rough.rub(
            self.z[0],
            self.speed(0),
            self.theta[0] - surface,
            self.gravity / self.theta[0],
            self.nu,
        );
        // Mass exchange between neighbours, kg/(m2 s).
        let mut mix = [0.; MOST];
        for i in 0..n - 1 {
            let dz = self.z[i + 1] - self.z[i];
            let height = 0.5 * (self.z[i] + self.z[i + 1]);
            let length = KARMAN * height / (1. + KARMAN * height / EDDY);
            let bend = |k: usize| ((self.u[i + 1][k] - self.u[i][k]) / dz).powi(2);
            let shear2 = bend(0) + bend(1);
            let buoyancy = self.gravity / self.theta[i] * (self.theta[i + 1] - self.theta[i]) / dz;
            // For rising air S sqrt(1 - 18 Ri) = sqrt(S2 - 18 N2) needs no wind.
            let rate = if buoyancy < 0. {
                (shear2 - 18. * buoyancy).sqrt()
            } else {
                shear2.sqrt() * stirs(buoyancy / shear2.max(1e-9))
            };
            mix[i] = self.rho * (length * length * rate + 0.01) / dz;
        }
        let mut mass = [0.; MOST];
        for (m, d) in mass.iter_mut().zip(&self.thick) {
            *m = self.rho * d / dt;
        }
        // Solves (mass + links) x = mass * old for all layers above the lowest,
        // and leaves the lowest as x = a + b * (what enters from below).
        let sweep = |old: &dyn Fn(usize) -> f64, below: f64| {
            let (mut a, mut b) = ([0.; MOST], [0.; MOST]);
            for i in (0..n).rev() {
                let down = if i == 0 { below } else { mix[i - 1] };
                let (mut d, mut r) = (mass[i] + down, mass[i] * old(i));
                if i + 1 < n {
                    d += mix[i] * (1. - b[i + 1]);
                    r += mix[i] * a[i + 1];
                }
                (a[i], b[i]) = (r / d, if i == 0 { 1. } else { down } / d);
            }
            (a, b)
        };
        // Wind: turn the part that friction holds back, then mix and rub.
        let (s, c) = (-self.coriolis * dt).sin_cos();
        for u in &mut self.u {
            let [x, y] = [u[0] - self.free[0], u[1] - self.free[1]];
            *u = [self.free[0] + x * c - y * s, self.free[1] + x * s + y * c];
        }
        for k in 0..2 {
            let (a, b) = sweep(&|i| self.u[i][k], self.rho * rub[0]);
            let mut last = 0.;
            for i in 0..n {
                last = a[i] + if i == 0 { 0. } else { b[i] * last };
                self.u[i][k] = last;
            }
        }
        let (at, bt) = sweep(&|i| self.theta[i], 0.);
        let (aq, bq) = sweep(&|i| self.q[i], 0.);
        for (i, s) in self.swept.iter_mut().enumerate() {
            *s = [at[i], bt[i], aq[i], bq[i]];
        }
        Lowest {
            t: at[0],
            q: aq[0],
            dt_per_heat: bt[0] / (self.cp * dt),
            dq_per_vapour: bq[0] / dt,
            exchange: self.rho * rub[1],
            cp: self.cp,
            p: self.p,
        }
    }

    /// Takes in what the ground gave during the same step.
    pub fn finish(&mut self, c: &Crossed, dt: f64) {
        let (mut t, mut q) = (c.heat / (self.cp * dt), c.vapour / dt);
        for (i, [at, bt, aq, bq]) in self.swept.iter().enumerate() {
            t = at + bt * t;
            q = aq + bq * q;
            self.theta[i] = t;
            self.q[i] = q;
        }
    }
}
