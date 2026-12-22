//! Manual release measurements; clocks never enter simulation decisions.

use super::*;
use std::time::Instant;

/// Original full rebuild, retained as an independent ordering reference.
fn rebuild_reference(physics: &mut Physics) {
    physics.query_tree = BroadPhaseBvh::new();
    let params = &physics.world.integration_parameters;
    for (handle, collider) in physics
        .world
        .colliders
        .iter()
        .filter(|(_, c)| c.is_enabled())
    {
        physics.query_tree.set_aabb(
            params,
            handle,
            collider.compute_broad_phase_aabb(params, &physics.world.bodies),
        );
    }
    physics.query_tree.update(
        params,
        &physics.world.colliders,
        &physics.world.bodies,
        &[],
        &[],
        &mut Vec::new(),
    );
}

#[test]
fn cached_prefix_preserves_fresh_query_order() {
    let mut cached = Physics::new();
    let mut fresh = Physics::new();
    let capsule = Capsule {
        radius: 0.3,
        height: 1.8,
    };
    let mut door = oxel_world::Door::new(
        oxel_world::Hinge {
            pos: DVec3::new(1.0, 0.0, 0.0),
            yaw: 0.0,
            swing: 90.0,
        },
        DVec3::new(1.0, 2.0, 0.1),
    );
    for frame in 0..120 {
        door.open = f64::from(frame % 60) / 60.0;
        for physics in [&mut cached, &mut fresh] {
            if frame == 0 || frame == 40 {
                // Static insertions both before and after the first mover.
                physics.add_box(
                    DVec3::new(0.0, -0.1, 0.0),
                    DQuat::IDENTITY,
                    DVec3::new(5.0, 0.1, 5.0),
                );
            }
            if frame == 60 {
                physics.remove_door(EntityKey(1));
            }
            physics.set_door(EntityKey(1), &door);
            physics.set_hit_capsule(EntityKey(2), capsule, DVec3::new(2.0, 0.0, 1.0));
            if frame == 80 {
                physics.follow(DVec3::new(2048.0, 0.0, 0.0));
            }
            physics.world.step();
        }
        cached.rebuild_queries();
        rebuild_reference(&mut fresh);
        cached.synced = true;
        fresh.synced = true;
        for x in -4..5 {
            let feet = DVec3::new(f64::from(x) / 2.0, 0.0, 0.1);
            let a = cached.move_character(capsule, feet, DVec3::new(0.1, -0.1, -0.2));
            let b = fresh.move_character(capsule, feet, DVec3::new(0.1, -0.1, -0.2));
            assert_eq!(a.feet, b.feet, "frame {frame}, x {x}");
            assert_eq!(a.grounded, b.grounded);
            assert_eq!(
                cached.sphere_cast(feet, feet - DVec3::Z, 0.2),
                fresh.sphere_cast(feet, feet - DVec3::Z, 0.2)
            );
        }
    }
}

#[test]
#[ignore = "manual release query rebuild measurement on a quiet machine"]
#[expect(
    clippy::disallowed_methods,
    reason = "measurement only, never simulation"
)]
fn moving_query_tree_cost() {
    for count in [64, 256, 1024] {
        for baseline in [true, false] {
            for moving in [0, 1, 8] {
                let mut physics = Physics::new();
                // Touching tiles exercise pair generation as well as insertion.
                for i in 0..count {
                    physics.add_box(
                        DVec3::new(f64::from(i % 32), -0.1, f64::from(i / 32)),
                        DQuat::IDENTITY,
                        DVec3::new(0.5, 0.1, 0.5),
                    );
                }
                for key in 1..moving {
                    physics.set_hit_capsule(
                        EntityKey(key),
                        Capsule {
                            radius: 0.3,
                            height: 1.8,
                        },
                        DVec3::ZERO,
                    );
                }
                physics.sync();
                let mut door = oxel_world::Door::new(
                    oxel_world::Hinge {
                        pos: DVec3::ZERO,
                        yaw: 0.0,
                        swing: 90.0,
                    },
                    DVec3::new(1.0, 2.0, 0.1),
                );
                let mut rebuild = Vec::new();
                let mut tick = Vec::new();
                for frame in 0..1320 {
                    let start = Instant::now();
                    let mut rebuild_time = 0.0;
                    for key in 0..moving {
                        if key == 0 {
                            door.open = f64::from(frame % 60) / 60.0;
                            physics.set_door(EntityKey(key), &door);
                        } else {
                            physics.set_hit_capsule(
                                EntityKey(key),
                                Capsule {
                                    radius: 0.3,
                                    height: 1.8,
                                },
                                DVec3::new(
                                    f64::from(u32::try_from(key).unwrap()),
                                    0.0,
                                    f64::from(frame) / 60.0,
                                ),
                            );
                        }
                        physics.world.step();
                        // Isolate query-tree work from Rapier's pipeline step.
                        let query_start = Instant::now();
                        if baseline {
                            rebuild_reference(&mut physics);
                        } else {
                            physics.rebuild_queries();
                        }
                        rebuild_time += query_start.elapsed().as_secs_f64() * 1000.0;
                        physics.synced = true;
                    }
                    physics.step();
                    if frame >= 120 {
                        tick.push(start.elapsed().as_secs_f64() * 1000.0);
                        rebuild.push(rebuild_time);
                    }
                    std::hint::black_box(&physics.query_tree);
                }
                for (stage, mut samples) in [("rebuild", rebuild), ("tick", tick)] {
                    samples.sort_by(f64::total_cmp);
                    println!(
                        "baseline={baseline} tiles={count} moving={moving} {stage} ms mean={:.6} p95={:.6} p99={:.6} max={:.6}",
                        samples.iter().sum::<f64>() / 1200.0,
                        samples[1140],
                        samples[1188],
                        samples[1199]
                    );
                    if !baseline && count <= 256 && stage == "rebuild" {
                        assert!(
                            samples[1199] <= 0.25,
                            "query rebuild budget exceeded: {} ms",
                            samples[1199]
                        );
                    }
                }
            }
        }
    }
}
