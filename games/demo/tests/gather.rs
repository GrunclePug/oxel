#[test]
fn scripted_gathering_pins_and_fresh_process() {
    let dumps = oxel_demo::gather::run(include_str!("../data/gather-script.ron")).unwrap();
    for (i, pin) in [
        (3, include_str!("gather-3.dump")),
        (8, include_str!("gather-8.dump")),
        (11, include_str!("gather-11.dump")),
    ] {
        assert_eq!(dumps[i], pin);
    }
    assert!(dumps[4].contains("started\": Some(false)"));
    if std::env::var_os("OXEL_GATHER_CHILD").is_none() {
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .env("OXEL_GATHER_CHILD", "1")
            .args(["--exact", "scripted_gathering_pins_and_fresh_process"])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
    }
}

#[test]
#[ignore]
fn record_gather_pins() {
    let dumps = oxel_demo::gather::run(include_str!("../data/gather-script.ron")).unwrap();
    for i in [3, 8, 11] {
        std::fs::write(format!("tests/gather-{i}.dump"), &dumps[i]).unwrap();
    }
}
