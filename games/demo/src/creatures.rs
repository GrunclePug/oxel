//! Creature movement setup, independent of the existing demo scenarios.
use oxel_asset::AnimId;
use oxel_character::{Gait, Walker};
use oxel_combat::{Swing, SwingArc, SwingTiming};
use oxel_core::glam::DVec3;
use oxel_physics::{Capsule, CreatureEnvelope, Physics};

use crate::assets;

/// Immutable lunge timing comes from the validated clip; combat stats belong here.
pub fn lunge() -> Swing {
    static TIMING: std::sync::LazyLock<SwingTiming> = std::sync::LazyLock::new(|| {
        let set = &crate::ASSETS;
        let clip = &set.anims[assets::anim::YARD_WOLF_LUNGE.0 as usize];
        let strikes: Vec<_> = clip
            .events
            .iter()
            .filter(|(_, name)| name == "strike")
            .collect();
        assert_eq!(strikes.len(), 1, "combat lunge has exactly one strike");
        let startup = strikes[0].0;
        SwingTiming {
            startup,
            active: 3,
            recovery: clip.length - startup - 3,
        }
    });
    Swing::new(
        *TIMING,
        SwingArc {
            pivot: DVec3::new(0.0, 0.65, -0.5),
            start: DVec3::new(0.2, 0.0, -1.0),
            end: DVec3::new(-0.2, 0.0, -1.0),
            reach: 1.5,
            radius: 0.18,
        },
    )
}

/// Stable tail-to-head capsules cover the authored long body, independent of pose.
pub fn place_hits(walker: &Walker, physics: &mut Physics, key: oxel_core::EntityKey) {
    let rot = oxel_core::glam::DQuat::from_rotation_y(walker.facing);
    let shapes = [-0.65, 0.0, 0.65].map(|z| {
        (
            Capsule {
                radius: 0.38,
                height: 1.05,
            },
            walker.body.feet + rot * DVec3::new(0.0, 0.0, z),
        )
    });
    physics.set_hit_capsules(key, &shapes);
}

/// Makes the yard wolf walker from its full authored rest bounds.
/// Returns `None` if the body has invalid or empty bounds.
pub fn yard_wolf(feet: DVec3, yaw: f64) -> Option<Walker> {
    static ENVELOPE: std::sync::LazyLock<Option<CreatureEnvelope>> =
        std::sync::LazyLock::new(|| {
            let set = &crate::ASSETS;
            CreatureEnvelope::from_body(&set.bodies[assets::body::YARD_WOLF.0 as usize])
        });
    Some(Walker::new_creature((*ENVELOPE)?, feet, yaw, 100.0))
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
    use oxel_character::{Gaits, Stride};
    use oxel_physics::Physics;

    #[test]
    fn clip_strike_drives_damage_once_and_excludes_every_self_shape() {
        use oxel_combat::{Damages, Health};
        use oxel_core::Sim;
        let mut sim = Sim::new(17);
        let (_, attacker) = sim.spawn((Health::new(100),));
        let (_, target) = sim.spawn((Health::new(100),));
        let walker = yard_wolf(DVec3::ZERO, 0.0).unwrap();
        let mut physics = Physics::new();
        place_hits(&walker, &mut physics, attacker);
        physics.set_hit_capsules(
            target,
            &[
                (
                    Capsule {
                        radius: 0.3,
                        height: 1.8,
                    },
                    DVec3::new(0.0, 0.0, -1.4),
                ),
                (
                    Capsule {
                        radius: 0.3,
                        height: 1.8,
                    },
                    DVec3::new(0.0, 0.0, -1.5),
                ),
            ],
        );
        let mut swing = lunge();
        let set = &crate::ASSETS;
        let clip = &set.anims[assets::anim::YARD_WOLF_LUNGE.0 as usize];
        let strike = clip
            .events
            .iter()
            .find(|(_, name)| name == "strike")
            .unwrap()
            .0;
        let mut damages = Damages::new();
        for elapsed in 0..swing.timing.total() {
            let hits = swing.step(&mut physics, attacker, walker.body.feet, 0.0);
            if elapsed < strike {
                assert!(hits.is_empty());
            }
            if elapsed == strike {
                assert_eq!(
                    hits.iter().map(|hit| hit.target).collect::<Vec<_>>(),
                    [target]
                );
            }
            for hit in hits {
                damages.push(hit.target, Some(attacker), 10);
            }
            damages.apply(&mut sim);
        }
        assert_eq!(swing.hit, [target]);
        for (key, hp) in [(attacker, 100), (target, 90)] {
            assert_eq!(
                sim.world
                    .get::<&Health>(sim.entity(key).unwrap())
                    .unwrap()
                    .current,
                hp
            );
        }
        // Head and rear body are independently hittable, then all disappear.
        for z in [-0.65, 0.65] {
            let hit = physics
                .ray_cast(
                    DVec3::new(-2.0, 0.7, z),
                    DVec3::X,
                    4.0,
                    oxel_physics::HitFilter::CHARACTERS.excluding(target),
                )
                .unwrap();
            assert_eq!(hit.target, oxel_physics::Target::Character(attacker));
            let mut arrow = oxel_combat::Projectile::new(
                DVec3::new(-2.0, 0.7, z),
                DVec3::X * 240.0,
                60,
                oxel_combat::Payload { amount: 25, tag: 0 },
            );
            arrow.source = Some(target);
            arrow.gravity_scale = 0.0;
            let hit = arrow.step(&mut physics, target).unwrap();
            assert_eq!(hit.hit.target, oxel_physics::Target::Character(attacker));
        }
        physics.remove_hit_capsule(attacker);
        assert!(
            physics
                .ray_cast(
                    DVec3::new(-2.0, 0.7, 0.65),
                    DVec3::X,
                    4.0,
                    oxel_physics::HitFilter::CHARACTERS.excluding(target)
                )
                .is_none()
        );
    }

    #[test]
    fn authored_creature_bounds_and_gait_clips() {
        let set = &crate::ASSETS;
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
