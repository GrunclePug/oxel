#[test]
fn scripted_gathering_pins_and_fresh_process() {
    let dumps = oxel_demo::gather::run(include_str!("../data/gather-script.ron")).unwrap();
    for i in [3, 8, 11] {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/gather-{i}.dump"));
        if std::env::var_os("OXEL_BLESS").is_some() {
            std::fs::write(&path, &dumps[i]).unwrap();
        }
        assert_eq!(dumps[i], std::fs::read_to_string(path).unwrap());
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
