//! One short trip through the demo binary, including a fresh-process restore.

use std::{fs, path::Path, process::Command};

use oxel_render::Image;

#[test]
fn saved_motion_resumes_with_the_same_state_and_frame() {
    let dir = tempfile::tempdir().unwrap();
    let save = dir.path().join("save.ron");
    let run = |out: &Path, from: u64, args: &[&str]| {
        let script = dir.path().join("move.ron");
        fs::write(
            &script,
            format!(
                "InputScript(seed: 9, ticks: 12, segments: [
                (from: {from}, to: 7, hold: [Forward]),
                (from: 8, to: 11, look: (4, 0)),
            ])"
            ),
        )
        .unwrap();
        let status = Command::new(env!("CARGO_BIN_EXE_oxel-demo"))
            .args(["headless", "--adapter", "software", "--script"])
            .arg(&script)
            .args(["--dumps", "12", "--shots", "12", "--out"])
            .arg(out)
            .args(args)
            .arg(&save)
            .status()
            .unwrap();
        assert!(status.success(), "headless {args:?} failed: {status}");
        let state = fs::read_to_string(out.join("state-000012.ron")).unwrap();
        let frame = Image::read_png(&out.join("shot-000012.png")).unwrap();
        (state, frame)
    };

    let (state, frame) = run(&dir.path().join("continuous"), 0, &["--save-at", "6"]);
    // Keep the preceding held key so tick 6 has no new press. A restart loses five inputs.
    let (resumed, rendered) = run(&dir.path().join("resumed"), 5, &["--load"]);
    assert!(!state.is_empty());
    assert_eq!(state, resumed);
    assert!(
        frame
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| *pixel != frame.get(0, 0))
    );
    assert_eq!(frame, rendered);
}
