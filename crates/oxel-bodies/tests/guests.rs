//! What others move, in one another's way: the pickup, a ship, somebody on foot.
//! Nobody here is a body of `oxel-bodies` itself, but for one crate.
use oxel_bodies::{Bodies, Grip, Pose, Rod, Section, Shape, Solid, Stuff};
use oxel_ground::{
    Column, Controls, Domain, Location,
    systems::{Body, Io, Linear, Next, Push, Slot, Span, Step, TICK},
};
use oxel_systems::math::*;
use oxel_vehicle::rigid::HULL_BOXES;

fn road() -> Domain {
    Domain::new_with_pickup(|_: [f64; 2]| Column {
        hardness: 1.,
        joints: 0.,
        ..Column::default()
    })
}
/// A block over the road that nothing turns. It wants to go along Z at `walks` m/s
/// if it wants anything, and takes its turn as a boat or a person does.
fn block(world: &mut Domain, half: Vec3, mass: f64, at: Location, walks: Option<f64>) -> Slot {
    let ports = world.ports();
    let mut mobility = [[0.; 6]; 6];
    (0..3).for_each(|k| mobility[k][k] = 1. / mass);
    let graph = world.graph_mut();
    let slot = graph.edit(&ports.bodies).enter(vec![Body {
        at,
        mobility,
        ..Body::default()
    }]);
    graph.add(format!("block of {mass} kg"), Step::new(0), |w| {
        w.rank(Domain::MEET);
        let (look, pushes) = (w.writes(&ports.bodies), w.takes(&ports.pushes));
        move |io: &Io, over: Span| {
            let mut push = Push::default();
            io.take(&pushes)
                .take(slot, over, |_, more| push = push.plus(more));
            let mut look = io.write(&look);
            let now = &mut look.step(slot, over).expect("it is there").1[0];
            (0..3).for_each(|k| now.twist[k] += push.six[k] / mass);
            // A tick has as many steps as that of a person or of a ship.
            let parts = (240. * over.dt() - 1e-9).ceil().max(1.);
            let h = over.dt() / parts;
            for _ in 0..parts as usize {
                if let Some(walks) = walks {
                    // Their feet carry them and hold them back, as hard as soles grip.
                    (now.twist[0], now.twist[1]) = (0., 0.);
                    now.twist[2] += (10. * (walks - now.twist[2])).clamp(-5., 5.) * h;
                }
                now.at = now.at.translated(std::array::from_fn(|k| now.twist[k] * h));
            }
            Next::Again
        }
    });
    world
        .graph_mut()
        .edit(&ports.pieces)
        .set(slot, Solid::new(Shape::cuboid(half), 1.).pieces());
    slot
}
fn seen(world: &Domain, slot: Slot) -> Body {
    world
        .graph()
        .look(&world.ports().bodies)
        .last(slot)
        .expect("it is there")[0]
}

#[test]
fn a_guest_that_met_nothing_gets_no_push() {
    let mut world = road();
    let _bodies = Bodies::join(&mut world);
    let at = world.pose().position.translated([5., 1., 3.]);
    let slot = block(&mut world, [0.3; 3], 80., at, None);
    // Close enough to share a bubble, far enough never to touch.
    block(&mut world, [0.3; 3], 90., at.translated([0., 0., 1.]), None);
    let mut body = seen(&world, slot);
    body.twist[0] = 0.123;
    let ports = world.ports();
    world.graph_mut().edit(&ports.bodies).set(slot, vec![body]);
    for dt in [1. / 60., 1. / 15., 1. / 240.] {
        world.step(dt, Controls::default());
        assert_eq!(seen(&world, slot).twist, body.twist);
    }
}

/// How deep a corner of the pickup's shell is in a block, m.
fn depth(world: &Domain, block: Slot, half: Vec3) -> f64 {
    let (pose, at) = (world.pose(), seen(world, block).at);
    let corners = HULL_BOXES.iter().flat_map(|b| {
        (0..8).map(move |i: usize| -> Vec3 { std::array::from_fn(|k| b[(i >> k) & 1][k]) })
    });
    let deep = corners.map(|own| {
        let p = add(pose.position.relative_to(at), rotate(pose.orientation, own));
        (0..3)
            .map(|k| half[k] - p[k].abs())
            .fold(f64::INFINITY, f64::min)
    });
    deep.fold(f64::NEG_INFINITY, f64::max)
}

/// The pickup runs into a ship of 40 t and into a boat of 4.5 t. It never gets into
/// them, and what comes of it does not depend on the length of a tick, in which it
/// goes 4.4 m at worst.
#[test]
fn a_blow_is_the_same_at_any_rate() {
    const HALF: Vec3 = [2., 1.2, 2.];
    for (mass, speed) in [(40e3, 60.), (40e3, 240.), (4.5e3, 60.), (4.5e3, 240.)] {
        let ends = [15., 60., 240.].map(|rate| {
            let mut world = road();
            let bodies = Bodies::join(&mut world);
            let brake = Controls { brake: true, ..Controls::default() };
            (0..60).for_each(|_| world.step(TICK, brake));
            let from = world.pose().position;
            let there = Location { local: [from.local[0], 1.4, from.local[2]], ..from }.translated([0., 0., 9.3]);
            let one = block(&mut world, HALF, mass, there, None);
            let own = 1. / seen(&world, Domain::PICKUP).mobility[0][0];
            bodies.push(&mut world, Domain::PICKUP, from, [0., 0., own * speed / 3.6]);
            let (mut deepest, mut before, mut after) = (f64::NEG_INFINITY, 0., 0.);
            while after < 0.3 {
                let was = seen(&world, Domain::PICKUP).twist[2];
                world.step(1. / rate, Controls::default());
                deepest = deepest.max(depth(&world, one, HALF));
                if after > 0. || seen(&world, one).twist[2] > 0.01 {
                    if after == 0. {
                        before = was;
                    }
                    after += 1. / rate;
                }
                assert!(world.diagnostics().time < 5., "it never got there");
            }
            let got = mass * seen(&world, one).twist[2];
            let law = own * mass / (own + mass) * before;
            println!("{mass} kg, {speed} km/h, {rate} Hz: {deepest:.3} m deep, {before:.1} m/s before, {:.3} of one blow", got / law);
            assert!(deepest < 0.05, "{deepest} m inside at {rate} ticks a second");
            got / law
        });
        let middle = ends.iter().sum::<f64>() / 3.;
        assert!(
            (0.9..1.1).contains(&middle),
            "{ends:?} of what a blow gives"
        );
        assert!(
            ends.iter().all(|e| (e / middle - 1.).abs() < 0.04),
            "{ends:?} at 15, 60 and 240 ticks a second"
        );
    }
}

/// Somebody on foot stops at a ship and at a crate, and does not go through them.
#[test]
fn nobody_walks_through_anything() {
    for rate in [15., 60., 240.] {
        let mut world = road();
        let bodies = Bodies::join(&mut world);
        // Far from the pickup.
        let ways = [30., 60.].map(|x| {
            let who = block(
                &mut world,
                [0.2, 0.8, 0.2],
                80. + x,
                Location::new(x, 0.9, 0.),
                Some(1.4),
            );
            (x, who)
        });
        let ship = block(
            &mut world,
            [4., 3., 4.],
            15e3,
            Location::new(ways[0].0, 3., 8.),
            None,
        );
        let wood = Solid::new(Shape::cuboid([0.75, 0.55, 0.75]), 1.).weighing(350.);
        let load = bodies.add(
            &mut world,
            wood,
            Pose::at(Location::new(ways[1].0, 0.551, 4.)),
        );
        for _ in 0..(10. * rate) as usize {
            world.step(1. / rate, Controls::default());
            let gap = |who: Slot, other: Slot, half: f64| {
                seen(&world, other).at.relative_to(seen(&world, who).at)[2] - half - 0.2
            };
            let gaps = [gap(ways[0].1, ship, 4.), gap(ways[1].1, load, 0.75)];
            assert!(
                gaps.iter().all(|g| *g > -0.02),
                "{gaps:?} m left at {rate} ticks a second"
            );
        }
        let end = seen(&world, ways[0].1).at.relative_to(Location::ZERO);
        assert!(
            end[2] > 3.5 && end.iter().all(|v| v.is_finite()),
            "they got to {end:?}"
        );
    }
}

/// Two that have come to rest against each other push no more, and whoever has
/// nobody near drives as if there were nobody at all.
#[test]
fn whoever_is_far_away_costs_nothing() {
    let [mut with, mut without] = [0; 2].map(|_| {
        Domain::new_with_pickup(|_: [f64; 2]| Column {
            soil: [0., 0., 0.4, 0.],
            ..Column::default()
        })
    });
    Bodies::join(&mut with);
    for (z, mass) in [(0., 900.), (2.001, 901.)] {
        block(&mut with, [1.; 3], mass, Location::new(60., 1., z), None);
    }
    let pushes = with.ports().pushes;
    for tick in 0..180 {
        for world in [&mut with, &mut without] {
            world.step(
                TICK,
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
        assert!(
            tick < 120 || !with.graph().look(&pushes).waits(),
            "they push each other at rest"
        );
    }
}

/// Somebody of 80 kg lifts a crate of 20 kg off the road and walks away with it. They feel
/// its weight, it follows their hands, and it falls once they let go. One of 200 kg stays
/// where it is.
#[test]
fn hands_lift_carry_and_let_go() {
    for rate in [15., 60., 240.] {
        let mut world = road();
        let bodies = Bodies::join(&mut world);
        let who = block(
            &mut world,
            [0.2, 0.6, 0.2],
            80.,
            Location::new(30., 1.1, 0.),
            Some(1.),
        );
        let wood = |mass: f64| Solid::new(Shape::cuboid([0.25, 0.15, 0.2]), 1.).weighing(mass);
        let put = |world: &mut Domain, mass: f64| {
            let at = Location::new(30., 0.151, 0.5);
            bodies.add(world, wood(mass), Pose::at(at))
        };
        let light = put(&mut world, 20.);
        let grip = Grip {
            body: light,
            at: [0.; 3],
            to: [0., 0.1, 0.5],
            turn: Some(IDENTITY),
            lift: 500.,
            push: 400.,
            twist: 60.,
            meets: false,
        };
        let go = |world: &mut Domain, seconds: f64| {
            for _ in 0..(seconds * rate).round() as usize {
                world.step(1. / rate, Controls::default());
            }
        };
        assert!(bodies.grip(&mut world, who, Some(grip)));
        go(&mut world, 2.);
        let (one, own) = (seen(&world, light), seen(&world, who));
        let off = sub(one.at.relative_to(own.at), grip.to);
        // It hangs in the arms by what its weight pulls them down.
        assert!(
            norm(off) < 0.05 && one.at.local[1] > 1.1,
            "{off:?} m off the hands at {rate} ticks a second"
        );
        assert!((one.twist[2] - 1.).abs() < 0.05, "{:?}", one.twist);
        assert!(bodies.grip(&mut world, who, None) && bodies.gripped(&world, who).is_none());
        go(&mut world, 3.);
        assert!(bodies.rests(&world, light), "{:?}", seen(&world, light));
        // Too heavy.
        let heavy = put(&mut world, 200.);
        let start = seen(&world, heavy).at;
        let other = block(
            &mut world,
            [0.2, 0.6, 0.2],
            81.,
            Location::new(30., 1.1, 0.),
            Some(0.),
        );
        let grip = Grip {
            body: heavy,
            ..grip
        };
        assert!(bodies.grip(&mut world, other, Some(grip)));
        go(&mut world, 1.);
        let went = seen(&world, heavy).at.relative_to(start);
        assert!(norm(went) < 0.05, "{went:?} at {rate}");
        bodies.remove(&mut world, heavy);
        go(&mut world, 0.2);
        assert!(bodies.gripped(&world, other).is_none());
    }
}

/// Who pulls at a thin pole until it breaks has its upper part in their hands.
#[test]
fn hands_keep_the_part_that_broke_off() {
    for rate in [15., 60., 240.] {
        let mut world = road();
        let bodies = Bodies::join(&mut world);
        let start = Location::new(30., 1.1, 0.);
        let who = block(&mut world, [0.2, 0.6, 0.2], 80., start, Some(-0.5));
        let rod = Rod::new(Stuff::WOOD, Section::round(0.014), 2.);
        let foot = Location::new(30., 0., 0.5);
        let pole = bodies.plant(&mut world, rod, foot, 0.4, IDENTITY);
        let grip = Grip {
            body: pole,
            at: [0., 1.7, 0.],
            to: [0., 0.2, 0.5],
            turn: None,
            lift: 500.,
            push: 400.,
            twist: 60.,
            meets: true,
        };
        assert!(bodies.grip(&mut world, who, Some(grip)));
        (0..(4. * rate) as usize).for_each(|_| world.step(1. / rate, Controls::default()));
        let held = bodies.gripped(&world, who).expect("they still hold it");
        let far = seen(&world, held.body).at.relative_to(seen(&world, who).at);
        assert!(
            held.body != pole && norm(far) < 1.5,
            "they hold {held:?} at {far:?} at {rate} ticks a second"
        );
    }
}
