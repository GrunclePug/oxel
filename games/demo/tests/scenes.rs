//! Scene validation happens before GPU setup or simulation.
#![cfg(feature = "client")]

use std::process::Command;

#[test]
fn headless_and_replay_reject_other_scenes_before_starting() {
    let dir = tempfile::tempdir().expect("temp directory");
    let script = dir.path().join("scene.ron");
    std::fs::write(
        &script,
        "InputScript(scene: Some(\"island\"), seed: 0, ticks: 0, segments: [])",
    )
    .expect("write script");
    for mode in ["headless", "replay"] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_oxel-demo"));
        // No display: `replay` opens a window once the scene check passes, so if
        // that check ever moved after the window, this fails instead of opening
        // one in the session running the tests.
        command
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("WAYLAND_SOCKET")
            .env_remove("DISPLAY")
            .arg(mode);
        if mode == "headless" {
            command
                .arg("--script")
                .arg(&script)
                .arg("--out")
                .arg(dir.path().join("out"));
        } else {
            command.arg(&script);
        }
        let output = command.output().expect("run demo");
        assert_eq!(output.status.code(), Some(1));
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(
            error.contains(
                "oxel-demo: recording is for scene \"island\", but this run is scene \"gallery\""
            ),
            "{error}"
        );
        assert!(!dir.path().join("out").exists());
    }
}
