//! Recording and replay: a live session, fed input events at uneven frame
//! times as a window would feed them, must replay to the same state from its
//! recording, both headless and through a replay session.

use std::process::Command;
use std::time::Duration;

use oxel_app::{Input, KeyCode, MouseButton, Session};
use oxel_core::{Game, InputScript, Rng};
use oxel_demo::client::BINDINGS;
use oxel_demo::{Act, Demo};

const TICKS: u64 = 600;
const SEED: u64 = 9;

/// Inputs a player might touch, bound or not.
const INPUTS: [Input; 8] = [
    Input::Key(KeyCode::KeyW),
    Input::Key(KeyCode::ArrowUp),
    Input::Key(KeyCode::KeyA),
    Input::Key(KeyCode::KeyS),
    Input::Key(KeyCode::KeyD),
    Input::Key(KeyCode::KeyV),
    Input::Key(KeyCode::KeyZ),
    Input::Mouse(MouseButton::Right),
];

/// Plays a live session with random input and frame times; returns the
/// recording and the final dump.
fn play(seed: u64) -> (InputScript<Act>, String) {
    let mut session = Session::<Demo>::live(SEED, BINDINGS, Some(TICKS)).expect("start");
    // Open and close a game screen through physical bindings before other input.
    assert!(!session.runner().game.wants_escape(&session.runner().sim));
    session.input(Input::Key(KeyCode::KeyJ), true);
    session
        .advance(Duration::from_millis(17))
        .expect("open dialogue");
    session.input(Input::Key(KeyCode::KeyJ), false);
    assert!(session.runner().game.wants_escape(&session.runner().sim));
    session.input(Input::Key(KeyCode::Escape), true);
    session
        .advance(Duration::from_millis(17))
        .expect("close dialogue");
    assert!(!session.runner().game.wants_escape(&session.runner().sim));
    session.input(Input::Key(KeyCode::Escape), false);
    let mut rng = Rng::new(seed);
    let mut down = [false; INPUTS.len()];
    while !session.finished() {
        for _ in 0..rng.below(3) {
            let i = usize::try_from(rng.below(8)).expect("small");
            // Keys stay down for a while: a held key is let go only sometimes.
            if !down[i] || rng.chance(0.25) {
                down[i] = !down[i];
                session.input(INPUTS[i], down[i]);
            }
        }
        if rng.chance(0.5) {
            session.motion(rng.range_f64(-6.0, 6.0), rng.range_f64(-2.0, 2.0));
        }
        if rng.chance(0.005) {
            session.release_all();
            down = [false; INPUTS.len()];
        }
        // Frames from 1 ms to 40 ms, with the odd stall that drops ticks.
        let ms = if rng.chance(0.01) {
            200
        } else {
            1 + rng.below(40)
        };
        let alpha = session
            .advance(Duration::from_millis(u64::from(ms)))
            .expect("tick");
        assert!((0.0..=1.0).contains(&alpha), "{alpha}");
    }
    let recording = session.recording().expect("live sessions record");
    let dump = session.runner().dump().expect("dump");
    (recording, dump)
}

#[test]
fn a_recorded_session_replays_headless_to_the_same_dump() {
    let (recording, dump) = play(21);
    assert_eq!((recording.ticks, recording.seed), (TICKS, SEED));
    assert!(
        recording
            .segments
            .iter()
            .any(|s| s.hold.contains(&Act::CloseDialogue))
    );
    let toggles = recording
        .segments
        .iter()
        .filter(|s| s.hold.contains(&Act::Camera))
        .count();
    let looks = recording
        .segments
        .iter()
        .filter(|s| s.look != (0, 0))
        .count();
    assert!(
        toggles > 0 && looks > 50,
        "{toggles} toggles, {looks} looks"
    );
    let mut idle = Session::<Demo>::live(SEED, BINDINGS, Some(TICKS)).expect("start");
    while !idle.finished() {
        idle.advance(Duration::from_millis(16)).expect("tick");
    }
    assert!(
        idle.runner().dump().expect("dump") != dump,
        "the input changed nothing"
    );

    let dir = tempfile::tempdir().expect("tempdir");
    let script = dir.path().join("rec.input.ron");
    std::fs::write(&script, recording.to_ron()).expect("write recording");
    let out = dir.path().join("out");
    let status = Command::new(env!("CARGO_BIN_EXE_oxel-demo"))
        .args([
            "headless",
            "--adapter",
            "software",
            "--dumps",
            &TICKS.to_string(),
        ])
        .arg("--script")
        .arg(&script)
        .arg("--out")
        .arg(&out)
        .status()
        .expect("run oxel-demo");
    assert!(status.success(), "oxel-demo headless failed: {status}");
    let replayed =
        std::fs::read_to_string(out.join(format!("state-{TICKS:06}.ron"))).expect("dump");
    assert!(
        replayed == dump,
        "headless replay differs from the live session"
    );
}

#[test]
fn a_replay_session_reaches_the_same_dump() {
    let (recording, dump) = play(8);
    let mut session = Session::<Demo>::replay(&recording).expect("replay");
    let mut rng = Rng::new(99);
    while !session.finished() {
        session
            .advance(Duration::from_millis(u64::from(1 + rng.below(50))))
            .expect("tick");
    }
    assert_eq!(session.ticks(), TICKS);
    assert!(session.recording().is_none());
    assert!(
        session.runner().dump().expect("dump") == dump,
        "replay differs from the live session"
    );
}
