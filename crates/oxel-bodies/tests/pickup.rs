//! The pickup and these bodies in one another's way.
use oxel_bodies::{Bodies, Pose, Shape, Solid};
use oxel_ground::{Column, Controls, Domain, Location, systems::TICK};

const PICKUP: f64 = 1650.;

fn road() -> Domain {
    Domain::new_with_pickup(|_: [f64; 2]| Column {
        hardness: 1.,
        joints: 0.,
        ..Column::default()
    })
}
fn run(world: &mut Domain, seconds: f64, controls: Controls) {
    for _ in 0..(seconds / TICK).round() as usize {
        world.step(TICK, controls);
    }
}
/// How the pickup goes, m/s.
fn velocity(world: &Domain) -> [f64; 3] {
    let [x, y, z, ..] = world
        .graph()
        .look(&world.ports().bodies)
        .last(Domain::PICKUP)
        .expect("the pickup is there")[0]
        .twist;
    [x, y, z]
}
/// A way of the pickup, in the axes of the world.
fn turned(world: &Domain, own: [f64; 3]) -> [f64; 3] {
    oxel_systems::math::rotate(world.pose().orientation, own)
}

/// It hits a crate of 400 kg at 6 m/s. That stands on ice, or the road would take a
/// part. In the tenth of a second of the blow the tyres change little, so what the
/// one loses the other gets.
#[test]
fn a_blow_moves_both() {
    let mut world = road();
    let bodies = Bodies::join(&mut world);
    let fast = |world: &Domain| velocity(world)[0].hypot(velocity(world)[2]);
    while fast(&world) < 6. {
        run(
            &mut world,
            TICK,
            Controls {
                throttle: 0.6,
                ..Controls::default()
            },
        );
    }
    // It rolls. While engine and wheels still run faster than the road they push on.
    run(&mut world, 0.5, Controls::default());
    let [ahead, up] = [[0., 0., 3.1], [0., 1., 0.]].map(|v| turned(&world, v));
    let nose = world.pose().position.translated(ahead);
    let place = Location {
        local: [nose.local[0], 0.41, nose.local[2]],
        ..nose
    };
    assert!(up[1] > 0.99);
    let wood = Solid::new(Shape::cuboid([0.4; 3]), 400. / 0.512).rubbing(0.02);
    let turn = world.pose().orientation;
    let one = bodies.add(&mut world, wood, Pose { at: place, turn });
    let along = turned(&world, [0., 0., 1.]);
    let speed = |v: [f64; 3]| v[0] * along[0] + v[2] * along[2];
    let mut moves = vec![];
    for _ in 0..24 {
        run(&mut world, TICK, Controls::default());
        let crate_ = bodies.state(&world, one).unwrap().twist;
        moves.push([
            speed(velocity(&world)),
            speed([crate_[0], crate_[1], crate_[2]]),
        ]);
    }
    println!("{moves:.2?}");
    let hit = moves
        .iter()
        .position(|m| m[1] > 0.5)
        .expect("it drives into the crate");
    let [before, after] = [moves[hit - 1], moves[hit + 6]];
    let (lost, got) = (PICKUP * (before[0] - after[0]), 400. * after[1]);
    println!("the pickup lost {lost:.0} N s, the crate got {got:.0}");
    assert!(
        after[1] > after[0] - 0.3,
        "the crate is slower than the bumper behind it"
    );
    assert!(
        (lost - got).abs() < 0.05 * got,
        "{lost} N s lost, {got} got"
    );
}
/// Its owner learns of a blow a tick later. Until then the same blow may not come
/// twice, wherever in a tick they meet.
#[test]
fn a_heavy_block_gets_one_blow() {
    const HEAVY: f64 = 1000.;
    for gap in [0., 0.02, 0.04, 0.06] {
        let mut world = road();
        let bodies = Bodies::join(&mut world);
        let fast = |world: &Domain| velocity(world)[0].hypot(velocity(world)[2]);
        while fast(&world) < 5. {
            run(
                &mut world,
                TICK,
                Controls {
                    throttle: 0.6,
                    ..Controls::default()
                },
            );
        }
        let nose = world
            .pose()
            .position
            .translated(turned(&world, [0., 0., 3.1 + gap]));
        let place = Location {
            local: [nose.local[0], 0.41, nose.local[2]],
            ..nose
        };
        // On ice, so that the road takes little of it.
        let block = Solid::new(Shape::cuboid([0.4; 3]), HEAVY / 0.512).rubbing(0.02);
        let (turn, back) = (world.pose().orientation, block.bounce);
        let one = bodies.add(&mut world, block, Pose { at: place, turn });
        let along = turned(&world, [0., 0., 1.]);
        let speeds = |world: &Domain| {
            let twist = bodies.state(world, one).unwrap().twist;
            [velocity(world), [twist[0], twist[1], twist[2]]]
                .map(|v| v[0] * along[0] + v[2] * along[2])
        };
        let (mut before, mut most) = (0., 0f64);
        for _ in 0..30 {
            let was = speeds(&world);
            run(&mut world, TICK, Controls::default());
            let now = speeds(&world);
            if now[1] < 0.1 {
                before = was[0];
            }
            most = most.max(now[1]);
        }
        let law = (1. + back) * PICKUP * before / (PICKUP + HEAVY);
        println!(
            "{gap} m: {before:.2} m/s before, the block gets {most:.2}, one blow gives {law:.2}"
        );
        assert!(
            (0.85..1.1).contains(&(most / law)),
            "{most} m/s where one blow gives {law}"
        );
    }
}
/// A crate on the bed of the parked pickup weighs on its springs and sleeps there.
#[test]
fn a_load_lies_on_the_bed() {
    let mut world = road();
    let bodies = Bodies::join(&mut world);
    let brake = Controls {
        brake: true,
        ..Controls::default()
    };
    run(&mut world, 2., brake);
    let bears = |world: &Domain| world.pose().wheels.iter().map(|w| w.load).sum::<f64>();
    let (empty, high) = (bears(&world), world.pose().position.local[1]);
    let bed = world
        .pose()
        .position
        .translated(turned(&world, [0., 0.35, -1.3]));
    let load = Solid::new(Shape::cuboid([0.4, 0.25, 0.4]), 625.);
    let turn = world.pose().orientation;
    let one = bodies.add(&mut world, load, Pose { at: bed, turn });
    run(&mut world, 8., brake);
    let sat = high - world.pose().position.local[1];
    let more = (bears(&world) - empty) / 9.81;
    let [x, y, z] = bodies
        .pose(&world, one)
        .unwrap()
        .at
        .relative_to(world.pose().position);
    println!(
        "{more:.1} kg more on the wheels, {sat:.3} m lower, the load at {x:.3} {y:.3} {z:.3}, rests {}",
        bodies.rests(&world, one)
    );
    assert!((more - 200.).abs() < 10., "{more} kg");
    assert!(sat > 0.01 && x.hypot(z) < 1.6 && y > 0.2);
    assert!(
        bodies.rests(&world, one),
        "{:?}",
        bodies.state(&world, one).unwrap().twist
    );
    let parked = world.pose().position;
    run(&mut world, 1., brake);
    assert_eq!(world.pose().position, parked);
    assert!(bodies.rests(&world, one));
}
/// A load that grips well stays where it lies when the pickup brakes hard. The
/// bodies learn of the braking a tick later than the pickup.
#[test]
fn a_load_that_grips_stays_through_braking() {
    let mut world = road();
    let bodies = Bodies::join(&mut world);
    let brake = Controls {
        brake: true,
        ..Controls::default()
    };
    run(&mut world, 2., brake);
    let bed = world
        .pose()
        .position
        .translated(turned(&world, [0., 0.27, -1.5]));
    let load = Solid::new(Shape::cuboid([0.4, 0.25, 0.4]), 625.).rubbing(2.);
    let turn = world.pose().orientation;
    let one = bodies.add(&mut world, load, Pose { at: bed, turn });
    run(&mut world, 1., brake);
    let speed = |world: &Domain| velocity(world)[0].hypot(velocity(world)[2]);
    while speed(&world) < 10. {
        run(
            &mut world,
            TICK,
            Controls {
                throttle: 0.6,
                ..Controls::default()
            },
        );
    }
    let along = |world: &Domain| {
        let off = bodies
            .pose(world, one)
            .unwrap()
            .at
            .relative_to(world.pose().position);
        (0..3)
            .map(|k| off[k] * turned(world, [0., 0., 1.])[k])
            .sum::<f64>()
    };
    let before = along(&world);
    let mut ticks = 0;
    while speed(&world) > 0.05 {
        run(&mut world, TICK, brake);
        ticks += 1;
    }
    let crept = along(&world) - before;
    println!("{ticks} ticks from 10 m/s, crept {crept:.4} m");
    assert!(
        (60..150).contains(&ticks) && crept.abs() < 0.05,
        "{crept} m in {ticks} ticks"
    );
}
/// A push of nothing rounds too. Whoever has no bodies near drives as before.
#[test]
fn a_world_with_bodies_drives_the_pickup_as_one_without() {
    let [mut with, mut without] = [0; 2].map(|_| {
        Domain::new_with_pickup(|_: [f64; 2]| Column {
            soil: [0., 0., 0.4, 0.],
            ..Column::default()
        })
    });
    let _ = Bodies::join(&mut with);
    for _ in 0..120 {
        for world in [&mut with, &mut without] {
            world.step(
                1. / 60.,
                Controls {
                    throttle: 1.,
                    steer: 0.3,
                    ..Controls::default()
                },
            );
        }
        assert_eq!(
            (with.pose().position, with.pose().orientation),
            (without.pose().position, without.pose().orientation)
        );
    }
}
