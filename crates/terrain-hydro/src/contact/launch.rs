use super::pickup::Pickup;
use super::*;
use terrain_systems::GRAVITY;

/// Random velocity of drops torn from a jet over its speed relative to the
/// water it came from. Turbulence in such jets measures 5 to 10 %.
const BREAKUP: f64 = 0.08;

/// The last angle in radians up to which the rim is under water on its way from the
/// bottom, 0, to the top, or None if all of it is. `under` gives the water over a
/// point of it in metres, and less than any number where there is none. It is asked
/// a lot, so a line through the last two answers says where to ask next.
fn waterline(mut under: impl FnMut(f64) -> f64) -> Option<f64> {
    use std::f64::consts::PI;
    const PARTS: usize = 12;
    const FINE: f64 = PI / PARTS as f64 / (1 << 18) as f64;
    let [mut lo, mut hi] = [None, Some((PI, under(PI)))];
    if hi.is_some_and(|h| h.1 >= 0.) {
        return None;
    }
    for k in (0..PARTS).rev() {
        let angle = k as f64 * (PI / PARTS as f64);
        let here = (angle, under(angle));
        if here.1 >= 0. {
            lo = Some(here);
            break;
        }
        hi = Some(here);
    }
    let (mut lo, hi) = (lo?, hi?);
    let (mut last, mut hi) = ([lo, hi], hi.0);
    let mut asked = 0;
    while hi - lo.0 > FINE {
        let [(a, f), (b, g)] = last;
        let line = b - g * (b - a) / (g - f);
        asked += 1;
        let next =
            if !line.is_finite() || !(lo.0..=hi).contains(&line) || asked > 6 && asked % 2 == 0 {
                0.5 * (lo.0 + hi)
            } else if line - lo.0 < 0.5 * FINE {
                // Close enough on this side. The other one has to come near as well.
                lo.0 + 0.9 * FINE
            } else if hi - line < 0.5 * FINE {
                hi - 0.9 * FINE
            } else {
                line
            };
        let here = (next, under(next));
        last = [last[1], here];
        if here.1 >= 0. {
            lo = here;
        } else {
            hi = next;
        }
    }
    Some(lo.0)
}

/// A tread pocket only loses water at an upward waterline crossing. A
/// Weber threshold compares vertical inertia to water surface tension.
/// The full parcel (including mixed mineral stock) leaves the donor once.
pub(super) fn eject_tread(
    q: &Immersion,
    side: V,
    vertical: V,
    (shaft, ds, out_of_it): (V, f64, f64),
    tread: Option<groove::Passage<'_>>,
    domain: &mut impl WaterDomain,
    out: &mut Reaction,
) {
    let spin = q.omega + dot(q.angular_velocity, q.axle);
    if !spin.is_finite()
        || spin.abs() * q.dt <= f64::EPSILON
        || q.lug_height <= 0.
        || (tread.is_none() && (q.void_fraction <= 0. || q.coverage >= 1.))
        || vertical[1] < 1e-8
    {
        return;
    }
    let on_rim = |angle: f64| {
        let (s, c) = angle.sin_cos();
        add(
            shaft,
            mul(
                add(mul(side, -spin.signum() * s), mul(vertical, -c)),
                q.radius,
            ),
        )
    };
    // The hub may be just below the yielding bed. Bracket the free
    // surface from underneath, then test the bed at the release point.
    // Requiring a point strictly inside a film missed both boundaries
    // when the wetted arc spanned less than a sampling interval.
    let under = |r: V, gauge: Option<Incident>, grid: &mut dyn WaterDomain| {
        let x = add(q.position, r);
        let Some((c, _)) = grid.water_cell(x[0], x[2]) else {
            return f64::NEG_INFINITY;
        };
        if c.water.depth <= 0. {
            return f64::NEG_INFINITY;
        }
        let local = c.water.bed;
        let depth = c.water.depth;
        let head = match gauge {
            Some(s) if s.head_per_bed == 0. => s.head_at(local, x),
            Some(s) => s.head_at(bed_at(grid, x).unwrap_or(local), x),
            None => {
                let (bed, h) = local_film(grid, x, local, depth);
                bed + h
            }
        };
        head - x[1]
    };
    // Bracket the last rising crossing. Sample this same waterline at
    // each end of a moving source's birth interval, including on slopes.
    let pi = std::f64::consts::PI;
    let crossing = |shift: V, gauge: Option<Incident>, grid: &mut dyn WaterDomain| {
        waterline(|angle| under(add(shift, on_rim(angle)), gauge, grid))
    };
    let omega = add(q.angular_velocity, mul(q.axle, q.omega));
    let inlet = |offset: V, domain: &mut dyn WaterDomain| {
        let ambient = incident(q, add(shaft, offset), side, domain);
        let lo = crossing(offset, ambient, domain)?;
        let r = add(on_rim(lo), offset);
        let position = add(q.position, r);
        let (source, _) = domain.water_cell(position[0], position[2])?;
        let local = source.water.bed;
        let h = source.water.depth;
        let (elevation, h) = if ambient.is_some() {
            (bed_at(domain, position).unwrap_or(local), h)
        } else {
            local_film(domain, position, local, h)
        };
        if position[1] < elevation {
            return None;
        }
        let depth = ambient.map_or(h, |s| s.head_at(elevation, position) - elevation);
        let bottom = add(add(q.position, on_rim(0.)), offset);
        let gap = bed_at(domain, bottom).map_or(q.lug_height, |bed| bottom[1] - bed);
        (lo > 0. && depth > 0.).then_some((lo, ambient, gap, depth))
    };
    let Some((mut lo, mut ambient, gap, depth)) = inlet([0.; 3], domain) else {
        return;
    };
    let loading = |angle, gap, depth| {
        // The sweep adds each bin's axial lever to the strip centre.
        let rim = add(q.velocity, cross(omega, on_rim(angle)));
        groove::Film::new(q, spin, vertical[1], angle, gap, depth, rim[1])
    };
    let fill = loading(lo, gap, depth);
    let (mouth, offset) = if let Some(t) = tread {
        let sweep = spin.abs() * q.dt;
        let Some(mut m) = t.tread.sweep(q, on_rim(lo), ds, sweep, fill) else {
            return;
        };
        // A shoulder pocket need not lie at the strip midpoint. Re-solve
        // the waterline at its centre of flow before placing the outlet.
        // Re-integrate when the new contact angle spans different rows.
        let mut offset = mul(q.axle, m.offset);
        if m.offset.abs() > 1e-12 {
            let Some((angle, gauge, clearance, h)) = inlet(offset, domain) else {
                return;
            };
            if angle != lo || clearance != gap || h != depth {
                let fill = loading(angle, clearance, h);
                let Some(new) = t.tread.sweep(q, on_rim(angle), ds, sweep, fill) else {
                    return;
                };
                if (new.offset - m.offset).abs() > 1e-12 {
                    offset = mul(q.axle, new.offset);
                    let Some((angle, gauge, _, _)) = inlet(offset, domain) else {
                        return;
                    };
                    lo = angle;
                    ambient = gauge;
                } else {
                    lo = angle;
                    ambient = gauge;
                }
                m = new;
            } else {
                ambient = gauge;
            }
        }
        (m, offset)
    } else {
        let open = q.void_fraction * (1. - q.coverage).clamp(0., 1.);
        (
            groove::Mouth {
                water: open
                    * fill.retained(
                        q.lug_height,
                        fill.fraction(open * fill.capacity(q.lug_height)),
                    ),
                length: q.lug_height,
                offset: 0.,
                width: ds,
            },
            [0.; 3],
        )
    };
    // Under the water that closes over the tyre no groove gets to throw.
    let groove = mouth.water * out_of_it;
    let on_rim = |angle| add(on_rim(angle), offset);
    let r = on_rim(lo);
    let position = add(q.position, r);
    let rim = add(q.velocity, cross(omega, r));
    if rim[1] <= 0.
        || groove <= 0.
        || (tread.is_none() && WATER_DENSITY * rim[1] * rim[1] * groove < SURFACE_TENSION)
    {
        return;
    }
    let arc = (spin * q.radius).abs() * q.dt;
    let mut pickup = Pickup::measure(domain, position, arc * ds, groove);
    let all = pickup.whole();
    if all.volume <= 0. {
        return;
    }
    // FHWA-RD-79-84 pp. 42–44 distinguish internal shear from the
    // mean velocity at the mouth. Sweep the release point along the rim
    // while a pocket drains. Never load the descending, re-wetting arc.
    let mass = WATER_DENSITY * all.volume;
    let source = all.momentum.map(|p| p / mass);
    let accel = spin * spin * q.radius + GRAVITY * vertical[1] * lo.cos();
    if accel <= 0. {
        return;
    }
    let phase = spin.abs() * (2. * mouth.length / accel).sqrt();
    // At low slip a tread point can be nearly still at emergence and
    // moving at twice the hub speed at the crest. Test work where the
    // film actually exits. Apply the finite-band check below as well.
    let can_lift = |angle: f64| {
        let lever = on_rim(angle);
        let dv = add(add(q.velocity, cross(omega, lever)), mul(source, -1.));
        let x = (angle - lo) / phase;
        let y = if x <= 1. {
            0.
        } else {
            (1. - 1. / (x * x)).sqrt()
        };
        let f = velocity_fraction(y);
        let yaw_fix = all.yaw + cross(add(r, mul(lever, -1.)), all.momentum)[1];
        let work = (0.5 * f - 1.) * f * dot(dv, dv)
            + GRAVITY * (lever[1] - r[1])
            + 0.5 * dot(source, source);
        mass * work + omega[1] * yaw_fix
            <= all.kinetic + (all.potential - 2. * outlet_cdf(x) * all.drawdown).min(0.)
    };
    // Newly emerged fluid must be able to reach the knee before the
    // faster tail can lift it. A feasible crest alone is insufficient.
    let knee = (lo + phase).min(pi);
    let (mut low, mut top) = if !can_lift(knee) {
        (lo, knee)
    } else if knee < pi && !can_lift(pi) {
        (knee, pi)
    } else {
        (pi, pi)
    };
    if low < top {
        for _ in 0..18 {
            let mid = (low + top) * 0.5;
            if can_lift(mid) {
                low = mid;
            } else {
                top = mid;
            }
        }
        top = low;
    }
    let xmax = (top - lo) / phase;
    let end = outlet_cdf(xmax);
    if !end.is_finite() || end <= 0. {
        return;
    }
    let turn = add(
        q.angular_velocity,
        mul(q.axle, -dot(q.axle, q.angular_velocity)),
    );
    let drift = add(q.velocity, cross(turn, r));
    let births = [-0.5 * q.dt, 0.5 * q.dt].map(|t| {
        // Sample the displaced gauge as well as the rim. A level pair
        // along the rolling direction can still move up a cross slope.
        let shift = mul(drift, t);
        let gauge = incident(q, add(add(shaft, offset), shift), side, domain);
        let angle = if let Some((a, b)) = ambient.zip(gauge).filter(|(a, b)| {
            a.head_per_bed == 0.
                && b.head_per_bed == 0.
                && a.cross_grade == 0.
                && b.cross_grade == 0.
        }) {
            (lo.cos() + (shift[1] - (b.head - a.head)) / (q.radius * vertical[1]))
                .clamp(-1., 1.)
                .acos()
        } else {
            crossing(add(offset, shift), gauge, domain).unwrap_or(lo)
        };
        let g = spin * spin * q.radius + GRAVITY * vertical[1] * angle.cos();
        let arc = if g > 0. {
            phase * (accel / g).sqrt()
        } else {
            phase
        };
        (t, angle, arc)
    });
    let d10 = crate::spray::mean_diameter(q.radius * spin);
    let start = tread.map(|pass| pass.donor_phase());
    let mut a = 0.;
    let cuts = if tread.is_some() {
        let knee = if end > 2. / 3. { 2. / 3. } else { 0.5 * end };
        [knee, end, end]
    } else if end > 2. / 3. {
        // Emptying time has a long tail. Bisect in log time.
        [2. / 3., outlet_cdf(xmax.sqrt()), end]
    } else {
        [end / 3., end * (2. / 3.), end]
    };
    'bands: for b in cuts {
        let share = b - a;
        if share <= 0. {
            continue;
        }
        let sizes = tread.map(|pass| pass.sizes(a > 0.));
        let fractions = pickup.fractions(start, a, b, all.volume);
        let water = pickup.take(fractions);
        let mass = WATER_DENSITY * water.volume;
        if mass <= 0. {
            a = b;
            continue;
        }
        let inlet = water.momentum.map(|p| p / mass);
        let (x1, f1, x2, f2) = if let Some(pass) = tread {
            // One independent trajectory from each part of the outlet law. The row of
            // the tread that it stands for is millimetres long. The break-up drives its
            // drops apart many times faster than the turn of the tyre along that row.
            let (x, f) = outlet_node(a + share * pass.ordinate(a > 0.));
            (x.min(xmax), f, x.min(xmax), f)
        } else {
            outlet_band(a, b)
        };
        a = b;
        let node = |x: f64, f: f64| {
            let lever = on_rim(lo + phase * x);
            let surface = add(q.velocity, cross(omega, lever));
            (lever, add(inlet, mul(add(surface, mul(inlet, -1.)), f)))
        };
        let (r1, v1) = node(x1, f1);
        let (r2, v2) = node(x2, f2);
        let lever = mul(add(r1, r2), 0.5);
        let velocity = mul(add(v1, v2), 0.5);
        let spread = mul(add(r2, mul(r1, -1.)), 0.5);
        let vspread = mul(add(v2, mul(v1, -1.)), 0.5);
        let delta = mul(add(velocity, mul(inlet, -1.)), mass);
        let yaw_fix = water.yaw + cross(add(r, mul(lever, -1.)), water.momentum)[1];
        // The mean of (r ± dr) × (v ± dv) includes dr × dv. Charge
        // its equal and opposite angular impulse at the releasing wheel
        // together with the donor-to-rim correction about the vertical.
        let mut couple = mul(cross(spread, vspread), -mass);
        couple[1] += yaw_fix;
        // Charge the actual resolved launch, its kinetic variance and
        // potential energy separately for every accepted cohort. The
        // reaction point and the work point must be the same.
        let work = -dot(delta, add(q.velocity, cross(omega, lever)))
            + dot(omega, couple)
            + 0.5 * mass * (dot(velocity, velocity) + dot(vspread, vspread))
            - water.kinetic
            - (water.potential - water.drawdown).min(0.)
            + mass * GRAVITY * (lever[1] - r[1]);
        if !work.is_finite() || work > 0. {
            continue;
        }
        let [first, last] = births.map(|(t, angle, arc)| {
            let left = on_rim((angle + arc * x1).min(pi));
            let right = on_rim((angle + arc * x2).min(pi));
            add(
                mul(add(q.velocity, cross(turn, lever)), t),
                mul(add(left, right), 0.5),
            )
        });
        let extent = add(last, mul(first, -1.));
        let mut spectrum = crate::spray::diameter_pair(d10, sizes.map(|s| s[0]));
        if let Some([_, pick]) = sizes {
            // All of it as one of the two, each as often as it has a share.
            let [fine, coarse] = &mut spectrum;
            (fine.1, coarse.1) = if pick < fine.1 { (1., 0.) } else { (0., 1.) };
        }
        for (diameter, weight) in spectrum.into_iter().rev() {
            if weight * water.volume <= 0. {
                continue;
            }
            let part = Spray {
                diameter,
                position: add(q.position, lever),
                velocity,
                spray_spread: spread,
                spray_velocity_spread: vspread,
                spray_arc: add(extent, mul(velocity, -q.dt)),
                volume: weight * water.volume,
                cargo: water.cargo.map(|c| c * weight),
                spray_strip: mul(q.axle, mouth.width),
                emission_s: q.dt,
                scatter_mps: BREAKUP * norm(add(velocity, mul(inlet, -1.))),
                ..Default::default()
            };
            if !domain.eject(part) {
                break 'bands;
            }
            pickup.accept(fractions, weight);
            out.spray_m3 += part.volume;
            out.at(lever, mul(delta, -weight));
            out.moment = add(out.moment, mul(couple, weight));
        }
    }
    pickup.publish(domain);
}

/// Fraction discharged by dimensionless time x=t/sqrt(2L/a).
/// A layer at s in [0,1] travels L*x²*(1-s²). Integrating the fraction
/// that reaches the mouth over s caps each layer at its own stock.
fn outlet_cdf(x: f64) -> f64 {
    if x <= 1. {
        return (2. / 3.) * x * x;
    }
    let y = (1. - 1. / (x * x)).sqrt();
    (2. / 3.) * (1. + y * y / (1. + y))
}

/// Invert discharged mass and compute the velocity carried by the
/// remaining open layers. Integrate (s²-s⁴) / (1-s²) as a ratio of
/// integrals over [y,1], cancelling (1-y)² before division.
fn outlet_node(m: f64) -> (f64, f64) {
    let d = 1.5 * m - 1.;
    if d <= 0. {
        return ((1.5 * m).sqrt(), 0.2);
    }
    let y = 0.5 * (d + (d * (d + 4.)).sqrt());
    let x = (1. - y * y).sqrt().recip();
    (x, velocity_fraction(y))
}

fn velocity_fraction(y: f64) -> f64 {
    (((3. * y + 6.) * y + 4.) * y + 2.) / (5. * (y + 2.))
}

/// Equal-weight nodes retain signed position/velocity covariance. Before
/// the first layer empties, dF/dx is linear, with closed-form moments.
fn outlet_band(a: f64, b: f64) -> (f64, f64, f64, f64) {
    if b <= 2. / 3. {
        let lo = (1.5 * a).sqrt();
        let hi = (1.5 * b).sqrt();
        let mean = (2. / 3.) * (hi * hi + hi * lo + lo * lo) / (hi + lo);
        let std = (0.5 * (hi * hi + lo * lo) - mean * mean).max(0.).sqrt();
        return (mean - std, 0.2, mean + std, 0.2);
    }
    // In the tail x approaches 0.5/sqrt(1-m). Match both moments
    // of log remaining stock. Integrating in m without a change of
    // variable misses the fast, low-mass sheets of shallow grooves.
    let ratio = (1. - b) / (1. - a);
    let [m1, m2] = if ratio > 0.9999 {
        // Narrow intervals avoid subtracting nearly equal log moments.
        let mid = 0.5 * (a + b);
        let half = (b - a) / 12f64.sqrt();
        [mid - half, mid + half]
    } else {
        let l = ratio.max(f64::MIN_POSITIVE).ln() / (1. - ratio);
        let mean = -1. - ratio * l;
        let dev = (1. - ratio * l * l).max(0.).sqrt();
        [mean + dev, mean - dev].map(|u| (1. - (1. - a) * u.exp()).clamp(a, b))
    };
    let (x1, f1) = outlet_node(m1);
    let (x2, f2) = outlet_node(m2);
    (x1, f1, x2, f2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    /// Halve the part between two twelfths of the way until it is as short.
    fn by_halves(under: impl Fn(f64) -> f64) -> Option<f64> {
        let inside = |a: f64| under(a) >= 0.;
        if inside(PI) {
            return None;
        }
        let k = (0..12).rev().find(|&k| inside(k as f64 * (PI / 12.)))?;
        let (mut lo, mut hi) = (k as f64 * (PI / 12.), (k + 1) as f64 * (PI / 12.));
        for _ in 0..18 {
            let mid = 0.5 * (lo + hi);
            *(if inside(mid) { &mut lo } else { &mut hi }) = mid;
        }
        Some(lo)
    }

    #[test]
    fn the_waterline_is_found_with_few_questions() {
        let mut most = 0;
        let mut sum = [0; 2];
        for n in 0..4000 {
            let [level, slope, wave, shore] =
                [0.618_034, 0.754_878, 0.569_840, 0.438_579].map(|r| (0.5 + r * n as f64).fract());
            // The rim of a tyre in water that lies level, on a slope or in waves, and
            // on every fifth one with a bank where the water ends.
            let bank = if n % 5 == 0 { PI * shore } else { PI };
            let under = |a: f64| {
                let (x, y) = (0.44 * a.sin(), -0.44 * a.cos());
                if a > bank {
                    return f64::NEG_INFINITY;
                }
                1.1 * (level - 0.5) + 0.4 * (slope - 0.5) * x + 0.02 * wave * (40. * x).sin() - y
            };
            let mut asked = 0;
            let found = waterline(|a| {
                asked += 1;
                under(a)
            });
            let known = by_halves(under);
            assert_eq!(found.is_some(), known.is_some());
            let (Some(a), Some(b)) = (found, known) else {
                continue;
            };
            let once = (a - b).abs() < 1.1e-6;
            // Waves may cross the rim more than once within a twelfth.
            assert!(
                once || under(a) >= 0. && under(a + 1.1e-6) < 0.,
                "{a} for {b} after {asked}"
            );
            most = most.max(asked);
            sum = [sum[0] + asked, sum[1] + 1];
        }
        assert!(
            most < 60 && sum[0] < 15 * sum[1],
            "{most} at most, {} for {}",
            sum[0],
            sum[1]
        );
    }
}
