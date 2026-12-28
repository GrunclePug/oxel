//! The smallest system of bodies: they fall freely and take pushes. Real ones
//! have an engine in the place of `step`. Enough to show how things that do
//! not know each other push, meet and part.
use oxel_systems::*;

#[derive(Clone)]
pub struct Yard {
    pub bodies: Port<Store<Body>>,
    pub look: Port<Look<Body>>,
    pub pushes: Port<Inbox<Push>>,
}
/// A place with nothing in it. All places are built by one function, so that
/// any two can meet, and a save fits any of them.
pub fn place(start: Time, step: Step) -> (Graph, Yard) {
    let mut graph = Graph::new(start);
    let ports = Yard {
        bodies: graph.port("bodies", "", Store::default()),
        look: graph.port("bodies seen", "", Look::default()),
        pushes: graph.port("pushes", "N s, N m s", Inbox::default()),
    };
    graph.add("bodies", step, |w| {
        w.rank(1); // Whoever pushes at the same rate goes first.
        let (bodies, look, pushes) = (
            w.writes(&ports.bodies),
            w.writes(&ports.look),
            w.takes(&ports.pushes),
        );
        move |io: &Io, over: Span| {
            let (mut bodies, mut look, mut pushes) =
                (io.write(&bodies), io.write(&look), io.take(&pushes));
            let all: Vec<Slot> = bodies.iter().map(|b| b.0).collect();
            for slot in all {
                let b = bodies.get_mut(slot).expect("the slot comes from the store");
                pushes.take(slot, over, |_, push| {
                    for (v, row) in b.twist.iter_mut().zip(&b.mobility) {
                        *v += dot(row, &push.six);
                    }
                });
                (0..6).for_each(|i| b.twist[i] += b.free[i]);
                b.at = b.at.translated([0, 1, 2].map(|i| b.twist[i] * over.dt()));
                look.step(slot, over).expect("every body is seen").1[0] = *b;
            }
            Next::Again
        }
    });
    (graph, ports)
}
/// A ball that others can push. `gravity` in m/s², for a step of the bodies.
pub fn ball(at: Location, speed: Vec3, mass: f64) -> Body {
    let inertia = 0.1 * mass;
    let diagonal = |i| 1. / if i < 3 { mass } else { inertia };
    let mobility =
        std::array::from_fn(|i| std::array::from_fn(|k| if i == k { diagonal(i) } else { 0. }));
    Body {
        at,
        twist: [speed[0], speed[1], speed[2], 0., 0., 0.],
        mobility,
        ..Body::default()
    }
}
impl Yard {
    pub fn add(&self, graph: &mut Graph, body: Body) -> Slot {
        let slot = graph.edit(&self.bodies).add(body);
        graph.edit(&self.look).set(slot, vec![body]);
        slot
    }
}
/// A body goes from one place to another, with every push that is still on
/// its way to it. Tiles do the same, see `lake.rs`.
pub fn hand_over(
    from: (&mut Graph, &Yard),
    to: (&mut Graph, &Yard),
    slot: Slot,
    turn: &Turn,
) -> Slot {
    assert!(
        from.0.now() == to.0.now() && from.0.now() == from.0.beat(),
        "places meet when all their steps have ended"
    );
    let body = from
        .0
        .edit(&from.1.bodies)
        .remove(slot)
        .expect("it is not here");
    from.0.edit(&from.1.look).leave(slot);
    let new = to.1.add(to.0, body.turned(turn));
    from.0.edit(&from.1.pushes).turn(slot, turn);
    for (place, push, over) in from.0.edit(&from.1.pushes).leave(slot) {
        to.0.edit(&to.1.pushes).give(new, place, push, over);
    }
    new
}
