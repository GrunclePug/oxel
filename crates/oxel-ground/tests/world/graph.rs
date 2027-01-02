//! What somebody else's systems can rely on in the ticks of a world.
use oxel_ground::divide::{Divide, Scenario, open};
use oxel_ground::systems::{Air, Body, Field, Inbox, Io, Next, Push, Slot, Span, Step, TICK};
use oxel_ground::{
    Column, Contact, Controls, Domain, Ground, Guest, Immersion, Location, TestBed, Wind,
};
use std::panic::{AssertUnwindSafe, catch_unwind};

fn sand(_: [f64; 2]) -> Column {
    Column {
        soil: [0., 0.4, 0., 0.],
        ..Column::default()
    }
}
fn drive(world: &mut Domain, ticks: usize) {
    for _ in 0..ticks {
        let controls = Controls {
            throttle: 0.6,
            steer: 0.2,
            ..Controls::default()
        };
        world.step(TICK, controls);
    }
}
fn state(world: &Domain) -> String {
    format!(
        "{:?} {:?} {:?}",
        world.pose(),
        world.diagnostics(),
        world.inventory()
    )
}

/// Up there and without air nothing else pushes, so all of it shows in the momentum.
#[test]
fn a_push_reaches_the_pickup_whole_at_any_step() {
    for n in [-2, 0, 4] {
        let mut world = Domain::on_test_bed(TestBed::default());
        world.roll_over(0., 60.);
        let (pushes, air) = (world.ports().pushes, world.ports().air);
        *world.graph_mut().edit(&air) = Field::new(|_, _, _| Air {
            pressure: 0.,
            ..Air::default()
        });
        world.graph_mut().add("fan", Step::new(n), |w| {
            let pushes = w.gives(&pushes);
            move |io: &Io, over: Span| {
                let wind = Push::at(0, [0.; 3], [3000. * over.dt(), 0., 0.]);
                io.give(&pushes).give(Domain::PICKUP, 0, wind, over);
                Next::Again
            }
        });
        (0..64).for_each(|_| world.step(TICK, Controls::default()));
        let waits: f64 = world.graph().look(&pushes).all().map(|a| a.2.six[0]).sum();
        let gained = world.truck_momenta().0[0];
        let given = 3000. * 64. * TICK;
        assert!((gained + waits - given).abs() < 1e-6, "step {n}: {gained}");
        assert!(waits < 0.02 * given);
    }
}

#[test]
fn the_pickup_is_shown_as_it_answers() {
    let mut world = Domain::on_test_bed(TestBed::default());
    let shown = |w: &Domain| {
        w.graph()
            .look(&w.ports().bodies)
            .last(Domain::PICKUP)
            .unwrap()[0]
    };
    let same = |w: &Domain| {
        let (body, pose) = (shown(w), w.pose());
        assert_eq!(body.at, pose.position);
        assert_eq!(
            (body.turn, body.twist[..3].to_vec()),
            (pose.orientation, pose.velocity.to_vec())
        );
        assert_eq!(body.twist[3..], pose.angular_velocity);
    };
    same(&world);
    drive(&mut world, 90);
    same(&world);
    assert_eq!(shown(&world).free, [0.; 6]);
    world.roll_over(0.4, 30.);
    same(&world);
    // What a push does in the next tick, but for the fall and the springs.
    let push = Push::at(0, [0.4, 0.1, -1.], [900., 200., -400.]);
    let mut twin = Domain::on_test_bed(TestBed::default());
    drive(&mut twin, 90);
    twin.roll_over(0.4, 30.);
    let over = Span {
        from: world.graph().now(),
        to: world.graph().now().ticks(1),
    };
    let inbox = world.ports().pushes;
    world
        .graph_mut()
        .edit(&inbox)
        .give(Domain::PICKUP, 0, push, over);
    let mobility = shown(&world).mobility;
    for w in [&mut world, &mut twin] {
        w.step(TICK, Controls::default());
    }
    for (i, row) in mobility.iter().enumerate() {
        let expected: f64 = row.iter().zip(push.six).map(|(m, j)| m * j).sum();
        let gained = shown(&world).twist[i] - shown(&twin).twist[i];
        assert!(
            (gained - expected).abs() < 0.03,
            "{i}: {gained} for {expected}"
        );
    }
    assert!(shown(&world).free[1] < -0.16);
    world.rescue();
    same(&world);
    world.relocate(Location::at_cell(1 << 90, -7), 1.);
    same(&world);
}

#[test]
fn a_system_that_only_looks_changes_nothing() {
    for alone_us in [0., 60.] {
        let [mut plain, mut watched] = [(); 2].map(|()| open(Scenario::ProvingGround, 42));
        let bodies = watched.ports().bodies;
        let graph = watched.graph_mut();
        graph.alone_us = alone_us;
        let seen = graph.port("seen", "m/s", Vec::new());
        for (name, n) in [("fast", -3), ("tick", 0), ("slow", 2)] {
            graph.add(name, Step::new(n), |w| {
                let (bodies, seen) = (w.reads(&bodies), w.writes(&seen));
                move |io: &Io, over: Span| {
                    let body = io.read(&bodies).at(Domain::PICKUP, 0, over.from).unwrap();
                    io.write(&seen).push(body.twist[2]);
                    Next::Again
                }
            });
        }
        drive(&mut plain, 120);
        drive(&mut watched, 120);
        assert_eq!(state(&plain), state(&watched));
        assert_eq!(watched.graph().look(&seen).len(), 120 * 8 + 120 + 30);
    }
}

#[test]
fn systems_outlive_a_reset_and_take_any_tick() {
    let mut world = Domain::new_with_pickup(sand);
    let graph = world.graph_mut();
    let count = graph.port("count", "", (0, 0.));
    graph.add("counter", Step::new(0), |w| {
        let count = w.writes(&count);
        move |io: &Io, over: Span| {
            let mut count = io.write(&count);
            *count = (count.0 + 1, count.1 + over.dt());
            Next::Again
        }
    });
    world.step(3. * TICK, Controls::default());
    world.reset(Divide::new(Scenario::ProvingGround, 42));
    // A step is one tick up to 1/15 s, and as many of 1/60 s as it takes beyond that.
    let mut seconds = 3. * TICK;
    for dt in [0.011, 1. / 144., 1. / 15., 0.1] {
        world.step(dt, Controls::default());
        seconds += dt;
    }
    let (ticks, passed) = *world.graph().look(&count);
    assert_eq!(ticks, 1 + 3 + 6);
    // The clock of a graph counts in parts of 6 microseconds of a tick.
    assert!((passed - seconds).abs() < 1e-5, "{passed} s of {seconds}");
}

/// A vehicle of the project's own, in the graph and in `step_with`.
#[test]
fn a_world_without_the_pickup_has_a_turn_for_yours() {
    let mut world = Domain::new_empty(sand);
    let graph = world.graph_mut();
    let speed = graph.port("speed", "m/s", 0.);
    let kicks = graph.port("kicks", "N s", Inbox::<f64>::default());
    graph.add("engine", Step::new(-2), |w| {
        let kicks = w.gives(&kicks);
        move |io: &Io, over: Span| {
            io.give(&kicks)
                .give(Slot::fixed(0), 0, 500. * over.dt(), over);
            Next::Again
        }
    });
    graph.add("cart", Step::new(0), |w| {
        let (kicks, speed) = (w.takes(&kicks), w.writes(&speed));
        move |io: &Io, over: Span| {
            io.take(&kicks)
                .take(Slot::fixed(0), over, |_, j| *io.write(&speed) += j / 100.);
            Next::Again
        }
    });
    let mut at = Location::ZERO;
    // Not every closure can leave its thread.
    let visits = std::rc::Rc::new(std::cell::Cell::new(0));
    for tick in 0..120 {
        let v = *world.graph().look(&speed);
        at = at.translated([0., 0., v * TICK]);
        let step = catch_unwind(AssertUnwindSafe(|| {
            world.step_with(TICK, at, |ground, origin, dt| {
                assert_eq!(dt, TICK);
                assert_ne!(tick, 60, "the cart lost a wheel");
                let [x, _, z] = at.relative_to(origin);
                assert!(ground.sample(x, z).height.abs() < 0.1);
                visits.set(visits.get() + 1);
            });
        }));
        assert_eq!(step.is_err(), tick == 60);
        // The ground is back in either case.
        assert!(world.sample(at).height.abs() < 0.1);
    }
    assert_eq!(visits.get(), 119);
    let v = *world.graph().look(&speed);
    assert!((v - 5. * 119. * TICK).abs() < 0.2, "{v} m/s");
}

/// The guide of `oxel-systems` says this works on any body. Here on the
/// pickup, in a wind that everything else feels too.
#[test]
fn the_air_of_the_world_reaches_every_system() {
    let mut world = Domain::new_with_pickup(sand);
    world.set_weather(0., 21., false);
    world.set_wind(Wind {
        speed: 12.,
        towards: 0.4,
        roughness: 0.01,
    });
    let air = world.ports().air;
    let felt = world.graph_mut().port("felt", "m/s", [0.; 3]);
    world.graph_mut().add("mast", Step::new(-1), |w| {
        let (air, felt) = (w.reads(&air), w.writes(&felt));
        move |io: &Io, over: Span| {
            let here = Location::new(300., 0., -40.);
            let air = io.read(&air).at(here, 2., over.to);
            assert!((air.temperature - 294.15).abs() < 1e-9 && (air.density() - 1.2).abs() < 0.001);
            *io.write(&felt) = air.wind;
            Next::Again
        }
    });
    let mut most = 0_f64;
    for tick in 0..600 {
        if tick == 300 {
            world.set_wind(Wind {
                speed: 5.,
                towards: -1.,
                roughness: 0.01,
            });
        }
        world.step(TICK, Controls::default());
        let dust = world.wind_at(Location::new(300., 0., -40.), 2.);
        let felt = *world.graph().look(&felt);
        for (a, b) in felt.iter().zip(dust) {
            assert!((a - b).abs() < 1e-6, "tick {tick}: {felt:?} and {dust:?}");
        }
        most = most.max(felt[0].hypot(felt[2]));
    }
    assert!(most > 5., "{most} m/s");
}

/// A slot in the bodies of a world is never that of the pickup, with or
/// without one, and goes to the next who asks once it is free.
#[test]
fn a_body_of_your_own_gets_a_slot_of_its_own() {
    let mut empty = Domain::new_empty(sand);
    for world in [&mut Domain::new_with_pickup(sand), &mut empty] {
        let bodies = world.ports().bodies;
        let mut bodies = world.graph_mut().edit(&bodies);
        let [a, b] = [0, 1].map(|_| bodies.enter(vec![Body::default()]));
        assert!(a != b && a != Domain::PICKUP && b != Domain::PICKUP);
        bodies.leave(a);
        let c = bodies.enter(vec![Body::default()]);
        assert!(c != a && c != b && c != Domain::PICKUP && bodies.last(a).is_none());
    }
}

/// The same roller, once as a guest from outside and once as a system.
#[test]
fn a_system_meets_the_ground_as_a_guest_does() {
    struct Roller(f64);
    impl Roller {
        fn at(&self) -> Location {
            Location::new(40., 0., 1.5 * self.0)
        }
        fn press(&mut self, ground: &mut dyn Ground, origin: Location, dt: f64) {
            let [x, _, z] = self.at().relative_to(origin);
            let bed = ground.sample(x, z);
            let load = 20_000.;
            ground.apply(Contact {
                wheel: Some(7),
                point: [x, bed.height, z],
                normal: bed.normal,
                forward: [0., 0., 1.],
                impulse: [0., -load * dt, 0.],
                normal_load: load,
                pressure: load / 0.4,
                length: 0.4,
                width: 1.,
                hub_speed: 1.5,
                dt,
                ..Contact::default()
            });
            self.0 += dt;
        }
    }
    impl Guest for Roller {
        fn at(&self) -> Location {
            Roller::at(self)
        }
        fn meet(&mut self, ground: &mut dyn Ground, origin: Location, dt: f64) {
            self.press(ground, origin, dt);
        }
    }
    for pickup in [true, false] {
        let new = || {
            if pickup {
                Domain::new_with_pickup(sand)
            } else {
                Domain::new_empty(sand)
            }
        };
        let focus = Some(Location::new(40., 0., 0.));
        let (mut a, mut b) = (new(), new());
        let mut roller = Roller(0.);
        let ground = b.ground();
        b.graph_mut().add("roller", Step::new(0), |w| {
            w.rank(Domain::MEET);
            let ground = w.writes(&ground);
            let mut roller = Roller(0.);
            move |io: &Io, over: Span| {
                io.write(&ground).meet(roller.at(), |ground, origin| {
                    roller.press(ground, origin, over.dt())
                });
                Next::Again
            }
        });
        for _ in 0..90 {
            let controls = Controls {
                throttle: 0.5,
                ..Controls::default()
            };
            a.step_among(TICK, controls, focus, &mut [&mut roller]);
            b.step_among(TICK, controls, focus, &mut []);
        }
        assert_eq!(state(&a), state(&b));
        let rut = |w: &Domain| w.sample(Location::new(40., 0., 1.)).height;
        assert!(rut(&a) < -0.003 && rut(&a) == rut(&b), "{} m", rut(&a));
    }
}

/// Water that a guest holds back presses on the guest, wherever the pickup is.
#[test]
fn a_hull_in_a_lake_leaves_the_pickup_ashore_alone() {
    struct Drum(f64);
    impl Guest for Drum {
        fn at(&self) -> Location {
            Location::new(16. + self.0, 0., 0.)
        }
        fn meet(&mut self, ground: &mut dyn Ground, origin: Location, dt: f64) {
            let [x, y, z] = self.at().relative_to(origin);
            ground.immerse(Immersion {
                wheel: Some(5),
                position: [x, y + 0.2, z],
                velocity: [2., 0., 0.],
                axle: [0., 0., 1.],
                forward: [1., 0., 0.],
                up: [0., 1., 0.],
                radius: 0.5,
                width: 0.5,
                dt,
                ..Immersion::default()
            });
            self.0 += 2. * dt;
        }
    }
    let shore = |[x, _]: [f64; 2]| Column {
        height: if x > 8. { -1. } else { 0.3 },
        water_level: (x > 8.).then_some(0.),
        ..Column::default()
    };
    let [with, without] = [true, false].map(|hull| {
        let mut world = Domain::new_with_pickup(shore);
        let mut drum = Drum(0.);
        for _ in 0..120 {
            let at = drum.at();
            let mut guests: Vec<&mut (dyn Guest + Send)> = Vec::new();
            if hull {
                guests.push(&mut drum);
            }
            world.step_among(
                TICK,
                Controls {
                    brake: true,
                    ..Controls::default()
                },
                Some(at),
                &mut guests,
            );
        }
        assert!(
            !hull || world.diagnostics().displaced_m3 > 0.02,
            "it is in the water"
        );
        world.pose()
    });
    let moved = with.position.relative_to(without.position);
    assert!(moved.iter().all(|v| v.abs() < 1e-6), "{moved:?} m");
}

/// Only the pickup's own wheels throw what they cut. A guest that slips keeps
/// its cut on the ground.
#[test]
fn a_guest_that_slips_cuts_and_throws_nothing() {
    struct Boot;
    impl Guest for Boot {
        fn at(&self) -> Location {
            Location::ZERO
        }
        fn meet(&mut self, ground: &mut dyn Ground, origin: Location, dt: f64) {
            let [x, _, z] = self.at().relative_to(origin);
            let bed = ground.sample(x, z);
            let load = 800.;
            ground.apply(Contact {
                wheel: Some(1000),
                point: [x, bed.height, z],
                normal: bed.normal,
                forward: [0., 0., 1.],
                impulse: [0., -load * dt, -0.5 * load * dt],
                normal_load: load,
                pressure: load / 0.022,
                slip_speed: -1.,
                length: 0.29,
                width: 0.1,
                dt,
                ..Contact::default()
            });
        }
    }
    let mut world = Domain::new_box(sand, [[-1., -1.], [1., 1.]]);
    let before = world.inventory().minerals_m3;
    for _ in 0..60 {
        world.step_among(TICK, Controls::default(), None, &mut [&mut Boot]);
    }
    assert!(world.sample(Location::ZERO).height < -0.003);
    for (a, b) in before.iter().zip(world.inventory().minerals_m3) {
        assert!((a - b).abs() < 1e-12, "{a} m³ became {b}");
    }
}
