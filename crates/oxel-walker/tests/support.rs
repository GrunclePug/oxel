//! A free palm can help with a high step. Check the two sides of that
//! contact between take-off and the first boot reaching the top.
use oxel_ground::{Contact, Ground, Location};
use oxel_systems::ground::Surface;
use oxel_walker::{Deck, Intent, Person, Touch};

#[derive(Default)]
struct Floor([f64; 3]);
impl Ground for Floor {
    fn sample(&self, _: f64, _: f64) -> Surface {
        Surface::default()
    }
    fn apply(&mut self, c: Contact) {
        for (a, b) in self.0.iter_mut().zip(c.impulse) {
            *a += b;
        }
    }
}

fn climb(hz: i32, height: f64, hands_full: bool, grip: f64) -> (f64, Person) {
    let mut ground = Floor::default();
    let mut who = Person::new(Location::new(0., 0., -1.8), 0.);
    who.decks.push(Deck {
        boxes: vec![[[-1., 0., 0.], [1., height, 2.2]]],
        grip,
        ..Deck::default()
    });
    if hands_full {
        who.hands = [0.2, -0.2].map(|x| Some(Touch::new([x, 0.18, 0.44], [-x.signum(), 0., 0.])));
    }
    let mut hand = 0.;
    let mut took = [0.; 3];
    for i in 0..4 * hz {
        let at = who.at().relative_to(Location::ZERO);
        let dt = 1. / f64::from(hz);
        let jumps = i == 7 * hz / 4;
        who.intent = Intent {
            go: if at[2] < 0.65 { [0., 1.] } else { [0.; 2] },
            jump: jumps,
            ..Intent::default()
        };
        let up = |p: &Person| {
            p.soles()
                .into_iter()
                .any(|f| f.down && f.at.local[1] > height - 0.01)
        };
        let before = up(&who);
        who.meet(&mut ground, Location::ZERO, dt);
        let [give, _] = who.decks[0].take();
        if !before && !up(&who) {
            hand -= give[1];
        }
        for (sum, push) in took.iter_mut().zip(give) {
            *sum += push;
        }
    }
    for (k, boot) in who.books().feet.into_iter().enumerate() {
        let error = boot + took[k] + ground.0[k];
        assert!(
            error.abs() < 1e-6,
            "{hz} Hz: {error} N s missing on axis {k}"
        );
    }
    (hand, who)
}

#[test]
fn a_hand_and_the_ledge_get_opposite_impulses() {
    for hz in [30, 60, 144] {
        let (hand, who) = climb(hz, 0.95, false, 0.8);
        assert!(hand > 1. && hand < 100., "{hz} Hz: hand gave {hand} N s");
        let [_, y, z] = who.at().relative_to(Location::ZERO);
        assert!((y - 0.95).abs() < 0.08 && z > 0.1, "{hz} Hz: y {y} z {z}");
        assert_eq!(who.books().falls, 0);
    }
}

#[test]
fn hands_need_a_free_palm_and_a_lip_in_reach() {
    for (height, full, grip) in [(0.95, true, 0.8), (0.95, false, 0.1), (1.9, false, 0.8)] {
        let (hand, who) = climb(60, height, full, grip);
        assert_eq!(hand, 0.);
        assert!(who.at().relative_to(Location::ZERO)[2] < 0.);
    }
}
