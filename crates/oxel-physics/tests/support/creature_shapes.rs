//! Reproducible controller experiment for WP-0094. Timing is diagnostic only.
use super::*;

fn candidates(length: f64, height: f64, width: f64) -> Vec<(&'static str, SharedShape)> {
    let r = oxel_core::libm::sqrt(width * width / 4.0 + length * length / 16.0);
    let half = height / 2.0;
    let horizontal_radius = oxel_core::libm::sqrt(width * width + height * height) / 2.0;
    let envelope = oxel_core::libm::sqrt(length * length + width * width) / 2.0;
    vec![
        (
            "horizontal",
            SharedShape::capsule_z(length / 2.0, horizontal_radius),
        ),
        (
            "fore-hind",
            SharedShape::compound(vec![
                (
                    Pose::from_translation(DVec3::Z * length / 4.0),
                    SharedShape::capsule_y(half, r),
                ),
                (
                    Pose::from_translation(-DVec3::Z * length / 4.0),
                    SharedShape::capsule_y(half, r),
                ),
            ]),
        ),
        ("upright", SharedShape::capsule_y(height / 2.0, envelope)),
        ("cylinder", SharedShape::cylinder(height / 2.0, envelope)),
    ]
}

fn world(slope: bool, step: bool) -> Physics {
    let mut p = Physics::new();
    p.add_box(
        DVec3::new(0.0, -0.1, 0.0),
        DQuat::IDENTITY,
        DVec3::new(8.0, 0.1, 12.0),
    );
    if step {
        p.add_box(
            DVec3::new(0.0, 0.075, -5.0),
            DQuat::IDENTITY,
            DVec3::new(8.0, 0.075, 3.0),
        );
    }
    if slope {
        let angle = 20.0_f64.to_radians();
        p.add_box(
            DVec3::new(0.0, oxel_core::libm::sin(angle) * 3.0 - 0.1, -5.0),
            DQuat::from_rotation_x(angle),
            DVec3::new(8.0, 0.1, 3.0),
        );
    }
    p.sync();
    p
}

#[expect(
    clippy::disallowed_methods,
    reason = "explicit diagnostic profiling; timing never affects controller input or state"
)]
fn run(p: &Physics, shape: &SharedShape) -> (DVec3, f64) {
    let bottom = shape.compute_local_aabb().half_extents().y;
    let mut center = DVec3::Y * (bottom + 0.02);
    let mut fall = 0.0;
    let now = std::time::Instant::now();
    for _ in 0..180 {
        fall -= GRAVITY * DT;
        let movement = p.controller.move_shape(
            DT,
            &p.queries(world_only()),
            &**shape,
            &Pose::from_translation(center),
            DVec3::new(0.0, fall * DT, -2.0 * DT),
            |_| {},
        );
        center += movement.translation;
        if movement.grounded {
            fall = 0.0;
        }
    }
    (
        center - DVec3::Y * bottom,
        now.elapsed().as_secs_f64() * 1e6 / 180.0,
    )
}

#[test]
#[ignore = "diagnostic shape sweep; run explicitly with --ignored --nocapture"]
fn creature_shape_options() {
    for length in [0.8, 1.6, 2.5] {
        for height in [0.6, 1.0] {
            let width = 0.4;
            for (name, shape) in candidates(length, height, width) {
                let mut corners = 0;
                // Move corners a micrometre inward to avoid boundary rounding.
                for x in [-width / 2.0 + 1e-6, width / 2.0 - 1e-6] {
                    for y in [-height / 2.0 + 1e-6, height / 2.0 - 1e-6] {
                        for z in [-length / 2.0 + 1e-6, length / 2.0 - 1e-6] {
                            corners += u32::from(shape.contains_local_point(DVec3::new(x, y, z)));
                        }
                    }
                }
                let lift = shape.compute_local_aabb().half_extents().y - height / 2.0;
                let (flat, cost) = run(&world(false, false), &shape);
                let (step, _) = run(&world(false, true), &shape);
                let (slope, _) = run(&world(true, false), &shape);
                println!(
                    "{name} length={length} height={height} corners={corners}/8 lift={lift:.4} flat={flat:.4} step={step:.4} slope={slope:.4} us/tick={cost:.2}"
                );
                assert!(flat.is_finite() && step.is_finite() && slope.is_finite());
                assert_eq!(corners, 8, "{name} must cover the measured rest envelope");
                if name == "cylinder" {
                    assert_eq!(corners, 8);
                    assert!(step.z < -5.0 && step.y > 0.15, "step: {step}");
                    assert!(slope.z < -4.0 && slope.y > 0.5, "slope: {slope}");
                }
            }
        }
    }
}

fn creature(length: f64, height: f64) -> (Walker, DVec3, DVec3) {
    // Deliberately off-centre head/tail and width, with a nonzero authored floor.
    let min = DVec3::new(-0.17, 0.08, -length * 0.6);
    let max = DVec3::new(0.29, height + 0.23, length * 0.4);
    let envelope = CreatureEnvelope::from_bounds(min, max).unwrap();
    (
        Walker::new_creature(envelope, DVec3::Y * 0.02, 0.0, 100.0),
        min,
        max,
    )
}

fn step(w: &mut Walker, p: &mut Physics, moving: bool, running: bool) {
    w.step(
        p,
        &Stride {
            forward: moving,
            walk_held: !running,
            ..Stride::default()
        },
        &Gaits {
            walk: 2.0,
            run: 3.0,
            ..Gaits::default()
        },
        0.1,
    );
}

fn corners(w: &Walker, min: DVec3, max: DVec3) -> Vec<DVec3> {
    let origin = w.creature.unwrap().model_origin(w.body.feet);
    let rotation = DQuat::from_rotation_y(w.facing);
    let mut result = Vec::new();
    for x in [min.x, max.x] {
        for y in [min.y, max.y] {
            for z in [min.z, max.z] {
                result.push(origin + rotation * DVec3::new(x, y, z));
            }
        }
    }
    result
}

#[test]
fn creature_production_walk_run_slopes_and_steps() {
    for length in [0.8, 1.6, 2.5] {
        for height in [0.6, 1.0] {
            for running in [false, true] {
                for slope in [false, true] {
                    let mut p = world(slope, !slope);
                    let (mut w, _, _) = creature(length, height);
                    let mut peak: f64 = 0.0;
                    for _ in 0..180 {
                        step(&mut w, &mut p, true, running);
                        peak = peak.max(w.body.feet.y);
                    }
                    assert!(
                        w.body.feet.z < -4.0,
                        "length={length} height={height} run={running} slope={slope}: {:?}",
                        w.body
                    );
                    assert!(
                        peak > if slope { 0.5 } else { 0.15 },
                        "peak={peak} {:?}",
                        w.body
                    );
                }
            }
        }
    }
}

#[test]
fn creature_rest_bounds_clear_walls_and_turn_in_fitting_corridor() {
    for length in [0.8, 1.6, 2.5] {
        for height in [0.6, 1.0] {
            let mut p = world(false, false);
            let (mut w, min, max) = creature(length, height);
            let r = w.body.capsule.radius;
            p.add_box(
                DVec3::new(-0.1, 2.0, -4.0),
                DQuat::IDENTITY,
                DVec3::new(0.1, 2.0, 12.0),
            );
            w.body.feet.x = r + 0.025;
            for _ in 0..60 {
                step(&mut w, &mut p, true, false);
                assert!(corners(&w, min, max).iter().all(|p| p.x >= 0.0));
            }
            w.rig.toggle();
            for _ in 0..12 {
                step(&mut w, &mut p, false, false);
            }
            w.request_turn(std::f64::consts::PI);
            for _ in 0..130 {
                step(&mut w, &mut p, false, false);
                assert!(corners(&w, min, max).iter().all(|p| p.x >= 0.0));
            }
            assert!((w.facing - std::f64::consts::PI).abs() < 1e-8);
            if 2.0 * r < 1.95 {
                let mut p = world(false, false);
                for x in [-1.1, 1.1] {
                    p.add_box(
                        DVec3::new(x, 2.0, 0.0),
                        DQuat::IDENTITY,
                        DVec3::new(0.1, 2.0, 12.0),
                    );
                }
                w.body.feet = DVec3::Y * 0.02;
                w.request_turn(0.0);
                for _ in 0..130 {
                    step(&mut w, &mut p, false, false);
                    assert!(corners(&w, min, max).iter().all(|p| p.x.abs() <= 1.0));
                }
                assert!(w.facing.abs() < 1e-8);
            } else {
                let mut p = world(false, false);
                for x in [-2.0, 2.0] {
                    p.add_box(
                        DVec3::new(x, 2.0, -5.0),
                        DQuat::IDENTITY,
                        DVec3::new(1.0, 2.0, 3.0),
                    );
                }
                w.body.feet = DVec3::Y * 0.02;
                w.rig.look(-w.rig.yaw(), 0.0);
                for _ in 0..180 {
                    step(&mut w, &mut p, true, false);
                }
                assert!(
                    w.body.feet.z > -2.0,
                    "oversized creature entered: {:?}",
                    w.body
                );
            }
        }
    }
}

#[test]
fn creature_walking_and_turning_serialization_continues_exactly() {
    for turning in [false, true] {
        let run = || {
            let mut p = world(false, false);
            let (mut w, _, _) = creature(2.5, 1.0);
            if turning {
                w.rig.toggle();
            }
            for _ in 0..5 {
                step(&mut w, &mut p, !turning, false);
            }
            if turning {
                for _ in 0..12 {
                    step(&mut w, &mut p, false, false);
                }
                w.request_turn(std::f64::consts::PI);
            }
            for _ in 0..23 {
                step(&mut w, &mut p, !turning, false);
            }
            if turning {
                assert!(w.turning.is_some());
            } else {
                assert_eq!(w.gait, Gait::Walk);
            }
            let saved = ron::to_string(&w).unwrap();
            let mut loaded: Walker = ron::from_str(&saved).unwrap();
            let mut p2 = world(false, false);
            let mut dump = String::new();
            for _ in 0..150 {
                step(&mut w, &mut p, !turning, false);
                step(&mut loaded, &mut p2, !turning, false);
                assert_eq!(w, loaded);
                dump.push_str(&ron::to_string(&w).unwrap());
                if turning && w.turning.is_some() {
                    assert_eq!(w.animation_gait(), Gait::Walk);
                }
            }
            dump
        };
        assert_eq!(run(), run());
    }
}

#[test]
fn creature_envelope_covers_offset_bounds_at_every_heading() {
    for width in [0.2, 0.8, 1.4] {
        for bottom in [-0.3, 0.0, 0.4] {
            let min = DVec3::new(-width * 0.3, bottom, -1.7);
            let max = DVec3::new(width * 0.7, bottom + 1.4, 0.8);
            let envelope = CreatureEnvelope::from_bounds(min, max).unwrap();
            let mut w = Walker::new_creature(envelope, DVec3::Y * 0.02, 0.0, 100.0);
            for degrees in 0..360 {
                w.facing = f64::from(degrees).to_radians();
                for p in corners(&w, min, max) {
                    assert!(DVec3::new(p.x, 0.0, p.z).length() <= w.body.capsule.radius + 1e-12);
                    assert!(
                        p.y >= w.body.feet.y - 1e-12
                            && p.y <= w.body.feet.y + w.body.capsule.height + 1e-12
                    );
                }
            }
        }
    }
    assert!(CreatureEnvelope::from_bounds(DVec3::ZERO, DVec3::ZERO).is_none());
    assert!(CreatureEnvelope::from_bounds(DVec3::ZERO, DVec3::splat(f64::INFINITY)).is_none());
}
