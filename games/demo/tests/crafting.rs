#[test]
fn hearth_script_replays_with_pinned_outcomes() {
    assert_eq!(
        oxel_demo::assets::recipe::TOKEN_BOOTS,
        oxel_asset::craft::RecipeId(2)
    );
    assert_eq!(oxel_demo::assets::recipes()[2].0, "token_boots");
    let script = include_str!("../data/craft-script.ron");
    let dumps = oxel_demo::crafting::run(script).unwrap();
    for i in [0, 4, 8, 9, 10] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/crafting-{i}.dump"));
        if std::env::var_os("OXEL_BLESS").is_some() {
            std::fs::write(&path, &dumps[i]).unwrap();
        }
        assert_eq!(dumps[i], std::fs::read_to_string(path).unwrap());
    }
    if std::env::var_os("OXEL_CRAFT_CHILD").is_none() {
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .env("OXEL_CRAFT_CHILD", "1")
            .args(["--exact", "hearth_script_replays_with_pinned_outcomes"])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
    }
    assert_eq!(dumps, oxel_demo::crafting::run(script).unwrap());
    assert!(dumps[1].contains("have 0, want 1"));
    assert!(dumps[2].contains("no room"));
    assert!(dumps[4].contains("Refund"));
    assert!(dumps[4].contains("no room"));
    assert!(dumps[8].contains("elapsed: 2"));
    assert!(dumps[9].contains("outputs: [((3), 1)]"));
    let last = dumps.last().unwrap();
    assert!(last.contains("item: (5), count: 2, data: None"), "{last}");
    assert!(last.contains("Crafting\": Idle"), "{last}");
    assert!(last.contains("recipe: (0), outputs: [((5), 2)]"), "{last}");
    println!("{last}");
}

#[test]
fn craft_rejects_active_start() {
    let error = oxel_demo::crafting::run(
        r#"[Add("token", 2), Start("token_boots"), Craft("token_boots")]"#,
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "step 3: Craft cannot run while Start crafting is active"
    );
}
