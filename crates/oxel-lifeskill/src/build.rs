//! Build-time validation and embedding of recipes and gatherable resources.

use std::fmt::Write as _;
use std::path::Path;

/// RON parser for generated accessors, shared with the build script.
pub use ron;

/// Validate the `recipe` and `gather` directories against the game's item
/// and station names. Write typed IDs and accessors for the directories
/// that exist to `$OUT_DIR/lifeskill.rs`.
///
/// # Errors
/// Returns file errors and asset diagnostics with source locations.
pub fn compile(dir: &str, items: &[&str], stations: &[&str]) -> Result<(), String> {
    let manifest =
        std::env::var("CARGO_MANIFEST_DIR").map_err(|e| format!("CARGO_MANIFEST_DIR: {e}"))?;
    let out = std::env::var("OUT_DIR").map_err(|e| format!("OUT_DIR: {e}"))?;
    let root = Path::new(&manifest).join(dir);
    let code = generate(&root, dir, items, stations)?;
    let target = Path::new(&out).join("lifeskill.rs");
    if std::fs::read_to_string(&target).ok().as_deref() != Some(code.as_str()) {
        std::fs::write(&target, code).map_err(|e| format!("write {}: {e}", target.display()))?;
    }
    Ok(())
}

fn generate(root: &Path, dir: &str, items: &[&str], stations: &[&str]) -> Result<String, String> {
    if !root.is_dir() {
        return Err(format!("{} is not an asset directory", root.display()));
    }
    println!("cargo::rerun-if-changed={}", root.display());
    let prefix = |e: String| {
        e.lines()
            .map(|l| format!("{dir}/{l}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let mut code = String::new();
    let recipe_dir = root.join("recipe");
    if recipe_dir.exists() {
        let recipes = crate::recipe::load(root, items, stations).map_err(prefix)?;
        code.push_str("pub mod recipe {\n");
        for (index, (name, _)) in recipes.iter().enumerate() {
            writeln!(
                code,
                "/// Validated recipe.\npub const {}: oxel_lifeskill::recipe::RecipeId = oxel_lifeskill::recipe::RecipeId({index});",
                name.to_uppercase()
            ).expect("write to string");
        }
        code.push_str("}\n");
        let text = ron::to_string(&recipes).map_err(|e| e.to_string())?;
        writeln!(
            code,
            r#"/// Recipes in typed ID order, parsed once.
pub fn recipes() -> &'static [(String, oxel_lifeskill::recipe::Recipe)] {{
    static DATA: std::sync::LazyLock<Vec<(String, oxel_lifeskill::recipe::Recipe)>> = std::sync::LazyLock::new(|| {{
        oxel_lifeskill::build::ron::from_str({text:?}).expect("recipes validated at build time")
    }});
    &DATA
}}"#
        ).expect("write to string");
    }
    let gather_dir = root.join("gather");
    if gather_dir.exists() {
        let kinds = crate::gather::load(root, items).map_err(prefix)?;
        code.push_str("pub mod gather {\n");
        for (index, (name, _)) in kinds.iter().enumerate() {
            writeln!(
                code,
                "/// Validated resource kind.\npub const {}: oxel_lifeskill::gather::KindId = oxel_lifeskill::gather::KindId({index});",
                name.to_uppercase()
            ).expect("write to string");
        }
        code.push_str("}\n");
        let text = ron::to_string(&kinds).map_err(|e| e.to_string())?;
        writeln!(
            code,
            r#"/// Resource kinds in typed ID order, parsed once.
pub fn gather_kinds() -> &'static [(String, oxel_lifeskill::gather::Kind)] {{
    static DATA: std::sync::LazyLock<Vec<(String, oxel_lifeskill::gather::Kind)>> = std::sync::LazyLock::new(|| {{
        oxel_lifeskill::build::ron::from_str({text:?}).expect("resource kinds validated at build time")
    }});
    &DATA
}}"#
        ).expect("write to string");
    }
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_requested_data_gets_accessors() {
        for kind in [None, Some("recipe"), Some("gather")] {
            let root = tempfile::tempdir().unwrap();
            if let Some(name) = kind {
                std::fs::create_dir(root.path().join(name)).unwrap();
            }
            let code = generate(root.path(), "assets", &[], &[]).unwrap();
            assert_eq!(code.is_empty(), kind.is_none());
            assert_eq!(code.contains("pub fn recipes()"), kind == Some("recipe"));
            assert_eq!(
                code.contains("pub fn gather_kinds()"),
                kind == Some("gather")
            );
        }
    }
}
