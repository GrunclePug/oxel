//! Modular halls: build diagnostics, real capsule traversal, nav paths and captures.
use oxel_asset::building::BuildingPose;
use oxel_core::glam::{DQuat, DVec3};
use oxel_demo::assets;

fn pose() -> BuildingPose {
    BuildingPose {
        origin: DVec3::new(16.0, 0.0, 16.0),
        rotation: DQuat::IDENTITY,
    }
}

#[test]
fn village_hall_blends_at_doorway_and_deck_stays_outdoors() {
    use oxel_core::{Indoors, Sim};
    let mut sim = Sim::new(0);
    let mut physics = oxel_physics::Physics::new();
    oxel_demo::village::spawn(&mut sim, &mut physics);
    let origin = DVec3::new(32.0 * oxel_core::CHUNK_SIZE + 44.0, 0.0, 40.0);
    // Real village doorway at local z=-4: fixed samples across its 1 m band.
    for (z, expected) in [
        (-4.6, 0.0),
        (-4.25, 0.15625),
        (-4.0, 0.5),
        (-3.75, 0.84375),
        (-3.4, 1.0),
        (-0.6, 1.0),
        (-0.25, 0.84375),
        (0.0, 0.5),
        (0.25, 0.15625),
        (0.6, 0.0),
    ] {
        let indoors = Indoors::at(&sim, origin + DVec3::new(0.0, 1.6, z));
        assert!(
            (indoors.weight - expected).abs() < 1e-10,
            "z={z}: {}",
            indoors.weight
        );
    }
    for z in [4.0, 4.22, 6.0, 7.9] {
        assert_eq!(
            Indoors::at(&sim, origin + DVec3::new(0.0, 3.6, z)).weight,
            0.0
        );
    }
}

#[test]
fn room_bounds_transform_all_corners() {
    let bounds = [[-1.0, 0.0, -2.0], [3.0, 4.0, 5.0]];
    let origin = DVec3::new(7.0, 8.0, 9.0);
    for turns in 0..4 {
        let pose = BuildingPose::on_platform(origin, DQuat::IDENTITY, turns);
        let [lo, hi] = pose.bounds(bounds);
        let a = origin + oxel_asset::building::turn(DVec3::from_array(bounds[0]), turns);
        let b = origin + oxel_asset::building::turn(DVec3::from_array(bounds[1]), turns);
        assert!(lo.distance(a.min(b)) < 1e-12);
        assert!(hi.distance(a.max(b)) < 1e-12);
    }
    let tilt = DQuat::from_rotation_arc(DVec3::Y, DVec3::new(-0.1, 1.0, 0.2).normalize());
    let pose = BuildingPose::on_platform(origin, tilt, 1);
    let [lo, hi] = pose.bounds(bounds);
    for x in [-1.0, 3.0] {
        for y in [0.0, 4.0] {
            for z in [-2.0, 5.0] {
                let p = origin + pose.rotation * DVec3::new(x, y, z);
                assert!(p.cmpge(lo).all() && p.cmple(hi).all());
            }
        }
    }
}

#[test]
fn modular_stairs_and_doorway_are_walkable() {
    let assets = assets::asset_set();
    let hall = &assets.buildings[oxel_demo::assets::building::HALL.0 as usize];
    let mut physics = oxel_physics::Physics::new();
    physics.add_building(hall, &assets, pose()).unwrap();
    let capsule = oxel_physics::Capsule {
        radius: 0.3,
        height: 1.8,
    };
    let mut walker =
        oxel_physics::Character::new(capsule, pose().origin + DVec3::new(0.0, 0.03, -3.5));
    for _ in 0..150 {
        walker.step(&mut physics, DVec3::new(0.0, 0.0, 0.075));
    }
    assert!(walker.feet.z > 22.0, "stuck at {:?}", walker.feet);
    assert!(
        (walker.feet.y - 2.0).abs() < 0.08,
        "did not climb: {:?}",
        walker.feet
    );
    assert!(walker.grounded);
    for _ in 0..120 {
        walker.step(&mut physics, DVec3::new(0.0, 0.0, -0.075));
    }
    assert!(
        walker.feet.z < 15.5 && walker.feet.y.abs() < 0.08,
        "descent snag: {:?}",
        walker.feet
    );
    // Start outside the doorway, with a supporting approach floor.
    physics.add_box(
        DVec3::new(16.0, -0.1, 11.0),
        DQuat::IDENTITY,
        DVec3::new(2.0, 0.1, 1.0),
    );
    let mut walker = oxel_physics::Character::new(capsule, DVec3::new(16.0, 0.03, 10.5));
    for _ in 0..70 {
        walker.step(&mut physics, DVec3::new(0.0, 0.0, 0.05));
    }
    assert!(walker.feet.z > 13.8, "doorway snag: {:?}", walker.feet);
}

#[test]
fn navigation_crosses_modular_stairs_between_rooms() {
    use oxel_nav::{Config, Filter, Geometry, NavMesh, build_tile};
    let assets = assets::asset_set();
    let hall = &assets.buildings[assets::building::HALL.0 as usize];
    let mut geometry = Geometry::new();
    geometry.add_building(hall, &assets, pose());
    let cfg = Config::default();
    let mut nav = NavMesh::new(&cfg);
    for coord in geometry.tiles(&cfg) {
        nav.add_tile(build_tile(&geometry.tile_input(coord, &cfg), &cfg).unwrap());
    }
    let path = nav
        .path(
            DVec3::new(16.0, 0.0, 13.0),
            DVec3::new(16.0, 2.0, 23.0),
            &Filter::walking(),
        )
        .unwrap();
    assert!(path.corridor.complete, "upper room unreachable");
    assert!(
        path.waypoints
            .last()
            .unwrap()
            .pos
            .distance(DVec3::new(16.0, 2.0, 23.0))
            < 0.3
    );
}

#[test]
fn blueprint_errors_identify_the_offending_line() {
    let bad = include_str!("../assets/building/hall.ron")
        .replace("piece: \"stairs\"", "piece: \"missing\"");
    let sources: Vec<_> = assets::SOURCES
        .iter()
        .map(|&(p, t)| {
            (
                p,
                if p == "building/hall.ron" {
                    bad.as_str()
                } else {
                    t
                },
            )
        })
        .collect();
    let e = oxel_asset::library::validate_with(&sources, assets::BINARIES).unwrap_err();
    assert!(
        e.0.iter().any(|e| e.file == "building/hall.ron"
            && e.line == 5
            && e.message.contains("does not exist")),
        "{e}"
    );
    let bad = include_str!("../assets/building/hall.ron").replace(
        "(piece: \"doorway\", cell: (0,0,-2))",
        "(piece: \"wall\", cell: (0,0,-2)),\n(piece: \"doorway\", cell: (0,0,-2))",
    );
    let sources: Vec<_> = assets::SOURCES
        .iter()
        .map(|&(p, t)| {
            (
                p,
                if p == "building/hall.ron" {
                    bad.as_str()
                } else {
                    t
                },
            )
        })
        .collect();
    let e = oxel_asset::library::validate_with(&sources, assets::BINARIES).unwrap_err();
    assert!(
        e.0.iter()
            .any(|e| e.message.contains("doorway is obstructed")),
        "{e}"
    );
}

#[test]
fn platform_floor_is_flush_for_all_rotations() {
    let site = oxel_terrain::Site {
        name: "test".into(),
        kind: "village".into(),
        centre: (0.0, 0.0),
        footprint: vec![(-20.0, -20.0), (20.0, -20.0), (20.0, 20.0), (-20.0, 20.0)],
        platform_height: 3.0,
        platform_gradient: (0.05, -0.03),
        radius_m: 30.0,
        blend_m: 4.0,
        tier: 1,
        max_slope: 0.1,
    };
    for turns in 0..4 {
        let (origin, tilt) = site.platform_frame(2.0, 3.0).unwrap();
        let pose = BuildingPose::on_platform(origin, tilt, turns);
        for (x, z) in [(-2.0, -2.0), (2.0, 2.0), (-2.0, 2.0), (2.0, -2.0)] {
            let p = pose.origin + pose.rotation * DVec3::new(x, 0.0, z);
            assert!((p.y - site.platform_height_at(p.x, p.z)).abs() < 1e-12);
        }
    }
    assert!(site.platform_frame(100.0, 0.0).is_none());
}

#[test]
fn modular_hall_matches_golden() {
    use oxel_core::{EntityKey, Instance, InstanceFlags, Snapshot};
    use oxel_render::{AdapterChoice, Gpu, RenderConfig, Renderer, Tolerance, check_golden};
    let assets = assets::asset_set();
    let hall = &assets.buildings[assets::building::HALL.0 as usize];
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let mut renderer = Renderer::new(&gpu, RenderConfig::default(), &assets).unwrap();
    let mut snapshot = Snapshot {
        camera: oxel_demo::walk::look_at(DVec3::new(23.0, 7.0, 25.0), DVec3::new(16.0, 1.0, 17.0)),
        environment: (&assets.scenes[assets::scene::VILLAGE.0 as usize]).into(),
        ..Default::default()
    };
    for (i, instance) in hall.instances.iter().enumerate() {
        let (pos, rot) = pose().instance(instance);
        snapshot.instances.push(Instance {
            key: EntityKey(i as u64),
            model: instance.model,
            pos,
            rot,
            scale: 1.0,
            flags: InstanceFlags::CASTS_SHADOW,
            fade: 0,
            skinned: None,
        });
    }
    renderer.render(&gpu, &snapshot, &snapshot, 1.0);
    let image = renderer.capture(&gpu).unwrap();
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/modular-hall.png");
    check_golden(&path, &image, Tolerance::default()).unwrap();
}
