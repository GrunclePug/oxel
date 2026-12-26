//! Phase-dependent tread inertia. Each lug pair carries mineral and snow masses at
//! the same signed phase and width coordinate used by the release solver.
//! Store moments in tyre coordinates. Rotating this small tensor costs the
//! same for one occupied bin and a completely filled casing.
use super::*;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(in crate::rigid) struct Distribution {
    pub first: Vec3,
    pub inertia: [Vec3; 3],
}
impl Distribution {
    pub fn add_mass(&mut self, mass: f64, r: Vec3) {
        self.first = add(self.first, scale(r, mass));
        let d = dot(r, r);
        for (i, row) in self.inertia.iter_mut().enumerate() {
            for (j, x) in row.iter_mut().enumerate() {
                *x += mass * ((if i == j { d } else { 0. }) - r[i] * r[j]);
            }
        }
    }
    pub fn moment(&self, w: Vec3) -> Vec3 {
        self.inertia.map(|row| dot(row, w))
    }
    // The columns of R are the wheel axes expressed in the desired frame.
    fn oriented(&self, x: Vec3, y: Vec3, z: Vec3) -> Self {
        let rows: [Vec3; 3] = std::array::from_fn(|i| [x[i], y[i], z[i]]);
        let left = rows.map(|r| self.moment(r));
        Self {
            first: rows.map(|r| dot(r, self.first)),
            inertia: left.map(|col| rows.map(|r| dot(col, r))),
        }
    }
    pub fn body(&self, w: &Wheel) -> Self {
        let a = w.local_axle();
        let f = cross(a, Y);
        let (s, c) = w.spin.sin_cos();
        self.oriented(
            a,
            add(scale(Y, c), scale(f, s)),
            sub(scale(f, c), scale(Y, s)),
        )
    }
    pub fn world(&self, w: &Wheel) -> Self {
        let q = w.orientation;
        self.oriented(rotate(q, X), rotate(q, Y), rotate(q, Z))
    }
    pub fn difference(self, old: Self) -> Self {
        Self {
            first: sub(self.first, old.first),
            inertia: std::array::from_fn(|i| sub(self.inertia[i], old.inertia[i])),
        }
    }
}

pub(super) fn rotor(axis: Vec3, carrier: Vec3, spin: f64) -> Vec3 {
    add(carrier, scale(axis, spin - dot(axis, carrier)))
}

// Each hub has a 2 x 2 axial-speed and spin block D. Eliminate it once,
// then reuse the six-coordinate Schur complement in every contact solve.
#[derive(Default, Clone, Copy)]
pub(super) struct Coupled {
    pub coat: Distribution,
    pub k: [[f64; 6]; 2], // (C D^-1)^T
    pub cross_inv: f64,
}
impl Coupled {
    pub fn build(w: &Wheel, i: usize, d: Distribution, m: &mut Block, inv: &mut [f64; 8]) -> Self {
        let axis = w.local_axle();
        let [x, y, z] = w.local_position(i);
        let h = d.first;
        let j = cross(axis, h);
        let mix = dot(j, DOWN);
        let det = w.mass() * w.inertia() - mix * mix;
        inv[i] = w.inertia() / det;
        inv[i + 4] = w.mass() / det;
        let off = -mix / det;
        let axial = hub_row(i, w, [0.; 3], cross(h, DOWN));
        let spin = hub_row(i, w, j, d.moment(axis));
        let k: [[_; 6]; 2] = [
            std::array::from_fn(|c| axial[c] * inv[i] + spin[c] * off),
            std::array::from_fn(|c| axial[c] * off + spin[c] * inv[i + 4]),
        ];
        // w.mass already includes the coating. Its first moment couples
        // the hub translation to rotation perpendicular to the axle.
        for (col, (u, ang)) in [
            (X, [0.; 3]),
            ([0.; 3], [0.; 3]),
            (Z, [0.; 3]),
            ([0., 0., y], X),
            ([z, 0., -x], Y),
            ([-y, 0., 0.], Z),
        ]
        .into_iter()
        .enumerate()
        {
            let a = sub(ang, scale(axis, dot(ang, axis)));
            let extra = hub_row(i, w, cross(a, h), add(d.moment(a), cross(h, u)));
            for row in 0..6 {
                m[row][col] += extra[row] - k[0][row] * axial[col] - k[1][row] * spin[col];
            }
        }
        Self {
            coat: d,
            k,
            cross_inv: off,
        }
    }
}

impl Vehicle {
    pub(super) fn distribution(&self, i: usize) -> Option<Distribution> {
        self.treads[i]
            .as_deref()
            .filter(|_| self.wheels[i].coating_kg > 0.)
            .map(|t| t.distribution.body(&self.wheels[i]))
    }
    /// Canonical momenta per unit hub mass and spin inertia, in a frame
    /// translating with velocity origin. Rotating the spindle conserves
    /// these two generalized momenta, even when the coating is eccentric.
    pub(in crate::rigid) fn joint_speeds(&self, origin: Vec3) -> ([f64; 4], [f64; 4]) {
        let down = rotate(self.orientation, DOWN);
        let mut a = self.wheels.map(|w| dot(down, sub(w.velocity, origin)));
        let mut b = self.wheels.map(|w| w.omega);
        for (i, w) in self.wheels.iter().enumerate() {
            let Some(d) = self.distribution(i) else {
                continue;
            };
            let u = inverse(self.orientation, sub(w.velocity, origin));
            let axis = w.local_axle();
            let vel = rotor(
                axis,
                inverse(self.orientation, self.angular_velocity),
                w.omega,
            );
            a[i] += dot(cross(vel, d.first), DOWN) / w.mass();
            b[i] = (SPIN_INERTIA * w.omega + dot(axis, add(d.moment(vel), cross(d.first, u))))
                / w.inertia();
        }
        (a, b)
    }
}

pub(super) struct Rates {
    pub guide_speed: f64,
    pub spin_speed: f64,
    pub guide_accel: f64,
    pub spin_accel: f64,
}
impl Motion {
    pub(super) fn rates(&self, i: usize, w: &Wheel, omega: Vec3) -> Rates {
        let mut hub = add(
            [self.q[0], self.q[1], self.q[2]],
            cross(omega, w.local_position(i)),
        );
        let mut r = Rates {
            guide_speed: self.q[6 + i],
            spin_speed: self.q[10 + i],
            guide_accel: dot(hub, cross(omega, DOWN)),
            spin_accel: 0.,
        };
        if let Some(c) = &self.coupled {
            if c[i].coat.inertia[0][0] + c[i].coat.inertia[2][2] == 0. {
                return r;
            }
            hub[1] = -r.guide_speed;
            let axis = w.local_axle();
            let rot = rotor(axis, omega, r.spin_speed);
            let d = c[i].coat;
            let j = d.moment(rot);
            let dh = cross(rot, d.first);
            let hxa = cross(axis, d.first);
            r.guide_speed += dot(dh, DOWN) / w.mass();
            r.spin_speed += (dot(axis, add(j, cross(d.first, hub)))
                - w.coating_kg * RADIUS.powi(2) * r.spin_speed)
                / w.inertia();
            // Partial derivatives of kinetic energy w.r.t. travel and
            // relative spin angle at fixed generalized velocity.
            r.guide_accel += dot(dh, cross(omega, DOWN)) / w.mass();
            r.spin_accel = (dot(hub, cross(rot, hxa)) + dot(rot, cross(axis, j))) / w.inertia();
        }
        r
    }
}
