//! Bodies on joints that something else moves, such as a person, an animal or a crane.
//! Each bone is a form on one of the frames of its owner. Each tick the frames come in,
//! and the solids of the bones go from where they were to where the frames are now.
use crate::params::StrandParams;
use crate::touch::{Form, Solid};
use glam::{DQuat, DVec3, Quat, Vec3A};

/// Where one joint of the owner is and how it is turned, in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub at: DVec3,
    pub turn: DQuat,
}
impl Default for Frame {
    fn default() -> Self {
        Self {
            at: DVec3::ZERO,
            turn: DQuat::IDENTITY,
        }
    }
}

/// One form of the body, fixed to a frame.
#[derive(Clone, Debug)]
pub struct Bone {
    /// Which of the frames.
    pub frame: usize,
    pub form: Form,
    /// Its middle and how it is turned, in the axes of the frame.
    pub at: DVec3,
    pub turn: DQuat,
    pub grip: f32,
}
impl Bone {
    /// Round all the way from `a` to `b`, in the axes of the frame, and `radius` thick
    /// on each side. Where the two are one place it is a ball.
    pub fn capsule(frame: usize, a: DVec3, b: DVec3, radius: f32, grip: f32) -> Self {
        let long = (b - a).length();
        if long < 1e-6 {
            return Self::ball(frame, 0.5 * (a + b), radius, grip);
        }
        Self {
            frame,
            form: Form::Capsule(radius, (0.5 * long) as f32),
            at: 0.5 * (a + b),
            turn: DQuat::from_rotation_arc(DVec3::Y, (b - a) / long),
            grip,
        }
    }
    pub fn ball(frame: usize, at: DVec3, radius: f32, grip: f32) -> Self {
        Self {
            frame,
            form: Form::Ball(radius),
            at,
            turn: DQuat::IDENTITY,
            grip,
        }
    }
    /// A box with half sides `half`.
    pub fn cuboid(frame: usize, at: DVec3, turn: DQuat, half: Vec3A, grip: f32) -> Self {
        Self {
            frame,
            form: Form::Box(half),
            at,
            turn,
            grip,
        }
    }
    /// Its middle and how it is turned in the world.
    fn pose(&self, frames: &[Frame]) -> (DVec3, DQuat) {
        let f = frames[self.frame];
        (f.at + f.turn * self.at, (f.turn * self.turn).normalize())
    }
}

/// The bones of one owner and their solids, one for each bone, in the same order.
/// After [`Rig::new`] nothing here asks for memory.
#[derive(Clone, Debug)]
pub struct Rig {
    bones: Vec<Bone>,
    /// Where each bone was at the last call.
    prev: Vec<Frame>,
    solids: Vec<Solid>,
    /// Whether it has been anywhere yet.
    snapped: bool,
    /// A bone that goes faster than this was put somewhere else, m/s.
    pub max_speed: f64,
}
impl Rig {
    pub fn new(bones: Vec<Bone>) -> Self {
        let solids = bones
            .iter()
            .map(|b| Solid {
                turn: b.turn,
                grip: b.grip,
                ..Solid::fixed(b.form.clone(), b.at)
            })
            .collect();
        Self {
            prev: vec![Frame::default(); bones.len()],
            bones,
            solids,
            snapped: false,
            max_speed: StrandParams::default().rig_max_speed,
        }
    }
    /// Puts all bones where `frames` say, at rest. For a start, or when the owner was
    /// put somewhere else.
    ///
    /// # Panics
    /// If a bone is on a frame that is not there.
    pub fn snap(&mut self, frames: &[Frame]) {
        for ((bone, prev), solid) in self.bones.iter().zip(&mut self.prev).zip(&mut self.solids) {
            let (at, turn) = bone.pose(frames);
            *prev = Frame { at, turn };
            set(solid, *prev, Vec3A::ZERO, Vec3A::ZERO);
        }
        self.snapped = true;
    }
    /// The solids for a tick of `dt` seconds in which the frames go to `frames`. They
    /// are told as they are when it begins, with the speed and spin that bring them
    /// there, so that [`Solid::go`] moves them on. A move faster than
    /// [`Rig::max_speed`] by any bone, or a tick without time, puts all of them there
    /// at rest.
    ///
    /// # Panics
    /// If a bone is on a frame that is not there.
    pub fn advance(&mut self, frames: &[Frame], dt: f32) -> &mut [Solid] {
        let most = self.max_speed * f64::from(dt);
        let goes = self.snapped
            && dt > 0.
            && self
                .bones
                .iter()
                .zip(&self.prev)
                .all(|(b, p)| b.pose(frames).0.distance(p.at) <= most);
        if !goes {
            self.snap(frames);
            return &mut self.solids;
        }
        let dt = f64::from(dt);
        for ((bone, prev), solid) in self.bones.iter().zip(&mut self.prev).zip(&mut self.solids) {
            let (at, turn) = bone.pose(frames);
            let turned = turn * prev.turn.inverse();
            // The shorter way around.
            let turned = if turned.w < 0. { -turned } else { turned };
            let speed = (at - prev.at) / dt;
            let spin = turned.to_scaled_axis() / dt;
            set(solid, *prev, speed.as_vec3a(), spin.as_vec3a());
            *prev = Frame { at, turn };
        }
        &mut self.solids
    }
    pub fn bones(&self) -> &[Bone] {
        &self.bones
    }
    pub fn solids(&self) -> &[Solid] {
        &self.solids
    }
    pub fn solids_mut(&mut self) -> &mut [Solid] {
        &mut self.solids
    }
    /// The middle of a bone and how it is turned when the frames are `frames`. A place
    /// in the world has the arm `turn.inverse() * (place - middle)` on it.
    ///
    /// # Panics
    /// If the bone or its frame is not there.
    pub fn bone_world_pose(&self, frames: &[Frame], bone: usize) -> (DVec3, DQuat) {
        self.bones[bone].pose(frames)
    }
}
/// Starts a tick of a solid.
fn set(solid: &mut Solid, pose: Frame, speed: Vec3A, spin: Vec3A) {
    (solid.at, solid.turn) = (pose.at, pose.turn);
    (solid.speed, solid.spin) = (speed, spin);
    (solid.push, solid.twist) = (Vec3A::ZERO, Vec3A::ZERO);
    (solid.slide, solid.roll) = (Vec3A::ZERO, Vec3A::ZERO);
    (solid.gone, solid.turned) = (Vec3A::ZERO, Quat::IDENTITY);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turned(angle: f64, x: f64) -> [Frame; 1] {
        [Frame {
            at: DVec3::new(x, 1., 0.),
            turn: DQuat::from_rotation_z(angle),
        }]
    }

    #[test]
    fn a_capsule_runs_from_one_end_to_the_other() {
        let ends = [
            (DVec3::new(0.1, 0.2, 0.3), DVec3::new(0.5, 0.2, 0.3)),
            (DVec3::new(0., 0.4, 0.), DVec3::new(0., -0.4, 0.)),
            (DVec3::new(-1., 0., 2.), DVec3::new(-0.7, 0.4, 2.)),
        ];
        for (a, b) in ends {
            let bone = Bone::capsule(0, a, b, 0.05, 0.3);
            let Form::Capsule(r, half) = bone.form else {
                panic!("a capsule");
            };
            assert_eq!(r, 0.05);
            let along = bone.turn * DVec3::Y * f64::from(half);
            assert!((bone.at - along - a).length() < 1e-6, "{a} {b}");
            assert!((bone.at + along - b).length() < 1e-6, "{a} {b}");
        }
        let dot = Bone::capsule(0, DVec3::ONE, DVec3::ONE, 0.1, 0.3);
        assert!(matches!(dot.form, Form::Ball(r) if r == 0.1));
        assert_eq!(dot.at, DVec3::ONE);
    }
    #[test]
    fn a_tick_goes_from_the_last_pose_to_this_one() {
        let bone = Bone::capsule(0, DVec3::ZERO, DVec3::X, 0.05, 0.3);
        let mut rig = Rig::new(vec![bone]);
        rig.snap(&turned(0., 0.));
        let dt = 1. / 60.;
        let (end, far) = (turned(0.1, 0.05), DVec3::new(0.05, 1., 0.));
        let from = rig.solids()[0].at;
        let s = &mut rig.advance(&end, dt)[0];
        assert_eq!(s.at, from);
        assert!((s.spin.z - 0.1 / dt).abs() < 1e-4, "{}", s.spin);
        s.go(dt);
        let (at, turn) = s.pose(DVec3::ZERO);
        let (to, face) = rig.bone_world_pose(&end, 0);
        assert!((at.as_dvec3() - to).length() < 1e-6, "{at} {to}");
        assert!(turn.angle_between(face.as_quat()) < 1e-4);
        assert!((to - far).length() < 0.51);
        // The next one starts where this one ended.
        let s = &rig.advance(&end, dt)[0];
        assert_eq!((s.at, s.gone), (to, Vec3A::ZERO));
        assert!(s.speed.length() < 1e-9 && s.spin.length() < 1e-6);
    }
    #[test]
    fn the_shorter_way_round_is_taken() {
        let mut rig = Rig::new(vec![Bone::ball(0, DVec3::ZERO, 0.1, 0.3)]);
        rig.snap(&turned(3.1, 0.));
        let spin = rig.advance(&turned(-3.1, 0.), 0.1)[0].spin;
        assert!(
            (spin.z - (std::f32::consts::TAU - 6.2) / 0.1).abs() < 1e-3,
            "{spin}"
        );
    }
    #[test]
    fn what_is_put_elsewhere_did_not_go_there() {
        let mut rig = Rig::new(vec![Bone::ball(0, DVec3::ZERO, 0.1, 0.3)]);
        // A first tick has nowhere to come from.
        let s = &rig.advance(&turned(0., 0.), 1. / 60.)[0];
        assert_eq!((s.at, s.speed), (DVec3::Y, Vec3A::ZERO));
        let s = &rig.advance(&turned(1., 1000.), 1. / 60.)[0];
        assert_eq!((s.at.x, s.speed, s.spin), (1000., Vec3A::ZERO, Vec3A::ZERO));
        // Without time there is no speed.
        for dt in [0., -1., f32::NAN] {
            let s = &rig.advance(&turned(1., 1000.5), dt)[0];
            assert_eq!(
                (s.at.x, s.speed, s.spin),
                (1000.5, Vec3A::ZERO, Vec3A::ZERO)
            );
        }
        // A fast move within the bound is a move.
        let s = &rig.advance(&turned(1., 1001.), 1. / 60.)[0];
        assert!((s.speed.x - 30.).abs() < 1e-3, "{}", s.speed);
    }
}
