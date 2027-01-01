//! Eliminate the prismatic joints of the wheels analytically. In body coordinates
//! each hub shares the velocity at its mount but for the part along its guide. The
//! other independent speeds are the *absolute* speeds down the guides and the axial
//! spins. With empty tyres only a 6×6 block and two scalars for each wheel are needed.
//! Mass fixed to particular lugs adds an independent pair for each wheel before
//! elimination.
mod distribution;
use super::sizes::*;
use super::*;
use distribution::{Coupled, rotor};
use std::array::from_fn;

type Block = [[f64; 6]; 6];

/// Two directions across a guide, square to each other.
fn across(way: Vec3) -> [Vec3; 2] {
    let near = if way[0].abs() < 0.8 { X } else { Z };
    let one = unit_or(sub(near, scale(way, dot(near, way))), Z);
    [one, cross(one, way)]
}
fn inverse_mass<const W: usize>(
    v: &Vehicle,
    diagonal: &mut [[f64; W]; 2],
    coupled: &mut Option<[Coupled; W]>,
) -> Block {
    let mut m = [[0.; 6]; 6];
    let mut inv = m;
    let body = &v.build.body;
    let load = v.body_load();
    for i in 0..6 {
        m[i][i] = if i < 3 {
            body.mass + load.kg
        } else {
            body.inertia[i - 3]
        };
        inv[i][i] = 1.;
    }
    if v.stance.is_some() || load.kg > 0. {
        let [hx, hy, hz] = load.first;
        // Upper-right -[h]_x and lower-left +[h]_x couple body translation and spin.
        let skew = [[0., hz, -hy], [-hz, 0., hx], [hy, -hx, 0.]];
        let extra = load.inertia();
        for i in 0..3 {
            for j in 0..3 {
                m[i][3 + j] += skew[i][j];
                m[3 + i][j] -= skew[i][j];
                m[3 + i][3 + j] += extra[i][j];
            }
        }
    }
    for wh in &v.wheels {
        let at = wh.local_position();
        for u in across(wh.mount.way) {
            let turns = cross(at, u);
            let a = [u[0], u[1], u[2], turns[0], turns[1], turns[2]];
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
    for i in 0..W {
        if let Some(d) = v.distribution(i) {
            let c = coupled.get_or_insert_with(|| [Coupled::default(); W]);
            c[i] = Coupled::build::<W>(&v.wheels[i], i, d, &mut m, diagonal);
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

pub(super) struct Motion<const W: usize> {
    inv: Block,
    /// Inverse of the mass and of the spin inertia of each wheel.
    diagonal: [[f64; W]; 2],
    coupled: Option<[Coupled; W]>,
    pub q: Row<W>,
    pinned: [Row<W>; W],
    count: usize,
}

impl<const W: usize> Motion<W> {
    pub fn from_body(v: &Vehicle) -> Self {
        let mut q = Row::ZERO;
        let mut diagonal = [[0.; W]; 2];
        q.body[..3].copy_from_slice(&inverse(v.orientation, v.velocity));
        q.body[3..].copy_from_slice(&inverse(v.orientation, v.angular_velocity));
        for (i, w) in v.wheels.iter().enumerate() {
            diagonal[0][i] = 1. / w.mass();
            diagonal[1][i] = 1. / w.inertia();
            q.guide[i] = dot(rotate(v.orientation, w.mount.way), w.velocity);
            q.spin[i] = w.omega;
        }
        let mut coupled = None;
        Self {
            inv: inverse_mass(v, &mut diagonal, &mut coupled),
            coupled,
            diagonal,
            q,
            pinned: [Row::ZERO; W],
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
        let mut diagonal = [[0.; W]; 2];
        diagonal[0][0] = down;
        diagonal[1][0] = about;
        Self {
            inv,
            diagonal,
            coupled: None,
            q: Row::ZERO,
            pinned: [Row::ZERO; W],
            count: 0,
        }
    }
    /// Re-express the conserved momenta after the frame, axles or guides move.
    pub fn transport(v: &Vehicle, vcm: Vec3, l: Vec3, joints: [[f64; W]; 2]) -> Self {
        let mut m = Self::from_body(v);
        m.body_momentum(v, [0.; 3], inverse(v.orientation, l), joints);
        m.translate_velocity(v, inverse(v.orientation, vcm));
        m
    }
    fn body_momentum(
        &mut self,
        v: &Vehicle,
        mut force: Vec3,
        l: Vec3,
        [guide, spin]: [[f64; W]; 2],
    ) {
        let mut torque = add(l, cross(v.local_com(), force));
        if let Some(s) = v.stance.as_deref() {
            force = sub(force, s.body.linear);
            torque = sub(torque, s.body.angular);
        }
        let mut rhs = Row::ZERO;
        for (i, w) in v.wheels.iter().enumerate() {
            rhs.guide[i] = w.mass() * guide[i];
            rhs.spin[i] = w.inertia() * spin[i];
            let axial = scale(w.mount.way, rhs.guide[i]);
            force = sub(force, axial);
            torque = sub(
                torque,
                add(
                    cross(w.local_position(), axial),
                    scale(w.local_axle(), rhs.spin[i]),
                ),
            );
        }
        rhs.body[..3].copy_from_slice(&force);
        rhs.body[3..].copy_from_slice(&torque);
        // Subtract the prescribed part of the hub's momentum in
        // exactly the coordinates in which a wrench acts on it.
        // Eccentric mud also projects onto the spin and guide rows.
        if let Some([hub, turn]) = v.fork_motion(0) {
            let w = &v.wheels[0];
            let mut p = scale(hub, w.mass());
            let mut l = scale(turn, 0.5 * w.mount.inertia);
            if let Some(d) = v.distribution(0) {
                p = add(p, cross(turn, d.first));
                l = add(l, add(d.moment(turn), cross(d.first, hub)));
            }
            rhs.take(-1., &hub_row(0, w, p, l));
        }
        self.q = self.response(&rhs);
        if self.coupled.is_none() {
            (self.q.guide, self.q.spin) = (guide, spin);
        }
    }
    fn translate_velocity(&mut self, v: &Vehicle, velocity: Vec3) {
        for (speed, x) in self.q.body.iter_mut().zip(velocity) {
            *speed += x;
        }
        for (a, w) in self.q.guide.iter_mut().zip(&v.wheels) {
            *a += dot(w.mount.way, velocity);
        }
    }

    /// Enforce already-closed travel limits by internal impulses, including
    /// impulses introduced by centrifugal loading during a free drift.
    pub(super) fn stop_limits(&mut self, v: &Vehicle, travel: [f64; W]) {
        self.closed_joints(v, travel, [0.; W]);
    }
    fn closed_joints(&mut self, v: &Vehicle, travel: [f64; W], brake_limits: [f64; W]) {
        // At which end of its way each wheel is.
        let ends: [f64; W] = from_fn(|i| {
            let way = &v.wheels[i].mount.spring;
            if travel[i] <= way.shortest {
                1.
            } else if travel[i] >= way.longest {
                -1.
            } else {
                0.
            }
        });
        if ends.iter().all(|e| *e == 0.) && brake_limits.iter().all(|b| *b <= 0.) {
            return;
        }
        let mut stops: [_; W] = from_fn(|i| {
            let row = || travel_row(i, &v.wheels[i]).map(|x| x * ends[i]);
            (ends[i] != 0.).then(|| Constraint::new(self, row()))
        });
        let mut brakes: [_; W] = from_fn(|i| {
            (brake_limits[i] > 0.).then(|| Constraint::new(self, spin_row(i, &v.wheels[i])))
        });
        for _ in 0..16 {
            let mut error = 0_f64;
            for s in stops.iter_mut().flatten() {
                let old = s.impulse;
                s.project(self, 0., 0., 0., f64::INFINITY);
                error = error.max((old - s.impulse).abs());
            }
            for (s, limit) in brakes.iter_mut().zip(brake_limits) {
                let Some(s) = s else { continue };
                let old = s.impulse;
                s.project(self, 0., 0., -limit, limit);
                error = error.max((old - s.impulse).abs());
            }
            if error <= 1e-11 {
                break;
            }
        }
    }
    pub fn response(&self, row: &Row<W>) -> Row<W> {
        let mut out = Row::ZERO;
        let mut rhs = row.body;
        if let Some(c) = &self.coupled {
            for (i, w) in c.iter().enumerate() {
                for (k, b) in rhs.iter_mut().enumerate() {
                    *b -= w.k[0][k] * row.guide[i] + w.k[1][k] * row.spin[i];
                }
            }
        }
        for (a, y) in self.inv.iter().zip(&mut out.body) {
            *y = a.iter().zip(rhs).map(|(u, v)| u * v).sum();
        }
        for i in 0..W {
            out.guide[i] = row.guide[i] * self.diagonal[0][i];
            out.spin[i] = row.spin[i] * self.diagonal[1][i];
        }
        if let Some(c) = &self.coupled {
            for (i, w) in c.iter().enumerate() {
                let project =
                    |a: &[f64; 6]| a.iter().zip(&out.body).map(|(x, v)| x * v).sum::<f64>();
                let [a, b] = w.k.each_ref().map(project);
                out.guide[i] += w.cross_inv * row.spin[i] - a;
                out.spin[i] += w.cross_inv * row.guide[i] - b;
            }
        }
        for u in &self.pinned[..self.count] {
            out.take(-product(u, row), u);
        }
        out
    }
    /// Eliminate a bilateral shaft constraint exactly. Project incoming
    /// velocities once. All subsequent forces act through the projected
    /// inverse mass P - (P r)(P r)^T / (r^T P r), including tyre impulses.
    pub fn connect(&mut self, row: Row<W>) {
        let d = self.response(&row);
        let k = product(&row, &d);
        debug_assert!(k > 0.);
        self.kick(&d, -product(&row, &self.q) / k);
        self.pinned[self.count] = d.map(|x| x / k.sqrt());
        self.count += 1;
    }
    pub fn kick(&mut self, response: &Row<W>, impulse: f64) {
        self.q.take(impulse, response);
    }
    pub fn impulse(&mut self, row: &Row<W>) {
        let change = self.response(row);
        self.kick(&change, 1.);
    }
    pub fn gravity(&mut self, v: &Vehicle, h: f64) {
        self.translate_velocity(v, inverse(v.orientation, scale(DOWN, v.gravity * h)));
    }
    pub fn store(&self, v: &mut Vehicle) {
        let q = &self.q;
        let [x, y, z, a, b, c] = q.body;
        v.velocity = rotate(v.orientation, [x, y, z]);
        v.angular_velocity = rotate(v.orientation, [a, b, c]);
        for (i, w) in v.wheels.iter_mut().enumerate() {
            w.travel_rate = product(&travel_row(i, w), q);
            w.omega = q.spin[i];
        }
        v.sync_wheels();
    }
}

pub(super) fn body_row<const W: usize>(f: Vec3, m: Vec3) -> Row<W> {
    Row {
        body: [f[0], f[1], f[2], m[0], m[1], m[2]],
        ..Row::ZERO
    }
}
/// A unit force and a free moment about a hub, both in local axes.
pub(super) fn hub_row<const W: usize>(i: usize, w: &Wheel, f: Vec3, m: Vec3) -> Row<W> {
    let (axis, way) = (w.local_axle(), w.mount.way);
    let axial = dot(f, way);
    let spin = dot(m, axis);
    let plane = sub(f, scale(way, axial));
    let mut row = body_row(
        plane,
        add(cross(w.local_position(), plane), sub(m, scale(axis, spin))),
    );
    row.guide[i] = axial;
    row.spin[i] = spin;
    row
}
pub(super) fn travel_row<const W: usize>(i: usize, w: &Wheel) -> Row<W> {
    // Relative guide speed. Opposite reaction acts on the sprung mount.
    let up = scale(w.mount.way, -1.);
    let mut a = body_row(up, cross(w.local_position(), up));
    a.guide[i] = 1.;
    a
}
pub(super) fn spin_row<const W: usize>(i: usize, w: &Wheel) -> Row<W> {
    let mut a = body_row([0.; 3], scale(w.local_axle(), -1.));
    a.spin[i] = 1.;
    a
}

pub(super) struct Constraint<const W: usize> {
    pub row: Row<W>,
    pub delta: Row<W>,
    pub k: f64,
    pub impulse: f64,
    /// Speed prescribed by the steering, independent of the impulse.
    pub prescribed: f64,
}
impl<const W: usize> Constraint<W> {
    pub fn new(m: &Motion<W>, row: Row<W>) -> Self {
        let delta = m.response(&row);
        Self {
            row,
            delta,
            k: product(&row, &delta),
            impulse: 0.,
            prescribed: 0.,
        }
    }
    pub fn at(&self, q: &Row<W>) -> f64 {
        product(&self.row, q) + self.prescribed
    }
    pub fn speed(&self, m: &Motion<W>) -> f64 {
        self.at(&m.q)
    }
    pub fn set(&mut self, m: &mut Motion<W>, j: f64) {
        m.kick(&self.delta, j - self.impulse);
        self.impulse = j;
    }
    pub fn project(&mut self, m: &mut Motion<W>, target: f64, softness: f64, lo: f64, hi: f64) {
        let dj = (target - self.speed(m) - softness * self.impulse) / (self.k + softness);
        self.set(m, (self.impulse + dj).clamp(lo, hi));
    }
}

impl Vehicle {
    pub fn mass(&self) -> f64 {
        self.build.body.mass
            + self.body_load().kg
            + self.wheels.iter().map(Wheel::mass).sum::<f64>()
    }
    pub(super) fn local_com(&self) -> Vec3 {
        let mut offset = self.body_load().first;
        for (i, w) in self.wheels.iter().enumerate() {
            offset = add(offset, scale(w.local_position(), w.mass()));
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
        let v_local = inverse(self.orientation, self.velocity);
        let local = inverse(self.orientation, self.angular_velocity);
        let load = self.body_load();
        let mut p_body = scale(v_local, self.build.body.mass + load.kg);
        let mut l_body: Vec3 = from_fn(|i| self.build.body.inertia[i] * local[i]);
        if self.stance.is_some() || load.kg > 0. {
            p_body = add(p_body, cross(local, load.first));
            l_body = add(l_body, add(load.moment(local), cross(load.first, v_local)));
        }
        if let Some(s) = self.stance.as_deref() {
            p_body = add(p_body, s.body.linear);
            l_body = add(l_body, s.body.angular);
            // The front hub velocity already includes steering. Only
            // the ring's diametral angular momentum remains to add.
            if let Some([_, turn]) = self.fork_motion(0) {
                l_body = add(l_body, scale(turn, 0.5 * self.wheels[0].mount.inertia));
            }
        }
        let mut p = rotate(self.orientation, p_body);
        let mut l = rotate(self.orientation, l_body);
        for (i, w) in self.wheels.iter().enumerate() {
            let mut j = scale(w.velocity, w.mass());
            let axle = rotate(self.orientation, w.local_axle());
            let mut spin = scale(axle, w.inertia() * w.omega);
            if let Some(local_d) = self.wheel_distribution(i) {
                let d = local_d.world(w);
                let mut rate = rotor(axle, self.angular_velocity, w.omega);
                if let Some([_, turn]) = self.fork_motion(i) {
                    rate = add(rate, rotate(self.orientation, turn));
                }
                j = add(j, cross(rate, d.first));
                spin = add(
                    scale(axle, w.mount.inertia * w.omega),
                    add(d.moment(rate), cross(d.first, w.velocity)),
                );
            }
            p = add(p, j);
            l = add(
                l,
                add(cross(rotate(self.orientation, w.local_position()), j), spin),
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
        let [j, couple] = [j, couple].map(|v| inverse(self.orientation, v));
        sized!(self, W => self.push(&body_row::<W>(j, couple)));
    }
    /// Give it an impulse along a row, and let the ends of its springs answer.
    fn push<const W: usize>(&mut self, row: &Row<W>) {
        let mut m = Motion::from_body(self);
        m.impulse(row);
        m.stop_limits(self, self.travels());
        m.store(self);
    }
    /// What the springs push the wheels down with now, N.
    pub(super) fn pushes<const W: usize>(&self) -> [f64; W] {
        let mut all = from_fn(|i| self.wheels[i].mount.spring.force(self.wheels[i].travel));
        for bar in &self.build.bars {
            let [a, b] = bar.wheels;
            let twist = bar.rate * (self.wheels[a].travel - self.wheels[b].travel);
            all[a] -= twist;
            all[b] += twist;
        }
        all
    }
    pub(super) fn travels<const W: usize>(&self) -> [f64; W] {
        from_fn(|i| self.wheels[i].travel)
    }
    /// Velocity in m/s and angular velocity in rad/s that the sprung body gains
    /// from each unit of `apply_wrench`, one row per gain. Axles and wheels
    /// answer with it, travel limits do not.
    pub fn mobility(&self) -> [[f64; 6]; 6] {
        sized!(self, W => self.gains::<W>())
    }
    fn gains<const W: usize>(&self) -> [[f64; 6]; 6] {
        let m = Motion::<W>::from_body(self);
        let columns: [[f64; 6]; 6] = from_fn(|k| {
            let axis = |first| from_fn(|i| if first + i == k { 1. } else { 0. });
            let [j, couple] = [axis(0), axis(3)].map(|v| inverse(self.orientation, v));
            let [x, y, z, a, b, c] = m.response(&body_row(j, couple)).body;
            let [v, w] = [[x, y, z], [a, b, c]].map(|gain| rotate(self.orientation, gain));
            [v[0], v[1], v[2], w[0], w[1], w[2]]
        });
        from_fn(|i| columns.map(|c| c[i]))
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
        let [j, couple] = [j, couple].map(|v| inverse(self.orientation, v));
        sized!(self, W => {
            let row = hub_row::<W>(wheel, &self.wheels[wheel], j, couple);
            self.push(&row)
        });
    }
    /// Midpoint Euler equations in the centre-of-mass frame. The guide's
    /// conjugate momentum per unit mass is a = down · (v_hub - v_cm).
    /// Its derivative includes the turning of 'down', not just the axial
    /// spring force. Integrate it with body angular momentum and travel so
    /// a tensile droop stop can remain loaded throughout a tumble.
    pub(super) fn drift<const W: usize>(
        &mut self,
        h: f64,
        brake: &mut [f64; W],
        free_guides: [bool; W],
    ) {
        self.drift_interval(h, 0, brake, free_guides);
    }

    fn drift_interval<const W: usize>(
        &mut self,
        h: f64,
        depth: usize,
        brake: &mut [f64; W],
        free_guides: [bool; W],
    ) {
        let (p, l) = self.momenta();
        let com = self.com_offset();
        let vcm = scale(p, 1. / self.mass());
        let r0 = self.orientation;
        let l0 = inverse(r0, l);
        let [a0, b0] = self.joint_speeds::<W>(vcm);
        let phase0: [f64; W] = from_fn(|i| self.wheels[i].spin);
        let mut phase = phase0;
        let mut bm = b0;
        let mut canonical = b0;
        let s0: [f64; W] = self.travels();
        let d = h * 0.5;
        let mut lm = l0;
        let mut sm = s0;
        let mut am = a0;
        let mut constrained = a0;
        let mut omega = inverse(r0, self.angular_velocity);
        let slowest = self.build.body.inertia[2];

        // Only a previously held brake can transmit a static reaction
        // during this drift. Two half drifts and the central impulse share
        // a single torque integral per rotor, including recursively split events.
        let allowance: [f64; W] = from_fn(|i| {
            let w = &self.wheels[i];
            if (w.omega - dot(omega, w.local_axle())).abs() < 1e-9 {
                brake[i].min(h * w.mount.brake)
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
            let pushes = self.pushes::<W>();
            let mut mid = Motion::<W>::from_body(self);
            mid.body_momentum(self, [0.; 3], lm, [am, bm]);
            // Classify the inequalities at the start of the interval.
            // Switching at a trial midpoint makes the active set alternate
            // between a full advance and zero progress on successive passes.
            mid.closed_joints(self, s0, allowance.map(|x| 0.5 * x));
            let q = &mid.q;
            let old = omega;
            omega = [q.body[3], q.body[4], q.body[5]];
            let lm_next = add(l0, scale(cross(lm, omega), d));
            residual = norm(sub(old, omega)).max(norm(sub(lm_next, lm)) / slowest);
            lm = lm_next;
            for (i, w) in self.wheels.iter().enumerate() {
                let rate = product(&travel_row(i, w), q);
                let r = mid.rates(i, w, omega, self.fork_motion(i));
                let force = if free_guides[i] {
                    pushes[i] - w.mount.spring.damps(rate) * rate
                } else {
                    0.
                };
                let a = a0[i] + d * (r.guide_accel + force / w.mass());
                let b = b0[i] + d * r.spin_accel;
                let phi = phase0[i] + d * (q.spin[i] - dot(omega, w.local_axle()));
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
        let mut next = [0.; W];
        let mut crossing = false;
        for (i, s) in next.iter_mut().enumerate() {
            let way = &self.wheels[i].mount.spring;
            *s = 2. * sm[i] - s0[i];
            crossing |= *s < way.shortest - 1e-12 || *s > way.longest + 1e-12;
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
            let way = &w.mount.spring;
            w.spin = 2. * phase[i] - phase0[i];
            w.travel = next[i].clamp(way.shortest, way.longest);
        }
        self.position = add(
            self.position,
            add(scale(vcm, h), sub(com, self.com_offset())),
        );
        let mut m = Motion::<W>::from_body(self);
        let guide = from_fn(|i| 2. * constrained[i] - a0[i]);
        let spin = from_fn(|i| 2. * canonical[i] - b0[i]);
        m.body_momentum(self, [0.; 3], inverse(self.orientation, l), [guide, spin]);
        m.translate_velocity(self, inverse(self.orientation, vcm));
        let remaining = from_fn(|i| {
            let used = 2. * (canonical[i] - bm[i]).abs() * self.wheels[i].inertia();
            brake[i] = (brake[i] - used).max(0.);
            (allowance[i] - used).max(0.)
        });
        let before = m.q;
        m.closed_joints(self, self.travels(), remaining);
        for (i, w) in self.wheels.iter().enumerate() {
            brake[i] = (brake[i] - (m.q.spin[i] - before.spin[i]).abs() * w.inertia()).max(0.);
        }
        m.store(self);
    }
}

#[cfg(test)]
mod coat_tests {
    use super::*;
    use crate::rigid::contact::holds;

    struct Flat(Surface);
    impl Ground for Flat {
        fn sample(&self, _x: f64, _z: f64) -> Surface {
            self.0
        }
    }
    impl Road for Flat {}

    #[test]
    fn body_and_wheel_coats_shift_mass_com_inertia_and_conserve_momenta() {
        let mut v = Vehicle::default();
        let bare_mass = v.mass();
        let bare_com = v.center_of_mass();
        let bare_mob = v.mobility();

        // 200 kg eccentric mud lump at front-left (+0.8, 0.3, +1.5) of the sprung body.
        let m_body = 200.;
        let r_body = [0.8, 0.3, 1.5];
        v.body_wears(CoatLoad {
            kg: m_body,
            first: scale(r_body, m_body),
            second: [
                m_body * r_body[0] * r_body[0],
                m_body * r_body[1] * r_body[1],
                m_body * r_body[2] * r_body[2],
                m_body * r_body[0] * r_body[1],
                m_body * r_body[1] * r_body[2],
                m_body * r_body[2] * r_body[0],
            ],
        });

        // 15 kg eccentric mud lump on wheel 0 tread at (0.05, 0.44, 0.0).
        let m_wheel = 15.;
        let r_wheel = [0.05, 0.44, 0.];
        v.wears(
            0,
            CoatLoad {
                kg: m_wheel,
                first: scale(r_wheel, m_wheel),
                second: [
                    m_wheel * r_wheel[0] * r_wheel[0],
                    m_wheel * r_wheel[1] * r_wheel[1],
                    0.,
                    m_wheel * r_wheel[0] * r_wheel[1],
                    0.,
                    0.,
                ],
            },
            0.8,
        );

        assert!((v.mass() - (bare_mass + m_body + m_wheel)).abs() < 1e-9);
        assert!(
            v.center_of_mass()[0] > bare_com[0] + 0.07,
            "COM x shift: {} vs {}",
            v.center_of_mass()[0],
            bare_com[0]
        );
        assert!(
            v.center_of_mass()[2] > bare_com[2] + 0.14,
            "COM z shift: {} vs {}",
            v.center_of_mass()[2],
            bare_com[2]
        );
        assert!(v.mobility()[0][0] < bare_mob[0][0]);
        assert!(v.mobility()[4][4] < bare_mob[4][4]);

        // Free tumble must conserve linear and angular momenta to machine precision.
        v.velocity = [3., 1., -2.];
        v.angular_velocity = [0.4, -0.7, 0.5];
        v.wheels[0].omega = 12.;
        v.sync_wheels();
        let (p0, l0) = v.momenta();
        let mut brake = [0.; 4];
        for _ in 0..40 {
            v.drift::<4>(1. / 120., &mut brake, [true; 4]);
        }
        let (p1, l1) = v.momenta();
        assert!(
            norm(sub(p1, p0)) < 1e-8 * norm(p0).max(1.),
            "linear momentum drifted: {p0:?} -> {p1:?}"
        );
        assert!(
            norm(sub(l1, l0)) < 1e-7 * norm(l0).max(1.),
            "angular momentum drifted: {l0:?} -> {l1:?}"
        );
    }

    #[test]
    fn filled_tread_grooves_slip_more_in_mud_and_snow() {
        let grips = &Vehicle::default().build.grips;
        let tyre = &Vehicle::default().wheels[0].mount.tyre;
        let mud = Surface {
            material: 4,
            moisture: 0.9,
            ..Surface::default()
        };
        let snow = Surface {
            material: 5,
            snow_depth: 0.2,
            snow_density: 300.,
            ..Surface::default()
        };
        let [clean_mud, _] = holds(grips, TyreKind::Mud, tyre, &mud, 0.);
        let [filled_mud, _] = holds(grips, TyreKind::Mud, tyre, &mud, 1.);
        assert!(
            filled_mud < 0.6 * clean_mud,
            "mud-filled tread should lose grip: clean={clean_mud}, filled={filled_mud}"
        );
        let [clean_snow, _] = holds(grips, TyreKind::OffRoad, tyre, &snow, 0.);
        let [filled_snow, _] = holds(grips, TyreKind::OffRoad, tyre, &snow, 1.);
        assert!(
            filled_snow < 0.6 * clean_snow,
            "snow-filled tread should lose grip: clean={clean_snow}, filled={filled_snow}"
        );

        // Drive two identical pickups on flat mud: clean vs mud-filled grooves.
        let mut road = Flat(mud);
        let mut clean = Vehicle::spawn(0., 0., 0., &road);
        let mut clogged = Vehicle::spawn(0., 0., 0., &road);
        for w in 0..4 {
            clean.wears(w, CoatLoad::default(), 0.);
            clogged.wears(w, CoatLoad::mass(2.), 1.);
        }
        let controls = Controls {
            throttle: 1.,
            four_wheel_drive: true,
            tyre: TyreKind::Mud,
            ..Controls::default()
        };
        for _ in 0..90 {
            clean.step(1. / 60., controls, &mut road);
            clogged.step(1. / 60., controls, &mut road);
        }
        assert!(
            clogged.position[2] < clean.position[2] * 0.85,
            "clogged treads should slip more: clean z={}, clogged z={}",
            clean.position[2],
            clogged.position[2]
        );
    }
}
