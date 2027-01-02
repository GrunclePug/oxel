//! Other physics engines on the same ground, from the examples of
//! `oxel-bodies`: Rapier 2D on a slice of the world, and an engine of one's own.
use crate::{Bench, Rig, tick, ticks};
use oxel_bodies::{Bodies, Pose, Shape, Solid};
use oxel_ground::{CELL, Column, Domain, Location, systems::Slot};

#[path = "../../../../oxel-bodies/examples/flat.rs"]
#[expect(dead_code, reason = "its `main` is for the example alone")]
mod flat;
#[path = "../../../../oxel-bodies/examples/guest.rs"]
#[expect(dead_code, reason = "its `main` is for the example alone")]
mod guest;
use flat::{Flat, Form};
use guest::Balls;

pub const RIGS: &[Rig] = &[
    Rig::new(
        "engines/slice-of-the-world",
        "Archimedes, the balance of momentum, and the same crate in 3D",
        slice,
    ),
    Rig::new(
        "engines/engine-of-your-own",
        "The balance of momentum, and the same ball in oxel-bodies",
        own,
    ),
];

fn run(world: &mut Domain, seconds: f64) {
    for _ in 0..ticks(seconds) {
        world.step_empty(tick(), Location::ZERO);
    }
}
fn dirt() -> Domain {
    let ground = |_: [f64; 2]| Column {
        soil: [0., 0., 0.4, 0.],
        ..Column::default()
    };
    Domain::new_box(ground, [[-6. * CELL; 2], [6. * CELL; 2]])
}

/// Boxes of a 2D engine float in the water of the 3D world and press ruts into its
/// ground.
fn slice(bench: &mut Bench) {
    const DEEP: f64 = 1.2;
    let pond = |_: [f64; 2]| Column {
        hardness: 1.,
        joints: 0.,
        water_level: Some(DEEP),
        ..Column::default()
    };
    let mut world = Domain::new_box(pond, [[-1., -8.], [1., 8.]]);
    let flat = Flat::join(&mut world, Location::new(0.1, 0., 0.), 0., 0.6);
    let level = [(300., -5.), (600., -1.)].map(|(density, at)| {
        let form = Form::Box { half: [0.5, 0.15] };
        (
            density,
            flat.add(&mut world, form, density, [at, DEEP], 0.02),
        )
    });
    // A square beam of half the weight of water stands on an edge. It lies flat only
    // below a share of 0.211 and above 0.789.
    let beam = flat.add(
        &mut world,
        Form::Box { half: [0.25; 2] },
        500.,
        [4., DEEP],
        0.09,
    );
    run(&mut world, 10.);
    // They bob for long, because their waves are left out. So take the mean.
    let all = [level[0].1, level[1].1, beam];
    let mut mean = [[0.; 2]; 3];
    let count = ticks(5.);
    for _ in 0..count {
        run(&mut world, tick());
        for (mean, body) in mean.iter_mut().zip(all) {
            let ([_, y], angle) = flat.place(&world, body);
            *mean = [
                mean[0] + y / f64::from(count),
                mean[1] + angle / f64::from(count),
            ];
        }
    }
    for ((density, _), [y, _]) in level.into_iter().zip(mean) {
        let draught = (DEEP - (y - 0.15)) / 0.3;
        bench
            .near(
                &format!("depth of a floating box of {density} kg/m³ over its height"),
                "1",
                draught,
                density / 1000.,
                0.01,
            )
            .must();
    }
    let tilt = mean[2][1].to_degrees();
    bench
        .near(
            "angle of a square beam of 500 kg/m³",
            "deg",
            tilt.abs(),
            45.,
            1.5,
        )
        .must();

    let mut world = dirt();
    let flat = Flat::join(&mut world, Location::new(0.02, 0., 0.), 0., 0.8);
    // Steel, so that the ground gives way by some millimetres.
    const STEEL: f64 = 7800.;
    let one = flat.add(
        &mut world,
        Form::Box { half: [0.4, 0.3] },
        STEEL,
        [0.03, 0.3],
        0.,
    );
    run(&mut world, 1.5);
    let [has, gave] = flat.books(&world);
    let weight = flat.mass(&world, one) * 9.81 * f64::from(ticks(1.5)) * tick();
    bench
        .near(
            "momentum that nobody booked, over the weight",
            "1",
            (has[0] + gave[0]).hypot(has[1] + gave[1] + weight) / weight,
            0.,
            1e-9,
        )
        .must();
    let rut = |world: &Domain| -world.sample(Location::new(0.02, 0., 0.03)).height;
    let depth = rut(&world);
    let mut world = dirt();
    let bodies = Bodies::join(&mut world);
    let steel = Solid::new(Shape::cuboid([0.4, 0.3, 0.4]), STEEL);
    bodies.add(&mut world, steel, Pose::at(Location::new(0.02, 0.3, 0.03)));
    run(&mut world, 1.5);
    bench.near(
        "rut under a steel block of the slice in dirt, over the same in 3D",
        "1",
        depth / rut(&world),
        1.,
        0.1,
    );
}

/// An engine that knows nothing but balls rolls one over dirt and into a crate.
fn own(bench: &mut Bench) {
    const HEAVY: f64 = 200.;
    let seen = |world: &Domain, ball: Slot| {
        world
            .graph()
            .look(&world.ports().bodies)
            .last(ball)
            .expect("the ball is still there")[0]
    };
    let mut world = dirt();
    let balls = Balls::join(&mut world);
    let ball = balls.add(
        &mut world,
        0.3,
        HEAVY,
        Location::new(-0.9, 0.32, 0.),
        [2., 0., 0.],
    );
    run(&mut world, 1.);
    let [x, y, ..] = seen(&world, ball).twist;
    let gave = balls.booked(&world);
    let weight = HEAVY * 9.81 * f64::from(ticks(1.)) * tick();
    let left = [HEAVY * (x - 2.) + gave[0], HEAVY * y + gave[1] + weight];
    bench
        .near(
            "momentum that nobody booked, over the weight",
            "1",
            left[0].hypot(left[1]) / weight,
            0.,
            1e-9,
        )
        .must();

    // Both engines put the same ball down on dirt.
    // Under a print the world shows cells of 0.14 m, else finer ones. So compare the whole
    // pit, which is the same in both, and not its deepest point.
    let pit = |world: &Domain| {
        let at = |i: i32| 0.02 * f64::from(i);
        let down =
            |x: f64, z: f64| (-world.sample(Location::new(0.02 + x, 0., 0.03 + z)).height).max(0.);
        (-20..=20)
            .flat_map(|i| (-20..=20).map(move |k| (at(i), at(k))))
            .map(|(x, z)| down(x, z))
            .sum::<f64>()
    };
    let mut world = dirt();
    let balls = Balls::join(&mut world);
    balls.add(
        &mut world,
        0.3,
        HEAVY,
        Location::new(0.02, 0.3, 0.03),
        [0.; 3],
    );
    run(&mut world, 2.);
    let first = pit(&world);
    let mut world = dirt();
    let bodies = Bodies::join(&mut world);
    let same = Solid::new(Shape::ball(0.3), 1.).weighing(HEAVY);
    bodies.add(&mut world, same, Pose::at(Location::new(0.02, 0.3, 0.03)));
    run(&mut world, 2.);
    bench.near(
        "pit under a ball in dirt, over the same in oxel-bodies",
        "1",
        first / pit(&world),
        1.,
        0.1,
    );

    // A ball of this engine and a crate of Rapier's on a road. What the ground does
    // in the few ticks of the blow is far less than what they give each other.
    let road = |_: [f64; 2]| Column {
        hardness: 1.,
        joints: 0.,
        ..Column::default()
    };
    let mut world = Domain::new_box(road, [[-6. * CELL; 2], [10. * CELL, 6. * CELL]]);
    let (balls, bodies) = (Balls::join(&mut world), Bodies::join(&mut world));
    let ball = balls.add(
        &mut world,
        0.3,
        HEAVY,
        Location::new(-1., 0.3, 0.),
        [6., 0., 0.],
    );
    let pieces = world.ports().pieces;
    world
        .graph_mut()
        .edit(&pieces)
        .set(ball, Solid::new(Shape::ball(0.3), 1.).pieces());
    let wood = Solid::new(Shape::cuboid([0.3; 3]), 100. / 0.216);
    let one = bodies.add(&mut world, wood, Pose::at(Location::new(0., 0.3, 0.)));
    let state = |world: &Domain| {
        let ball = HEAVY * seen(world, ball).twist[0] + balls.booked(world)[0];
        [
            ball,
            100. * bodies
                .state(world, one)
                .expect("the block is still there")
                .twist[0],
        ]
    };
    let mut before = state(&world);
    let mut fast = 0.;
    while state(&world)[1] < 50. {
        (before, fast) = (state(&world), seen(&world, ball).twist[0]);
        run(&mut world, tick());
    }
    // The ball has what it gets one tick later.
    run(&mut world, 2. * tick());
    let after = state(&world);
    // Both go on together if nothing springs back.
    let least = HEAVY * 100. / (HEAVY + 100.) * fast;
    bench.within(
        "momentum that a crate gets from a ball, over that of a dead blow",
        "1",
        after[1] / least,
        0.9..=1.2,
    );
    bench
        .near(
            "what the ball lost over what the crate got",
            "1",
            (before[0] - after[0]) / after[1],
            1.,
            0.1,
        )
        .must();
}
