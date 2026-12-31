//! Measure the blow at the rider's hands as well as at the frame.
//! A violent roll can take the bars away without stopping the bike.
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
    lost: DVec3,
    twist: DVec3,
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
            // The last completed stroke precedes the impact. A falling
            // rider can lose a foot contact during the next step, which
            // must not send them across the saddle in a single tick.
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
        let now = DVec3::from(v.velocity);
        // Follow the loss of frame velocity through one fork compression.
        // Even braking at one g changes speed by less than 1 m/s in this
        // time. These thresholds approximate the rider's grip on the bars.
        let decay = (-dt / holds.within).exp();
        self.lost = decay * self.lost + (self.before - now);
        self.twist = decay * self.twist + (self.spin - DVec3::from(v.angular_velocity));
        let speed = self.before.x.hypot(self.before.z);
        let frame = DQuat::from_array(v.orientation);
        let blow = self.lost.x.hypot(self.lost.z) > holds.stops
            || (self.before.y < -holds.falls && self.lost.y < -holds.lands);
        let slide = v.chassis_grounded && speed > holds.slides && v.lean()[0].abs() > holds.lies;
        // The further grip from the axis receives the larger blow.
        let bars = || {
            v.saddle()[1..3]
                .iter()
                .any(|&grip| self.twist.cross(frame * DVec3::from(grip)).length() > holds.stops)
        };
        if !blow && !slide && !bars() {
            return None;
        }
        let stature = stance.person;
        let pose = crate::seat::fit(at, frame, &astride(v), Some(v));
        let offset = DVec3::from(pose.joints[Joint::Pelvis as usize].at);
        // The torso can lean without the hips sliding along the saddle.
        // Use the stroke of the pelvis for the pose, and the full motion of
        // the seated mass when subtracting its momentum from the machine.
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
