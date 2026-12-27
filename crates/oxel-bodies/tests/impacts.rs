//! The short hit inside a long tick, and the support that comes after it.
use oxel_bodies::{Bodies, ImpactMaterial, Part, Pose, Shape, Solid};
use oxel_ground::{Column, Controls, Domain, Location};

fn rock(_: [f64; 2]) -> Column {
    Column {
        hardness: 1.,
        joints: 0.,
        ..Column::default()
    }
}

#[test]
fn impacts_on_rock_report_momentum_and_then_stop() {
    for rate in [15., 60., 240.] {
        let mut world = Domain::new_box(rock, [[-2.; 2], [2.; 2]]);
        let bodies = Bodies::join(&mut world);
        bodies.report_impacts(&mut world, Some(0.25));
        let size = 0.1;
        let stone = Solid::new(Shape::ball(size), 2600.).bouncing(0.);
        let mass = stone.mass();
        let at = Location::new(0.71, 0., -0.66);
        let one = bodies.throw(
            &mut world,
            stone,
            Pose::at(at.translated([0., size, 0.])),
            [0., -4., 0.],
            [0.; 3],
        );
        world.step_empty(1. / rate, at);
        {
            let hits = bodies.impacts(&world);
            assert_eq!(hits.len(), 1, "{rate} Hz: {:?}", &*hits);
            let hit = hits[0];
            assert_eq!(hit.slots, [Some(one), None]);
            assert_eq!(
                hit.material,
                [
                    ImpactMaterial::Solid { density: 2600. },
                    ImpactMaterial::Ground
                ]
            );
            assert_eq!(hit.size, [size, 0.]);
            assert_eq!(hit.radius, [Some(size), None]);
            assert_eq!(hit.mass[1], None);
            assert!((hit.mass[0].unwrap() - mass).abs() < 1e-8);
            assert!((hit.speed - 4.).abs() < 0.1, "{hit:?}");
            assert!((hit.impulse / mass - 4.).abs() < 0.3, "{hit:?}");
            assert!(
                hit.at.relative_to(at).iter().all(|x| x.abs() < 0.01),
                "{hit:?}"
            );
        }
        for _ in 0..rate as usize {
            world.step_empty(1. / rate, at);
            assert!(
                bodies.impacts(&world).is_empty(),
                "{rate} Hz: {:?}",
                &*bodies.impacts(&world)
            );
        }
    }
}

#[test]
fn a_plunge_reports_one_surface_crossing() {
    let mut world = Domain::new_box(
        |p| Column {
            water_level: Some(0.8),
            ..rock(p)
        },
        [[-2.; 2], [2.; 2]],
    );
    let bodies = Bodies::join(&mut world);
    bodies.report_impacts(&mut world, Some(0.25));
    let stone = bodies.throw(
        &mut world,
        Solid::new(Shape::ball(0.12), 2600.),
        Pose::at(Location::new(0., 1.1, 0.)),
        [0., -3., 0.],
        [0.; 3],
    );
    let mut splashes = 0;
    for _ in 0..10 {
        world.step_empty(1. / 60., Location::ZERO);
        for hit in bodies
            .impacts(&world)
            .iter()
            .filter(|h| h.material[1] == ImpactMaterial::Water)
        {
            assert_eq!(hit.slots, [Some(stone), None]);
            assert!(hit.speed > 1. && hit.impulse > 0.);
            assert!((hit.at.local[1] - 0.8).abs() < 0.05);
            splashes += 1;
        }
    }
    assert_eq!(splashes, 1);
}

#[test]
fn impacts_take_relative_speed_and_the_parts_that_met() {
    let mut world = Domain::new_box(rock, [[-2.; 2], [2.; 2]]);
    let bodies = Bodies::join(&mut world);
    bodies.report_impacts(&mut world, Some(0.25));
    let one = bodies.throw(
        &mut world,
        Solid::of([
            Part::new(Shape::ball(0.1), 400.).ballast(),
            Part::new(Shape::ball(0.2), 2500.),
        ]),
        Pose::at(Location::new(-0.2, 2., 0.)),
        [6., 0., 0.],
        [0.; 3],
    );
    let two = bodies.throw(
        &mut world,
        Solid::new(Shape::ball(0.3), 500.),
        Pose::at(Location::new(0.3, 2., 0.)),
        [2., 0., 0.],
        [0.; 3],
    );
    world.step_empty(1. / 15., Location::ZERO);
    let hits = bodies.impacts(&world);
    assert_eq!(hits.len(), 1, "{:?}", &*hits);
    let hit = hits[0];
    assert_eq!(hit.slots, [Some(one), Some(two)]);
    assert_eq!(
        hit.material,
        [
            ImpactMaterial::Solid { density: 2500. },
            ImpactMaterial::Solid { density: 500. }
        ]
    );
    assert_eq!(hit.size, [0.2, 0.3]);
    assert!((hit.speed - 4.).abs() < 0.1, "{hit:?}");
}

#[test]
fn impacts_of_a_crate_on_the_pickup_bed() {
    let mut world = Domain::new_with_pickup(rock);
    let bodies = Bodies::join(&mut world);
    bodies.report_impacts(&mut world, Some(0.25));
    let brake = Controls {
        brake: true,
        ..Controls::default()
    };
    let dt = 1. / 60.;
    for _ in 0..120 {
        world.step(dt, brake);
    }
    let pose = world.pose();
    let bed = pose.position.translated(oxel_systems::math::rotate(
        pose.orientation,
        [0., 0.65, -1.3],
    ));
    let load = Solid::new(Shape::cuboid([0.4, 0.25, 0.4]), 625.);
    let one = bodies.add(
        &mut world,
        load,
        Pose {
            at: bed,
            turn: pose.orientation,
        },
    );
    let mut strongest = None;
    for _ in 0..120 {
        world.step(dt, brake);
        for hit in bodies.impacts(&world).iter() {
            if strongest.is_none_or(|old: oxel_bodies::Impact| hit.impulse > old.impulse) {
                strongest = Some(*hit);
            }
        }
    }
    let hit = strongest.expect("the load hits the bed");
    assert_eq!(hit.slots, [Some(one), Some(Domain::PICKUP)]);
    assert!(matches!(
        hit.material,
        [
            ImpactMaterial::Solid { density: 625. },
            ImpactMaterial::Guest { .. }
        ]
    ));
    assert!(hit.speed > 2. && hit.impulse > 200., "{hit:?}");
    assert!(bodies.impacts(&world).is_empty());
}

#[test]
fn listening_does_not_change_the_blow() {
    let drop = |minimum: Option<f64>| {
        let mut world = Domain::new_box(rock, [[-2.; 2], [2.; 2]]);
        let bodies = Bodies::join(&mut world);
        if minimum.is_some() {
            bodies.report_impacts(&mut world, minimum);
        }
        let one = bodies.throw(
            &mut world,
            Solid::new(Shape::cuboid([0.5, 0.1, 0.2]), 500.),
            Pose::at(Location::new(0., 0.1, 0.)),
            [0.; 3],
            [0., 0., 4.],
        );
        world.step_empty(1. / 60., Location::ZERO);
        let hit = bodies.impacts(&world).first().copied();
        bodies.report_impacts(&mut world, None);
        assert!(bodies.impacts(&world).is_empty());
        (hit, bodies.state(&world, one).unwrap())
    };
    let (hit, after) = drop(Some(0.25));
    let hit = hit.expect("the spinning edge hits the ground");
    assert!((hit.speed - 2.).abs() < 0.1, "{hit:?}");
    assert_eq!(drop(None), (None, after));
    assert_eq!(drop(Some(3.)), (None, after));
}

#[test]
fn impacts_keep_the_strongest_when_many_strike_at_once() {
    let mut world = Domain::new_box(rock, [[-2.; 2], [2.; 2]]);
    let bodies = Bodies::join(&mut world);
    bodies.report_impacts(&mut world, Some(0.25));
    let slots: Vec<_> = (0..36)
        .map(|i| {
            let x = f64::from(i % 6) * 0.5 - 1.25;
            let z = f64::from(i / 6) * 0.5 - 1.25;
            bodies.throw(
                &mut world,
                Solid::new(Shape::ball(0.1), 2600.),
                Pose::at(Location::new(x, 0.1, z)),
                [0., -1. - f64::from(i) * 0.2, 0.],
                [0.; 3],
            )
        })
        .collect();
    world.step_empty(1. / 240., Location::ZERO);
    let hits = bodies.impacts(&world);
    assert_eq!(hits.len(), 32);
    for (hit, &slot) in hits.iter().zip(slots.iter().rev()) {
        assert_eq!(hit.slots, [Some(slot), None], "{hit:?}");
    }
}

#[test]
fn a_stone_hits_a_sleeping_block_once() {
    let mut world = Domain::new_box(rock, [[-2.; 2], [2.; 2]]);
    let bodies = Bodies::join(&mut world);
    let block = bodies.lay(
        &mut world,
        Solid::new(Shape::cuboid([0.45; 3]), 500.),
        Pose::at(Location::new(0., 0.45, 0.)),
        false,
    );
    let stone = bodies.throw(
        &mut world,
        Solid::new(Shape::ball(0.05), 2600.),
        Pose::at(Location::new(0.5, 0.45, 0.)),
        [-6., 0., 0.],
        [0.; 3],
    );
    bodies.report_impacts(&mut world, Some(0.25));
    world.step_empty(1. / 60., Location::ZERO);
    let hits = bodies.impacts(&world);
    assert_eq!(hits.len(), 1, "{:?}", &*hits);
    let hit = hits[0];
    assert_eq!(hit.slots, [Some(block), Some(stone)]);
    assert!((hit.speed - 6.).abs() < 0.1, "{hit:?}");
    assert!((hit.impulse - 9.).abs() < 0.5, "{hit:?}");
}

#[test]
fn impacts_follow_a_pole_as_it_breaks() {
    use oxel_bodies::{Rod, Section, Stuff};
    let mut world = Domain::new_box(rock, [[-4.; 2], [4.; 2]]);
    let bodies = Bodies::join(&mut world);
    bodies.report_impacts(&mut world, Some(0.25));
    let pole = Rod::new(Stuff::WOOD, Section::round(0.022), 2.1);
    let one = bodies.plant(
        &mut world,
        pole,
        Location::ZERO,
        0.4,
        oxel_systems::math::IDENTITY,
    );
    let block = Solid::new(Shape::cuboid([0.4, 0.1, 0.4]), 1.).weighing(200.);
    let ram = bodies.add(&mut world, block, Pose::at(Location::new(-1., 0.6, 0.)));
    bodies.lead(&mut world, ram, Some([[1.5, 0., 0.], [0.; 3]]));
    let mut struck = false;
    for _ in 0..24 {
        world.step_empty(1. / 15., Location::ZERO);
        for hit in bodies.impacts(&world).iter() {
            assert_ne!(hit.slots[0], hit.slots[1], "{hit:?}");
            struck |= hit.slots == [Some(one), Some(ram)];
        }
    }
    assert!(struck);
    assert!(bodies.rods(&world).count() > 1);
}
