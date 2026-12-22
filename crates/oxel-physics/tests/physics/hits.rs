use glam::DQuat;
use glam::DVec3;
use oxel_character::Character;
use oxel_core::EntityKey;

use oxel_physics::*;

#[test]
fn multi_shape_queries_projectiles_exclusion_and_removal() {
    let key = EntityKey(42);
    let sphere = Capsule {
        radius: 0.25,
        height: 0.5,
    };
    let shapes = [
        (sphere, DVec3::new(0.0, 0.5, -1.0)),
        (sphere, DVec3::new(0.0, 0.5, 1.0)),
    ];
    let mut p = Physics::new();
    p.set_hit_capsules(key, &shapes);
    for z in [-1.0, 1.0] {
        let from = DVec3::new(-2.0, 0.75, z);
        let to = DVec3::new(2.0, 0.75, z);
        assert_eq!(
            p.ray_cast(from, DVec3::X, 4.0, HitFilter::CHARACTERS)
                .unwrap()
                .target,
            Target::Character(key)
        );
        assert!(
            p.ray_cast(from, DVec3::X, 4.0, HitFilter::CHARACTERS.excluding(key))
                .is_none()
        );
        assert!(
            p.shape_cast(
                Probe::Sphere(0.1),
                from,
                to,
                HitFilter::CHARACTERS.excluding(key)
            )
            .is_none()
        );
        let mut arrow = oxel_combat::Projectile::new(
            from,
            DVec3::X * 240.0,
            1,
            oxel_combat::Payload { amount: 10, tag: 0 },
        );
        arrow.gravity_scale = 0.0;
        assert_eq!(
            arrow.step(&mut p, EntityKey(99)).unwrap().hit.target,
            Target::Character(key)
        );
    }
    assert_eq!(p.hit_capsules().collect::<Vec<_>>(), [key]);
    assert!(p.remove_hit_capsule(key));
    for (_, feet) in shapes {
        assert!(
            p.ray_cast(
                feet + DVec3::Y * 0.25 - DVec3::X * 2.0,
                DVec3::X,
                4.0,
                HitFilter::CHARACTERS
            )
            .is_none()
        );
    }
    assert!(!p.remove_hit_capsule(key));
    p.set_hit_capsules(key, &shapes);
    p.set_hit_capsule(key, sphere, shapes[0].1);
    assert!(
        p.ray_cast(
            DVec3::new(-2.0, 0.75, 1.0),
            DVec3::X,
            4.0,
            HitFilter::CHARACTERS
        )
        .is_none()
    );
    p.set_hit_capsules(key, &[]);
    assert_eq!(p.hit_capsules().count(), 0);
}

const BODY: Capsule = Capsule {
    radius: 0.3,
    height: 1.8,
};

/// A floor, a wall across -Z whose near face is at z = -6, and three
/// characters: 1 at the origin (the caster), 2 three metres ahead, 3 five
/// metres ahead.
fn yard() -> Physics {
    let mut p = Physics::new();
    p.add_box(
        DVec3::new(0.0, -0.1, 0.0),
        DQuat::IDENTITY,
        DVec3::new(20.0, 0.1, 20.0),
    );
    p.add_box(
        DVec3::new(0.0, 1.5, -6.5),
        DQuat::IDENTITY,
        DVec3::new(5.0, 1.5, 0.5),
    );
    for (key, z) in [(1, 0.0), (2, -3.0), (3, -5.0)] {
        p.set_hit_capsule(EntityKey(key), BODY, DVec3::new(0.0, 0.0, z));
    }
    p
}

const CHEST: DVec3 = DVec3::new(0.0, 1.2, 0.0);
const AHEAD: DVec3 = DVec3::NEG_Z;
const ME: EntityKey = EntityKey(1);

#[test]
fn rays_hit_the_nearest_character_and_ignore_the_caster() {
    let mut p = yard();
    let hit = p
        .ray_cast(CHEST, AHEAD, 50.0, HitFilter::ALL.excluding(ME))
        .expect("hits 2");
    assert_eq!(hit.target, Target::Character(EntityKey(2)));
    // Capsule 2's front is at z = -3 + 0.3.
    assert!((hit.distance - 2.7).abs() < 1e-9, "{hit:?}");
    assert!((hit.point - DVec3::new(0.0, 1.2, -2.7)).length() < 1e-9);
    assert!((hit.normal - DVec3::Z).length() < 1e-9, "{hit:?}");
    // Without the exclusion, the ray starts inside the caster.
    let own = p
        .ray_cast(CHEST, AHEAD, 50.0, HitFilter::ALL)
        .expect("hits 1");
    assert_eq!((own.target, own.distance), (Target::Character(ME), 0.0));
}

#[test]
fn rays_stop_at_a_wall_in_front() {
    let mut p = yard();
    // 2 and 3 step aside; a fourth stands behind the wall.
    p.remove_hit_capsule(EntityKey(2));
    assert!(!p.remove_hit_capsule(EntityKey(2)));
    p.set_hit_capsule(EntityKey(3), BODY, DVec3::new(4.0, 0.0, -2.0));
    p.set_hit_capsule(EntityKey(4), BODY, DVec3::new(0.0, 0.0, -8.0));
    let hit = p
        .ray_cast(CHEST, AHEAD, 50.0, HitFilter::ALL.excluding(ME))
        .expect("hits the wall");
    assert_eq!(hit.target, Target::World);
    assert!((hit.distance - 6.0).abs() < 1e-9, "{hit:?}");
    let chars = p.ray_cast(CHEST, AHEAD, 50.0, HitFilter::CHARACTERS.excluding(ME));
    assert_eq!(
        chars.map(|h| h.target),
        Some(Target::Character(EntityKey(4)))
    );
    assert_eq!(
        p.ray_cast(CHEST, AHEAD, 5.0, HitFilter::ALL.excluding(ME)),
        None
    );
    assert_eq!(
        p.hit_capsules().collect::<Vec<_>>(),
        [ME, EntityKey(3), EntityKey(4)]
    );
}

#[test]
fn moved_capsules_are_hit_where_they_are_now() {
    let mut p = yard();
    p.set_hit_capsule(EntityKey(2), BODY, DVec3::new(3.0, 0.0, -3.0));
    let hit = p.ray_cast(CHEST, AHEAD, 50.0, HitFilter::CHARACTERS.excluding(ME));
    assert_eq!(hit.map(|h| h.target), Some(Target::Character(EntityKey(3))));
}

#[test]
fn all_hits_sort_by_distance_then_key() {
    let mut p = yard();
    // 3 and 5 stand side by side, either side of the ray's line, so the
    // ray enters both at the same distance.
    p.set_hit_capsule(EntityKey(3), BODY, DVec3::new(-0.2, 0.0, -5.0));
    p.set_hit_capsule(EntityKey(5), BODY, DVec3::new(0.2, 0.0, -5.0));
    let all = p.ray_cast_all(CHEST, AHEAD, 50.0, HitFilter::ALL.excluding(ME));
    let targets: Vec<_> = all.iter().map(|h| h.target).collect();
    assert_eq!(
        targets,
        [
            Target::Character(EntityKey(2)),
            Target::Character(EntityKey(3)),
            Target::Character(EntityKey(5)),
            Target::World,
        ]
    );
    assert_eq!(all[1].distance, all[2].distance, "a tie broken by key");
    assert!(all.windows(2).all(|w| w[0].distance <= w[1].distance));
    // Spawned in the other order, the result is the same.
    let mut q = Physics::new();
    q.add_box(
        DVec3::new(0.0, 1.5, -6.5),
        DQuat::IDENTITY,
        DVec3::new(5.0, 1.5, 0.5),
    );
    q.add_box(
        DVec3::new(0.0, -0.1, 0.0),
        DQuat::IDENTITY,
        DVec3::new(20.0, 0.1, 20.0),
    );
    for (key, x, z) in [
        (5, 0.2, -5.0),
        (3, -0.2, -5.0),
        (2, 0.0, -3.0),
        (1, 0.0, 0.0),
    ] {
        q.set_hit_capsule(EntityKey(key), BODY, DVec3::new(x, 0.0, z));
    }
    assert_eq!(
        q.ray_cast_all(CHEST, AHEAD, 50.0, HitFilter::ALL.excluding(ME)),
        all
    );
    // A sphere touching both side by side reports both at one distance, 3 first.
    p.remove_hit_capsule(EntityKey(2));
    let spheres = p.shape_cast_all(
        Probe::Sphere(0.2),
        CHEST,
        CHEST + AHEAD * 10.0,
        HitFilter::CHARACTERS.excluding(ME),
    );
    let keys: Vec<_> = spheres.iter().map(|h| h.target).collect();
    assert_eq!(
        keys,
        [
            Target::Character(EntityKey(3)),
            Target::Character(EntityKey(5))
        ]
    );
    assert!(
        (spheres[0].distance - spheres[1].distance).abs() < 1e-6,
        "{spheres:?}"
    );
}

#[test]
fn shape_casts_hit_the_nearest_ignore_the_caster_and_stop_at_walls() {
    let mut p = yard();
    let to = CHEST + AHEAD * 10.0;
    let others = HitFilter::ALL.excluding(ME);
    let probes = [
        Probe::Sphere(0.25),
        Probe::Capsule {
            a: DVec3::new(-0.5, 0.0, 0.0),
            b: DVec3::new(0.5, 0.0, 0.0),
            radius: 0.25,
        },
    ];
    for probe in probes {
        let hit = p.shape_cast(probe, CHEST, to, others).expect("hits 2");
        assert_eq!(hit.target, Target::Character(EntityKey(2)), "{probe:?}");
        // The probe's front (0.25) touches 2's front (z = -2.7).
        assert!((hit.distance - 2.45).abs() < 1e-6, "{probe:?}: {hit:?}");
        assert!((hit.point.z + 2.7).abs() < 1e-6, "{probe:?}: {hit:?}");
        let all = p.shape_cast_all(probe, CHEST, to, others);
        let targets: Vec<_> = all.iter().map(|h| h.target).collect();
        assert_eq!(
            targets,
            [
                Target::Character(EntityKey(2)),
                Target::Character(EntityKey(3)),
                Target::World,
            ],
            "{probe:?}"
        );
        // The caster's own capsule surrounds the start: only an exclusion skips it.
        let own = p
            .shape_cast(probe, CHEST, to, HitFilter::ALL)
            .expect("hits 1");
        assert_eq!((own.target, own.distance), (Target::Character(ME), 0.0));
        // The world only: the wall at z = -6.
        let wall = p
            .shape_cast(probe, CHEST, to, HitFilter::WORLD)
            .expect("wall");
        assert_eq!(wall.target, Target::World);
        assert!((wall.distance - 5.75).abs() < 1e-6, "{probe:?}: {wall:?}");
    }
    // With only a character behind the wall, the wall in front stops the cast.
    let mut q = yard();
    q.remove_hit_capsule(EntityKey(2));
    q.remove_hit_capsule(EntityKey(3));
    q.set_hit_capsule(EntityKey(4), BODY, DVec3::new(0.0, 0.0, -8.0));
    for probe in probes {
        let hit = q
            .shape_cast(probe, CHEST, to, others)
            .expect("hits the wall");
        assert_eq!(hit.target, Target::World, "{probe:?}: {hit:?}");
        assert!((hit.distance - 5.75).abs() < 1e-6, "{probe:?}: {hit:?}");
        let behind = q.shape_cast(probe, CHEST, to, HitFilter::CHARACTERS.excluding(ME));
        assert_eq!(
            behind.map(|h| h.target),
            Some(Target::Character(EntityKey(4))),
            "{probe:?}"
        );
    }
    // A short cast stops before anything.
    assert_eq!(
        p.shape_cast(Probe::Sphere(0.25), CHEST, CHEST + AHEAD, others),
        None
    );
}

#[test]
fn hit_capsules_do_not_block_walking_or_cameras() {
    let mut p = yard();
    // Walk straight through 2's capsule.
    let mut c = Character::new(BODY, DVec3::new(0.0, 0.0, -1.0));
    for _ in 0..60 {
        c.step(&mut p, DVec3::new(0.0, 0.0, -0.05));
        c.place_hit_capsule(&mut p, ME);
    }
    assert!(c.feet.z < -3.5, "{}", c.feet);
    assert!(!p.overlaps_capsule(BODY, DVec3::new(0.0, 0.1, -3.0)));
    assert_eq!(
        p.sphere_cast(CHEST, CHEST + AHEAD * 4.0, 0.2),
        None,
        "the camera boom ignores characters"
    );
    // The capsule followed the walker.
    let hit = p.ray_cast(
        DVec3::new(3.0, 1.0, c.feet.z),
        DVec3::NEG_X,
        10.0,
        HitFilter::CHARACTERS,
    );
    assert_eq!(hit.map(|h| h.target), Some(Target::Character(ME)));
}

#[test]
fn queries_repeat_exactly() {
    let run = || {
        let mut p = yard();
        let mut out = Vec::new();
        for i in 0..20 {
            let a = f64::from(i) * 0.05 - 0.5;
            let dir = DVec3::new(oxel_core::libm::sin(a), 0.0, -oxel_core::libm::cos(a));
            out.extend(p.ray_cast_all(CHEST, dir, 30.0, HitFilter::ALL.excluding(ME)));
            out.extend(p.shape_cast_all(
                Probe::Sphere(0.3),
                CHEST,
                CHEST + dir * 30.0,
                HitFilter::ALL,
            ));
        }
        out
    };
    assert_eq!(run(), run());
}

#[test]
fn hostile_sight_checks_world_occlusion() {
    use oxel_core::Tick;
    use oxel_npc::hostile::{Hostile, Senses, View};
    let mut physics = yard();
    let senses = Senses {
        range: 20.0,
        half_angle: 60.0,
        hearing: 10.0,
        cadence: 1,
        memory_ticks: 60,
    };
    for (point, seen) in [
        (DVec3::new(0.0, 1.2, -3.0), true),
        (DVec3::new(0.0, 1.2, -8.0), false),
        (DVec3::new(5.0, 1.2, 0.0), false),
    ] {
        let mut h = Hostile::new(DVec3::ZERO);
        h.perceive(
            &senses,
            &View {
                tick: Tick(0),
                key: ME,
                eyes: CHEST,
                forward: AHEAD,
                target: Some((EntityKey(9), point)),
            },
            &[],
            |a, b| {
                physics
                    .ray_cast(
                        a,
                        (b - a).normalize_or_zero(),
                        a.distance(b),
                        HitFilter::WORLD,
                    )
                    .is_none()
            },
        );
        assert_eq!(h.visible, seen);
    }
}
