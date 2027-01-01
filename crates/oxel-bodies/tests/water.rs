//! Bodies that swim, in a tank.
use oxel_bodies::{Bodies, Part, Pose, Shape, Solid};
use oxel_ground::{
    Brush, Column, Domain, Location, Tool,
    swell::{CELLS, Gift, Pair},
    systems::{Slot, TICK},
};
use std::f64::consts::PI;

const DEEP: f64 = 0.8;

/// Water between walls 5.6 m apart. Beside a bank its bed is above the water for x over 0.5 m.
fn tank(bank: bool) -> Domain {
    let ground = move |[x, _]: [f64; 2]| Column {
        height: if bank && x > 0.5 { 1. } else { 0. },
        hardness: 1.,
        joints: 0.,
        water_level: Some(DEEP),
        ..Column::default()
    };
    Domain::new_box(ground, [[-2.8; 2], [2.8; 2]])
}
/// A drum of 58 cm with its weight at the bottom, and how deep it swims.
fn drum(mass: f64) -> (Solid, f64) {
    let (radius, half) = (0.29, 0.44);
    let ballast = Part::new(Shape::cuboid([0.2, 0.01, 0.2]), 1000.)
        .at([0., 0.02 - half, 0.])
        .ballast();
    let draft = mass / (1000. * PI * radius * radius);
    (
        Solid::of([Part::new(Shape::Cylinder { radius, half }, 1.), ballast]).weighing(mass),
        draft - half,
    )
}
fn height(bodies: &Bodies, pool: &Domain, body: Slot) -> f64 {
    bodies
        .pose(pool, body)
        .expect("the body is there")
        .at
        .relative_to(Location::ZERO)[1]
}

/// Whoever puts it there takes its water along, wherever the player is.
#[test]
fn what_is_put_into_a_lake_makes_no_wave() {
    let lake = |_: [f64; 2]| Column {
        height: 0.,
        hardness: 1.,
        joints: 0.,
        water_level: Some(DEEP),
        ..Column::default()
    };
    let mut pool = Domain::new_empty(lake);
    let bodies = Bodies::join(&mut pool);
    let (solid, draft) = drum(75.);
    let one = bodies.add(
        &mut pool,
        solid,
        Pose::at(Location::new(40., DEEP - draft, 0.)),
    );
    let mut off = [0_f64; 2];
    for _ in 0..180 {
        pool.step_empty(TICK, Location::ZERO);
        let beside = pool.sample(Location::new(41., 0., 0.3));
        off = [
            off[0].max((height(&bodies, &pool, one) - DEEP + draft).abs()),
            off[1].max((beside.height + beside.water - DEEP).abs()),
        ];
    }
    assert!(
        off[0] < 1e-3 && off[1] < 1e-4,
        "the drum went {} m, the water beside it {} m",
        off[0],
        off[1]
    );
    let went = pool.diagnostics().edit_water_m3;
    assert!((went + 0.075).abs() < 2e-3, "{went} m³ for a drum of 75 kg");
}
/// Waves run to and fro between the walls for a while.
fn rests_in_time(bodies: &Bodies, pool: &mut Domain, body: Slot) -> bool {
    (0..60 * 90).any(|_| {
        pool.step_empty(TICK, Location::ZERO);
        bodies.rests(pool, body)
    })
}

/// A film moving on one side of a grounded box is too light to lift it.
/// Keep another body moving nearby so that the solver still runs.
#[test]
fn a_drying_crate_rests_beside_a_moving_body() {
    for rate in [30, 60, 144] {
        let mut world = Domain::new_box(
            |_: [f64; 2]| Column {
                hardness: 1.,
                joints: 0.,
                water_level: Some(0.05),
                ..Column::default()
            },
            [[-3.; 2], [3.; 2]],
        );
        let bodies = Bodies::join(&mut world);
        let wood = Solid::new(Shape::cuboid([0.5; 3]), 350.);
        let slot = bodies.add(&mut world, wood, Pose::at(Location::new(-1., 0.5, 0.)));
        let other = bodies.add(
            &mut world,
            Solid::new(Shape::ball(0.1), 100.),
            Pose::at(Location::new(1., 1., 0.)),
        );
        bodies.lead(&mut world, other, Some([[0., 0., 0.1], [0.; 3]]));
        let dt = 1. / f64::from(rate);
        for tick in 0..3 * rate {
            let kg = 0.003 - 0.001 * f64::from(tick) * dt;
            bodies.weigh(
                &mut world,
                slot,
                kg,
                [kg * 0.5, 0., 0.],
                [kg * 0.25, 0., 0., 0., 0., 0.],
            );
            world.step_empty(dt, Location::ZERO);
            if tick >= 2 * rate {
                assert!(
                    bodies.rests(&world, slot),
                    "still awake at {tick} of {rate} Hz"
                );
            }
        }
        let at = bodies.state(&world, slot).unwrap().at;
        bodies.push(&mut world, slot, at, [175., 0., 0.]);
        world.step_empty(dt, Location::ZERO);
        assert!(bodies.state(&world, slot).unwrap().twist[0] > 0.1);
    }
}

/// Once the water has made room, an empty one and a heavy one get a blow, in open
/// water and beside a bank.
#[test]
fn a_drum_loses_what_a_blow_gave_it() {
    for (mass, bank) in [(10., false), (75., false), (75., true)] {
        let mut pool = tank(bank);
        let bodies = Bodies::join(&mut pool);
        let (solid, draft) = drum(mass);
        let one = bodies.add(
            &mut pool,
            solid,
            Pose::at(Location::new(0., DEEP - draft, 0.)),
        );
        let run = |pool: &mut Domain, seconds: usize| {
            (0..60 * seconds).for_each(|_| pool.step_empty(TICK, Location::ZERO))
        };
        assert!(
            rests_in_time(&bodies, &mut pool, one),
            "{mass} kg, bank {bank}: never rests"
        );
        let rest = height(&bodies, &pool, one);
        let at = bodies.state(&pool, one).unwrap().at;
        let speed = 0.4;
        bodies.push(&mut pool, one, at, [0., -speed * mass, 0.]);
        let mut fastest = 0_f64;
        for _ in 0..60 {
            pool.step_empty(TICK, Location::ZERO);
            fastest = fastest.max(bodies.state(&pool, one).unwrap().twist[1].abs());
        }
        assert!(
            fastest <= speed,
            "{mass} kg, bank {bank}: {fastest} m/s after a blow of {speed}"
        );
        // Nothing stills the waves between these walls, so it still rides on them.
        run(&mut pool, 24);
        let off = height(&bodies, &pool, one) - rest;
        let speed = bodies.state(&pool, one).unwrap().twist[1];
        assert!(
            off.abs() < 0.01 && speed.abs() < 0.03,
            "{mass} kg, bank {bank}: {off} m off and {speed} m/s after 25 s"
        );
    }
}
/// It stands up again and does not begin to swing by itself.
#[test]
fn a_drum_that_leans_stands_up() {
    let mut pool = tank(false);
    let bodies = Bodies::join(&mut pool);
    let (solid, draft) = drum(75.);
    let one = bodies.add(
        &mut pool,
        solid,
        Pose::at(Location::new(0., DEEP - draft, 0.)).turned([0., 0., 1.], 0.1),
    );
    let mut tilts = vec![];
    for _ in 0..60 * 12 {
        pool.step_empty(TICK, Location::ZERO);
        let [_, _, z, w] = bodies.pose(&pool, one).unwrap().turn;
        tilts.push(2. * z.atan2(w));
    }
    let most =
        |range: std::ops::Range<usize>| tilts[range].iter().fold(0_f64, |m, t| m.max(t.abs()));
    assert!(
        most(120..360) < 0.1 && most(600..720) < 0.01,
        "{} and {} rad",
        most(120..360),
        most(600..720)
    );
}
/// Whoever is asleep on the water wakes when its level changes.
#[test]
fn a_sleeper_wakes_when_the_water_moves() {
    let mut pool = tank(false);
    let bodies = Bodies::join(&mut pool);
    let (solid, draft) = drum(75.);
    let one = bodies.add(
        &mut pool,
        solid.clone(),
        Pose::at(Location::new(-1.5, DEEP - draft, 0.)),
    );
    assert!(rests_in_time(&bodies, &mut pool, one));
    bodies.add(&mut pool, solid, Pose::at(Location::new(1.5, 1.8, 0.)));
    let woke = (0..120).any(|_| {
        pool.step_empty(TICK, Location::ZERO);
        !bodies.rests(&pool, one)
    });
    assert!(woke, "a drum fell into the water beside it");
}
/// A grounded box has spare bearing force. A ripple cannot lift it, a flood can.
#[test]
fn a_box_on_the_bed_ignores_a_ripple_but_rises_in_a_flood() {
    let shelf = |_: [f64; 2]| Column {
        hardness: 1.,
        joints: 0.,
        water_level: Some(0.05),
        ..Column::default()
    };
    let mut world = Domain::new_box(shelf, [[-2.25; 2], [2.25; 2]]);
    let bodies = Bodies::join(&mut world);
    let slot = bodies.add(
        &mut world,
        Solid::new(Shape::cuboid([0.5; 3]), 350.),
        Pose::at(Location::new(0., 0.5, 0.)),
    );
    for _ in 0..180 {
        world.step_empty(TICK, Location::ZERO);
    }
    assert!(bodies.rests(&world, slot), "not settled on the shelf");
    let pour = Brush {
        tool: Tool::PourWater,
        radius: 4.,
        ..Brush::default()
    };
    world.brush(Location::ZERO, pour, 0.015);
    for _ in 0..6 {
        world.step_empty(TICK, Location::ZERO);
        assert!(bodies.rests(&world, slot), "a ripple lifted a 350 kg box");
    }
    for _ in 0..20 {
        world.brush(Location::ZERO, pour, 0.05);
        world.step_empty(TICK, Location::ZERO);
    }
    for _ in 0..120 {
        world.step_empty(TICK, Location::ZERO);
    }
    let up = height(&bodies, &world, slot);
    assert!(up > 0.7, "still only {up} m above the bed after flooding");
}

/// Water that rises around a crate that sleeps on dry ground lifts it.
#[test]
fn a_flood_lifts_a_sleeper() {
    let dry = |_: [f64; 2]| Column {
        hardness: 1.,
        joints: 0.,
        ..Column::default()
    };
    let mut world = Domain::new_box(dry, [[-3.; 2], [3.; 2]]);
    let bodies = Bodies::join(&mut world);
    let wood = Solid::new(Shape::cuboid([0.4, 0.25, 0.4]), 1.).weighing(45.);
    let one = bodies.add(&mut world, wood, Pose::at(Location::new(0., 0.251, 0.)));
    assert!(rests_in_time(&bodies, &mut world, one));
    let pour = Brush {
        tool: Tool::PourWater,
        radius: 3.,
        strength: 1.,
        ..Brush::default()
    };
    while world.sample(Location::ZERO).water < 0.6 {
        world.brush(Location::ZERO, pour, 0.05);
        world.step_empty(TICK, Location::ZERO);
    }
    (0..240).for_each(|_| world.step_empty(TICK, Location::ZERO));
    let up = height(&bodies, &world, one);
    assert!(up > 0.5, "its middle is {up} m up in 0.6 m of water");
}
/// Long waves from far away carry a drum up and down and to and fro as they do with the
/// water that it stands in for, also when it was asleep, and leave it about where it was.
#[test]
fn a_drum_rides_on_waves_that_come_through() {
    let mut pool = tank(false);
    let bodies = Bodies::join(&mut pool);
    let (solid, draft) = drum(75.);
    let one = bodies.add(
        &mut pool,
        solid,
        Pose::at(Location::new(0., DEEP - draft, 0.)),
    );
    assert!(rests_in_time(&bodies, &mut pool, one));
    let place = |pool: &Domain| {
        bodies
            .pose(pool, one)
            .unwrap()
            .at
            .relative_to(Location::ZERO)
    };
    let start = place(&pool);
    // A train of waves of 8 m, 20 cm from trough to crest, its middle 22 m away.
    let (k, high, away) = (2. * PI / 8., 0.1, 22.);
    let omega = (9.81 * k * (k * DEEP).tanh()).sqrt();
    pool.step_with(TICK, Location::ZERO, |ground, _, _| {
        let n = 160;
        let corner = [-(away / CELLS[0]) as i128 - n as i128 / 2, -(n as i128) / 2];
        let cells: Vec<Pair> = (0..n * n)
            .map(|i| {
                let [x, z] = [(i % n, 0), (i / n, 1)]
                    .map(|(i, axis)| (corner[axis] as f64 + i as f64 + 0.5) * CELLS[0]);
                let hill = high * (-((x + away).powi(2) + z * z) / 72.).exp();
                [hill * (k * x).cos(), hill * (k * x).sin() * 9.81 / omega].map(|v| v as f32)
            })
            .collect();
        ground.waves().unwrap().give(&Gift {
            chart: 0,
            corner,
            size: [n; 2],
            cells: &cells,
        });
    });
    // How high each of them goes, and how fast to and fro.
    let mut ways = [[0f64; 2]; 4];
    for _ in 0..60 * 20 {
        pool.step_empty(TICK, Location::ZERO);
        let wave = pool.swell().at(Location::ZERO);
        for (way, at) in ways.iter_mut().zip([
            place(&pool)[1] - start[1],
            wave.height,
            bodies.state(&pool, one).unwrap().twist[0],
            wave.velocity[0],
        ]) {
            *way = [way[0].min(at), way[1].max(at)];
        }
    }
    let [up, waves, along, water] = ways.map(|[low, high]| high - low);
    let off = place(&pool)[0] - start[0];
    println!(
        "{up} m up and down in waves of {waves} m, {along} m/s in water of {water} m/s, and it ends {off} m further on"
    );
    assert!(waves > 0.1, "the waves never came: {waves} m");
    // It swings by itself in 1.2 s and the waves in 3 s, so it goes a fifth further than they.
    assert!(
        (up / waves - 1.2).abs() < 0.15,
        "{up} m up and down in waves of {waves} m"
    );
    assert!(
        (along / water - 0.9).abs() < 0.15,
        "{along} m/s to and fro in water of {water} m/s"
    );
    // Water at the surface goes 0.2 m with them (Stokes 1847).
    assert!((off - 0.25).abs() < 0.2, "they took it {off} m along");
}

/// A crate drifts against another one and a drum. Together they have what the push gave
/// the first one, and lose it to the water. Nothing drives them on, whatever the last
/// digit of the push and the rate of the steps.
#[test]
fn those_that_meet_in_the_water_do_not_drive_each_other() {
    let lake = |_: [f64; 2]| Column {
        height: 0.,
        hardness: 1.,
        joints: 0.,
        water_level: Some(2.),
        ..Column::default()
    };
    let raft = || Solid::new(Shape::cuboid([0.75, 0.55, 0.75]), 1.).weighing(350.);
    let float = 2. + 0.55 - 0.35 / 2.25;
    // The fastest of both from the push on, and after 15 s.
    let meet = |with_drum: bool, push: f64, rate: u32| {
        let (other, high, near) = if with_drum {
            (drum(75.).0, 2. - drum(75.).1, 1.15)
        } else {
            (raft(), float, 1.6)
        };
        let mut pool = Domain::new_empty(lake);
        let bodies = Bodies::join(&mut pool);
        let at = |x: f64, y: f64| Pose::at(Location::new(x, y, 0.));
        let one = bodies.add(&mut pool, raft(), at(0., float));
        let two = bodies.add(
            &mut pool,
            other,
            Pose {
                at: Location::new(near, high, 0.3),
                ..at(0., 0.)
            },
        );
        let dt = 1. / f64::from(rate);
        (0..rate / 2).for_each(|_| pool.step_empty(dt, Location::ZERO));
        bodies.push(
            &mut pool,
            one,
            Location::new(0., 2., 0.),
            [350. * push, 0., 0.],
        );
        let mut most = [0_f64; 2];
        for tick in 0..rate * 25 {
            pool.step_empty(dt, Location::ZERO);
            let fast = [one, two]
                .map(|body| bodies.state(&pool, body).unwrap().twist)
                .map(|v| v[0].hypot(v[2]));
            let fast = fast[0].max(fast[1]);
            most = [
                most[0].max(fast),
                if tick > rate * 15 {
                    most[1].max(fast)
                } else {
                    most[1]
                },
            ];
        }
        most
    };
    for (name, with_drum) in [("crate", false), ("drum", true)] {
        let runs = [
            (0.3, 60),
            (0.3 + 1e-6, 60),
            (0.3 + 2e-6, 60),
            (0.3, 15),
            (0.3, 240),
        ];
        let most: Vec<[f64; 2]> = std::thread::scope(|s| {
            let runs = runs.map(|(push, rate)| s.spawn(move || meet(with_drum, push, rate)));
            runs.into_iter().map(|r| r.join().unwrap()).collect()
        });
        assert!(
            most.iter().all(|m| m[0] < 0.35 && m[1] < 0.1),
            "with a {name} they go at {most:.3?} m/s, at first and after 15 s"
        );
    }
}

/// Where the ground pulls with a sixth, a drum floats as deep and swings slower by the root of
/// that. It does not jump when that changes while it floats, and wakes.
#[test]
fn a_drum_floats_as_deep_on_the_moon() {
    let mut pool = tank(false);
    let bodies = Bodies::join(&mut pool);
    let (solid, draft) = drum(75.);
    let one = bodies.add(
        &mut pool,
        solid,
        Pose::at(Location::new(0., DEEP - draft, 0.)),
    );
    assert!(rests_in_time(&bodies, &mut pool, one));
    let still = height(&bodies, &pool, one);
    let port = pool.ports().gravity;
    let earth = pool.graph().look(&port).clone();
    let mut swings = |share: f64| {
        assert!(rests_in_time(&bodies, &mut pool, one));
        *pool.graph_mut().edit(&port) = earth.times(share);
        let mut far = 0_f64;
        for _ in 0..180 {
            pool.step_empty(TICK, Location::ZERO);
            far = far.max((height(&bodies, &pool, one) - still).abs());
        }
        assert!(far < 0.01, "it jumped by {far} m at {share} of the pull");
        let at = bodies.pose(&pool, one).unwrap().at;
        bodies.push(&mut pool, one, at, [0., -75. * 0.4 * share.sqrt(), 0.]);
        // From the first time that it comes up through its rest to the second.
        let (mut last, mut ups) = (0., vec![]);
        for tick in 0..60 * 20 {
            pool.step_empty(TICK, Location::ZERO);
            let now = height(&bodies, &pool, one) - still;
            if last < 0. && now >= 0. {
                ups.push(f64::from(tick) * TICK);
            }
            last = now;
            if ups.len() == 2 {
                break;
            }
        }
        assert_eq!(ups.len(), 2, "it does not swing at {share}");
        ups[1] - ups[0]
    };
    let (here, there) = (swings(1.), swings(1.62 / 9.81));
    let law = (9.81_f64 / 1.62).sqrt();
    println!("{here} s and {there} s");
    assert!(
        (there / here / law - 1.).abs() < 0.12,
        "{here} s and {there} s"
    );
}

/// Dry sleepers straddling a tile boundary ignore global swells while their tiles stay dry,
/// wake when water floods onto them at any frame rate, and wet sleepers wake when their
/// pool drains away.
#[test]
fn dry_sleepers_ignore_distant_swells_and_wake_for_flood_or_drain() {
    let dry = |_: [f64; 2]| Column {
        hardness: 1.,
        joints: 0.,
        ..Column::default()
    };
    let wood = Solid::new(Shape::cuboid([0.4, 0.25, 0.4]), 1.).weighing(45.);
    // Straddle the tile boundary at x = 16 * 9/64 = 2.25 m so the sleeper watches two tiles.
    let seam = Location::new(2.25, 0.251, 0.);
    let pour = Brush {
        tool: Tool::PourWater,
        radius: 6.,
        strength: 1.,
        ..Brush::default()
    };
    let corner = Location::new(-0.5, 0., -2.5);
    for rate in [30_u32, 60, 144] {
        let dt = 1. / f64::from(rate);
        let mut world = Domain::new_box(dry, [[-0.75, -3.], [5.25, 3.]]);
        let bodies = Bodies::join(&mut world);
        let one = bodies.add(&mut world, wood.clone(), Pose::at(seam));
        for _ in 0..rate * 4 {
            world.step_empty(dt, seam);
            if bodies.rests(&world, one) {
                break;
            }
        }
        assert!(
            bodies.rests(&world, one),
            "dry crate did not sleep at {rate} Hz"
        );
        // Inject a global swell wave field while the ground under the crate remains dry.
        world.step_with(dt, seam, |ground, _, _| {
            let n = 16;
            let cells = vec![[0.15_f32, 0.]; n * n];
            ground.waves().unwrap().give(&Gift {
                chart: 0,
                corner: [0, 0],
                size: [n; 2],
                cells: &cells,
            });
        });
        assert!(
            !world.swell().is_empty(),
            "swell did not activate at {rate} Hz"
        );
        for _ in 0..rate {
            world.step_empty(dt, seam);
            assert!(
                bodies.rests(&world, one),
                "dry sleeper woke under a distant swell at {rate} Hz"
            );
        }
        // Now flood the dry tiles under the crate: it must wake and float up.
        let mut steps = 0;
        while (world.sample(seam).water < 0.7 || world.sample(corner).water < 0.65)
            && steps < rate * 6
        {
            world.brush(seam, pour, 0.05);
            world.step_empty(dt, seam);
            steps += 1;
        }
        for _ in 0..rate * 3 {
            world.step_empty(dt, seam);
        }
        let depth = world.sample(seam).water;
        assert!(
            depth > 0.55,
            "box did not fill to 0.55 m: depth={depth} m at {rate} Hz"
        );
        let up = height(&bodies, &world, one);
        assert!(
            up > 0.5,
            "flooded sleeper rose only to {up} m in {depth} m of water at {rate} Hz"
        );
    }

    // A wet sleeper in a perched pool must wake and settle to the bed once the pool drains.
    let perched = |[x, _]: [f64; 2]| {
        if x <= 1.8 {
            Column {
                height: 0.,
                hardness: 1.,
                joints: 0.,
                water_level: Some(0.8),
                ..Column::default()
            }
        } else if x <= 2.3 {
            Column {
                height: 1.0,
                hardness: 0.05,
                joints: 0.,
                ..Column::default()
            }
        } else {
            Column {
                height: -2.0,
                hardness: 1.,
                joints: 0.,
                ..Column::default()
            }
        }
    };
    let mut basin = Domain::new_box(perched, [[-2.0, -2.0], [5.0, 2.0]]);
    let bodies = Bodies::join(&mut basin);
    let at = Location::new(0., 0.7, 0.);
    let floater = bodies.add(&mut basin, wood, Pose::at(at));
    assert!(rests_in_time(&bodies, &mut basin, floater));
    let before = height(&bodies, &basin, floater);
    assert!(before > 0.65, "floater started too low: {before} m");
    let dig = Brush {
        tool: Tool::Excavate,
        radius: 0.6,
        strength: 1.,
        ..Brush::default()
    };
    for _ in 0..60 {
        basin.brush(Location::new(2.05, 0., 0.), dig, 0.2);
        basin.step_empty(TICK, Location::ZERO);
    }
    for _ in 0..360 {
        basin.step_empty(TICK, Location::ZERO);
    }
    let after = height(&bodies, &basin, floater);
    assert!(
        after < before - 0.25,
        "draining pool left sleeper floating: before={before} m after={after} m water={}",
        basin.sample(at).water
    );
}

/// A resting body whose centre of mass sits over a dry tile while its submerged end displaces
/// calm water across the tile boundary must stay asleep, and still wake when that wet tile drains.
#[test]
fn wet_sleeper_with_dry_com_across_tile_boundary_stays_asleep_until_pool_drains() {
    // Tile boundary along X is at 16 * 9/64 = 2.25 m; Z in [0.3, 1.9] stays inside tile z = 0.
    // Tile [0, 0] (x in [0.9, 2.25)) holds calm water at y = 0.25 m; tile [1, 0] (x >= 2.25) is
    // dry rock at y = 0.30 m. An excavatable dam at x in [0.5, 0.9] holds the pool above a -2 m drain.
    let shore = |[x, _]: [f64; 2]| {
        if x < 0.5 {
            Column {
                height: -2.0,
                hardness: 1.,
                joints: 0.,
                ..Column::default()
            }
        } else if x < 0.9 {
            Column {
                height: 0.5,
                hardness: 0.05,
                joints: 0.,
                ..Column::default()
            }
        } else if x < 2.25 {
            Column {
                height: 0.0,
                hardness: 1.,
                joints: 0.,
                water_level: Some(0.25),
                ..Column::default()
            }
        } else {
            Column {
                height: 0.30,
                hardness: 1.,
                joints: 0.,
                ..Column::default()
            }
        }
    };
    let mut world = Domain::new_box(shore, [[-0.5, 0.3], [3.6, 1.9]]);
    let bodies = Bodies::join(&mut world);
    // Heavy main block resting on the dry shelf (x >= 2.37) with a lighter submerged leg
    // extending into the wet pool (x in [1.67, 2.07]) so combined CoM sits inside dry tile [1, 0].
    let shelf_block = Part::new(Shape::cuboid([0.35, 0.2, 0.35]), 2400.).at([0.45, 0.2, 0.]);
    let wet_leg = Part::new(Shape::cuboid([0.20, 0.2, 0.35]), 400.).at([-0.40, -0.05, 0.]);
    let straddler = Solid::of([shelf_block, wet_leg]).rubbing(0.8);
    // Pose::at positions the solid origin (not CoM): placing it at (2.27, 0.307, 1.1) puts
    // shelf_block on x in [2.37, 3.07] (y_bot = 0.307), wet_leg in x in [1.67, 2.07]
    // (y in [0.057, 0.457]), and CoM at x ~= 2.65 m inside dry tile [1, 0].
    let one = bodies.add(
        &mut world,
        straddler,
        Pose::at(Location::new(2.27, 0.301, 1.1)),
    );
    let focus = Location::new(2.25, 0., 1.1);
    // Let the initial placement splash dampen out before checking calm sleep persistence.
    for _ in 0..180 {
        world.step_empty(TICK, focus);
    }
    for _ in 0..60 * 5 {
        world.step_empty(TICK, focus);
        if bodies.rests(&world, one) {
            break;
        }
    }
    assert!(
        bodies.rests(&world, one),
        "straddling body did not settle to sleep"
    );
    let com = bodies.state(&world, one).unwrap().at;
    let leg_probe = Location::new(1.87, 0., 1.1);
    assert!(
        com.relative_to(Location::ZERO)[0] > 2.35 && world.sample(com).water == 0.,
        "expected CoM on dry tile 1, got com={:?} water={}",
        com.relative_to(Location::ZERO),
        world.sample(com).water
    );
    assert!(
        world.sample(leg_probe).water > 0.15,
        "expected wet pool under submerged end, got water={}",
        world.sample(leg_probe).water
    );

    // Calm water: sleeper must stay asleep across ticks (must not wake on dry CoM tile).
    for tick in 0..60 {
        world.step_empty(TICK, focus);
        assert!(
            bodies.rests(&world, one),
            "wet sleeper with dry CoM woke on calm tick {tick}"
        );
    }

    // Drain tile [0, 0] completely: sleeper must wake once its displaced water drains away.
    let dig = Brush {
        tool: Tool::Excavate,
        radius: 1.2,
        strength: 1.,
        ..Brush::default()
    };
    let mut woke = false;
    for _ in 0..60 {
        world.brush(Location::new(0.7, 0., 1.1), dig, 0.25);
        world.step_empty(TICK, focus);
        if !bodies.rests(&world, one) {
            woke = true;
        }
    }
    for _ in 0..300 {
        world.step_empty(TICK, focus);
        if !bodies.rests(&world, one) {
            woke = true;
            break;
        }
    }
    assert!(
        woke,
        "draining the wet tile holding the submerged end must wake the sleeper (water={})",
        world.sample(leg_probe).water
    );
}

/// A harbour 1.9 m deep before a yard 1.25 m over the water, and a cast block that nothing
/// moves on the edge between them, 2 cm higher than the yard. The water begins at `level`.
fn quay(level: impl Fn(f64) -> f64 + Send + Sync + 'static) -> (Domain, Bodies, Slot) {
    let ground = move |[x, _]: [f64; 2]| Column {
        height: if x > 0. { YARD } else { -1.9 },
        hardness: 1.,
        joints: 0.,
        water_level: Some(level(x)),
        ..Column::default()
    };
    // The block reaches out of both sides.
    let wide = 16. * oxel_ground::CELL;
    let mut pool = Domain::new_box(ground, [[-5.6, -wide], [3.4, wide]]);
    let bodies = Bodies::join(&mut pool);
    let block = Solid::of([Part::new(Shape::cuboid([0.45, 1.585, wide + 0.2]), 2400.)]);
    let block = bodies.lay(
        &mut pool,
        block,
        Pose::at(Location::new(0., -0.315, 0.)),
        true,
    );
    // Nobody bumps into it. It has its place in the water all the same.
    for _ in 0..3 {
        pool.step_empty(TICK, Location::ZERO);
    }
    let went = pool.diagnostics().edit_water_m3;
    assert!(went < -1.5, "it took the place of {} m³", -went);
    (pool, bodies, block)
}
const YARD: f64 = 1.25;
/// Water on the yard, m³, and the height of that in the harbour a hand's breadth before the
/// block, m.
fn spilt(pool: &Domain) -> (f64, f64) {
    let cell = oxel_ground::CELL;
    let mut sum = 0.;
    for i in 4..24 {
        for j in -16..16 {
            let at = |k: i32| (f64::from(k) + 0.5) * cell;
            sum += pool.sample(Location::new(at(i), 0., at(j))).water * cell * cell;
        }
    }
    let before = pool.sample(Location::new(-0.65, 0., 0.07));
    (sum, before.height + before.water)
}

/// The wake of a boat went into the block, up inside it and over the yard behind.
#[test]
fn a_wall_that_stands_for_good_holds_back_a_wave() {
    // Half of a step of 40 cm runs at the wall, which throws it back twice as high.
    let (mut pool, ..) = quay(|x| if x < -2.8 { 0.4 } else { 0. });
    let (mut highest, mut inside) = (0_f64, 0_f64);
    for _ in 0..60 * 12 {
        pool.step_empty(TICK, Location::ZERO);
        let (yard, before) = spilt(&pool);
        highest = highest.max(before);
        inside = inside.max(pool.sample(Location::new(-0.21, 0., 0.07)).liquid);
        assert!(
            yard < 1e-6,
            "{yard} m³ on the yard after a wave of {highest} m"
        );
    }
    assert!(
        (0.25..0.9).contains(&highest),
        "the wave rose to {highest} m"
    );
    assert!(
        inside < 1e-6,
        "{inside} m of a wave of {highest} m went into the block"
    );
}

/// A film on the yard is no part of the lake that a block stands in. Its level counted as
/// much, so that the block pushed ever more of the lake up to it.
#[test]
fn a_film_behind_a_wall_does_not_draw_the_lake_up() {
    let (mut pool, ..) = quay(|x| if x > 0. { YARD + 0.004 } else { 0. });
    let (begin, _) = spilt(&pool);
    assert!(begin > 0.01, "{begin} m³ on the yard at first");
    let mut off = [0_f64; 2];
    for _ in 0..60 * 12 {
        pool.step_empty(TICK, Location::ZERO);
        let (yard, before) = spilt(&pool);
        off = [off[0].max(yard - begin), off[1].max(before.abs())];
    }
    assert!(
        off[0] < 1e-6 && off[1] < 2e-3,
        "{} m³ more on the yard, and the lake at the wall went {} m",
        off[0],
        off[1]
    );
}

/// The water of a pool within these cells, m³.
fn free(pool: &Domain, [across, along]: [std::ops::Range<i128>; 2]) -> f64 {
    let cells = across.flat_map(|i| along.clone().map(move |j| [i, j]));
    let depths = cells.map(|cell| pool.physics_cell(cell).env.water.depth);
    depths.sum::<f64>() * oxel_ground::CELL.powi(2)
}

/// The world puts a block away when everybody goes, and back when somebody comes. Water fills
/// its place and goes again, so that no wave runs either time, and in the end there is as much
/// as before.
#[test]
fn a_block_that_goes_and_comes_back_leaves_the_lake_as_it_was() {
    let (mut pool, bodies, block) = quay(|_| 0.);
    let all = |pool: &Domain| free(pool, [-40..24, -16..16]);
    let edits = |pool: &Domain| pool.diagnostics().edit_water_m3;
    // Lowest and highest water at the wall in four seconds.
    let sways = |pool: &mut Domain| {
        (0..60 * 4).fold([f64::MAX, f64::MIN], |[low, high], _| {
            pool.step_empty(TICK, Location::ZERO);
            let level = spilt(pool).1;
            [low.min(level), high.max(level)]
        })
    };
    let rested = sways(&mut pool);
    let (had, went) = (all(&pool), edits(&pool));
    let quiet = |now: [f64; 2], what: &str| {
        let more = [rested[0] - now[0], now[1] - rested[1]];
        assert!(
            more.iter().all(|v| *v < 0.01),
            "the lake swayed {rested:?} m, and {now:?} m when the block {what}"
        );
    };
    assert!(bodies.put_away(&mut pool, block));
    let came = edits(&pool) - went;
    assert!(came > 1.5, "{came} m³ fill the place of the block");
    let more = all(&pool) - had - came;
    assert!(more.abs() < 1e-6, "{more} m³ are not booked");
    quiet(sways(&mut pool), "went");
    let wide = 16. * oxel_ground::CELL;
    let same = Solid::of([Part::new(Shape::cuboid([0.45, 1.585, wide + 0.2]), 2400.)]);
    let at = Pose::at(Location::new(0., -0.315, 0.));
    bodies.lay(&mut pool, same, at, true);
    quiet(sways(&mut pool), "came back");
    let [more, net] = [all(&pool) - had, edits(&pool) - went];
    assert!(
        more.abs() < 0.02 && net.abs() < 0.02,
        "{more} m³ more, {net} m³ of edits"
    );
}

/// The same for a crate that fell into the water and floats. Nothing made room for it at
/// first, and the world gained as much water as it had pushed aside.
#[test]
fn a_crate_that_floats_goes_and_comes_back_too() {
    let mut pool = tank(false);
    let bodies = Bodies::join(&mut pool);
    let wood = || Solid::of([Part::new(Shape::cuboid([0.3; 3]), 500.)]);
    let above = Pose::at(Location::new(0., DEEP + 0.8, 0.));
    let one = bodies.add(&mut pool, wood(), above);
    let mut last = [0.; 3];
    for tick in 0..60 * 30 {
        pool.step_empty(TICK, Location::ZERO);
        if tick % 600 == 599 {
            last[tick / 600] = height(&bodies, &pool, one) - DEEP;
        }
    }
    let floats = height(&bodies, &pool, one) - DEEP;
    assert!(floats.abs() < 0.1, "it is {floats} m off the water");
    let all = |pool: &Domain| free(pool, [-19..19, -19..19]);
    let had = all(&pool);
    let edits = pool.diagnostics().edit_water_m3;
    assert!(edits.abs() < 1e-9, "{edits} m³ made room for it");
    let pose = bodies.pose(&pool, one).expect("it floats");
    assert!(bodies.put_away(&mut pool, one));
    let place = all(&pool) - had;
    assert!(
        (place - 0.108).abs() < 0.01,
        "{place} m³ fill its place, off the water by {last:?} m"
    );
    for _ in 0..60 {
        pool.step_empty(TICK, Location::ZERO);
    }
    // It sleeps, and has no place in the water until something touches it.
    let one = bodies.lay(&mut pool, wood(), pose, false);
    bodies.push(&mut pool, one, pose.at, [0., -1., 0.]);
    for _ in 0..3 {
        pool.step_empty(TICK, Location::ZERO);
    }
    let more = all(&pool) - had;
    assert!(more.abs() < 0.01, "{more} m³ more than before it went");
}

/// Dry land, with a ditch through it that a wall of 8 m stands across. All its corners stay
/// dry. Behind a step of `head` m the ditch is full.
fn ditch(head: f64, wide: bool, half: f64) -> (Domain, Bodies, Slot) {
    let ground = move |[x, z]: [f64; 2]| {
        let height = if (z - 0.07).abs() < half { -0.5 } else { 0.6 };
        Column {
            height,
            hardness: 1.,
            joints: 0.,
            water_level: Some(if x < -2.6 { height.max(head) } else { height }),
            ..Column::default()
        }
    };
    let mut land = if wide {
        Domain::new_empty(ground)
    } else {
        Domain::new_box(ground, [[-6., -4.5], [6., 4.5]])
    };
    let bodies = Bodies::join(&mut land);
    let wall = Solid::of([Part::new(Shape::cuboid([0.35, 1., 4.]), 2400.)]);
    let wall = bodies.lay(&mut land, wall, Pose::at(Location::new(0., 0.2, 0.)), true);
    (land, bodies, wall)
}

/// Water that rose later reached a long wall between its corners, and ran on through it.
#[test]
fn a_ditch_that_fills_later_stops_at_the_wall_across_it() {
    let (mut land, ..) = ditch(0.4, false, 0.7);
    let (mut before, mut behind) = (0_f64, 0_f64);
    for _ in 0..60 * 8 {
        land.step_empty(TICK, Location::ZERO);
        before = before.max(land.sample(Location::new(-0.65, 0., 0.07)).water);
        behind = behind.max(land.sample(Location::new(0.9, 0., 0.07)).water);
    }
    assert!(before > 0.2, "{before} m of water came to the wall");
    assert!(
        behind < 0.01,
        "{behind} m went through the wall, of {before} m"
    );
    // It notices the first of it when that is already under its edge.
    let room = land.diagnostics().edit_water_m3;
    assert!(
        room.abs() < 2e-3,
        "{room} m³ made room for a wall that was there first"
    );
}

/// The same while everybody is far away, so that wider cells do for the ditch. They let the
/// water run through the wall, which never heard of it.
#[test]
fn a_ditch_that_fills_far_away_stops_at_the_wall_too() {
    // The narrow one is a single cell wide. A few litres are through there before the mean of
    // the wider cells tells the wall.
    for (half, most) in [(0.7, 0.03), (0.07, 0.08)] {
        let (mut land, ..) = ditch(0.4, true, half);
        for _ in 0..30 {
            land.step_empty(TICK, Location::ZERO);
        }
        let (mut before, mut behind) = (0_f64, 0_f64);
        for _ in 0..60 * 12 {
            land.step_empty(TICK, Location::new(0., 0., 26.));
            before = before.max(land.sample(Location::new(-0.9, 0., 0.07)).water);
            behind = behind.max(land.sample(Location::new(2.6, 0., 0.07)).water);
        }
        assert!(before > 0.2, "{before} m of water came to the wall");
        assert!(
            behind < most,
            "{behind} m went through the wall, of {before} m in a ditch of {half} m"
        );
    }
}

/// Waves run along a shore, and a wall stands dry beside it in the same tile. When everybody
/// goes, wider cells do for that water. The wall had them refined to see whether it is still
/// dry, let go, and began again.
#[test]
fn a_dry_wall_lets_its_tiles_rest() {
    let ground = |[x, _]: [f64; 2]| Column {
        height: if x > 1. { 0.6 } else { -1.2 },
        hardness: 1.,
        joints: 0.,
        water_level: Some(if x < -20. { 0.3 } else { 0. }),
        ..Column::default()
    };
    let mut land = Domain::new_empty(ground);
    let bodies = Bodies::join(&mut land);
    let wall = Solid::of([Part::new(Shape::cuboid([0.2, 0.5, 0.3]), 2400.)]);
    let at = Pose::at(Location::new(1.6, 1., 0.9));
    bodies.lay(&mut land, wall, at, true);
    let here = Location::new(0.6, 0., 0.9);
    for _ in 0..30 {
        land.step_empty(TICK, here);
    }
    // Whether its tile is there in full detail. From far away a still one is not there at all.
    let pitch = |land: &Domain| land.contact_patch(here).map(|(_, pitch, _)| pitch);
    assert_eq!(pitch(&land), Some(oxel_ground::CELL));
    let (mut fine, mut wide) = (0, 0);
    for tick in 0..60 * 8 {
        land.step_empty(TICK, Location::new(-26., 0., 0.));
        if tick >= 60 {
            match pitch(&land) {
                Some(pitch) if pitch == oxel_ground::CELL => fine += 1,
                Some(_) => wide += 1,
                None => {}
            }
        }
    }
    assert!(wide > 60, "its tile had moving water in {wide} ticks");
    assert_eq!(
        fine, 0,
        "ticks in which the wall held its tile in fine cells"
    );
}

/// Something ran into a block of the quay. It is awake for that, but it stands as firm as
/// before, so the world may still put it away.
#[test]
fn a_block_that_somebody_ran_into_still_rests() {
    let (mut pool, bodies, block) = quay(|_| 0.);
    let took = pool.diagnostics().edit_water_m3;
    bodies.push(&mut pool, block, Location::ZERO, [5e4, 0., 0.]);
    let mut off = 0_f64;
    for _ in 0..60 {
        pool.step_empty(TICK, Location::ZERO);
        assert!(bodies.rests(&pool, block));
        off = off.max(spilt(&pool).1.abs());
    }
    assert!(off < 1e-3, "the lake at the wall went {off} m");
    let more = pool.diagnostics().edit_water_m3 - took;
    assert!(more.abs() < 1e-6, "{more} m³ went again");
}

/// Somebody leads a block out into the harbour and holds it still there. That makes no wall of
/// it, which would take the water out of its place once more.
#[test]
fn a_block_that_is_led_and_stops_is_no_wall() {
    let (mut pool, bodies, block) = quay(|_| 0.);
    let mut led = |speed: f64| {
        assert!(bodies.lead(&mut pool, block, Some([[speed, 0., 0.], [0.; 3]])));
        (0..60).for_each(|_| pool.step_empty(TICK, Location::ZERO));
        pool.diagnostics().edit_water_m3
    };
    let [goes, stands] = [led(-0.4), led(0.)];
    let more = stands - goes;
    assert!(more.abs() < 1e-9, "{more} m³ went when it stopped");
}

/// A world keeps bodies only where somebody is. The lake fell into the hole that one left,
/// and that wave went over the quay.
#[test]
fn a_block_that_is_put_away_leaves_no_hole() {
    let (mut pool, bodies, block) = quay(|_| 0.);
    let area = oxel_ground::CELL.powi(2);
    // In the harbour, m³. A row beyond the wall of the pool is no part of it.
    let holds = |pool: &Domain| -> f64 {
        let cells = (-40..0).flat_map(|i| (-16..16).map(move |j| [i, j]));
        let depths = cells.map(|cell| pool.physics_cell(cell).env.water.depth);
        area * depths.sum::<f64>()
    };
    let (had, went) = (holds(&pool), pool.diagnostics().edit_water_m3);
    assert!(bodies.put_away(&mut pool, block));
    let full = 40. * 32. * 1.9 * area;
    let has = holds(&pool);
    assert!((has - full).abs() < 1e-6, "{has} m³ of {full}");
    let came = pool.diagnostics().edit_water_m3 - went;
    assert!(came >= has - had - 1e-6, "{came} m³ are booked");
    let mut off = 0_f64;
    for _ in 0..60 * 4 {
        pool.step_empty(TICK, Location::ZERO);
        off = off.max(spilt(&pool).1.abs());
    }
    // The bump alone makes ripples of 2 mm. The hole was good for 0.9 m.
    assert!(off < 5e-3, "the lake at the wall went {off} m");
}

/// Nobody is near, so the lake moves in wider cells. A block in the quay lost its place in the
/// water whenever that happened, and threw metres of water over the edge when it was back.
#[test]
fn a_wall_keeps_its_place_in_the_water_when_everybody_goes() {
    let ground = |[x, _]: [f64; 2]| Column {
        height: if x > 0. { YARD } else { -1.9 },
        hardness: 1.,
        joints: 0.,
        water_level: Some(if x < -20. { 0.3 } else { 0. }),
        ..Column::default()
    };
    let mut lake = Domain::new_empty(ground);
    let bodies = Bodies::join(&mut lake);
    let block = Solid::of([Part::new(Shape::cuboid([0.45, 1.585, 1.3]), 2400.)]);
    let at = Pose::at(Location::new(0., -0.315, 0.));
    lake.step_empty(TICK, Location::ZERO);
    bodies.lay(&mut lake, block, at, true);
    let inside = Location::new(-0.21, 0., 0.07);
    for tick in 0..60 * 16 {
        // To and fro along the water, near enough to hear the block and too far to see its tile
        // in full detail for most of the time.
        let away = 14. + 12. * (0.4 * f64::from(tick) * TICK).sin();
        lake.step_empty(TICK, Location::new(-away, 0., 0.));
        if tick < 3 {
            continue;
        }
        let seen = lake.sample(inside);
        assert!(
            seen.water > 1.5,
            "a hole of {} m in the wall in tick {tick}",
            1.9 - seen.water
        );
        let yard = lake.sample(Location::new(0.63, 0., 0.07)).liquid;
        assert!(yard < 1e-6, "{yard} m on the yard in tick {tick}");
    }
}
