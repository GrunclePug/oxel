//! A small world to dig in, on `oxel-tiles` and `oxel-2d`.
//!
//! ```sh
//! make dig
//! ```

mod game;
mod scene;

use std::process::ExitCode;

use game::Act;
use oxel_2d::{Client, Input, KeyCode, MouseButton};
use oxel_audio::{AudioError, SoundBank, synth::Synth};

const BINDINGS: &[(Input, Act)] = &[
    (Input::Key(KeyCode::KeyA), Act::Left),
    (Input::Key(KeyCode::ArrowLeft), Act::Left),
    (Input::Key(KeyCode::KeyD), Act::Right),
    (Input::Key(KeyCode::ArrowRight), Act::Right),
    (Input::Key(KeyCode::KeyW), Act::Up),
    (Input::Key(KeyCode::ArrowUp), Act::Up),
    (Input::Key(KeyCode::KeyS), Act::Down),
    (Input::Key(KeyCode::ArrowDown), Act::Down),
    (Input::Key(KeyCode::Space), Act::Jump),
    (Input::Mouse(MouseButton::Left), Act::Dig),
    (Input::Mouse(MouseButton::Right), Act::Ladder),
    (Input::Key(KeyCode::KeyF), Act::Torch),
    (Input::Key(KeyCode::Digit1), Act::Pick),
    (Input::Key(KeyCode::Digit2), Act::Drill),
    (Input::Key(KeyCode::Digit3), Act::Laser),
    (Input::Wheel(false), Act::Next),
    (Input::Wheel(true), Act::Back),
];

/// Sounds by [`game::Noise`], as recipes.
const SOUNDS: [&str; 6] = [
    // Hit
    "Synth(seconds: 0.07, gain: 0.35, layers: [
        Layer(source: Noise(seed: 3), envelope: Envelope(attack: 0.001, hold: 0.0, release: 0.06), lowpass: Some(1500.0)),
        Layer(source: Sine(hz: 190.0, end_hz: Some(90.0)), envelope: Envelope(attack: 0.001, hold: 0.0, release: 0.05), gain: 0.6),
    ])",
    // Break
    "Synth(seconds: 0.2, gain: 0.6, layers: [
        Layer(source: Noise(seed: 9), envelope: Envelope(attack: 0.002, hold: 0.02, release: 0.17), lowpass: Some(900.0)),
        Layer(source: Sine(hz: 130.0, end_hz: Some(45.0)), envelope: Envelope(attack: 0.002, hold: 0.0, release: 0.15), gain: 0.9),
    ])",
    // TooHard
    "Synth(seconds: 0.12, gain: 0.3, layers: [
        Layer(source: Sine(hz: 1900.0, end_hz: Some(1500.0)), envelope: Envelope(attack: 0.001, hold: 0.0, release: 0.11)),
        Layer(source: Sine(hz: 2740.0), envelope: Envelope(attack: 0.001, hold: 0.0, release: 0.07), gain: 0.5),
    ])",
    // Collect
    "Synth(seconds: 0.11, gain: 0.22, layers: [
        Layer(source: Sine(hz: 660.0, end_hz: Some(1180.0)), envelope: Envelope(attack: 0.004, hold: 0.02, release: 0.08)),
    ])",
    // Jump
    "Synth(seconds: 0.13, gain: 0.2, layers: [
        Layer(source: Sine(hz: 210.0, end_hz: Some(430.0)), envelope: Envelope(attack: 0.004, hold: 0.02, release: 0.1)),
    ])",
    // Place
    "Synth(seconds: 0.08, gain: 0.35, layers: [
        Layer(source: Sine(hz: 320.0, end_hz: Some(220.0)), envelope: Envelope(attack: 0.001, hold: 0.01, release: 0.06)),
        Layer(source: Noise(seed: 5), envelope: Envelope(attack: 0.001, hold: 0.0, release: 0.03), gain: 0.4, lowpass: Some(2600.0)),
    ])",
];

fn sounds() -> Result<SoundBank, AudioError> {
    let mut bank = SoundBank::default();
    for recipe in SOUNDS {
        bank.add(Synth::from_ron(recipe)?.render()?);
    }
    Ok(bank)
}

fn main() -> ExitCode {
    let tiles = match game::tiles() {
        Ok(tiles) => tiles,
        Err(e) => {
            eprintln!("dig: {e:#}");
            return ExitCode::FAILURE;
        }
    };
    let client = Client::new(
        "dig",
        env!("CARGO_PKG_VERSION"),
        include_str!("sheet.ron"),
        tiles,
    )
    .bindings(BINDINGS)
    .sounds(sounds);
    oxel_2d::run::<scene::DigScene>(&client)
}
