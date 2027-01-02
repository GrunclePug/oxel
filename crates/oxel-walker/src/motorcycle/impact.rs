//! A rider comes off when the machine leaves faster than limbs can hold, or slides on its side.
use super::*;
use crate::skeleton::{Joint, Pose, Stature};

/// A seated rider leaves once, at the pelvis that was drawn in the saddle.
pub struct Spill {
    pub pose: Pose,
    pub velocity: [f64; 3],
    pub spin: [f64; 3],
    pub stature: Stature,
}
impl Spill {
    pub fn land(self, who: &mut Person) {
        who.stature = self.stature;
        who.release_pose(&self.pose, self.velocity, self.spin);
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Impact {
    before: DVec3,
    spin: DVec3,
    body: DVec3,
    stroke: DVec3,
    across: f64,
    elapsed: f64,
}
impl Impact {
    /// Sample before contact. This stays independent of the renderer.
    pub fn begin(&mut self, v: &Vehicle) {
        self.before = DVec3::from(v.velocity);
        self.spin = DVec3::from(v.angular_velocity);
        self.body = DVec3::from(v.rider_velocity());
        if let Some(s) = v.stance.as_deref() {
            // A falling rider can lose a foot contact, which must not throw them across the saddle.
            let mut speed = s.saddle_velocity();
            if self.elapsed > 0. {
                speed[0] = (s.shift - self.across) / self.elapsed;
            }
            self.across = s.shift;
            self.stroke = DQuat::from_array(v.orientation) * DVec3::from(speed);
        }
    }

    pub fn release(&mut self, at: Location, v: &mut Vehicle, dt: f64) -> Option<Spill> {
        let stance = v.stance.as_ref()?;
        let holds = &v.build.rider.as_ref()?.ways.thrown;
        self.elapsed = dt;
        let speed = self.before.x.hypot(self.before.z);
        let slide = v.chassis_grounded && speed > holds.slides && v.lean()[0].abs() > holds.lies;
        if !stance.torn() && !slide {
            return None;
        }
        let frame = DQuat::from_array(v.orientation);
        let stature = stance.person;
        let pose = crate::seat::fit(at, frame, &astride(v), Some(v));
        let offset = DVec3::from(pose.joints[Joint::Pelvis as usize].at);
        // The pose uses the stroke of the pelvis, the momentum the full motion of the seated mass.
        let velocity = self.before + self.spin.cross(offset) + self.stroke;
        let spin = self.spin;
        v.eject_rider(self.body.to_array());
        *self = Self::default();
        Some(Spill {
            pose,
            velocity: velocity.to_array(),
            spin: spin.to_array(),
            stature,
        })
    }
}
