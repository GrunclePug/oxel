//! Saving and loading in windowed play: a live session quick-saves into a
//! save directory, plays on, and quick-loads back into the same running
//! session; from the loaded tick it plays to the same state as the run that
//! never stopped (SPEC 5.20).

use std::time::Duration;

use oxel_app::saves::{QUICKSAVE, SaveManager};
use oxel_app::{Input, KeyCode, Session};
use oxel_core::save::SaveMeta;
use oxel_demo::Demo;
use oxel_demo::client::BINDINGS;

const TICK: Duration = Duration::from_nanos(16_666_667);
const W: Input = Input::Key(KeyCode::KeyW);

/// Runs `n` frames of one tick each, as a window at 60 Hz would.
fn frames(s: &mut Session<Demo>, n: u64) {
    for _ in 0..n {
        s.advance(TICK).expect("tick");
    }
}

fn dump(s: &Session<Demo>) -> String {
    s.runner().dump().expect("dump")
}

#[test]
fn a_quickload_continues_the_running_session_exactly() {
    let dir = tempfile::tempdir().expect("tempdir");
    let saves = SaveManager::new(dir.path().join("oxel-demo/saves"));
    let mut s = Session::<Demo>::live(4, BINDINGS, None).expect("start");
    s.input(W, true);
    frames(&mut s, 90);
    s.motion(40.0, 0.0);
    frames(&mut s, 30);
    let saved_tick = s.ticks();
    assert_eq!(saved_tick, 120);
    let at_save = dump(&s);
    let render = "Render(version:1,anchor:None)";
    let meta = SaveMeta {
        saved_at: 1_794_317_045,
        label: String::new(),
    };
    let text = s.save(Some(render), Some(&meta)).expect("save");
    let path = saves.write(QUICKSAVE, &text).expect("write");
    assert!(path.ends_with("oxel-demo/saves/quicksave.ron"));

    // The straight run: W held for 120 more ticks.
    frames(&mut s, 10);
    let straight_10 = dump(&s);
    frames(&mut s, 110);
    let straight = dump(&s);
    assert_ne!(straight, at_save, "the player moved on");

    // Half a tick of time is left over, and W is still held: neither may
    // leak into the ticks after the load.
    s.advance(TICK / 2).expect("partial");
    let loaded = s.load(&saves.read(QUICKSAVE).expect("read")).expect("load");
    assert_eq!(loaded.as_deref(), Some(render), "render state for resume");
    assert_eq!(s.ticks(), saved_tick);
    assert_eq!(dump(&s), at_save, "the saved tick");
    assert!(s.recording().is_none(), "a loaded run no longer replays");
    s.advance(TICK / 2).expect("partial");
    assert_eq!(s.ticks(), saved_tick, "the leftover half tick was dropped");
    frames(&mut s, 10);
    assert_eq!(s.ticks(), saved_tick + 10, "no leftover time ran");
    assert_ne!(dump(&s), straight_10, "loading let go of W");

    // Load again and hold W as the straight run did.
    s.load(&saves.read(QUICKSAVE).expect("read")).expect("load");
    s.input(W, true);
    frames(&mut s, 120);
    assert_eq!(s.ticks(), saved_tick + 120);
    assert_eq!(dump(&s), straight);

    let list = saves.list().expect("list");
    assert_eq!(list.len(), 1);
    let summary = list[0].summary.as_ref().expect("readable");
    assert_eq!(
        (summary.tick.0, summary.meta.as_ref()),
        (saved_tick, Some(&meta))
    );
    assert_eq!(list[0].line(), "quicksave  2026-11-10 13:24 UTC  0:00:02");
}

#[test]
fn a_bad_save_leaves_the_session_running() {
    let mut s = Session::<Demo>::live(4, BINDINGS, None).expect("start");
    frames(&mut s, 30);
    let before = dump(&s);
    let text = s.save(None, None).expect("save");
    let cut = &text[..text.len() / 2];
    assert!(s.load(cut).is_err());
    assert_eq!(s.ticks(), 30);
    assert_eq!(dump(&s), before);
    assert!(s.recording().is_some(), "still records");
}
