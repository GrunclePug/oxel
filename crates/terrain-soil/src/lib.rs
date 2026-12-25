//! How loose ground carries load, shears, packs, slides and breaks up, in SI.
//! [`native`] holds the layered column. The functions here are the shared
//! pressure, sinkage and shear relations.

pub mod native;

/// g(N) with fractional passes. exp_m1 preserves increments as retention tends to 1.
pub fn soil_cycles(a: f64, retention: f64, passes: f64) -> f64 {
    if passes <= 1.0 || a <= 0.0 {
        return 1.0;
    }
    if retention >= 1.0 {
        return 1.0 + a * (passes - 1.0);
    }
    if retention <= 0.0 {
        return 1.0 + a;
    }
    1.0 - a * (retention.ln() * (passes - 1.0)).exp_m1() / (1.0 - retention)
}

#[inline]
fn modulus(k_phi: f64, k_c: f64, width: f64) -> f64 {
    k_phi + k_c / if width < 0.05 { 0.05 } else { width }
}

/// Bekker loading branch above the yield offset in Pa. Width and sinkage in m.
pub fn soil_pressure(k_phi: f64, k_c: f64, n: f64, width: f64, g: f64, depth: f64) -> f64 {
    if g <= 0. || n <= 0. || depth <= 0. {
        return 0.;
    }
    let k = modulus(k_phi, k_c, width);
    if k <= 0.0 {
        return 0.0;
    }
    k * (depth / g).powf(n)
}

/// Inverse of soil_pressure. The caller has already deducted the yield offset.
pub fn soil_sinkage(k_phi: f64, k_c: f64, n: f64, width: f64, g: f64, excess_pa: f64) -> f64 {
    let k = modulus(k_phi, k_c, width);
    if k <= 0.0 || excess_pa <= 0.0 || n <= 0. || g <= 0. {
        return 0.0;
    }
    g * (excess_pa / k).powf(1.0 / n)
}

pub fn soil_janosi(limit: f64, slip_m: f64, length_m: f64) -> f64 {
    if length_m <= 0.0 || slip_m <= 0.0 || limit <= 0.0 {
        return 0.0;
    }
    -limit * (-slip_m / length_m).exp_m1()
}

/// Moisture bridge in radians with zero slope at dry, optimum and saturated endpoints.
pub fn soil_repose(dry: f64, damp: f64, saturated: f64, optimum: f64, moisture: f64) -> f64 {
    let m = moisture.clamp(0.0, 1.0);
    let (from, to, t) = if m <= optimum {
        (dry, damp, if optimum > 0.0 { m / optimum } else { 0.0 })
    } else {
        (damp, saturated, (m - optimum) / (1.0 - optimum))
    };
    from + (to - from) * t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_endpoint_and_invalid_contact_domains() {
        assert!(soil_pressure(1., 0., 1., f64::NAN, 1., 0.1).is_nan());
        assert!(soil_sinkage(1., 0., 1., f64::NAN, 1., 0.1).is_nan());
        assert_eq!(soil_cycles(0.1, 1., 2.), 1.1);
        assert_eq!(soil_cycles(0.1, 0., 2.), 1.1);
        assert_eq!(soil_pressure(1., 1., 1., 1., 0., 0.1), 0.);
        assert_eq!(soil_sinkage(1., 1., 0., 1., 1., 0.1), 0.);
        assert!((soil_repose(0.5, 1.1, 0.3, 0.99995, 1.) - 0.3).abs() < 1e-12);
    }

    #[test]
    fn pressure_sinkage_are_inverse_in_both_orders() {
        for width in [0.04, 0.35, 0.75] {
            for n in [0.72, 1.0, 1.1, 2.2] {
                for cycles in [1.0, 1.37, 5.0, 10_000.0] {
                    let g = soil_cycles(0.1, 0.72, cycles);
                    for z in [0.0, 1e-5, 0.025, 0.5] {
                        let pressure = soil_pressure(210e3, 850., n, width, g, z);
                        let back = soil_sinkage(210e3, 850., n, width, g, pressure);
                        assert!((z - back).abs() < 1e-13);
                    }
                }
            }
        }
        assert_eq!(soil_sinkage(200e3, 0., 1.1, 0.35, 1., -1.), 0.);
        assert!((soil_pressure(210e3, 850., 1., 0.5, 1., 0.1) - 21170.).abs() < 1e-10);
    }

    #[test]
    fn increments_reproduce_measured_ratio_and_saturate() {
        let a = 0.054766;
        let q = 0.735087;
        let g = |n| soil_cycles(a, q, n);
        assert_eq!(g(1.), 1.);
        assert!((g(2.) - 1. - a).abs() < 1e-14);
        assert!(((g(3.) - g(2.)) / a - q).abs() < 1e-13);
        assert!((g(1000.) - 1. - a / (1. - q)).abs() < 1e-14);
        assert!((soil_cycles(0.1, 1. - 1e-14, 1.01) - 1.001).abs() < 1e-14);
    }

    #[test]
    fn shear_and_cohesive_slope_endpoints() {
        assert_eq!(soil_janosi(1000., 0., 0.01), 0.);
        assert!((soil_janosi(1000., 0.01, 0.01) - 632.1205588285577).abs() < 1e-10);
        assert_eq!(soil_janosi(1000., 40., 0.01), 1000.);
        let a = |m| soil_repose(0.45, 1.1, 0.25, 0.4, m);
        for (m, angle) in [
            (-1., 0.45),
            (0.2, 0.775),
            (0.4, 1.1),
            (0.7, 0.675),
            (1.5, 0.25),
        ] {
            assert!((a(m) - angle).abs() < 1e-14);
        }
    }
}
