//! Swept parcels in the local truck chart. Rigid poses are frozen together
//! at the end of the frame. A signed impulse is accumulated separately for
//! each hub and the sprung body before enforcing the suspension constraints.
use crate::{
    Diagnostics, Location,
    hull::Shell,
    others::{Around, Flying},
    panels::Face,
};
use oxel_hydro::SprayHit;
use oxel_systems::math::*;
use oxel_vehicle::{
    Vehicle,
    rigid::{RADIUS, WIDTH, tyre_distance},
};
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Wrench {
    pub linear: Vec3,
    pub couple: Vec3,
    pub hits: u64,
}
impl Wrench {
    pub fn add(&mut self, more: Self) {
        self.linear = add(self.linear, more.linear);
        self.couple = add(self.couple, more.couple);
        self.hits += more.hits;
    }
}

#[derive(Clone, Default)]
pub(crate) struct Reactions {
    body: Wrench,
    tyres: [Wrench; 4],
    /// The same for the other bodies that got something, by their place in [`Around`].
    pub others: Vec<(u32, Wrench)>,
}
impl Reactions {
    pub fn merge(&mut self, other: Self) {
        let all = std::iter::once(&mut self.body).chain(&mut self.tyres);
        for (dest, src) in all.zip(std::iter::once(other.body).chain(other.tyres)) {
            dest.add(src);
        }
        for (i, blow) in other.others {
            self.give(i, blow);
        }
    }
    /// How often something hit the body of the pickup.
    #[cfg(test)]
    pub fn hits(&self) -> u64 {
        self.body.hits
    }
    /// Something rubs along the body, this far from its centre.
    pub fn rub(&mut self, arm: Vec3, impulse: Vec3) {
        self.body.linear = add(self.body.linear, impulse);
        self.body.couple = add(self.body.couple, cross(arm, impulse));
    }
    /// A blow for one of the others.
    pub fn give(&mut self, i: u32, blow: Wrench) {
        match self.others.iter_mut().find(|o| o.0 == i) {
            Some((_, sum)) => sum.add(blow),
            None => self.others.push((i, blow)),
        }
    }

    pub fn apply_spray(&self, v: &mut Vehicle, d: &mut Diagnostics) {
        if self.body.hits > 0 {
            v.apply_wrench(self.body.linear, self.body.couple);
        }
        d.spray_hits += self.body.hits;
        d.spray_impulse_ns = add(d.spray_impulse_ns, self.body.linear);
        for (i, w) in self.tyres.iter().enumerate() {
            if w.hits > 0 {
                v.apply_wheel_wrench(i, w.linear, w.couple);
                d.spray_hits += w.hits;
                d.spray_impulse_ns = add(d.spray_impulse_ns, w.linear);
            }
        }
    }
    pub fn apply(&self, v: &mut Vehicle, d: &mut Diagnostics) {
        if self.body.hits > 0 {
            v.apply_wrench(self.body.linear, self.body.couple);
            d.solid_hits += self.body.hits;
            d.solid_impulse_ns = add(d.solid_impulse_ns, self.body.linear);
            d.body_solid_impulse_ns = add(d.body_solid_impulse_ns, self.body.linear);
        }
        for (i, w) in self.tyres.iter().enumerate() {
            if w.hits > 0 {
                v.apply_wheel_wrench(i, w.linear, w.couple);
                d.solid_hits += w.hits;
                d.wheel_hits += w.hits;
                d.solid_impulse_ns = add(d.solid_impulse_ns, w.linear);
            }
        }
    }
}

/// Something larger may overlap a tyre by all but this, if a panel holds it there, m.
const PINCHED_M: f64 = 1e-3;

struct Tyre {
    hub: Vec3,
    velocity: Vec3,
    axle: Vec3,
    tilt: Vec3,
    /// The axis of the tilt and its speed, rad/s.
    leans: Vec3,
    tilts: f64,
    rotation: Vec3,
    contacts: [Option<(Vec3, f64)>; 2],
}

/// What water has met.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Met {
    /// A tyre, or a body beside the pickup. It slides off.
    Side,
    Panel(Face),
}

struct Strike {
    hit: SprayHit,
    point_end: Vec3,
    normal_end: Vec3,
    wheel: Option<usize>,
}

/// The ball around the tyre, m.
static BALL_M: LazyLock<f64> = LazyLock::new(|| RADIUS.hypot(0.5 * WIDTH));

impl Tyre {
    /// What is as far from the hub as this is clear of the tyre, however it lies.
    fn reach(r: f64) -> f64 {
        *BALL_M + r
    }
    fn new(v: &Vehicle, i: usize) -> Self {
        let w = &v.wheels[i];
        let axle = rotate(w.orientation, [1., 0., 0.]);
        // The axisymmetric tyre's shape changes only with tilt. Its skin
        // velocity includes the independent signed angular speed.
        let tilt = sub(
            v.angular_velocity,
            scale(axle, dot(v.angular_velocity, axle)),
        );
        let rotation = add(tilt, scale(axle, w.omega));
        let contacts = w.patches.map(|p| {
            (p.load > 0. && p.compression > 0.)
                .then(|| (p.normal, dot(p.normal, sub(p.point, w.position))))
        });
        Self {
            hub: w.position,
            velocity: w.velocity,
            axle,
            tilt,
            leans: unit_or(tilt, axle),
            tilts: norm(tilt),
            rotation,
            contacts,
        }
    }
    fn clearance(&self, p: Vec3) -> (f64, Vec3) {
        let (mut gap, mut n) = tyre_distance(self.axle, p);
        for (up, plane) in self.contacts.into_iter().flatten() {
            let flat = plane - dot(p, up);
            if flat > gap {
                gap = flat;
                n = scale(up, -1.);
            }
        }
        (gap, n)
    }

    #[inline]
    fn overlaps(&self, centre: Vec3, r: f64) -> bool {
        let p = sub(centre, self.hub);
        let axial = dot(self.axle, p);
        // Beside the shoulder the support planes come nearer than the tyre is.
        let far = dot(p, p);
        if axial.abs() >= 0.5 * WIDTH + r
            || far - axial * axial >= (RADIUS + r).powi(2)
            || far >= Self::reach(r).powi(2)
        {
            return false;
        }
        self.clearance(p).0 < r - 1e-10
    }

    /// Exit the convex intersection of the fitted meridian and its
    /// pressure planes. The rear bound is outside the enclosing sphere, where
    /// nothing overlaps. Where the way is longer than `room` it is infinite.
    /// Runs only on a residual overlapping panel/wheel contact.
    fn exit(&self, start: Vec3, dir: Vec3, r: f64, room: f64) -> (f64, SprayHit) {
        /// It comes out clear by less than this, m.
        const CLEAR_M: f64 = 1e-12;
        let p = sub(start, self.hub);
        let (mut lo, mut hi) = (0., Self::reach(r) - dot(p, dir) + 1e-9);
        let mut d = hi.min(room);
        let mut free = None;
        let mut last: Option<(f64, f64)> = None;
        for turn in 0..64 {
            let (gap, n) = self.clearance(add(p, scale(dir, d)));
            let over = gap - r;
            if over < 0. {
                if d == room {
                    free = Some((f64::INFINITY, n));
                    break;
                }
                lo = d
            } else {
                (hi, free) = (d, Some((d, n)));
                if over < CLEAR_M {
                    break;
                }
            }
            if hi - lo < CLEAR_M {
                break;
            }
            // A secant, or the support plane where there is but one point of it. It aims
            // at the clear side.
            let rise = last.map_or(dot(n, dir), |(at, was)| (over - was) / (d - at));
            last = Some((d, over));
            let next = d - (over - 0.5 * CLEAR_M) / rise;
            // Never creep up from one side.
            let halve = turn > 7 && turn % 2 == 1;
            d = if !halve && next > lo && next < hi {
                next
            } else {
                0.5 * (lo + hi)
            };
        }
        let (d, normal) = free.unwrap_or_else(|| (hi, self.clearance(add(p, scale(dir, hi))).1));
        let arm = sub(add(p, scale(dir, d.min(hi))), scale(normal, r));
        (
            d + 1e-10,
            SprayHit {
                fraction: 1.,
                point: add(self.hub, arm),
                normal,
                velocity: add(self.velocity, cross(self.rotation, arm)),
            },
        )
    }

    /// When a point first comes nearer than `r` to the drum around the tyre, as a share of
    /// its way from `x0` by `delta`, if it does until then.
    #[inline]
    fn enters(&self, x0: Vec3, delta: Vec3, r: f64, until: f64) -> Option<f64> {
        let (a, da) = (dot(self.axle, x0), dot(self.axle, delta));
        let (side, round) = (0.5 * WIDTH + r, RADIUS + r);
        let over = a.abs() - side;
        let mut from = 0.;
        if over > 0. {
            let closing = -da * a.signum();
            if over >= until * closing {
                return None;
            }
            from = over / closing;
        }
        let far = dot(x0, x0) - a * a - round * round;
        if far > 0. {
            let (half, square) = (a * da - dot(x0, delta), dot(delta, delta) - da * da);
            let inside = half * half - square * far;
            if half <= 0. || inside < 0. {
                return None;
            }
            from = f64::max(from, far / (half + inside.sqrt()));
        }
        // It may have left the one before it comes into the other.
        let at = add(x0, scale(delta, from));
        let beside = dot(self.axle, at);
        let past =
            beside.abs() > side + 1e-9 || dot(at, at) - beside * beside > round * round + 1e-9;
        (from < until && !past).then_some(from)
    }

    /// Conservative advancement on the fitted convex meridian, by the
    /// speed and the bend of its support plane like on a panel. Use its
    /// actual supporting plane, including the compressed tread half-space.
    /// Neither signed spin nor a large lateral step expands the tyre.
    fn hit(&self, i: usize, start: Vec3, end: Vec3, dt: f64, r: f64, until: f64) -> Option<Strike> {
        let x0 = add(sub(start, self.hub), scale(self.velocity, dt));
        let x1 = sub(end, self.hub);
        let delta = sub(x1, x0);
        let reach = Self::reach(r);
        let angle = self.tilts * dt;
        let mut t = self.enters(x0, delta, r + angle * reach, until)?;
        // How fast a support plane that turns with the tyre can come nearer than its
        // speed says, along the whole way.
        let far = norm(delta);
        let bends = angle * (2. * far + angle * (reach + far));
        for _ in 0..48 {
            let remaining = dt * (1. - t);
            let turn = if self.tilts < 1e-14 {
                IDENTITY
            } else {
                turn(self.leans, self.tilts * remaining)
            };
            let rel = add(x0, scale(delta, t));
            let local = rotate(turn, rel);
            let (distance, n) = self.clearance(local);
            let normal = inverse(turn, n);
            let gap = distance - r;
            if gap <= 1e-9 {
                let surface = sub(local, scale(n, distance));
                let arm = inverse(turn, surface);
                let point = add(sub(self.hub, scale(self.velocity, remaining)), arm);
                let velocity = add(self.velocity, inverse(turn, cross(self.rotation, surface)));
                let relative_speed = dot(normal, sub(sub(end, start), scale(velocity, dt)));
                if t == 0. && relative_speed >= -1e-11 && gap >= -1e-9 {
                    return None;
                }
                return Some(Strike {
                    wheel: Some(i),
                    point_end: add(self.hub, surface),
                    normal_end: n,
                    hit: SprayHit {
                        point,
                        normal,
                        velocity,
                        fraction: t,
                    },
                });
            }
            let closing = -dot(delta, normal) - dt * dot(self.tilt, cross(normal, rel));
            let left = until - t;
            if (bends == 0. && closing <= 0.) || gap > left * (closing + 0.5 * bends * left) {
                return None;
            }
            let root = (closing * closing + 2. * bends * gap).sqrt();
            t += if closing > 0. {
                2. * gap / (closing + root)
            } else {
                (root - closing) / bends
            };
        }
        None
    }
}

pub(crate) struct Sweep {
    tyres: [Tyre; 4],
    centre: Vec3,
    pub others: Around,
}
/// Exact geometry and normal velocity change of a panel contact on the pickup body.
#[derive(Clone, Copy)]
pub(crate) struct PanelContact {
    /// Outward panel normal at contact.
    pub normal: Vec3,
    /// Panel surface velocity at the contact point, m/s.
    pub velocity: Vec3,
    /// Magnitude of normal velocity change imparted to the projectile, m/s.
    pub blow: f64,
}

impl Sweep {
    #[cfg(test)]
    pub(crate) fn tyre_gap(&self, p: Vec3) -> f64 {
        self.tyres
            .iter()
            .map(|w| {
                let rel = sub(p, w.hub);
                if dot(rel, rel) > 0.36 {
                    return 0.1;
                }
                w.clearance(rel).0
            })
            .fold(0.1, f64::min)
    }

    #[cfg(test)]
    pub fn new(v: &Vehicle) -> Self {
        Self::among(v, Around::default())
    }
    /// The tyres, and all bodies beside the pickup.
    pub fn among(v: &Vehicle, others: Around) -> Self {
        Self {
            tyres: std::array::from_fn(|i| Tyre::new(v, i)),
            centre: v.position,
            others,
        }
    }
    fn first(&self, shell: &Shell, start: Vec3, end: Vec3, r: f64, dt: f64) -> Option<Strike> {
        let mut best = shell
            .hit_with_diameter(start, end, 1., 2. * r, dt)
            .map(|(i, h)| {
                let (point_end, normal_end) = shell.end_plane(i, h, (1. - h.fraction) * dt);
                Strike {
                    hit: h,
                    point_end,
                    normal_end,
                    wheel: None,
                }
            });
        for (i, w) in self.tyres.iter().enumerate() {
            let limit = best.as_ref().map_or(1., |b| b.hit.fraction);
            if let Some(h) = w.hit(i, start, end, dt, r, limit)
                && (best.is_none() || h.hit.fraction < limit)
            {
                best = Some(h);
            }
        }
        best
    }
    /// Whether the middle of something is in a tyre. The place is in a chart at `origin`.
    pub fn presses(&self, shell: &Shell, origin: Location, at: Vec3) -> bool {
        let at = add(at, origin.relative_to(shell.origin));
        self.tyres.iter().any(|w| w.overlaps(at, 0.))
    }
    fn react(
        &self,
        wheel: Option<usize>,
        h: SprayHit,
        v: &mut Vec3,
        mass: f64,
        e: f64,
        out: &mut Reactions,
    ) -> f64 {
        let closing = -dot(sub(*v, h.velocity), h.normal);
        if closing <= 0. {
            return 0.;
        }
        // Normal-only impulse. Wet mineral/steel restitution is assigned
        // by the material law. Rubber uses plastic normal capture pending
        // a measured tyre/aggregate rebound law.
        let bounce = if wheel.is_some() { 0. } else { e * closing };
        let dv = scale(h.normal, closing + bounce);
        *v = add(*v, dv);
        let j = scale(dv, -mass);
        let (w, ref_point) = if let Some(i) = wheel {
            (&mut out.tyres[i], self.tyres[i].hub)
        } else {
            (&mut out.body, self.centre)
        };
        w.linear = add(w.linear, j);
        w.couple = add(w.couple, cross(sub(h.point, ref_point), j));
        w.hits += 1;
        bounce
    }

    /// The nearest place at which something is clear of the body and of all tyres, with
    /// the last contact on the way there. None where it is clear already.
    fn out_of(&self, shell: &Shell, end: Vec3, r: f64) -> Option<(Vec3, Option<usize>, SprayHit)> {
        let tyre = self.tyres.iter().any(|w| w.overlaps(end, r));
        shell.joint_exit(end, r, tyre, |pos, dir, room| {
            let (i, w) = self
                .tyres
                .iter()
                .enumerate()
                .find(|(_, w)| w.overlaps(pos, r))?;
            let (d, h) = w.exit(pos, dir, r, room);
            Some((d, i, h))
        })
    }

    /// Water slides on over a tyre and keeps its spread along it. The first panel ends its
    /// flight: it has given its speed towards there, and is where it met it.
    #[expect(
        clippy::too_many_arguments,
        reason = "each one is a different part of the world, and they are lent apart"
    )]
    pub fn splash(
        &self,
        shell: &Shell,
        origin: Location,
        previous: Vec3,
        s: &mut oxel_hydro::Spray,
        diameter: f64,
        dt: f64,
        out: &mut Reactions,
    ) -> Option<Met> {
        let mut position = s.position;
        let mut velocity = s.velocity;
        let mut panel = None;
        let changed = self.constrain(
            shell,
            origin,
            previous,
            &mut position,
            &mut velocity,
            s.volume * oxel_hydro::WATER_DENSITY,
            0.5 * diameter,
            0.,
            dt,
            out,
            |on_panel, n| {
                s.constrain_spread(n);
                if on_panel {
                    panel = Some(n)
                }
                on_panel
            },
        );
        if !changed {
            return None;
        }
        s.position = position;
        s.velocity = velocity;
        Some(panel.map_or(Met::Side, |n| {
            let at = shell.inside(add(position, origin.relative_to(shell.origin)));
            Met::Panel(Face::under(at, shell.along(n)))
        }))
    }

    /// Stop something at whatever is solid on its way from `previous`. `on_hit` hears
    /// of every contact: whether it is a panel of the pickup, and the normal. If it says
    /// so there, the way ends.
    #[expect(
        clippy::too_many_arguments,
        reason = "each one is a different part of the world, and they are lent apart"
    )]
    pub fn constrain(
        &self,
        shell: &Shell,
        origin: Location,
        previous: Vec3,
        position: &mut Vec3,
        velocity: &mut Vec3,
        mass: f64,
        r: f64,
        restitution: f64,
        dt: f64,
        out: &mut Reactions,
        on_hit: impl FnMut(bool, Vec3) -> bool,
    ) -> bool {
        self.constrain_with_panel(
            shell,
            origin,
            previous,
            position,
            velocity,
            mass,
            r,
            restitution,
            dt,
            out,
            on_hit,
            |_, _| [0.; 3],
        )
    }

    /// As [`Self::constrain`], additionally invoking `on_panel` immediately after each
    /// pickup-panel contact (never for tyre-only contacts) with the exact impact point,
    /// normal, panel velocity and normal impulse magnitude, applying the returned
    /// tangential friction impulse to the body at the impact point.
    #[expect(
        clippy::too_many_arguments,
        reason = "each one is a different part of the world, and they are lent apart"
    )]
    pub(crate) fn constrain_with_panel(
        &self,
        shell: &Shell,
        origin: Location,
        previous: Vec3,
        position: &mut Vec3,
        velocity: &mut Vec3,
        mass: f64,
        r: f64,
        restitution: f64,
        dt: f64,
        out: &mut Reactions,
        mut on_hit: impl FnMut(bool, Vec3) -> bool,
        mut on_panel: impl FnMut(PanelContact, &mut Vec3) -> Vec3,
    ) -> bool {
        let truck = |position: &mut Vec3,
                     velocity: &mut Vec3,
                     out: &mut Reactions,
                     on_hit: &mut _,
                     on_panel: &mut _| {
            self.at_truck_with_panel(
                shell,
                origin,
                previous,
                position,
                velocity,
                mass,
                r,
                restitution,
                dt,
                out,
                on_hit,
                on_panel,
            )
        };
        if self.others.is_empty() {
            return truck(position, velocity, out, &mut on_hit, &mut on_panel);
        }
        let offset = origin.relative_to(shell.origin);
        let (from, to) = (add(previous, offset), add(*position, offset));
        let mut flying = Flying {
            from,
            to,
            velocity: *velocity,
            mass,
            r,
            bounces: restitution,
            dt,
            late: 0.,
        };
        let Some((share, _)) = self.others.first(&flying, &[]) else {
            return truck(position, velocity, out, &mut on_hit, &mut on_panel);
        };
        // Whoever is in front of the other gets it.
        let truck_first = self.near(shell, from, to, r, dt)
            && self
                .first(shell, from, to, r, dt)
                .is_some_and(|c| c.hit.fraction < share);
        let mut hit = truck_first && truck(position, velocity, out, &mut on_hit, &mut on_panel);
        (flying.to, flying.velocity) = (add(*position, offset), *velocity);
        if self.others.stop(&mut flying, out, |n| {
            on_hit(false, n);
        }) {
            (*position, *velocity) = (sub(flying.to, offset), flying.velocity);
            hit = true;
        }
        if !truck_first {
            hit |= truck(position, velocity, out, &mut on_hit, &mut on_panel);
        }
        hit
    }
    /// Whether something can meet the pickup at all.
    fn near(&self, shell: &Shell, start: Vec3, end: Vec3, r: f64, dt: f64) -> bool {
        if !shell.present() {
            return false;
        }
        let broad = 3.5 + r + norm(sub(end, start)) + dt * shell.speed();
        let delta = sub(end, self.centre);
        dot(delta, delta) <= broad * broad
    }
    /// The same for the pickup alone.
    #[expect(
        clippy::too_many_arguments,
        reason = "each one is a different part of the world, and they are lent apart"
    )]
    pub fn at_truck(
        &self,
        shell: &Shell,
        origin: Location,
        previous: Vec3,
        position: &mut Vec3,
        velocity: &mut Vec3,
        mass: f64,
        r: f64,
        restitution: f64,
        dt: f64,
        out: &mut Reactions,
        on_hit: impl FnMut(bool, Vec3) -> bool,
    ) -> bool {
        self.at_truck_with_panel(
            shell,
            origin,
            previous,
            position,
            velocity,
            mass,
            r,
            restitution,
            dt,
            out,
            on_hit,
            |_, _| [0.; 3],
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "each one is a different part of the world, and they are lent apart"
    )]
    fn at_truck_with_panel(
        &self,
        shell: &Shell,
        origin: Location,
        previous: Vec3,
        position: &mut Vec3,
        velocity: &mut Vec3,
        mass: f64,
        r: f64,
        restitution: f64,
        dt: f64,
        out: &mut Reactions,
        mut on_hit: impl FnMut(bool, Vec3) -> bool,
        mut on_panel: impl FnMut(PanelContact, &mut Vec3) -> Vec3,
    ) -> bool {
        let offset = origin.relative_to(shell.origin);
        let mut end = add(*position, offset);
        let mut start = add(previous, offset);
        // Keep remote clouds in their own chart. In particular never round
        // trip their offsets through a remote f64 chart on a miss.
        if !self.near(shell, start, end, r, dt) {
            return false;
        }
        let mut react_panel = |wheel: Option<usize>,
                               h: SprayHit,
                               velocity: &mut Vec3,
                               e: f64,
                               out: &mut Reactions|
         -> f64 {
            let before = *velocity;
            let rebound = self.react(wheel, h, velocity, mass, e, out);
            if wheel.is_none() {
                let blow = dot(sub(*velocity, before), h.normal);
                if blow > 0. {
                    let contact = PanelContact {
                        normal: h.normal,
                        velocity: h.velocity,
                        blow,
                    };
                    let rubs = on_panel(contact, velocity);
                    out.rub(sub(h.point, self.centre), rubs);
                }
            }
            rebound
        };
        let mut duration = dt;
        let mut changed = false;
        for _ in 0..4 {
            let Some(c) = self.first(shell, start, end, r, duration) else {
                break;
            };
            changed = true;
            let stays = on_hit(c.wheel.is_none(), c.normal_end);
            let remaining = (1. - c.hit.fraction) * duration;
            let before_panel = *velocity;
            let rebound = react_panel(c.wheel, c.hit, velocity, restitution, out);
            let panel_dv = sub(*velocity, before_panel);
            if stays {
                // In a corner it may touch a second panel as well.
                let rests = add(c.point_end, scale(c.normal_end, r));
                *position = sub(
                    self.out_of(shell, rests, r)
                        .map_or(rests, |(free, ..)| free),
                    offset,
                );
                return true;
            }
            // Carry panel friction deceleration into the remaining chord of this step.
            let tangent_dv = sub(panel_dv, scale(c.hit.normal, dot(panel_dv, c.hit.normal)));
            end = add(end, scale(tangent_dv, remaining));
            let gap = dot(sub(end, c.point_end), c.normal_end) - r;
            let correction = rebound * remaining - gap.min(0.);
            if correction > 0. {
                end = add(end, scale(c.normal_end, correction));
            }
            // Resolve the residual chord from a point on the moving skin.
            // Tangential motion can enter a second panel or wheel well.
            start = add(c.hit.point, scale(c.hit.normal, r + 2e-9));
            duration = remaining;
            if duration <= 1e-10 || correction == 0. {
                break;
            }
        }
        if let Some((free, wheel, h)) = self.out_of(shell, end, r) {
            let stays = on_hit(wheel.is_none(), h.normal);
            react_panel(wheel, h, velocity, 0., out);
            end = free;
            changed = true;
            if stays {
                *position = sub(end, offset);
                return true;
            }
        }
        if let Some((free, from, h)) = shell.bars(add(previous, offset), end, dt) {
            let stays = on_hit(true, h.normal);
            react_panel(None, h, velocity, 0., out);
            end = free;
            changed = true;
            if stays {
                *position = sub(end, offset);
                return true;
            }
            // In front of a wheelhouse there may be the wheel. What is caught between
            // them goes back the way it came until the middle of it is out of the rubber.
            let (back, thin) = (sub(from, end), r.min(PINCHED_M));
            if let Some((i, w)) = self
                .tyres
                .iter()
                .enumerate()
                .find(|(_, w)| w.overlaps(end, thin))
            {
                let dir = unit_or(back, [0., -1., 0.]);
                let (far, h) = w.exit(end, dir, thin, norm(back));
                if far < norm(back) {
                    end = add(end, scale(dir, far));
                    on_hit(false, h.normal);
                    react_panel(Some(i), h, velocity, 0., out);
                } else if let Some((free, wheel, h)) = self.out_of(shell, end, r) {
                    end = free;
                    on_hit(wheel.is_none(), h.normal);
                    react_panel(wheel, h, velocity, 0., out);
                }
            }
        }
        if changed {
            *position = sub(end, offset);
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_vehicle::rigid::{HALF_TRACK, HALF_WHEELBASE, MAX_TRAVEL, MIN_TRAVEL};

    /// The turn that takes +X to a unit vector.
    fn towards(axle: Vec3) -> [f64; 4] {
        turn(
            unit_or(cross([1., 0., 0.], axle), [0., 1., 0.]),
            axle[0].acos(),
        )
    }

    /// A puff of snow beside the shoulder of a tyre, off the tyre and yet nearer to its
    /// support planes than its own size. The search for the way out went to and fro by a
    /// tenth of a nanometre and never came back, so the world stood still.
    #[test]
    fn a_puff_beside_the_shoulder_of_a_tyre_finds_its_way_out() {
        let mut v = Vehicle {
            position: [0.8763671203080632, 0.5585489731204594, 0.44129683979872897],
            orientation: [
                -0.0025893271642272145,
                -0.8198251482127877,
                -0.020565538326331213,
                -0.5722386568347733,
            ],
            ..Vehicle::default()
        };
        // Far away, but for the one beside it.
        v.wheels.iter_mut().for_each(|w| w.position = [50., 0., 0.]);
        let w = &mut v.wheels[0];
        w.position = [2.410642369857764, 0.2777067323731889, 0.76401354220455];
        w.orientation = towards([
            -0.5528425889588151,
            0.019911401474864143,
            -0.8330477824978719,
        ]);
        let normal = [
            -0.007371818140496725,
            0.9999724312874643,
            0.0008904843295304414,
        ];
        w.patches[0].normal = normal;
        w.patches[0].point = add(w.position, scale(normal, -0.42350680153000825));
        (w.patches[0].load, w.patches[0].compression) = (1000., 0.01);
        let (sweep, shell) = (Sweep::new(&v), Shell::new(&v, Location::ZERO, 1. / 60.));
        let at = [2.9512748394171786, 0.2417831715424485, 0.6622440985794956];
        if let Some((free, ..)) = sweep.out_of(&shell, at, 0.1) {
            assert!(norm(sub(free, at)) < 0.2);
            assert!(sweep.out_of(&shell, free, 0.1).is_none());
        }
    }

    /// Whatever the size of a piece, the lean of the truck, the travel and the turn of
    /// its wheels: from anywhere in and around a wheelhouse there is a way out, and
    /// where it ends the piece is clear of everything.
    #[test]
    fn everything_around_a_wheelhouse_finds_its_way_out() {
        let mut dice = 0x9e37_79b9_7f4a_7c15_u64;
        let mut throw = |low: f64, high: f64| {
            dice ^= dice << 13;
            dice ^= dice >> 7;
            dice ^= dice << 17;
            low + (high - low) * (dice >> 11) as f64 / (1_u64 << 53) as f64
        };
        let mut moved = 0;
        for _ in 0..4000 {
            let axis = unit_or(std::array::from_fn(|_| throw(-1., 1.)), [0., 1., 0.]);
            let mut v = Vehicle {
                orientation: turn(axis, throw(0., 3.1)),
                ..Vehicle::default()
            };
            let steer = throw(-0.56, 0.56);
            for i in 0..4 {
                let mut w = v.wheels[i];
                (w.travel, w.steer) = (
                    throw(MIN_TRAVEL, MAX_TRAVEL),
                    if i < 2 { steer } else { 0. },
                );
                w.position = add(v.position, rotate(v.orientation, w.local_position()));
                w.orientation = towards(rotate(v.orientation, w.local_axle()));
                if throw(0., 1.) < 0.5 {
                    let normal = unit_or(std::array::from_fn(|_| throw(-1., 1.)), [0., 1., 0.]);
                    w.patches[0].normal = normal;
                    w.patches[0].point = add(w.position, scale(normal, -throw(0.3, 0.45)));
                    (w.patches[0].load, w.patches[0].compression) = (1000., 0.01);
                }
                v.wheels[i] = w;
            }
            let (sweep, shell) = (Sweep::new(&v), Shell::new(&v, Location::ZERO, 1. / 60.));
            for _ in 0..50 {
                // From fine dust to a cloud.
                let r = 10_f64.powf(throw(-5., -0.4));
                let side = if throw(-1., 1.) < 0. { -1. } else { 1. };
                let end = if throw(-1., 1.) < 0. { -1. } else { 1. };
                let own = [
                    side * HALF_TRACK + throw(-0.6, 0.6),
                    throw(-1., 0.6),
                    end * HALF_WHEELBASE + throw(-1., 1.),
                ];
                let at = add(v.position, rotate(v.orientation, own));
                let Some((free, ..)) = sweep.out_of(&shell, at, r) else {
                    assert!(
                        !sweep.tyres.iter().any(|w| w.overlaps(at, r)),
                        "{r} m at {own:?} stays in a tyre"
                    );
                    continue;
                };
                moved += 1;
                let again = sweep
                    .out_of(&shell, free, r)
                    .map_or(0., |(there, ..)| norm(sub(there, free)));
                assert!(
                    again < 1e-6,
                    "{r} m at {own:?} comes out {again} m inside something else"
                );
            }
        }
        assert!(moved > 50_000, "only {moved} of them were in something");
    }

    #[test]
    fn body_solid_impulse_excludes_wheel_hits_while_total_keeps_both() {
        let body = [0., 0., 0.02];
        let wrench = |linear| Wrench {
            linear,
            couple: [0.; 3],
            hits: u64::from(norm(linear) > 0.),
        };
        for (b, w) in [
            (body, [0.; 3]),
            (body, [0.1, 0., 0.]),
            (body, [-0.1, 0., 0.]),
            (body, [0., 0.1, 0.]),
            (body, [0., -0.1, 0.]),
            (body, [0., 0., 0.1]),
            (body, [0., 0., -0.1]),
            (body, [0., 0., -0.02]),
            ([0.; 3], [0., 0., 0.1]),
        ] {
            let (mut v, mut d) = (Vehicle::default(), Diagnostics::default());
            let (p0, bw, ww) = (v.momenta().0, wrench(b), wrench(w));
            let reactions = Reactions {
                body: bw,
                tyres: [ww, Wrench::default(), Wrench::default(), Wrench::default()],
                ..Reactions::default()
            };
            reactions.apply(&mut v, &mut d);
            assert!(d.is_finite());
            assert_eq!((d.solid_hits, d.wheel_hits), (bw.hits + ww.hits, ww.hits));
            assert_eq!(d.body_solid_impulse_ns, b);
            let total = add(b, w);
            assert!(norm(sub(d.solid_impulse_ns, total)) < 1e-12);
            assert!(norm(sub(sub(v.momenta().0, p0), total)) < 1e-12);
        }
    }
}
