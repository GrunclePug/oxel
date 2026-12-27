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
