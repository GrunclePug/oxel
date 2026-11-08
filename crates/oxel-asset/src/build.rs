//! Build-script support: validate a game's assets and generate typed IDs (SPEC 5.6).
//!
//! In a game's `build.rs`:
//!
//! ```no_run
//! if let Err(e) = oxel_asset::build::compile("assets") {
//!     // Cargo fails the build and shows each line as an error.
//!     for line in e.lines() {
//!         println!("cargo::error={line}");
//!     }
//! }
//! ```
//!
//! and in the game, `include!(concat!(env!("OUT_DIR"), "/assets.rs"));` inside
//! a module, which then holds `model::LAMP_POST`-style constants, `SOURCES`, and
//! `asset_set()`.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::library::{KINDS, validate};

/// Validates the assets under `dir` (relative to the crate) and writes
/// `$OUT_DIR/assets.rs`. Tells Cargo to rerun when anything there changes.
///
/// # Errors
///
/// Returns every asset problem, one per line as `dir/file:line:column: message`,
/// or a problem reading the directory.
pub fn compile(dir: &str) -> Result<(), String> {
    let manifest =
        std::env::var("CARGO_MANIFEST_DIR").map_err(|e| format!("CARGO_MANIFEST_DIR: {e}"))?;
    let out = std::env::var("OUT_DIR").map_err(|e| format!("OUT_DIR: {e}"))?;
    let root = Path::new(&manifest).join(dir);
    println!("cargo::rerun-if-changed={}", root.display());
    for kind in KINDS {
        println!("cargo::rerun-if-changed={}", root.join(kind).display());
    }
    let prefix = |e: String| {
        e.lines()
            .map(|l| format!("{dir}/{l}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let files = collect(&root).map_err(prefix)?;
    for (_, path) in &files {
        println!("cargo::rerun-if-changed={}", path.display());
    }
    let code = generate(&files).map_err(prefix)?;
    let target = Path::new(&out).join("assets.rs");
    std::fs::write(&target, code).map_err(|e| format!("write {}: {e}", target.display()))
}

/// Reads every asset source under `root` as `(path, text)`, for tools.
///
/// # Errors
///
/// Returns problems reading the directory, as [`compile`] would.
pub fn read_sources(root: &Path) -> Result<Vec<(String, String)>, String> {
    collect(root)?
        .into_iter()
        .map(|(rel, path)| {
            std::fs::read_to_string(&path)
                .map(|text| (rel, text))
                .map_err(|e| format!("read {}: {e}", path.display()))
        })
        .collect()
}

/// Whether a directory entry is an editor or system file to ignore.
fn ignored(name: &str) -> bool {
    name.starts_with('.') || name.ends_with('~') || name.ends_with(".swp")
}

/// Every `<kind>/<name>.ron` under `root`, sorted, with its path on disk.
fn collect(root: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let entries =
        std::fs::read_dir(root).map_err(|e| format!("assets directory {}: {e}", root.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("read {}: {e}", root.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_dir = entry
            .file_type()
            .map_err(|e| format!("{name}: {e}"))?
            .is_dir();
        if ignored(&name) {
            continue;
        }
        if is_dir && !KINDS.contains(&name.as_str()) {
            return Err(format!(
                "{name}/: not an asset kind; use {}",
                KINDS.join(", ")
            ));
        }
        if !is_dir && name.ends_with(".ron") {
            return Err(format!(
                "{name}: assets go in a kind directory, such as model/{name}"
            ));
        }
    }
    let mut files = Vec::new();
    for kind in KINDS {
        let dir = root.join(kind);
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries {
            let entry = entry.map_err(|e| format!("read {}: {e}", dir.display()))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if ignored(&name) {
                continue;
            }
            let is_dir = entry
                .file_type()
                .map_err(|e| format!("{kind}/{name}: {e}"))?
                .is_dir();
            if is_dir {
                return Err(format!(
                    "{kind}/{name}/: kind directories hold files, not directories"
                ));
            }
            files.push((format!("{kind}/{name}"), entry.path()));
        }
    }
    files.sort();
    Ok(files)
}

/// The generated module: ID constants and names per kind, the embedded sources, and a loader.
fn generate(files: &[(String, PathBuf)]) -> Result<String, String> {
    let mut texts = Vec::new();
    for (rel, path) in files {
        let text =
            std::fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
        texts.push((rel.clone(), text));
    }
    let sources: Vec<(&str, &str)> = texts
        .iter()
        .map(|(p, t)| (p.as_str(), t.as_str()))
        .collect();
    let names = validate(&sources).map_err(|e| e.to_string())?;

    let mut code =
        String::from("// Generated by oxel-asset from the game's assets. Do not edit.\n\n");
    for (kind, list) in &names.kinds {
        let ty = match *kind {
            "palette" => "PaletteId",
            "texture" => "TextureId",
            "material" => "MaterialId",
            "scene" => "SceneId",
            "skeleton" => "SkeletonId",
            "anim" => "AnimId",
            "model" => "ModelId",
            _ => unreachable!("every kind in KINDS has an ID type"),
        };
        let _ = writeln!(
            code,
            "/// {kind} IDs.\n#[allow(dead_code)]\npub mod {kind} {{"
        );
        for (i, name) in list.iter().enumerate() {
            let _ = writeln!(
                code,
                "    /// `{kind}/{name}.ron`\n    pub const {}: oxel_asset::{ty} = oxel_asset::{ty}({i});",
                name.to_uppercase()
            );
        }
        let quoted: Vec<String> = list.iter().map(|n| format!("{n:?}")).collect();
        let _ = writeln!(
            code,
            "    /// Every {kind} name, in ID order.\n    pub const NAMES: &[&str] = &[{}];",
            quoted.join(", ")
        );
        let _ = writeln!(code, "}}\n");
    }
    let _ = writeln!(
        code,
        "/// Every asset source, embedded.\npub static SOURCES: &[(&str, &str)] = &["
    );
    for (rel, path) in files {
        let _ = writeln!(
            code,
            "    ({rel:?}, include_str!({:?})),",
            path.display().to_string()
        );
    }
    let _ = writeln!(code, "];\n");
    let _ = writeln!(
        code,
        "/// Builds the assets. They were validated when the game was built, so this can't fail.\n\
         pub fn asset_set() -> oxel_asset::AssetSet {{\n    \
         oxel_asset::AssetSet::build(SOURCES).expect(\"assets were validated at build time\")\n}}"
    );
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_ids_and_reports_problems_with_locations() {
        let dir = tempfile::tempdir().expect("tempdir");
        let write = |rel: &str, text: &str| {
            let p = dir.path().join(rel);
            std::fs::create_dir_all(p.parent().expect("has parent")).expect("mkdir");
            std::fs::write(p, text).expect("write");
        };
        write(
            "palette/main.ron",
            r##"Palette(colors: [("a", "#000000"), ("b", "#ffffff")])"##,
        );
        write(
            "texture/check.ron",
            "Texture(palette: \"main\", keys: [('.', \"a\"), ('#', \"b\")], rows: \"\n#.#.#.#.\n.#.#.#.#\n#.#.#.#.\n.#.#.#.#\n#.#.#.#.\n.#.#.#.#\n#.#.#.#.\n.#.#.#.#\n\")",
        );
        write("material/check.ron", "Material(texture: \"check\")");
        write(
            "model/lamp_post.ron",
            "Model(parts: [(name: \"p\", shape: Box(size: (1.0, 1.0, 1.0)), material: { \"*\": \"check\" })])",
        );
        let files = collect(dir.path()).expect("collect");
        let code = generate(&files).expect("valid");
        assert!(
            code.contains("pub const LAMP_POST: oxel_asset::ModelId = oxel_asset::ModelId(0);"),
            "{code}"
        );
        assert!(
            code.contains("pub const CHECK: oxel_asset::TextureId = oxel_asset::TextureId(0);")
        );
        assert!(code.contains("(\"model/lamp_post.ron\", include_str!("));
        write(
            "skeleton/body.ron",
            r#"Skeleton(bones: [(name: "root"), (name: "hips", parent: "root")])"#,
        );
        let code = generate(&collect(dir.path()).expect("collect")).expect("valid");
        assert!(code.contains("pub mod skeleton {"), "{code}");
        assert!(
            code.contains("pub const BODY: oxel_asset::SkeletonId = oxel_asset::SkeletonId(0);"),
            "{code}"
        );
        std::fs::create_dir_all(dir.path().join("anim")).expect("mkdir anim");
        write(
            "anim/bob.ron",
            r#"Anim(skeleton: "body", length: 4, looped: true, interp: Step, tracks: [(bone: "hips", pos: [(0, (0.0, 0.0, 0.0))])])"#,
        );
        let code = generate(&collect(dir.path()).expect("collect")).expect("valid");
        assert!(code.contains("pub mod anim {"), "{code}");
        assert!(
            code.contains("pub const BOB: oxel_asset::AnimId = oxel_asset::AnimId(0);"),
            "{code}"
        );
        std::fs::remove_dir_all(dir.path().join("anim")).expect("rm anim");
        std::fs::remove_dir_all(dir.path().join("skeleton")).expect("rm skeleton");

        assert!(code.contains("pub const NAMES: &[&str] = &[\"lamp_post\"];"));

        // Editor files are ignored; stray directories and misplaced assets are errors.
        write("model/.lamp_post.ron.swp", "junk");
        write("model/lamp_post.ron~", "junk");
        assert_eq!(collect(dir.path()).expect("collect").len(), 4);
        write("models/x.ron", "Model(parts: [])");
        let err = collect(dir.path()).expect_err("unknown kind");
        assert!(err.contains("models/: not an asset kind"), "{err}");
        std::fs::remove_file(dir.path().join("models/x.ron")).expect("rm");
        std::fs::remove_dir(dir.path().join("models")).expect("rmdir");

        write("material/check.ron", "Material(texture: \"chequer\")");
        let err = generate(&collect(dir.path()).expect("collect")).expect_err("bad material");
        assert_eq!(
            err,
            "material/check.ron:1:19: texture \"chequer\" doesn't exist"
        );
    }

    #[test]
    fn a_missing_assets_directory_is_an_error() {
        let err = collect(Path::new("/nonexistent/assets")).expect_err("missing");
        assert!(err.contains("assets directory"), "{err}");
    }
}
