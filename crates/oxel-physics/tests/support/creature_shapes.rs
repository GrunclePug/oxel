//! Compare controller shapes for long-bodied creatures. Timing is diagnostic only.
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

#[path = "creature_world.rs"]
mod creature_world;
use creature_world::world;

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
