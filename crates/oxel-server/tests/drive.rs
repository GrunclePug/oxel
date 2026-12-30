//! Exercise the binary including fresh-process reload and both Quinn clients.
#[test]
fn two_players_find_the_same_ruts_after_restart() {
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_oxel-server"))
        .output()
        .unwrap();
    let report = String::from_utf8_lossy(&run.stdout);
    assert!(
        run.status.success(),
        "{report}\n{}",
        String::from_utf8_lossy(&run.stderr)
    );
    println!("{report}");
    assert_eq!(report.matches("byte-identical").count(), 3, "{report}");
}

#[test]
fn the_restored_world_follows_the_running_world_for_two_seconds() {
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_oxel-server"))
        .arg("--restart")
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(String::from_utf8_lossy(&run.stdout).contains("120 ticks byte-identical"));
}

#[test]
fn grounds_guests_share_excavation_and_keep_the_parked_pickups() {
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_oxel-server"))
        .arg("--grounds")
        .output()
        .unwrap();
    let report = String::from_utf8_lossy(&run.stdout);
    assert!(
        run.status.success() && report.contains("rejoined tick"),
        "{report}\n{}",
        String::from_utf8_lossy(&run.stderr)
    );
}
