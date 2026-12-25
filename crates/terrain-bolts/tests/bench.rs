//! The benches in a world, with an engine for the loose bodies: they rest for
//! nothing, what comes off lies about, and it goes on again.
use glam::DVec3 as V;
use terrain::{Column, Domain, Location, systems::TICK};
use terrain_bodies::Bodies;
use terrain_bolts::{Exhibit, Hands, Piece, Works};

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
            let nuts = now.iter().filter(|p| (5..9).contains(&(p.shape % 13)));
            assert_eq!(nuts.count(), self.nuts);
            // What has the same shape at the same place of the list is the same
            // thing. From one bolt to the next are 67 mm, and nothing falls far
            // enough to come that far in a tick. Only a tool may.
            for (a, b) in self.last.iter().zip(&now) {
                let went = V::from_array(b.at.relative_to(a.at)).length();
                let same = a.shape == b.shape && a.shape % 13 < 9;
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
const IDLE: Hands = Hands {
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
        shop.go(IDLE, 3.);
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
        let plate = if kind == Exhibit::Wheel { 1 } else { 14 };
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
                let nuts = shop.high(18);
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
            3.,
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
