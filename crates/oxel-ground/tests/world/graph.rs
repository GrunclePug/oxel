//! What somebody else's systems can rely on in the ticks of a world.
use oxel_ground::systems::{Air, Field, Inbox, Io, Next, Push, Slot, Span, Step, TICK};
use oxel_ground::{Column, Contact, Controls, Domain, Ground, Guest, Location, TestBed};
use std::panic::{AssertUnwindSafe, catch_unwind};

fn sand(_: [f64; 2]) -> Column {
    Column {
        soil: [0., 0.4, 0., 0.],
        ..Column::default()
    }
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
