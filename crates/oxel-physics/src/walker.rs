//! A walking player (SPEC 5.13): movement relative to the camera, the body's
//! heading in each mode, and the camera rig placed against the physics world.

use glam::DVec3;
use oxel_core::{CameraMode, CameraState, PlayerRig, TICK_DT, libm, turn_toward};
use serde::Serialize;

use crate::{Capsule, Character, Physics};

/// One tick of walking input, as a game reads it from its actions.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stride {
    /// Look change in radians: (yaw, pitch); positive yaw turns left, positive pitch looks up.
    pub look: [f64; 2],
    /// Switch between first and third person.
    pub toggle: bool,
    /// Walk forward.
    pub forward: bool,
    /// Walk backward.
    pub back: bool,
    /// Step left.
    pub left: bool,
    /// Step right.
    pub right: bool,
}

/// A capsule character, the camera rig that holds its look, and its heading.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Walker {
    /// The body.
    pub body: Character,
    /// The camera rig; its yaw and pitch are the look.
    pub rig: PlayerRig,
    /// The body's heading about +Y, in radians (0 faces -Z).
    pub facing: f64,
}

impl Walker {
    /// A walker standing at `feet`, looking along `yaw` and `pitch` (radians).
    pub fn new(capsule: Capsule, feet: DVec3, yaw: f64, pitch: f64) -> Self {
        let mut rig = PlayerRig::default();
        rig.look(yaw, pitch);
        Self {
            body: Character::new(capsule, feet),
            rig,
            facing: yaw,
        }
    }

    /// Steps one tick: turns the look, walks at `speed` m/s relative to the
    /// camera's yaw, turns the body (with the look in first person, toward the
    /// walk by at most `turn` radians in third person), and returns the camera.
    pub fn step(
        &mut self,
        physics: &mut Physics,
        stride: &Stride,
        speed: f64,
        turn: f64,
    ) -> CameraState {
        self.rig.look(stride.look[0], stride.look[1]);
        if stride.toggle {
            self.rig.toggle();
        }
        // Yaw 0 looks along -Z.
        let yaw = self.rig.yaw();
        let forward = DVec3::new(-libm::sin(yaw), 0.0, -libm::cos(yaw));
        let right = DVec3::new(libm::cos(yaw), 0.0, -libm::sin(yaw));
        let mut wish = DVec3::ZERO;
        for (held, dir) in [
            (stride.forward, forward),
            (stride.back, -forward),
            (stride.right, right),
            (stride.left, -right),
        ] {
            if held {
                wish += dir;
            }
        }
        self.body
            .step(physics, wish.normalize_or_zero() * speed * TICK_DT);
        self.facing = match self.rig.mode() {
            CameraMode::FirstPerson => yaw,
            CameraMode::ThirdPerson if wish != DVec3::ZERO => {
                turn_toward(self.facing, libm::atan2(-wish.x, -wish.z), turn)
            }
            CameraMode::ThirdPerson => self.facing,
        };
        self.rig.update(self.body.feet, |from, to, r| {
            physics.sphere_cast(from, to, r)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::FRAC_1_SQRT_2;

    use oxel_core::camera::BLEND_TICKS;

    use super::*;

    fn floor() -> Physics {
        let mut p = Physics::new();
        p.add_box(
            DVec3::new(0.0, -0.1, 0.0),
            glam::DQuat::IDENTITY,
            DVec3::new(20.0, 0.1, 20.0),
        );
        p
    }

    const BODY: Capsule = Capsule {
        radius: 0.3,
        height: 1.8,
    };

    #[test]
    fn walks_relative_to_the_look_and_faces_it_in_first_person() {
        let mut p = floor();
        // Looking a quarter turn left: forward is -X.
        let mut w = Walker::new(BODY, DVec3::ZERO, std::f64::consts::FRAC_PI_2, 0.0);
        let walk = Stride {
            forward: true,
            ..Stride::default()
        };
        for _ in 0..60 {
            w.step(&mut p, &walk, 3.0, 0.1);
        }
        assert!((w.body.feet.x + 3.0).abs() < 0.05, "{}", w.body.feet);
        assert!(w.body.feet.z.abs() < 0.01, "{}", w.body.feet);
        assert_eq!(w.facing, w.rig.yaw());
    }

    #[test]
    fn third_person_turns_the_body_toward_the_walk_at_a_capped_rate() {
        let mut p = floor();
        let mut w = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0);
        let toggle = Stride {
            toggle: true,
            ..Stride::default()
        };
        w.step(&mut p, &toggle, 3.0, 0.1);
        // Step right: the body should turn toward -pi/2, 0.1 rad a tick.
        let right = Stride {
            right: true,
            ..Stride::default()
        };
        w.step(&mut p, &right, 3.0, 0.1);
        assert!((w.facing + 0.1).abs() < 1e-12, "{}", w.facing);
        for _ in 0..30 {
            w.step(&mut p, &right, 3.0, 0.1);
        }
        assert!(
            (w.facing + std::f64::consts::FRAC_PI_2).abs() < 1e-9,
            "{}",
            w.facing
        );
        // Standing still keeps the heading.
        w.step(&mut p, &Stride::default(), 3.0, 0.1);
        assert!((w.facing + std::f64::consts::FRAC_PI_2).abs() < 1e-9);
        assert_eq!(w.rig.yaw(), 0.0, "the look stays where it was");
    }

    #[test]
    fn opposite_keys_cancel() {
        let mut p = floor();
        let mut w = Walker::new(BODY, DVec3::ZERO, 0.3, 0.0);
        let both = Stride {
            forward: true,
            back: true,
            left: true,
            right: true,
            ..Stride::default()
        };
        for _ in 0..30 {
            w.step(&mut p, &both, 3.0, 0.1);
        }
        assert!(
            w.body.feet.x.abs() < 1e-9 && w.body.feet.z.abs() < 1e-9,
            "{}",
            w.body.feet
        );
    }

    #[test]
    fn diagonal_walking_keeps_the_speed() {
        let mut p = floor();
        let mut w = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0);
        let diagonal = Stride {
            forward: true,
            right: true,
            ..Stride::default()
        };
        for _ in 0..60 {
            w.step(&mut p, &diagonal, 3.0, 0.1);
        }
        let flat = DVec3::new(w.body.feet.x, 0.0, w.body.feet.z);
        assert!((flat.length() - 3.0).abs() < 0.05, "{}", w.body.feet);
        assert!((w.body.feet.x - flat.length() * FRAC_1_SQRT_2).abs() < 1e-9);
        assert!((w.body.feet.z + flat.length() * FRAC_1_SQRT_2).abs() < 1e-9);
    }

    #[test]
    fn first_person_puts_the_camera_at_the_eyes() {
        let mut p = floor();
        let mut w = Walker::new(BODY, DVec3::new(1.0, 0.0, 2.0), 0.4, -0.2);
        let camera = w.step(&mut p, &Stride::default(), 3.0, 0.1);
        assert_eq!(camera.pos, w.body.feet + DVec3::Y * w.rig.first.eye_height);
        assert_eq!((camera.yaw, camera.pitch), (0.4, -0.2));
    }

    #[test]
    fn the_boom_stops_short_of_a_wall_behind() {
        // Looking along -Z, the third-person camera swings out behind, to +Z.
        let toggle = Stride {
            toggle: true,
            ..Stride::default()
        };
        let mut ends = Vec::new();
        for wall in [false, true] {
            let mut p = floor();
            if wall {
                // Its near face is 1 m behind the feet.
                p.add_box(
                    DVec3::new(0.0, 1.5, 1.2),
                    glam::DQuat::IDENTITY,
                    DVec3::new(5.0, 1.5, 0.2),
                );
            }
            let mut w = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0);
            let mut camera = w.step(&mut p, &toggle, 3.0, 0.1);
            for _ in 0..15 {
                camera = w.step(&mut p, &Stride::default(), 3.0, 0.1);
            }
            ends.push(camera.pos.z);
        }
        let radius = PlayerRig::default().third.radius;
        assert!(
            ends[0] > 2.5,
            "an open floor gives the full boom: {}",
            ends[0]
        );
        assert!(
            ends[1] > 0.0 && ends[1] <= 1.0 - radius + 1e-6,
            "the wall stops the boom: {}",
            ends[1]
        );
    }

    #[test]
    fn the_body_follows_the_mode_the_camera_shows() {
        let mut p = floor();
        let mut w = Walker::new(BODY, DVec3::ZERO, 0.0, 0.0);
        let step_right = |toggle| Stride {
            toggle,
            right: true,
            ..Stride::default()
        };
        // The toggle tick still faces the look: the mode changes inside the
        // camera update, after the body has turned.
        w.step(&mut p, &step_right(true), 3.0, 0.1);
        assert_eq!(w.facing, 0.0);
        w.step(&mut p, &step_right(false), 3.0, 0.1);
        assert!(
            (w.facing + 0.1).abs() < 1e-12,
            "third person turns: {}",
            w.facing
        );
        for _ in 0..BLEND_TICKS {
            w.step(&mut p, &step_right(false), 3.0, 0.1);
        }
        // Back to first person: while the boom shrinks over the blend the
        // camera still shows third person, so the body keeps turning toward
        // the walk; once the camera is at the eyes, it faces the look.
        let before = w.facing;
        // The toggle tick is the first of the blend's ticks.
        w.step(&mut p, &step_right(true), 3.0, 0.1);
        for tick in 1..BLEND_TICKS {
            assert_eq!(w.rig.mode(), CameraMode::ThirdPerson, "blend tick {tick}");
            w.step(&mut p, &step_right(false), 3.0, 0.1);
        }
        assert!(
            w.facing < before,
            "kept turning toward the walk: {before} -> {}",
            w.facing
        );
        assert_eq!(w.rig.mode(), CameraMode::FirstPerson);
        w.step(&mut p, &step_right(false), 3.0, 0.1);
        assert_eq!(w.facing, w.rig.yaw());
    }
}
