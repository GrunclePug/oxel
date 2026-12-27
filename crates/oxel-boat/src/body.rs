//! One rigid body, and the port through which water reaches it. World axes:
//! Y up. Body axes: +Z forward, +Y up, +X to port, as the pickup has them.
use glam::{DMat3, DQuat, DVec3};
use oxel_ground::systems::tumble;

/// Newtons and newton metres, their impulses, or metres and radians per
/// second, in world axes about the centre of mass.
pub type Six = [f64; 6];
pub type Matrix = [Six; 6];

pub fn wrench(arm: DVec3, force: DVec3) -> Six {
    let m = arm.cross(force);
    [force.x, force.y, force.z, m.x, m.y, m.z]
}
pub fn dot(a: &Six, b: &Six) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
pub fn add(y: &mut Six, a: f64, x: &Six) {
    y.iter_mut().zip(x).for_each(|(y, x)| *y += a * x);
}
pub fn times(m: &Matrix, v: &Six) -> Six {
    std::array::from_fn(|i| dot(&m[i], v))
}
pub fn solve(mut a: Matrix, mut x: Six) -> Six {
    for i in 0..6 {
        let p = (i..6)
            .max_by(|&p, &q| a[p][i].abs().total_cmp(&a[q][i].abs()))
            .expect("i is below 6");
        a.swap(i, p);
        x.swap(i, p);
        for r in i + 1..6 {
            let f = a[r][i] / a[i][i];
            let pivot = a[i];
            add(&mut a[r], -f, &pivot);
            x[r] -= f * x[i];
        }
    }
    for i in (0..6).rev() {
        let s: f64 = (i + 1..6).map(|k| a[i][k] * x[k]).sum();
        x[i] = (x[i] - s) / a[i][i];
    }
    x
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug)]
pub struct Body {
    /// Centre of mass.
    pub at: DVec3,
    pub turn: DQuat,
    pub velocity: DVec3,
    pub spin: DVec3,
    pub mass: f64,
    /// Downward acceleration where the boat is, m/s².
    pub gravity: f64,
    /// About the body's own axes.
    pub inertia: DVec3,
    /// Directions and turns that the body is free to follow.
    pub free: Six,
}

impl Body {
    pub fn new(mass: f64, inertia: DVec3) -> Self {
        Self {
            at: DVec3::ZERO,
            turn: DQuat::IDENTITY,
            velocity: DVec3::ZERO,
            spin: DVec3::ZERO,
            mass,
            gravity: oxel_ground::systems::GRAVITY,
            inertia,
            free: [1.; 6],
        }
    }
    /// Speed of motions driven by gravity, relative to their speed on Earth.
    pub(crate) fn pace(&self) -> f64 {
        (self.gravity / oxel_ground::systems::GRAVITY).sqrt()
    }
    pub fn twist(&self) -> Six {
        let (v, w) = (self.velocity, self.spin);
        [v.x, v.y, v.z, w.x, w.y, w.z]
    }
    pub fn moment(&self) -> DVec3 {
        let own = self.turn.inverse() * self.spin;
        self.turn * (own * self.inertia)
    }
    /// Change of the twist per unit of impulse: what a solver of bodies and
    /// joints publishes for each body.
    pub fn mobility(&self) -> Matrix {
        let r = DMat3::from_quat(self.turn);
        let turn = r * DMat3::from_diagonal(self.inertia.recip()) * r.transpose();
        std::array::from_fn(|i| {
            std::array::from_fn(|j| {
                let m = match (i < 3, j < 3) {
                    (true, true) => f64::from(i == j) / self.mass,
                    (false, false) => turn.col(j - 3)[i - 3],
                    _ => 0.,
                };
                m * self.free[i] * self.free[j]
            })
        })
    }
    pub fn point(&self, arm: DVec3) -> DVec3 {
        self.velocity + self.spin.cross(arm)
    }
    pub fn push(&mut self, impulse: &Six) {
        let d = times(&self.mobility(), impulse);
        self.velocity += DVec3::new(d[0], d[1], d[2]);
        self.spin += DVec3::new(d[3], d[4], d[5]);
    }
    pub fn drift(&mut self, h: f64) {
        self.at += self.velocity * h;
        let (moment, held) = (self.moment(), self.spin);
        let kept = |turn| {
            let turn = DQuat::from_array(turn);
            let spin = turn * (turn.inverse() * moment / self.inertia);
            // Whoever holds an axis keeps its spin.
            std::array::from_fn(|i| {
                if self.free[i + 3] == 0. {
                    held[i]
                } else {
                    spin[i]
                }
            })
        };
        let (turn, spin) = tumble(self.turn.to_array(), held.to_array(), h, kept);
        (self.turn, self.spin) = (DQuat::from_array(turn), spin.into());
    }
}

/// What a boat reads of the water, whoever simulates it.
pub trait Water {
    /// Height of the surface without the waves of the boat that asks, m.
    fn level(&self, x: f64, z: f64) -> f64;
    /// What the hull's own waves add at one of its lines from side to side.
    fn own(&self, _line: usize) -> f64 {
        0.
    }
    /// Own level for wetting the hull, with this share of the static
    /// displacement hollow filled in. External waves are always felt in full.
    fn immersion(&self, line: usize, _filled: f64) -> f64 {
        self.own(line)
    }
    /// Velocity of the water at a point, m/s.
    fn velocity(&self, at: DVec3) -> DVec3;
}

/// Still water, or a train of regular waves that run along +Z when `heading`
/// is 0. A real sea is a sum of these.
#[derive(Clone, Copy, Default)]
pub struct Sea {
    pub amplitude: f64,
    pub number: f64,
    pub heading: f64,
    pub time: f64,
}
impl Sea {
    /// Start a running wave train after `time` seconds in this gravity.
    pub fn under(self, gravity: f64) -> Train {
        Train {
            sea: self,
            gravity,
            phase: (gravity * self.number).sqrt() * self.time,
        }
    }
    fn earth(self) -> Train {
        self.under(oxel_ground::systems::GRAVITY)
    }
}
impl Water for Sea {
    fn level(&self, x: f64, z: f64) -> f64 {
        self.earth().level(x, z)
    }
    fn velocity(&self, at: DVec3) -> DVec3 {
        self.earth().velocity(at)
    }
}

/// A regular sea whose crests keep their places when gravity changes.
#[derive(Clone, Copy)]
pub struct Train {
    sea: Sea,
    pub gravity: f64,
    phase: f64,
}
impl Train {
    fn frequency(&self) -> f64 {
        (self.gravity * self.sea.number).sqrt()
    }
    pub fn advance(&mut self, dt: f64) {
        self.phase += self.frequency() * dt;
    }
    fn angle(&self, x: f64, z: f64) -> f64 {
        let along = x * self.sea.heading.sin() + z * self.sea.heading.cos();
        self.sea.number * along - self.phase
    }
}
impl Water for Train {
    fn level(&self, x: f64, z: f64) -> f64 {
        if self.sea.amplitude == 0. {
            0.
        } else {
            self.sea.amplitude * self.angle(x, z).cos()
        }
    }
    fn velocity(&self, at: DVec3) -> DVec3 {
        if self.sea.amplitude == 0. {
            return DVec3::ZERO;
        }
        let speed = self.sea.amplitude * self.frequency() * (self.sea.number * at.y.min(0.)).exp();
        let (s, c) = self.angle(at.x, at.z).sin_cos();
        DVec3::new(c * self.sea.heading.sin(), s, c * self.sea.heading.cos()) * speed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Thrown into the air around none of its axes, as a wave may do it.
    #[test]
    fn a_tumbling_hull_keeps_its_spin_and_its_energy() {
        let k = DVec3::new(2.6, 2.6, 1.);
        let mut body = Body::new(3200., k * k * 3200.);
        body.spin = DVec3::new(1.5, 0.4, 2.);
        let energy = |b: &Body| 0.5 * b.spin.dot(b.moment());
        let (moment, before) = (body.moment(), energy(&body));
        for _ in 0..20 * 120 {
            body.drift(1. / 120.);
        }
        let (now, after) = (body.moment(), energy(&body));
        assert!(
            (now - moment).length() < 1e-9 * moment.length(),
            "{moment} became {now}"
        );
        assert!(
            (after / before - 1.).abs() < 1e-3,
            "{before} J became {after}"
        );
    }
}
