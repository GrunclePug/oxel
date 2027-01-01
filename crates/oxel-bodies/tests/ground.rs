//! Bodies on the ground, on each other and with the pickup.
use oxel_bodies::{Bodies, Joint, Part, Pose, Shape, Solid};
use oxel_ground::{Column, Controls, Domain, Location, Material, systems::TICK};
use oxel_systems::math::rotate;

fn soil(depth: [f64; 4]) -> Domain {
    Domain::new_box(
        move |_: [f64; 2]| Column {
            soil: depth,
            ..Column::default()
        },
        [[-2.25; 2], [2.25; 2]],
    )
}
fn run(world: &mut Domain, seconds: f64) {
    for _ in 0..(seconds / TICK).round() as usize {
        world.step_empty(TICK, Location::ZERO);
    }
}
fn at(x: f64, y: f64, z: f64) -> Pose {
    Pose::at(Location::new(x, y, z))
}
fn height(world: &Domain, bodies: &Bodies, body: oxel_ground::systems::Slot) -> f64 {
    bodies
        .pose(world, body)
        .expect("the body is there")
        .at
        .local[1]
}

#[test]
fn a_ball_cannot_bounce_on_sand_it_has_pushed_away() {
    for hz in [30, 60, 144, 165, 240] {
        let mut world = soil([0., 2., 0., 0.]);
        let bodies = Bodies::join(&mut world);
        let ball = bodies.add(
            &mut world,
            Solid::new(Shape::ball(0.45), 1.).weighing(850.),
            at(0.03, 5.45, 0.02),
        );
        let mut lowest = 5.45_f64;
        for _ in 0..2 * hz {
            world.step_empty(1. / f64::from(hz), Location::ZERO);
            lowest = lowest.min(height(&world, &bodies, ball));
        }
        let settled = height(&world, &bodies, ball);
        let depth = 0.45 - settled;
        assert!(
            settled - lowest < 0.02,
            "{hz} Hz, rose {} m",
            settled - lowest
        );
        assert!((depth - 0.35).abs() < 0.05, "{hz} Hz, {depth} m deep");
    }
}

#[test]
fn a_crate_falls_and_rests_on_every_ground() {
    for depth in [
        [0.; 4],
        [0.3, 0., 0., 0.],
        [0., 0.5, 0., 0.],
        [0., 0., 0.5, 0.],
        [0., 0., 0., 0.5],
    ] {
        let mut world = soil(depth);
        let bodies = Bodies::join(&mut world);
        let wood = Solid::new(Shape::cuboid([0.4, 0.3, 0.4]), 400.);
        let one = bodies.add(&mut world, wood, at(1.3, 1.5, 0.7));
        let mut slept = None;
        for tick in 0..600 {
            run(&mut world, TICK);
            if slept.is_none() && bodies.rests(&world, one) {
                slept = Some(tick as f64 * TICK);
            }
        }
        let y = height(&world, &bodies, one) - 0.3;
        println!("{depth:?}: {y:.4} m, asleep after {slept:?} s");
        assert!(
            slept.is_some(),
            "{depth:?}: awake at {:?}",
            bodies.state(&world, one)
        );
    }
}

#[test]
fn a_stack_stands_and_sleeps() {
    for depth in [[0.; 4], [0., 0.4, 0., 0.], [0., 0., 0.4, 0.]] {
        let mut world = soil(depth);
        let bodies = Bodies::join(&mut world);
        let wood = Solid::new(Shape::cuboid([0.4, 0.3, 0.4]), 400.);
        let up = |i: usize| 0.31 + 0.601 * i as f64;
        let stack: Vec<_> = (0..8)
            .map(|i| bodies.add(&mut world, wood.clone(), at(0., up(i), 0.)))
            .collect();
        run(&mut world, 4.);
        for (i, &b) in stack.iter().enumerate() {
            let [x, y, z] = bodies
                .pose(&world, b)
                .unwrap()
                .at
                .relative_to(Location::ZERO);
            println!("{i}: {x:.4} {y:.4} {z:.4} {}", bodies.rests(&world, b));
            assert!(x.hypot(z) < 0.02);
        }
        assert_eq!(bodies.awake(&world), 0);
        let mut moved = Vec::new();
        for _ in 0..60 {
            run(&mut world, TICK);
            bodies.moved(&world, &mut moved);
            assert!(moved.is_empty(), "stepped a sleeping body on {depth:?}");
        }
    }
}

#[test]
fn a_joint_holds_until_it_breaks() {
    let mut world = soil([0.; 4]);
    let bodies = Bodies::join(&mut world);
    let bar = || Solid::new(Shape::cuboid([0.5, 0.1, 0.1]), 500.);
    let a = bodies.add(&mut world, bar(), at(0., 0.1, 0.));
    let b = bodies.add(&mut world, bar(), at(1., 0.1, 0.));
    let link = bodies.link(
        &mut world,
        a,
        b,
        Joint::weld([0.5, 0., 0.], [-0.5, 0., 0.]).breaking(5e3, 500.),
    );
    run(&mut world, 1.);
    assert!(bodies.holds(&world, link));
    bodies.push(&mut world, b, Location::new(1.4, 0.1, 0.), [0., 60., 0.]);
    run(&mut world, 1.);
    assert!(!bodies.holds(&world, link));
}

/// One crate alone and two others 40 m away, which are worked out apart until a long bar
/// ties them, whichever end one names first. That ended the game if the lonely one came first.
#[test]
fn a_joint_may_tie_one_crate_to_a_heap_far_away() {
    for lonely_first in [true, false] {
        let mut world = Domain::new_box(
            |_: [f64; 2]| Column::default(),
            [[-2.25, -2.25], [45., 2.25]],
        );
        let bodies = Bodies::join(&mut world);
        let wood = || Solid::new(Shape::cuboid([0.4; 3]), 400.);
        let [lonely, near, _] =
            [0., 40., 41.5].map(|x| bodies.add(&mut world, wood(), at(x, 0.41, 0.)));
        run(&mut world, 0.5);
        let (a, b, side) = if lonely_first {
            (lonely, near, 20.)
        } else {
            (near, lonely, -20.)
        };
        let link = bodies.link(
            &mut world,
            a,
            b,
            Joint::weld([side, 0., 0.], [-side, 0., 0.]),
        );
        run(&mut world, 1.);
        assert!(bodies.holds(&world, link));
        let [one, other] = [lonely, near].map(|slot| bodies.pose(&world, slot).unwrap().at);
        let far = other.relative_to(one)[0];
        assert!((far - 40.).abs() < 0.02, "{far} m apart");
    }
}

/// A load ten times as heavy as the foot under it comes to rest, welded to it or on
/// a strut, which sags as its spring says.
#[test]
fn a_strut_carries_its_load() {
    let road = |_: [f64; 2]| Column {
        hardness: 1.,
        joints: 0.,
        ..Column::default()
    };
    let (points, up) = ([[0., 0.8, 0.], [0.; 3]], [0., 1., 0.]);
    let strut = Joint::strut(points[0], points[1], up, [8e4, 6e3], [-0.3, 0.1]);
    for (joint, sags) in [
        (Joint::weld(points[0], points[1]), 0.),
        (strut, 400. * 9.81 / 8e4),
    ] {
        let mut world = Domain::new_box(road, [[-2.; 2], [2.; 2]]);
        let bodies = Bodies::join(&mut world);
        let foot = bodies.add(
            &mut world,
            Solid::new(Shape::cuboid([0.5, 0.05, 0.5]), 1.).weighing(40.),
            at(0., 0.05, 0.),
        );
        let load = bodies.add(
            &mut world,
            Solid::new(Shape::cuboid([0.2; 3]), 1.).weighing(400.),
            at(0., 0.85, 0.),
        );
        let link = bodies.link(&mut world, foot, load, joint.breaking(1e5, 1e4));
        run(&mut world, 3.);
        let sag = 0.8 - (height(&world, &bodies, load) - height(&world, &bodies, foot));
        assert!((sag - sags).abs() < 1e-3, "{sag} and not {sags}");
        assert!(bodies.holds(&world, link) && bodies.rests(&world, load));
    }
}

#[test]
fn a_world_with_the_pickup_has_bodies_too() {
    let mut world = Domain::new_with_pickup(|_: [f64; 2]| Column {
        soil: [0., 0., 0.4, 0.],
        ..Column::default()
    });
    let bodies = Bodies::join(&mut world);
    let one = bodies.add(
        &mut world,
        Solid::new(Shape::ball(0.3), 600.),
        at(5., 1.2, 5.),
    );
    for _ in 0..240 {
        world.step(TICK, Controls::default());
    }
    assert!(height(&world, &bodies, one) < 0.72);
}

/// One goes 70 m away and comes back. What it is to the other must not change on
/// the way, wherever the engine keeps them.
#[test]
fn a_body_that_leaves_and_returns_still_meets_the_other() {
    let road = |_: [f64; 2]| Column {
        hardness: 1.,
        joints: 0.,
        ..Column::default()
    };
    let mut world = Domain::new_box(road, [[-2.; 2], [76., 2.]]);
    let bodies = Bodies::join(&mut world);
    let wood = Solid::new(Shape::cuboid([0.3; 3]), 400.);
    let [stays, goes] = [0., 3.].map(|x| bodies.add(&mut world, wood.clone(), at(x, 0.301, 0.)));
    run(&mut world, 4.);
    assert!(bodies.rests(&world, stays) && bodies.rests(&world, goes));
    let x = |world: &Domain, body| {
        bodies
            .pose(world, body)
            .unwrap()
            .at
            .relative_to(Location::ZERO)[0]
    };
    bodies.lead(&mut world, goes, Some([[35., 0., 0.], [0.; 3]]));
    run(&mut world, 2.);
    assert!((x(&world, goes) - 73.).abs() < 0.01, "{}", x(&world, goes));
    bodies.lead(&mut world, goes, None);
    bodies.lead(&mut world, goes, Some([[0.; 3]; 2]));
    run(&mut world, 5.);
    assert!((x(&world, goes) - 73.).abs() < 0.01 && bodies.rests(&world, stays));
    bodies.lead(&mut world, goes, Some([[-35., 0., 0.], [0.; 3]]));
    run(&mut world, 2.);
    bodies.lead(&mut world, goes, Some([[-4., 0., 0.], [0.; 3]]));
    run(&mut world, 1.);
    // It pushes the other one along.
    assert!(
        (x(&world, goes) - x(&world, stays) - 0.6).abs() < 0.02,
        "{} {}",
        x(&world, goes),
        x(&world, stays)
    );
}

/// A stake and a plate of 10 kg fall from a metre. The one goes in with its point and
/// stays there, the other lies on top.
#[test]
fn what_is_sharp_sticks_in_the_ground() {
    let tip = |y: f64, r: f64| [[r, y, 0.], [-r, y, 0.], [0., y, r], [0., y, -r]];
    let points: Vec<_> = [tip(-0.4, 0.002), tip(-0.2, 0.03), tip(0.4, 0.03)].concat();
    let [stake, plate] = [Shape::Hull { points }, Shape::cuboid([0.2, 0.02, 0.2])].map(|shape| {
        let mut world = soil([0., 0.8, 0., 0.]);
        let bodies = Bodies::join(&mut world);
        let start = world.sample(Location::ZERO).height;
        let one = bodies.add(
            &mut world,
            Solid::new(shape, 1.).weighing(10.),
            at(0.02, start + 1.4, 0.03),
        );
        assert!(bodies.plough(&mut world, one, 0.05));
        run(&mut world, 3.);
        assert!(bodies.rests(&world, one), "{:?}", bodies.state(&world, one));
        let was = height(&world, &bodies, one);
        run(&mut world, 1.);
        assert!(bodies.rests(&world, one) && height(&world, &bodies, one) == was);
        let soil = world.inventory().minerals_m3;
        assert!(soil.iter().all(|v| v.abs() < 1e-9), "{soil:?} m³");
        start - was
    });
    assert!(
        (0.2..0.7).contains(&(stake + 0.4)) && (0. ..0.03).contains(&(plate + 0.02)),
        "{stake} m and {plate} m"
    );
}

/// Somebody pulls at the shank of an anchor that lies on sand, with two and a half times
/// its weight. It slides until it has dug itself in, and then it holds. A crate that
/// weighs as much slides on.
#[test]
fn an_anchor_digs_itself_in() {
    // Flukes at 32° to the shank, as anchors for sand have them.
    let (s, c) = (0.5 * 32f64.to_radians()).sin_cos();
    let fluke = Part::new(Shape::cuboid([0.15, 0.008, 0.12]), 7850.).turned([0., 0., -s, c]);
    let shank = Part::new(Shape::cuboid([0.3, 0.015, 0.01]), 7850.).at([0.17, 0.06, 0.]);
    let anchor = Solid::of([fluke, shank]);
    let crate_ = Solid::new(Shape::cuboid([0.2, 0.1, 0.2]), 1.).weighing(anchor.mass());
    let [holds, slides] =
        [(anchor, [0.47, 0.06, 0.]), (crate_, [0.2, 0., 0.])].map(|(solid, end)| {
            let pull = 2.5 * 9.81 * solid.mass();
            let ground = |_: [f64; 2]| Column {
                soil: [0., 1.2, 0., 0.],
                moisture: 0.,
                ..Column::default()
            };
            let mut world = Domain::new_box(ground, [[-2.25, -1.125], [6.75, 1.125]]);
            let bodies = Bodies::join(&mut world);
            let start = world.sample(Location::ZERO).height;
            let one = bodies.add(&mut world, solid, at(-1.5, start + 0.12, 0.));
            assert!(bodies.plough(&mut world, one, 0.05));
            let mut haul = |seconds: f64, pull: f64| {
                for _ in 0..(seconds / TICK).round() as usize {
                    let pose = bodies.pose(&world, one).unwrap();
                    let end = pose.at.translated(rotate(pose.turn, end));
                    bodies.push(&mut world, one, end, [pull * TICK, 0., 0.]);
                    run(&mut world, TICK);
                }
                bodies
                    .pose(&world, one)
                    .unwrap()
                    .at
                    .relative_to(Location::new(-1.5, start, 0.))
            };
            haul(0.5, 0.);
            (0..60).for_each(|k| _ = haul(TICK, pull * k as f64 / 60.));
            [haul(0.5, pull), haul(1., pull)]
        });
    let [before, after] = holds;
    assert!(
        (0.2..2.).contains(&before[0]) && before[1] < -0.025,
        "{before:?}"
    );
    assert!(
        (after[0] - before[0]).abs() < 0.01,
        "{before:?} and then {after:?}"
    );
    assert!(slides[1][0] - slides[0][0] > 1., "{slides:?}");
}

/// In a window no two ticks are alike. A plate that the ground bears by its skin must not
/// sink in after short ones or hop after long ones.
#[test]
fn a_plate_that_ploughs_rests_in_uneven_ticks() {
    let hitches = |k: usize| if k % 50 < 2 { 1. / 30. } else { 1. / 144. };
    let wild = |k: usize| 8_f64.powf((k * 7919 % 997) as f64 / 997.) / 240.;
    for dt in [&hitches as &dyn Fn(usize) -> f64, &wild] {
        let mut world = soil([0., 0.8, 0., 0.]);
        let bodies = Bodies::join(&mut world);
        let start = world.sample(Location::ZERO).height;
        let plate = Solid::new(Shape::cuboid([0.2, 0.02, 0.2]), 1.).weighing(10.);
        let one = bodies.add(&mut world, plate, at(0.02, start + 0.5, 0.03));
        assert!(bodies.plough(&mut world, one, 0.05));
        let mut time = 0.;
        for k in 0.. {
            world.step_empty(dt(k), Location::ZERO);
            time += dt(k);
            let up = height(&world, &bodies, one) - start;
            assert!(
                time < 2. || (-0.02..0.05).contains(&up),
                "it is at {up} m after {time} s"
            );
            if time > 6. {
                break;
            }
        }
    }
}

/// Firm ground with a pit 3 m deep where `pit` says.
fn pitted(pit: fn(f64) -> bool) -> Domain {
    Domain::new_box(
        move |[x, _]: [f64; 2]| Column {
            height: if pit(x) { -3. } else { 0. },
            hardness: 1.,
            joints: 0.,
            ..Column::default()
        },
        [[-3., -2.], [7., 2.]],
    )
}
/// What slides over the edge of a pit falls in, however short the ticks are. The plane it
/// stood on went on under it at the same height.
#[test]
fn a_crate_pushed_over_a_pit_falls_in() {
    for rate in [15., 60., 240.] {
        let mut world = pitted(|x| x > 1.5 && x < 5.5);
        let bodies = Bodies::join(&mut world);
        let wood = Solid::new(Shape::cuboid([0.75, 0.55, 0.75]), 1.).weighing(350.);
        let one = bodies.add(&mut world, wood, at(-1.5, 0.551, 0.));
        run(&mut world, 1.);
        let state = |world: &Domain| bodies.state(world, one).expect("the body is there");
        for _ in 0..(3. * rate) as usize {
            let now = state(&world);
            if now.at.relative_to(Location::ZERO)[0] < 3. {
                let push = 350. * (2.5 - now.twist[0]).max(0.);
                bodies.push(&mut world, one, now.at, [push, 0., 0.]);
            }
            world.step_empty(1. / rate, Location::ZERO);
        }
        let [x, y, _] = state(&world).at.relative_to(Location::ZERO);
        assert!(y < -1.8, "at {rate} ticks/s it is at x {x} m, y {y} m");
    }
}
/// It stands on the edge with its middle over firm ground, so it stays as it is.
#[test]
fn a_crate_on_the_edge_of_a_pit_stays_level() {
    let mut world = pitted(|x| x > 0.4);
    let bodies = Bodies::join(&mut world);
    let wood = Solid::new(Shape::cuboid([0.75, 0.55, 0.75]), 1.).weighing(350.);
    let one = bodies.add(&mut world, wood, at(0., 0.551, 0.));
    run(&mut world, 4.);
    let now = bodies.state(&world, one).expect("the body is there");
    let up = rotate(now.turn, [0., 1., 0.]);
    let [x, y, _] = now.at.relative_to(Location::ZERO);
    assert!(
        up[1] > 0.9998 && (y - 0.55).abs() < 0.01 && x.abs() < 0.02,
        "x {x} m, y {y} m, up {up:?}"
    );
    assert!(bodies.rests(&world, one));
}
/// What comes to rest in deep snow leaves its flat side there and no terraces, though it
/// shifts a little as it sinks.
#[test]
fn a_crate_leaves_an_even_print() {
    const HALF: [f64; 3] = [0.2, 0.15, 0.3];
    let snow = |_: [f64; 2]| Column {
        hardness: 1.,
        joints: 0.,
        snow_depth: 0.2,
        snow_density: 120.,
        ..Column::default()
    };
    for rate in [15., 60., 240.] {
        for turned in [0., 0.4] {
            let mut world = Domain::new_box(snow, [[-1.; 2], [1.; 2]]);
            let bodies = Bodies::join(&mut world);
            let level = world.sample(Location::ZERO).height;
            let wood = Solid::new(Shape::cuboid(HALF), 250.);
            let start = at(0., level + HALF[1] + 0.25, 0.).turned([0., 1., 0.], turned);
            let one = bodies.add(&mut world, wood, start);
            for _ in 0..(2.5 * rate) as usize {
                world.step_empty(1. / rate, Location::ZERO);
            }
            let stood = bodies.pose(&world, one).expect("the body is there");
            bodies.remove(&mut world, one);
            let spots = (-10..=10).flat_map(|i| (-6..=6).map(move |k| [k, i]));
            let deep: Vec<f64> = spots
                .map(|[x, z]| [f64::from(x) * 0.028, 0., f64::from(z) * 0.027])
                .map(|own| stood.at.translated(rotate(stood.turn, own)))
                .map(|spot| world.sample(spot).height + world.imprints().relief(spot))
                .collect();
            let [low, high] = [
                deep.iter().copied().fold(f64::INFINITY, f64::min),
                deep.iter().copied().fold(f64::NEG_INFINITY, f64::max),
            ];
            let off = 1e3 * (high - low);
            assert!(off < 4., "{off} mm at {rate} ticks/s, turned by {turned}");
        }
    }
}

/// How high a football comes back from a drop of 2 m, the middle of its lower side.
fn comes_back(ground: Column, rate: f64) -> f64 {
    let mut world = Domain::new_box(move |_| ground, [[-3.; 2], [3.; 2]]);
    let bodies = Bodies::join(&mut world);
    let top = world.sample(Location::ZERO).height;
    let ball = Solid::new(Shape::ball(0.11), 1.)
        .weighing(0.43)
        .bouncing(0.88);
    let one = bodies.add(
        &mut world,
        ball,
        Pose::at(Location::new(0., top + 2.11, 0.)),
    );
    let (mut low, mut high, mut met) = (f64::MAX, 0_f64, false);
    for _ in 0..(1.6 * rate) as usize {
        world.step_empty(1. / rate, Location::ZERO);
        let now = height(&world, &bodies, one) - top - 0.11;
        met |= now > low + 1e-3;
        low = low.min(now);
        if met {
            high = high.max(now);
        }
    }
    high
}
/// Law 2 of the game: 1.35 to 1.55 m on steel. Grass that is firm gives 0.6 to 1 m, loose sand
/// next to nothing.
#[test]
fn a_football_bounces_on_what_is_hard() {
    for rate in [15., 60., 240.] {
        let rock = Column {
            hardness: 1.,
            joints: 0.,
            ..Column::default()
        };
        let sand = Column {
            soil: [0., 0., 0., 1.],
            ..Column::default()
        };
        let [hard, soft] = [rock, sand].map(|ground| comes_back(ground, rate));
        println!("{hard:.2} m from rock and {soft:.2} m from sand at {rate} Hz");
        assert!(
            (1.35..1.55).contains(&hard),
            "{hard} m from rock at {rate} Hz"
        );
        assert!(soft < 0.3, "{soft} m from sand at {rate} Hz");
    }
}
/// A flat throw goes into sand as one from above does, and what rolls over rock stays down.
#[test]
fn a_football_goes_into_sand_and_rolls_on_rock() {
    for rate in [15., 60., 240.] {
        let sand = [0., 0., 0., 1.];
        for (soil, up, goes) in [(sand, 0.6, [0., -3., 9.]), ([0.; 4], 0.111, [0., 0., 3.])] {
            let ground = Column {
                soil,
                hardness: 1.,
                joints: 0.,
                ..Column::default()
            };
            let mut world = Domain::new_box(move |_| ground, [[-2., -2.], [2., 14.]]);
            let bodies = Bodies::join(&mut world);
            let top = world.sample(Location::ZERO).height;
            let ball = Solid::new(Shape::ball(0.11), 1.)
                .weighing(0.43)
                .bouncing(0.88);
            let one = bodies.add(&mut world, ball, at(0., top + up, 0.));
            bodies.push(
                &mut world,
                one,
                Location::ZERO.translated([0., top + up, 0.]),
                goes.map(|v| 0.43 * v),
            );
            let (mut low, mut hops) = (f64::MAX, 0_f64);
            for _ in 0..(2. * rate) as usize {
                world.step_empty(1. / rate, Location::ZERO);
                let now = height(&world, &bodies, one);
                low = low.min(now);
                hops = hops.max(now - low);
            }
            assert!(hops < 0.05, "it hops {hops} m on {soil:?} at {rate} Hz");
        }
    }
}
/// What was laid on a slope with bumps lies there as before when something wakes it.
#[test]
fn what_has_lain_for_long_does_not_sink() {
    let mut world = Domain::new_box(
        |[x, z]: [f64; 2]| Column {
            height: 0.2 * x + 0.03 * (4.1 * x).sin() * (3.7 * z).cos(),
            soil: [0.2, 0.5, 0.2, 0.],
            compaction: 0.8,
            ..Column::default()
        },
        [[-4.; 2], [4.; 2]],
    );
    let bodies = Bodies::join(&mut world);
    // Its foot is as high as the highest bump.
    let lean = 0.2_f64.atan();
    let pose = Pose {
        at: Location::new(-0.3 * lean.sin(), 0.03 + 0.3 * lean.cos(), 0.),
        turn: [0., 0., (0.5 * lean).sin(), (0.5 * lean).cos()],
    };
    let stone = Solid::new(Shape::cuboid([0.6, 0.3, 0.5]), 2650.);
    let one = bodies.lay(&mut world, stone, pose, false);
    run(&mut world, 1.);
    assert!(bodies.rests(&world, one));
    let state = bodies.state(&world, one).expect("it is there");
    bodies.push(&mut world, one, state.at, [0., 20., 0.]);
    run(&mut world, 3.);
    let [x, y, z] = bodies
        .state(&world, one)
        .expect("it is there")
        .at
        .relative_to(state.at);
    assert!(x.hypot(y).hypot(z) < 0.01, "it went {x} {y} {z} m");
    assert!(bodies.rests(&world, one));
}
/// Water that moved the mud at the foot of a quay by 1 mm woke its walls. They woke the
/// stones that lay against them, and a whole bank slid while nobody was there.
#[test]
fn ground_that_moves_wakes_what_it_bears_and_no_wall() {
    let mut world = soil([0., 0.5, 0., 0.]);
    let bodies = Bodies::join(&mut world);
    let block = || Solid::new(Shape::cuboid([0.4, 0.3, 0.4]), 2400.);
    let [wall, stone] = [(-1., true), (1., false)]
        .map(|(x, fixed)| bodies.lay(&mut world, block(), at(x, 0.3, 0.), fixed));
    run(&mut world, 0.5);
    assert!([wall, stone].iter().all(|b| bodies.rests(&world, *b)));
    for x in [-1., 1.] {
        world.release_column(Location::new(x, 0., 0.), 0.8, 0.02, Material::Sand);
    }
    let mut woke = vec![];
    for _ in 0..30 {
        run(&mut world, TICK);
        bodies.moved(&world, &mut woke);
    }
    assert!(woke.contains(&stone), "the ground did not move enough");
    assert!(!woke.contains(&wall));
}

/// A 22 cm stone with a broad flat foot, tipped so its downhill rim starts
/// a few centimetres inside a rock bank. It starts without a seat.
#[test]
fn a_tilted_cobble_slides_on_a_steep_bank() {
    let slope = 32_f64.to_radians();
    let bank = move |[x, _]: [f64; 2]| Column {
        height: slope.tan() * x,
        hardness: 1.,
        joints: 0.,
        ..Column::default()
    };
    let ring = |y: f64, r: f64| {
        (0..8).map(move |k| {
            let (s, c) = (f64::from(k) * std::f64::consts::FRAC_PI_4).sin_cos();
            [r * c, y, r * s]
        })
    };
    let points = ring(-0.03, 0.11).chain(ring(0.03, 0.06)).collect();
    let stone = Solid::new(Shape::Hull { points }, 2650.).rubbing(0.25);
    for rate in [15, 60, 240] {
        let mut world = Domain::new_box(bank, [[-4., -1.], [1., 1.]]);
        let bodies = Bodies::join(&mut world);
        let start = at(0., 0.02, 0.).turned([0., 0., 1.], slope + 0.24);
        let one = bodies.throw(&mut world, stone.clone(), start, [-0.5, 0., 0.], [0.; 3]);
        let mut twin = Domain::new_box(bank, [[-4., -1.], [1., 1.]]);
        let other = Bodies::join(&mut twin);
        let bytes = oxel_bodies::state::encode_group(&bodies, &world, one).unwrap();
        let copy = oxel_bodies::state::restore_group(&other, &mut twin, &bytes).unwrap()[0];
        for _ in 0..rate {
            world.step_empty(1. / f64::from(rate), Location::ZERO);
            twin.step_empty(1. / f64::from(rate), Location::ZERO);
            let spot = bodies.pose(&world, one).unwrap().at;
            assert_eq!(spot, other.pose(&twin, copy).unwrap().at);
            let above = spot.local[1] - world.sample(spot).height;
            assert!(above >= 0., "centre at {above} m above rock at {rate} Hz");
        }
        let spot = bodies.pose(&world, one).unwrap().at;
        let [x, _, _] = spot.relative_to(Location::ZERO);
        assert!(x < -1., "only slid to x = {x} m at {rate} Hz");
    }
}

#[test]
fn surface_pairs_are_symmetric() {
    use oxel_bodies::{Surface::*, friction};
    let all = [Wood, Steel, Stone, Rubber, Plastic, Ice, Snow, Mud, Soil];
    for a in all {
        for b in all {
            for (wet, temp) in [(0., -20.), (0.5, -5.), (1., 10.)] {
                let mu = friction(a, b, wet, temp);
                assert_eq!(mu, friction(b, a, wet, temp));
                assert!((0.01..=1.5).contains(&mu), "{a:?} on {b:?} gives {mu}");
            }
        }
    }
    for (slider, warm, cold) in [(Rubber, 0.12, 0.30), (Steel, 0.03, 0.08)] {
        assert_eq!(friction(slider, Ice, 0., 0.), warm);
        assert!((friction(slider, Ice, 0., -20.) - cold).abs() < 1e-9);
    }
    for (slider, dry, wet) in [
        (Wood, 0.45, 0.22),
        (Steel, 0.40, 0.22),
        (Stone, 0.55, 0.35),
        (Rubber, 0.70, 0.40),
        (Plastic, 0.32, 0.20),
    ] {
        assert_eq!(friction(slider, Wood, 0., 10.), dry);
        assert!((friction(slider, Wood, 1., 10.) - wet).abs() < 1e-9);
    }
}

// The same flat shoe on terrain or a rigid slab. Read the loss of speed over
// the normal impulse per kg, so the settling of soft ground does not count.
fn slide(hz: usize, column: Column, slab: Option<Solid>, shoe: Solid, temp: f64) -> (f64, Solid) {
    let mut world = Domain::new_box(move |_: [f64; 2]| column, [[-2.; 2], [2.; 2]]);
    world.set_weather(0., temp, false);
    let bodies = Bodies::join(&mut world);
    let height = if let Some(slab) = slab {
        bodies.lay(&mut world, slab, at(0., 0.5, 0.), true);
        0.6
    } else {
        world.sample(Location::ZERO).height
    };
    let shoe = bodies.throw(
        &mut world,
        shoe,
        at(-0.5, height + 0.05, 0.),
        [3., 0., 0.],
        [0.; 3],
    );
    for _ in 0..hz / 5 {
        world.step_empty(1. / hz as f64, Location::ZERO);
    }
    let [x, y, ..] = bodies
        .state(&world, shoe)
        .expect("the shoe stays in the world")
        .twist;
    (
        (3. - x) / (0.2 * oxel_systems::GRAVITY + y),
        bodies
            .solid(&world, shoe)
            .expect("the shoe stays in the world"),
    )
}

#[test]
fn surface_sliding_at_every_rate() {
    use oxel_bodies::Surface::*;
    let slab = |s| Solid::new(Shape::cuboid([1.5, 0.1, 1.]), 500.).surface(s);
    let shoe = Solid::new(Shape::cuboid([0.3, 0.05, 0.25]), 500.).surface(Wood);
    let rock = Column::default();
    let snow = Column {
        snow_depth: 0.05,
        snow_density: 500.,
        snow_bond: 1.,
        ..rock
    };
    let ice = Column {
        snow_density: 900.,
        ..snow
    };
    let clay = Column {
        soil: [0., 0., 0., 0.15],
        moisture: 1.,
        compaction: 1.,
        ..rock
    };
    for hz in [15, 60, 240] {
        for (surface, column, range) in [
            (Ice, ice, 0.05..=0.10),
            (Snow, snow, 0.10..=0.20),
            (Mud, clay, 0.14..=0.22),
        ] {
            for floor in [None, Some(slab(surface))] {
                let ground = floor.is_none();
                let (mu, _) = slide(hz, column, floor, shoe.clone(), 0.);
                assert!(
                    range.contains(&mu),
                    "{surface:?} ground={ground} {hz} Hz: {mu}"
                );
            }
        }
        for (wet, expected) in [(0., 0.45), (1., 0.22)] {
            let (mu, _) = slide(hz, rock, Some(slab(Wood).wet(wet)), shoe.clone(), 10.);
            assert!((mu - expected).abs() < 0.01, "wood wet={wet} {hz} Hz: {mu}");
        }
        let road = Column {
            asphalt: 1.,
            ..rock
        };
        for (wet, expected) in [(0., 0.55), (1., 0.35)] {
            let (mu, _) = slide(hz, road, None, shoe.clone().wet(wet), 10.);
            assert!((mu - expected).abs() < 0.01, "road wet={wet} {hz} Hz: {mu}");
        }
        let (mu, _) = slide(hz, clay, None, shoe.clone().surface(Rubber), -20.);
        assert!((0.25..=0.35).contains(&mu), "frozen clay {hz} Hz: {mu}");
        let (_, muddy) = slide(hz, clay, None, shoe.clone(), 10.);
        assert!(muddy.wet > 0.99);
        let lake = Column {
            water_level: Some(0.1),
            ..rock
        };
        let (_, wet) = slide(hz, lake, None, shoe.clone(), 10.);
        assert!(wet.wet > 0.99);
        let (mu, _) = slide(hz, rock, Some(slab(Wood)), wet, 10.);
        assert!((mu - 0.22).abs() < 0.01, "from water {hz} Hz: {mu}");
    }
}

#[test]
fn surface_rubbing_override_and_bed_shear() {
    use oxel_bodies::Surface::*;
    let shoe = Solid::new(Shape::cuboid([0.3, 0.05, 0.25]), 500.).surface(Rubber);
    let road = Column {
        asphalt: 1.,
        ..Column::default()
    };
    let (mu, _) = slide(60, road, None, shoe.clone().rubbing(0.17), 10.);
    assert!((mu - 0.17).abs() < 0.01, "constant friction: {mu}");
    // The polished bed gives way below the dry rubber interface (0.80).
    let rock = Column {
        hardness: 0.,
        joints: 0.,
        moisture: 0.,
        ..Column::default()
    };
    let (mu, _) = slide(60, rock, None, shoe, 10.);
    assert!((mu - 0.60).abs() < 0.01, "shear of polished rock: {mu}");
}

#[test]
fn a_wet_body_dries_while_sleeping() {
    use oxel_bodies::Surface;
    let rock = |_: [f64; 2]| Column {
        hardness: 1.,
        joints: 0.,
        moisture: 0.,
        ..Column::default()
    };
    let mut world = Domain::new_box(rock, [[-2., -2.], [4., 2.]]);
    let bodies = Bodies::join(&mut world);
    let mut block = Solid::new(Shape::cuboid([0.3, 0.2, 0.3]), 500.).surface(Surface::Wood);
    block.wet = 1.;
    let slot = bodies.add(&mut world, block, at(0., 0.201, 0.));
    // Let it settle and fall asleep on dry rock.
    for _ in 0..120 {
        world.step_empty(1. / 60., Location::ZERO);
    }
    assert!(bodies.rests(&world, slot), "block should sleep on dry rock");
    // Advance several minutes of world time while asleep (default drying tau = 120 s).
    for _ in 0..480 {
        world.step_empty(1., Location::ZERO);
    }
    // Wake it with a nudge; its wetness must have decayed across the sleep interval.
    bodies.push(&mut world, slot, Location::new(0., 0.2, 0.), [10., 0., 0.]);
    world.step_empty(1. / 60., Location::ZERO);
    let wet = bodies.solid(&world, slot).unwrap().wet;
    assert!(
        wet < 0.1,
        "wetness should decay while sleeping, got {wet:.3}"
    );
}

/// The same two faces still touch after shifting the upper box's centre of mass.
#[test]
fn a_changing_coat_does_not_lift_a_stack() {
    let mut world = soil([0.; 4]);
    let bodies = Bodies::join(&mut world);
    let wood = Solid::new(Shape::cuboid([0.5; 3]), 350.);
    bodies.lay(&mut world, wood.clone(), at(0., 0.5, 0.), true);
    let upper = bodies.add(&mut world, wood, at(0., 1.5, 0.));
    run(&mut world, 1.);
    let y = height(&world, &bodies, upper);
    assert!((y - 1.5).abs() < 0.002);
    for kg in [35., 0.] {
        bodies.weigh(
            &mut world,
            upper,
            kg,
            [0., -0.5 * kg, 0.],
            [0., 0.25 * kg, 0., 0., 0., 0.],
        );
        for _ in 0..12 {
            world.step_empty(TICK, Location::ZERO);
            let up = height(&world, &bodies, upper) - y;
            assert!(up.abs() < 0.002, "a {kg} kg coat moved the box up {up} m");
        }
    }
}

/// Two corners of one heightfield. Nobody touches the cut until the second ball arrives.
#[test]
fn digging_in_the_far_corner_does_not_keep_a_ball_awake() {
    use oxel_ground::{Brush, Tool};
    let mut world = soil([0.; 4]);
    let bodies = Bodies::join(&mut world);
    let ball = Solid::new(Shape::ball(0.15), 2200.);
    let first = bodies.add(&mut world, ball.clone(), at(0.4, 0.15, 0.4));
    let far = Location::new(1.7, 0., 1.7);
    let cut = Brush {
        tool: Tool::Excavate,
        radius: 0.5,
        strength: 0.4,
        ..Brush::default()
    };
    for _ in 0..90 {
        world.brush(far, cut, TICK);
        world.step_empty(TICK, Location::ZERO);
    }
    assert!(world.sample(far).height < -0.08);
    assert!(
        bodies.rests(&world, first),
        "the far edge kept resetting sleep"
    );
    let second = bodies.add(&mut world, ball, at(1.7, 0.15, 1.7));
    run(&mut world, 0.4);
    assert!(
        height(&world, &bodies, second) < 0.09,
        "stale ground at the cut"
    );
    world.brush(Location::new(0.4, 0., 0.4), cut, 1.);
    world.step_empty(TICK, Location::ZERO);
    assert!(
        !bodies.rests(&world, first),
        "a cut under the ball must wake it"
    );
}

/// A zero impulse with non-default chart axes must not wake a sleeping body,
/// and a raised stacked box ignores shallow ground edits well below its base.
#[test]
fn a_stacked_box_and_zero_push_keep_sleep() {
    use oxel_ground::{Brush, Tool};
    let mut world = soil([0.; 4]);
    let bodies = Bodies::join(&mut world);
    let wood = Solid::new(Shape::cuboid([0.5; 3]), 350.);
    let base = bodies.lay(&mut world, wood.clone(), at(0., 0.5, 0.), true);
    let upper = bodies.add(&mut world, wood, at(0., 1.5, 0.));
    let cut = Brush {
        tool: Tool::Excavate,
        radius: 0.9,
        strength: 0.3,
        ..Brush::default()
    };
    for _ in 0..90 {
        world.brush(Location::new(0., 0., 0.), cut, TICK);
        world.step_empty(TICK, Location::ZERO);
    }
    assert!(world.sample(Location::ZERO).height < -0.05);
    assert!(bodies.rests(&world, upper), "ground 1 m below reset sleep");
    let pos = bodies.state(&world, upper).unwrap().at;
    bodies.push(&mut world, upper, pos, [0.; 3]);
    world.step_empty(TICK, Location::ZERO);
    assert!(bodies.rests(&world, upper), "zero push woke a sleeper");
    bodies.remove(&mut world, base);
    bodies.push(&mut world, upper, pos, [0., -1., 0.]);
    run(&mut world, 1.0);
    assert!(
        height(&world, &bodies, upper) < 0.48,
        "stale floor after removing base: y={}",
        height(&world, &bodies, upper)
    );
}

#[test]
fn laying_floor_and_plates_does_not_wake_untouched_sleepers_or_stall_sleep() {
    use oxel_ground::{Brush, Tool};
    let sand = |[x, _]: [f64; 2]| Column {
        height: if x >= 0.8 { 0.15 } else { -0.05 },
        soil: [0., 0.8, 0., 0.],
        moisture: 0.9,
        water_level: (x < 0.8).then_some(0.),
        ..Column::default()
    };
    let mut world = Domain::new_box(sand, [[-6., -6.], [6., 6.]]);
    let bodies = Bodies::join(&mut world);
    let stone = Solid::new(Shape::cuboid([0.25, 0.2, 0.25]), 2200.);
    // Lay a sleeping stone on the bank of the same heightfield tile as the nearby shallow water.
    let sleeper = bodies.lay(&mut world, stone, at(1.4, 0.35, 0.2), false);
    // Register the sleeper on tick 1 without laying a heightfield tile yet.
    world.step_empty(1. / 60., Location::ZERO);
    assert!(bodies.rests(&world, sleeper));
    // Drop a heavy crate 1.4 m away on the same heightfield tile in shallow water.
    let crate_ = Solid::new(Shape::cuboid([0.5, 0.35, 0.5]), 700.);
    let active = bodies.add(&mut world, crate_, at(0., 0.35, 0.));
    for tick in 0..240 {
        world.step_empty(1. / 60., Location::ZERO);
        assert!(
            bodies.rests(&world, sleeper),
            "neighbour heightfield or plate must not wake untouched sleeper (tick {tick})"
        );
    }
    assert!(
        bodies.rests(&world, active),
        "grounded crate in shallow water should sleep once settled: {:?}",
        bodies.state(&world, active)
    );
    // Real excavation directly under the sleeper still wakes it.
    let brush = Brush {
        tool: Tool::Excavate,
        radius: 0.6,
        strength: 1.,
        ..Brush::default()
    };
    world.brush(Location::new(1.4, 0.15, 0.2), brush, 0.4);
    world.step_empty(1. / 60., Location::ZERO);
    assert!(
        !bodies.rests(&world, sleeper),
        "excavating under sleeper must still wake it"
    );
}

/// Moving the focus away coarsens or evicts a far tile without waking a dry sleeper on it;
/// when the tile returns to fine detail after an excavation under the sleeper, it wakes and drops.
#[test]
fn coarsened_tile_keeps_sleeper_asleep_and_wakes_on_edit() {
    use oxel_ground::{Brush, Tool};
    let bank = |[x, _]: [f64; 2]| Column {
        height: 0.12 * x,
        hardness: 0.2,
        joints: 0.,
        ..Column::default()
    };
    let mut world = Domain::new_empty(bank);
    let bodies = Bodies::join(&mut world);
    let spot = Location::new(0.4, 0., 0.4);
    let base_y = world.sample(spot).height;
    let stone = Solid::new(Shape::cuboid([0.3, 0.2, 0.3]), 2200.);
    let sleeper = bodies.lay(&mut world, stone, at(0.4, base_y + 0.2, 0.4), false);
    // Register the sleeper while the tile is resident at fine resolution.
    for _ in 0..30 {
        world.step_empty(TICK, Location::ZERO);
    }
    assert!(bodies.rests(&world, sleeper), "sleeper should start asleep");
    // Move the focus 300 m away so tiles near the sleeper coarsen and evict.
    let far = Location::new(300., 0., 0.);
    for tick in 0..180 {
        world.step_empty(TICK, far);
        assert!(
            bodies.rests(&world, sleeper),
            "coarsening/evicting distant tile must not wake sleeper (tick {tick})"
        );
    }
    // Return focus to the sleeper with no edits: it must remain asleep.
    for tick in 0..30 {
        world.step_empty(TICK, Location::ZERO);
        assert!(
            bodies.rests(&world, sleeper),
            "returning to unedited tile must not wake sleeper (tick {tick})"
        );
    }
    // Move far away again, then excavate beneath the sleeper and return.
    for _ in 0..120 {
        world.step_empty(TICK, far);
    }
    let cut = Brush {
        tool: Tool::Excavate,
        radius: 0.6,
        strength: 0.8,
        ..Brush::default()
    };
    world.brush(spot, cut, 0.5);
    world.step_empty(TICK, far);
    for _ in 0..60 {
        world.step_empty(TICK, Location::ZERO);
    }
    let after_y = height(&world, &bodies, sleeper);
    assert!(
        after_y < base_y + 0.14,
        "sleeper should wake and drop into excavation on return (before={}, after={after_y})",
        base_y + 0.2
    );
    // Also verify laying a sleeper on an already-distant (coarse/unloaded) sloped tile
    // stays asleep when focus arrives and still wakes on a subsequent excavation.
    for _ in 0..120 {
        world.step_empty(TICK, Location::ZERO);
    }
    let far_spot = Location::new(300.1, 0., 0.1);
    let far_y = world.sample(far_spot).height;
    let far_stone = Solid::new(Shape::cuboid([0.3, 0.2, 0.3]), 2200.);
    let remote = bodies.lay(&mut world, far_stone, at(300.1, far_y + 0.2, 0.1), false);
    for _ in 0..15 {
        world.step_empty(TICK, Location::ZERO);
    }
    assert!(
        bodies.rests(&world, remote),
        "remote sleeper on coarse slope should stay asleep"
    );
    for tick in 0..45 {
        world.step_empty(TICK, far_spot);
        assert!(
            bodies.rests(&world, remote),
            "refining sloped tile under laid sleeper must not wake it (tick {tick})"
        );
    }
    world.brush(far_spot, cut, 0.5);
    for _ in 0..60 {
        world.step_empty(TICK, far_spot);
    }
    let remote_after = height(&world, &bodies, remote);
    assert!(
        remote_after < far_y + 0.14,
        "remote sleeper should wake and drop on later excavation (before={}, after={remote_after})",
        far_y + 0.2
    );
    // Excavating beneath a coarse-laid sleeper *before* focus ever reaches it must also wake it.
    let pre_spot = Location::new(-300.1, 0., 0.1);
    let pre_y = world.sample(pre_spot).height;
    let pre_stone = Solid::new(Shape::cuboid([0.3, 0.2, 0.3]), 2200.);
    let pre_cut = bodies.lay(&mut world, pre_stone, at(-300.1, pre_y + 0.2, 0.1), false);
    for _ in 0..10 {
        world.step_empty(TICK, far_spot);
    }
    assert!(bodies.rests(&world, pre_cut));
    world.brush(pre_spot, cut, 0.6);
    for _ in 0..60 {
        world.step_empty(TICK, pre_spot);
    }
    let pre_after = height(&world, &bodies, pre_cut);
    assert!(
        pre_after < pre_y + 0.14,
        "coarse-laid sleeper excavated before focus arrival should wake and drop (before={}, after={pre_after})",
        pre_y + 0.2
    );
}

/// Fast-spinning bodies stay clean above soft soil and on hard ground, and still dig a pit
/// when dropped fast onto soft sand.
#[test]
fn dig_precheck_preserves_soft_impact_and_hard_ground_stops() {
    let part_a = Part::new(Shape::cuboid([0.25, 0.2, 0.25]), 1600.).at([0., -0.1, 0.]);
    let part_b = Part::new(Shape::cuboid([0.2, 0.15, 0.2]), 1600.).at([0., 0.2, 0.]);
    let boulder = Solid::of([part_a, part_b]);

    // 1. Tumbling drop onto soft sand must still dig in and settle below undisturbed surface.
    let mut soft = soil([0., 2., 0., 0.]);
    let bodies = Bodies::join(&mut soft);
    let dropped = bodies.throw(
        &mut soft,
        boulder.clone(),
        at(0., 3.2, 0.),
        [0., -3., 0.],
        [4., 0., 2.],
    );
    run(&mut soft, 1.5);
    let pit_bed = soft.sample(Location::ZERO).height;
    let settled_y = height(&soft, &bodies, dropped);
    assert!(
        pit_bed < -0.05 && settled_y < 0.35,
        "fast tumbling drop onto soft sand should dig a pit (bed={pit_bed:.4}, y={settled_y:.4})"
    );

    // 2. Same tumbling drop onto bare rock must not excavate or sink below the surface.
    let mut hard = soil([0.; 4]);
    let hard_bodies = Bodies::join(&mut hard);
    let on_rock = hard_bodies.throw(
        &mut hard,
        boulder,
        at(0., 1.8, 0.),
        [0., -3., 0.],
        [4., 0., 2.],
    );
    run(&mut hard, 1.5);
    let rock_y = height(&hard, &hard_bodies, on_rock);
    assert!(
        rock_y > 0.1,
        "tumbling body on bare rock must stay above rock surface (y={rock_y:.4})"
    );
}

/// A non-frail 2 m horizontal timber rotating at 24 rad/s with stationary COM must rebuild
/// a cached heightfield slab when a fresh ridge sits inside its angular sweep (outside linear + 5 cm).
#[test]
fn rotating_timber_hits_freshly_edited_ridge_in_its_sweep() {
    let flat_rock = |_: [f64; 2]| Column {
        height: 0.,
        hardness: 1.,
        joints: 0.,
        ..Column::default()
    };
    let mut world = Domain::new_box(flat_rock, [[-1., -1.], [4., 4.]]);
    let bodies = Bodies::join(&mut world);
    // Warm and cache tile [0, 0]'s flat heightfield slab via a nearby awake body in the same bubble.
    let anchor = Solid::new(Shape::cuboid([0.15; 3]), 800.);
    let _seed = bodies.add(&mut world, anchor, at(0.4, 0.25, 0.4));
    world.step_empty(TICK, Location::new(1., 0., 1.));

    // Raise a +0.6 m ridge at cell [13, 4] (x ~= 1.898 m, z ~= 0.633 m): strictly outside
    // the timber's start-of-tick z in [0.92, 1.08] + 0.05 m margin (z >= 0.87 -> vertex row z >= 5),
    // yet squarely inside the +X end's 1-tick sweep at 24 rad/s (z down to ~0.53 m).
    let cell = oxel_ground::CELL;
    let ridge_at = Location::at_cell(13, 4).translated([0.5 * cell, 0., 0.5 * cell]);
    let disk_r = 0.05;
    let factor = cell * cell / (std::f64::consts::PI * disk_r * disk_r);
    world.release_column(ridge_at, disk_r, 0.6 * factor, Material::Sand);
    assert!(
        world.sample(ridge_at).height > 0.5,
        "ridge should stand > 0.5 m high (got {})",
        world.sample(ridge_at).height
    );

    let timber = Solid::new(Shape::cuboid([1.0, 0.08, 0.08]), 600.);
    let one = bodies.throw(
        &mut world,
        timber,
        at(1.0, 0.09, 1.0),
        [0., 0., 0.],
        [0., 24., 0.],
    );
    world.step_empty(TICK, Location::new(1., 0., 1.));

    let wy = bodies.state(&world, one).unwrap().twist[4];
    assert!(
        wy < 16.,
        "rotating timber swept past freshly edited ridge without rebuilding cached slab (wy={wy:.3} rad/s)"
    );
}

/// A rotating non-frail timber whose stationary COM and start-of-tick AABB + 5 cm stay strictly
/// inside tile [0, 0] must still load neighbouring tile [0, 1] when its angular sweep crosses into it.
#[test]
fn rotating_timber_loads_neighbor_tile_across_boundary() {
    // Tile [0, 0] vertices run through z = 16 (z = 16.5 * CELL = 2.3203 m); cell row z >= 17
    // (z >= 2.39 m) belongs strictly to neighbouring tile [0, 1].
    let wall = |[_, z]: [f64; 2]| Column {
        height: if z >= 2.38 { 0.6 } else { 0. },
        hardness: 1.,
        joints: 0.,
        ..Column::default()
    };
    let mut world = Domain::new_box(wall, [[-1., 0.], [4., 4.5]]);
    let bodies = Bodies::join(&mut world);
    let focus = Location::new(1.0, 0., 2.25);

    // Timber COM at z = 2.18 m, half_z = 0.08 m -> max z = 2.26 m; +0.05 m = 2.31 m < 2.3203 m.
    // Spinning at -24 rad/s sweeps the +X tip to z ~= 2.57 m, deep into the +0.6 m wall on tile [0, 1].
    let timber = Solid::new(Shape::cuboid([1.0, 0.08, 0.08]), 600.);
    let one = bodies.throw(
        &mut world,
        timber,
        at(1.0, 0.09, 2.18),
        [0., 0., 0.],
        [0., -24., 0.],
    );
    world.step_empty(TICK, focus);

    let wy = bodies.state(&world, one).unwrap().twist[4];
    assert!(
        wy > -16.,
        "rotating timber swept into neighbouring tile [0, 1] wall without loading tile (wy={wy:.3} rad/s)"
    );
}
