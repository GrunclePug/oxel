//! Water that comes to rest, and what stirs it again.
use oxel_ground::{Brush, Column, Domain, Location, Tool};

const DT: f64 = 1. / 60.;

/// Gravel under 8 cm of water as far as anybody looks.
fn pool() -> Domain {
    Domain::new_empty(|_: [f64; 2]| Column {
        height: -0.08,
        soil: [0.1, 0., 0., 0.],
        moisture: 1.,
        water_level: Some(0.),
        ..Column::default()
    })
}

/// A tenth of a second of a bucket, and what `world` holds with it.
fn pour(world: &mut Domain, centre: Location) -> f64 {
    let bucket = Brush {
        tool: Tool::PourWater,
        radius: 0.6,
        strength: 1.,
        ..Brush::default()
    };
    for _ in 0..6 {
        world.brush(Location::ZERO, bucket, DT);
        world.step_empty(DT, centre);
    }
    world.inventory().water_equivalent_m3()
}

#[test]
fn a_stirred_pool_rests_and_keeps_every_drop() {
    let far = Location::new(0., 0., 90.);
    let mut world = pool();
    // Twice, since it has to wake up from its sleep as well.
    for _ in 0..2 {
        let full = pour(&mut world, far);
        let stirred = world.sample(Location::ZERO).water;
        assert!(
            stirred > 0.1 && world.diagnostics().dynamic_tiles > 0,
            "{stirred} m"
        );
        let mut ticks = 0;
        let mut most = 0;
        while world.diagnostics().dynamic_tiles > 0 {
            world.step_empty(DT, far);
            most = most.max(world.diagnostics().dynamic_tiles);
            let (left, counted) = (world.unrest().len(), world.diagnostics().dynamic_tiles);
            assert!(
                left <= counted && (left > 0 || counted < most),
                "{left} of {counted} tiles"
            );
            ticks += 1;
            assert!(
                ticks < 60 * 60,
                "{} tiles are still awake",
                world.diagnostics().dynamic_tiles
            );
        }
        assert!(world.unrest().is_empty());
        // Whoever comes by later finds the same, at rest.
        for _ in 0..60 {
            world.step_empty(DT, far);
        }
        assert_eq!(world.diagnostics().substeps, 0);
        let left = world.inventory().water_equivalent_m3() - full;
        assert!(left.abs() < 1e-9, "{left:e} m³ came or went");
        let sample = world.sample(Location::ZERO);
        assert_eq!(sample.flow, [0.; 2]);
        // What is left of the heap is lower than a wave that anybody feels.
        println!("awake for {ticks} ticks, {most} tiles");
        assert!(
            (sample.water - 0.08).abs() < 0.004,
            "{} m deep",
            sample.water
        );
    }
}

#[test]
fn nobody_decides_by_looking_when_water_rests() {
    let far = Location::new(0., 0., 90.);
    let run = |eye: Location| {
        let mut world = pool();
        world.set_observer(eye);
        pour(&mut world, far);
        let mut seen = vec![];
        for tick in 0..60 * 12 {
            world.step_empty(DT, far);
            if tick % 100 == 0 {
                let depths = (-20..=20).map(|i| {
                    world
                        .sample(Location::new(0.6 * f64::from(i), 0., 0.3))
                        .water
                });
                seen.push((
                    world.diagnostics().dynamic_tiles,
                    depths.collect::<Vec<_>>(),
                ));
            }
        }
        seen
    };
    let [near, away] = [Location::ZERO, far].map(run);
    assert!(
        near.iter().any(|s| s.0 > 0) && near.last().unwrap().0 == 0,
        "{:?}",
        near.last()
    );
    assert!(near == away);
}

/// Its edge is always a film, and the sand there drinks. That may not keep a
/// pond awake whose swing nobody can see any more.
#[test]
fn a_shore_lets_its_pond_rest() {
    let far = Location::new(0., 0., 90.);
    let mut world = Domain::new_empty(|[x, z]: [f64; 2]| Column {
        height: 0.4 * ((x / 10.).powi(2) + (z / 5.).powi(2)).min(2.) - 0.4,
        soil: [0., 0.3, 0., 0.],
        moisture: 0.3,
        water_level: Some(0.),
        ..Column::default()
    });
    pour(&mut world, far);
    let mut counts = vec![];
    for _ in 0..90 {
        for _ in 0..60 {
            world.step_empty(DT, far);
        }
        counts.push(world.diagnostics().dynamic_tiles);
    }
    println!("tiles that move, every second: {counts:?}");
    assert!(
        counts[0] > 10 && counts[60..].iter().all(|n| *n == 0),
        "{counts:?}"
    );
    // What the sand drank came from all of it.
    let levels = (-12..=12)
        .map(|i| world.sample(Location::new(0.5 * f64::from(i), 0., 0.)))
        .filter(|s| s.water > 0.05);
    let levels: Vec<_> = levels.map(|s| s.height + s.water).collect();
    let [low, high] = [f64::min, f64::max].map(|f| levels.iter().copied().reduce(f).unwrap());
    assert!(levels.len() > 15 && high - low < 0.01, "{low} to {high} m");
}

/// Snow lies on the shore and as slush in the shallows, and frost takes water out of
/// them. That is a tenth of a millimetre in an hour, which nobody sees run.
#[test]
fn frost_at_its_shore_lets_a_pond_rest() {
    let far = Location::new(0., 0., 90.);
    let mut world = Domain::new_empty(|[x, z]: [f64; 2]| Column {
        height: 0.4 * ((x / 10.).powi(2) + (z / 5.).powi(2)).min(2.) - 0.4,
        soil: [0., 0.3, 0., 0.],
        moisture: 1.,
        water_level: Some(0.),
        snow_depth: 0.03,
        snow_density: 150.,
        ..Column::default()
    });
    world.set_wind(oxel_ground::Wind {
        speed: 4.,
        ..Default::default()
    });
    world.set_weather(0., -2., false);
    let full = pour(&mut world, far);
    let mut counts = vec![];
    for _ in 0..60 {
        for _ in 0..60 {
            world.step_empty(DT, far);
        }
        counts.push(world.diagnostics().substeps);
    }
    println!("steps of the water in a tick, every second: {counts:?}");
    let left = world.inventory().water_equivalent_m3() - full;
    assert!(left.abs() < 1e-9, "{left:e} m³ came or went");
    let frost = world.inventory().snow_swe_m3;
    println!("{frost} m³ of ice");
    assert!(
        counts[0] > 0 && counts[40..].iter().all(|n| *n == 0),
        "{counts:?}"
    );
}
