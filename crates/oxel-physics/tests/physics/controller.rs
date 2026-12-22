use glam::{DQuat, DVec3};
use oxel_asset::Collider;
use oxel_character::{Character, Walker};
use oxel_physics::*;

#[test]
fn saved_dimensions_reject_invalid_values() {
    for value in ["-1.0", "0.0", "NaN", "inf"] {
        for field in ["radius", "height"] {
            let (radius, height) = if field == "radius" {
                (value, "0.8")
            } else {
                ("0.3", value)
            };
            let text = format!("(radius:{radius},height:{height})");
            let err = ron::from_str::<Capsule>(&text).unwrap_err().to_string();
            assert!(err.contains("positive and finite"), "{err}");
            let text = format!("(radius:{radius},height:{height},bottom:0.0)");
            let err = ron::from_str::<CreatureEnvelope>(&text)
                .unwrap_err()
                .to_string();
            assert!(err.contains("positive and finite"), "{err}");
        }
    }
    let err = ron::from_str::<CreatureEnvelope>("(radius:1.0,height:0.8,bottom:NaN)")
        .unwrap_err()
        .to_string();
    assert!(err.contains("bottom must be finite"), "{err}");
    let creature =
        CreatureEnvelope::from_bounds(DVec3::new(-0.3, 0.0, -1.0), DVec3::new(0.3, 0.8, 1.0))
            .unwrap();
    let walker = Walker::new_creature(creature, DVec3::ZERO, 0.0, 100.0);
    let text = ron::to_string(&walker).unwrap();
    assert_eq!(ron::from_str::<Walker>(&text).unwrap(), walker);
    let invalid = text.replace("height:0.8", "height:-0.8");
    assert_ne!(invalid, text);
    assert!(
        ron::from_str::<Walker>(&invalid)
            .unwrap_err()
            .to_string()
            .contains("positive and finite")
    );
}

#[test]
fn wide_clearance_does_not_overlap_below_its_feet() {
    let mut p = room();
    let clearance = Capsule {
        radius: 1.0,
        height: 0.6,
    };
    assert!(!p.overlaps_capsule(clearance, DVec3::Y * 0.02));
    assert!(p.overlaps_capsule(clearance, DVec3::Y * -0.02));
}

/// A 10 m floor with a wall at x = 2.
fn room() -> Physics {
    let mut p = Physics::new();
    p.add_box(
        DVec3::new(0.0, -0.1, 0.0),
        DQuat::IDENTITY,
        DVec3::new(5.0, 0.1, 5.0),
    );
    p.add_box(
        DVec3::new(2.2, 1.5, 0.0),
        DQuat::IDENTITY,
        DVec3::new(0.2, 1.5, 5.0),
    );
    p
}

const PLAYER: Capsule = Capsule {
    radius: 0.3,
    height: 1.8,
};

#[test]
fn walking_into_a_wall_stops_at_it() {
    let mut p = room();
    let mut feet = DVec3::ZERO;
    for _ in 0..120 {
        feet = p
            .move_character(PLAYER, feet, DVec3::new(0.1, 0.0, 0.0))
            .feet;
    }
    // The wall's face is at x = 2.0; the capsule's surface stops just short.
    assert!(
        feet.x < 2.0 - PLAYER.radius + 0.05 && feet.x > 1.5,
        "{feet}"
    );
}

#[test]
fn falling_lands_on_the_floor_and_is_grounded() {
    let mut p = room();
    let mut c = Character::new(PLAYER, DVec3::new(0.0, 1.0, 0.0));
    for _ in 0..60 {
        c.step(&mut p, DVec3::ZERO);
    }
    assert!(c.feet.y.abs() < 0.05, "{}", c.feet);
    assert!(c.grounded);
}

#[test]
fn steps_up_ledges_up_to_25_cm() {
    // (ledge height, climbs it)
    let cases = [
        (0.1, true),
        (0.2, true),
        (0.24, true),
        (0.3, false),
        (0.4, false),
        (1.0, false),
    ];
    for (h, climbs) in cases {
        let mut p = room();
        p.add_box(
            DVec3::new(0.0, h / 2.0, -2.0),
            DQuat::IDENTITY,
            DVec3::new(1.0, h / 2.0, 1.0),
        );
        let mut c = Character::new(PLAYER, DVec3::new(0.0, 0.5, 0.0));
        for _ in 0..50 {
            c.step(&mut p, DVec3::new(0.0, 0.0, -0.04));
        }
        let on_top = (c.feet.y - h).abs() < 0.05 && c.feet.z < -1.2;
        assert_eq!(on_top, climbs, "ledge {h}: {}", c.feet);
        assert!(c.grounded, "ledge {h}");
    }
}

#[test]
fn walks_off_ledges_and_falls() {
    let mut p = room();
    p.add_box(
        DVec3::new(0.0, 1.0, 0.0),
        DQuat::IDENTITY,
        DVec3::new(1.0, 1.0, 1.0),
    );
    let mut c = Character::new(PLAYER, DVec3::new(0.0, 2.0, 0.0));
    for _ in 0..90 {
        c.step(&mut p, DVec3::new(0.0, 0.0, -0.04));
    }
    assert!(c.feet.y.abs() < 0.05 && c.grounded, "{}", c.feet);
}

#[test]
fn sphere_casts_report_the_first_hit() {
    let mut p = room();
    let hit = p.sphere_cast(DVec3::new(0.0, 1.0, 0.0), DVec3::new(4.0, 1.0, 0.0), 0.2);
    // The sphere touches the wall face at x = 2.0 when its centre is at 1.8: 45% of the way.
    let t = hit.expect("hits the wall");
    assert!((t - 0.45).abs() < 1e-3, "{t}");
    assert!(
        p.sphere_cast(DVec3::new(0.0, 1.0, 0.0), DVec3::new(0.0, 1.0, 3.0), 0.2)
            .is_none()
    );
}

#[test]
fn casts_moving_away_from_or_along_a_wall_are_clear() {
    let mut p = room();
    // Touching the wall face (x = 2.0) and moving away.
    let touching = DVec3::new(1.8, 1.0, 0.0);
    let away = p.sphere_cast(touching, touching - DVec3::new(2.0, 0.0, 0.0), 0.2);
    assert_eq!(away, None);
    let into = p.sphere_cast(touching, touching + DVec3::new(1.0, 0.0, 0.0), 0.2);
    assert!(into.is_some_and(|t| t < 1e-3), "{into:?}");
    // A centimetre off it and moving along it.
    let near = DVec3::new(1.79, 1.0, 0.0);
    let along = p.sphere_cast(near, near + DVec3::new(0.0, 0.0, 3.0), 0.2);
    assert_eq!(along, None);
}

#[test]
fn hulls_collide_and_flat_ones_are_rounded_out() {
    let mut p = room();
    // A 1 m octahedron at the origin, turned and moved to (0, 0.5, -2).
    let points = [
        DVec3::X,
        DVec3::NEG_X,
        DVec3::Y,
        DVec3::NEG_Y,
        DVec3::Z,
        DVec3::NEG_Z,
    ]
    .map(|v| v * 0.5);
    let rot = DQuat::from_rotation_y(0.3);
    p.add_hull(DVec3::new(0.0, 0.5, -2.0), rot, &points)
        .expect("solid hull");
    assert!(p.overlaps_sphere(DVec3::new(0.0, 0.5, -2.0), 0.1));
    assert!(!p.overlaps_sphere(DVec3::new(0.0, 0.5, -2.7), 0.1));
    let hit = p.sphere_cast(DVec3::new(0.0, 0.5, 0.0), DVec3::new(0.0, 0.5, -4.0), 0.1);
    // Turned, the hull meets the ray with a face, a little behind where the
    // unturned vertex would be (1.4 m along) and well before the centre.
    let along = hit.expect("the cast hits the hull") * 4.0;
    assert!(along > 1.4 && along < 1.6, "{along}");
    // A slab hull 4 m wide across the room, its front face at z = -1.75.
    let mut p2 = room();
    let mut slab = Vec::new();
    for x in [-2.0, 2.0] {
        for y in [0.0, 2.0] {
            for z in [-2.25, -1.75] {
                slab.push(DVec3::new(x, y, z));
            }
        }
    }
    p2.add_hull(DVec3::ZERO, DQuat::IDENTITY, &slab)
        .expect("solid slab");
    let mut c = Character::new(PLAYER, DVec3::ZERO);
    for _ in 0..120 {
        c.step(&mut p2, DVec3::new(0.0, 0.0, -0.05));
    }
    assert!(
        !p2.overlaps_capsule(PLAYER, c.feet + DVec3::Y * 0.01),
        "{}",
        c.feet
    );
    let stop = -1.75 + PLAYER.radius;
    assert!(
        (c.feet.z - stop).abs() < 0.05,
        "stopped at the slab: {}",
        c.feet
    );
    // A flat square standing across the room collides as a thin slab.
    let mut p3 = room();
    let square = [
        DVec3::new(-2.0, 0.0, -1.0),
        DVec3::new(2.0, 0.0, -1.0),
        DVec3::new(2.0, 2.0, -1.0),
        DVec3::new(-2.0, 2.0, -1.0),
    ];
    p3.add_hull(DVec3::ZERO, DQuat::IDENTITY, &square)
        .expect("a flat square is rounded out");
    let mut c = Character::new(PLAYER, DVec3::ZERO);
    for _ in 0..120 {
        c.step(&mut p3, DVec3::new(0.0, 0.0, -0.1));
    }
    assert!(c.feet.z > -1.0, "walked through a flat part: {}", c.feet);
    let hit = p3.sphere_cast(DVec3::new(0.0, 1.0, 0.0), DVec3::new(0.0, 1.0, -2.0), 0.1);
    assert!(hit.is_some(), "a cast passed through a flat part");
    let line = [DVec3::ZERO, DVec3::X, DVec3::X * 2.0];
    assert!(matches!(
        p3.add_hull(DVec3::ZERO, DQuat::IDENTITY, &line),
        Err(PhysicsError::Hull(3))
    ));
}

#[test]
fn thin_walls_stop_characters_and_casts() {
    let mut p = room();
    // A 4 cm wall across the room at z = -1.
    p.add_box(
        DVec3::new(0.0, 1.0, -1.0),
        DQuat::IDENTITY,
        DVec3::new(2.0, 1.0, 0.02),
    );
    let mut c = Character::new(PLAYER, DVec3::ZERO);
    for _ in 0..120 {
        // 10 cm a tick: faster than walking.
        c.step(&mut p, DVec3::new(0.0, 0.0, -0.1));
    }
    assert!(c.feet.z > -1.0 + 0.02, "{}", c.feet);
    let hit = p.sphere_cast(DVec3::new(0.0, 1.0, 0.0), DVec3::new(0.0, 1.0, -3.0), 0.2);
    assert!(hit.is_some_and(|t| t < 1.0 / 3.0), "{hit:?}");
}

#[test]
fn walking_on_flat_ground_keeps_the_feet_level() {
    let mut p = room();
    let mut c = Character::new(PLAYER, DVec3::ZERO);
    for i in 0..200 {
        let a = f64::from(i) * 0.05;
        c.step(
            &mut p,
            DVec3::new(glam_cos(a) * 0.06, 0.0, glam_sin(a) * 0.06),
        );
        assert!(c.feet.y.abs() < 0.025, "tick {i}: {}", c.feet);
    }
}

#[test]
fn overlap_queries() {
    let mut p = room();
    // The wall's face is at x = 2.0.
    assert!(p.overlaps_sphere(DVec3::new(1.85, 1.0, 0.0), 0.2));
    assert!(!p.overlaps_sphere(DVec3::new(1.75, 1.0, 0.0), 0.2));
    assert!(p.overlaps_capsule(PLAYER, DVec3::new(1.8, 0.1, 0.0)));
    assert!(!p.overlaps_capsule(PLAYER, DVec3::new(1.0, 0.1, 0.0)));
    // Into the floor.
    assert!(p.overlaps_capsule(PLAYER, DVec3::new(1.0, -0.1, 0.0)));
}

#[test]
fn results_are_repeatable() {
    let run = || {
        let mut p = room();
        let mut c = Character::new(PLAYER, DVec3::new(0.3, 0.5, 0.2));
        for i in 0..200 {
            let a = f64::from(i) * 0.1;
            c.step(
                &mut p,
                DVec3::new(glam_cos(a) * 0.08, 0.0, glam_sin(a) * 0.08),
            );
        }
        c
    };
    assert_eq!(run(), run());
}

fn glam_sin(a: f64) -> f64 {
    DQuat::from_rotation_z(a).z * 2.0 * DQuat::from_rotation_z(a).w
}

fn glam_cos(a: f64) -> f64 {
    let q = DQuat::from_rotation_z(a);
    q.w * q.w - q.z * q.z
}

#[test]
fn model_colliders_are_placed_turned_and_scaled() {
    use std::f64::consts::FRAC_PI_2;

    use glam::{Quat, Vec3};

    let probe = Capsule {
        radius: 0.05,
        height: 0.2,
    };
    // A unit box 1 m along +x, and a unit cube hull at the origin.
    let colliders = [
        Collider::Box {
            center: Vec3::X,
            rot: Quat::IDENTITY,
            half: Vec3::splat(0.5),
        },
        Collider::Hull {
            points: [-0.5f32, 0.5]
                .iter()
                .flat_map(|&x| [-0.5f32, 0.5].map(|y| (x, y)))
                .flat_map(|(x, y)| [-0.5f32, 0.5].map(|z| Vec3::new(x, y, z)))
                .collect(),
        },
    ];
    let mut p = Physics::new();
    // A quarter turn left turns +x into -z; doubled, the box is centred
    // 2 m along -z from the placement, 1 m across, and the hull is 1 m across.
    let at = DVec3::new(10.0, 5.0, 0.0);
    p.add_colliders(&colliders, at, DQuat::from_rotation_y(FRAC_PI_2), 2.0)
        .expect("colliders");
    let cases = [
        ("box centre", DVec3::new(10.0, 4.9, -2.0), true),
        (
            "inside the doubled box",
            DVec3::new(10.85, 4.9, -2.85),
            true,
        ),
        (
            "outside the doubled box",
            DVec3::new(11.1, 4.9, -2.0),
            false,
        ),
        (
            "where the box would be unturned",
            DVec3::new(12.0, 4.9, 0.0),
            false,
        ),
        (
            "where the box would be turned the other way",
            DVec3::new(10.0, 4.9, 2.0),
            false,
        ),
        (
            "inside the doubled hull",
            DVec3::new(10.85, 4.9, 0.85),
            true,
        ),
        (
            "outside the doubled hull",
            DVec3::new(11.1, 4.9, 0.0),
            false,
        ),
    ];
    for (name, feet, want) in cases {
        assert_eq!(p.overlaps_capsule(probe, feet), want, "{name} at {feet}");
    }
    for scale in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        let err = p.add_colliders(&colliders, at, DQuat::IDENTITY, scale);
        assert!(matches!(err, Err(PhysicsError::Scale(_))), "scale {scale}");
    }
}
