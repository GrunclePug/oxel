//! A live input recording replays with different frame times.

use std::time::Duration;

use oxel_app::{Input, KeyCode, Session};
use oxel_demo::{Demo, client::BINDINGS};

#[test]
fn a_replay_session_reaches_the_same_dump() {
    let mut live = Session::<Demo>::live(9, BINDINGS, Some(12)).unwrap();
    let forward = Input::Key(KeyCode::KeyW);
    live.input(forward, true);
    live.advance(Duration::from_millis(70)).unwrap();
    live.motion(20.0, -8.0);
    live.input(forward, false);
    while !live.finished() {
        live.advance(Duration::from_millis(17)).unwrap();
    }

    let recording = live.recording().unwrap();
    assert!(!recording.segments.is_empty());
    let mut replay = Session::<Demo>::replay(&recording).unwrap();
    while !replay.finished() {
        replay.advance(Duration::from_millis(32)).unwrap();
    }
    assert_eq!(replay.ticks(), 12);
    assert!(replay.recording().is_none());
    assert_eq!(
        replay.runner().dump().unwrap(),
        live.runner().dump().unwrap()
    );
}
