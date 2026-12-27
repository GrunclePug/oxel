use super::*;
use What::{Comes, Down, Goes, Moves, Up};

pub(super) const SETTINGS: Settings = Settings {
    dead: 0.12,
    full: 0.95,
    slack: 0.04,
    steers: 1.5,
    pulls: 1.2,
    looks: 1.8,
    press: 0.5,
    takes: 0.1,
    hands: 0.1,
};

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
fn a_stick_at_rest_is_quiet_and_its_way_begins_at_nothing() {
    let like = SETTINGS;
    let one = |x| shape(x, like.dead, like.full, like.steers);
    assert_eq!([one(0.), one(like.dead), one(-like.dead)], [0., 0., 0.]);
    assert!(one(like.dead + 0.01) < 0.01);
    assert_eq!([one(0.96), one(-1.)], [1., -1.]);
    let mut last = 0.;
    for i in 0..=100 {
        let now = one(f64::from(i) / 100.);
        assert!(now >= last && one(-f64::from(i) / 100.) == -now);
        last = now;
    }
    // Aslant it is as far as straight ahead, and it keeps its way.
    let [x, y] = round([0.6, 0.6], like.dead, like.full, like.steers);
    assert!(x == y && (libm::hypot(x, y) - one(libm::hypot(0.6, 0.6))).abs() < 1e-9);
}

#[test]
fn focus_loss_requires_both_sticks_and_the_triggers_to_return_to_rest() {
    let mut pads = Pads::default();
    let motion = |to| {
        [
            Moves(Axis::LeftX, to),
            Moves(Axis::RightY, to),
            Moves(Axis::RightTrigger, to),
        ]
    };
    let sample = |pads: &mut Pads<Button>| {
        let drive = pads.grip(Throttle::Triggers, [0.; 2], [0.; 2], &SETTINGS, 1. / 60.);
        (drive, pads.look(&SETTINGS))
    };
    feed(&mut pads, &[Comes, Down(Button::South)]);
    feed(&mut pads, &motion(1.));
    pads.overlook(&SETTINGS);
    feed(&mut pads, &motion(0.9));
    assert_eq!(sample(&mut pads), ([0.; 2], [0.; 2]));
    assert_eq!(pads.held().count(), 0);
    assert!(!pads.flicked());
    feed(&mut pads, &motion(0.));
    feed(&mut pads, &motion(1.));
    assert_eq!(sample(&mut pads), ([1., -1.], [0., 1.]));
}

#[test]
fn a_disconnected_pad_leaves_no_buttons_or_flicks_in_the_queue() {
    let mut pads = Pads::default();
    feed(
        &mut pads,
        &[Comes, Down(Button::South), Moves(Axis::LeftX, 1.)],
    );
    assert!(pads.flicked());
    feed(&mut pads, &[Down(Button::North), Goes]);
    assert!(pads.take_loss());
    assert!(!pads.take_loss());
    assert_eq!(pads.held().count(), 0);
    assert!(!pads.here() && !pads.flicked());
    feed(&mut pads, &[Comes, Down(Button::South), Up(Button::South)]);
    assert!(pads.here() && pads.held().next().is_none());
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

#[test]
fn muted_motion_cannot_take_the_buttons_from_another_pad() {
    let mut pads = Pads::default();
    feed(&mut pads, &[Comes, Moves(Axis::RightTrigger, 1.)]);
    pads.overlook(&SETTINGS);
    pads.queue(Event {
        pad: 1,
        what: Down(Button::South),
    });
    feed(&mut pads, &[Moves(Axis::RightTrigger, 0.95)]);
    assert_eq!(pads.held().next(), Some(Button::South));
}

#[test]
fn a_late_disconnect_also_retires_unread_presses() {
    let mut pads = Pads::default();
    pads.queue(Event {
        pad: 0,
        what: Down(Button::North),
    });
    pads.missed(Event { pad: 0, what: Goes }, &SETTINGS);
    feed(&mut pads, &[]);
    assert!(!pads.here());
    assert_eq!(pads.held().count(), 0);
}

#[test]
fn returning_from_the_keyboard_does_not_cancel_its_taps() {
    let mut pads = Pads::default();
    feed(&mut pads, &[Comes, Down(Button::South), Up(Button::South)]);
    pads.follows();
    feed(&mut pads, &[Goes]);
    assert!(!pads.take_loss());
}

#[test]
fn zero_handover_snaps_even_on_the_first_frame() {
    let mut pads = Pads::default();
    feed(&mut pads, &[Comes, Moves(Axis::RightTrigger, 1.)]);
    let settings = Settings {
        hands: 0.,
        ..SETTINGS
    };
    assert_eq!(
        pads.grip(Throttle::Triggers, [0.; 2], [0.; 2], &settings, 0.),
        [1., 0.]
    );
    assert_eq!(shape(0.5, 0.5, 0.5, 1.), 0.);
}

#[test]
fn a_light_trigger_pull_owns_its_tap_until_disconnect_or_disable() {
    for unplug in [true, false] {
        let mut pads = Pads::default();
        feed(&mut pads, &[Comes, Moves(Axis::RightTrigger, 0.08)]);
        assert!(pads.flicked() && pads.leads());
        if unplug {
            feed(&mut pads, &[Goes]);
        } else {
            pads.overlook(&SETTINGS);
        }
        assert!(pads.take_loss());
        assert!(!pads.flicked());
    }
}

#[test]
fn camera_input_does_not_take_the_drivers_place() {
    let mut pads = Pads::default();
    let sample = |pads: &mut Pads<Button>, keys| {
        pads.grip(Throttle::Triggers, keys, keys, &SETTINGS, 0.02);
        pads.clear_flicks();
    };
    feed(&mut pads, &[Comes, Moves(Axis::RightTrigger, 0.7)]);
    sample(&mut pads, [0.; 2]);
    pads.follows();
    assert!(!pads.leads() && pads.drives());
    sample(&mut pads, [1., 0.]);
    feed(&mut pads, &[Moves(Axis::RightX, 0.8)]);
    sample(&mut pads, [1., 0.]);
    assert!(pads.leads() && !pads.drives());

    feed(&mut pads, &[Down(Button::South)]);
    pads.drive_button(true);
    pads.queue(Event {
        pad: 1,
        what: Down(Button::North),
    });
    feed(&mut pads, &[]);
    assert!(pads.drives());
    feed(&mut pads, &[Goes]);
    assert!(!pads.drives());
    assert_eq!(pads.binding(Button::North), Some(Button::North));
}
