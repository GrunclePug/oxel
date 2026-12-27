//! The example must still start without a display, GPU or audio device.
#[test]
fn ten_seconds_up_the_pass() {
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_drive"))
        .arg("--headless")
        .status()
        .expect("start drive");
    assert!(run.success());
}
