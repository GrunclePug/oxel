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
