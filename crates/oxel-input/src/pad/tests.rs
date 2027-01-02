use super::*;
use What::{Comes, Moves};

pub(super) const SETTINGS: Settings = Settings::STANDARD;

fn feed(pads: &mut Pads<Button>, events: &[What]) {
    for &what in events {
        pads.queue(Event { pad: 0, what });
    }
    while pads
        .next_press(Throttle::Triggers, &SETTINGS, true, Some)
        .is_some()
    {}
}

#[test]
fn the_same_change_of_hands_at_15_to_240_ticks_per_second() {
    for rate in [15, 30, 60, 120, 240] {
        let dt = 1. / f64::from(rate);
        let mut pads = Pads::default();
        let keys = [1., 0.];
        let sample =
            |pads: &mut Pads<Button>| pads.grip(Throttle::Triggers, keys, keys, &SETTINGS, dt);
        assert_eq!(sample(&mut pads), keys);
        feed(&mut pads, &[Comes, Moves(Axis::LeftTrigger, 1.)]);
        // Compare at 0.2 s, before the small residual is rounded away.
        let mut value = 0.;
        for _ in 0..rate / 5 {
            value = sample(&mut pads)[0];
        }
        let expected = -1. + 2. * libm::exp(-0.2 / SETTINGS.hands);
        assert!((value - expected).abs() < 1e-12, "{rate} Hz: {value}");
    }
}
