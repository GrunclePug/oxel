//! Continuous impact of a spray cohort on the measured pickup shell.
//! Panel transforms freeze at the end of one rigid tick. The narrow phase
//! integrates constant angular and linear velocity backwards from that pose.
use crate::Location;
use oxel_hydro::{MovingBox, SprayHit};
use oxel_systems::math::*;
use oxel_vehicle::{Vehicle, rigid::HULL_BOXES};
#[cfg(test)]
use {
    crate::Diagnostics,
    oxel_hydro::{Spray, WATER_DENSITY},
};

#[derive(Clone, Copy)]
struct Bounds {
    lo: Vec3,
    hi: Vec3,
}

impl Bounds {
    fn swept(body: &MovingBox, dt: f64) -> Self {
        let [a, b, c] =
            [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]].map(|v| rotate(body.orientation, v));
        // Every rotating corner travels at most its arc length. Bound each
        // coordinate by that excursion plus the signed centre translation.
        let arc = (norm(body.angular_velocity) * dt).min(2.) * norm(body.half);
        let axis = |i: usize| {
            body.half[0] * a[i].abs() + body.half[1] * b[i].abs() + body.half[2] * c[i].abs() + arc
        };
        Self {
            lo: std::array::from_fn(|i| body.center[i] - body.velocity[i].max(0.) * dt - axis(i)),
            hi: std::array::from_fn(|i| body.center[i] - body.velocity[i].min(0.) * dt + axis(i)),
        }
    }
    #[inline]
    fn union(a: Self, b: Self) -> Self {
        Self {
            lo: [
                a.lo[0].min(b.lo[0]),
                a.lo[1].min(b.lo[1]),
                a.lo[2].min(b.lo[2]),
            ],
            hi: [
                a.hi[0].max(b.hi[0]),
                a.hi[1].max(b.hi[1]),
                a.hi[2].max(b.hi[2]),
            ],
        }
    }
    #[inline]
    fn intersects(&self, other: &Self) -> bool {
        self.lo[0] <= other.hi[0]
            && other.lo[0] <= self.hi[0]
            && self.lo[1] <= other.hi[1]
            && other.lo[1] <= self.hi[1]
            && self.lo[2] <= other.hi[2]
            && other.lo[2] <= self.hi[2]
    }
}

#[inline]
fn l1(v: Vec3) -> f64 {
    v[0].abs() + v[1].abs() + v[2].abs()
}

#[inline]
fn rot_q(q: Vec3, w: f64, v: Vec3) -> Vec3 {
    let t = scale(cross(q, v), 2.);
    add(v, add(scale(t, w), cross(q, t)))
}

#[inline]
fn turn_sc(axis: Vec3, s: f64, c: f64, v: Vec3) -> Vec3 {
    add(
        add(scale(v, c), scale(cross(axis, v), s)),
        scale(axis, dot(axis, v) * (1. - c)),
    )
}

#[inline]
fn mat_mul(rows: &[Vec3; 3], v: Vec3) -> Vec3 {
    [dot(rows[0], v), dot(rows[1], v), dot(rows[2], v)]
}

#[inline]
fn nearest(p: Vec3, h: Vec3) -> (Vec3, Vec3, f64) {
    let mut r = [
        p[0].clamp(-h[0], h[0]),
        p[1].clamp(-h[1], h[1]),
        p[2].clamp(-h[2], h[2]),
    ];
    let diff = [p[0] - r[0], p[1] - r[1], p[2] - r[2]];
    let d = norm(diff);
    if d > 0. {
        return (r, scale(diff, 1. / d), d);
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

/// Reactions are simultaneous in the frozen rigid frame. Sum both momenta
/// before projecting a suspension constraint or updating a wheel.
#[cfg(test)]
#[derive(Clone, Copy, Default)]
struct Recoil {
    linear: Vec3,
    angular: Vec3,
    hits: u64,
}
#[cfg(test)]
impl Recoil {
    pub fn apply(&self, v: &mut Vehicle, d: &mut Diagnostics) {
        if self.hits == 0 {
            return;
        }
        v.apply_wrench(self.linear, self.angular);
        d.spray_impulse_ns = add(d.spray_impulse_ns, self.linear);
        d.spray_hits += self.hits;
    }
}

#[derive(Clone, Copy)]
struct Panel {
    body: MovingBox,
    bound: f64,
    center_norm: f64,
    vel_norm: f64,
    mid_arm: f64,
}

/// Many small pieces that share a path: the sides in m of the patch they are
/// spread over, and the deviation of what chance adds to that.
#[derive(Clone, Copy)]
pub(crate) struct Crowd {
    pub sides: [Vec3; 2],
    pub scatter: f64,
}

/// Which panels may touch a box in the body's frame. Every axis is cut into slices, and
/// for each of them a word says what begins before its end, another what ends after its
/// start. A bit stands for a panel, so six words tell what is near.
pub(crate) struct Near {
    rows: [[[u64; SLICES]; 2]; 3],
    /// Where the first slice begins, m, and how many there are in a metre.
    from: [f64; 3],
    per: [f64; 3],
}
const SLICES: usize = 64;
/// The hull is 4.8 m long, and slices of a twelfth of a metre part its walls.
static NEAR: Near = Near::new(HULL_BOXES, [-2.6; 3], [12.; 3]);
impl Near {
    /// 64 boxes at most between two corners.
    pub fn of(boxes: &[[Vec3; 2]], [low, high]: [Vec3; 2]) -> Self {
        Self::new(
            boxes,
            low,
            std::array::from_fn(|k| SLICES as f64 / (high[k] - low[k]).max(1e-3)),
        )
    }
    #[inline]
    const fn slice(from: f64, per: f64, at: f64) -> usize {
        let slice = ((at - from) * per) as usize;
        if slice < SLICES { slice } else { SLICES - 1 }
    }
    const fn new(boxes: &[[Vec3; 2]], from: [f64; 3], per: [f64; 3]) -> Self {
        assert!(boxes.len() <= u64::BITS as usize);
        let mut rows = [[[0; SLICES]; 2]; 3];
        let mut k = 0;
        while k < 3 {
            let mut i = 0;
            while i < boxes.len() {
                let [lo, hi] = boxes[i];
                let mut slice = 0;
                while slice < SLICES {
                    if Self::slice(from[k], per[k], lo[k]) <= slice {
                        rows[k][0][slice] |= 1 << i
                    }
                    if Self::slice(from[k], per[k], hi[k]) >= slice {
                        rows[k][1][slice] |= 1 << i
                    }
                    slice += 1;
                }
                i += 1;
            }
            k += 1;
        }
        Self { rows, from, per }
    }
    #[inline]
    fn along(&self, k: usize, lo: f64, hi: f64) -> u64 {
        let slice = |at| Self::slice(self.from[k], self.per[k], at);
        self.rows[k][0][slice(hi)] & self.rows[k][1][slice(lo)]
    }
    #[inline]
    pub fn around(&self, lo: Vec3, hi: Vec3) -> u64 {
        self.along(0, lo[0], hi[0]) & self.along(1, lo[1], hi[1]) & self.along(2, lo[2], hi[2])
    }
}
/// The panels that may touch a box in the frame of the body, in their order.
#[inline]
pub(crate) fn near(lo: Vec3, hi: Vec3) -> impl Iterator<Item = usize> {
    each(NEAR.around(lo, hi))
}
/// Where a line comes into a box and leaves it, as shares of the way, and through which
/// side it comes. It misses the box if it leaves before it comes. `one` is 1 by the way.
#[inline]
fn slab([lo, hi]: &[Vec3; 2], from: Vec3, way: Vec3, one: Vec3) -> (f64, f64, usize) {
    let (mut enters, mut leaves, mut side) = (f64::NEG_INFINITY, f64::INFINITY, 0);
    for k in 0..3 {
        if way[k] == 0. {
            if from[k] < lo[k] || from[k] > hi[k] {
                leaves = f64::NEG_INFINITY
            }
            continue;
        }
        let [a, b] = [lo[k], hi[k]].map(|face| (face - from[k]) * one[k]);
        if a.min(b) > enters {
            (enters, side) = (a.min(b), k)
        }
        leaves = leaves.min(a.max(b));
    }
    (enters, leaves, side)
}
/// The panels of a set in their order.
#[inline]
pub(crate) fn each(mut set: u64) -> impl Iterator<Item = usize> {
    std::iter::from_fn(move || {
        let first = (set > 0).then(|| set.trailing_zeros() as usize);
        set &= set.wrapping_sub(1);
        first
    })
}

pub struct Shell {
    panels: [Panel; HULL_BOXES.len()],
    envelope: Bounds,
    hull_box: Bounds,
    pub(crate) origin: Location,
    centre: Vec3,
    velocity: Vec3,
    dt: f64,
    /// Centre and orientation before the tick, if somebody said so.
    before: Option<(Vec3, [f64; 4])>,
    valid: bool,
    q: Vec3,
    w: f64,
    spin: f64,
    axis: Vec3,
    angle_dt: f64,
    sin_dt: f64,
    cos_dt: f64,
    turn_dt: Quat,
    /// What an arc strays from its tangent over the whole tick, as a share of the arm.
    stray: f64,
    /// The same in m for the panel that strays most.
    strays: f64,
    /// Rows of R_q^T (world -> body) for tight OBB broadphase.
    rot_t: [Vec3; 3],
    /// Rows of M_0 = R_q^T * R_turn(axis, spin * dt) for broadphase `p0`.
    m0: [Vec3; 3],
}
impl Shell {
    /// Disable panel tests for a world with only guest bodies.
    pub(crate) fn omit(&mut self) {
        self.valid = false;
        self.before = None;
    }
    pub(crate) fn present(&self) -> bool {
        self.valid
    }
    pub(crate) fn speed(&self) -> f64 {
        norm(self.velocity)
    }
    pub(crate) fn centre(&self) -> Vec3 {
        self.centre
    }
    /// Which way an axis of the body points.
    pub(crate) fn axis(&self, k: usize) -> Vec3 {
        self.rot_t[k]
    }
    /// A direction in the frame of the body, a place there, and the way back.
    pub(crate) fn along(&self, v: Vec3) -> Vec3 {
        mat_mul(&self.rot_t, v)
    }
    pub(crate) fn inside(&self, p: Vec3) -> Vec3 {
        self.along(sub(p, self.centre))
    }
    pub(crate) fn turned(&self, v: Vec3) -> Vec3 {
        rot_q(self.q, self.w, v)
    }
    /// How fast the body goes and turns.
    pub(crate) fn moves(&self) -> [Vec3; 2] {
        [self.velocity, scale(self.axis, self.spin)]
    }
    /// How fast it moves so far from its centre.
    pub(crate) fn carries(&self, arm: Vec3) -> Vec3 {
        add(self.velocity, cross(scale(self.axis, self.spin), arm))
    }
    /// The first panel on the way from a place, both in the body's frame: the share of
    /// the way until there, and the side that is met. A panel around the place itself
    /// does not count.
    fn first_wall(&self, from: Vec3, way: Vec3) -> Option<(f64, Vec3)> {
        let Bounds { lo, hi } = self.hull_box;
        if (0..3)
            .any(|k| from[k].max(from[k] + way[k]) < lo[k] || from[k].min(from[k] + way[k]) > hi[k])
        {
            return None;
        }
        let to = add(from, way);
        let near = NEAR.around(
            std::array::from_fn(|k| from[k].min(to[k])),
            std::array::from_fn(|k| from[k].max(to[k])),
        );
        Self::first_of(near, from, way)
    }
    fn first_of(near: u64, from: Vec3, way: Vec3) -> Option<(f64, Vec3)> {
        if near == 0 {
            return None;
        }
        let mut first = None;
        let one = way.map(|w| 1. / w);
        for i in each(near) {
            let (enters, leaves, side) = slab(&HULL_BOXES[i], from, way, one);
            if (0. ..=leaves.min(1.)).contains(&enters)
                && first.is_none_or(|(then, _)| enters < then)
            {
                let mut normal = [0.; 3];
                normal[side] = -way[side].signum();
                first = Some((enters, normal));
            }
        }
        first
    }
    /// Tell where the body stood before the tick, by its place and orientation. The
    /// velocity at the end of a tick does not give that: a wheel that comes down
    /// lifts the body within less than one.
    pub(crate) fn stood(mut self, before: Option<(Location, [f64; 4])>) -> Self {
        self.before = before
            .map(|(at, q)| {
                // The same turn has two signs. Take the one next to that of now.
                let same = (0..3).map(|k| q[k] * self.q[k]).sum::<f64>() + q[3] * self.w;
                let one = same.signum() / q.iter().map(|v| v * v).sum::<f64>().sqrt();
                (at.relative_to(self.origin), q.map(|v| one * v))
            })
            // Somebody may have put the truck elsewhere.
            .filter(|(at, _)| {
                norm(sub(*at, self.centre)) < 0.3 + 2. * self.dt * (5. + self.speed())
            });
        self
    }
    /// What came through a panel within the last `dt` seconds of the tick, whatever the
    /// contacts made of it: the corners where panels meet and a body that jolts leave
    /// gaps between them. Returns where it stops, where in the body it came from, and
    /// the contact. All places are in the chart of the shell.
    pub(crate) fn bars(&self, from: Vec3, to: Vec3, dt: f64) -> Option<(Vec3, Vec3, SprayHit)> {
        /// It stops this far before the panel, m.
        const SKIN: f64 = 1e-3;
        let (mut centre, mut q) = self.before?;
        let end = mat_mul(&self.rot_t, sub(to, self.centre));
        if dt < self.dt {
            let late = 1. - (dt / self.dt).max(0.);
            let now = [self.q[0], self.q[1], self.q[2], self.w];
            centre = std::array::from_fn(|k| centre[k] + late * (self.centre[k] - centre[k]));
            q = std::array::from_fn(|k| q[k] + late * (now[k] - q[k]));
            let one = 1. / q.iter().map(|v| v * v).sum::<f64>().sqrt();
            q = q.map(|v| one * v);
        }
        let start = rot_q([-q[0], -q[1], -q[2]], q[3], sub(from, centre));
        let way = sub(end, start);
        let (share, n) = self.first_wall(start, way)?;
        let part = (share - SKIN / dot(way, n).abs().max(SKIN)).max(0.);
        let arm = rot_q(self.q, self.w, add(start, scale(way, part)));
        let hit = SprayHit {
            fraction: part,
            point: add(self.centre, arm),
            normal: rot_q(self.q, self.w, n),
            velocity: add(self.velocity, cross(scale(self.axis, self.spin), arm)),
        };
        Some((
            hit.point,
            add(self.centre, rot_q(self.q, self.w, start)),
            hit,
        ))
    }
    /// Let a crowd end where the body begins. A sweep stops the middle of it, and
    /// without this the rest would be drawn on the other side of the panel. What
    /// would be there lies in front of it. Returns how far the middle moves, or
    /// None if there is room for all of it.
    pub(crate) fn confine(&self, origin: Location, at: Vec3, crowd: &mut Crowd) -> Option<Vec3> {
        /// Deviations of chance that anybody sees.
        const SEEN: f64 = 2.;
        if !self.valid {
            return None;
        }
        let at = sub(add(at, origin.relative_to(self.origin)), self.centre);
        let most = 0.5 * (norm(crowd.sides[0]) + norm(crowd.sides[1])) + SEEN * crowd.scatter;
        if most <= 0.01 {
            return None;
        }
        let start = mat_mul(&self.rot_t, at);
        if (0..3)
            .any(|k| start[k] < self.hull_box.lo[k] - most || start[k] > self.hull_box.hi[k] + most)
        {
            return None;
        }
        // Only what the crowd can reach, wherever the panels push it.
        let near = NEAR.around(start.map(|v| v - 2. * most), start.map(|v| v + 2. * most));
        if near == 0 {
            return None;
        }
        let free = |from: Vec3, way: Vec3| Self::first_of(near, from, way).map_or(1., |w| w.0);
        let mut p = start;
        let [mut long, mut wide] = crowd.sides.map(|s| mat_mul(&self.rot_t, s));
        if norm(long) < norm(wide) {
            std::mem::swap(&mut long, &mut wide);
        }
        let swapped = norm(crowd.sides[0]) < norm(crowd.sides[1]);
        let mut cut = false;
        for k in 0..3 {
            let side = match k {
                0 => long,
                1 => wide,
                _ => [0.; 3],
            };
            let along = match k {
                0 => long,
                1 => wide,
                _ => cross(long, wide),
            };
            let size = norm(along);
            if size < 1e-9 {
                continue;
            }
            let (u, half) = (scale(along, 1. / size), 0.5 * norm(side));
            let reach = half + SEEN * crowd.scatter;
            // A corner may meet what the middle passes.
            let from: &[f64] = if k == 1 { &[-0.5, 0., 0.5] } else { &[0.] };
            let [mut ahead, mut behind] = [1., -1.].map(|sign| {
                let way = scale(u, sign * reach);
                reach
                    * from
                        .iter()
                        .map(|&f| free(add(p, scale(long, f)), way))
                        .fold(1., f64::min)
            });
            if ahead >= reach && behind >= reach {
                continue;
            }
            cut = true;
            crowd.scatter = crowd.scatter.min(ahead.min(behind) / SEEN);
            [ahead, behind] = [ahead, behind].map(|v| (v - SEEN * crowd.scatter).clamp(0., half));
            p = add(p, scale(u, 0.5 * (ahead - behind)));
            let left = scale(u, ahead + behind);
            match k {
                0 => long = left,
                1 => wide = left,
                _ => {}
            }
        }
        if !cut {
            return None;
        }
        let world = |v: Vec3| rot_q(self.q, self.w, v);
        crowd.sides = if swapped {
            [world(wide), world(long)]
        } else {
            [world(long), world(wide)]
        };
        Some(world(sub(p, start)))
    }
    pub fn new(v: &Vehicle, origin: Location, dt: f64) -> Self {
        let [qx, qy, qz, qw] = v.orientation;
        let length2 = qx * qx + qy * qy + qz * qz + qw * qw;
        let valid = length2.is_finite() && length2 > 0.;
        let (q, w) = if valid {
            let inv = 1. / length2.sqrt();
            (scale([qx, qy, qz], inv), qw * inv)
        } else {
            ([0.; 3], 1.)
        };
        let spin = norm(v.angular_velocity);
        let axis = if spin > 0. {
            scale(v.angular_velocity, 1. / spin)
        } else {
            [0.; 3]
        };
        let rot_t = [
            rot_q(q, w, [1., 0., 0.]),
            rot_q(q, w, [0., 1., 0.]),
            rot_q(q, w, [0., 0., 1.]),
        ];
        let axis_body = mat_mul(&rot_t, axis);
        let angle_dt = spin * dt;
        let (sin_dt, cos_dt) = if angle_dt == 0. {
            (0., 1.)
        } else {
            angle_dt.sin_cos()
        };
        let turn_dt = increment(v.angular_velocity, dt);
        let m0 = if angle_dt == 0. {
            rot_t
        } else {
            [
                turn_sc(axis, -sin_dt, cos_dt, rot_t[0]),
                turn_sc(axis, -sin_dt, cos_dt, rot_t[1]),
                turn_sc(axis, -sin_dt, cos_dt, rot_t[2]),
            ]
        };
        // Exact monotonic bound on |m - R_turn(alpha)*(m - alpha*(a x m))| / |a x m|
        // over all alpha in [0, angle_dt] (sum of squares, cancellation-free).
        let shift_factor = if angle_dt > 0. {
            let half_s = (0.5 * angle_dt).sin();
            (2. * half_s * half_s).hypot((angle_dt - sin_dt).abs())
        } else {
            0.
        };

        let mut envelope = Bounds {
            lo: [f64::INFINITY; 3],
            hi: [f64::NEG_INFINITY; 3],
        };
        let mut hull_box = Bounds {
            lo: [f64::INFINITY; 3],
            hi: [f64::NEG_INFINITY; 3],
        };
        let panels = std::array::from_fn(|i| {
            let [lo, hi] = HULL_BOXES[i];
            let mid = scale(add(lo, hi), 0.5);
            let arm = rotate(v.orientation, mid);
            let half = scale(sub(hi, lo), 0.5);
            let body = MovingBox {
                center: add(v.position, arm),
                half,
                velocity: add(v.velocity, cross(v.angular_velocity, arm)),
                angular_velocity: v.angular_velocity,
                orientation: v.orientation,
            };
            let bounds = Bounds::swept(&body, dt);
            envelope = Bounds::union(envelope, bounds);
            let mid_arm = norm(cross(axis_body, mid));
            let shift = mid_arm * shift_factor;
            let b = Bounds {
                lo: [lo[0] - shift, lo[1] - shift, lo[2] - shift],
                hi: [hi[0] + shift, hi[1] + shift, hi[2] + shift],
            };
            hull_box = Bounds::union(hull_box, b);
            Panel {
                body,
                bound: norm(half),
                center_norm: norm(body.center),
                vel_norm: norm(body.velocity),
                mid_arm,
            }
        });
        Self {
            strays: panels
                .iter()
                .fold(0., |far: f64, panel: &Panel| far.max(panel.mid_arm))
                * shift_factor,
            panels,
            envelope,
            hull_box,
            origin,
            centre: v.position,
            velocity: v.velocity,
            dt,
            valid,
            before: None,
            q,
            w,
            spin,
            axis,
            angle_dt,
            sin_dt,
            cos_dt,
            turn_dt,
            stray: shift_factor,
            rot_t,
            m0,
        }
    }

    /// Bit-exact narrow phase matching `Spray::hit_box` while reusing
    /// per-tick shell invariants, avoiding redundant `sin_cos`/`sqrt` calls,
    /// and pruning against any earlier hit `best_f`.
    #[inline]
    #[expect(
        clippy::too_many_arguments,
        reason = "inner narrow-phase helper reuses precomputed per-tick rotation invariants"
    )]
    fn hit_panel(
        &self,
        panel: &Panel,
        prev: Vec3,
        pos: Vec3,
        radius: f64,
        dt: f64,
        angle: f64,
        sin_a: f64,
        cos_a: f64,
        best_f: Option<f64>,
    ) -> Option<SprayHit> {
        let body = &panel.body;
        let end = sub(pos, body.center);
        let start = add(sub(prev, body.center), scale(body.velocity, dt));
        let relative = sub(end, start);
        let scale_sq = dot(relative, relative);
        if !(scale_sq.is_finite() && angle.is_finite() && radius.is_finite()) {
            return None;
        }
        let reach = panel.bound + radius;
        let mut t = 0.;
        const EPS: f64 = 1e-11;
        let mut separating_touch = true;
        let mut curvature_cache: Option<f64> = None;
        let mut touch_params: Option<(f64, f64)> = None;
        let horizon = best_f.unwrap_or(1.);
        loop {
            let arm = if t == 0. {
                start
            } else {
                add(start, scale(relative, t))
            };
            let theta = (1. - t) * angle;
            let (s_th, c_th) = if t == 0. {
                (sin_a, cos_a)
            } else if theta == 0. {
                (0., 1.)
            } else {
                theta.sin_cos()
            };
            let turned_arm = if theta == 0. {
                arm
            } else {
                turn_sc(self.axis, s_th, c_th, arm)
            };
            let p = rot_q(scale(self.q, -1.), self.w, turned_arm);
            let (r_pt, n, d) = nearest(p, body.half);
            let gap = d - radius;
            let qn = rot_q(self.q, self.w, n);
            let normal = if theta == 0. {
                qn
            } else {
                turn_sc(self.axis, -s_th, c_th, qn)
            };
            if gap < -EPS {
                let qr = rot_q(self.q, self.w, r_pt);
                let lever = if theta == 0. {
                    qr
                } else {
                    turn_sc(self.axis, -s_th, c_th, qr)
                };
                let center = add(body.center, scale(body.velocity, (t - 1.) * dt));
                return Some(SprayHit {
                    fraction: t,
                    point: add(center, lever),
                    normal,
                    velocity: add(body.velocity, cross(body.angular_velocity, lever)),
                });
            }
            let closing = angle * dot(normal, cross(self.axis, arm)) - dot(normal, relative);
            if separating_touch {
                if gap <= EPS {
                    // Exact-conservative guard before computing sqrt: if closing
                    // exceeds the upper bound on coordinate_error on a flat face,
                    // separating_touch is guaranteed false.
                    let speed_hi = l1(relative) + angle * reach;
                    let ce_hi = 16.
                        * f64::EPSILON
                        * (panel.center_norm + dt * panel.vel_norm + reach + speed_hi);
                    let edge_hi = ((p[0].abs() + ce_hi >= body.half[0]) as u8
                        + (p[1].abs() + ce_hi >= body.half[1]) as u8
                        + (p[2].abs() + ce_hi >= body.half[2]) as u8)
                        > 1;
                    if !edge_hi && closing > ce_hi {
                        separating_touch = false;
                    } else {
                        let (speed, coordinate_error) = *touch_params.get_or_insert_with(|| {
                            let speed = scale_sq.sqrt() + angle * reach;
                            let ce = 16.
                                * f64::EPSILON
                                * (panel.center_norm + dt * panel.vel_norm + reach + speed);
                            (speed, ce)
                        });
                        let edge = ((p[0].abs() + coordinate_error >= body.half[0]) as u8
                            + (p[1].abs() + coordinate_error >= body.half[1]) as u8
                            + (p[2].abs() + coordinate_error >= body.half[2]) as u8)
                            > 1;
                        let uncertainty = if edge {
                            1. + speed / radius.max(EPS)
                        } else {
                            1.
                        };
                        separating_touch = closing <= coordinate_error * uncertainty;
                    }
                } else {
                    separating_touch = false;
                }
            }
            if gap <= EPS && !separating_touch {
                let qr = rot_q(self.q, self.w, r_pt);
                let lever = if theta == 0. {
                    qr
                } else {
                    turn_sc(self.axis, -s_th, c_th, qr)
                };
                let center = add(body.center, scale(body.velocity, (t - 1.) * dt));
                return Some(SprayHit {
                    fraction: t,
                    point: add(center, lever),
                    normal,
                    velocity: add(body.velocity, cross(body.angular_velocity, lever)),
                });
            }
            let curvature = *curvature_cache.get_or_insert_with(|| {
                if angle > 0. {
                    angle
                        * (2. * norm(cross(self.axis, relative))
                            + angle
                                * norm(cross(self.axis, start)).max(norm(cross(self.axis, end))))
                } else {
                    0.
                }
            });
            let accel = if curvature > 0. {
                curvature * norm(cross(self.axis, normal))
            } else {
                0.
            };
            let gap = gap.max(0.) + if separating_touch { EPS } else { 0. };
            let left = horizon - t;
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
            if let Some(bf) = best_f
                && next >= bf
            {
                return None;
            }
            t = next;
        }
    }

    pub(crate) fn hit_with_diameter(
        &self,
        prev: Vec3,
        pos: Vec3,
        volume: f64,
        diameter: f64,
        dt: f64,
    ) -> Option<(usize, SprayHit)> {
        if !(self.valid && dt > 0. && dt.is_finite() && volume > 0. && volume.is_finite()) {
            return None;
        }
        let r = diameter * 0.5;
        let swept = Bounds {
            lo: [
                prev[0].min(pos[0]) - r,
                prev[1].min(pos[1]) - r,
                prev[2].min(pos[2]) - r,
            ],
            hi: [
                prev[0].max(pos[0]) + r,
                prev[1].max(pos[1]) + r,
                prev[2].max(pos[2]) + r,
            ],
        };
        let within_dt = dt <= self.dt;
        if within_dt && !self.envelope.intersects(&swept) {
            return None;
        }

        let (angle, sin_a, cos_a, m_start) = if dt == self.dt {
            (self.angle_dt, self.sin_dt, self.cos_dt, self.m0)
        } else {
            let a = self.spin * dt;
            if a == 0. {
                (0., 0., 1., self.rot_t)
            } else {
                let (s, c) = a.sin_cos();
                let m = [
                    turn_sc(self.axis, -s, c, self.rot_t[0]),
                    turn_sc(self.axis, -s, c, self.rot_t[1]),
                    turn_sc(self.axis, -s, c, self.rot_t[2]),
                ];
                (a, s, c, m)
            }
        };

        // Tight body-frame OBB broadphase: zero orientation or velocity bloat.
        let end_v = sub(pos, self.centre);
        let start_v = add(sub(prev, self.centre), scale(self.velocity, dt));
        let end_v_b = mat_mul(&self.rot_t, end_v);
        let p0 = mat_mul(&m_start, start_v);
        let curv_v = if angle > 0. {
            let rel_v = sub(end_v, start_v);
            angle
                * (2. * l1(cross(self.axis, rel_v))
                    + angle * l1(cross(self.axis, start_v)).max(l1(cross(self.axis, end_v))))
        } else {
            0.
        };
        let pad = r + 0.125 * curv_v + 1e-8 * (1. + l1(p0) + l1(end_v_b));
        let body_swept = Bounds {
            lo: [
                p0[0].min(end_v_b[0]) - pad,
                p0[1].min(end_v_b[1]) - pad,
                p0[2].min(end_v_b[2]) - pad,
            ],
            hi: [
                p0[0].max(end_v_b[0]) + pad,
                p0[1].max(end_v_b[1]) + pad,
                p0[2].max(end_v_b[2]) + pad,
            ],
        };
        if within_dt && !self.hull_box.intersects(&body_swept) {
            return None;
        }

        let (stray, strays) = if within_dt {
            (self.stray, self.strays)
        } else {
            let half_s = (0.5 * angle).sin();
            let stray = (2. * half_s * half_s).hypot((angle - sin_a).abs());
            (
                stray,
                self.panels
                    .iter()
                    .fold(0., |far: f64, panel| far.max(panel.mid_arm))
                    * stray,
            )
        };
        let near = NEAR.around(
            body_swept.lo.map(|v| v - strays),
            body_swept.hi.map(|v| v + strays),
        );
        let mut best: Option<(usize, SprayHit)> = None;
        for i in each(near) {
            let ([lo, hi], s) = (HULL_BOXES[i], self.panels[i].mid_arm * stray);
            let b = Bounds {
                lo: [lo[0] - s, lo[1] - s, lo[2] - s],
                hi: [hi[0] + s, hi[1] + s, hi[2] + s],
            };
            if !b.intersects(&body_swept) {
                continue;
            }
            let best_f = best.as_ref().map(|b| b.1.fraction);
            if let Some(h) = self.hit_panel(
                &self.panels[i],
                prev,
                pos,
                r,
                dt,
                angle,
                sin_a,
                cos_a,
                best_f,
            ) {
                if h.fraction == 0. {
                    return Some((i, h));
                }
                if best_f.is_none_or(|bf| h.fraction.total_cmp(&bf).is_lt()) {
                    best = Some((i, h));
                }
            }
        }
        best
    }

    #[cfg(test)]
    fn hit(&self, prev: Vec3, s: &Spray, dt: f64) -> Option<(usize, SprayHit)> {
        self.hit_with_diameter(prev, s.position, s.volume, s.drop_diameter(), dt)
    }

    /// Each packet keeps its own mineral, water and optical inventory. A
    /// completely inelastic normal response lets it slide under gravity.
    /// It can re-enter free flight at an edge and land on the wet grid.
    /// Tangential adhesion, capillary retention and secondary splash at
    /// the panel are not resolved by this slip boundary.
    #[cfg(test)]
    fn impact(&self, origin: Location, previous: Vec3, s: &mut Spray, dt: f64, out: &mut Recoil) {
        self.impact_with_diameter(origin, previous, s, s.drop_diameter(), dt, out);
    }

    #[cfg(test)]
    #[inline]
    fn impact_with_diameter(
        &self,
        origin: Location,
        previous: Vec3,
        s: &mut Spray,
        diameter: f64,
        dt: f64,
        out: &mut Recoil,
    ) {
        self.first_impact(origin, previous, s, diameter, dt, out);
        let offset = origin.relative_to(self.origin);
        if let Some((centre, h)) = self.exterior(add(s.position, offset), diameter * 0.5) {
            s.position = sub(centre, offset);
            s.constrain_spread(h.normal);
            let speed = dot(sub(s.velocity, h.velocity), h.normal);
            if speed < 0. {
                let recoil = scale(h.normal, speed * WATER_DENSITY * s.volume);
                out.linear = add(out.linear, recoil);
                out.angular = add(out.angular, cross(sub(h.point, self.centre), recoil));
                out.hits += 1;
                s.velocity = sub(s.velocity, scale(h.normal, speed));
            }
        }
    }

    /// A body-frame section through the union of rounded panels. Walk the
    /// connected interval on each of ±X, ±Y, ±Z until it reaches open air.
    /// A projection to an internal seam cannot be a solution. The returned
    /// normal belongs to the final exposed face (or its rounded edge).
    #[cfg(test)]
    fn exterior(&self, centre: Vec3, r: f64) -> Option<(Vec3, SprayHit)> {
        self.joint_exit(centre, r, false, |_, _, _| None)
            .map(|(p, _, h)| (p, h))
    }

    /// A space between panels need not be open air: a wheel may occupy
    /// that space. Advance the union endpoint along one body axis at a
    /// time, including the full intervening tyre interval, then choose the
    /// shortest free exit. Only the final exposed surface gets the recoil.
    /// `wheel_exit` hears how long the rest of a way may be, and answers with infinity
    /// where the tyre is longer than that.
    pub(crate) fn joint_exit(
        &self,
        centre: Vec3,
        r: f64,
        in_tyres: bool,
        mut wheel_exit: impl FnMut(Vec3, Vec3, f64) -> Option<(f64, usize, SprayHit)>,
    ) -> Option<(Vec3, Option<usize>, SprayHit)> {
        if !self.valid || r <= 0. {
            return None;
        }
        let p = mat_mul(&self.rot_t, sub(centre, self.centre));
        let near = [0, 1, 2].map(|k| NEAR.along(k, p[k] - r, p[k] + r));
        if !in_tyres {
            if (0..3).any(|k| p[k] <= self.hull_box.lo[k] - r || p[k] >= self.hull_box.hi[k] + r) {
                return None;
            }
            let inside = each(near[0] & near[1] & near[2]).any(|i| {
                let [a, b] = HULL_BOXES[i];
                if !(0..3).all(|k| p[k] > a[k] - r && p[k] < b[k] + r) {
                    return false;
                }
                let d = sub(p, std::array::from_fn(|j| p[j].clamp(a[j], b[j])));
                dot(d, d) < (r - 1e-11).max(0.).powi(2)
            });
            if !inside {
                return None;
            }
        }
        // Each turn leaves a panel or a tyre for good, but for the last digit. A way that
        // takes longer is none.
        const TURNS: usize = 2 * (HULL_BOXES.len() + 4);
        let mut nearest = f64::INFINITY;
        let mut best = None;
        for axis in 0..3 {
            let mut intervals = [(0., 0., 0); HULL_BOXES.len()];
            let mut len = 0;
            let a = (axis + 1) % 3;
            let b = (axis + 2) % 3;
            for i in each(near[a] & near[b]) {
                let [lo, hi] = HULL_BOXES[i];
                let da = p[a] - p[a].clamp(lo[a], hi[a]);
                let db = p[b] - p[b].clamp(lo[b], hi[b]);
                let pad = r * r - da * da - db * db;
                if pad <= 0. {
                    continue;
                }
                let extent = pad.sqrt();
                intervals[len] = (lo[axis] - extent, hi[axis] + extent, i);
                len += 1;
            }
            for sign in [-1., 1.] {
                let mut ray = [0.; 3];
                ray[axis] = sign;
                let world_dir = rot_q(self.q, self.w, ray);
                let mut q = p;
                let mut panel = None;
                let mut tyre = None;
                let mut ends = false;
                for _ in 0..TURNS {
                    let old = q[axis];
                    for &(lo, hi, i) in &intervals[..len] {
                        if lo <= q[axis] + 1e-11 && hi >= q[axis] - 1e-11 {
                            let extent = if sign > 0. { hi } else { lo };
                            if (extent - q[axis]) * sign > 0. {
                                q[axis] = extent;
                                panel = Some(i);
                                tyre = None;
                            }
                        }
                    }
                    let room = nearest - (q[axis] - p[axis]).abs();
                    if room <= 0. {
                        break;
                    }
                    let pos = add(self.centre, rot_q(self.q, self.w, q));
                    if let Some((extra, i, h)) = wheel_exit(pos, world_dir, room) {
                        q[axis] += sign * extra;
                        tyre = Some((i, h));
                    }
                    ends = old == q[axis] || (q[axis] - p[axis]).abs() >= nearest;
                    if ends {
                        break;
                    }
                }
                let dist = (q[axis] - p[axis]).abs();
                if !ends || dist >= nearest {
                    continue;
                }
                let (wheel, h) = if let Some((i, h)) = tyre {
                    (Some(i), h)
                } else if let Some(i) = panel {
                    let [lo, hi] = HULL_BOXES[i];
                    let foot = std::array::from_fn(|j| q[j].clamp(lo[j], hi[j]));
                    let normal = rot_q(self.q, self.w, unit_or(sub(q, foot), [0., 1., 0.]));
                    let arm = rot_q(self.q, self.w, foot);
                    let velocity = add(
                        self.velocity,
                        cross(self.panels[i].body.angular_velocity, arm),
                    );
                    (
                        None,
                        SprayHit {
                            point: add(self.centre, arm),
                            fraction: 1.,
                            normal,
                            velocity,
                        },
                    )
                } else {
                    continue;
                };
                nearest = dist;
                q[axis] += sign * 1e-10;
                best = Some((add(self.centre, rot_q(self.q, self.w, q)), wheel, h));
            }
        }
        best
    }

    pub(crate) fn end_plane(&self, i: usize, h: SprayHit, remaining: f64) -> (Vec3, Vec3) {
        let body = &self.panels[i].body;
        let turn = if remaining == self.dt {
            self.turn_dt
        } else {
            increment(body.angular_velocity, remaining)
        };
        let arm = rotate(
            turn,
            add(sub(h.point, body.center), scale(body.velocity, remaining)),
        );
        (add(body.center, arm), rotate(turn, h.normal))
    }

    #[cfg(test)]
    #[inline]
    fn first_impact(
        &self,
        origin: Location,
        previous: Vec3,
        s: &mut Spray,
        diameter: f64,
        dt: f64,
        out: &mut Recoil,
    ) {
        let offset = origin.relative_to(self.origin);
        let pos = add(offset, s.position);
        let Some((i, h)) =
            self.hit_with_diameter(add(previous, offset), pos, s.volume, diameter, dt)
        else {
            return;
        };
        let body = &self.panels[i].body;
        let remaining = (1. - h.fraction) * dt;
        let turn = if h.fraction == 0. && dt == self.dt {
            self.turn_dt
        } else {
            increment(body.angular_velocity, remaining)
        };
        let n = rotate(turn, h.normal);
        let arm = rotate(
            turn,
            add(sub(h.point, body.center), scale(body.velocity, remaining)),
        );
        let end_point = add(body.center, arm);
        s.constrain_spread(n);
        let normal_speed = dot(sub(s.velocity, h.velocity), h.normal).min(0.);
        let delta = scale(h.normal, -normal_speed);
        let recoil = scale(delta, -WATER_DENSITY * s.volume);
        // Reactions on overlapping boxes are mutually exclusive. Geometry
        // remains frozen across the entire batch to avoid order bias.
        if normal_speed < 0. {
            out.linear = add(out.linear, recoil);
            out.angular = add(out.angular, cross(sub(h.point, self.centre), recoil));
            out.hits += 1;
            s.velocity = add(s.velocity, delta);
        }
        let penetration = 0.5 * diameter - dot(sub(pos, end_point), n);
        if penetration > 0. {
            s.position = add(s.position, scale(n, penetration));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::divide::Scenario;
    use crate::{Controls, TyreKind};
    use std::f64::consts::PI;

    fn reference_impact(
        v: &Vehicle,
        shell_origin: Location,
        origin: Location,
        previous: Vec3,
        s: &mut Spray,
        dt: f64,
        out: &mut Recoil,
    ) {
        let panels: [MovingBox; HULL_BOXES.len()] = std::array::from_fn(|i| {
            let [lo, hi] = HULL_BOXES[i];
            let arm = rotate(v.orientation, scale(add(lo, hi), 0.5));
            MovingBox {
                center: add(v.position, arm),
                half: scale(sub(hi, lo), 0.5),
                velocity: add(v.velocity, cross(v.angular_velocity, arm)),
                angular_velocity: v.angular_velocity,
                orientation: v.orientation,
            }
        });
        let offset = origin.relative_to(shell_origin);
        let local = Spray {
            position: add(offset, s.position),
            ..*s
        };
        let prev_local = add(previous, offset);
        let Some((i, h)) = panels
            .iter()
            .enumerate()
            .filter_map(|(i, body)| Some((i, local.hit_box(prev_local, body, dt)?)))
            .min_by(|a, b| a.1.fraction.total_cmp(&b.1.fraction))
        else {
            return;
        };
        let body = &panels[i];
        let remaining = (1. - h.fraction) * dt;
        let turn = increment(body.angular_velocity, remaining);
        let n = rotate(turn, h.normal);
        let arm = rotate(
            turn,
            add(sub(h.point, body.center), scale(body.velocity, remaining)),
        );
        let end_point = add(body.center, arm);
        s.constrain_spread(n);
        let normal_speed = dot(sub(s.velocity, h.velocity), h.normal).min(0.);
        let delta = scale(h.normal, -normal_speed);
        let recoil = scale(delta, -WATER_DENSITY * s.volume);
        if normal_speed < 0. {
            out.linear = add(out.linear, recoil);
            out.angular = add(out.angular, cross(sub(h.point, v.position), recoil));
            out.hits += 1;
            s.velocity = add(s.velocity, delta);
        }
        let penetration = 0.5 * s.drop_diameter() - dot(sub(local.position, end_point), n);
        if penetration > 0. {
            s.position = add(s.position, scale(n, penetration));
        }
    }

    fn assert_spray_bits_eq(a: &Spray, b: &Spray, ctx: &str) {
        for k in 0..3 {
            assert_eq!(
                a.position[k].to_bits(),
                b.position[k].to_bits(),
                "{ctx} position[{k}]"
            );
            assert_eq!(
                a.velocity[k].to_bits(),
                b.velocity[k].to_bits(),
                "{ctx} velocity[{k}]"
            );
            assert_eq!(
                a.spray_strip[k].to_bits(),
                b.spray_strip[k].to_bits(),
                "{ctx} spray_strip[{k}]"
            );
            assert_eq!(
                a.spray_arc[k].to_bits(),
                b.spray_arc[k].to_bits(),
                "{ctx} spray_arc[{k}]"
            );
            assert_eq!(
                a.spray_spread[k].to_bits(),
                b.spray_spread[k].to_bits(),
                "{ctx} spray_spread[{k}]"
            );
            assert_eq!(
                a.spray_velocity_spread[k].to_bits(),
                b.spray_velocity_spread[k].to_bits(),
                "{ctx} spray_velocity_spread[{k}]"
            );
        }
        for k in 0..2 {
            assert_eq!(
                a.spray_interval[k].to_bits(),
                b.spray_interval[k].to_bits(),
                "{ctx} spray_interval[{k}]"
            );
        }
        assert_eq!(a.volume.to_bits(), b.volume.to_bits(), "{ctx} volume");
        assert_eq!(a.diameter.to_bits(), b.diameter.to_bits(), "{ctx} diameter");
        assert_eq!(a.cargo, b.cargo, "{ctx} cargo");
    }

    fn assert_recoil_bits_eq(a: &Recoil, b: &Recoil, ctx: &str) {
        assert_eq!(a.hits, b.hits, "{ctx} hits");
        for k in 0..3 {
            assert_eq!(
                a.linear[k].to_bits(),
                b.linear[k].to_bits(),
                "{ctx} linear[{k}]"
            );
            assert_eq!(
                a.angular[k].to_bits(),
                b.angular[k].to_bits(),
                "{ctx} angular[{k}]"
            );
        }
    }

    #[test]
    fn corner_recoil_and_angular_momentum_close_in_the_vehicle_frame() {
        let mut w = crate::divide::open(Scenario::Rollover, 42);
        let truck = &mut w.truck;
        let dt = 1. / 60.;
        let mut impulses = Vec::new();
        for angle in [0., PI * 0.47, PI, -PI * 0.3] {
            let q = turn([0., 0., 1.], angle);
            let body = |p| rotate(q, p);
            for x in [0, 1_i128 << 102, -(1_i128 << 105)] {
                let origin = Location::at_cell(x + 14, -x - 90);
                let anchor = Location::at_cell(x - 8, -x + 8);
                let offset = origin.relative_to(anchor);
                truck.orientation = q;
                truck.angular_velocity = [0., 0.08, -0.25];
                truck.velocity = [0., 1., 2.7];
                truck.apply_impulse_at_point([0.; 3], truck.position);
                let start = add(truck.position, body([0.27, 0.79, 0.92]));
                let speed = body([0., 0., -38.]);
                let mut s = Spray {
                    position: add(start, scale(speed, dt)),
                    velocity: speed,
                    diameter: 0.001,
                    volume: 0.0001,
                    cargo: std::array::from_fn(|i| (i + 1) as f64 * 1e-8),
                    ..Default::default()
                };
                let shell = Shell::new(truck, origin, dt);
                let (_, h) = shell.hit(start, &s, dt).expect("windscreen");
                let incoming = dot(h.normal, sub(s.velocity, h.velocity));
                assert!(incoming < -30.);
                let recoil = scale(h.normal, s.volume * WATER_DENSITY * incoming);
                let (p0, l0) = truck.momenta();
                let c = truck.center_of_mass();
                let mut d = Diagnostics::default();
                s.position = add(s.position, offset);
                let prev = s;
                let mut batch = Recoil::default();
                shell.impact(anchor, add(start, offset), &mut s, dt, &mut batch);
                batch.apply(truck, &mut d);
                let (p, l) = truck.momenta();
                let jp = scale(sub(prev.velocity, s.velocity), prev.volume * WATER_DENSITY);
                assert_eq!(s.cargo, prev.cargo);
                assert_eq!(s.volume, prev.volume);
                assert_eq!(d.spray_hits, 1);
                assert!(norm(sub(jp, recoil)) < 1e-11);
                assert!(norm(sub(sub(p, p0), recoil)) < 1e-8);
                assert!(norm(sub(sub(l, l0), cross(sub(h.point, c), recoil))) < 1e-8);
                impulses.push(d.spray_impulse_ns);
            }
        }
        for group in impulses.as_chunks::<3>().0 {
            for j in 1..3 {
                assert!(norm(sub(group[j], group[0])) < 1e-10);
            }
        }
    }

    #[test]
    fn bed_side_cannot_be_tunnelled_through_and_empty_air_is_clear() {
        let mut w = crate::divide::open(Scenario::Rollover, 42);
        let truck = &mut w.truck;
        let dt = 1. / 60.;
        let shell = Shell::new(truck, w.bed.origin, dt);
        for &(y, expected) in &[(0.46, true), (0.72, false)] {
            let start = add(truck.position, [-1.30, y, -1.06]);
            let end = add(truck.position, [-0.48, y, -1.06]);
            let mut s = Spray {
                position: end,
                velocity: scale(sub(end, start), 1. / dt),
                volume: 1e-6,
                diameter: 0.001,
                ..Default::default()
            };
            let mut d = Diagnostics::default();
            let mut batch = Recoil::default();
            shell.impact(w.bed.origin, start, &mut s, dt, &mut batch);
            batch.apply(truck, &mut d);
            assert_eq!(d.spray_hits, u64::from(expected));
            if expected {
                assert!(s.position[0] <= truck.position[0] - 1.);
            } else {
                assert_eq!(s.position, end);
            }
        }
    }

    #[test]
    fn full_mass_and_sediment_return_below_sump_after_sheet_contact() {
        let mut w = crate::divide::open(Scenario::Rollover, 42);
        let p = w.truck.position;
        let s = Spray {
            position: add(p, [0.1, -0.43, 0.12]),
            velocity: [0., 19., 0.],
            volume: 1e-5,
            diameter: 0.002,
            cargo: std::array::from_fn(|i| (i + 1) as f64 * 1e-9),
            ..Default::default()
        };
        assert!(w.bed.debris.splash(w.bed.origin, s));
        let before = w.inventory();
        for _ in 0..90 {
            let b = &mut w.bed;
            b.debris.step(
                &mut b.map,
                1. / 60.,
                b.origin,
                &mut w.truck,
                &mut b.trace,
                None,
            );
        }
        let after = w.inventory();
        assert_eq!(w.diagnostics().spray_hits, 1);
        // The floor stays wet.
        assert!(
            after.spray_m3 > 0. && after.spray_m3 < 0.1 * s.volume,
            "{} m3",
            after.spray_m3
        );
        assert!((before.water_equivalent_m3() - after.water_equivalent_m3()).abs() < 1e-13);
        for i in 0..4 {
            assert!((before.minerals_m3[i] - after.minerals_m3[i]).abs() < 1e-13);
        }
    }

    #[test]
    fn bit_exact_differential_against_reference_across_real_rigid_trajectories() {
        let dt = 1. / 60.;
        let mut w = crate::divide::open(Scenario::ProvingGround, 42);
        // Capture real rigid vehicle states across acceleration, turn, and braking.
        let mut states = Vec::new();
        for tick in 0..220 {
            let ctrl = Controls {
                tyre: TyreKind::OffRoad,
                throttle: if tick < 165 {
                    1.
                } else if tick < 195 {
                    0.4
                } else {
                    0.
                },
                steer: if (165..195).contains(&tick) { 0.2 } else { 0. },
                brake: tick >= 195,
                ..Default::default()
            };
            w.step(dt, ctrl);
            if matches!(tick, 40 | 120 | 168 | 180 | 196 | 215) {
                states.push((
                    tick,
                    w.truck.position,
                    w.truck.orientation,
                    w.truck.velocity,
                    w.truck.angular_velocity,
                    w.bed.origin,
                ));
            }
        }
        // Also add an inverted sky-facing underbody pose with high spin and a zero-spin pose.
        let mut rollover = crate::divide::open(Scenario::Rollover, 42);
        let base_pos = rollover.truck.position;
        let base_org = rollover.bed.origin;
        states.push((
            901,
            base_pos,
            turn([0., 0., 1.], PI),
            [1.4, -0.6, 5.2],
            [3.1, -2.4, 4.8],
            base_org,
        ));
        states.push((
            902,
            base_pos,
            turn([0.3, 0.9, 0.2], 1.1),
            [0., 0., -8.5],
            [0., 0., 0.],
            base_org,
        ));

        let mut total_hits = 0u64;
        let mut total_checked = 0u64;
        for (tag, pos, ori, vel, omg, origin) in states {
            rollover.truck.position = pos;
            rollover.truck.orientation = ori;
            rollover.truck.velocity = vel;
            rollover.truck.angular_velocity = omg;
            let shell = Shell::new(&rollover.truck, origin, dt);
            let body = |p| rotate(ori, p);

            // Probe overlapping panel seams, sliding faces, sky-facing underbody,
            // empty air, sub-tick flights, and >dt flights across signed charts.
            let probes: Vec<([f64; 3], [f64; 3], f64)> = vec![
                ([0.27, 0.79, 0.92], [0., 0., -38.], dt),
                ([0.0, 0.58, 0.82], [0., -6., -14.], dt),
                ([-0.645, 0.017, 0.80], [2., -4., -5.], dt),
                ([0.1, -0.32, 0.12], [0., 12., 0.], dt),
                ([0.1, -0.313, 0.12], [0., -1., 0.], dt),
                ([0.0, 0.56, -2.19], [0., -2., 18.], dt),
                ([-0.99, 0.35, 1.2], [14., 2., -3.], dt * 0.37),
                ([0.5, 0.95, -0.2], [-10., -18., 4.], dt * 1.35),
                ([0.0, 2.5, 0.0], [0., -1., 0.], dt),
                ([-1.30, 0.72, -1.06], [48., 0., 0.], dt),
                ([0.0, 0.30, 0.0], [0., -9.81 * dt, 0.], dt),
            ];
            for (pi, (loc, vloc, flight)) in probes.into_iter().enumerate() {
                for &shift_x in &[0_i128, 1_i128 << 102, -(1_i128 << 105)] {
                    let s_org =
                        Location::at_cell(origin.cell[0] + shift_x, origin.cell[1] - shift_x);
                    let anchor = Location::at_cell(s_org.cell[0] - 19, s_org.cell[1] + 23);
                    let shell_s = Shell::new(&rollover.truck, s_org, dt);
                    let off = s_org.relative_to(anchor);
                    let start = add(pos, body(loc));
                    let v_w = add(vel, body(vloc));
                    let init = Spray {
                        parent_volume_m3: 0.,
                        position: add(add(start, scale(v_w, flight)), off),
                        velocity: v_w,
                        volume: 2.5e-5,
                        diameter: 0.0018,
                        cargo: std::array::from_fn(|k| (k + 1) as f64 * 1e-9),
                        spray_strip: [0.03, -0.01, 0.02],
                        spray_arc: [0.01, 0.04, -0.02],
                        scatter_mps: 0.7,
                        scatter_m: 0.01,
                        spray_interval: [0.1, 0.9],
                        emission_s: 0.004,
                        spray_spread: [0.005, 0.008, 0.003],
                        spray_velocity_spread: [0.4, -0.2, 0.6],
                    };
                    let prev = add(start, off);
                    let mut s_opt = init;
                    let mut s_ref = init;
                    let mut r_opt = Recoil::default();
                    let mut r_ref = Recoil::default();
                    shell_s.first_impact(
                        anchor,
                        prev,
                        &mut s_opt,
                        init.drop_diameter(),
                        flight,
                        &mut r_opt,
                    );
                    reference_impact(
                        &rollover.truck,
                        s_org,
                        anchor,
                        prev,
                        &mut s_ref,
                        flight,
                        &mut r_ref,
                    );
                    let ctx = format!("tag={tag} probe={pi} shift={shift_x}");
                    assert_spray_bits_eq(&s_opt, &s_ref, &ctx);
                    assert_recoil_bits_eq(&r_opt, &r_ref, &ctx);
                    total_hits += r_opt.hits;
                    total_checked += 1;
                }
            }
            // Multi-tick persistent sliding under gravity & drag against moving/spinning hull.
            let start = add(pos, body([0.12, 0.585, 0.805]));
            let mut s_opt = Spray {
                parent_volume_m3: 0.,
                position: start,
                velocity: add(vel, body([0.2, -0.5, -1.5])),
                volume: 1.2e-5,
                diameter: 0.0015,
                cargo: std::array::from_fn(|k| (k + 2) as f64 * 1e-9),
                spray_strip: [0.02, 0.01, -0.01],
                spray_arc: [0.01, 0.02, 0.01],
                scatter_mps: 0.7,
                scatter_m: 0.01,
                spray_interval: [0., 0.],
                emission_s: 0.002,
                spray_spread: [0.004, 0.003, 0.002],
                spray_velocity_spread: [0.2, 0.1, -0.1],
            };
            let mut s_ref = s_opt;
            let mut sum_opt = Recoil::default();
            let mut sum_ref = Recoil::default();
            for step_k in 0..8 {
                let p_opt = s_opt.position;
                let p_ref = s_ref.position;
                s_opt.step(dt);
                s_ref.step(dt);
                let diameter = s_opt.drop_diameter();
                shell.first_impact(origin, p_opt, &mut s_opt, diameter, dt, &mut sum_opt);
                reference_impact(
                    &rollover.truck,
                    origin,
                    origin,
                    p_ref,
                    &mut s_ref,
                    dt,
                    &mut sum_ref,
                );
                let ctx = format!("tag={tag} persistent step={step_k}");
                assert_spray_bits_eq(&s_opt, &s_ref, &ctx);
                assert_recoil_bits_eq(&sum_opt, &sum_ref, &ctx);
            }
            total_hits += sum_opt.hits;
        }
        assert!(
            total_checked > 200 && total_hits > 100,
            "checked={total_checked} hits={total_hits}"
        );
    }

    #[test]
    fn the_slices_leave_out_no_panel_that_a_box_touches() {
        let mut dice = 0x9e37_79b9_7f4a_7c15_u64;
        let mut throw = |low: f64, high: f64| {
            dice ^= dice << 13;
            dice ^= dice >> 7;
            dice ^= dice << 17;
            low + (high - low) * (dice >> 11) as f64 / (1_u64 << 53) as f64
        };
        let (mut named, mut touched) = (0, 0);
        for _ in 0..20_000 {
            let half = 10_f64.powf(throw(-5., 0.5));
            let at = [throw(-1.5, 1.5), throw(-0.8, 2.), throw(-3., 3.)];
            let near = NEAR.around(at.map(|v| v - half), at.map(|v| v + half));
            for (i, [lo, hi]) in HULL_BOXES.iter().enumerate() {
                let touches = (0..3).all(|k| lo[k] <= at[k] + half && at[k] - half <= hi[k]);
                assert!(
                    !touches || near >> i & 1 == 1,
                    "panel {i} at {at:?} within {half} m"
                );
                touched += usize::from(touches);
            }
            named += near.count_ones() as usize;
        }
        assert!(named * 3 < touched * 4, "{named} named for {touched}");
    }
    #[test]
    fn sky_facing_underbody_receives_persistent_weight_and_preserves_optics() {
        let mut w = crate::divide::open(Scenario::Rollover, 42);
        let dt = 1. / 60.;
        // Invert the truck so the underbody (local -Y) faces +Y sky.
        w.truck.orientation = turn([0., 0., 1.], PI);
        w.truck.velocity = [0.; 3];
        w.truck.angular_velocity = [0.; 3];
        let p = w.truck.position;
        let shell = Shell::new(&w.truck, w.bed.origin, dt);
        // Drop falling from the sky (+Y) onto the upturned underfloor (local y = -0.313 -> world y = +0.313).
        let init = Spray {
            parent_volume_m3: 0.,
            position: add(p, [0.15, 0.34, 0.20]),
            velocity: [0.8, -3.5, 0.4],
            volume: 2e-5,
            diameter: 0.002,
            cargo: std::array::from_fn(|k| (k + 1) as f64 * 1e-8),
            spray_strip: [0.04, 0.018, 0.02],
            spray_arc: [0.01, 0.03, 0.02],
            scatter_mps: 0.7,
            scatter_m: 0.01,
            spray_interval: [0.2, 0.8],
            emission_s: 0.003,
            spray_spread: [0.006, 0.009, 0.004],
            spray_velocity_spread: [0.3, -0.5, 0.2],
        };
        let mut s_opt = init;
        let mut s_ref = init;
        let mut r_opt = Recoil::default();
        let mut r_ref = Recoil::default();
        for step_k in 0..12 {
            let prev_o = s_opt.position;
            let prev_r = s_ref.position;
            s_opt.step(dt);
            s_ref.step(dt);
            shell.impact(w.bed.origin, prev_o, &mut s_opt, dt, &mut r_opt);
            reference_impact(
                &w.truck,
                w.bed.origin,
                w.bed.origin,
                prev_r,
                &mut s_ref,
                dt,
                &mut r_ref,
            );
            assert_spray_bits_eq(&s_opt, &s_ref, &format!("sky_underbody step={step_k}"));
            assert_recoil_bits_eq(&r_opt, &r_ref, &format!("sky_underbody step={step_k}"));
        }
        // Must register initial impact plus persistent sliding weight impacts without losing optics.
        assert!(
            r_opt.hits >= 10,
            "expected persistent impacts, got {}",
            r_opt.hits
        );
        assert!(
            r_opt.linear[1] < 0.,
            "downward weight recoil on sky-facing underbody: {:?}",
            r_opt.linear
        );
        assert!(
            s_opt.position[1] >= p[1] + 0.313,
            "drop tunnelled through upturned underbody"
        );
        // Project the axial strip into the same physical tangent plane as
        // the other supports. The half-turn carries a tiny sin(pi) term.
        assert!(norm(sub(s_opt.spray_strip, [0.04, 0., 0.02])) < 1e-15);
        assert_eq!(s_opt.spray_interval, init.spray_interval);
        assert_eq!(s_opt.volume, init.volume);
        assert_eq!(s_opt.cargo, init.cargo);
        // Normal spread component (+Y) suppressed; tangential X/Z spread preserved.
        assert!(s_opt.spray_spread[1].abs() < 1e-12);
        assert!(s_opt.spray_spread[0].abs() > 1e-4 || s_opt.spray_spread[2].abs() > 1e-4);
    }
}
