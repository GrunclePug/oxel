//! Continuous sphere/box collision for a droplet crossing a moving panel.
//! The trajectory is the actual chord between two integrated positions.
//! The body moves with constant centre velocity and angular velocity.
use crate::{spatial::*, Spray};

#[derive(Clone, Copy, Debug)]
pub struct MovingBox {
    /// Centre at the END of the step in metres in the spray anchor frame.
    pub center: V,
    /// End orientation, XYZ vector and W scalar in a right-handed frame.
    pub orientation: [f64; 4],
    /// Half sizes, in box axes.
    pub half: V,
    /// World velocity of this box centre, not of the vehicle origin [m/s].
    pub velocity: V,
    /// World angular velocity [rad/s].
    pub angular_velocity: V,
}

#[derive(Clone, Copy, Debug)]
pub struct SprayHit {
    /// Earliest contact in the step, 0..1.
    pub fraction: f64,
    /// Surface point in metres in the spray anchor frame.
    pub point: V,
    pub normal: V,
    /// Velocity of the struck point [m/s].
    pub velocity: V,
}

fn rotate(q: V, w: f64, v: V) -> V {
    let t = mul(cross(q, v), 2.);
    add(v, add(mul(t, w), cross(q, t)))
}
fn turn(axis: V, radians: f64, v: V) -> V {
    if radians == 0. {
        return v;
    }
    let (s, c) = radians.sin_cos();
    add(
        add(mul(v, c), mul(cross(axis, v), s)),
        mul(axis, dot(axis, v) * (1. - c)),
    )
}

/// Exact nearest point and signed distance, including edges and corners.
/// A source inside the solid is assigned the nearest escape face.
fn nearest(p: V, h: V) -> (V, V, f64) {
    let mut r = std::array::from_fn(|i| p[i].clamp(-h[i], h[i]));
    let diff = add(p, mul(r, -1.));
    let d = norm(diff);
    if d > 0. {
        return (r, mul(diff, 1. / d), d);
    }
    let mut i = 0;
    for k in 1..3 {
        if h[k] - p[k].abs() < h[i] - p[i].abs() {
            i = k;
        }
    }
    let mut n = [0.; 3];
    n[i] = p[i].signum();
    r[i] = h[i] * n[i];
    (r, n, p[i].abs() - h[i])
}

impl Spray {
    /// Sweep one effective drop, never the radius of the entire liquid
    /// inventory. A rigid-body adapter chooses the earliest box across its
    /// actual panel set, applies recoil and owns the liquid after the hit.
    pub fn hit_box(&self, previous: V, body: &MovingBox, dt: f64) -> Option<SprayHit> {
        if !(dt > 0. && dt.is_finite() && self.volume > 0. && self.volume.is_finite()) {
            return None;
        }
        let radius = 0.5 * self.drop_diameter();
        let end = add(self.position, mul(body.center, -1.));
        let start = add(add(previous, mul(body.center, -1.)), mul(body.velocity, dt));
        let relative = add(end, mul(start, -1.));
        let scale = dot(relative, relative);
        let closest = if scale > 0. {
            add(
                start,
                mul(relative, (-dot(relative, start) / scale).clamp(0., 1.)),
            )
        } else {
            start
        };
        let bound = norm(body.half);
        if dot(closest, closest) > (bound + radius).powi(2) {
            return None;
        }
        let [x, y, z, w] = body.orientation;
        let length2 = x * x + y * y + z * z + w * w;
        if !length2.is_finite()
            || length2 <= 0.
            || body.half.iter().any(|h| !(*h >= 0. && h.is_finite()))
        {
            return None;
        }
        let inv = 1. / length2.sqrt();
        let q = mul([x, y, z], inv);
        let w = w * inv;
        // Rotation cannot change the separation from a degenerate point.
        let spin = if bound == 0. {
            0.
        } else {
            norm(body.angular_velocity)
        };
        let angle = spin * dt;
        if !(scale.is_finite() && angle.is_finite() && radius.is_finite()) {
            return None;
        }
        let axis = if spin > 0. {
            mul(body.angular_velocity, 1. / spin)
        } else {
            [0.; 3]
        };
        // In the box frame the centre follows R(-angle*t)(start+t*relative).
        // Its second derivative is bounded by Coriolis and centripetal
        // terms. Use the chord's own arm, even for a very long thin panel.
        let curvature = if angle > 0. {
            angle
                * (2. * norm(cross(axis, relative))
                    + angle * norm(cross(axis, start)).max(norm(cross(axis, end))))
        } else {
            0.
        };
        let mut t = 0.;
        const EPS: f64 = 1e-11;
        let mut separating_touch = true;
        // Reconstructing the relative chord cancels the shared chart
        // origin and translation. Even two exactly co-moving endpoints
        // can retain a few ulps of the larger, absolute coordinates.
        let reach = bound + radius;
        let speed = scale.sqrt() + angle * reach;
        let coordinate_error =
            16. * f64::EPSILON * (norm(body.center) + dt * norm(body.velocity) + reach + speed);
        loop {
            let arm = add(start, mul(relative, t));
            let theta = (1. - t) * angle;
            let p = rotate(mul(q, -1.), w, turn(axis, theta, arm));
            let (r, n, d) = nearest(p, body.half);
            let gap = d - radius;
            let normal = turn(axis, -theta, rotate(q, w, n));
            let closing = angle * dot(normal, cross(axis, arm)) - dot(normal, relative);
            let accel = curvature * norm(cross(axis, normal));
            // A nearly tangent departure may require several advances
            // to clear contact tolerance. Do not re-arm it for an
            // arbitrarily small positive time alone.
            if separating_touch {
                // Only the normal on a rounded edge or corner comes from
                // a short difference divided by radius. A flat face has
                // an exact local unit normal even for a micron drop.
                let edge = (0..3)
                    .filter(|&k| p[k].abs() + coordinate_error >= body.half[k])
                    .count()
                    > 1;
                let uncertainty = if edge {
                    1. + speed / radius.max(EPS)
                } else {
                    1.
                };
                separating_touch = gap.abs() <= EPS && closing <= coordinate_error * uncertainty;
            }
            if gap <= EPS && !separating_touch {
                let lever = turn(axis, -theta, rotate(q, w, r));
                let center = add(body.center, mul(body.velocity, (t - 1.) * dt));
                return Some(SprayHit {
                    fraction: t,
                    point: add(center, lever),
                    normal,
                    velocity: add(body.velocity, cross(body.angular_velocity, lever)),
                });
            }
            // The separating plane at the closest point is fixed in the
            // box frame. Contact is impossible until gap - closing*s -
            // accel*s²/2 reaches zero. A separating touch in a rotating
            // frame may still be followed by a second, incoming crossing.
            // While ignoring initial contact, advance towards the inner
            // boundary of the contact tolerance. This still detects an
            // actual penetration even if the first derivative was noisy.
            let gap = gap.max(0.) + if separating_touch { EPS } else { 0. };
            let left = 1. - t;
            if accel == 0. && closing <= 0. {
                return None;
            }
            if left <= 0. || gap > left * (closing + 0.5 * accel * left) + EPS {
                return None;
            }
            let root = (closing * closing + 2. * accel * gap).sqrt();
            let jump = if closing > 0. {
                2. * gap / (closing + root)
            } else {
                (root - closing) / accel
            };
            let next = (t + jump).min(1.);
            if next <= t {
                return None;
            }
            t = next;
        }
    }
}
