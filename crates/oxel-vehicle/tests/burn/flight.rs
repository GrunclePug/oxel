//! Engines on a body in a place of their own.
use oxel_systems::*;
use oxel_vehicle::burn::{engine::*, gas::*, nozzle::G0, system::*, table::*, tank::*};
use std::sync::Arc;

/// Moves one body, as heavy as its craft is by then, without turning it.
fn mover(place: &mut Graph, ports: &Ports, craft: Craft) -> (Slot, Rocket) {
    let slot = place.edit(&ports.bodies).enter(vec![Body::default()]);
    let rocket = engines(place, ports, "rocket", slot, craft.clone());
    let (tanks, engines) = (rocket.tanks.clone(), rocket.engines.clone());
    place.add("mover", Step::new(0), |w| {
        let (tanks, engines) = (w.reads(&tanks), w.reads(&engines));
        let (bodies, pushes, pull) = (
            w.writes(&ports.bodies),
            w.takes(&ports.pushes),
            w.reads(&ports.gravity),
        );
        move |io: &Io, over: Span| {
            let mut push = Push::default();
            io.take(&pushes)
                .take(slot, over, |_, more| push = push.plus(more));
            let mass = craft.weigh(&io.read(&tanks), &io.read(&engines)).0;
            let mut bodies = io.write(&bodies);
            let Some((_, now)) = bodies.step(slot, over) else {
                return Next::Sleep;
            };
            let body = &mut now[0];
            let falls = io.read(&pull).at(body.at, f64::INFINITY, over.from);
            for i in 0..3 {
                body.mobility[i][i] = 1. / mass;
                body.twist[i] += push.six[i] / mass + falls[i] * over.dt();
                body.twist[i + 3] += push.six[i + 3];
            }
            let by = [0, 1, 2].map(|i| body.twist[i] * over.dt());
            body.at = body.at.translated(by);
            Next::Again
        }
    });
    (slot, rocket)
}
/// 24.5 kN of methane and oxygen under 800 kg.
fn lander() -> Craft {
    let table = Arc::new(Table::pair(&Gas::nasa(), METHANE, OXYGEN));
    let design = Design {
        feed: 22e5,
        ..Design::liquid(table, 24.5e3, 13.8e5, 3., 129.)
    };
    let mount = Mount {
        design: Arc::new(design),
        at: [0., -1., 0.],
        way: [0., -1., 0.],
        leans: 0.1,
        from: [0, 1],
    };
    let tanks = [
        (
            Tank::new(Fluid::oxygen(), 95., 300., 1.05, 22e5),
            [0., 0.5, 0.],
        ),
        (
            Tank::new(Fluid::methane(), 112., 100., 1.05, 22e5),
            [0., -0.5, 0.],
        ),
    ];
    Craft {
        mounts: vec![mount],
        tanks: tanks.into(),
        dry: (800., [0.; 3]),
        up: [0., 1., 0.],
    }
}
fn space() -> (Graph, Ports) {
    let mut place = Graph::new(Time(0));
    let ports = Ports::new(&mut place);
    *place.edit(&ports.air) = Field::new(|_, _, _| Air {
        pressure: 0.,
        ..Air::default()
    });
    *place.edit(&ports.gravity) = Field::new(|_, _, _| [0.; 3]);
    (place, ports)
}

#[test]
fn it_flies_as_far_as_its_exhaust_is_fast() {
    let (mut place, ports) = space();
    let craft = lander();
    let (slot, r) = mover(&mut place, &ports, craft.clone());
    let all = |place: &Graph| {
        let (tanks, engines) = (place.look(&r.tanks), place.look(&r.engines));
        let spent = *place.look(&r.spent);
        let gone = spent.water + spent.dioxide + spent.monoxide + spent.hydrogen + spent.other;
        (craft.weigh(&tanks, &engines).0, gone)
    };
    let (before, _) = all(&place);
    place.edit(&r.orders)[0].throttle = 1.;
    place.advance_to(Time(0).ticks(60 * 20));
    let (mass, gone) = all(&place);
    assert!(
        ((mass + gone) / before - 1.).abs() < 1e-12,
        "{mass} kg and {gone} kg of {before}"
    );
    let speed = place.look(&ports.bodies).last(slot).unwrap()[0].twist[1];
    let impulse = speed / G0 / (before / mass).ln();
    assert!(
        (impulse / 354. - 1.).abs() < 0.02,
        "{impulse} s, {speed} m/s"
    );
    let blast = place.look(&r.blasts).last(r.slot).unwrap()[0];
    assert!(blast.plume.force > 20e3 && blast.way == [0., -1., 0.]);

    // Off and dark, it costs nothing until somebody asks again.
    assert!(place.look(&r.engines)[0].skirt > 1200.);
    place.edit(&r.orders)[0].throttle = 0.;
    place.advance_to(Time(0).ticks(60 * 120));
    let steps = |place: &Graph| {
        place
            .systems()
            .iter()
            .find(|s| s.name == "rocket")
            .unwrap()
            .steps
    };
    let rests = steps(&place);
    place.advance_to(Time(0).ticks(60 * 160));
    assert_eq!(steps(&place), rests);
    assert_eq!(
        place.look(&r.blasts).last(r.slot).unwrap()[0].plume.force,
        0.
    );
    place.edit(&r.orders)[0].throttle = 1.;
    place.advance_to(Time(0).ticks(60 * 162));
    assert!(place.look(&r.blasts).last(r.slot).unwrap()[0].plume.force > 20e3);
}

#[test]
fn a_leaning_engine_turns_the_craft() {
    let (mut place, ports) = space();
    let (slot, r) = mover(&mut place, &ports, lander());
    place.edit(&r.orders)[0] = Order {
        throttle: 1.,
        lean: [1., 0., 0.],
    };
    place.advance_to(Time(0).ticks(60 * 2));
    let twist = place.look(&ports.bodies).last(slot).unwrap()[0].twist;
    // The exhaust goes to +x and down below the middle, so the craft goes to -x
    // and turns about z.
    assert!(twist[0] < 0. && twist[1] > 0. && twist[5] < 0., "{twist:?}");
}
