//! Once the boots or the water support the body, the ordinary walking
//! or swimming controller carries its mass. The skin keeps the angular
//! errors and rates left at that instant. They respond to joint torque
//! until the requested gait can carry every limb without a discontinuity.
use super::{Fall, N, motor, segment::Skeleton};
use crate::{Person, skeleton::JOINTS};
use glam::{DQuat as Rot, DVec3 as V};
use oxel_ground::Ground;

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub(super) struct Support {
    pub water: bool,
    // Pose of the real pelvis relative to the walking reference point.
    pub offset: [f64; 3],
    position: [f64; 3],
    velocity: [f64; 3],
    target: [[f64; 4]; N],
    spin: [[f64; 3]; N],
    fingers: [[f64; 3]; JOINTS - N],
}

impl Support {
    pub fn valid(&self) -> bool {
        self.position
            .into_iter()
            .chain(self.velocity)
            .chain(self.offset)
            .chain(self.spin.into_iter().flatten())
            .chain(self.fingers.into_iter().flatten())
            .all(f64::is_finite)
            && self
                .target
                .iter()
                .all(|&q| (Rot::from_array(q).length_squared() - 1.).abs() < 1e-5)
    }
}

fn difference(a: [f64; 4], b: [f64; 4]) -> V {
    let q = Rot::from_array(a) * Rot::from_array(b).inverse();
    (if q.w < 0. { -q } else { q }).to_scaled_axis()
}
fn apply(delta: V, b: [f64; 4]) -> [f64; 4] {
    (Rot::from_scaled_axis(delta) * Rot::from_array(b))
        .normalize()
        .to_array()
}

/// Implicit, critically damped spring on a displacement from the
/// live IK solution. The same motion of both frames costs no torque.
fn request(at: V, velocity: V, gain: f64, h: f64) -> V {
    (velocity - h * gain * gain * at) / (1. + gain * h).powi(2)
}

impl Person {
    pub(super) fn accept_weight(&mut self, mut fall: Box<Fall>, root_speed: V, velocity: V) {
        self.velocity = velocity.to_array();
        if self.floating {
            self.afloat = 1.;
        }
        let new = self.shown().pose();
        let target = Skeleton::from_pose(&new, V::ZERO);
        let at = new.place.translated(new.joints[0].at);
        let body = &fall.body;
        let carry = Support {
            water: self.floating,
            offset: [0.; 3],
            position: self.hips().relative_to(at),
            velocity: (root_speed - velocity).to_array(),
            target: target.turn,
            spin: [[0.; 3]; N],
            fingers: std::array::from_fn(|i| difference(body.small[i], target.small[i]).to_array()),
        };
        fall.support = Some(Box::new(carry));
        self.fall = Some(fall);
    }

    pub(super) fn follow_support(
        &mut self,
        mut fall: Box<Fall>,
        ground: &mut dyn Ground,
        ahead: f64,
        h: f64,
    ) {
        if self.floating {
            self.swim(ground, ahead, h);
            self.afloat = 1.;
        } else {
            self.legs(ground, ahead, h);
            if self.fall.is_some() {
                // The support gave way again. The newly released mass
                // keeps the orientations that were actually on screen.
                let tree = fall.body.tree(self);
                self.free_pelvis(&mut fall, &tree);
                self.fall = Some(fall);
                return;
            }
        }
        let pose = self.shown().pose();
        let target = Skeleton::from_pose(&pose, V::ZERO);
        let strength = (0.6 + 0.4 * self.stamina()) * (1. - 0.78 * fall.control.shock);
        let follow = fall.support.as_mut().expect("contact already accepted");
        let mut displacement = V::from(follow.position);
        let drift = request(displacement, follow.velocity.into(), 12., h);
        displacement += h * drift;
        follow.position = displacement.to_array();
        follow.velocity = drift.to_array();
        let at = pose.place.translated(pose.joints[0].at);
        follow.offset = (V::from(at.relative_to(self.hips())) + displacement).to_array();
        let body = &mut fall.body;
        let mut residual = displacement.length() + drift.length() * 0.06;
        for i in 0..N {
            // Compare the two rates in the moving IK frame. Even a
            // sudden change of heading has to accelerate the limb
            // through the muscle's torque budget.
            let angle = difference(body.turn[i], follow.target[i]);
            let frame = Rot::from_scaled_axis(angle);
            let spin = V::from(body.spin[i]);
            let local = spin - frame * V::from(follow.spin[i]);
            let desired = request(angle, local, 7. + 3. * strength, h);
            let rate = (difference(target.turn[i], follow.target[i]) / h).clamp_length_max(16.);
            follow.target[i] = target.turn[i];
            follow.spin[i] = rate.to_array();
            let ask = (desired + frame * rate).clamp_length_max(13.);
            let change = motor::follow(i, spin, ask, strength, h);
            body.turn[i] = apply(change * h, body.turn[i]);
            body.spin[i] = change.to_array();
            let left = difference(body.turn[i], target.turn[i]).length();
            residual = residual.max(left + 0.05 * (change - rate).length());
        }
        for (i, angle) in follow.fingers.iter_mut().enumerate() {
            let bend = V::from(*angle) * (-16. * h).exp();
            *angle = bend.to_array();
            body.small[i] = apply(bend, target.small[i]);
        }
        if residual > 0.003 || self.following_fall {
            self.fall = Some(fall);
        }
    }
}
