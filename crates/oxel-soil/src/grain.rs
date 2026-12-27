//! Finite-volume parcels and rigid spherical aggregates. Forces and torques
//! use the same contact point. No rendering or lifetime state drives motion.
mod aero;
mod breakup;
use super::{BULK_DENSITY, G, Layer, dot, measured, total, weighted};
use aero::{Packet, SAND_M, tensile};
pub use aero::{TreadRelease, air_drag_rate};
pub use breakup::{
    BreakupParams, Shard, bearing_pressure, bearing_pressure_with, crush_pressure,
    crush_pressure_with, largest_spinning, largest_spinning_with, shards, shards_with,
    throw_of_dice,
};
use std::f64::consts::PI;

/// Below a micrometre we resolve sustained contact rather than a new
/// ballistic hop. This is also the spatial accuracy of grazing wet impacts.
const CONTACT_M: f64 = 1e-6;

#[derive(Debug, Copy, Clone)]
pub struct Ground {
    pub height: f64,
    pub normal: [f64; 3],
    pub moisture: f64,
    pub water_depth: f64,
    pub water_velocity: [f64; 2],
    pub soil_depth: f64,
}
impl Default for Ground {
    fn default() -> Self {
        Self {
            height: 0.,
            normal: [0., 1., 0.],
            moisture: 0.,
            water_depth: 0.,
            water_velocity: [0.; 2],
            soil_depth: 0.,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Grain {
    pub position: [f64; 3],
    pub velocity: [f64; 3],
    pub orientation: [f64; 4],
    pub spin: [f64; 3],
    pub volumes: [f64; 4],
    pub travel: [f64; 3],
    pub moisture: f64,
    pub rest_time: f64,
    packet: Packet,
}
impl Default for Grain {
    fn default() -> Self {
        Self::new([0.; 3], [0.; 3], [0.; 4])
    }
}

#[inline]
fn mul(a: [f64; 3], s: f64) -> [f64; 3] {
    a.map(|v| v * s)
}
#[inline]
fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
#[inline]
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
#[inline]
fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
#[inline]
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
#[inline]
fn unit(a: [f64; 3]) -> [f64; 3] {
    let r2 = dot3(a, a);
    if r2 <= 1e-20 {
        [0., 1., 0.]
    } else {
        mul(a, 1. / r2.sqrt())
    }
}

#[derive(Clone, Copy)]
enum Contact {
    Resting { seconds: f64, stationary: bool },
    Impact { incident: f64 },
}

/// Local vertical flight in one fluid state. Gravity includes buoyancy.
/// Integrate dv/dt = -g - beta |v| v analytically before testing impact.
/// Positive y is up. All dry mineral densities exceed that of water.
#[derive(Clone, Copy)]
struct Flight {
    gravity: f64,
    drag: f64,
}

impl Flight {
    /// Height change and final vertical velocity, split exactly at the apex.
    #[inline]
    fn vertical(self, initial: f64, dt: f64) -> (f64, f64) {
        if self.drag * dt * (initial.abs() + self.gravity * dt) <= f64::EPSILON {
            return (
                dt * (initial - 0.5 * self.gravity * dt),
                initial - self.gravity * dt,
            );
        }
        let terminal = (self.gravity / self.drag).sqrt();
        let rate = terminal * self.drag;
        let mut v = initial;
        let mut t = dt;
        let mut rise = 0.;
        if initial > 0. {
            let angle = (initial / terminal).atan();
            let x = (rate * t).min(angle);
            let a = angle - x;
            // ln(cos(angle-x)/cos(angle)). A thin film can bring both
            // cosines within an ulp of 1 even for centimetres of travel.
            rise =
                (initial / terminal * x.sin() - 2. * (0.5 * x).sin().powi(2)).ln_1p() / self.drag;
            if a > 0. {
                return (rise, terminal * a.tan());
            }
            t = (t - angle / rate).max(0.);
            v = 0.;
        }
        let q = -v / terminal;
        let x = rate * t;
        let tanh = x.tanh();
        // ln(cosh(x)+q*sinh(x)) without overflow, including very fine grains.
        let drop = if x < 1. {
            (2. * (0.5 * x).sinh().powi(2) + q * x.sinh()).ln_1p()
        } else {
            x + (0.5 * (1. - q) * (-2. * x).exp_m1()).ln_1p()
        } / self.drag;
        (rise - drop, -terminal * (q + tanh) / (1. + q * tanh))
    }

    /// Mean speed lost over a constant-immersion quadratic drag step.
    #[inline]
    fn mean_loss(b: f64) -> f64 {
        if b < 1e-5 {
            b * (0.5 - b / 3.)
        } else {
            1. - b.ln_1p() / b
        }
    }

    /// First possible impact with a finite reservoir. The actual
    /// horizontal response is a scalar fraction of the requested one.
    /// Choose the extremum that minimises clearance, then retest after
    /// the reservoir has decided how much momentum it can take up.
    fn impact(self, v: [f64; 3], n: [f64; 3], gap: f64, time: f64, flow: [f64; 2]) -> Option<f64> {
        let vn = dot3(n, v);
        if gap <= 0. && vn <= 8. * f64::EPSILON * dot3(v, v).sqrt() {
            return Some(0.);
        }
        if self.drag == 0. {
            let a = self.gravity * n[1];
            if gap + time * (vn - 0.5 * a * time) > 0. {
                return None;
            }
            let incident = (vn * vn + 2. * a * gap).sqrt();
            return Some(if vn > 0. {
                (vn + incident) / a
            } else {
                2. * gap / (incident - vn)
            });
        }
        let lateral = n[0] * v[0] + n[2] * v[2];
        let slip = [v[0] - flow[0], v[2] - flow[1]];
        let rate = self.drag * dot(slip, slip).sqrt();
        let into = (n[0] * slip[0] + n[2] * slip[1]).max(0.);
        let gap_at = |t: f64| {
            let (dy, vy) = self.vertical(v[1], t);
            let b = rate * t;
            let mean = Self::mean_loss(b);
            (
                gap + (lateral - into * mean) * t + n[1] * dy,
                lateral - into * b / (1. + b) + n[1] * vy,
            )
        };
        let mut upper = time;
        let (end, out) = gap_at(time);
        if end > 0. {
            if vn >= 0. || out <= 0. {
                return None;
            }
            // A decelerating fall may touch a receding surface and separate
            // before the end of the step. Locate minimum clearance first.
            let mut lo = 0.;
            for _ in 0..36 {
                let mid = 0.5 * (lo + upper);
                if gap_at(mid).1 > 0. {
                    upper = mid;
                } else {
                    lo = mid;
                }
            }
            if gap_at(upper).0 > 0. {
                return None;
            }
        }
        let mut lo = 0.;
        for _ in 0..36 {
            let mid = 0.5 * (lo + upper);
            if gap_at(mid).0 > 0. {
                lo = mid;
            } else {
                upper = mid;
            }
        }
        Some(upper)
    }
}

impl Layer {
    pub fn detach(
        &mut self,
        volume: f64,
        area: f64,
        position: [f64; 3],
        velocity: [f64; 3],
    ) -> Option<Grain> {
        let available = self.loose_depth() * area;
        if !available.is_finite() || available <= 0. || volume <= 0. || !volume.is_finite() {
            return None;
        }
        let f = (volume / available).min(1.);
        let mut g = Grain::new(position, velocity, self.soil.map(|h| h * area * f));
        g.travel = self.travel;
        g.travel[1] += position[1] - self.height();
        g.moisture = self.moisture;
        g.resolve_residue();
        if f == 1. {
            *self = Self {
                bed: self.bed,
                ..Self::default()
            };
        } else {
            let cut = self.depth() * f;
            for h in &mut self.soil {
                *h *= 1. - f;
            }
            self.loosen(cut);
        }
        Some(g)
    }
}

impl Grain {
    pub fn new(position: [f64; 3], velocity: [f64; 3], volumes: [f64; 4]) -> Self {
        Self {
            position,
            velocity,
            volumes,
            orientation: [0., 0., 0., 1.],
            spin: [0.; 3],
            travel: [0.; 3],
            moisture: 0.,
            rest_time: 0.,
            packet: Packet::default(),
        }
    }
    #[inline]
    pub fn volume(&self) -> f64 {
        total(self.volumes)
    }
    #[inline]
    pub fn radius(&self) -> f64 {
        (0.75 / PI * self.volume()).cbrt()
    }
    #[inline]
    pub fn mass(&self) -> f64 {
        weighted(self.volumes, BULK_DENSITY)
    }
    #[inline]
    fn bed(&self) -> Layer {
        Layer {
            soil: self.volumes,
            moisture: self.moisture,
            ..Default::default()
        }
    }

    fn restitution(&self, wall: bool, wet: f64) -> f64 {
        self.bed().restitution(wall, wet)
    }

    fn rotate(&mut self, dt: f64) {
        let w = dot3(self.spin, self.spin).sqrt();
        if w <= 0. {
            return;
        }
        let (s, c) = (0.5 * w * dt).sin_cos();
        let v = mul(self.spin, s / w);
        let [x, y, z, q] = self.orientation;
        let u = [x, y, z];
        let r = add(add(mul(u, c), mul(v, q)), cross(v, u));
        let scalar = c * q - dot3(u, v);
        let inv = 1. / (dot3(r, r) + scalar * scalar).sqrt();
        self.orientation = [r[0] * inv, r[1] * inv, r[2] * inv, scalar * inv];
    }

    // Uniform vertical depth is measured over the same tangent plane as
    // the bed. Signed distance to that plane makes the spherical-cap
    // volume independent of which horizontal endpoint was sampled.
    fn immersion(gap: f64, water: f64, r: f64) -> f64 {
        if water <= 0. || gap >= water {
            return 0.;
        }
        let h = ((water - gap) / r).min(2.);
        0.25 * h * h * (3. - h)
    }

    fn fluid(&self, immersion: f64, r: f64) -> Flight {
        let mass = self.mass();
        Flight {
            gravity: G * (1. - 1000. * self.displacement_volume() * immersion / mass),
            drag: 0.5 * 1000. * 0.47 * PI * r * r * (self.solid_count() / mass) * immersion,
        }
    }

    /// Resolve entry and exit through the partial-immersion band. Cross
    /// the dry gap analytically. Close to the interface take a finite
    /// quadrature interval even when the two signed elevations cancel.
    fn fluid_interval(
        &self,
        gap: f64,
        water: f64,
        n: [f64; 3],
        r: f64,
        time: f64,
        precision: f64,
    ) -> f64 {
        if water <= 0. {
            return time;
        }
        let y = gap - water;
        let v = dot3(self.velocity, n);
        let a = G * n[1];
        if y > precision {
            let end = (v * v + 2. * a * y).sqrt();
            let crossing = if v >= 0. {
                (end + v) / a
            } else {
                2. * y / (end - v)
            };
            return time.min(crossing);
        }
        if y < -2. * r && v <= 0. {
            return time;
        }
        // A departing parcel must clear the contact tolerance even after
        // rounding both world elevations. Otherwise a film thinner than
        // one ULP repeatedly projects the same free hop onto the bed.
        let distance = (r / 16.)
            .min(water / 8.)
            .max(8. * precision)
            .max(-2. * r - y);
        time.min(2. * distance / (v.abs() + (v * v + 2. * a * distance).sqrt()))
    }

    /// Between two signed heights the change in buoyant potential
    /// follows the antiderivative h³/4 - h⁴/16 of the spherical cap,
    /// continued linearly below full immersion. Use divided differences
    /// for nearly equal heights. Here h is measured in radii.
    fn cap_average(a: f64, b: f64) -> f64 {
        let lo = a.min(b);
        let hi = a.max(b);
        if hi <= 0. {
            return 0.;
        }
        if lo >= 2. {
            return 1.;
        }
        let x = lo.max(0.);
        let y = hi.min(2.);
        let mean = 0.25 * (x * x + x * y + y * y) - 0.0625 * (x + y) * (x * x + y * y);
        if lo >= 0. && hi <= 2. {
            mean
        } else {
            ((hi - 2.).max(0.) + mean * (y - x)) / (hi - lo)
        }
    }

    /// Time-integrated wet fraction for drag, distance-integrated wet
    /// fraction for buoyancy. A left-endpoint rule misses grazing entry
    /// and does positive work on an upward crossing of a still surface.
    fn interval_fluid(&self, gap: f64, water: f64, n: [f64; 3], r: f64, dt: f64) -> Flight {
        let h0 = (water - gap) / r;
        let mut fluid = self.fluid(Self::immersion(gap, water, r), r);
        if water <= 0. || dt <= 0. {
            return fluid;
        }
        let lateral = n[0] * self.velocity[0] + n[2] * self.velocity[2];
        let full = self.fluid(1., r);
        for _ in 0..3 {
            let h = |t: f64| h0 - (t * lateral + n[1] * fluid.vertical(self.velocity[1], t).0) / r;
            let h1 = h(dt);
            let half = h(0.5 * dt);
            let cap = |d: f64| {
                let q = d.clamp(0., 2.);
                0.25 * q * q * (3. - q)
            };
            let avg = Self::cap_average(h0, h1);
            let wet = (cap(h0) + 4. * cap(half) + cap(h1)) / 6.;
            fluid = Flight {
                gravity: G + (full.gravity - G) * avg,
                drag: full.drag * wet,
            };
            if avg == wet && (wet == 0. || wet == 1.) {
                break;
            }
        }
        fluid
    }

    // Resolve accepted horizontal drag on each flight interval. At
    // fixed acceptance p the exact loss is p*b/(1+p*b), b=k*u*dt.
    // Probe a new reservoir briefly, then use the analytical endpoints
    // for complete acceptance or rejection. A partial response can only
    // be predicted over the next segment. Always apply the actual reply.
    fn flight(
        &mut self,
        g: Ground,
        dt: f64,
        state: Flight,
        uptake: &mut Option<f64>,
        exchange: &mut impl FnMut([f64; 2]) -> [f64; 2],
    ) {
        if dt <= 0. {
            return;
        }
        let initial = self.velocity;
        let (dy, vy) = state.vertical(initial[1], dt);
        let mut mean = [initial[0], initial[2]];
        if state.drag > 0. {
            let m = self.mass();
            let slip = [
                initial[0] - g.water_velocity[0],
                initial[2] - g.water_velocity[1],
            ];
            let b = dt * state.drag * dot(slip, slip).sqrt();
            let p = uptake.unwrap_or(1.);
            let share = if p == 0. {
                b / (1. + b)
            } else {
                (b / (1. + b * p)).min(1.)
            };
            let request = slip.map(|u| m * u * share);
            if request != [0.; 2] {
                let accepted = exchange(request);
                let k = usize::from(request[1].abs() > request[0].abs());
                let fraction = (accepted[k] / request[k]).clamp(0., 1.);
                let loss = (share * fraction).min(1.);
                *uptake = Some(fraction);
                let w = if loss == 0. {
                    0.5
                } else if loss == 1. {
                    1.
                } else {
                    Flight::mean_loss(loss / (1. - loss)) / loss
                };
                for (j, i) in [0, 2].into_iter().enumerate() {
                    let dv = accepted[j] / m;
                    self.velocity[i] -= dv;
                    mean[j] -= dv * w;
                }
            }
        }
        self.position = add(self.position, [mean[0] * dt, dy, mean[1] * dt]);
        self.velocity[1] = vy;
        self.rotate(dt);
    }

    /// Tangential impulse per unit mass. A sphere has I=2mr²/5, hence
    /// the effective mass at its rim is 2m/7. Friction and rolling share
    /// a single bound. Normal spin dissipates through the finite Hertz patch.
    fn friction(&mut self, contact: &Layer, n: [f64; 3], normal: f64, mode: Contact) {
        if normal <= 0. {
            return;
        }
        let r = self.solid_radius();
        let speed_n = dot3(self.velocity, n);
        let spin_n = dot3(self.spin, n);
        let tangent = sub(self.velocity, mul(n, speed_n));
        let mu_s = contact.rest_slope();
        let mu_d = contact.kinetic();
        let support = matches!(mode, Contact::Resting { .. });
        // Include force from an imposed current in the static cone.
        let below_repose = dot3(tangent, tangent) <= (normal * mu_s).powi(2);
        // Only test the static branch on the pre-gravity state. A slow
        // roller must not stick merely because dt made the cone larger.
        if below_repose
            && matches!(
                mode,
                Contact::Resting {
                    stationary: true,
                    ..
                }
            )
        {
            self.velocity = [0.; 3];
            self.spin = mul(n, spin_n);
        } else {
            let arm = mul(n, -r);
            let slip = add(tangent, cross(self.spin, arm));
            let slip_speed = dot3(slip, slip).sqrt();
            let budget = mu_d * normal;
            let stick = 2. * slip_speed / 7.;
            if slip_speed > 0. {
                let j = mul(slip, -stick.min(budget) / slip_speed);
                self.velocity = add(self.velocity, j);
                self.spin = add(self.spin, mul(cross(arm, j), 2.5 / (r * r)));
            }
            if support && stick < budget {
                let v = sub(self.velocity, mul(n, dot3(self.velocity, n)));
                let rate = dot3(v, v).sqrt();
                if rate > 0. {
                    let stop = (5. / 7. * measured::ROLL * normal)
                        .min(budget - stick)
                        .min(rate);
                    let dv = mul(v, -stop / rate);
                    self.velocity = add(self.velocity, dv);
                    self.spin = add(self.spin, mul(cross(n, dv), 1. / r));
                }
            }
        }
        if spin_n != 0. {
            // Integral of mu*p(r)*r over a Hertzian contact disk. The
            // torsional extension applies to macroscopic clods only.
            let patch = match mode {
                Contact::Resting { seconds, .. } => {
                    let force = self.mass() / self.solid_count() * normal / seconds;
                    (0.75 * force * r / measured::WALL_MODULUS_PA).cbrt()
                }
                Contact::Impact { incident } => {
                    // Work of undamped Hertz compression at maximum
                    // indentation = 8 E* sqrt(R) delta^(5/2) / 15.
                    // This is an upper estimate of the torsional lever arm.
                    let d = (15. * self.mass() / self.solid_count() * incident * incident
                        / (16. * measured::WALL_MODULUS_PA * r.sqrt()))
                    .powf(0.4);
                    (r * d).sqrt()
                }
            }
            .min(r);
            let drop = (3. * PI / 16.) * patch * mu_d * normal * 2.5 / (r * r);
            self.spin = sub(self.spin, mul(n, spin_n.clamp(-drop, drop)));
        }
    }

    /// The supplied tangent plane passes through the predicted horizontal
    /// endpoint. Solve the normal time of impact, apply the impulse at that
    /// instant, then fly or roll during the *unused* part of this step.
    /// Call the reservoir once per submerged path segment with an XZ
    /// impulse in N s. Apply only what the reservoir actually absorbed.
    pub fn step_coupled(
        &mut self,
        g: Ground,
        dt: f64,
        exchange: impl FnMut([f64; 2]) -> [f64; 2],
    ) -> bool {
        self.step_plane::<false>(g, dt, exchange).0
    }

    fn step_plane<const AIR: bool>(
        &mut self,
        g: Ground,
        dt: f64,
        mut exchange: impl FnMut([f64; 2]) -> [f64; 2],
    ) -> (bool, [f64; 3]) {
        let mut air = [0.; 3];
        let mut flight_uptake: Option<f64> = None;
        let exchange = &mut exchange;
        if self.mass() <= 0. {
            return (true, air);
        }
        if dt <= 0. || !dt.is_finite() {
            return (false, air);
        }
        let old = self.position;
        let n = if g.normal[1] > 0. {
            unit(g.normal)
        } else {
            [0., 1., 0.]
        };
        let point = [
            old[0] + self.velocity[0] * dt,
            g.height,
            old[2] + self.velocity[2] * dt,
        ];
        let r = self.solid_radius();
        let water = g.water_depth * n[1];
        let mut quiet = false;
        let mut time = dt;
        // Under ballistic gravity the successive flight durations form a
        // geometric series. Stop at a submicrometre unresolved free hop.
        while time > 1e-12 {
            let mut gap = dot3(n, sub(self.position, point)) - r;
            let precision = 32.
                * f64::EPSILON
                * (r + water.abs()
                    + dot3(
                        n.map(f64::abs),
                        add(
                            add(point.map(f64::abs), old.map(f64::abs)),
                            self.position.map(f64::abs),
                        ),
                    ));
            if gap <= precision {
                self.position = sub(self.position, mul(n, gap));
                gap = 0.;
            }
            let vn = dot3(n, self.velocity);
            let leaving = vn > 8. * f64::EPSILON * dot3(self.velocity, self.velocity).sqrt();
            let mut grazing = false;
            let touches;
            if AIR && (gap > water + precision || (gap >= water && leaving)) {
                let (t, hit, j) = self.dry_arc(r, n, gap - water, time);
                air = add(air, j);
                time = (time - t).max(0.);
                if !hit {
                    continue;
                }
                let correction = dot3(n, sub(self.position, point)) - r - water;
                self.position = sub(self.position, mul(n, correction));
                self.interrupt_spread();
                if water > 0. {
                    continue;
                }
                touches = true;
            } else {
                if AIR {
                    self.interrupt_spread();
                }
                let mut interval = self.fluid_interval(gap, water, n, r, time, precision);
                let slip = [
                    self.velocity[0] - g.water_velocity[0],
                    self.velocity[2] - g.water_velocity[1],
                ];
                let speed = dot(slip, slip).sqrt();
                let mut fluid = self.interval_fluid(gap, water, n, r, interval);
                let oblique = n[0] * slip[0] + n[2] * slip[1] != 0.;
                let full = self.fluid(1., r).drag;
                let entering = fluid.drag > 0. && fluid.drag < full;
                let max_b = match flight_uptake {
                    None => 0.008,
                    Some(p) if p > 0. && p < 1. - 32. * f64::EPSILON => {
                        f64::min(0.05 / p, 1. / (1. - p))
                    }
                    _ if entering => 0.05,
                    _ => f64::INFINITY,
                };
                if fluid.drag * speed * interval > max_b {
                    interval = max_b / (fluid.drag * speed);
                    fluid = self.interval_fluid(gap, water, n, r, interval);
                }
                // Conservative first hit using the extremal reservoir
                // action. Resolve final contact from actual clearance.
                grazing = oblique
                    && fluid.drag > 0.
                    && gap < CONTACT_M
                    && (gap > 0. || leaving)
                    && vn * vn < 2. * G * CONTACT_M;
                let flow = if flight_uptake == Some(0.) {
                    [self.velocity[0], self.velocity[2]]
                } else {
                    g.water_velocity
                };
                let mut crossing = fluid.impact(self.velocity, n, gap, interval, flow);
                if let Some(t) = crossing.filter(|&t| water > 0. && t > 0. && t < interval) {
                    interval = t;
                    fluid = self.interval_fluid(gap, water, n, r, interval);
                    crossing = fluid.impact(self.velocity, n, gap, interval, flow);
                }
                let t = crossing.unwrap_or(interval).min(interval);
                let dry = if AIR && full > 0. {
                    (1. - fluid.drag / full).clamp(0., 1.)
                } else {
                    0.
                };
                if dry > 0. {
                    air = add(air, self.air_kick(r, dry, 0.5 * t));
                }
                self.flight(g, t, fluid, &mut flight_uptake, exchange);
                if dry > 0. {
                    air = add(air, self.air_kick(r, dry, 0.5 * t));
                }
                time = (time - t).max(0.);
                touches = crossing.is_some();
                if !touches && !grazing && dot3(n, sub(self.position, point)) >= r {
                    continue;
                }
            }
            let actual = dot3(n, sub(self.position, point)) - r;
            let normal_speed = dot3(self.velocity, n);
            let unresolved = grazing
                && touches
                && actual <= CONTACT_M
                && normal_speed * normal_speed < 2. * G * CONTACT_M;
            if actual > precision && !unresolved {
                // The conservative time bound preceded the actual hit.
                continue;
            }
            self.position = sub(self.position, mul(n, actual));
            let hit = (-normal_speed).max(0.);
            if unresolved && normal_speed > 0. {
                // Remove the unresolved separating component once. It
                // contributes no normal load, bounce or Coulomb impulse.
                self.velocity = sub(self.velocity, mul(n, normal_speed));
            }
            let immersed = Self::immersion(0., water, r);
            let wet = self.moisture.max(g.moisture).max(immersed);
            let mut bed = self.bed();
            bed.moisture = wet;
            let hard = (1. - g.soil_depth / measured::DIAMETER_M).clamp(0., 1.);
            let e = self.restitution(true, wet) * hard + self.restitution(false, wet) * (1. - hard);
            let rebound = hit * e;
            if rebound * rebound > 2. * G * CONTACT_M {
                let j = hit + rebound;
                self.velocity = add(self.velocity, mul(n, j));
                self.friction(&bed, n, j, Contact::Impact { incident: hit });
                flight_uptake = None;
                continue;
            }

            // Sustained support. Gravity tangent to this same plane is
            // balanced by an admissible static reaction before we move.
            self.velocity = add(self.velocity, mul(n, hit));
            self.friction(&bed, n, hit, Contact::Impact { incident: hit });
            let water_state = self.fluid(immersed, r);
            let flow = [g.water_velocity[0], 0., g.water_velocity[1]];
            let mut uptake = 1.;
            let mut first = true;
            let mut can_hold = false;
            let mut last_dir = [0.; 3];
            let underwater_guard = flow == [0.; 3] && n[0].hypot(n[2]) > n[1] * bed.rest_slope();
            while time > 1e-12 {
                let start = self.velocity;
                let spin_t = sub(self.spin, mul(n, dot3(self.spin, n)));
                let stationary =
                    !underwater_guard && dot3(start, start) + r * r * dot3(spin_t, spin_t) < 1e-22;
                // Partition the step by the response time of the slip,
                // not by the absolute current or the orbital speed. The
                // first probe establishes how much impulse can be taken.
                let slip = sub(start, flow);
                let tangent = sub(slip, mul(n, dot3(slip, n)));
                let speed = dot3(tangent, tangent).sqrt();
                let rate = water_state.drag * speed;
                let mut step = time;
                if AIR && immersed < 1. {
                    let lambda = self.air_rate(dot3(start, start).sqrt(), r).0 * (1. - immersed);
                    if lambda * step > 0.04 {
                        step = 0.04 / lambda;
                    }
                }
                if water_state.drag > 0. {
                    if dot3(tangent, last_dir) < 0. {
                        uptake = 1.;
                        first = true;
                    }
                    last_dir = tangent;
                    let beta = if first {
                        0.008
                    } else {
                        0.052 / f64::max(0.06, uptake)
                    };
                    // A change from zero slip is driven by gravity and
                    // finite Coulomb contact at most O(g*dt).
                    let k = water_state.drag;
                    let a = water_state.gravity.abs();
                    step = step.min(
                        2. * beta / (rate + (rate * rate + 4. * k * a * beta.min(0.052)).sqrt()),
                    );
                    // Contact pivots from sliding to rolling when the
                    // rim slip vanishes. Split there so the remaining
                    // rolling torque acts only for the unused interval.
                    let rim = add(start, cross(self.spin, mul(n, -r)));
                    let rim2 = dot3(rim, rim);
                    let down = [0., -water_state.gravity, 0.];
                    let normal = water_state.gravity * n[1];
                    let drive = sub(add(down, mul(n, normal)), mul(tangent, uptake * rate));
                    let budget = bed.kinetic() * normal;
                    let mut accel = drive;
                    if rim2 > 1e-16 {
                        let rim_speed = rim2.sqrt();
                        let braking = 3.5 * budget * rim_speed - dot3(rim, drive);
                        if braking > 0. && rim2 < braking * step {
                            step = (rim2 / braking).max(step * 0.001);
                        }
                        accel = sub(drive, mul(rim, budget / rim_speed));
                    } else {
                        let speed2 = dot3(start, start);
                        let stick = (2. / 7.) * dot3(drive, drive).sqrt();
                        if stick <= budget && speed2 > 1e-16 {
                            let stop = (5. / 7. * measured::ROLL * normal).min(budget - stick);
                            accel = sub(mul(drive, 5. / 7.), mul(start, stop / speed2.sqrt()));
                        }
                    }
                    // The sign of resistance changes at zero centre
                    // velocity. Split there before the old rolling torque
                    // or reservoir uptake can act in the opposite direction.
                    for direction in [start, tangent] {
                        let speed2 = dot3(direction, direction);
                        let slowdown = -dot3(direction, accel);
                        if speed2 > 1e-16 && slowdown * step > speed2 {
                            step = (speed2 / slowdown).max(step * 0.001);
                        }
                    }
                    let tau = 0.5 * step;
                    let mut trial = *self;
                    let half_loss = uptake * rate * tau / (1. + uptake * rate * tau);
                    trial.velocity = sub(start, mul(tangent, half_loss));
                    trial.velocity[1] -= tau * water_state.gravity;
                    let load = (-dot3(trial.velocity, n)).max(0.);
                    trial.velocity = add(trial.velocity, mul(n, load));
                    trial.friction(
                        &bed,
                        n,
                        load,
                        Contact::Resting {
                            seconds: tau,
                            stationary,
                        },
                    );
                    // Midpoint contribution of all forces except water.
                    // The quadratic drag integral around this predicted
                    // state is exact for unforced slip at fixed uptake.
                    let delta = add(sub(trial.velocity, start), mul(tangent, half_loss));
                    let mid = add(tangent, delta);
                    let b = step * k * dot3(mid, mid).sqrt();
                    let expected = if uptake == 0. { 1. } else { uptake };
                    let share = (b / (1. + b * expected)).min(1.);
                    let dv = mul(mid, share);
                    let request = [dv[0] * self.mass(), dv[2] * self.mass()];
                    if request != [0.; 2] {
                        let got = exchange(request);
                        let axis = usize::from(request[1].abs() > request[0].abs());
                        uptake = (got[axis] / request[axis]).clamp(0., 1.);
                        self.velocity[0] -= got[0] / self.mass();
                        self.velocity[2] -= got[1] / self.mass();
                        self.velocity[1] -= uptake * dv[1];
                        first = false;
                    }
                }
                if AIR && immersed < 1. {
                    air = add(air, self.air_kick(r, 1. - immersed, step));
                }
                self.velocity[1] -= water_state.gravity * step;
                let reaction = (-dot3(self.velocity, n)).max(0.);
                self.velocity = add(self.velocity, mul(n, reaction));
                // Test the externally imposed change of tangent momentum
                // against the static cone. This includes the actual current
                // impulse after reservoir limiting, independent of dt.
                let forcing = sub(self.velocity, start);
                can_hold = !underwater_guard
                    && dot3(forcing, forcing) <= (reaction * bed.rest_slope()).powi(2);
                self.friction(
                    &bed,
                    n,
                    reaction,
                    Contact::Resting {
                        seconds: step,
                        stationary,
                    },
                );
                self.position = add(self.position, mul(add(start, self.velocity), 0.5 * step));
                self.rotate(step);
                time -= step;
            }
            let speed2 =
                dot3(self.velocity, self.velocity) + 0.4 * r * r * dot3(self.spin, self.spin);
            quiet = can_hold && speed2 < 2. * G * 1e-7;
            if quiet {
                self.velocity = [0.; 3];
                self.spin = [0.; 3];
            }
            break;
        }
        self.travel = add(self.travel, sub(self.position, old));
        self.rest_time = if quiet { self.rest_time + dt } else { 0. };
        (self.rest_time >= (2. * r / G).sqrt(), air)
    }

    pub fn collide(&mut self, other: &mut Grain) -> bool {
        // A dispersed population has no single centre on which the
        // other body may act with the inertia of the whole population.
        // Pairwise impulse resolution applies only to individual clasts.
        if self.solid_count() != 1. || other.solid_count() != 1. {
            return false;
        }
        let (ma, mb) = (self.mass(), other.mass());
        if ma <= 0. || mb <= 0. {
            return false;
        }
        let (ra, rb) = (self.solid_radius(), other.solid_radius());
        let d = sub(other.position, self.position);
        let distance2 = dot3(d, d);
        if distance2 >= (ra + rb) * (ra + rb) {
            return false;
        }
        let n = if distance2 > 0. {
            unit(d)
        } else {
            unit(sub(self.velocity, other.velocity))
        };
        let penetration = ra + rb - distance2.sqrt();
        let da = mul(n, -penetration * mb / (ma + mb));
        let db = mul(n, penetration * ma / (ma + mb));
        self.position = add(self.position, da);
        other.position = add(other.position, db);
        self.travel = add(self.travel, da);
        other.travel = add(other.travel, db);
        // Separating overlapping centres increases their moment arm.
        // Preserve orbital angular momentum and the centre velocity by
        // reducing relative transverse speed by the inverse arm ratio.
        let relative = sub(other.velocity, self.velocity);
        let tangential = sub(relative, mul(n, dot3(relative, n)));
        let correction = mul(tangential, penetration / (ra + rb));
        self.velocity = add(self.velocity, mul(correction, mb / (ma + mb)));
        other.velocity = sub(other.velocity, mul(correction, ma / (ma + mb)));
        let (a, b) = (mul(n, ra), mul(n, -rb));
        let rel = sub(
            add(other.velocity, cross(other.spin, b)),
            add(self.velocity, cross(self.spin, a)),
        );
        let vn = dot3(rel, n);
        if vn >= 0. {
            return true;
        }
        let wet = self.moisture.max(other.moisture);
        let e = self
            .restitution(false, wet)
            .min(other.restitution(false, wet));
        let reduced = ma * mb / (ma + mb);
        let jn = -vn * (1. + e) * reduced;
        let vt = sub(rel, mul(n, vn));
        let speed = dot3(vt, vt).sqrt();
        let mu = self.bed().kinetic().min(other.bed().kinetic());
        let mut j = mul(n, jn);
        if speed > 0. {
            j = sub(j, mul(vt, (2. * reduced / 7.).min(mu * jn / speed)));
        }
        self.velocity = sub(self.velocity, mul(j, 1. / ma));
        other.velocity = add(other.velocity, mul(j, 1. / mb));
        self.spin = sub(self.spin, mul(cross(a, j), 2.5 / (ma * ra * ra)));
        other.spin = add(other.spin, mul(cross(b, j), 2.5 / (mb * rb * rb)));
        self.rest_time = 0.;
        other.rest_time = 0.;
        true
    }
}

/// Deterministic broad phase. Stable index tie-break, no hash-iteration order.
pub fn collide_all(grains: &mut [Grain]) -> usize {
    if grains.len() < 2 {
        return 0;
    }
    let mut order = Vec::with_capacity(grains.len());
    let mut hits = 0;
    for iteration in 0..4 {
        order.clear();
        for (i, g) in grains.iter().enumerate() {
            let r = g.solid_radius();
            if r > 0. && g.solid_count() == 1. {
                order.push((g.position[0] - r, i, r));
            }
        }
        order.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        let mut displaced = false;
        for (k, &(left, i, r)) in order.iter().enumerate() {
            for &(other, j, s) in &order[k + 1..] {
                if other > left + 2. * r {
                    break;
                }
                let d = sub(grains[i].position, grains[j].position);
                let gap = (r + s) - if iteration == 0 { 0. } else { r.min(s) * 1e-6 };
                if dot3(d, d) >= gap * gap {
                    continue;
                }
                let (a, b) = grains.split_at_mut(i.max(j));
                if a[i.min(j)].collide(&mut b[0]) {
                    hits += 1;
                    displaced = true;
                }
            }
        }
        if !displaced {
            break;
        }
    }
    hits
}
