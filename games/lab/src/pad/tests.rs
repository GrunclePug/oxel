use super::*;
use oxel_ground::systems::params::Value;
use std::{
    sync::mpsc::{SyncSender, sync_channel},
    time::{Duration, SystemTime},
};

use crate::{
    craft::{FLEET, exhibit},
    field::Field,
    game::Game,
    hud::Hud,
    options::Options,
};
use Button::{DPadLeft, DPadRight, DPadUp, LeftThumb, North, RightThumb, Select, South, Start};
use What::{Comes, Down, Goes, Moves, Up};
use clap::Parser;
use egui::{Context, Modifiers, RawInput, Rect, Shape, pos2, vec2};
use oxel_ground::{Controls, systems::clock::Simulation};

const SIZE: [u32; 2] = [1440, 900];
const FRAME: f64 = 1. / 60.;

/// The whole way from the events of a pad to what a tick of the world sees.
struct Rig {
    ctx: Context,
    hud: Hud,
    game: Game,
    field: Field,
    focused: bool,
}
impl Rig {
    fn new(said: &[&str]) -> Self {
        let ctx = Context::default();
        let opts = Options::parse_from(["test"].iter().chain(said));
        let site = opts.site().unwrap();
        let mut field = Field::new(opts.map, site, opts.seed, opts.craft);
        let mut rig = Self {
            hud: Hud::new(&ctx),
            game: Game::new(&opts, site, &mut field),
            ctx,
            field,
            focused: true,
        };
        rig.frame(FRAME, &[]);
        rig
    }
    fn truck() -> Self {
        Self::new(&["--map", "grounds"])
    }
    fn desk(&mut self) -> &mut Desk {
        &mut self.game.desk
    }
    fn draw(&mut self, seconds: f64, keys: &[(Key, bool)], pad: &[(usize, What)]) -> Vec<String> {
        for &(pad, what) in pad {
            self.desk().pads.queue(Event { pad, what });
        }
        let key = |&(key, pressed): &(Key, bool)| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(
                pos2(0., 0.),
                vec2(SIZE[0] as f32, SIZE[1] as f32),
            )),
            events: keys.iter().map(key).collect(),
            focused: self.focused,
            ..Default::default()
        };
        let out = self
            .ctx
            .run_ui(raw, |ui| self.hud.draw(ui, &mut self.game, Some(seconds)));
        let texts = out.shapes.iter().filter_map(|s| match &s.shape {
            Shape::Text(line) => Some(line.galley.text().to_owned()),
            _ => None,
        });
        let texts = texts.collect();
        out.drop_without_applying_deltas();
        let asked = self.game.commands(SIZE, |_| 0.);
        self.field.command(asked);
        texts
    }
    /// A frame in which this happened to the first pad.
    fn frame(&mut self, seconds: f64, pad: &[What]) {
        let pad: Vec<_> = pad.iter().map(|what| (0, *what)).collect();
        self.draw(seconds, &[], &pad);
    }
    fn keys(&mut self, keys: &[(Key, bool)]) {
        self.draw(FRAME, keys, &[]);
    }
    /// What a tick sees.
    fn tick(&mut self) -> Controls {
        self.field.step(FRAME);
        self.field.report.applied.expect("somebody steers").controls
    }
    /// Lets the player see who they are now.
    fn show(&mut self) {
        self.game.watch(&mut self.field, FRAME);
    }
    fn now(&self) -> [f64; 2] {
        [
            self.game.desk.control.throttle,
            self.game.desk.control.steer,
        ]
    }
}
const GAS: Axis = Axis::RightTrigger;
const BACK: Axis = Axis::LeftTrigger;

#[test]
fn the_driver_can_override_both_device_defaults() {
    use oxel_vehicle::DrivingHelp::{Full, Off, Some};
    let mut rig = Rig::truck();
    rig.keys(&[(Key::W, true)]);
    assert_eq!(rig.tick().help, Full);
    rig.keys(&[(Key::W, false)]);
    rig.frame(FRAME, &[Comes, Moves(GAS, 0.7)]);
    assert_eq!(rig.tick().help, Some);
    rig.keys(&[(Key::V, true), (Key::V, false)]);
    assert_eq!(rig.tick().help, Some);
    rig.frame(FRAME, &[Down(Button::East), Down(South)]);
    let brake = rig.tick();
    assert!(brake.handbrake && !brake.brake);
    rig.frame(FRAME, &[Up(South), Up(Button::East)]);
    rig.desk().set("driving help", Value::Choice("off".into()));
    rig.frame(FRAME, &[]);
    assert_eq!(rig.tick().help, Off);
    rig.keys(&[(Key::B, true)]);
    let keys = rig.tick();
    assert_eq!(keys.help, Off);
    assert!(keys.handbrake);
    rig.keys(&[(Key::B, false)]);
    assert!(!rig.tick().handbrake);
    assert_eq!(Rig::truck().tick().help, Full);
}

#[test]
fn the_camera_does_not_change_brake_assistance() {
    use oxel_vehicle::DrivingHelp::{Full, Some};
    let mut rig = Rig::truck();
    rig.frame(FRAME, &[Comes, Down(South)]);
    assert_eq!(rig.tick().help, Some);
    rig.keys(&[(Key::V, true), (Key::V, false)]);
    assert_eq!(rig.tick().help, Some);
    rig.frame(FRAME, &[Up(South)]);
    rig.keys(&[(Key::Space, true)]);
    rig.frame(FRAME, &[Moves(Axis::RightX, 0.5)]);
    assert_eq!(rig.tick().help, Full);
}

#[test]
fn a_scripted_handbrake_keeps_the_pedals_and_steering() {
    let mut rig = Rig::truck();
    let desk = rig.desk();
    desk.control.throttle = 0.5;
    desk.control.steer = 0.55;
    desk.hold([Key::B]);
    let c = desk.take_taps().unwrap().controls;
    assert!(c.handbrake && !c.brake);
    assert_eq!([c.throttle, c.steer], [0.5, 0.55]);
}

#[test]
fn triggers_and_stick_drive_as_far_as_they_are_moved() {
    let mut rig = Rig::truck();
    rig.frame(FRAME, &[Comes, Moves(GAS, 0.5), Moves(Axis::LeftX, 0.6)]);
    // The first tick has the tap in it.
    rig.tick();
    let half = rig.tick();
    assert!((0.3..0.6).contains(&half.throttle), "{half:?}");
    // To the right is below zero, as with D.
    assert!((-0.6..-0.2).contains(&half.steer), "{half:?}");
    rig.frame(FRAME, &[Moves(GAS, 1.), Moves(Axis::LeftX, -1.)]);
    assert_eq!(rig.now(), [1., 1.]);
    rig.frame(FRAME, &[Moves(GAS, 0.), Moves(BACK, 1.), Down(South)]);
    let back = (rig.tick(), rig.tick()).1;
    assert_eq!((back.throttle, back.brake), (-1., true));
    rig.frame(FRAME, &[Moves(BACK, 0.), Moves(Axis::LeftX, 0.), Up(South)]);
    let none = (rig.tick(), rig.tick()).1;
    assert_eq!((none.throttle, none.steer, none.brake), (0., 0., false));
}
#[test]
fn what_happens_between_two_ticks_reaches_the_next_one() {
    let mut rig = Rig::truck();
    // All of it within one frame, and then two more frames before the tick.
    rig.frame(
        FRAME,
        &[
            Comes,
            Moves(GAS, 0.3),
            Moves(GAS, 1.),
            Moves(GAS, 0.),
            Moves(Axis::LeftX, 1.),
            Moves(Axis::LeftX, 0.),
            Down(South),
            Up(South),
        ],
    );
    rig.frame(FRAME, &[]);
    rig.frame(FRAME, &[]);
    let first = rig.tick();
    assert!(
        first.throttle > 0. && first.steer < 0. && first.brake,
        "{first:?}"
    );
    let second = rig.tick();
    assert_eq!(
        (second.throttle, second.steer, second.brake),
        (0., 0., false)
    );
}
#[test]
fn a_pause_forgets_what_the_pad_did_in_it() {
    let mut rig = Rig::truck();
    rig.frame(FRAME, &[Comes, Down(Start), Up(Start)]);
    assert!(rig.desk().paused);
    rig.frame(
        FRAME,
        &[
            Moves(GAS, 1.),
            Moves(GAS, 0.),
            Down(South),
            Up(South),
            Down(Start),
        ],
    );
    assert!(!rig.desk().paused);
    let first = rig.tick();
    assert_eq!((first.throttle, first.brake), (0., false));
}
#[test]
fn a_pad_that_is_pulled_out_lets_everything_go() {
    let mut rig = Rig::truck();
    let all = [Comes, Moves(GAS, 1.), Moves(Axis::LeftX, 1.), Down(South)];
    rig.frame(FRAME, &all);
    rig.tick();
    assert!(rig.tick().brake && rig.now() == [1., -1.]);
    rig.frame(FRAME, &[Goes]);
    let none = rig.tick();
    assert_eq!((none.throttle, none.steer, none.brake), (0., 0., false));
    assert!(!rig.desk().pads.here());
    // And it comes back.
    rig.frame(FRAME, &[Comes, Moves(GAS, 1.)]);
    assert_eq!(rig.now(), [1., 0.]);
}
#[test]
fn whoever_moves_last_steers_and_nothing_jumps() {
    let mut rig = Rig::truck();
    let quick = FRAME / 10.;
    rig.keys(&[(Key::W, true), (Key::A, true)]);
    assert_eq!(rig.now(), [1., 1.]);
    // A stick that only trembles takes nothing from the keys.
    rig.frame(quick, &[Comes, Moves(Axis::LeftX, 0.05), Moves(GAS, 0.08)]);
    assert_eq!(rig.now(), [1., 1.]);
    // One that is moved does, step by step, and only that axis.
    rig.frame(quick, &[Moves(Axis::LeftX, 0.6)]);
    let [throttle, mut steer] = rig.now();
    assert!(throttle == 1. && steer > 0.8, "{steer}");
    for _ in 0..600 {
        rig.frame(quick, &[]);
        let now = rig.now()[1];
        assert!(now <= steer && steer - now < 0.05, "{steer} to {now}");
        steer = now;
    }
    assert!((-0.6..-0.2).contains(&steer), "{steer}");
    // The key that is still down waits. Pressed again it is back.
    rig.keys(&[(Key::A, false)]);
    rig.draw(quick, &[(Key::A, true)], &[]);
    let now = rig.now()[1];
    assert!(now > steer && now < 0., "{now}");
    for _ in 0..60 {
        rig.frame(FRAME, &[]);
    }
    assert!((rig.now()[1] - 1.).abs() < 1e-6);
    // The stick has not moved since, so it stays quiet after the key too.
    rig.keys(&[(Key::A, false)]);
    rig.frame(FRAME, &[Moves(Axis::LeftX, 0.61)]);
    assert_eq!(rig.now()[1], 0.);
    rig.frame(FRAME, &[Moves(Axis::LeftX, 0.9)]);
    assert!(rig.now()[1] < -0.5);
    // A trigger that goes home gives the throttle back to the key that is down.
    rig.frame(FRAME, &[Moves(GAS, 0.), Moves(BACK, 1.)]);
    (0..60).for_each(|_| rig.frame(FRAME, &[]));
    assert!((rig.now()[0] + 1.).abs() < 1e-6);
    rig.frame(FRAME, &[Moves(BACK, 0.)]);
    (0..60).for_each(|_| rig.frame(FRAME, &[]));
    assert!((rig.now()[0] - 1.).abs() < 1e-6);
}
#[test]
fn without_the_window_the_pad_does_nothing() {
    let mut rig = Rig::truck();
    rig.frame(FRAME, &[Comes, Moves(GAS, 1.)]);
    rig.focused = false;
    let yaw = rig.desk().camera.yaw;
    let all = [Down(Start), Up(Start), Down(South), Moves(Axis::RightX, 1.)];
    rig.frame(FRAME, &all);
    let none = rig.tick();
    assert_eq!((none.throttle, none.brake), (0., false));
    assert!(!rig.desk().paused && rig.desk().camera.yaw == yaw);
    // The trigger is still down when the window is back, and has to come up first.
    rig.focused = true;
    rig.frame(FRAME, &[Moves(GAS, 0.9)]);
    assert_eq!((rig.now(), rig.tick().brake), ([0., 0.], false));
    rig.frame(FRAME, &[Moves(GAS, 0.), Moves(GAS, 1.)]);
    assert_eq!(rig.now()[0], 1.);
}
#[test]
fn the_pad_that_was_used_last_drives() {
    let mut rig = Rig::truck();
    rig.draw(FRAME, &[], &[(0, Comes), (1, Comes), (0, Moves(GAS, 1.))]);
    assert_eq!(rig.now()[0], 1.);
    // One that lies on the sofa trembles.
    rig.draw(FRAME, &[], &[(1, Moves(Axis::LeftX, 0.1))]);
    assert_eq!(rig.now(), [1., 0.]);
    rig.draw(FRAME, &[], &[(1, Moves(Axis::LeftX, -1.))]);
    assert_eq!(rig.now(), [0., 1.]);
    // The first one still has its trigger down, and that is no news.
    rig.draw(FRAME, &[], &[(0, Moves(GAS, 0.98))]);
    assert_eq!(rig.now(), [0., 1.]);
    rig.draw(FRAME, &[], &[(0, Down(South))]);
    assert!(rig.now()[0] > 0.9 && rig.now()[1] == 0.);
    // Whoever pulls out the other one changes nothing.
    rig.draw(FRAME, &[], &[(1, Goes)]);
    assert!(rig.now()[0] > 0.9 && rig.desk().control.brake);
}
#[test]
fn the_view_turns_by_the_second_and_not_by_the_frame() {
    let turned = [20., 60., 240.].map(|rate: f64| {
        let mut rig = Rig::truck();
        let before = (rig.desk().camera.yaw, rig.desk().camera.pitch);
        let half = [Comes, Moves(Axis::RightX, 0.7), Moves(Axis::RightY, 0.3)];
        rig.frame(1. / rate, &half);
        for _ in 1..(rate / 2.) as u32 {
            rig.frame(1. / rate, &[]);
        }
        let camera = &rig.desk().camera;
        [camera.yaw - before.0, camera.pitch - before.1]
    });
    // To the right and up, as with the mouse.
    assert!(turned[0][0] < -0.3 && turned[0][1] < -0.02, "{turned:?}");
    for [yaw, pitch] in turned {
        assert!((yaw - turned[0][0]).abs() < 1e-9 && (pitch - turned[0][1]).abs() < 1e-9);
    }
}
#[test]
fn keys_and_the_stick_steer_the_motorcycle_into_the_requested_bend() {
    for (keys, steer) in [(true, 1.), (false, -1.)] {
        let mut rig = Rig::new(&[
            "--map",
            "grounds",
            "--site",
            "dirt",
            "--craft",
            "motorcycle",
        ]);
        if keys {
            rig.keys(&[(Key::W, true)]);
        } else {
            rig.frame(FRAME, &[Comes, Moves(GAS, 0.55)]);
        }
        for _ in 0..60 {
            rig.tick();
        }
        rig.show();
        let heading = rig.game.here().heading();
        if keys {
            rig.keys(&[(Key::A, true)]);
        } else {
            rig.frame(FRAME, &[Moves(Axis::LeftX, 1.)]);
        }
        for _ in 0..30 {
            let c = rig.tick();
            assert_eq!(c.keys, keys);
            assert!(steer * c.steer > 0., "{c:?}");
        }
        rig.show();
        let bike = rig.game.here();
        let [x, y, z, w] = bike.turn;
        assert!(steer * (-x * y - z * w) > 0., "lean {:?}", bike.turn);
        let delta = bike.heading() - heading;
        assert!(
            steer * delta.sin() > 0.,
            "turn {} degrees",
            delta.to_degrees()
        );
    }
}

#[test]
fn the_dashboard_explains_a_flooded_pickup_and_its_restart() {
    let mut rig = Rig::new(&["--map", "lake", "--site", "slip", "--craft", "pickup"]);
    rig.field
        .world
        .relocate(oxel_ground::Location::new(-3.4, 0., 22.), 0.);
    rig.keys(&[(Key::Space, true)]);
    for _ in 0..12 {
        rig.tick();
    }
    rig.show();
    let messages = rig.draw(FRAME, &[], &[]);
    assert!(
        messages.iter().any(|s| s.contains("Intake flooded")),
        "{messages:?}"
    );
    rig.keys(&[(Key::R, true)]);
    rig.tick();
    rig.show();
    let messages = rig.draw(FRAME, &[], &[]);
    assert!(
        messages.iter().any(|s| s.contains("Draining")),
        "{messages:?}"
    );
    assert!(rig.game.here().engine.unwrap().stalled);
}

#[test]
fn buttons_do_what_their_keys_do() {
    let mut rig = Rig::truck();
    let press = |rig: &mut Rig, b| rig.frame(FRAME, &[Down(b), Up(b)]);
    rig.frame(FRAME, &[Comes]);
    let before = rig.desk().control;
    for b in [DPadUp, Button::DPadDown, DPadLeft, DPadRight] {
        press(&mut rig, b);
    }
    let now = rig.desk().control;
    assert!(now.four_wheel_drive != before.four_wheel_drive && now.low_gear != before.low_gear);
    assert!(now.diff_lock != before.diff_lock && now.tyre != before.tyre);
    press(&mut rig, LeftThumb);
    assert_eq!(rig.desk().speed(), 0.25);
    rig.desk().camera.following = false;
    press(&mut rig, RightThumb);
    assert!(rig.desk().camera.following);
    // It is set upright where it is, and the view goes back to it.
    rig.desk().camera.following = false;
    press(&mut rig, Select);
    assert!(rig.desk().camera.following);
    // Out of the pickup, and the trigger that is still down does not follow.
    rig.frame(FRAME, &[Moves(GAS, 1.)]);
    press(&mut rig, North);
    rig.tick();
    rig.show();
    assert!(rig.desk().craft.is_person());
}
#[test]
fn the_pad_zooms_both_ways_while_running() {
    let mut rig = Rig::new(&["--map", "grounds", "--craft", "person"]);
    rig.frame(
        FRAME,
        &[Comes, Moves(Axis::LeftY, 1.), Down(Button::RightTrigger)],
    );
    let range = rig.desk().camera.range;
    rig.frame(FRAME, &[Down(DPadUp)]);
    let nearer = rig.desk().camera.range;
    assert!(nearer < range);
    assert_eq!(rig.tick().throttle, 1.);
    assert!(rig.field.report.applied.unwrap().held.has(Key::ShiftLeft));
    rig.frame(FRAME, &[Up(DPadUp), Down(Button::DPadDown)]);
    assert!(rig.desk().camera.range > nearer);
    assert_eq!(rig.tick().throttle, 1.);
    assert!(rig.field.report.applied.unwrap().held.has(Key::ShiftLeft));
}
#[test]
fn on_foot_the_left_stick_walks_and_buttons_run_and_jump() {
    let mut rig = Rig::new(&["--map", "grounds", "--craft", "person"]);
    let all = [
        Comes,
        Moves(Axis::LeftY, 1.),
        Moves(GAS, 1.),
        Down(Button::RightTrigger),
        Down(South),
    ];
    rig.frame(FRAME, &all);
    rig.tick();
    let c = rig.tick();
    // The triggers have no part in it.
    assert_eq!((c.throttle, c.steer, c.brake), (1., 0., true));
    let held = rig.field.report.applied.unwrap().held;
    assert!(held.has(Key::ShiftLeft) && !held.has(Key::Q));
    rig.frame(FRAME, &[Up(Button::RightTrigger), Up(South)]);
    let held = (rig.tick(), rig.tick(), rig.field.report.applied.unwrap()).2;
    assert!(!held.held.has(Key::ShiftLeft) && !held.controls.brake);
    // Nearer, until the eyes of the person themselves see.
    rig.frame(FRAME, &[Down(DPadUp)]);
    (0..120).for_each(|_| rig.frame(FRAME, &[]));
    assert!(rig.desk().own_eyes());
}
#[test]
fn a_trigger_is_a_button_where_a_craft_wants_one() {
    let ship = Card::find("lander").unwrap();
    let mut rig = Rig::truck();
    rig.desk().craft = ship;
    rig.desk().pads.queue(Event {
        pad: 0,
        what: Moves(GAS, 0.3),
    });
    rig.desk().feel();
    assert!(!rig.desk().axes(false).brake);
    for (to, up) in [(0.7, true), (0.4, true), (0.1, false), (1., true)] {
        rig.desk().pads.queue(Event {
            pad: 0,
            what: Moves(GAS, to),
        });
        rig.desk().feel();
        assert_eq!(rig.desk().axes(false).brake, up, "at {to}");
    }
    // Let go for the player it is no button either, until it has been up.
    rig.desk().release();
    for (to, up) in [(0.3, false), (0.9, false), (0., false), (0.9, true)] {
        rig.desk().pads.queue(Event {
            pad: 0,
            what: Moves(GAS, to),
        });
        rig.desk().feel();
        assert_eq!(rig.desk().axes(false).brake, up, "then at {to}");
    }
}
#[test]
fn shoulders_row_and_the_stick_shifts_weight_until_a_trigger_steers() {
    let mut rig = Rig::truck();
    let card = Card::find("skiff").unwrap();
    rig.desk().craft = card;
    let desk = rig.desk();
    let mut drive = |events: &[What]| {
        for &what in events {
            desk.pads.queue(Event { pad: 0, what });
        }
        desk.feel();
        desk.sticks(FRAME);
        desk.helm()
    };
    let h = drive(&[Comes, Down(Button::LeftTrigger), Down(Button::RightTrigger)]);
    assert!(h.held.has(Key::J) && h.held.has(Key::K));
    let h = drive(&[
        Up(Button::LeftTrigger),
        Moves(Axis::LeftX, -1.),
        Down(Button::West),
    ]);
    assert!(!h.held.has(Key::J) && h.held.has(Key::K));
    assert!(h.lean > 0. && h.held.has(Key::I));
    let h = drive(&[Moves(Axis::LeftX, 1.), Up(Button::West), Down(Button::East)]);
    assert!(h.lean < 0. && h.held.has(Key::B) && !h.controls.handbrake);
    let h = drive(&[Moves(GAS, 1.), Up(Button::East)]);
    assert!(h.controls.steer < 0. && h.controls.throttle > 0.);
    assert!(h.lean == 0. && !h.held.has(Key::B));
    let labels = help(card, card.help);
    assert!(labels.iter().any(|(_, keys)| keys == "LB    RB"));
    assert!(
        labels
            .iter()
            .any(|(_, keys)| keys.contains("Left stick left at idle"))
    );
    assert!(labels.iter().any(|(_, keys)| keys == "D-pad left, right"));
}

#[test]
fn every_key_of_a_craft_is_on_the_pad_or_known_to_be_missing() {
    let left = [Key::Y, Key::L, Key::Backspace];
    for card in FLEET.iter().chain([&exhibit::CARD]) {
        let layout = layout(card);
        let switches = card.switches.iter().map(|s| s.key());
        for key in card
            .keys
            .iter()
            .copied()
            .chain(switches)
            .chain([Key::E, Key::C, Key::R])
        {
            let ship = card.keys.contains(&Key::Backspace);
            let there = layout.button(card, K(key)).is_some();
            assert_eq!(
                there,
                !(ship && left.contains(&key)),
                "{key:?} in {}",
                card.key
            );
        }
        let mut buttons: Vec<_> = layout.lines(card).map(|l| name(l.0)).collect();
        assert!(
            !buttons.contains(&""),
            "a button without a name in {}",
            card.key
        );
        buttons.sort_unstable();
        buttons.dedup();
        assert_eq!(
            buttons.len(),
            layout.lines(card).count(),
            "two in {}",
            card.key
        );
    }
}
#[test]
fn the_panel_of_controls_shows_the_pad_while_there_is_one() {
    let mut rig = Rig::truck();
    let tap = [(Key::F1, true), (Key::F1, false)];
    let has = |all: &[String], what: &str| all.iter().any(|t| t == what);
    let texts = rig.draw(FRAME, &tap, &[]);
    assert!(has(&texts, "Controls") && !has(&texts, "Gamepad"));
    let texts = rig.draw(FRAME, &[], &[(0, Comes)]);
    for what in [
        "Controls",
        "W S",
        "Gamepad",
        "Right trigger, left trigger",
        "B + A",
        "D-pad up, down, left",
        "Winch in, out",
        "RB    LB",
        "Start    Left stick in",
        "Right stick",
    ] {
        assert!(has(&texts, what), "{what} is not in {texts:?}");
    }
    let texts = rig.draw(FRAME, &[], &[(0, Goes)]);
    assert!(!has(&texts, "Gamepad"));
}
/// Without a thread, and with the time of each event as the system gives it.
fn reader() -> (SyncSender<(SystemTime, Event)>, Reader) {
    let (tell, events) = sync_channel(16);
    (tell, Reader(pad::Reader::of(events)))
}
#[test]
fn a_reader_that_ends_lets_go() {
    let mut rig = Rig::truck();
    let (tell, mut reader) = reader();
    let later = SystemTime::now() + Duration::from_secs(1);
    for what in [Comes, Moves(GAS, 1.)] {
        tell.send((later, Event { pad: 0, what })).unwrap();
    }
    reader.pass(rig.desk(), true);
    rig.frame(FRAME, &[]);
    assert_eq!(rig.now()[0], 1.);
    drop(tell);
    reader.pass(rig.desk(), true);
    rig.frame(FRAME, &[]);
    assert!(rig.now()[0] == 0. && !rig.desk().pads.here());
}
/// As where no pads can be read. The keys drive all the same.
#[test]
fn a_game_whose_reader_ends_at_once_goes_on() {
    let mut rig = Rig::truck();
    let (tell, mut reader) = reader();
    drop(tell);
    for focused in [true, false, true] {
        reader.pass(rig.desk(), focused);
        reader.forget();
        rig.frame(FRAME, &[]);
    }
    rig.keys(&[(Key::W, true)]);
    reader.pass(rig.desk(), true);
    rig.keys(&[]);
    assert!(rig.now() == [1., 0.] && !rig.desk().pads.here());
}
/// More than there is room for, so that it comes out long after the window is back.
#[test]
fn what_happened_behind_the_window_does_nothing_however_late_it_comes() {
    let mut rig = Rig::truck();
    let (tell, mut reader) = reader();
    let start = SystemTime::now();
    let say = |time, what| tell.send((time, Event { pad: 0, what })).unwrap();
    say(start, Comes);
    say(start, Moves(GAS, 1.));
    reader.forget();
    reader.pass(rig.desk(), true);
    rig.frame(FRAME, &[]);
    for b in [Start, North, Select] {
        say(start, Down(b));
        say(start, Up(b));
    }
    say(start, Moves(GAS, 0.8));
    reader.pass(rig.desk(), true);
    rig.frame(FRAME, &[]);
    let desk = rig.desk();
    assert!(!desk.paused && desk.enter.is_none() && desk.pads.here());
    assert_eq!(rig.now()[0], 0.);
    // What the player does now counts, once the trigger was up.
    let now = SystemTime::now() + Duration::from_secs(1);
    say(now, Moves(GAS, 0.7));
    reader.pass(rig.desk(), true);
    rig.frame(FRAME, &[]);
    assert_eq!(rig.now()[0], 0.);
    for what in [Moves(GAS, 0.), Moves(GAS, 1.), Down(South)] {
        say(now, what);
    }
    reader.pass(rig.desk(), true);
    rig.frame(FRAME, &[]);
    assert!(rig.now()[0] == 1. && rig.desk().control.brake);
    // And a button that came up meanwhile is up.
    reader.forget();
    say(start, Up(South));
    reader.pass(rig.desk(), true);
    rig.frame(FRAME, &[]);
    assert!(!rig.desk().control.brake);
}
#[test]
fn a_trigger_that_was_down_all_the_time_has_to_come_up_first() {
    let mut rig = Rig::truck();
    // Nobody has used this pad yet, as after the start.
    rig.focused = false;
    rig.frame(FRAME, &[Comes, Moves(GAS, 1.)]);
    rig.focused = true;
    for to in [0.8, 0.95] {
        rig.frame(FRAME, &[Moves(GAS, to)]);
        assert_eq!(rig.now()[0], 0., "at {to}");
    }
    // Nor when a button makes it the pad in the hand.
    rig.frame(FRAME, &[Down(South), Moves(GAS, 0.9)]);
    assert!(rig.now()[0] == 0. && rig.desk().control.brake);
    rig.frame(FRAME, &[Moves(GAS, 0.), Moves(GAS, 1.)]);
    assert_eq!(rig.now()[0], 1.);
}
#[test]
fn a_stick_that_creeps_out_of_its_rest_takes_nothing_from_a_key() {
    let mut rig = Rig::truck();
    rig.frame(FRAME, &[Comes, Moves(Axis::LeftX, 0.11)]);
    rig.keys(&[(Key::A, true)]);
    rig.frame(FRAME, &[Moves(Axis::LeftX, 0.125)]);
    assert_eq!(rig.now()[1], 1.);
    rig.frame(FRAME, &[Moves(Axis::LeftX, 0.11)]);
    rig.frame(FRAME, &[Moves(Axis::LeftX, 0.2)]);
    assert_eq!(rig.now()[1], 1.);
    rig.frame(FRAME, &[Moves(Axis::LeftX, 0.6)]);
    assert!(rig.now()[1] < 1.);
}
#[test]
fn a_second_pad_with_a_bent_stick_takes_nothing() {
    let mut rig = Rig::truck();
    let mine = [Comes, Moves(GAS, 1.), Down(South)].map(|what| (0, what));
    rig.draw(FRAME, &[], &mine);
    for to in [0.2, 0.21, 0.11, 0.125, 0.2] {
        rig.draw(FRAME, &[], &[(1, Moves(Axis::LeftX, to))]);
        assert!(rig.now() == [1., 0.] && rig.desk().control.brake, "at {to}");
    }
    rig.draw(FRAME, &[], &[(1, Moves(Axis::LeftX, 0.9))]);
    assert!(rig.now()[0] == 0. && rig.now()[1] < -0.5 && !rig.desk().control.brake);
}
#[test]
fn out_of_the_cab_the_pad_zooms_and_the_view_turns_slower() {
    // One has the D-pad free, and on the other one its switches are there.
    for (craft, buttons) in [("motorcycle", vec![DPadUp]), ("pickup", vec![Button::East])] {
        let mut rig = Rig::new(&["--map", "grounds", "--craft", craft]);
        let turned = |rig: &mut Rig| {
            let before = rig.desk().camera.yaw;
            rig.frame(FRAME, &[Moves(Axis::RightX, 1.)]);
            let way = rig.desk().camera.yaw - before;
            rig.frame(FRAME, &[Moves(Axis::RightX, 0.)]);
            way
        };
        rig.frame(FRAME, &[Comes, Down(RightThumb), Up(RightThumb)]);
        assert!(rig.desk().looks_out().is_some(), "{craft}");
        let (wide, whole) = (rig.desk().fov(), turned(&mut rig));
        let holds: Vec<_> = buttons.iter().map(|b| Down(*b)).collect();
        rig.frame(FRAME, &holds);
        rig.frame(FRAME, &[Moves(Axis::RightY, 1.)]);
        (0..120).for_each(|_| rig.frame(FRAME, &[]));
        let lets: Vec<_> = buttons.iter().map(|b| Up(*b)).collect();
        rig.frame(FRAME, &lets);
        rig.frame(FRAME, &[Moves(Axis::RightY, 0.)]);
        assert!(rig.desk().fov() < 0.5 * wide, "{craft}");
        let slow = turned(&mut rig) / whole;
        assert!((slow - 0.25).abs() < 1e-6, "{craft}: {slow}");
    }
}
#[test]
fn every_vehicle_has_the_layout_of_the_pickup_with_its_own_switches() {
    for card in FLEET.iter().filter(|c| c.stick[2] == "Brake") {
        let layout = layout(card);
        assert_eq!(layout.throttle, Throttle::Triggers, "{}", card.key);
        for (b, key) in [
            (DPadUp, Key::F),
            (Button::DPadDown, Key::L),
            (DPadLeft, Key::X),
            (DPadRight, Key::T),
        ] {
            let there = layout.does(card, b) == Some(K(key));
            assert_eq!(there, card.switched_by(key), "{key:?} in {}", card.key);
        }
        assert_eq!(layout.does(card, South), Some(K(Key::Space)));
    }
}

#[test]
fn switching_off_cancels_held_and_queued_pad_input_until_neutral() {
    let mut rig = Rig::truck();
    rig.keys(&[(Key::A, true)]);
    rig.frame(
        FRAME,
        &[Comes, Down(South), Moves(GAS, 1.), Moves(Axis::RightX, 1.)],
    );
    assert!(rig.desk().control.brake);
    let yaw = rig.desk().camera.yaw;
    // No tick between that press and switching off.
    rig.desk().set("gamepad/enabled", Value::Switch(false));
    rig.frame(
        FRAME,
        &[Down(Start), Up(Start), Down(North), Moves(GAS, 0.9)],
    );
    let c = rig.tick();
    assert_eq!((c.steer, c.throttle, c.brake), (1., 0., false));
    assert!(!rig.desk().paused && !rig.desk().pads.here());
    assert_eq!(rig.desk().camera.yaw, yaw);
    rig.desk().set("gamepad/enabled", Value::Switch(true));
    rig.frame(FRAME, &[Moves(GAS, 0.8), Moves(Axis::RightX, 0.8)]);
    assert!(rig.desk().pads.here() && !rig.desk().control.brake);
    assert_eq!(rig.now(), [0., 1.]);
    assert_eq!(rig.desk().camera.yaw, yaw);
    rig.frame(
        FRAME,
        &[Moves(GAS, 0.), Moves(GAS, 1.), Up(South), Down(South)],
    );
    assert_eq!(rig.now(), [1., 1.]);
    assert!(rig.desk().control.brake);
}

#[test]
fn disabling_an_idle_pad_keeps_a_keyboard_tap_waiting_for_the_next_tick() {
    let mut rig = Rig::truck();
    rig.frame(FRAME, &[Comes]);
    rig.keys(&[(Key::Space, true), (Key::Space, false)]);
    rig.desk().set("gamepad/enabled", Value::Switch(false));
    rig.frame(FRAME, &[]);
    assert!(rig.tick().brake);
    assert!(!rig.tick().brake);
}

#[test]
fn unplugging_a_pad_keeps_a_key_held_even_if_it_was_bound_to_the_same_button() {
    let mut rig = Rig::truck();
    rig.keys(&[(Key::Space, true), (Key::W, true)]);
    rig.frame(FRAME, &[Comes, Down(South), Moves(BACK, 1.)]);
    rig.frame(FRAME, &[Goes]);
    let c = rig.tick();
    assert_eq!((c.throttle, c.brake), (1., true));
    rig.keys(&[(Key::Space, false), (Key::W, false)]);
    let c = rig.tick();
    assert_eq!((c.throttle, c.brake), (0., false));
}

#[test]
fn unplug_after_using_the_pad_keeps_a_keyboard_tap_between_ticks() {
    let mut rig = Rig::truck();
    rig.frame(FRAME, &[Comes, Down(South), Up(South)]);
    assert!(rig.tick().brake);
    rig.keys(&[(Key::W, true), (Key::W, false)]);
    rig.frame(FRAME, &[Goes]);
    assert_eq!(rig.tick().throttle, 1.);
    assert_eq!(rig.tick().throttle, 0.);
}
