use oxel_ground::{
    CELL, Column, Domain, Location, Resolution, ResolutionShape, ResolutionZone,
    systems::params::{Configuration, Layer, Order, Scope, Tuned, Value},
};

const TILE: f64 = CELL * 16.;
fn at(x: i128, z: i128) -> Location {
    Location::at_cell(x * 16 + 8, z * 16 + 8)
}
fn flat() -> Domain {
    Domain::new_empty(|_: [f64; 2]| Column::default())
}

#[test]
fn layers_change_individual_distances_live() {
    let mut world = flat();
    for (k, level) in [(3, 0), (4, 1), (5, 1), (6, 2), (7, 2), (8, 3), (9, 3)] {
        assert_eq!(
            world.active_pitch(at(k, -k)),
            Some(CELL * f64::from(1 << level))
        );
    }
    assert_eq!(world.active_pitch(at(-10, 0)), None);
    let scope = Scope {
        world: "moon",
        scene: "launch",
    };
    let mut config = Configuration::default();
    for (layer, field, tiles) in [
        (Layer::Game, "fine/x", 1.),
        (Layer::World, "fine/x", 2.),
        (Layer::World, "half/z", 4.),
        (Layer::Scene, "fine/x", 4.),
        (Layer::Scene, "eighth/x", 10.),
    ] {
        config.edit(
            scope,
            layer,
            &Order::Set(field.into(), Value::Number(tiles * TILE)),
        );
    }
    let mut table = Tuned::new(Resolution::default());
    for (scene, x) in [("launch", 4), ("landing", 2)] {
        let settings = config.resolved(Scope { scene, ..scope });
        assert!(Order::Load(settings).obey(&mut table).is_empty());
        assert!(world.set_resolution(*table));
        assert_eq!(world.active_pitch(at(x, 0)), Some(CELL));
        assert_eq!(world.active_pitch(at(x + 1, 0)), Some(2. * CELL));
        assert_eq!(world.active_pitch(at(0, -5)), Some(4. * CELL));
        assert_eq!(
            world.active_pitch(at(-10, 0)),
            (scene == "launch").then_some(8. * CELL)
        );
    }
}

#[test]
fn height_alone_changes_the_step_and_each_player_counts() {
    let mut world = flat();
    let mut table = world.resolution();
    table.fine.above = 1.;
    table.fine.below = 3.;
    assert!(world.set_resolution(table));
    let far = at(80, 0);
    world.set_centres(&[far.translated([0., -2., 0.])]);
    for (y, pitch) in [(-2., 2.), (3., 1.), (4., 2.)] {
        world.step_empty(1. / 60., Location::new(0., y, 0.));
        assert_eq!(world.active_pitch(at(2, 0)), Some(pitch * CELL));
        assert_eq!(world.active_pitch(far), Some(2. * CELL));
    }
    world.set_centres(&[far, far.translated([0., -2., 0.])]);
    assert_eq!(world.active_pitch(far), Some(CELL));
}

#[test]
fn last_matching_zone_wins_and_pins_survive_restore() {
    let mut world = flat();
    let mut table = world.resolution();
    table.fine.x = 8. * TILE;
    let site = ResolutionZone {
        centre: at(7, 0),
        shape: ResolutionShape::Box {
            half: [TILE, 1., TILE],
        },
        table,
        pin: false,
    };
    let pad = ResolutionZone {
        centre: at(100, 0),
        shape: ResolutionShape::Sphere { radius: 1.1 * TILE },
        table: Resolution::default(),
        pin: true,
    };
    let inner = ResolutionZone {
        centre: site.centre,
        pin: false,
        ..pad
    };
    assert!(world.set_resolution_zones(&[site, pad]));
    assert_eq!(world.active_pitch(at(7, 0)), Some(CELL));
    assert!(world.set_resolution_zones(&[site, inner, pad]));
    assert_eq!(world.active_pitch(at(7, 0)), Some(4. * CELL));
    assert_eq!(world.active_pitch(at(101, 0)), Some(CELL));
    assert_eq!(world.active_pitch(at(101, 1)), None);
    let mut restored = flat();
    // Checkpoints capture a completed tick, including the graph ports.
    world.step_empty(1. / 60., Location::ZERO);
    let bytes = world.checkpoint().unwrap();
    restored.restore(&bytes).unwrap();
    assert_eq!(restored.resolution_zones(), &[site, inner, pad]);
    assert!(restored.checkpoint().unwrap() == bytes);
    for w in [&mut world, &mut restored] {
        w.step_empty(1. / 60., at(-15, 0));
        assert_eq!(w.active_pitch(at(100, 0)), Some(CELL));
        assert!(w.set_resolution_zones(&[]));
        assert_eq!(w.active_pitch(at(100, 0)), None);
    }
    assert!(world.checkpoint().unwrap() == restored.checkpoint().unwrap());
}

#[test]
fn bad_distances_and_unbounded_pins_leave_the_live_table_alone() {
    let mut world = flat();
    let before = world.resolution();
    for bad in [f64::NAN, f64::INFINITY, -0.1, 1e12] {
        let mut table = before;
        table.fine.x = bad;
        assert!(!world.set_resolution(table));
        assert!(!world.set_resolution_zones(&[ResolutionZone {
            centre: at(1, 0),
            shape: ResolutionShape::Sphere { radius: bad },
            table: before,
            pin: true,
        }]));
    }
    assert_eq!(world.resolution(), before);
    assert!(world.resolution_zones().is_empty());
    assert_eq!(world.active_pitch(at(3, 0)), Some(CELL));
}

#[test]
fn a_wave_crosses_a_moving_step_without_losing_water() {
    use oxel_ground::{Brush, Tool};
    let mut world = flat();
    let seam = Location::new(2. * TILE, 0., 0.5 * TILE);
    world.brush(
        seam.translated([-0.4, 0., 0.]),
        Brush {
            tool: Tool::PourWater,
            radius: 0.3,
            strength: 4.,
            ..Default::default()
        },
        1. / 30.,
    );
    let poured = world.inventory().water_equivalent_m3();
    assert!(poured > 0.);
    let mut table = world.resolution();
    for i in 0..36 {
        table.fine.x = if i % 2 == 0 { TILE } else { 4. * TILE };
        table.half.x = TILE;
        table.quarter.x = TILE;
        assert!(world.set_resolution(table));
        world.step_empty(1. / 60., Location::ZERO);
        let inv = world.inventory();
        assert!((inv.water_equivalent_m3() - poured).abs() < 1e-9);
        assert!(inv.minerals_m3.iter().all(|v| v.abs() < 1e-9));
    }
    assert!(world.physics_cell(seam.cell).env.water.depth > 0.);
}
