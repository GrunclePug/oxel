//! What holds two bodies together, and until when.
use crate::solid::pose;
use oxel_systems::Vec3;
use oxel_systems::math::{IDENTITY, sub};
use rapier3d_f64::prelude as engine;

/// Points and axes are in the axes of each solid.
#[derive(Clone, Debug, PartialEq)]
pub struct Joint {
    /// The joint as the engine knows it, for motors, limits and springs.
    pub engine: engine::GenericJoint,
    /// It breaks above this force in N and this moment in N m.
    pub strength: [f64; 2],
}
impl From<engine::GenericJoint> for Joint {
    fn from(engine: engine::GenericJoint) -> Self {
        Self {
            engine,
            strength: [f64::INFINITY; 2],
        }
    }
}
impl Joint {
    fn new(locked: engine::JointAxesMask, a: Vec3, b: Vec3) -> Self {
        let mut joint = engine::GenericJoint::new(locked);
        joint
            .set_local_frame1(pose(a, IDENTITY))
            .set_local_frame2(pose(b, IDENTITY));
        joint.set_contacts_enabled(false);
        joint.into()
    }
    /// Holds a point of the first body on a point of the second.
    pub fn ball(a: Vec3, b: Vec3) -> Self {
        Self::new(engine::JointAxesMask::LOCKED_SPHERICAL_AXES, a, b)
    }
    /// Lets the second turn about an axis of unit length through its point.
    pub fn hinge(a: Vec3, b: Vec3, axis: Vec3) -> Self {
        let mut joint = Self::new(engine::JointAxesMask::LOCKED_REVOLUTE_AXES, a, b);
        let axis = engine::Vector::from_array(axis);
        joint.engine.set_local_axis1(axis).set_local_axis2(axis);
        joint
    }
    /// One piece, as long as it holds. Both solids have the same axes there.
    pub fn weld(a: Vec3, b: Vec3) -> Self {
        Self::new(engine::JointAxesMask::LOCKED_FIXED_AXES, a, b)
    }
    /// Lets the second slide along an axis of unit length, on a spring in N/m with a
    /// damper in N s/m, from one end of its travel in m to the other: the leg of a
    /// lander. The spring is slack where both points meet.
    pub fn strut(
        a: Vec3,
        b: Vec3,
        axis: Vec3,
        [spring, damper]: [f64; 2],
        travel: [f64; 2],
    ) -> Self {
        let mut joint = Self::new(engine::JointAxesMask::LOCKED_PRISMATIC_AXES, a, b);
        let along = engine::Vector::from_array(axis);
        joint.engine.set_local_axis1(along).set_local_axis2(along);
        joint.engine.set_limits(engine::JointAxis::LinX, travel);
        joint
            .engine
            .set_motor_model(engine::JointAxis::LinX, engine::MotorModel::ForceBased);
        joint
            .engine
            .set_motor_position(engine::JointAxis::LinX, 0., spring, damper);
        joint
    }
    /// Sticks against turning until so many N m pull at it, and rubs with as many then:
    /// yarns in a rope, a tight hinge. Each axis by itself, so that a turn askew to all
    /// three takes up to 1.7 times as much.
    pub fn rubbing(mut self, moment: f64) -> Self {
        // As good as still, rad/s.
        const STILL: f64 = 0.01;
        for axis in [
            engine::JointAxis::AngX,
            engine::JointAxis::AngY,
            engine::JointAxis::AngZ,
        ] {
            self.engine
                .set_motor_model(axis, engine::MotorModel::ForceBased);
            self.engine.set_motor_velocity(axis, 0., moment / STILL);
            self.engine.set_motor_max_force(axis, moment);
        }
        self
    }
    /// Breaks above so many N and N m.
    pub fn breaking(self, force: f64, moment: f64) -> Self {
        Self {
            strength: [force, moment],
            ..self
        }
    }
    /// The same between the solver frames of the two bodies.
    pub(crate) fn about(&self, a: Vec3, b: Vec3) -> engine::GenericJoint {
        let mut joint = self.engine;
        for (frame, origin) in [(&mut joint.local_frame1, a), (&mut joint.local_frame2, b)] {
            frame.translation =
                engine::Vector::from_array(sub(frame.translation.to_array(), origin));
        }
        joint
    }
}
