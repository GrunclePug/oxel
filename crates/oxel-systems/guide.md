# Add your own physics

A crate with its own physics needs `oxel-systems` and nothing else. It has a function that takes a graph and the [`Ports`](crate::Ports) of a place and adds its systems. This one hangs a sail on any body, whoever simulates that body:

```
use oxel_systems::*;

/// A sail of `area` m², its middle `own` metres from the centre of mass in the
/// axes of the body.
pub fn sail(place: &mut Graph, ports: &Ports, on: Slot, own: Vec3, area: f64) -> Node {
    // Up to which step it holds. It gets the longest one of the graph below that.
    place.add("sail", Step::within(1. / 60.), |w| {
        // What it opens. Systems that share nothing run side by side.
        let (air, bodies, pushes) = (w.reads(&ports.air), w.reads(&ports.bodies), w.gives(&ports.pushes));
        move |io: &Io, over: Span| {
            let bodies = io.read(&bodies);
            let Some(body) = bodies.last(on).map(|b| b[0]) else { return Next::Sleep };
            let arm = body.arm(own);
            // The wind there, 3 m over the ground or the water.
            let air = io.read(&air).at(body.at.translated(arm), 3., over.from);
            let speed = body.speed(arm);
            let past = (0..3).map(|k| (air.wind[k] - speed[k]).powi(2)).sum::<f64>().sqrt();
            if past < 1e-6 {
                return Next::Sleep; // until the body or the air changes
            }
            // N per m/s of wind that blows past, with 1.2 for a flat plate.
            let drag = 0.5 * 1.2 * air.density() * area * past;
            let mut pushes = io.give(&pushes);
            for way in [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]] {
                // How fast it will be there with what others have given, and
                // the mass that answers. So no step is too long to be stable.
                let row = Push::at(body.at.chart, arm, way).six;
                let here = body.side(&row, pushes.due(on, 0, over.to));
                let wind = Side { level: (0..3).map(|k| air.wind[k] * way[k]).sum(), capacity: f64::INFINITY };
                let j = settle(wind, here, drag, over.dt()); // N s, never a force
                pushes.give(on, 0, Push::at(body.at.chart, arm, way.map(|v| v * j)), over);
            }
            Next::Again
        }
    })
}

// A place without a ground is enough for a test or a rig.
let mut place = Graph::new(Time(0));
let ports = Ports::new(&mut place);
let wind = Air { wind: [8., 0., 0.], ..Air::default() };
*place.edit(&ports.air) = Field::new(move |_, _, _| wind);
let raft = drifter(&mut place, &ports, 500.);
sail(&mut place, &ports, raft, [0.; 3], 10.);
place.advance_to(Time(0).ticks(60 * 60));
let speed = place.look(&ports.bodies).last(raft).unwrap()[0].twist[0];
let k = 0.5 * 1.2 * wind.density() * 10. / 500.; // du/dt = k (8 - u)²
assert!((speed / (8. - 8. / (1. + 8. * k * 60.)) - 1.).abs() < 0.002, "{speed} m/s");

/// Something that floats and only drifts, in place of an engine for bodies.
fn drifter(place: &mut Graph, ports: &Ports, mass: f64) -> Slot {
    let mobility = std::array::from_fn(|i| std::array::from_fn(|j| f64::from(i == j) / mass));
    let slot = place.edit(&ports.bodies).enter(vec![Body { mobility, ..Body::default() }]);
    place.add("drifter", Step::within(1. / 240.), |w| {
        let (bodies, pushes) = (w.writes(&ports.bodies), w.takes(&ports.pushes));
        move |io: &Io, over: Span| {
            let mut push = Push::default();
            io.take(&pushes).take(slot, over, |_, more| push = push.plus(more));
            let mut bodies = io.write(&bodies);
            let Some((_, now)) = bodies.step(slot, over) else { return Next::Sleep };
            let body = &mut now[0];
            body.twist = std::array::from_fn(|i| body.twist[i] + dot(&body.mobility[i], &push.six));
            body.at = body.at.translated(std::array::from_fn(|k| body.twist[k] * over.dt()));
            Next::Again
        }
    });
    slot
}
```

In a world of the crate `oxel-ground` the same function takes the world's own graph:

```ignore
let ports = world.ports();
sail(world.graph_mut(), &ports, Domain::PICKUP, [0., 1.5, 0.], 10.);
```

## What to keep to

- **Step.** Say up to which one your law holds with [`Step::within`](crate::Step::within), as you measured it, and an answer in [`settle`](crate::settle) form makes it long. The graph has a tick, which a game chooses and may change while it runs, and all steps are that times a power of two. So take the time from `over.dt()`, and never count ticks: a timer counts seconds. Whoever needs a shorter step for a moment returns [`Next::Within`](crate::Next::Within). A change of the tick ends the step that a system is in, and the next one may be shorter than usual. Longer steps go first. At the same step the lower rank goes first, then the name.
- **Ground and water** belong to the crate `oxel-ground`: `Domain::ground` is their port, and its documentation has a stone that weighs on the sand. What you read there and what you hand back is the contract in [`ground`](crate::ground), and a flat floor of yours that keeps it is enough for a test. What touches them has the step of a tick and the rank `Domain::MEET`, after the pickup and before the water moves. It takes shorter steps inside itself.
- **Rest.** Return `Next::Sleep` when nothing moves. It costs nothing until something changes that you read, or something arrives that you take. If you read a port that changes all the time, say with [`Wires::senses`](crate::Wires::senses) what you look at and how large a change must be.
- **Thousands of tiles, trees or ropes** are one system and not thousands. Give it an [`Agenda`](crate::Agenda): each part then has a step of its own or sleeps. Call [`Agenda::follow`](crate::Agenda::follow) with [`Io::ladder`](crate::Io::ladder) first in each step, so that it knows the tick. A part does its step when the time for it is over, so a neighbour, something that arrives, or an alarm can end it early. [`Agenda::border`](crate::Agenda::border) says which time is still open between two parts, so that what crosses is booked once on both sides at any pair of steps. A part that is due costs some 15 ns on top of its physics, and a sleeper nothing. `tests/agenda.rs` is a whole example.
- **Two sides.** Hand over amounts (N s, J, kg) and never rates, through an [`Inbox`](crate::Inbox). What one gives, another one takes. If your force has a second side that somebody simulates, give it there. What runs into something goes before the owner of that and gives with [`Giving::blow`](crate::Giving::blow), in a world of `oxel-ground` at the rank `Domain::TOUCH`. Then nothing is ever inside another thing for a step.
- **Your own bodies.** [`Look::enter`](crate::Look::enter) gives you a slot. Write the body under it with [`Look::step`](crate::Look::step) and take its pushes. `mobility` has to hold what is joined to it, or others push too hard. When it goes, call `leave` on both ports.
- **What it is shaped like** decides what the ground, the water and the air do to a body, and never which craft it is. Put its [`Skin`](crate::skin::Skin) under its slot in [`Ports::skins`](crate::Ports::skins), with a place of its own for each part that turns. A new medium reads the same port and calls [`meet`](crate::skin::meet).
- **Your own ports.** What another system of yours needs goes in a port of yours. It is saved with the place and drawn by [`Graph::dot`](crate::Graph::dot). What only you need can stay in the closure as long as a save may lose it.
- **Its numbers** are parameters, so that a player can turn them in a menu while the game runs. Declare them with [`params!`](crate::params!), which takes a line for each, hold them in a [`Tuned`](crate::params::Tuned) and read them like any field. `tests/numbers.rs` counts the numbers that still stand bare in the sources and lets none come in.
- **The camera** decides nothing. Neither do threads: the order above is fixed, and the same input gives the same bits.
