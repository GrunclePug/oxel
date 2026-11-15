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
fn legacy_collider_bytes() {
    let assets = assets::asset_set();
    for building in &assets.buildings {
        if building.name != "hall" {
            continue;
        }
        let bytes = format!(
            "{:?}",
            building
                .instances
                .iter()
                .map(|i| &assets.models[i.model.0 as usize].colliders)
                .collect::<Vec<_>>()
        );
        let hash = bytes.bytes().fold(14695981039346656037_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(1099511628211)
        });
        assert_eq!((bytes.len(), hash), (2755, 13287797293823991901));
        let chosen = format!(
            "{:?}",
            building
                .instances
                .iter()
                .zip(&building.collision)
                .map(|(i, c)| c.colliders(&assets.models[i.model.0 as usize]))
                .collect::<Vec<_>>()
        );
        assert_eq!(chosen, bytes);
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

#[test]
fn joined_building_blocks_chimney_and_roof_but_trim_does_not_snag() {
    let assets = assets::asset_set();
    let building = &assets.buildings[assets::building::JOINED.0 as usize];
    let mut physics = oxel_physics::Physics::new();
    physics.add_building(building, &assets, pose()).unwrap();
    // The render cap is wider than the selected simple box.
    assert!(physics.overlaps_sphere(pose().origin + DVec3::new(0.35, 5.7, -3.0), 0.01));
    assert!(!physics.overlaps_sphere(pose().origin + DVec3::new(0.46, 5.7, -3.0), 0.01));
    physics.add_box(
        pose().origin + DVec3::new(0.0, -0.1, -2.0),
        DQuat::IDENTITY,
        DVec3::new(5.0, 0.1, 5.0),
    );
    let capsule = oxel_physics::Capsule {
        radius: 0.2,
        height: 1.8,
    };
    let mut walker =
        oxel_physics::Character::new(capsule, pose().origin + DVec3::new(-2.4, 0.03, -4.5));
    for _ in 0..110 {
        walker.step(&mut physics, DVec3::new(0.0, 0.0, 0.05));
    }
    assert!(
        walker.feet.z > pose().origin.z - 0.1,
        "trim snag: {:?}",
        walker.feet
    );
    // Approach the chimney while standing on the roof, from both sides.
    for direction in [-1.0, 1.0] {
        let mut walker = oxel_physics::Character::new(
            capsule,
            pose().origin + DVec3::new(direction * 1.5, 4.23, -3.0),
        );
        for _ in 0..70 {
            walker.step(&mut physics, DVec3::new(-direction * 0.05, 0.0, 0.0));
        }
        assert!(
            direction * (walker.feet.x - pose().origin.x) > 0.55,
            "chimney passed: {:?}",
            walker.feet
        );
        assert!(
            (walker.feet.y - 4.2).abs() < 0.08,
            "roof passed: {:?}",
            walker.feet
        );
    }
}

#[test]
fn joined_navigation_has_continuous_roof_and_clear_trim_route() {
    use oxel_nav::{Config, Filter, Geometry, NavMesh, build_tile};
    let assets = assets::asset_set();
    let building = &assets.buildings[assets::building::JOINED.0 as usize];
    let mut geometry = Geometry::new();
    geometry.add_building(building, &assets, pose());
    let expected_triangles: usize = building
        .instances
        .iter()
        .zip(&building.collision)
        .map(|(i, c)| match c {
            oxel_asset::building::Collision::None => 0,
            oxel_asset::building::Collision::Box(_) => 12,
            // Navigation takes the base shape, never the displaced level.
            oxel_asset::building::Collision::Model => {
                assets.models[i.model.0 as usize]
                    .base_mesh()
                    .unwrap()
                    .indices
                    .len()
                    / 3
            }
        })
        .sum();
    assert_eq!(geometry.tris.len(), expected_triangles);
    // A broad approach floor also covers the outside trim route.
    let p = |x, z| pose().origin + DVec3::new(x, 0.0, z);
    geometry.add_triangle(
        p(-5.0, -5.0),
        p(-5.0, 2.0),
        p(5.0, 2.0),
        oxel_nav::Area::WALK,
    );
    geometry.add_triangle(
        p(-5.0, -5.0),
        p(5.0, 2.0),
        p(5.0, -5.0),
        oxel_nav::Area::WALK,
    );
    let cfg = Config::default();
    let mut nav = NavMesh::new(&cfg);
    for coord in geometry.tiles(&cfg) {
        nav.add_tile(build_tile(&geometry.tile_input(coord, &cfg), &cfg).unwrap());
    }
    let filter = Filter::walking();
    for tile in nav.tiles() {
        for poly in &tile.polys {
            let vertices: Vec<_> = poly
                .vertex_indices()
                .iter()
                .map(|i| tile.verts[usize::from(*i)].as_dvec3())
                .collect();
            let area = (1..vertices.len() - 1)
                .map(|i| {
                    (vertices[i] - vertices[0])
                        .cross(vertices[i + 1] - vertices[0])
                        .length()
                        * 0.5
                })
                .sum::<f64>();
            assert!(area >= 0.019, "sub-cell navigation sliver: {area}");
        }
    }
    // Sample a dense grid straddling the roof seam and chimney perimeter.
    // Require nearby roof-height polygons and complete routes at every sample.
    let start = pose().origin + DVec3::new(1.3, 4.2, -3.0);
    for ix in -6..=6 {
        for iz in -17..=-3 {
            let x = f64::from(ix) * 0.2;
            let z = f64::from(iz) * 0.2;
            if x.abs() < 1.0 && z < -2.1 {
                continue;
            }
            let point = pose().origin + DVec3::new(x, 4.2, z);
            let (_, near) = nav
                .nearest(point, DVec3::splat(0.25), &filter)
                .expect("roof hole");
            assert!(
                (near.y - point.y).abs() < 0.2 && near.distance(point) < 0.3,
                "roof sliver or hole at {point:?}: {near:?}"
            );
            assert!(nav.path(start, point, &filter).unwrap().corridor.complete);
        }
    }
    assert_eq!(trim_narrowing(&nav), None, "trim narrows route");
    // The check can fail: the same building with solid trim narrows it.
    let mut solid = building.clone();
    let trim = solid
        .collision
        .iter_mut()
        .rfind(|c| **c == oxel_asset::building::Collision::None)
        .expect("joined building has visual-only trim");
    *trim = oxel_asset::building::Collision::Model;
    let mut geometry = Geometry::new();
    geometry.add_building(&solid, &assets, pose());
    geometry.add_triangle(
        p(-5.0, -5.0),
        p(-5.0, 2.0),
        p(5.0, 2.0),
        oxel_nav::Area::WALK,
    );
    geometry.add_triangle(
        p(-5.0, -5.0),
        p(5.0, 2.0),
        p(5.0, -5.0),
        oxel_nav::Area::WALK,
    );
    let mut solid_nav = NavMesh::new(&cfg);
    for coord in geometry.tiles(&cfg) {
        solid_nav.add_tile(build_tile(&geometry.tile_input(coord, &cfg), &cfg).unwrap());
    }
    assert!(
        trim_narrowing(&solid_nav).is_some(),
        "solid trim went unnoticed"
    );
    let path = nav.path(p(-2.6, -3.5), p(-2.6, -0.5), &filter).unwrap();
    assert!(path.corridor.complete);
    for waypoint in path.waypoints {
        assert!((waypoint.pos.y - pose().origin.y).abs() < 0.2);
    }
}

/// The first sample along the outside trim route, where the trim overhangs
/// at x = -2.55, that has no walkable surface within 0.16 m.
fn trim_narrowing(nav: &oxel_nav::NavMesh) -> Option<DVec3> {
    let filter = oxel_nav::Filter::walking();
    (-17..=-3).find_map(|iz| {
        let point = pose().origin + DVec3::new(-2.55, 0.0, f64::from(iz) * 0.2);
        match nav.nearest(point, DVec3::new(0.15, 0.2, 0.15), &filter) {
            Some((_, near)) if near.distance(point) < 0.16 => None,
            _ => Some(point),
        }
    })
}

#[test]
fn joined_building_matches_goldens() {
    use oxel_core::{EntityKey, Instance, InstanceFlags, Snapshot};
    use oxel_render::{AdapterChoice, Gpu, RenderConfig, Renderer, Tolerance, check_golden};
    let assets = assets::asset_set();
    let building = &assets.buildings[assets::building::JOINED.0 as usize];
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let mut renderer = Renderer::new(&gpu, RenderConfig::default(), &assets).unwrap();
    let mut failures = Vec::new();
    for (shot, eye) in [
        ("front", DVec3::new(7.0, 7.0, -10.0)),
        ("trim", DVec3::new(-7.0, 3.0, -7.0)),
        ("rear", DVec3::new(6.0, 7.0, 6.0)),
    ] {
        let mut snapshot = Snapshot {
            camera: oxel_demo::walk::look_at(
                pose().origin + eye,
                pose().origin + DVec3::new(0.0, 2.0, -2.0),
            ),
            environment: (&assets.scenes[assets::scene::VILLAGE.0 as usize]).into(),
            ..Default::default()
        };
        for (i, instance) in building.instances.iter().enumerate() {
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
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/golden/joined-{shot}.png"));
        if let Err(error) = check_golden(&path, &image, Tolerance::default()) {
            failures.push(error);
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn village_placement_respects_collision_choices() {
    use oxel_asset::building::Collision;
    let assets = assets::asset_set();
    let building = &assets.buildings[assets::building::JOINED.0 as usize];
    let mut sim = oxel_core::Sim::new(0);
    let mut physics = oxel_physics::Physics::new();
    oxel_demo::village::place_building(&mut sim, &mut physics, building, pose()).unwrap();
    // Every part, whatever its collision, is still spawned for rendering.
    assert_eq!(
        sim.world.query::<&oxel_demo::Prop>().iter().count(),
        building.instances.len()
    );
    // What the parts' own model colliders would have made solid.
    let mut by_model = oxel_physics::Physics::new();
    for instance in &building.instances {
        let (pos, rot) = pose().instance(instance);
        by_model
            .add_colliders(
                &assets.models[instance.model.0 as usize].colliders,
                pos,
                rot,
                1.0,
            )
            .unwrap();
    }
    let mut seen = [false; 2];
    for (instance, collision) in building.instances.iter().zip(&building.collision) {
        let (pos, rot) = pose().instance(instance);
        // Points just inside each of the part's model colliders.
        let inner: Vec<DVec3> = assets.models[instance.model.0 as usize]
            .colliders
            .iter()
            .flat_map(|c| match c {
                oxel_asset::Collider::Box { center, rot, half } => (0..8)
                    .map(|i| {
                        let corner = DVec3::new(
                            if i & 1 == 0 { -0.9 } else { 0.9 },
                            if i & 2 == 0 { -0.9 } else { 0.9 },
                            if i & 4 == 0 { -0.9 } else { 0.9 },
                        );
                        center.as_dvec3() + rot.as_dquat() * (corner * half.as_dvec3())
                    })
                    .collect::<Vec<_>>(),
                oxel_asset::Collider::Hull { points } => {
                    let points: Vec<DVec3> = points.iter().map(|p| p.as_dvec3()).collect();
                    let mid = points.iter().sum::<DVec3>() / points.len() as f64;
                    points.iter().map(|p| mid.lerp(*p, 0.9)).collect()
                }
            })
            .map(|p| pos + rot * p)
            .collect();
        match collision {
            Collision::None => {
                // Somewhere the part's model is solid and nothing else is.
                assert!(
                    inner.iter().any(|at| by_model.overlaps_sphere(*at, 0.01)
                        && !physics.overlaps_sphere(*at, 0.01)),
                    "None part collides"
                );
                seen[0] = true;
            }
            Collision::Box(bounds) => {
                let inside = DVec3::from_array(bounds[0]).midpoint(DVec3::from_array(bounds[1]));
                assert!(physics.overlaps_sphere(pos + rot * inside, 0.01));
                // Just outside the box, but inside the wider model cap.
                let outside = pose().origin + DVec3::new(0.46, 5.7, -3.0);
                assert!(
                    by_model.overlaps_sphere(outside, 0.01),
                    "cap model is wider"
                );
                assert!(
                    !physics.overlaps_sphere(outside, 0.01),
                    "Box part uses its model"
                );
                seen[1] = true;
            }
            Collision::Model => {}
        }
    }
    assert_eq!(seen, [true, true]);
}
