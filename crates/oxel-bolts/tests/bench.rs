//! The benches in a world, with an engine for the loose bodies: they rest for
//! nothing, what comes off lies about, and it goes on again.
use glam::DVec3 as V;
use oxel_bodies::Bodies;
use oxel_bolts::{Exhibit, Hands, Piece, Works, scene::Thing};
use oxel_ground::{Column, Domain, Location, systems::TICK};

/// A game steps its world on a thread of its own.
const _: () = {
    const fn moves<T: Send>() {}
    moves::<Works>();
};

struct Shop {
    world: Domain,
    works: Works,
    nuts: usize,
    last: Vec<Piece>,
}
impl Shop {
    fn new(kind: Exhibit) -> Self {
        let mut world = Domain::new_box(|_: [f64; 2]| Column::default(), [[-3.; 2], [3.; 2]]);
        let bodies = Bodies::join(&mut world);
        let works = Works::new(&mut world, &bodies, kind, Location::ZERO, 0.3);
        let nuts = kind.bolts();
        Self {
            world,
            works,
            nuts,
            last: vec![],
        }
    }
    /// What counts for one tick is done at once, the rest for this long.
    fn go(&mut self, hands: Hands, seconds: f64) {
        self.works.hands(&mut self.world, hands);
        if hands.put {
            // It may come from far away.
            self.last.clear();
        }
        let on = Hands {
            next: 0,
            tool: 0,
            put: false,
            ..hands
        };
        for _ in 0..(seconds / TICK) as usize {
            self.world.step_empty(TICK, Location::ZERO);
            // A nut is always drawn once, on its bolt or wherever it fell.
            let now = self.works.pieces(&self.world);
            let nuts = now.iter().filter(|p| is_nut(p.shape));
            assert_eq!(nuts.count(), self.nuts);
            // What has the same shape at the same place of the list is the same
            // thing. From one bolt to the next are 73 mm, and nothing goes that
            // far to the side in a tick. What falls from the top lands with 4 m/s.
            for (a, b) in self.last.iter().zip(&now) {
                let went = V::from_array(b.at.relative_to(a.at));
                let went = went.with_y(0.8 * went.y).length();
                let same = a.shape == b.shape && (is_nut(a.shape) || a.shape % EACH < 5);
                assert!(!same || went < 0.065, "shape {} went {went} m", a.shape);
            }
            self.last = now;
            self.works.hands(&mut self.world, on);
        }
    }
    fn steps(&self) -> usize {
        self.works.bench(&self.world).on.all.all.work.steps
    }
    fn pull(&self, i: usize) -> f64 {
        self.works.bench(&self.world).on.all.tension(i)
    }
    /// Heights of the middles of all that is drawn, by shape.
    fn high(&self, shape: usize) -> Vec<f64> {
        let pieces = self.works.pieces(&self.world);
        let own = pieces.iter().filter(|p| p.shape == shape);
        own.map(|p| p.at.relative_to(Location::ZERO)[1]).collect()
    }
}
/// Shapes of one bench.
const EACH: usize = 15;
fn is_nut(shape: usize) -> bool {
    (5..9).contains(&(shape % EACH))
}
const IDLE: Hands = Hands {
    there: true,
    turn: 0.,
    hard: false,
    lean: [0.; 2],
    pull: false,
    next: 0,
    tool: 0,
    put: false,
};

#[test]
fn what_comes_off_goes_on_again() {
    for kind in [Exhibit::Wheel, Exhibit::Flange] {
        let mut shop = Shop::new(kind);
        let new = shop.steps();
        let nobody = Hands {
            there: false,
            ..IDLE
        };
        shop.go(nobody, 1.);
        assert_eq!(shop.steps(), new, "it is put down and wakes nobody");
        shop.go(IDLE, 2.);
        let (before, body) = (shop.steps(), shop.works.body(&shop.world).unwrap());
        shop.go(IDLE, 1.);
        assert_eq!(shop.steps(), before, "it rests, and that costs nothing");

        // The driver, which is two tools further than the spanner in the hand.
        shop.go(
            Hands {
                tool: 2,
                turn: 1.,
                ..IDLE
            },
            3.,
        );
        assert!(shop.pull(0) > 20e3, "{}", shop.pull(0));
        shop.go(IDLE, 4.);
        let before = shop.steps();
        shop.go(IDLE, 1.);
        assert_eq!(shop.steps(), before, "it rests when it is tight");

        for _ in 0..kind.bolts() {
            shop.go(
                Hands {
                    next: 1,
                    turn: -1.,
                    ..IDLE
                },
                4.,
            );
        }
        let plate = Thing::Plate.shape(kind);
        let on = shop.high(plate)[0];
        let left: Vec<_> = {
            let bench = shop.works.bench(&shop.world);
            let nuts = bench.on.all.nuts.iter().filter(|n| !n.gone);
            nuts.map(|n| n.turned).collect()
        };
        assert!(left.is_empty(), "{kind:?}: {left:?}");
        shop.go(Hands { pull: true, ..IDLE }, 1.);
        shop.go(IDLE, 3.);
        assert!(shop.works.bench(&shop.world).on.all.is_bare());
        let off = shop.high(plate)[0];
        match kind {
            // It stands or lies on the ground, on the foot of the stand, ...
            Exhibit::Wheel => assert!(off < 0.42 && off > 0.05, "{off}"),
            // ... and a flange lies on the other one again.
            Exhibit::Flange => {
                assert!((off - on).abs() < 5e-3, "{on} {off}");
                // The nuts that lay on it went up and down with it.
                let nuts = shop.high(Thing::Nut(0).shape(kind));
                assert!(!nuts.is_empty());
                assert!(nuts.iter().all(|n| *n > off || *n < off - 0.1), "{nuts:?}");
            }
        }
        // Neither the blows nor the pull have moved the stand.
        let now = shop.works.body(&shop.world).unwrap();
        let turned: f64 = (0..4).map(|k| now.turn[k] * body.turn[k]).sum();
        assert!(1. - turned.abs() < 1e-5, "{turned}");

        shop.go(Hands { put: true, ..IDLE }, 0.5);
        assert!(!shop.works.bench(&shop.world).on.all.is_bare());
        assert_eq!(shop.high(plate).len(), 1);
        // Fingers start the nut, and the driver does the rest.
        shop.go(
            Hands {
                put: true,
                turn: 1.,
                ..IDLE
            },
            3.,
        );
        shop.go(
            Hands {
                tool: 3,
                turn: 1.,
                ..IDLE
            },
            4.,
        );
        let pull = shop.pull(shop.works.bench(&shop.world).nut);
        assert!(pull > 20e3, "{pull}");
    }
}

#[test]
fn two_benches_end_alike() {
    let run = || {
        let mut shop = Shop::new(Exhibit::Wheel);
        shop.go(
            Hands {
                turn: 1.,
                hard: true,
                ..IDLE
            },
            3.,
        );
        shop.go(
            Hands {
                tool: 1,
                next: 2,
                turn: 1.,
                ..IDLE
            },
            1.,
        );
        let bench = shop.works.bench(&shop.world);
        bench
            .on
            .all
            .tensions()
            .into_iter()
            .map(f64::to_bits)
            .collect::<Vec<_>>()
    };
    assert_eq!(run(), run());
}

/// Nothing but the bolts holds the lower flange. With the last nut it slides
/// down the pipe onto the braces, and hands bring it up again for a new one.
#[test]
fn the_lower_flange_falls_with_the_last_nut() {
    let kind = Exhibit::Flange;
    let mut shop = Shop::new(kind);
    shop.go(IDLE, 2.);
    let sunk = |shop: &Shop| shop.works.bench(&shop.world).on.all.sunk();
    // It hangs on the nuts, and nobody has tightened them.
    assert!(sunk(&shop) < 1e-3, "{}", sunk(&shop));
    let off = Hands { turn: -1., ..IDLE };
    shop.go(Hands { tool: 2, ..off }, 4.);
    for _ in 0..6 {
        shop.go(Hands { next: 1, ..off }, 4.);
    }
    shop.go(IDLE, 1.);
    assert!(
        sunk(&shop) < 0.03,
        "one nut still holds it: {}",
        sunk(&shop)
    );
    shop.go(Hands { next: 1, ..off }, 0.);
    // The driver does not go down with it, through the flange above.
    let (driver, plate) = (Thing::Tool(3), Thing::Plate);
    for tick in 0..300 {
        shop.go(if tick < 240 { off } else { IDLE }, TICK);
        let [driver, plate] = [driver, plate].map(|t| shop.high(t.shape(kind))[0]);
        assert!(driver > plate, "tick {tick}: {driver} m below {plate} m");
    }
    let (_, stop) = Exhibit::lap().stop;
    let falls = -stop - Exhibit::lap().lip - Exhibit::flange().ring.thick;
    assert!(
        (sunk(&shop) - falls).abs() < 5e-3,
        "{} {falls}",
        sunk(&shop)
    );
    let ring = shop.high(Thing::Ring.shape(kind))[0];
    // No nut lies on the flange where its bolt has to come up again.
    let nuts = [0, 1, 2].map(|k| shop.high(Thing::Nut(k).shape(kind)));
    assert!(nuts.iter().flatten().all(|n| *n < 0.6), "{nuts:?}");
    let bolts = shop.high(Thing::Bolt.shape(kind));
    assert!(ring < 0.45 && bolts.iter().all(|b| *b < 0.5), "{ring}");
    let before = shop.steps();
    shop.go(IDLE, 1.);
    assert_eq!(
        shop.steps(),
        before,
        "it lies there, and that costs nothing"
    );

    shop.go(Hands { put: true, ..IDLE }, 1.5);
    let fingers = Hands { turn: 1., ..IDLE };
    shop.go(fingers, 3.);
    assert!(sunk(&shop) < 2e-3, "a hand holds it: {}", sunk(&shop));
    shop.go(IDLE, 2.);
    assert!(sunk(&shop) < 0.03, "and then the nut: {}", sunk(&shop));
}

/// The tool is a body all the way. It comes from outside, goes round the pipe,
/// and never lies in anything that stands there.
#[test]
fn a_tool_comes_from_outside() {
    let kind = Exhibit::Flange;
    let pipe = Exhibit::lap().pipe;
    for tool in 0..3 {
        let mut shop = Shop::new(kind);
        shop.go(IDLE, 1.);
        shop.go(Hands { tool, ..IDLE }, 0.);
        let thing = Thing::Tool(tool as u8 + 1).shape(kind);
        for next in [1, 3, 4] {
            shop.go(Hands { next, ..IDLE }, 0.);
            for _ in 0..150 {
                shop.go(Hands { turn: 1., ..IDLE }, TICK);
                let pieces = shop.works.pieces(&shop.world);
                let own = pieces.iter().find(|p| p.shape == thing).unwrap();
                let at = own.at.relative_to(Location::ZERO);
                let far = at[0].hypot(at[2]);
                assert!(
                    at[1] < 0.8 || far > pipe,
                    "tool {tool} is {far} m from the axis"
                );
            }
            let bench = shop.works.bench(&shop.world);
            assert!(
                bench.on.all.nuts[bench.nut].turned < -0.05,
                "tool {tool} turns it"
            );
        }
    }
}
