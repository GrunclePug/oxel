//! A packet represents many drops sharing a velocity and composition.
//! The liquid volume determines its inventory. Its aerodynamic size comes
//! from the emitting tread, independent of the integration timestep.
use crate::{SURFACE_TENSION, WATER_DENSITY, spatial::*, tread_data::*};
use oxel_systems::GRAVITY as G;
const MU_AIR: f64 = 1.81e-5;

/// Number-mean diameter in metres before the slow-drip cap. Only
/// 18 m/s is explicitly paired with We. Other speeds assume the same
/// groove width and water. The two endpoint means are 300 and 750 µm.
pub(crate) fn mean_diameter(speed_mps: f64) -> f64 {
    if speed_mps.is_finite() && speed_mps != 0. {
        HIGH_D10_M * (speed_mps.abs() / HIGH_SPEED_MPS).powf(2. * WE_EXPONENT)
    } else {
        f64::INFINITY
    }
}

/// Two Gaussian nodes for a smooth, unresolved tread. Before the
/// capillary limit these match measured number moments zero to three.
pub fn tread_spectrum(speed_mps: f64) -> [(f64, f64); 2] {
    diameter_pair(mean_diameter(speed_mps), None)
}

/// Return (diameter in m, volume fraction) for the fine and coarse
/// paths. The table partitions the measured histogram into pairs with
/// identical area per liquid volume. Apply the slow-drip cap to each
/// diameter separately, conserving its share of liquid.
pub(crate) fn diameter_pair(d10: f64, ordinate: Option<f64>) -> [(f64, f64); 2] {
    use crate::diameter_pairs::PAIRS;
    let (sizes, weight) = if let Some(u) = ordinate {
        let i = PAIRS.partition_point(|row| row[0] <= u);
        let [_, fine, coarse, w] = PAIRS[i.min(PAIRS.len() - 1)];
        ([fine, coarse], w)
    } else {
        (RELATIVE_DIAMETERS, FINE_VOLUME_FRACTION)
    };
    let cap = 2. * (SURFACE_TENSION / (G * WATER_DENSITY)).sqrt();
    let [fine, coarse] = sizes.map(|ratio| (ratio * d10).min(cap));
    [(fine, weight), (coarse, 1. - weight)]
}

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Spray {
    pub position: [f64; 3],
    pub velocity: [f64; 3],
    pub volume: f64,
    /// Volumes in m³, same lane order as Column.water.cargo.
    pub cargo: [f64; 16],
    /// Effective D32 [m], treated as a single-size cohort.
    pub diameter: f64,
    /// Original volume [m³] for the single-drop diameter bound on a
    /// quadrature node. Zero for full packets. Only volume enters stock
    /// and momentum balances.
    pub parent_volume_m3: f64,
    /// Full axial strip and full birth-time extents in world metres.
    pub spray_strip: [f64; 3],
    pub spray_arc: [f64; 3],
    /// Legacy t² law for a nonzero interval. [0,0] denotes a symmetric
    /// source with signed spread and uniform support ±sqrt(3) deviations.
    pub spray_interval: [f64; 2],
    /// Duration represented by the source-time extent, in seconds.
    pub emission_s: f64,
    /// World-space one standard deviation of the cohort about its mean
    /// in metres. Add its outer product to the source footprint covariance.
    pub spray_spread: [f64; 3],
    /// Corresponding deviation in m/s, integrated in the same air as the mean.
    pub spray_velocity_spread: [f64; 3],
    /// Random motion left by the break-up, alike in all directions. One
    /// standard deviation of velocity in m/s and of the place it led to in m.
    pub scatter_mps: f64,
    pub scatter_m: f64,
}

/// Walton & Prewett (1949), rotating-disc estimate for nearly monodisperse
/// direct shedding. D10 ≈ D32 is a hypothesis on tyres, not a measured fit.
/// Limit slow drips by the diameter at one gravitational capillary length
/// of radius. Contact already rejects emersion below the Weber threshold.
pub fn tread_diameter(radius: f64, spin: f64) -> f64 {
    let g_limit = 2. * (SURFACE_TENSION / (G * WATER_DENSITY)).sqrt();
    let scale = 2. * radius * spin * spin;
    if scale <= 0. {
        return g_limit;
    }
    (3.8 * (SURFACE_TENSION / (WATER_DENSITY * scale)).sqrt()).min(g_limit)
}

/// Terminal fall speed in still air. Linear interpolation through every
/// other small-drop measurement in Gunn & Kinzer (1949), then Atlas et al.
/// (1973) over 0.6–5.8 mm. The intermediate sizes are withheld in tests.
fn terminal(d: f64) -> f64 {
    if d < 0.0006 {
        let u = d * 5000.;
        debug_assert!(u >= 0.5);
        if u < 1. {
            return 0.27 + (u - 0.5) * 0.9;
        }
        if u < 2. {
            return 0.72 + (u - 1.) * 0.90;
        }
        let hi = 9.65 - 10.3 * (-0.36f64).exp();
        return 1.62 + (u - 2.) * (hi - 1.62);
    }
    9.65 - 10.3 * (-600. * d).exp()
}
impl Spray {
    /// The same two equal-mass samples used by the air integrator, in
    /// minus/plus order. A panel can intercept just one of these paths.
    /// Keep the parent aerodynamic diameter for the contact sweep. The
    /// split is a quadrature of the distribution, even for a single drop.
    #[inline]
    pub fn flight_nodes(&self) -> [Self; 2] {
        [-1., 1.].map(|sign| Self {
            position: add(self.position, mul(self.spray_spread, sign)),
            velocity: add(self.velocity, mul(self.spray_velocity_spread, sign)),
            volume: 0.5 * self.volume,
            parent_volume_m3: self.volume.max(self.parent_volume_m3),
            cargo: self.cargo.map(|v| 0.5 * v),
            spray_spread: [0.; 3],
            spray_velocity_spread: [0.; 3],
            spray_interval: [0.; 2],
            ..*self
        })
    }

    /// Recombine after non-transferring contact, in flight_nodes order.
    /// Signed half-differences retain all position/velocity cross moments.
    /// The remaining source strip and arc are first-moment approximations
    /// when the two parts struck different surfaces. Keep parent stocks.
    #[inline]
    pub fn set_flight_nodes(&mut self, [a, b]: &[Self; 2]) {
        let mean = |x, y| mul(add(x, y), 0.5);
        let deviation = |x, y| mul(add(y, mul(x, -1.)), 0.5);
        self.position = mean(a.position, b.position);
        self.velocity = mean(a.velocity, b.velocity);
        self.spray_spread = deviation(a.position, b.position);
        self.spray_velocity_spread = deviation(a.velocity, b.velocity);
        self.spray_strip = mean(a.spray_strip, b.spray_strip);
        self.spray_arc = mean(a.spray_arc, b.spray_arc);
    }

    pub fn suspension(&self) -> [f64; 3] {
        if self.volume > 0. {
            std::array::from_fn(|k| self.cargo[k + 1] / self.volume)
        } else {
            [0.; 3]
        }
    }

    pub fn drop_diameter(&self) -> f64 {
        if self.volume <= 0. {
            return 0.;
        }
        let d = if self.diameter > 0. {
            self.diameter
        } else {
            tread_diameter(0., 0.)
        };
        let available = self.volume.max(self.parent_volume_m3);
        if std::f64::consts::PI / 6. * d * d * d > available {
            (6. * available / std::f64::consts::PI).cbrt()
        } else {
            d
        }
    }

    /// Implicit midpoint with viscous + form drag in still air. The
    /// atmosphere is the sink of the horizontal momentum lost in flight.
    /// The scalar quadratic for midpoint speed is solved analytically.
    pub fn step(&mut self, dt: f64) {
        if !dt.is_finite()
            || dt <= 0.
            || !self.volume.is_finite()
            || self.volume <= 0.
            || !self
                .velocity
                .into_iter()
                .chain(self.spray_velocity_spread)
                .all(f64::is_finite)
        {
            return;
        }
        let d = self.drop_diameter().max(1e-6);
        let old = self.velocity;
        let measured = d.max(0.0001);
        let terminal_speed = terminal(measured);
        let stokes = 18. * MU_AIR / WATER_DENSITY;
        let linear = (stokes / (measured * measured)).min(G / terminal_speed);
        let quadratic = (G / terminal_speed - linear) / terminal_speed;
        if self.scatter_mps != 0. {
            // Drag slows the random part with the mean flow it rides on.
            let rate = stokes / (d * d).min(measured * measured) + quadratic * norm(self.velocity);
            let gone = -(-rate * dt).exp_m1();
            self.scatter_m += self.scatter_mps * gone / rate;
            self.scatter_mps *= 1. - gone;
        }
        let advance = |v: V| {
            if d >= 0.0001 {
                return fly(v, dt, linear, quadratic);
            }
            let a = fly_mist(v, dt, d, stokes / (d * d));
            if d <= 0.00005 {
                return a;
            }
            // Transition over the octave below the smallest measured
            // point. Extrapolate its form coefficient as 1/d.
            let b = fly(v, dt, stokes / (d * d), quadratic * measured / d);
            let s = d / 0.00005 - 1.;
            let t = s * s * (3. - 2. * s);
            let blend = |x, y| add(mul(x, 1. - t), mul(y, t));
            (blend(a.0, b.0), blend(a.1, b.1))
        };
        // Independent velocity quadrature is essential here. The drag on
        // a fast drop is not given by drag at the mean speed. Advance only
        // relative displacements, so a chart shift preserves the spread.
        if self.spray_velocity_spread == [0.; 3] {
            let (travel, v) = advance(self.velocity);
            self.position = add(self.position, travel);
            self.velocity = v;
            self.update_birth_extent(old);
            return;
        }
        let [(slow, u), (fast, v)] =
            [-1., 1.].map(|s| advance(add(self.velocity, mul(self.spray_velocity_spread, s))));
        self.position = add(self.position, mul(add(slow, fast), 0.5));
        self.velocity = mul(add(u, v), 0.5);
        self.spray_spread = add(self.spray_spread, mul(add(fast, mul(slow, -1.)), 0.5));
        self.spray_velocity_spread = mul(add(v, mul(u, -1.)), 0.5);
        self.update_birth_extent(old);
    }

    fn update_birth_extent(&mut self, old: V) {
        // d(position)/d(birth time) = outlet velocity - current velocity.
        // Exact first variation for flight in autonomous still air.
        self.spray_arc = add(
            self.spray_arc,
            mul(add(old, mul(self.velocity, -1.)), self.emission_s),
        );
    }

    /// A slip wall suppresses normal dispersion when the cloud reaches
    /// the panel. Tangential velocity and the corresponding spread remain.
    pub fn constrain_spread(&mut self, normal: V) {
        for v in [
            &mut self.spray_strip,
            &mut self.spray_spread,
            &mut self.spray_velocity_spread,
            &mut self.spray_arc,
        ] {
            *v = add(*v, mul(normal, -dot(*v, normal)));
        }
    }
}

fn fly(mut v: V, dt: f64, linear: f64, quadratic: f64) -> (V, V) {
    let mut position = [0.; 3];
    let bound = linear + quadratic * ((v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt() + G * dt);
    // Sub-stepping limits overshoot on the first airborne interval.
    let n = (dt * bound).ceil().clamp(1., 32.) as usize;
    let h = dt / n as f64;
    // Micrometre fragments stop in less than a substep. Once the
    // work cap is reached switch to L-stable implicit Euler. Both
    // schemes solve for the velocity used to advance position.
    let theta = if h * bound > 1. { 1. } else { 0.5 };
    let stage = theta * h;
    let a = 1. + stage * linear;
    for _ in 0..n {
        let mut rhs = v;
        rhs[1] -= stage * G;
        let r = (rhs[0] * rhs[0] + rhs[1] * rhs[1] + rhs[2] * rhs[2]).sqrt();
        let factor = 2. / (a + (a * a + 4. * stage * quadratic * r).sqrt());
        for (j, w) in rhs.into_iter().enumerate() {
            let mean = w * factor;
            position[j] += h * mean;
            v[j] = if theta == 1. { mean } else { 2. * mean - v[j] };
        }
    }
    (position, v)
}

/// Schiller–Naumann for mist below the measured rain range. Exponential
/// midpoint integrates the Stokes part and gravity without a stiff-step
/// limit. Air at 20 °C, continuum drag, no wind or evaporation.
fn fly_mist(mut v: V, dt: f64, d: f64, linear: f64) -> (V, V) {
    let reynolds = d * 1.204 / MU_AIR;
    let rate = |velocity| {
        let re = norm(velocity) * reynolds;
        linear * (1. + 0.15 * re.powf(0.687))
    };
    let mut travel = [0.; 3];
    let mut left = dt;
    let mut elapsed = 0.;
    while left > 0. {
        let k0 = rate(v);
        // After 16 viscous relaxation times, the launch perturbation
        // has decayed to <1.2e-7 of its initial value.
        let h = if elapsed * linear >= 16. {
            left
        } else {
            left.min(0.25 / k0)
        };
        assert!(h > 0. && left - h < left, "unresolvable spray flight step");
        let mut mid = mul(v, (-0.5 * k0 * h).exp());
        mid[1] += G * (-0.5 * k0 * h).exp_m1() / k0;
        let k = rate(mid);
        let drop = -(-k * h).exp_m1();
        let a = drop / k;
        travel = add(travel, mul(v, a));
        travel[1] -= G * (h - a) / k;
        v = mul(v, 1. - drop);
        v[1] -= G * a;
        elapsed += h;
        left -= h;
    }
    (travel, v)
}
