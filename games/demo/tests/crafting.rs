#[test]
fn hearth_script_replays_with_pinned_outcomes() {
    assert_eq!(
        oxel_demo::assets::recipe::TOKEN_BOOTS,
        oxel_asset::craft::RecipeId(2)
    );
    assert_eq!(oxel_demo::assets::recipes()[2].0, "token_boots");
    let script = include_str!("../data/craft-script.ron");
    let dumps = oxel_demo::crafting::run(script).unwrap();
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
