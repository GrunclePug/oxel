use oxel_ground::{Brush, Column, Controls, Domain, Location, Tool};

fn pool() -> Domain {
    Domain::new_box(
        |[x, z]: [f64; 2]| Column {
            soil: [0.01, 0.2, 0.1, 0.03],
            water_level: Some(if x < 0. { 0.21 } else { 0.03 }),
            height: z * 0.001,
            moisture: 0.8,
            ..Default::default()
        },
        [[-1.2, -0.6], [1.2, 0.6]],
    )
}

fn equal(a: &Domain, b: &Domain, tick: usize) {
    assert_eq!(a.graph().now(), b.graph().now());
    assert_eq!(a.inventory(), b.inventory(), "tick {tick}");
    let (x, y) = (
        a.checkpoint().expect("reference world"),
        b.checkpoint().expect("restored world"),
    );
    let first = x.iter().zip(&y).position(|(a, b)| a != b);
    assert!(
        x == y,
        "tick {tick}, lengths {:?}, first difference {first:?}",
        (x.len(), y.len())
    );
}

#[test]
fn frozen_body_rows_keep_the_edited_tick_after_further_play() -> std::io::Result<()> {
    let mut world = pool();
    let dig = Brush {
        tool: Tool::Excavate,
        radius: 0.42,
        ..Default::default()
    };
    world.step_empty(1. / 60., Location::ZERO);
    world.brush(Location::ZERO, dig, 1. / 60.);
    let height = world.sample(Location::ZERO).height;
    let expected = world.checkpoint_with_body_rows()?;
    let frozen = world.freeze_with_body_rows()?;

    world.brush(Location::ZERO, dig, 1. / 60.);
    world.step_empty(1. / 60., Location::ZERO);
    assert_ne!(world.sample(Location::ZERO).height, height);
    let bytes = std::thread::spawn(frozen).join().expect("save worker")?;
    assert!(bytes == expected);
    let mut restored = pool();
    restored.restore_with_body_rows(&bytes)?;
    assert_eq!(restored.sample(Location::ZERO).height, height);
    assert!(restored.checkpoint_with_body_rows()? == expected);
    Ok(())
}

#[test]
fn running_water_after_120_ticks_is_identical() {
    let mut a = pool();
    let mut params = a.soil_flow_params();
    params.film_lodged = 7.5;
    params.trickles_mps = 0.035;
    params.creeps_mps = 0.00025;
    a.set_soil_flow_params(params);
    a.set_weather(1.0e-5, -3., false);
    for _ in 0..9 {
        a.step_empty(1. / 60., Location::ZERO);
    }
    let mut b = pool();
    b.restore(&a.checkpoint().unwrap()).unwrap();
    assert_eq!(b.soil_flow_params(), params);
    for i in 0..=120 {
        equal(&a, &b, i);
        if i == 120 {
            break;
        }
        for w in [&mut a, &mut b] {
            if i == 20 {
                w.set_weather(0., 5., false);
            }
            w.step_empty(if i % 3 == 1 { 1. / 90. } else { 1. / 60. }, Location::ZERO);
        }
    }
}

#[test]
fn coasting_water_keeps_its_pitch_and_current_on_approach() {
    use oxel_ground::CELL;

    const TILE: f64 = 16. * CELL;
    let make = || {
        Domain::new_box(
            |[x, _]: [f64; 2]| Column {
                height: -0.2,
                water_level: Some(if x < TILE { 0.001 } else { 0. }),
                ..Default::default()
            },
            [[0.; 2], [8. * TILE, TILE]],
        )
    };
    let (mut a, mut b) = (make(), make());
    let far = Location::new(6.5 * TILE, 0., TILE / 2.);
    a.set_water_reach(Some(TILE));
    for _ in 0..241 {
        a.step_empty(1. / 30., Location::ZERO);
    }
    assert_eq!(a.active_pitch(far), Some(8. * CELL));
    // Save between drag payments. The face solver has stopped, but
    // the current must still slow down before the observer returns.
    assert_eq!(a.diagnostics().water_cells, 0);
    let coasting = a.current_energy(0.);
    assert!(coasting > 0.);
    b.restore(&a.checkpoint().unwrap()).unwrap();
    equal(&a, &b, 0);
    for tick in 1..=30 {
        let at = if tick <= 15 { Location::ZERO } else { far };
        for world in [&mut a, &mut b] {
            world.step_empty(1. / 30., at);
        }
        assert_eq!(a.active_pitch(far), b.active_pitch(far));
        assert_eq!(a.current_energy(0.), b.current_energy(0.));
        if tick == 15 {
            assert_eq!(b.active_pitch(far), Some(8. * CELL));
            assert!(b.current_energy(0.) < coasting);
        }
        if tick == 15 || tick == 30 {
            equal(&a, &b, tick);
        }
    }
    assert_eq!(b.active_pitch(far), Some(CELL));
}

#[test]
fn corrupt_checkpoint_does_not_consume_the_running_world() {
    let mut w = pool();
    w.step_empty(1. / 60., Location::ZERO);
    let original = w.checkpoint().unwrap();
    let mut damaged = original.clone();
    damaged[43] ^= 1;
    for bad in [
        &damaged[..],
        &original[..original.len() - 1],
        &original[..8],
        &[],
    ] {
        assert!(w.restore(bad).is_err());
        assert_eq!(w.checkpoint().unwrap(), original);
    }
    assert!(w.graph_mut().save().is_err());
}

#[test]
fn pickup_contacts_refinement_and_ejecta_continue() {
    let make = || {
        Domain::new_with_pickup(|_: [f64; 2]| Column {
            soil: [0.04, 0.2, 0.1, 0.03],
            steepest: 0.,
            ..Default::default()
        })
    };
    let (mut a, mut b) = (make(), make());
    let drive = Controls {
        throttle: 0.75,
        steer: 0.12,
        ..Default::default()
    };
    for _ in 0..25 {
        a.step(1. / 60., drive);
    }
    a.brush(
        Location::new(2., 0., 1.),
        Brush {
            tool: Tool::Blast,
            radius: 0.32,
            ..Default::default()
        },
        1. / 30.,
    );
    a.step(1. / 60., drive);
    assert!(!a.particles().is_empty());
    b.restore(&a.checkpoint().unwrap()).unwrap();
    equal(&a, &b, 0);
    for i in 1..=120 {
        for w in [&mut a, &mut b] {
            w.step(1. / 60., drive);
        }
        assert_eq!(a.inventory(), b.inventory(), "tick {i}");
        // Build and Power compare engine and transmission Arcs by address.
        // A fresh process owns different allocations. Compare every saved bit.
        let rig = |world: &Domain| {
            oxel_vehicle::state::encode(
                world.pickup().expect("pickup"),
                &oxel_vehicle::rigid::Parking::default(),
            )
            .expect("valid vehicle state")
        };
        assert!(rig(&a) == rig(&b), "different vehicle bytes at tick {i}");
        assert_eq!(a.graph().now(), b.graph().now());
    }
    equal(&a, &b, 120);
}

#[test]
fn checkpoint_with_a_live_reader_returns_an_error() {
    let world = pool();
    let ports = world.ports();
    let guard = world.graph().look(&ports.air);
    assert!(world.checkpoint().is_err());
    drop(guard);
    world.checkpoint().unwrap();
}

#[test]
fn restoring_the_air_law_does_not_wake_a_sleeping_system() {
    use oxel_systems::{Io, Next, Span, Step};
    let make = || {
        let mut world = pool();
        let air = world.ports().air;
        world.graph_mut().add("weather vane", Step::new(0), |w| {
            let _air = w.reads(&air);
            move |_: &Io, _: Span| Next::Sleep
        });
        world
    };
    let (mut a, mut b) = (make(), make());
    a.set_weather(0., -8., false);
    a.step_empty(1. / 60., Location::ZERO);
    b.restore(&a.checkpoint().unwrap()).unwrap();
    for w in [&mut a, &mut b] {
        w.step_empty(1. / 60., Location::ZERO);
        let vane = w
            .graph()
            .systems()
            .into_iter()
            .find(|i| i.name == "weather vane")
            .unwrap();
        assert!(vane.asleep);
        assert_eq!(vane.steps, 1);
    }
    equal(&a, &b, 1);
}

#[cfg(feature = "store")]
#[test]
fn a_portable_world_keeps_exact_retirement_after_leaving_its_store() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let make = || {
        Domain::new_empty(|_: [f64; 2]| Column {
            soil: [0., 0.4, 0., 0.],
            steepest: 0.,
            ..Default::default()
        })
    };
    let mut a = make();
    a.open_store(dir.path().join("world"), 1, 2, 3)?;
    a.brush(
        Location::ZERO,
        Brush {
            tool: Tool::Excavate,
            radius: 0.42,
            strength: 1.113,
            ..Default::default()
        },
        1. / 60.,
    );
    let mut b = make();
    b.restore(&a.checkpoint()?)?;
    for _ in 0..60 {
        for w in [&mut a, &mut b] {
            w.step_empty(1. / 15., Location::new(-200., 0., 100.));
        }
        if a.active_pitch(Location::ZERO).is_none() {
            break;
        }
    }
    assert!(a.active_pitch(Location::ZERO).is_none());
    a.flush_store()?;
    equal(&a, &b, 60);
    // Stored world `a` wakes on a preview until `REVEAL_S` rather than
    // shortcutting through `recent`, so flush the exact tile after waking
    // and check that `b` (portable, no store) kept identical exact ground.
    for w in [&mut a, &mut b] {
        w.step_empty(1. / 60., Location::ZERO);
    }
    a.flush_store()?;
    assert_eq!(a.inventory(), b.inventory(), "tick 61 inventory");
    for z in -8..=8 {
        for x in -8..=8 {
            let at = Location::at_cell(x, z);
            assert_eq!(a.soil_at(at).layer.soil, b.soil_at(at).layer.soil);
            assert_eq!(a.sample(at).height, b.sample(at).height);
        }
    }
    Ok(())
}

#[test]
fn distant_pickup_keeps_coats_fuel_and_tracks_across_a_save() {
    use oxel_vehicle::{CoatLoad, Detail};
    let make = || {
        Domain::new_with_pickup(|_: [f64; 2]| Column {
            soil: [0.45, 0., 0., 0.],
            moisture: 0.05,
            ..Default::default()
        })
    };
    let mut a = make();
    let player = a.pose().position.translated([175., 0., 0.]);
    let coat = CoatLoad {
        kg: 16.,
        first: [1., 2., 8.],
        second: [4., 2., 8., 0., 0., 0.],
    };
    let wheel = CoatLoad::mass(1.5);
    a.body_wears(coat);
    a.wheel_wears(1, wheel, 0.55);
    let mass = a.pickup().unwrap().mass();
    let drive = |w: &mut Domain, i: usize| {
        let dt = [0.014, 0.021, 0.015][i % 3];
        w.step_among_at(
            Detail::Far,
            dt,
            Controls {
                throttle: 0.6,
                ..Default::default()
            },
            Some(player),
            &mut [],
        );
        let v = w.pickup().unwrap();
        assert_eq!(v.detail(), Detail::Far);
        assert_eq!(v.body_coat, coat);
        assert_eq!(v.wheels[1].coat, wheel);
        assert_eq!(v.wheels[1].coverage, 0.55);
        assert_eq!(v.mass(), mass);
        assert!(
            (v.wheels.iter().map(|w| w.normal_load).sum::<f64>() - mass * v.gravity).abs() < 1e-6
        );
    };
    for i in 0..12 {
        drive(&mut a, i);
    }
    let mut b = make();
    b.restore(&a.checkpoint().unwrap()).unwrap();
    assert!(b.pickup().unwrap().power.fuel_kg > 0.);
    for w in [&mut a, &mut b] {
        w.follow();
        assert_eq!(w.active_pitch(w.pose().position), None);
    }
    equal(&a, &b, 0);
    for i in 0..120 {
        drive(&mut a, i);
        drive(&mut b, i);
    }
    equal(&a, &b, 120);
    for w in [&mut a, &mut b] {
        w.step(1. / 60., Controls::default());
        let v = w.pickup().unwrap();
        assert_eq!(v.detail(), Detail::Full);
        assert_eq!(v.mass(), mass);
    }
    equal(&a, &b, 121);
}

#[test]
fn marks_survive_several_writes_without_revisiting_a_whole_tile() {
    let mut world = Domain::new_empty(|_: [f64; 2]| Column::default());
    let edited = [[-16, 0], [-1, 15], [0, 0]];
    world.drain_edits(|_, _, _| {});
    for key in edited.into_iter().chain([edited[0]]) {
        let mut cell = world.physics_cell(key);
        cell.layer.bed += 0.01;
        cell.sync();
        assert!(world.replace_cells(&[(key, cell)]));
    }
    let before = world.checkpoint().unwrap();
    let mut got = Vec::new();
    world.drain_edits(|domain, at, cell| {
        assert_eq!(domain.physics_cell(at), cell);
        got.push(at);
    });
    got.sort_unstable();
    assert_eq!(got, edited);
    world.drain_edits(|_, _, _| panic!("already sent"));
    assert!(world.checkpoint().unwrap() == before);

    // Other rendering cursors still see the complete tile changes.
    let mut count = 0;
    world.visit_edits(0, |_, _| count += 1);
    assert_eq!(count, 2 * 256);
}
