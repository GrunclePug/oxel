//! The example must still start without a display, GPU or audio device.
#[test]
fn ten_seconds_up_the_pass() {
    for sedan in [false, true] {
        let mut game = std::process::Command::new(env!("CARGO_BIN_EXE_drive"));
        game.arg("--headless");
        if sedan {
            game.arg("--sedan");
        }
        let run = game.status().expect("start drive");
        assert!(run.success(), "drive failed with sedan={sedan}");
    }
}
