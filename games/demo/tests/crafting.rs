#[test]
fn hearth_script_replays_with_pinned_outcomes() {
    assert_eq!(
        oxel_demo::assets::recipe::TOKEN_BOOTS,
        oxel_asset::craft::RecipeId(2)
    );
    assert_eq!(oxel_demo::assets::recipes()[2].0, "token_boots");
    let script = include_str!("../data/craft-script.ron");
    let dumps = oxel_demo::crafting::run(script).unwrap();
    // Recorded before the timed Craft correction: that attempt now waits four
    // ticks, while inventories, errors, progress and events remain identical.
    for (i, baseline, tick) in [
        (0, include_str!("crafting-0.dump"), None),
        (4, include_str!("crafting-4.dump"), Some((4, 8))),
        (8, include_str!("crafting-8.dump"), Some((6, 10))),
        (9, include_str!("crafting-9.dump"), Some((8, 12))),
        (10, include_str!("crafting-10.dump"), Some((8, 12))),
    ] {
        let expected = tick.map_or_else(
            || baseline.to_owned(),
            |(old, new)| baseline.replacen(&format!("tick: {old}"), &format!("tick: {new}"), 1),
        );
        assert_eq!(dumps[i], expected);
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
