//! A free tree of rigid segments. Eliminate the spin of each pivot, then pass the remaining 3 by 3
//! mass up to the parent. One factorization answers every motor and every contact.
use super::{N, parent};
use glam::{DMat3 as Mat, DQuat as Rot, DVec3 as V};
use std::ops::{AddAssign, Mul, Sub};

/// From angular to linear velocity at a point `r` away.
fn lever(r: V) -> Mat {
    Mat::from_cols(V::X.cross(r), V::Y.cross(r), V::Z.cross(r))
}

fn inertia(mass: f64, spread: V, turn: Rot) -> Mat {
    let axes = Mat::from_quat(turn);
    axes * Mat::from_diagonal(mass * spread * spread) * axes.transpose()
}
#[derive(Clone, Copy)]
pub(super) struct Segment {
    pub joint: V,
    pub center: V,
    pub mass: f64,
    inertia: Mat,
}

impl Segment {
    pub fn new(joint: V, turn: Rot, mass: f64, center: V, gyration: V) -> Self {
        Self {
            joint,
            center: joint + turn * center,
            mass,
            inertia: inertia(mass, gyration, turn),
        }
    }
    pub fn carry(&mut self, mass: f64, center: V, spread: V, turn: Rot) {
        let r = lever(center - self.center);
        let total = mass + self.mass;
        self.inertia +=
            inertia(mass, spread, turn) + (mass * self.mass / total) * r.transpose() * r;
        self.center += (center - self.center) * (mass / total);
        self.mass = total;
    }
    pub fn velocity(&self, speed: Motion) -> V {
        speed.v + speed.w.cross(self.center - self.joint)
    }
}

pub(super) struct Tree {
    pub link: [Segment; N],
    pub mass: f64,
    pub center: V,
    pub inertia: Mat,
}

impl Tree {
    pub fn new(link: [Segment; N]) -> Self {
        let mass = link.iter().map(|s| s.mass).sum::<f64>();
        let center = link.iter().map(|s| s.mass * s.center).sum::<V>() / mass;
        let mut inertia = Mat::ZERO;
        for s in &link {
            let r = lever(s.center - center);
            inertia += s.inertia + r.transpose() * s.mass * r;
        }
        Self {
            link,
            mass,
            center,
            inertia,
        }
    }
    pub fn motion(&self, root: V, spin: &[[f64; 3]; N]) -> [Motion; N] {
        let mut m = spin.map(|w| Motion {
            v: root,
            w: V::from(w),
        });
        for i in 1..N {
            let j = parent(i);
            m[i].v = m[j].v + m[j].w.cross(self.link[i].joint - self.link[j].joint);
        }
        m
    }

    /// Linear and angular momentum about the centre of mass.
    pub fn momentum(&self, motion: &[Motion; N]) -> Motion {
        let mut total = Motion::ZERO;
        for (link, &m) in self.link.iter().zip(motion) {
            let p = link.mass * link.velocity(m);
            total.v += p;
            total.w += link.inertia * m.w + (link.center - self.center).cross(p);
        }
        total
    }

    /// Carry the momenta to the new pivots before the new joints act: both nets are unchanged.
    pub fn transport(&self, speed: &[Motion; N], next: &Self, solve: &Factor) -> ([Motion; N], V) {
        let v = self.momentum(speed).v / self.mass;
        let mut impulse = std::array::from_fn(|i| {
            let old = &self.link[i];
            let p = old.mass * (old.velocity(speed[i]) - v);
            let r = (old.center - self.center) - (next.link[i].joint - next.center);
            Motion {
                v: p,
                w: old.inertia * speed[i].w + r.cross(p),
            }
        });
        solve.apply(&mut impulse);
        for m in &mut impulse {
            m.v += v;
        }
        (impulse, v)
    }
}

/// Velocity and spin, or their response to three independent impulses.
#[derive(Clone, Copy)]
pub(super) struct Pair<T> {
    pub v: T,
    pub w: T,
}
pub(super) type Motion = Pair<V>;
pub(super) type Response = Pair<Mat>;
impl Motion {
    pub const ZERO: Self = Self {
        v: V::ZERO,
        w: V::ZERO,
    };
}

#[derive(Clone, Copy)]
struct Block {
    arm: Mat,
    linear: Mat,
    coupled: Mat,
    angular: Mat,
}

pub(super) struct Factor([Block; N]);

impl Factor {
    pub fn new(tree: &Tree) -> Self {
        let mut blocks: [Block; N] = std::array::from_fn(|i| {
            let l = &tree.link[i];
            let r = lever(l.center - l.joint);
            Block {
                arm: lever(l.joint - tree.link[parent(i)].joint),
                linear: Mat::IDENTITY * l.mass,
                coupled: l.mass * r,
                angular: l.inertia + r.transpose() * l.mass * r,
            }
        });
        for i in (0..N).rev() {
            let b = blocks[i];
            let d = b.angular.inverse();
            let t = b.coupled * d;
            let c = b.linear - t * b.coupled.transpose();
            blocks[i].angular = d;
            blocks[i].coupled = t;
            if i > 0 {
                let p = &mut blocks[parent(i)];
                p.linear += c;
                p.coupled += c * b.arm;
                p.angular += b.arm.transpose() * c * b.arm;
            } else {
                blocks[0].linear = c.inverse();
            }
        }
        Self(blocks)
    }
    /// Solve for the motion, or for all three axes of a constraint. Only the root translates.
    pub fn apply<T>(&self, rhs: &mut [Pair<T>; N])
    where
        T: Copy + AddAssign + Sub<Output = T>,
        Mat: Mul<T, Output = T>,
    {
        for i in (1..N).rev() {
            let b = &self.0[i];
            let p = rhs[i].v - b.coupled * rhs[i].w;
            let parent = &mut rhs[parent(i)];
            parent.v += p;
            parent.w += b.arm.transpose() * p;
        }
        let r = &self.0[0];
        rhs[0].v = r.linear * (rhs[0].v - r.coupled * rhs[0].w);
        for i in 0..N {
            let b = &self.0[i];
            if i > 0 {
                let p = rhs[parent(i)];
                rhs[i].v = p.v;
                rhs[i].v += b.arm * p.w;
            }
            rhs[i].w = b.angular * rhs[i].w - b.coupled.transpose() * rhs[i].v;
        }
    }
    /// What these impulses change about a motion.
    pub fn push(&self, motion: &mut [Motion; N], mut impulses: [Motion; N]) {
        self.apply(&mut impulses);
        for (m, change) in motion.iter_mut().zip(&impulses) {
            m.v += change.v;
            m.w += change.w;
        }
    }
    pub fn response(&self, axis: Axis) -> [Response; N] {
        let mut rhs = [Response {
            v: Mat::ZERO,
            w: Mat::ZERO,
        }; N];
        rhs[axis.i] = Response {
            v: axis.linear,
            w: axis.left.transpose(),
        };
        if let Some(j) = axis.j {
            rhs[j] = Response {
                v: -axis.linear,
                w: -axis.right.transpose(),
            };
        }
        self.apply(&mut rhs);
        rhs
    }
}

/// A joint acts on two spins, a contact on a point's velocity relative to what it meets.
#[derive(Clone, Copy)]
pub(super) struct Axis {
    i: usize,
    j: Option<usize>,
    linear: Mat,
    left: Mat,
    right: Mat,
}

impl Axis {
    pub fn motor(i: usize) -> Self {
        Self {
            i,
            j: Some(parent(i)),
            linear: Mat::ZERO,
            left: Mat::IDENTITY,
            right: Mat::IDENTITY,
        }
    }
    pub fn point(tree: &Tree, i: usize, j: Option<usize>, at: V) -> Self {
        let arm = |k: usize| lever(at - tree.link[k].joint);
        Self {
            i,
            j,
            linear: Mat::IDENTITY,
            left: arm(i),
            right: j.map_or(Mat::ZERO, arm),
        }
    }
    pub fn relative<T>(&self, m: &[Pair<T>; N]) -> T
    where
        T: Copy + AddAssign + Sub<Output = T>,
        Mat: Mul<T, Output = T>,
    {
        let a = m[self.i];
        let mut v = self.linear * a.v;
        v += self.left * a.w;
        if let Some(j) = self.j {
            v = v - self.linear * m[j].v - self.right * m[j].w;
        }
        v
    }
}

pub(super) fn kick(motion: &mut [Motion; N], response: &[Response; N], impulse: V) {
    for (m, r) in motion.iter_mut().zip(response) {
        m.v += r.v * impulse;
        m.w += r.w * impulse;
    }
}
