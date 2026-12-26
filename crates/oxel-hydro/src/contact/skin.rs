//! Integrate wetted cylindrical skin. Within each subarc the two limits
//! along the axle are affine functions of cosine, so integrating that
//! cosine gives the exact area even when the film crosses two axial bins.
use super::*;
use crate::drum::{ARCH, arched};

/// The water that the tyre drags along closes over its top until it stands out by
/// `out`, from 0 to 1. For the rest of its weight the patch counts as covered.
pub(super) fn tread(
    q: &Immersion,
    p: &Patch,
    [friction, out_of_it]: [f64; 2],
    terrain: &mut impl WaterDomain,
    out: &mut Reaction,
) {
    for (head, weight) in [(p.head, out_of_it), (f64::INFINITY, 1. - out_of_it)] {
        if weight > 0. {
            rub(q, &Patch { head, ..*p }, weight * friction, terrain, out);
        }
    }
}

fn rub(
    q: &Immersion,
    p: &Patch,
    friction: f64,
    terrain: &mut impl WaterDomain,
    out: &mut Reaction,
) {
    let r = q.radius;
    let omega = add(q.angular_velocity, mul(q.axle, q.omega));
    let sign = if p.a < 0. { -1. } else { 1. };
    let th0 = (p.a.abs().min(p.b.abs()) / r).clamp(0., 1.).asin();
    let th1 = (p.a.abs().max(p.b.abs()) / r).clamp(0., 1.).asin();
    let up = q.axle[1] - p.grade * p.vertical[1];
    let [s0, s1] = p.axial;
    for branch in [-1., 1.] {
        let [y0, y1] = if branch < 0. {
            [-p.hi, -p.lo]
        } else {
            [p.lo, p.hi]
        };
        if y1 <= 0. {
            continue;
        }
        let a = th0.max((y1 / r).clamp(0., 1.).acos());
        let b = th1.min((y0 / r).clamp(0., 1.).acos());
        if b <= a {
            continue;
        }
        let flat = branch * r * (p.vertical[1] + p.grade * q.axle[1]);
        let mut ends = [0.; 6];
        ends[0] = a;
        ends[1] = b;
        let mut n = 2;
        if flat.abs() > 1e-12 {
            for z in [p.bed, p.head] {
                for x in [s0, s1] {
                    let t = (z - up * x) / flat;
                    if t <= 0. || t >= 1. {
                        continue;
                    }
                    let angle = t.acos();
                    if angle > a && angle < b {
                        ends[n] = angle;
                        n += 1;
                    }
                }
            }
        }
        ends[..n].sort_unstable_by(f64::total_cmp);
        for pair in ends[..n].windows(2) {
            let a = pair[0];
            let b = pair[1];
            if b - a <= 1e-13 {
                continue;
            }
            let z = flat * (b.sin() - a.sin()) / (b - a);
            let (lo, hi) = if up.abs() < 1e-12 {
                if z < p.bed || z > p.head {
                    continue;
                }
                (s0, s1)
            } else {
                let u = (p.bed - z) / up;
                let v = (p.head - z) / up;
                (s0.max(u.min(v)), s1.min(u.max(v)))
            };
            if hi <= lo {
                continue;
            }
            let (sn, cs) = (0.5 * (a + b)).sin_cos();
            let normal = add(mul(p.side, sign * sn), mul(p.vertical, branch * cs));
            let lever = add(mul(q.axle, 0.5 * (lo + hi)), mul(normal, r));
            // The water in an arch goes along with the car.
            let (hold, current) = if arched(normal, q.up) {
                let along = add(q.velocity, mul(p.current, -1.));
                (1. - ARCH * q.arch, add(p.current, mul(along, q.arch)))
            } else {
                (1. + ARCH * q.arch, p.current)
            };
            let rel = add(add(q.velocity, cross(omega, lever)), mul(current, -1.));
            let tangential = add(rel, mul(normal, -dot(normal, rel)));
            let speed = norm(tangential);
            if speed <= 1e-12 {
                continue;
            }
            let wet_area = (hi - lo) * r * (b - a);
            let transfer = 0.5 * WATER_DENSITY * friction * hold * speed * wet_area * q.dt;
            let j = deliver(
                terrain,
                q,
                lever,
                mul(tangential, transfer),
                omega,
                Kind::Skin,
                out,
            );
            out.tread_ns += norm(j);
        }
    }
}
