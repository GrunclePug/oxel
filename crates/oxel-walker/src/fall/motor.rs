//! Joint coordinates, passive stops and torque-limited muscles.
use super::{
    N,
    dynamics::{Axis, Factor, Motion, Response, kick},
    parent,
    segment::Skeleton,
};
use crate::skeleton::Joint::*;
use glam::{DMat3 as Mat, DQuat as Rot, DVec3 as V};

#[derive(Clone, Copy)]
struct Joint {
    /// Swing about x and z, twist about the bone, radians.
    low: V,
    high: V,
    /// Maximum isometric torque about each axis in either direction, N m.
    positive: V,
    negative: V,
    /// Torsional stiffness and damping, N m/rad and N m s/rad.
    stiffness: f64,
    damping: f64,
}

/// How far spine, neck, collar, upper arm, forearm, hand, thigh, shin and foot of the left side
/// turn each way from the rest pose, degrees. The README has the sources.
const RANGES: [[[f64; 3]; 2]; 9] = [
    [[-17., -24., -19.], [36., 24., 19.]],
    [[-26., -40., -23.], [27., 40., 23.]],
    [[-9., -21., -9.], [9., 20., 31.]],
    [[-163., -84., -50.], [48., 82., 122.]],
    [[-136., -83., -9.], [11., 81., 11.]],
    [[-50., -22., -74.], [48., 22., 75.]],
    [[-130., -44., -23.], [17., 42., 47.]],
    [[-3.5, -10., -5.], [134., 10., 5.]],
    [[-31., -19., -21.], [55., 19., 29.]],
];
/// Their torques either way, stiffness and damping, see [`Joint`].
const MUSCLES: [([f64; 3], [f64; 3], f64, f64); 9] = [
    ([145., 83., 105.], [190., 83., 105.], 560., 49.),
    ([16., 13., 14.], [23., 13., 14.], 50., 4.),
    ([24., 27., 37.], [24., 26., 38.], 165., 12.),
    ([66., 32., 59.5], [60., 38., 83.1], 128., 10.),
    ([46.7, 12., 14.], [51., 12., 14.], 81., 4.8),
    ([10., 7., 13.], [10., 7., 13.], 17., 1.1),
    ([178., 66., 106.], [138., 72., 78.], 315., 28.),
    ([95., 29., 30.], [185., 33., 30.], 290., 20.),
    ([112., 20., 28.], [33., 20., 25.], 106., 7.),
];

fn joint(i: usize) -> Joint {
    let [low, high] = RANGES[(i - 1) / 2];
    let (positive, negative, stiffness, damping) = MUSCLES[(i - 1) / 2];
    let degree = std::f64::consts::PI / 180.;
    let mut a = Joint {
        low: V::from(low) * degree,
        high: V::from(high) * degree,
        positive: positive.into(),
        negative: negative.into(),
        stiffness,
        damping,
    };
    // The right side mirrors the left one.
    if i > ClavicleL as usize && i.is_multiple_of(2) {
        for k in [1, 2] {
            (a.low[k], a.high[k]) = (-a.high[k], -a.low[k]);
            std::mem::swap(&mut a.positive[k], &mut a.negative[k]);
        }
    }
    a
}

/// Limit the request to the muscle's impulse, with the reflected inertia of the same drive.
pub(super) fn follow(i: usize, speed: V, ask: V, strength: f64, h: f64) -> V {
    let j = joint(if i == 0 { ThighL as usize } else { i });
    let inertia = if i == 0 {
        2.8
    } else {
        j.damping * j.damping / (4. * j.stiffness)
    };
    let change = ask - speed;
    let bound = V::select(change.cmpge(V::ZERO), j.positive, j.negative) * strength * h;
    let used = (change * inertia / bound).length();
    speed + change / used.max(1.)
}

pub(super) fn canonical(q: Rot) -> Rot {
    if q.w < 0. { -q } else { q }
}

/// The middle of the swing keeps the pole on the far side of the joint, so that no pose locks.
struct Frame {
    middle: Rot,
    offset: f64,
}

impl Frame {
    fn new(j: &Joint) -> Self {
        let offset = 0.5 * (j.low.x + j.high.x);
        Self {
            middle: Rot::from_rotation_x(offset),
            offset,
        }
    }
    fn axes(&self, q: Rot) -> V {
        let q = self.middle.inverse() * q;
        let t = Rot::from_xyzw(0., q.y, 0., q.w);
        let twist = if t.length_squared() > 1e-12 {
            canonical(t.normalize())
        } else {
            Rot::IDENTITY
        };
        let swing = canonical(q * twist.inverse()).to_scaled_axis();
        V::new(swing.x + self.offset, 2. * twist.y.atan2(twist.w), swing.z)
    }
    fn compose(&self, a: V) -> Rot {
        self.middle
            * Rot::from_scaled_axis(V::new(a.x - self.offset, 0., a.z))
            * Rot::from_rotation_y(a.y)
    }
    /// Differential of the exponential map: its inverse gives swing and twist rates, its transpose
    /// the directions of the stop impulses.
    fn rates(&self, parent: Rot, a: V) -> Mat {
        let r = V::new(a.x - self.offset, 0., a.z).clamp_length_max(3.05);
        let len = r.length();
        let (s, c) = len.sin_cos();
        let (b, d) = if len < 1e-4 {
            (0.5, 1. / 6.)
        } else {
            ((1. - c) / (len * len), (len - s) / len.powi(3))
        };
        let diff = |v: V| v + b * r.cross(v) + d * r.cross(r.cross(v));
        let frame = parent * self.middle;
        Mat::from_cols(
            frame * diff(V::X),
            frame * (Rot::from_scaled_axis(r) * V::Y),
            frame * diff(V::Z),
        )
        .inverse()
    }
}

pub(super) struct Motor {
    axis: Axis,
    answer: [Response; N],
    inverse: Mat,
    effective: Mat,
    bias: V,
    compliance: f64,
    muscle: V,
    stop: V,
    angles: V,
    limits: [V; 2],
    rates: Mat,
    inverse_stop: V,
    parent: Rot,
    joint: Joint,
    budget: f64,
}

impl Motor {
    pub fn new(
        solve: &Factor,
        body: &Skeleton,
        i: usize,
        goal: &super::control::Goal,
        h: f64,
    ) -> Self {
        let want = goal.relative[i];
        let strength = goal.strength;
        let feed = goal.torques[i];
        let j = joint(i);
        let frame = Frame::new(&j);
        let axis = Axis::motor(i);
        let answer = solve.response(axis);
        let effective = axis.relative(&answer);
        let parent = body.rotation(parent(i));
        let q = parent.inverse() * body.rotation(i);
        let angles = frame.axes(q);
        let rates = frame.rates(parent, angles);
        let goal = frame.compose(frame.axes(want).clamp(j.low, j.high));
        let error = parent * canonical(goal * q.inverse()).to_scaled_axis();
        let k = j.stiffness * strength;
        let drag = j.damping * strength.sqrt() + k * h;
        let compliance = 1. / (h * drag.max(1e-4));
        let inverse = (effective + compliance * Mat::IDENTITY).inverse();
        let bias = (error * k + feed) / drag.max(1e-4);
        // A pose from outside the limits returns inwards but cannot spring through the body.
        let limits = [(j.low - angles) / h, (j.high - angles) / h];
        let limits = [limits[0].min(V::splat(6.)), limits[1].max(V::splat(-6.))];
        let inverse_stop = V::from_array(std::array::from_fn(|k| {
            let n = rates.row(k);
            1. / n.dot(effective * n)
        }));
        Self {
            axis,
            answer,
            inverse,
            effective,
            bias,
            compliance,
            muscle: V::ZERO,
            stop: V::ZERO,
            angles,
            limits,
            rates,
            inverse_stop,
            parent,
            joint: j,
            budget: h * strength,
        }
    }

    /// Implicit spring with a bounded total impulse, however often the solver comes back.
    pub fn solve(&mut self, motion: &mut [Motion; N]) {
        let w = self.axis.relative(motion);
        let request = self.muscle + self.inverse * (self.bias - w - self.muscle * self.compliance);
        let local = self.parent.inverse() * request;
        let bound = V::select(
            local.cmpge(V::ZERO),
            self.joint.positive,
            self.joint.negative,
        );
        let amount = (local / bound).length();
        let force = request * (self.budget / amount.max(1e-14)).min(1.);
        let mut change = force - self.muscle;
        self.muscle = force;
        let mut now = w + self.effective * change;
        for k in 0..3 {
            let n = self.rates.row(k);
            let inverse = self.inverse_stop[k];
            let free = now.dot(n) - self.stop[k] / inverse;
            let next = (free.clamp(self.limits[0][k], self.limits[1][k]) - free) * inverse;
            let delta = n * (next - self.stop[k]);
            self.stop[k] = next;
            change += delta;
            now += self.effective * delta;
        }
        kick(motion, &self.answer, change);
    }
    /// Close joints against their stops down the tree, and return the largest velocity left.
    fn arrest(&self, motion: &mut [Motion; N]) -> f64 {
        let mut w = self.axis.relative(motion);
        let mut change = V::ZERO;
        let mut peak = 0_f64;
        for k in 0..3 {
            let n = self.rates.row(k);
            let v = n.dot(w);
            let excess = v - v.clamp(self.limits[0][k], self.limits[1][k]);
            if excess.abs() > 1e-7 {
                let delta = -n * (excess * self.inverse_stop[k]);
                w += self.effective * delta;
                change += delta;
                peak = peak.max(excess.abs());
            }
        }
        if peak > 0. {
            kick(motion, &self.answer, change);
        }
        peak
    }

    /// The velocity bounds are tangent planes, so keep the curved limit as well. A pose from
    /// outside of it returns at up to six rad/s.
    pub fn advance(motors: &[Self; N - 1], body: &mut Skeleton, motion: &mut [Motion; N], h: f64) {
        for _ in 0..4 {
            let mut peak = 0_f64;
            for m in motors.iter().rev() {
                peak = peak.max(m.arrest(motion));
            }
            if peak < 0.01 {
                break;
            }
        }
        let free: [Rot; N] = std::array::from_fn(|i| {
            (Rot::from_scaled_axis(motion[i].w * h) * body.rotation(i)).normalize()
        });
        body.turn[0] = free[0].to_array();
        for (idx, m) in motors.iter().enumerate() {
            let i = idx + 1;
            let j = parent(i);
            let frame = Frame::new(&m.joint);
            let relative = free[j].inverse() * free[i];
            let a = frame.axes(relative);
            let low = m.joint.low.min(m.angles + V::splat(6. * h));
            let high = m.joint.high.max(m.angles - V::splat(6. * h));
            let t = a.clamp(low, high);
            let relative = if a == t { relative } else { frame.compose(t) };
            body.turn[i] = (body.rotation(j) * relative).normalize().to_array();
        }
    }

    pub fn work(&self, speed: &[Motion; N]) -> f64 {
        let work = self.muscle.dot(self.axis.relative(speed));
        work.max(0.) + 0.25 * (-work).max(0.)
    }
}

#[cfg(test)]
pub(super) fn limit_excess(body: &Skeleton) -> [f64; N] {
    std::array::from_fn(|i| {
        if i == 0 {
            return 0.;
        }
        let bounds = joint(i);
        let f = Frame::new(&bounds);
        let q = body.rotation(parent(i)).inverse() * body.rotation(i);
        let a = f.axes(q);
        (a - a.clamp(bounds.low, bounds.high)).length().to_degrees()
    })
}

#[cfg(test)]
mod tests {
    use super::super::{
        control::Goal,
        dynamics::{Motion, Tree},
    };
    use super::*;
    use crate::Person;
    use crate::fall::JOINT;
    use oxel_ground::Location;

    /// Verify in world coordinates, including when the torso is already
    /// on its side and the arm nearly overhead.
    #[test]
    fn the_joint_stops_measure_angular_rates_in_the_turning_body() {
        let root = Rot::from_scaled_axis(V::new(0.7, -1.1, 0.8));
        let w = V::new(1.7, 0.8, -1.4);
        let h = 1e-7;
        for (i, name) in JOINT.iter().enumerate().skip(1) {
            let limits = joint(i);
            let frame = Frame::new(&limits);
            for t in [0.04, 0.4, 0.9] {
                let a = limits.low.lerp(limits.high, t);
                let q = frame.compose(a);
                assert!(frame.axes(q).distance(a) < 1e-10);
                let next = root.inverse() * Rot::from_scaled_axis(w * h) * root * q;
                let rate = (frame.axes(next) - a) / h;
                let want = frame.rates(root, a) * w;
                assert!(
                    rate.distance(want) < 2e-5,
                    "{name:?} rate {rate} instead of {want}"
                );
            }
        }
    }

    fn test_budget(p: &Person, tree: &Tree, body: &Skeleton, strength: f64, h: f64) {
        let solve = Factor::new(tree);
        for (i, name) in JOINT.iter().enumerate().skip(1) {
            for sign in [-1., 1.] {
                let goal = Goal {
                    relative: [Rot::IDENTITY; N],
                    torques: [V::splat(sign * 5000.); N],
                    strength,
                    presses: vec![],
                    guide: Default::default(),
                };
                let mut motor = Motor::new(&solve, body, i, &goal, h);
                let mut motion = [Motion::ZERO; N];
                for _ in 0..16 {
                    motor.solve(&mut motion);
                    let torque = motor.parent.inverse() * motor.muscle / h;
                    let limit = V::select(
                        torque.cmpge(V::ZERO),
                        motor.joint.positive,
                        motor.joint.negative,
                    );
                    assert!(
                        ((torque / limit).length() - strength).abs() < 1e-8,
                        "{name:?} torque {torque}"
                    );
                }
                let m = tree.momentum(&motion);
                assert!(m.v.length() < 1e-10 * p.mass() && m.w.length() < 1e-10 * p.mass());
            }
        }
    }

    #[test]
    fn a_muscle_has_one_budget_for_the_whole_step() {
        let p = Person::new(Location::ZERO, 0.);
        let body = Skeleton::upright(Rot::from_rotation_y(0.76), V::ZERO);
        let tree = body.tree(&p);
        for hz in [30, 60, 144] {
            let steps = (240. / f64::from(hz)).ceil();
            for strength in [1., 0.6, 0.22] {
                test_budget(&p, &tree, &body, strength, 1. / (steps * f64::from(hz)));
            }
        }
    }
}
