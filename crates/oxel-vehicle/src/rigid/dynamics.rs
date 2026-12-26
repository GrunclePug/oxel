//! Eliminate the four prismatic joints analytically. In body coordinates
//! each hub shares the X and Z velocities at its mount. The other independent
//! speeds are the four *absolute* speeds down the guides and four axial spins.
//! With empty tyres only a 6×6 block and eight scalars are needed. Mass
//! fixed to particular lugs adds four independent pairs before elimination.
mod distribution;
use super::*;
pub(super) use distribution::Distribution;
use distribution::{Coupled, rotor};

pub(super) const N: usize = 14;
pub(super) type Row = [f64; N];
type Block = [[f64; 6]; 6];
pub(super) const ZERO: Row = [0.; N];

pub(super) fn product(a: &Row, b: &Row) -> f64 {
    a.iter().zip(b).map(|(u, v)| u * v).sum()
}
fn inverse_mass(v: &Vehicle, diagonal: &mut [f64; 8], coupled: &mut Option<[Coupled; 4]>) -> Block {
    let mut m = [[0.; 6]; 6];
    let mut inv = m;
    for i in 0..6 {
        m[i][i] = if i < 3 { SPRUNG_MASS } else { INERTIA[i - 3] };
        inv[i][i] = 1.;
    }
    for (i, wh) in v.wheels.iter().enumerate() {
        let [x, y, z] = wh.local_position(i);
        for a in [[1., 0., 0., 0., z, -y], [0., 0., 1., y, -x, 0.]] {
            for (row, &u) in m.iter_mut().zip(&a) {
                if u == 0. {
                    continue;
                }
                for (entry, &s) in row.iter_mut().zip(&a) {
                    *entry += wh.mass() * u * s;
                }
            }
        }
    }
    for i in 0..4 {
        if let Some(d) = v.distribution(i) {
            let c = coupled.get_or_insert_with(Default::default);
            c[i] = Coupled::build(&v.wheels[i], i, d, &mut m, diagonal);
        }
    }
    // The sprung mass and all three principal inertias are strictly positive.
    for k in 0..6 {
        let recip = 1. / m[k][k];
        for j in 0..6 {
            m[k][j] *= recip;
            inv[k][j] *= recip;
        }
        for i in 0..6 {
            if i == k {
                continue;
            }
            let coeff = m[i][k];
            for j in 0..6 {
                m[i][j] -= coeff * m[k][j];
                inv[i][j] -= coeff * inv[k][j];
            }
        }
    }
    inv
}

pub(super) struct Motion {
    inv: Block,
    diagonal: [f64; 8],
    coupled: Option<[Coupled; 4]>,
    pub q: Row,
    pinned: [Row; 3],
    count: usize,
}

impl Motion {
    pub fn from_body(v: &Vehicle) -> Self {
        let mut q = ZERO;
        let mut diagonal = [0.; 8];
        q[..3].copy_from_slice(&inverse(v.orientation, v.velocity));
        q[3..6].copy_from_slice(&inverse(v.orientation, v.angular_velocity));
        let down = rotate(v.orientation, DOWN);
        for (i, w) in v.wheels.iter().enumerate() {
            diagonal[i] = 1. / w.mass();
            diagonal[i + 4] = 1. / w.inertia();
            q[i + 6] = dot(down, w.velocity);
            q[i + 10] = w.omega;
        }
        let mut coupled = None;
        Self {
            inv: inverse_mass(v, &mut diagonal, &mut coupled),
            coupled,
            diagonal,
            q,
            pinned: [ZERO; 3],
            count: 0,
        }
    }
    /// A wheel in the first slot whose hub answers along the bed and down, and
    /// whose shaft turns, with these inverse masses. Nothing else gives way
    /// but by a trace, which keeps the solution for the sideways force finite.
    pub fn on_carriage(along: f64, down: f64, about: f64) -> Self {
        let mut inv = [[0.; 6]; 6];
        inv[0][0] = along.min(1e-3 * down);
        inv[2][2] = along;
        let mut diagonal = [0.; 8];
        diagonal[0] = down;
        diagonal[4] = about;
        Self {
            inv,
            diagonal,
            coupled: None,
            q: ZERO,
            pinned: [ZERO; 3],
            count: 0,
        }
    }
    /// Re-express the conserved momenta after the frame, axles or guides move.
    pub fn transport(v: &Vehicle, vcm: Vec3, l: Vec3, joints: ([f64; 4], [f64; 4])) -> Self {
        let mut m = Self::from_body(v);
        m.body_momentum(v, [0.; 3], inverse(v.orientation, l), joints.0, joints.1);
        m.translate_velocity(inverse(v.orientation, vcm));
        m
    }
    fn body_momentum(
        &mut self,
        v: &Vehicle,
        mut force: Vec3,
        l: Vec3,
        guide: [f64; 4],
        spin: [f64; 4],
    ) {
        let mut torque = add(l, cross(v.local_com(), force));
        let mut rhs = ZERO;
        for (i, w) in v.wheels.iter().enumerate() {
            rhs[i + 6] = w.mass() * guide[i];
            rhs[i + 10] = w.inertia() * spin[i];
            let axial = scale(DOWN, rhs[i + 6]);
            force = sub(force, axial);
            torque = sub(
                torque,
                add(
                    cross(w.local_position(i), axial),
                    scale(w.local_axle(), rhs[i + 10]),
                ),
            );
        }
        rhs[..3].copy_from_slice(&force);
        rhs[3..6].copy_from_slice(&torque);
        self.q = self.response(&rhs);
        if self.coupled.is_none() {
            self.q[6..10].copy_from_slice(&guide);
            self.q[10..14].copy_from_slice(&spin);
        }
    }
    fn translate_velocity(&mut self, velocity: Vec3) {
        for (speed, x) in self.q.iter_mut().zip(velocity) {
            *speed += x;
        }
        for a in &mut self.q[6..10] {
            *a -= velocity[1];
        }
    }

    /// Enforce already-closed travel limits by internal impulses, including
    /// impulses introduced by centrifugal loading during a free drift.
    pub(super) fn stop_limits(&mut self, v: &Vehicle, travel: [f64; 4]) {
        self.closed_joints(v, travel, [0.; 4]);
    }
    fn closed_joints(&mut self, v: &Vehicle, travel: [f64; 4], brake_limits: [f64; 4]) {
        let mut rows = [ZERO; 8];
        let mut n = 0;
        for (i, w) in v.wheels.iter().enumerate() {
            if travel[i] <= MIN_TRAVEL || travel[i] >= MAX_TRAVEL {
                let sign = if travel[i] <= MIN_TRAVEL { 1. } else { -1. };
                rows[n] = travel_row(i, w).map(|x| x * sign);
                n += 1;
            }
        }
        let unilateral = n;
        let mut limits = [0.; 4];
        for (i, w) in v.wheels.iter().enumerate() {
            if brake_limits[i] > 0. {
                limits[n - unilateral] = brake_limits[i];
                rows[n] = spin_row(i, w);
                n += 1;
            }
        }
        if n == 0 {
            return;
        }
        let mut stops = rows.map(|r| Constraint::new(self, r));
        for _ in 0..16 {
            let mut error = 0_f64;
            for (k, s) in stops[..n].iter_mut().enumerate() {
                let old = s.impulse;
                let limit = if k < unilateral {
                    f64::INFINITY
                } else {
                    limits[k - unilateral]
                };
                s.project(
                    self,
                    0.,
                    0.,
                    if k < unilateral { 0. } else { -limit },
                    limit,
                );
                error = error.max((old - s.impulse).abs());
            }
            if error <= 1e-11 {
                break;
            }
        }
    }
    pub fn response(&self, row: &Row) -> Row {
        let mut out = ZERO;
        let mut rhs = [0.; 6];
        rhs.copy_from_slice(&row[..6]);
        if let Some(c) = &self.coupled {
            for (i, w) in c.iter().enumerate() {
                for (k, b) in rhs.iter_mut().enumerate() {
                    *b -= w.k[0][k] * row[6 + i] + w.k[1][k] * row[10 + i];
                }
            }
        }
        for (a, y) in self.inv.iter().zip(&mut out[..6]) {
            *y = a.iter().zip(rhs).map(|(u, v)| u * v).sum();
        }
        for i in 6..N {
            out[i] = row[i] * self.diagonal[i - 6];
        }
        if let Some(c) = &self.coupled {
            for (i, w) in c.iter().enumerate() {
                let project =
                    |a: &[f64; 6]| a.iter().zip(&out[..6]).map(|(x, v)| x * v).sum::<f64>();
                let [a, b] = w.k.each_ref().map(project);
                out[6 + i] += w.cross_inv * row[10 + i] - a;
                out[10 + i] += w.cross_inv * row[6 + i] - b;
            }
        }
        for u in &self.pinned[..self.count] {
            let j = product(u, row);
            for (value, x) in out.iter_mut().zip(u) {
                *value -= x * j;
            }
        }
        out
    }
    /// Eliminate a bilateral shaft constraint exactly. Project incoming
    /// velocities once. All subsequent forces act through the projected
    /// inverse mass P - (P r)(P r)^T / (r^T P r), including tyre impulses.
    pub fn connect(&mut self, row: Row) {
        let d = self.response(&row);
        let k = product(&row, &d);
        debug_assert!(k > 0.);
        self.kick(&d, -product(&row, &self.q) / k);
        self.pinned[self.count] = d.map(|x| x / k.sqrt());
        self.count += 1;
    }
    pub fn kick(&mut self, response: &Row, impulse: f64) {
        for (v, d) in self.q.iter_mut().zip(response) {
            *v += *d * impulse;
        }
    }
    pub fn impulse(&mut self, row: &Row) {
        let change = self.response(row);
        self.kick(&change, 1.);
    }
    pub fn gravity(&mut self, v: &Vehicle, h: f64) {
        self.translate_velocity(inverse(v.orientation, scale(DOWN, GRAVITY * h)));
    }
    pub fn store(&self, v: &mut Vehicle) {
        let q = &self.q;
        v.velocity = rotate(v.orientation, [q[0], q[1], q[2]]);
        v.angular_velocity = rotate(v.orientation, [q[3], q[4], q[5]]);
        for (i, w) in v.wheels.iter_mut().enumerate() {
            w.travel_rate = product(&travel_row(i, w), q);
            w.omega = q[i + 10];
        }
        v.sync_wheels();
    }
}

pub(super) fn body_row(f: Vec3, m: Vec3) -> Row {
    let mut a = ZERO;
    a[..3].copy_from_slice(&f);
    a[3..6].copy_from_slice(&m);
    a
}
/// A unit force and a free moment about a hub, both in local axes.
pub(super) fn hub_row(i: usize, w: &Wheel, f: Vec3, m: Vec3) -> Row {
    let axis = w.local_axle();
    let axial = dot(f, DOWN);
    let spin = dot(m, axis);
    let plane = sub(f, scale(DOWN, axial));
    let mut row = body_row(
        plane,
        add(cross(w.local_position(i), plane), sub(m, scale(axis, spin))),
    );
    row[i + 6] = axial;
    row[i + 10] = spin;
    row
}
pub(super) fn travel_row(i: usize, w: &Wheel) -> Row {
    // Relative guide speed. Opposite reaction acts on the sprung mount.
    let mut a = body_row(Y, cross(w.local_position(i), Y));
    a[6 + i] = 1.;
    a
}
pub(super) fn spin_row(i: usize, w: &Wheel) -> Row {
    let mut a = body_row([0.; 3], scale(w.local_axle(), -1.));
    a[i + 10] = 1.;
    a
}
pub(super) fn difference(a: Row, b: Row) -> Row {
    std::array::from_fn(|i| a[i] - b[i])
}

pub(super) struct Constraint {
    pub row: Row,
    pub delta: Row,
    pub k: f64,
    pub impulse: f64,
}
impl Constraint {
    pub fn new(m: &Motion, row: Row) -> Self {
        let delta = m.response(&row);
        Self {
            row,
            delta,
            k: product(&row, &delta),
            impulse: 0.,
        }
    }
    pub fn speed(&self, m: &Motion) -> f64 {
        product(&self.row, &m.q)
    }
    pub fn set(&mut self, m: &mut Motion, j: f64) {
        m.kick(&self.delta, j - self.impulse);
        self.impulse = j;
    }
    pub fn project(&mut self, m: &mut Motion, target: f64, softness: f64, lo: f64, hi: f64) {
        let dj = (target - self.speed(m) - softness * self.impulse) / (self.k + softness);
        self.set(m, (self.impulse + dj).clamp(lo, hi));
    }
}

impl Vehicle {
    pub fn mass(&self) -> f64 {
        SPRUNG_MASS + self.wheels.iter().map(Wheel::mass).sum::<f64>()
    }
    fn local_com(&self) -> Vec3 {
        let mut offset = [0.; 3];
        for (i, w) in self.wheels.iter().enumerate() {
            offset = add(offset, scale(w.local_position(i), w.mass()));
            if let Some(d) = self.distribution(i) {
                offset = add(offset, d.first);
            }
        }
        scale(offset, 1. / self.mass())
    }
    pub(super) fn com_offset(&self) -> Vec3 {
        rotate(self.orientation, self.local_com())
    }
    pub fn center_of_mass(&self) -> Vec3 {
        add(self.position, self.com_offset())
    }
    /// Total linear momentum and angular momentum about the moving system COM.
    pub fn momenta(&self) -> (Vec3, Vec3) {
        let mut p = scale(self.velocity, SPRUNG_MASS);
        let local = inverse(self.orientation, self.angular_velocity);
        let mut l = rotate(
            self.orientation,
            std::array::from_fn(|i| INERTIA[i] * local[i]),
        );
        for (i, w) in self.wheels.iter().enumerate() {
            let mut j = scale(w.velocity, w.mass());
            let axle = rotate(self.orientation, w.local_axle());
            let mut spin = scale(axle, w.inertia() * w.omega);
            if let Some(t) = self.treads[i].as_deref().filter(|_| w.coating_kg > 0.) {
                let d = t.distribution.world(w);
                let rate = rotor(axle, self.angular_velocity, w.omega);
                j = add(j, cross(rate, d.first));
                spin = add(
                    scale(axle, SPIN_INERTIA * w.omega),
                    add(d.moment(rate), cross(d.first, w.velocity)),
                );
            }
            p = add(p, j);
            l = add(
                l,
                add(
                    cross(rotate(self.orientation, w.local_position(i)), j),
                    spin,
                ),
            );
        }
        (p, sub(l, cross(self.com_offset(), p)))
    }
    pub fn apply_impulse_at_point(&mut self, j: Vec3, point: Vec3) {
        self.apply_wrench(j, cross(sub(point, self.position), j));
    }

    /// Simultaneous impulses on the sprung body. Both vectors use world axes.
    /// Sum linear impulses in N s and their moments about `self.position`
    /// plus any free angular impulse in N m s before projecting travel limits.
    /// The carriage of a soil bin gives way to no push.
    pub fn apply_wrench(&mut self, j: Vec3, couple: Vec3) {
        if self.carriage.is_some() {
            return;
        }
        self.sync_wheels();
        let mut m = Motion::from_body(self);
        m.impulse(&body_row(
            inverse(self.orientation, j),
            inverse(self.orientation, couple),
        ));
        m.stop_limits(self, self.wheels.map(|w| w.travel));
        m.store(self);
    }
    /// Velocity in m/s and angular velocity in rad/s that the sprung body gains
    /// from each unit of `apply_wrench`, one row per gain. Axles and wheels
    /// answer with it, travel limits do not.
    pub fn mobility(&self) -> [[f64; 6]; 6] {
        let m = Motion::from_body(self);
        let columns: [[f64; 6]; 6] = std::array::from_fn(|k| {
            let axis = |first| std::array::from_fn(|i| if first + i == k { 1. } else { 0. });
            let [j, couple] = [axis(0), axis(3)].map(|v| inverse(self.orientation, v));
            let q = m.response(&body_row(j, couple));
            let [v, w] =
                [[q[0], q[1], q[2]], [q[3], q[4], q[5]]].map(|gain| rotate(self.orientation, gain));
            [v[0], v[1], v[2], w[0], w[1], w[2]]
        });
        std::array::from_fn(|i| columns.map(|c| c[i]))
    }
    /// Apply an impulsive wrench to one unsprung hub. Both vectors use
    /// world axes. The angular impulse in N m s is about the wheel centre,
    /// including the lever arm of the linear impulse in N s. Resolve the
    /// guide and rotor before applying any active travel limits.
    pub fn apply_wheel_wrench(&mut self, wheel: usize, j: Vec3, couple: Vec3) {
        if self.carriage.is_some() {
            return;
        }
        self.sync_wheels();
        let mut m = Motion::from_body(self);
        m.impulse(&hub_row(
            wheel,
            &self.wheels[wheel],
            inverse(self.orientation, j),
            inverse(self.orientation, couple),
        ));
        m.stop_limits(self, self.wheels.map(|w| w.travel));
        m.store(self);
    }
    /// Midpoint Euler equations in the centre-of-mass frame. The guide's
    /// conjugate momentum per unit mass is a = down · (v_hub - v_cm).
    /// Its derivative includes the turning of 'down', not just the axial
    /// spring force. Integrate it with body angular momentum and travel so
    /// a tensile droop stop can remain loaded throughout a tumble.
    pub(super) fn drift(&mut self, h: f64, brake: &mut [f64; 4], free_guides: [bool; 4]) {
        self.drift_interval(h, 0, brake, free_guides);
    }

    fn drift_interval(
        &mut self,
        h: f64,
        depth: usize,
        brake: &mut [f64; 4],
        free_guides: [bool; 4],
    ) {
        let (p, l) = self.momenta();
        let com = self.com_offset();
        let vcm = scale(p, 1. / self.mass());
        let r0 = self.orientation;
        let l0 = inverse(r0, l);
        let (a0, b0) = self.joint_speeds(vcm);
        let phase0 = self.wheels.map(|w| w.spin);
        let mut phase = phase0;
        let mut bm = b0;
        let mut canonical = b0;
        let s0 = self.wheels.map(|w| w.travel);
        let d = h * 0.5;
        let mut lm = l0;
        let mut sm = s0;
        let mut am = a0;
        let mut constrained = a0;
        let mut omega = inverse(r0, self.angular_velocity);

        // Only a previously held brake can transmit a static reaction
        // during this drift. Two half drifts and the central impulse share
        // a single torque integral per rotor, including recursively split events.
        let allowance: [f64; 4] = std::array::from_fn(|i| {
            let w = &self.wheels[i];
            if (w.omega - dot(omega, w.local_axle())).abs() < 1e-9 {
                brake[i].min(h * super::step::BRAKE_TORQUE)
            } else {
                0.
            }
        });
        let mut residual = f64::INFINITY;
        for _ in 0..16 {
            for (i, w) in self.wheels.iter_mut().enumerate() {
                w.travel = sm[i];
                w.spin = phase[i];
            }
            let mut mid = Motion::from_body(self);
            mid.body_momentum(self, [0.; 3], lm, am, bm);
            // Classify the inequalities at the start of the interval.
            // Switching at a trial midpoint makes the active set alternate
            // between a full advance and zero progress on successive passes.
            mid.closed_joints(self, s0, allowance.map(|x| 0.5 * x));
            let q = &mid.q;
            let old = omega;
            omega = [q[3], q[4], q[5]];
            let lm_next = add(l0, scale(cross(lm, omega), d));
            residual = norm(sub(old, omega)).max(norm(sub(lm_next, lm)) / INERTIA[2]);
            lm = lm_next;
            for (i, w) in self.wheels.iter().enumerate() {
                let rate = product(&travel_row(i, w), q);
                let r = mid.rates(i, w, omega);
                let force = if free_guides[i] {
                    super::step::spring_force(w.travel) - super::step::DAMPING * rate
                } else {
                    0.
                };
                let a = a0[i] + d * (r.guide_accel + force / w.mass());
                let b = b0[i] + d * r.spin_accel;
                let phi = phase0[i] + d * (q[10 + i] - dot(omega, w.local_axle()));
                if mid.coupled.is_some() {
                    residual = residual.max((b - bm[i]).abs()).max((phi - phase[i]).abs());
                }
                bm[i] = b;
                phase[i] = phi;
                let travel = s0[i] + d * rate;
                residual = residual.max((a - am[i]).abs()).max((travel - sm[i]).abs());
                sm[i] = travel;
                am[i] = a;
                constrained[i] = r.guide_speed;
                canonical[i] = r.spin_speed;
            }
            if residual < 1e-12 {
                break;
            }
        }
        let mut next = [0.; 4];
        let mut crossing = false;
        for (i, s) in next.iter_mut().enumerate() {
            *s = 2. * sm[i] - s0[i];
            crossing |= *s < MIN_TRAVEL - 1e-12 || *s > MAX_TRAVEL + 1e-12;
        }
        // Bracket a newly reached stop to 8.2 µs at 240 Hz. No repeated
        // ground calls, impulses or simulation-time changes on refinement.
        if (crossing && depth < 8) || (residual > 1e-9 && depth < 10) {
            for (i, w) in self.wheels.iter_mut().enumerate() {
                w.travel = s0[i];
                w.spin = phase0[i];
            }
            self.drift_interval(d, depth + 1, brake, free_guides);
            self.drift_interval(d, depth + 1, brake, free_guides);
            return;
        }
        // The Cayley update transports conserved world L to exactly the
        // endpoint given by the implicit midpoint Euler equation.
        let [x, y, z] = scale(omega, d);
        self.orientation = normalized(compose(r0, normalized([x, y, z, 1.])));
        for (i, w) in self.wheels.iter_mut().enumerate() {
            w.spin = 2. * phase[i] - phase0[i];
            w.travel = next[i].clamp(MIN_TRAVEL, MAX_TRAVEL);
        }
        self.position = add(
            self.position,
            add(scale(vcm, h), sub(com, self.com_offset())),
        );
        let mut m = Motion::from_body(self);
        let guide = std::array::from_fn(|i| 2. * constrained[i] - a0[i]);
        let spin = std::array::from_fn(|i| 2. * canonical[i] - b0[i]);
        m.body_momentum(self, [0.; 3], inverse(self.orientation, l), guide, spin);
        m.translate_velocity(inverse(self.orientation, vcm));
        let remaining = std::array::from_fn(|i| {
            let used = 2. * (canonical[i] - bm[i]).abs() * self.wheels[i].inertia();
            brake[i] = (brake[i] - used).max(0.);
            (allowance[i] - used).max(0.)
        });
        let before = m.q;
        m.closed_joints(self, self.wheels.map(|w| w.travel), remaining);
        for (i, w) in self.wheels.iter().enumerate() {
            brake[i] = (brake[i] - (m.q[10 + i] - before[10 + i]).abs() * w.inertia()).max(0.);
        }
        m.store(self);
    }
}
