//! Build-time validation and embedding of dialogue and quests.

use std::fmt::Write as _;
use std::path::Path;

/// RON parser for generated accessors, shared with the build script.
pub use ron;

/// Write `$OUT_DIR/quests.rs` with a cached `story()` accessor when the
/// `quest` or `dialogue` directory exists. Pass the game's item names to
/// check references against them, or `None` to use `story-catalog.ron`.
///
/// # Errors
/// Returns file, catalog and story validation errors.
pub fn compile(dir: &str, items: Option<&[&str]>) -> Result<(), String> {
    let manifest =
        std::env::var("CARGO_MANIFEST_DIR").map_err(|e| format!("CARGO_MANIFEST_DIR: {e}"))?;
    let out = std::env::var("OUT_DIR").map_err(|e| format!("OUT_DIR: {e}"))?;
    let root = Path::new(&manifest).join(dir);
    let code = generate(&root, items)?;
    let target = Path::new(&out).join("quests.rs");
    if std::fs::read_to_string(&target).ok().as_deref() != Some(code.as_str()) {
        std::fs::write(&target, code).map_err(|e| format!("write {}: {e}", target.display()))?;
    }
    Ok(())
}

fn generate(root: &Path, items: Option<&[&str]>) -> Result<String, String> {
    if !root.is_dir() {
        return Err(format!("{} is not an asset directory", root.display()));
    }
    println!("cargo::rerun-if-changed={}", root.display());
    let mut code = String::new();
    let quest_dir = root.join("quest");
    let dialogue_dir = root.join("dialogue");
    if quest_dir.exists() || dialogue_dir.exists() {
        let catalog_path = root.join("story-catalog.ron");
        println!("cargo::rerun-if-changed={}", catalog_path.display());
        let text = std::fs::read_to_string(&catalog_path)
            .map_err(|e| format!("{}: {e}", catalog_path.display()))?;
        let mut catalog: crate::story::Catalog =
            ron::from_str(&text).map_err(|e| format!("{}:{e}", catalog_path.display()))?;
        if let Some(items) = items {
            if !catalog.items.is_empty() {
                return Err(format!(
                    "{}: items come from the game's item table; remove them here",
                    catalog_path.display()
                ));
            }
            catalog.items = items.iter().map(|i| (*i).to_owned()).collect();
        }
        let story = crate::story::Story::load(root, &catalog)?;
        let text = ron::to_string(&story).map_err(|e| e.to_string())?;
        // Parsed once per process, on first use.
        writeln!(
            code,
            r#"/// The validated story, parsed once on first use.
pub fn story() -> &'static oxel_quests::story::Story {{
    static STORY: std::sync::LazyLock<oxel_quests::story::Story> = std::sync::LazyLock::new(|| {{
        oxel_quests::build::ron::from_str({text:?}).expect("story validated at build time")
    }});
    &STORY
}}"#
        )
        .expect("write to string");
    }
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_names_have_a_single_source() {
        let root = tempfile::tempdir().unwrap();
        assert!(generate(root.path(), None).unwrap().is_empty());
        std::fs::create_dir(root.path().join("dialogue")).unwrap();
        std::fs::write(
            root.path().join("story-catalog.ron"),
            r#"(npcs: [], items: ["coin"])"#,
        )
        .unwrap();
        assert!(
            generate(root.path(), None)
                .unwrap()
                .contains("pub fn story()")
        );
        let error = generate(root.path(), Some(&["coin"])).unwrap_err();
        assert!(error.contains("items come from the game's item table"));
    }

    #[test]
    fn a_quest_needs_neither_dialogue_nor_an_item_table() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("quest")).unwrap();
        std::fs::write(
            root.path().join("quest/visit.ron"),
            r#"(id: "visit", title: "Visit the hill", stages: [(
                id: "hill", journal: "Climb the hill.",
                objectives: [GoToLocation((0.0, 5.0, 0.0), 1.0)],
                conditions: [], rewards: [], next: None,
            )])"#,
        )
        .unwrap();
        std::fs::write(root.path().join("story-catalog.ron"), "(npcs: [])").unwrap();
        let code = generate(root.path(), None).unwrap();
        assert!(code.contains("pub fn story()"));
        assert!(code.contains("Visit the hill"));
    }
}
