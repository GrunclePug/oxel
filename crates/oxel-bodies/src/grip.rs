//! Hands: how somebody that others move holds one of the bodies here.
//!
//! The engine ties the body to the stand-in of whoever holds it, with springs that pull no
//! harder than arms do. So its weight, its drag over the ground and what it runs into come
//! back to them like any other touch, see [`crate::guest`].
use crate::yard::Entry;
use oxel_systems::math::*;
use oxel_systems::{Quat, Slot, Vec3};
use rapier3d_f64::prelude as engine;

/// What somebody holds, and how.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grip {
    pub body: Slot,
    /// Where they hold it, in the axes of its solid.
    pub at: Vec3,
    /// Where that place is to be, from the centre of mass of whoever holds it, in the axes
    /// of the world, m.
    pub to: Vec3,
    /// How the body is to lie. None if it may turn in their hands as it likes.
    pub turn: Option<Quat>,
    /// The most that they lift with, N.
    pub lift: f64,
    /// The most that they push and pull with along each axis of the ground, N.
    pub push: f64,
    /// The most that they turn it with, N m.
    pub twist: f64,
    /// Whether both still run into each other. What lies in the arms does not.
    pub meets: bool,
}
/// So far from where it is to be it gets all that the arms have, m and rad.
const GIVES: [f64; 2] = [0.06, 0.3];
/// Marks a joint that is somebody's hands.
const MARK: u128 = 0x6861_6e64;

/// The two hands are so far from the middle between them, m.
const APART: f64 = 0.15;

/// Where hands pull at a rod as it goes now, from its centre of mass in its axes, and how
/// hard, N in the axes of the world. What turns it is one hand against the other.
pub(crate) fn pulls(
    world: &engine::PhysicsWorld,
    rod: engine::RigidBodyHandle,
) -> impl Iterator<Item = (Vec3, Vec3)> {
    let all = world.impulse_joints.attached_joints(rod);
    let own = all.filter(move |(_, _, _, joint)| is_grip(joint) && joint.body2() == rod);
    own.flat_map(move |(_, _, _, joint)| {
        let data = &joint.data;
        let ends = [
            (joint.body1(), data.local_frame1),
            (joint.body2(), data.local_frame2),
        ];
        let [one, two] = ends.map(|(body, frame)| {
            let body = &world.bodies[body];
            let place = body.position() * frame;
            (
                place,
                body.velocity_at_point(place.translation),
                body.angvel(),
            )
        });
        // The springs of the engine at the end of its step, from which it takes them too.
        let spring = |from: usize, off: engine::Vector, fast: engine::Vector| -> Vec3 {
            let (off, fast) = (off.to_array(), fast.to_array());
            std::array::from_fn(|k| {
                let motor = &data.motors[from + k];
                let force = motor.stiffness * off[k] + motor.damping * fast[k];
                force.clamp(-motor.max_force, motor.max_force)
            })
        };
        let force = spring(0, one.0.translation - two.0.translation, one.1 - two.1);
        let askew = (one.0.rotation * two.0.rotation.inverse()).to_scaled_axis();
        let moment = spring(3, askew, one.2 - two.2);
        let along = rotate(world.bodies[rod].rotation().to_array(), Y);
        let pair = scale(cross(moment, along), 0.5 / APART);
        let at = data.local_frame2.translation.to_array();
        [1., -1.].map(|side| {
            (
                add(at, [0., side * APART, 0.]),
                add(scale(force, 0.5), scale(pair, side)),
            )
        })
    })
}
pub(crate) fn is_grip(joint: &engine::ImpulseJoint) -> bool {
    joint.data.user_data == MARK
}

type Ends = [engine::RigidBodyHandle; 2];
pub(crate) struct Hands {
    pub grip: Grip,
    /// The bubble in which both are, and what ties them there.
    joint: Option<(u32, Ends, engine::ImpulseJointHandle)>,
}
impl Hands {
    pub fn new(grip: Grip) -> Self {
        Self { grip, joint: None }
    }
    /// The bubble that has its joint.
    pub fn home(&self) -> Option<u32> {
        self.joint.map(|j| j.0)
    }
    /// Take the joint out of the bubble in which it is.
    pub fn open(&mut self, world: &mut engine::PhysicsWorld) {
        if let Some((_, [_, body], joint)) = self.joint.take()
            && world.remove_impulse_joint(joint).is_some()
            && world.bodies.contains(body)
        {
            world.wake_up(body, true);
        }
    }
    /// Before the steps of a tick: tie both together as the hands go now.
    pub fn close(
        &mut self,
        name: u32,
        world: &mut engine::PhysicsWorld,
        (stand, entry): (engine::RigidBodyHandle, &Entry),
    ) {
        let joint = self.joint(world.bodies[stand].rotation(), entry);
        let ends = [stand, entry.handle];
        ends.into_iter().for_each(|end| world.wake_up(end, true));
        if let Some((home, own, handle)) = self.joint
            && (home, own) == (name, ends)
            && let Some(old) = world.impulse_joints.get_mut(handle, true)
        {
            old.data = joint;
            return;
        }
        // Whatever it was in, that has gone with one of its ends.
        let handle = world.insert_impulse_joint(stand, entry.handle, joint);
        self.joint = Some((name, ends, handle));
    }
    fn joint(&self, holder: &engine::Rotation, entry: &Entry) -> engine::GenericJoint {
        let Grip {
            at,
            to,
            turn,
            lift,
            push,
            twist,
            meets,
            ..
        } = self.grip;
        let v = engine::Vector::from_array;
        // Both frames have the axes of the world once the body lies as it should.
        let own = holder.inverse();
        let lies = turn.map_or(engine::Rotation::IDENTITY, |t| {
            engine::Rotation::from_array(t).inverse()
        });
        let mut joint = engine::GenericJoint::new(engine::JointAxesMask::empty());
        joint.user_data = MARK;
        joint
            .set_local_frame1(engine::Pose::from_parts(own * v(to), own))
            .set_local_frame2(engine::Pose::from_parts(v(sub(at, entry.com)), lies))
            .set_contacts_enabled(meets);
        let mut spring = |axes: [engine::JointAxis; 3], most: Vec3, gives: f64, heavy: f64| {
            for (axis, most) in axes.into_iter().zip(most) {
                let stiff = most / gives;
                joint.set_motor_model(axis, engine::MotorModel::ForceBased);
                joint.set_motor_position(axis, 0., stiff, 2. * (stiff * heavy).sqrt());
                joint.set_motor_max_force(axis, most);
            }
        };
        use engine::JointAxis::{AngX, AngY, AngZ, LinX, LinY, LinZ};
        let mass = entry.weight.mass();
        spring([LinX, LinY, LinZ], [push, lift, push], GIVES[0], mass);
        if turn.is_some() {
            let inertia = entry.weight.principal_inertia().max_element();
            spring([AngX, AngY, AngZ], [twist; 3], GIVES[1], inertia);
        }
        joint
    }
}
