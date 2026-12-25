pub(crate) use terrain_systems::GRAVITY as G;

/// Rates per metre of face. For a closed cell the hydrostatic rest pressure
/// cancels between opposite faces. Removing it here lets a grid boundary use
/// the same face operation as an interior cell, including at a bed step.
#[derive(Clone, Copy, Default, Debug)]
pub struct Face {
    pub flux: f64,
    pub left: f64,
    pub right: f64,
}

/// Multiplication by g before the square root would round subnormal
/// depths to the wrong characteristic speed, changing the upwind state.
#[inline]
fn celerity(h: f64) -> f64 {
    if h < f64::MIN_POSITIVE {
        h.sqrt() * G.sqrt()
    } else {
        (G * h).sqrt()
    }
}

/// Exact expansion into vacuum evaluated at x/t = 0 (Ritter fan). Cross
/// the dry interface only when the fan's leading edge moves into the gap.
#[inline]
fn dry_front(h: f64, u: f64) -> (f64, f64) {
    let c = celerity(h);
    if u <= -2.0 * c {
        (0.0, 0.0)
    } else if u >= c {
        (h * u, h * (u * u + 0.5 * G * h))
    } else {
        let speed = (u + 2.0 * c) / 3.0;
        let flux = speed * speed * speed / G;
        (flux, 1.5 * speed * flux)
    }
}

/// Signed velocity loss across a wave, with derivative in c = sqrt(g h).
/// Rarefactions follow u ± 2c. Shocks satisfy Rankine-Hugoniot.
#[inline]
fn wave(c: f64, c0: f64) -> (f64, f64, f64) {
    if c <= c0 {
        return (2. * (c - c0), 2., 0.);
    }
    let t = c0 / c;
    let q = (0.5 * (1. + t * t)).sqrt();
    let loss = (c - c0) * (c + c0) / c0 * q;
    (loss, 2. * q / t - (1. - t * t) * t / (2. * q), q)
}

/// Shock defect beyond the rarefaction extrapolation and its first
/// two derivatives in c. For e=c/c0−1 the exact defect is
/// c0*e*((2+e)*sqrt((1+(1+e)^-2)/2)-2). Its first nonzero term is
/// cubic. The retained terms of the Taylor series suffice for e≤1/40.
#[inline(always)]
fn weak_defect(c: f64, c0: f64) -> (f64, f64, f64) {
    let inv = 1. / c0;
    let e = ((c - c0) * inv).max(0.);
    let e2 = e * e;
    let e4 = e2 * e2;
    let h0 = (0.75 - 0.75 * e) + e2 * (47. / 64. - (23. / 32.) * e);
    let h1 = (363. / 512. - 361. / 512. * e) + e2 * (11547. / 16384.);
    let d0 = (2.25 - 3. * e) + e2 * (235. / 64. - 69. / 16. * e) + e4 * (2541. / 512.);
    let dd = (4.5 - 9. * e) + e2 * (235. / 16.);
    (c0 * (e2 * e) * (h0 + e4 * h1), e2 * d0, inv * e * dd)
}

/// One Halley correction to the two-rarefaction upper bound. The
/// nonlinear residual is already O(e³). Sample only subcritical
/// intermediate states well away from either shock and both fan heads.
#[inline(always)]
fn small_wave(c: f64, ca: f64, cb: f64, u: f64, v: f64) -> (f64, f64) {
    let (a, da, dda) = weak_defect(c, ca);
    let (b, db, ddb) = weak_defect(c, cb);
    let f = a + b;
    let fp = 4. + (da + db);
    let dc = f * fp / (fp * fp - 0.5 * f * (dda + ddb));
    let us =
        (0.5 * (u + v) + (ca - cb)) + 0.5 * ((b - a) - dc * ((db - da) - 0.5 * dc * (ddb - dda)));
    (c - dc, us)
}

/// Godunov flux from the two nonlinear shallow-water waves. The linear
/// continuation of both rarefaction curves bounds c from above. On a very
/// thin film the shock on the shallow side gives a much tighter upper bound.
/// This keeps Newton's method on the convex branch as h_right -> 0.
#[inline]
fn wet_flux(a: f64, u: f64, b: f64, v: f64) -> (f64, f64) {
    let ca = celerity(a);
    let cb = celerity(b);
    let mut c = 0.5 * (ca + cb) + 0.25 * (u - v);
    if c <= 0. {
        if u + 2. * ca > 0. {
            return dry_front(a, u);
        }
        if v - 2. * cb < 0. {
            let (q, m) = dry_front(b, -v);
            return (-q, m);
        }
        return (0., 0.);
    }
    let small = ca.min(cb);
    let mut ql = 0.;
    let mut qr = 0.;
    let us = if c <= small {
        0.5 * (u + v) + (ca - cb)
    } else {
        if c - small <= 0.025 * small {
            let (star, speed) = small_wave(c, ca, cb, u, v);
            if speed.abs() < 0.95 * small {
                let hs = star * star / G;
                return (hs * speed, hs * (speed * speed + 0.5 * star * star));
            }
        }
        let large = ca.max(cb);
        if c > 2. * small {
            let bound = small * (small + std::f64::consts::SQRT_2 * ((u - v) + 2. * large));
            c = c.min(bound.sqrt());
        }
        for iteration in 0..10 {
            let (fl, dl, q) = wave(c, ca);
            ql = q;
            let (fr, dr, q) = wave(c, cb);
            qr = q;
            let dc = ((fl + fr) + (v - u)) / (dl + dr);
            if dc.abs() <= 4. * f64::EPSILON * c || iteration == 9 {
                break;
            }
            c -= dc;
        }
        // Across a compressed wave, u* = u + ca Ql - c*² Ql/ca.
        // Eliminate c*² between the two jumps before evaluating u*. In
        // converging films u* can be tiny even when the velocity jumps
        // are O(1). The rarefaction invariant avoids the same subtraction.
        if c <= ca {
            (u + 2. * ca) - 2. * c
        } else if c <= cb {
            (v - 2. * cb) + 2. * c
        } else if a == b {
            0.5 * (u + v)
        } else {
            let wl = ca * qr;
            let wr = cb * ql;
            (wl * (u + ca * ql) + wr * (v - cb * qr)) / (wl + wr)
        }
    };
    // Sample x/t=0, respecting both wave speeds. A rarefaction can
    // straddle the interface, in which case it is sonic at x/t=0.
    // Evaluate shock speed on the compressed side (u* ± c_i Q_i).
    // Using u_i ± c*² Q_i/c_i can round to zero on a receding film
    // and sample the much deeper compressed layer in error.
    if us >= 0. {
        if c <= ca {
            if us >= c {
                return dry_front(a, u);
            }
        } else if us >= ca * ql {
            return (a * u, a * (u * u + 0.5 * G * a));
        }
    } else if c <= cb {
        if us <= -c {
            let (q, m) = dry_front(b, -v);
            return (-q, m);
        }
    } else if -us >= cb * qr {
        return (b * v, b * (v * v + 0.5 * G * b));
    }
    let hs = c * c / G;
    (hs * us, hs * (us * us + 0.5 * c * c))
}

/// Hydrostatic reconstruction with an exact Riemann state for rarefactions,
/// vacuum, and Ritter fronts. One- and two-shock states use a bounded scalar
/// Newton solve. The wet/dry switch and sonic transitions are piecewise smooth.
#[inline]
pub fn face(zl: f64, hl: f64, ul: f64, zr: f64, hr: f64, ur: f64) -> Face {
    // Audusse et al. hydrostatic reconstruction. Subtract the local bed
    // difference to avoid adding small depths to high absolute elevations.
    let dz = zr - zl;
    let a = (hl - dz.max(0.0)).max(0.0);
    let b = (hr - (-dz).max(0.0)).max(0.0);
    if a == 0.0 && b == 0.0 {
        return Face::default();
    }
    if a == b && ul == ur {
        let q = a * ul;
        return Face {
            flux: q,
            left: -q * ul,
            right: q * ur,
        };
    }
    if b == 0.0 {
        let (flux, momentum) = dry_front(a, ul);
        return Face {
            flux,
            left: 0.5 * G * a * a - momentum,
            right: momentum,
        };
    }
    if a == 0.0 {
        let (flux, momentum) = dry_front(b, -ur);
        return Face {
            flux: -flux,
            left: -momentum,
            right: momentum - 0.5 * G * b * b,
        };
    }
    let (flux, momentum) = wet_flux(a, ul, b, ur);
    let pa = 0.5 * G * a * a;
    let pb = 0.5 * G * b * b;
    Face {
        flux,
        left: pa - momentum,
        right: momentum - pb,
    }
}

/// [true bed elevation, liquid depth, normal velocity, body volume / area].
/// Return the wet face, the signed pressure force on the body per unit
/// density and face length [m³/s², positive left to right], and its first
/// vertical moment [m⁴/s² in the bed datum]. Multiply by
/// density, actual common face length and substep seconds exactly once.
/// Drag, start-up, skin shear and vertical buoyancy belong to contact.
#[inline]
pub fn occupied_face(a: [f64; 4], b: [f64; 4]) -> (Face, f64, f64) {
    let [z, h, u, d] = a;
    let [y, k, v, e] = b;
    if d == 0. && e == 0. {
        return (face(z, h, u, y, k, v), 0., 0.);
    }
    // Reconstruct *liquid* above the blocked step. Using h+d as fluid
    // pressure here accelerates arbitrarily thin films as a whole pool.
    let step = (y - z) + (e - d);
    let rates = face(0., h, u, step, k, v);
    let (pressure, moment) = body_pressure_moment(a, b);
    (rates, pressure, moment)
}

/// Signed load on a vertical step and its first vertical moment. The
/// lower column supplies the hydrostatic head up to the wetted crest.
/// Height is in the bed datum. Signs use the common face normal.
#[inline]
fn step_load(z: f64, h: f64, y: f64, k: f64, dz: f64) -> (f64, f64) {
    let (base, water, sign) = if dz > 0. {
        (z, h, 1.)
    } else if dz < 0. {
        (y, k, -1.)
    } else {
        return (0., 0.);
    };
    let wet = water.min(dz.abs());
    let top = water - wet;
    let scale = sign * G * wet;
    let force = 0.5 * scale * (water + top);
    (force, base * force + scale * wet * (water + 2. * top) / 6.)
}

/// Resolve the hydrostatic impulse at a shared face. The visible
/// terrain wall carries the liquid below the higher true bed. The
/// remaining visible step belongs to the displaced body. On a grade
/// there is also a hidden interval under that footprint. A common
/// exterior level fixes its hydrostatic load, including on dry tops.
#[inline]
pub(crate) fn face_loads(a: [f64; 4], b: [f64; 4], support: Option<f64>) -> ((f64, f64), f64) {
    let [z, h, _, d] = a;
    let [y, k, _, e] = b;
    if y < z {
        let ((f, m), ground) = graded_loads(b, a, support);
        return ((-f, -m), -ground);
    }
    if y == z {
        return (step_load(z + d, h, y + e, k, e - d), 0.);
    }
    graded_loads(a, b, support)
}

/// Lower terrain on the left. Keep the force and first moment in
/// integral form since equal opposing loads can still form a couple.
#[inline]
fn graded_loads(
    [z, h, _, d]: [f64; 4],
    [y, k, _, e]: [f64; 4],
    support: Option<f64>,
) -> ((f64, f64), f64) {
    let dz = y - z;
    let total = step_load(z + d, h, y + e, k, dz + (e - d));
    let visible = step_load(z + d, h, y, 0., (dz - d).max(0.));
    let direct = (total.0 - visible.0, total.1 - visible.1);
    if d == 0. {
        return (direct, visible.0);
    }
    let buried = d.min(dz);
    let (mut force, mut moment) = if let Some(surface) = support {
        step_load(z, (surface - z).max(0.), z + buried, 0., buried)
    } else {
        // With only two cells, no exterior stage is known under a dry
        // plateau. Never use the solid thickness as a reservoir. The
        // shared pressure continuation is bounded by the actual liquid
        // heads above the upper terrain, after paying the visible load.
        let overlap = (h + d - dz).min(k + e);
        if overlap <= 0. {
            return (direct, visible.0);
        }
        let pool = 0.5 * G * (h.min(overlap).powi(2) + k.min(overlap).powi(2));
        let budget = (pool - direct.0.abs()).max(0.);
        let (f, m) = step_load(z, dz + overlap, z + buried, 0., buried);
        if f > budget {
            (budget, m * (budget / f))
        } else {
            (f, m)
        }
    };
    force += visible.0;
    moment += visible.1;
    ((total.0 - force, total.1 - moment), force)
}

/// A connected span, including dry occupied cells, uses the water
/// level measured on both open sides. Supply the common stage in the
/// same datum as the bed elevations. The two-point variant cannot
/// recover a submerged pressure gradient from two dry cell tops alone.
#[inline]
pub fn supported_body_pressure_moment(a: [f64; 4], b: [f64; 4], stage: f64) -> (f64, f64) {
    face_loads(a, b, Some(stage)).0
}

#[inline]
pub fn body_pressure_moment(a: [f64; 4], b: [f64; 4]) -> (f64, f64) {
    if (a[3] == 0. && b[3] == 0.) || (a[1] <= 0. && b[1] <= 0.) {
        return (0., 0.);
    }
    face_loads(a, b, None).0
}

/// Compatibility adapter for callers using a single centre of pressure.
/// A cancelling resultant has no finite unique line of action. Use
/// body_pressure_moment for all wrench calculations.
#[inline]
pub fn body_pressure(a: [f64; 4], b: [f64; 4]) -> (f64, f64) {
    let (f, m) = body_pressure_moment(a, b);
    let low = a[0].min(b[0]);
    let high = (a[0] + a[1] + a[3]).max(b[0] + b[1] + b[3]);
    if f == 0. {
        (0., 0.)
    } else {
        (f, (m / f).clamp(low, high))
    }
}

/// Fluid-only compatibility adapter. A mobile body also needs the reaction
/// returned by [`occupied_face`].
#[inline]
pub fn displaced_face(a: [f64; 4], b: [f64; 4]) -> Face {
    occupied_face(a, b).0
}
