//! The same anatomical pivots for contact, the picture and mass transfer.
use super::{
    N,
    dynamics::{Segment, Tree},
    parent,
};
use crate::{
    Person,
    skeleton::{JOINTS, Joint::*, PERSON, Placed, Pose},
};
use glam::{DQuat as Rot, DVec3 as V};
use oxel_ground::Location;

pub(super) fn offset(i: usize, scale: f64) -> V {
    V::from(PERSON.fitted(i, scale)) - V::from(PERSON.fitted(parent(i), scale))
}

/// Orientation samples for interpolation between two physics instants.
/// Distances still come from the fitted skeleton, including in between.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Bones([[f32; 4]; JOINTS]);

impl Bones {
    pub fn remote(pivots: &[(Location, [f64; 4])]) -> Option<(Location, f64, Self)> {
        let pivots: &[_; N] = pivots.try_into().ok()?;
        let mut turns = [[0.; 4]; JOINTS];
        let mut length = 0.;
        let mut reference = 0.;
        for (i, &(at, turn)) in pivots.iter().enumerate() {
            let q = Rot::from_array(turn);
            if (q.length_squared() - 1.).abs() > 1e-5 || !q.is_finite() {
                return None;
            }
            turns[i] = q.as_quat().to_array();
            // Fit the long bones together to reduce the effect of the
            // millimetre rounding of a single point. Rebuild all lengths
            // from one scale during interpolation, as for a local person.
            let rest = offset(i, 1.).length();
            if rest > 0.2 {
                length += V::from(at.relative_to(pivots[parent(i)].0)).length();
                reference += rest;
            }
        }
        for i in N..JOINTS {
            turns[i] = turns[parent(i)];
        }
        let scale = length / reference;
        if !(0.8..1.2).contains(&scale) {
            return None;
        }
        Some((pivots[0].0, scale, Self(turns)))
    }
    pub fn capture(pose: &Pose) -> Self {
        Self(
            pose.joints
                .map(|j| Rot::from_array(j.turn).as_quat().to_array()),
        )
    }
    pub fn blend(&self, other: &Self, t: f64) -> Self {
        let turn = |b: &Self, i: usize| glam::Quat::from_array(b.0[i]).normalize();
        Self(std::array::from_fn(|i| {
            turn(self, i).slerp(turn(other, i), t as f32).to_array()
        }))
    }
    pub fn pose(&self, place: Location, scale: f64) -> Pose {
        let mut joints = self.0.map(|turn| Placed {
            at: [0.; 3],
            turn: glam::Quat::from_array(turn)
                .as_dquat()
                .normalize()
                .to_array(),
        });
        for i in 1..JOINTS {
            let p = joints[parent(i)];
            joints[i].at = (V::from(p.at) + Rot::from_array(p.turn) * offset(i, scale)).to_array();
        }
        Pose { place, joints }
    }
}

/// N major joints and the local rotations under hands and boots. The
/// latter have no independent mass. The boots and fingers come off a
/// pedal, a grip or a tool in precisely the position in which they left it.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub(super) struct Skeleton {
    pub turn: [[f64; 4]; N],
    pub spin: [[f64; 3]; N],
    pub(super) small: [[f64; 4]; JOINTS - N],
}

impl Skeleton {
    pub fn from_pose(pose: &Pose, spin: V) -> Self {
        let q = |i: usize| Rot::from_array(pose.joints[i].turn).normalize();
        Self {
            turn: std::array::from_fn(|i| q(i).to_array()),
            spin: [spin.to_array(); N],
            small: std::array::from_fn(|k| {
                let i = k + N;
                (q(parent(i)).inverse() * q(i)).to_array()
            }),
        }
    }
    pub fn align(&mut self, remote: &Bones) {
        for (q, &sample) in self.turn.iter_mut().zip(&remote.0) {
            *q = glam::Quat::from_array(sample)
                .as_dquat()
                .normalize()
                .to_array();
        }
    }
    pub fn upright(turn: Rot, spin: V) -> Self {
        Self {
            turn: [turn.to_array(); N],
            spin: [spin.to_array(); N],
            small: [Rot::IDENTITY.to_array(); JOINTS - N],
        }
    }
    /// Release a grip. The fingers relax at a bounded angular speed.
    pub fn open(&mut self, h: f64) {
        for turn in &mut self.small {
            let q = Rot::from_array(*turn);
            let angle = q.angle_between(Rot::IDENTITY);
            *turn = q
                .slerp(Rot::IDENTITY, (9. * h / angle.max(1e-6)).min(1.))
                .normalize()
                .to_array();
        }
    }
    pub fn valid(&self) -> bool {
        self.turn
            .iter()
            .chain(&self.small)
            .all(|&q| (Rot::from_array(q).length_squared() - 1.).abs() < 1e-6)
            && self.spin.iter().all(|&s| V::from(s).is_finite())
    }
    pub fn rotation(&self, i: usize) -> Rot {
        Rot::from_array(self.turn[i])
    }
    pub fn bones(&self) -> Bones {
        let mut q = [Rot::IDENTITY; JOINTS];
        for (to, &turn) in q.iter_mut().zip(&self.turn) {
            *to = Rot::from_array(turn);
        }
        for i in N..JOINTS {
            q[i] = q[parent(i)] * Rot::from_array(self.small[i - N]);
        }
        Bones(q.map(|r| r.as_quat().to_array()))
    }

    /// Segment mass fractions for an adult male (Dempster). The joint
    /// subdivisions within head and trunk and the radii of gyration
    /// approximate this mesh. Distances here are metres at reference height.
    pub fn tree(&self, p: &Person) -> Tree {
        let scale = p.stature.scale();
        let mut at = [V::ZERO; N];
        for i in 1..N {
            let j = parent(i);
            at[i] = at[j] + self.rotation(j) * offset(i, scale);
        }
        Tree::new(std::array::from_fn(|i| {
            let side = |left: usize| if i == left { 1. } else { -1. };
            let (share, com, spread) = match i {
                0 => (0.145, [0., 0.014, -0.014], [0.086, 0.110, 0.101]),
                1 => (0.087, [0., 0.070, 0.018], [0.070, 0.091, 0.087]),
                2 => (0.247, [0., 0.162, 0.010], [0.123, 0.115, 0.138]),
                3 => (0.014, [0., 0.048, 0.013], [0.043, 0.039, 0.044]),
                4 => (0.067, [0., 0.037, 0.013], [0.069, 0.063, 0.069]),
                5 | 6 => (
                    0.009,
                    [side(ClavicleL as usize) * 0.085, -0.009, 0.],
                    [0.034, 0.057, 0.057],
                ),
                7 | 8 => (
                    0.028,
                    [side(UpperArmL as usize) * 0.037, -0.130, -0.002],
                    [0.103, 0.047, 0.104],
                ),
                9 | 10 => (
                    0.016,
                    [side(ForearmL as usize) * 0.019, -0.107, 0.019],
                    [0.080, 0.033, 0.082],
                ),
                11 | 12 => (
                    0.006,
                    [side(HandL as usize) * 0.018, -0.086, 0.013],
                    [0.052, 0.028, 0.052],
                ),
                13 | 14 => (0.100, [0., -0.183, 0.], [0.143, 0.061, 0.143]),
                15 | 16 => (0.0465, [0., -0.193, -0.012], [0.140, 0.043, 0.140]),
                _ => (0.0145, [0., -0.047, 0.056], [0.083, 0.087, 0.045]),
            };
            let size = if i >= FootL as usize { 1. } else { scale };
            let mut link = Segment::new(
                at[i],
                self.rotation(i),
                share * p.build.mass,
                V::from(com) * size,
                V::from(spread) * size,
            );
            if i == Chest as usize && p.build.load > 0. {
                link.carry(
                    p.build.load,
                    link.joint + self.rotation(i) * V::new(0., 0.17, -0.18) * scale,
                    V::new(0.15, 0.10, 0.15) * scale,
                    self.rotation(i),
                );
            }
            if i == Pelvis as usize && p.coat_kg > 0. {
                // Wear reports the already posed coat moments in yaw axes.
                let frame = Rot::from_rotation_y(p.yaw);
                let at = frame * (V::from(p.coat_first) / p.coat_kg);
                let inertia = V::from(p.coat_inertia) / p.coat_kg;
                let local = V::from(p.coat_first) / p.coat_kg;
                let parallel = V::splat(local.length_squared()) - local * local;
                let r = (inertia - parallel).max(V::splat(1e-4));
                let spread = V::new(r.x.sqrt(), r.y.sqrt(), r.z.sqrt());
                link.carry(p.coat_kg, at, spread, frame);
            }
            link
        }))
    }
}
