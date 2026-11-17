//! Creature movement setup, independent of the existing demo scenarios.
use oxel_asset::AnimId;
use oxel_core::glam::DVec3;
use oxel_physics::{CreatureEnvelope, Gait, Walker};

use crate::assets;

/// Makes the yard wolf walker from its full authored rest bounds.
/// Returns `None` if the body has invalid or empty bounds.
pub fn yard_wolf(feet: DVec3, yaw: f64) -> Option<Walker> {
    let set = assets::asset_set();
    let body = &set.bodies[assets::body::YARD_WOLF.0 as usize];
    Some(Walker::new_creature(
        CreatureEnvelope::from_body(body)?,
        feet,
        yaw,
        100.0,
    ))
}

/// Authored quadruped clips for the shared navigation follower.
/// Pass `Walker::animation_gait` when selecting a clip outside that follower.
pub fn clips(gait: Gait) -> AnimId {
    match gait {
        Gait::Idle => assets::anim::YARD_WOLF_IDLE,
        Gait::Walk => assets::anim::YARD_WOLF_WALK,
        Gait::Run | Gait::Sprint => assets::anim::YARD_WOLF_RUN,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_physics::{Gaits, Physics, Stride};

    #[test]
    fn authored_creature_bounds_and_gait_clips() {
        let set = assets::asset_set();
        let body = &set.bodies[assets::body::YARD_WOLF.0 as usize];
        let mut walker = yard_wolf(DVec3::Y * 0.02, 0.0).unwrap();
        let clearance = walker.body.capsule;
        for position in &body.levels[0].positions {
            let p = DVec3::from_array(position.map(f64::from));
            assert!(p.x * p.x + p.z * p.z <= clearance.radius * clearance.radius + 1e-10);
            let y = walker.creature.unwrap().model_origin(walker.body.feet).y + p.y;
            assert!(
                y >= walker.body.feet.y - 1e-8 && y <= walker.body.feet.y + clearance.height + 1e-8
            );
        }
        let mut physics = Physics::new();
        physics.add_box(
            DVec3::new(0.0, -0.1, 0.0),
            oxel_core::glam::DQuat::IDENTITY,
            DVec3::new(20.0, 0.1, 20.0),
        );
        for walk_held in [true, false] {
            walker.step(
                &mut physics,
                &Stride {
                    forward: true,
                    walk_held,
                    ..Stride::default()
                },
                &Gaits::default(),
                0.1,
            );
            assert_eq!(
                clips(walker.animation_gait()),
                if walk_held {
                    assets::anim::YARD_WOLF_WALK
                } else {
                    assets::anim::YARD_WOLF_RUN
                }
            );
        }
        walker.rig.toggle();
        for _ in 0..12 {
            walker.step(&mut physics, &Stride::default(), &Gaits::default(), 0.1);
        }
        walker.request_turn(std::f64::consts::PI);
        walker.step(&mut physics, &Stride::default(), &Gaits::default(), 0.1);
        assert!(walker.turning.is_some());
        assert_eq!(clips(walker.animation_gait()), assets::anim::YARD_WOLF_WALK);
    }
}
