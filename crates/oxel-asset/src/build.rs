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

use crate::library::{KINDS, validate_with};

/// Validates the assets under `dir` (relative to the crate) and writes
/// `$OUT_DIR/assets.rs`. Tells Cargo to rerun when anything there changes.
///
/// # Errors
///
/// Returns every asset problem, one per line as `dir/file:line:column: message`,
/// or a problem reading the directory.
pub fn compile(dir: &str) -> Result<(), String> {
    compile_story(dir, None, &[])
}

/// Like [`compile`], but the story's item names come from the game's item
/// table instead of `story-catalog.ron`, so the two can't drift: a quest or
/// dialogue naming an item outside `items` fails the build. The catalog file
/// then holds only NPC keys; listing items in it too is an error.
///
/// # Errors
///
/// As [`compile`].
pub fn compile_with_items(dir: &str, items: &[&str]) -> Result<(), String> {
    compile_story(dir, Some(items), &[])
}

/// Like [`compile_with_items`], also validating recipes against the station catalog.
///
/// # Errors
/// As [`compile`], including recipe item and station reference errors.
pub fn compile_with_recipes(dir: &str, items: &[&str], stations: &[&str]) -> Result<(), String> {
    compile_story(dir, Some(items), stations)
}

fn compile_story(dir: &str, items: Option<&[&str]>, stations: &[&str]) -> Result<(), String> {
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
    let mut code = generate(&files).map_err(prefix)?;
    println!("cargo::rerun-if-changed={}", root.join("recipe").display());
    if root.join("recipe").exists() {
        let recipes = crate::craft::load(&root, items.unwrap_or(&[]), stations).map_err(prefix)?;
        code.push_str("pub mod recipe {\n");
        for (index, (name, _)) in recipes.iter().enumerate() {
            writeln!(code, "/// Validated recipe.\npub const {}: oxel_asset::craft::RecipeId = oxel_asset::craft::RecipeId({index});", name.to_uppercase()).expect("write to string");
        }
        code.push_str("}\n");
        let text = ron::to_string(&recipes).map_err(|e| e.to_string())?;
        writeln!(code, "/// Recipes in typed ID order, parsed once.\npub fn recipes() -> &'static [(String, oxel_asset::craft::Recipe)] {{ static RECIPES: std::sync::LazyLock<Vec<(String, oxel_asset::craft::Recipe)>> = std::sync::LazyLock::new(|| ron::from_str({text:?}).expect(\"recipes validated at build time\")); &RECIPES }}").expect("write to string");
    }
    println!("cargo::rerun-if-changed={}", root.join("gather").display());
    if root.join("gather").exists() {
        let kinds = crate::gather::load(&root, items.unwrap_or(&[])).map_err(prefix)?;
        code.push_str("pub mod gather {\n");
        for (index, (name, _)) in kinds.iter().enumerate() {
            writeln!(code, "/// Validated resource kind.\npub const {}: oxel_asset::gather::KindId = oxel_asset::gather::KindId({index});", name.to_uppercase()).expect("write to string");
        }
        code.push_str("}\n");
        let text = ron::to_string(&kinds).map_err(|e| e.to_string())?;
        writeln!(code, "/// Resource kinds in ID order.\npub fn gather_kinds() -> &'static [(String, oxel_asset::gather::Kind)] {{ static KINDS: std::sync::LazyLock<Vec<(String, oxel_asset::gather::Kind)>> = std::sync::LazyLock::new(|| ron::from_str({text:?}).expect(\"kinds validated at build time\")); &KINDS }}").expect("write to string");
    }
    if root.join("quest").exists() || root.join("dialogue").exists() {
        let catalog_path = root.join("story-catalog.ron");
        let text = std::fs::read_to_string(&catalog_path).map_err(|e| e.to_string())?;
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
        let story = crate::story::Story::load(&root, &catalog)?;
        let text = ron::to_string(&story).map_err(|e| e.to_string())?;
        // Parsed once per process, on first use.
        writeln!(code, "/// The validated story, parsed once on first use.\npub fn story() -> &'static oxel_asset::story::Story {{ static STORY: std::sync::LazyLock<oxel_asset::story::Story> = std::sync::LazyLock::new(|| ron::from_str({text:?}).expect(\"story validated at build time\")); &STORY }}").expect("write to string");
    }
    let target = Path::new(&out).join("assets.rs");
    std::fs::write(&target, code).map_err(|e| format!("write {}: {e}", target.display()))
}

/// Reads every text asset source under `root` as `(path, text)`, for tools
/// that build with [`crate::AssetSet::build`]. Bodies are left out, since
/// their glTF meshes aren't text: [`read_assets`] reads everything.
///
/// # Errors
///
/// Returns problems reading the directory, as [`compile`] would.
pub fn read_sources(root: &Path) -> Result<Vec<(String, String)>, String> {
    let (texts, _) = read_assets(root)?;
    Ok(texts
        .into_iter()
        .filter(|(rel, _)| !rel.starts_with("body/"))
        .collect())
}

/// Every text source and binary file under `root`, as
/// `(path, text)` and `(path, bytes)`, ready for [`crate::AssetSet::build_with`].
pub type Assets = (Vec<(String, String)>, Vec<(String, Vec<u8>)>);

/// Reads every asset under `root`: text sources and bodies' glTF binaries.
///
/// # Errors
///
/// Returns problems reading the directory, as [`compile`] would.
pub fn read_assets(root: &Path) -> Result<Assets, String> {
    let mut texts = Vec::new();
    let mut binaries = Vec::new();
    for (rel, path) in collect(root)? {
        if is_binary(&rel) {
            let bytes =
                std::fs::read(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
            binaries.push((rel, bytes));
        } else {
            let text = std::fs::read_to_string(&path)
                .map_err(|e| format!("read {}: {e}", path.display()))?;
            texts.push((rel, text));
        }
    }
    Ok((texts, binaries))
}

/// Reads what body `name` under `root` needs to build on its own: its RON
/// and glTF, each material its RON maps with that material's map PNGs, and
/// the text textures and palettes those use.
///
/// # Errors
///
/// Returns a problem reading or parsing one of the files.
pub fn read_body(root: &Path, name: &str) -> Result<Assets, String> {
    let read_text = |rel: &str| {
        let path = root.join(rel);
        std::fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))
    };
    let read_bytes = |rel: &str| {
        let path = root.join(rel);
        std::fs::read(&path).map_err(|e| format!("read {}: {e}", path.display()))
    };
    let parse_err = |rel: &str, e: ron::error::SpannedError| format!("{rel}: {e}");
    let mut texts = Vec::new();
    let mut binaries = Vec::new();
    let body_rel = format!("body/{name}.ron");
    let text = read_text(&body_rel)?;
    let body: crate::format::Body = ron::from_str(&text).map_err(|e| parse_err(&body_rel, e))?;
    texts.push((body_rel, text));
    let glb = format!("body/{}", body.mesh);
    binaries.push((glb.clone(), read_bytes(&glb)?));
    let materials: std::collections::BTreeSet<&String> = body.materials.values().collect();
    let mut textures = std::collections::BTreeSet::new();
    for m in materials {
        let rel = format!("material/{m}.ron");
        let text = read_text(&rel)?;
        let mat: crate::format::Material = ron::from_str(&text).map_err(|e| parse_err(&rel, e))?;
        texts.push((rel, text));
        for map in [&mat.base, &mat.surface].into_iter().flatten() {
            let rel = format!("material/{map}");
            binaries.push((rel.clone(), read_bytes(&rel)?));
        }
        textures.extend(mat.texture);
    }
    let mut palettes = std::collections::BTreeSet::new();
    for t in textures {
        let rel = format!("texture/{t}.ron");
        let text = read_text(&rel)?;
        let tex: crate::format::Texture = ron::from_str(&text).map_err(|e| parse_err(&rel, e))?;
        palettes.insert(tex.palette);
        texts.push((rel, text));
    }
    for p in palettes {
        let rel = format!("palette/{p}.ron");
        texts.push((rel.clone(), read_text(&rel)?));
    }
    Ok((texts, binaries))
}

/// Whether an asset path is a binary file: a body or static model glTF mesh,
/// or a material's map PNG.
fn is_binary(rel: &str) -> bool {
    ((rel.starts_with("body/") || rel.starts_with("model/")) && rel.ends_with(".glb"))
        || (rel.starts_with("material/") && rel.ends_with(".png"))
}

/// Whether a directory entry is an editor or system file to ignore, or a
/// plain-text note such as a map set's `SOURCES.txt` licence record.
fn ignored(name: &str) -> bool {
    name.starts_with('.') || name.ends_with('~') || name.ends_with(".swp") || name.ends_with(".txt")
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
        if name == "quest"
            || name == "dialogue"
            || name == "recipe"
            || name == "gather"
            || name == "story-catalog.ron"
        {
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
    let mut bins = Vec::new();
    for (rel, path) in files {
        if is_binary(rel) {
            let bytes = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
            bins.push((rel.clone(), bytes));
            continue;
        }
        let text =
            std::fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
        texts.push((rel.clone(), text));
    }
    let sources: Vec<(&str, &str)> = texts
        .iter()
        .map(|(p, t)| (p.as_str(), t.as_str()))
        .collect();
    let binaries: Vec<(&str, &[u8])> = bins
        .iter()
        .map(|(p, b)| (p.as_str(), b.as_slice()))
        .collect();
    let names = validate_with(&sources, &binaries).map_err(|e| e.to_string())?;
    let body_names: Vec<&String> = names
        .kinds
        .iter()
        .filter(|(kind, _)| *kind == "body")
        .flat_map(|(_, list)| list)
        .collect();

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
            "body" => "BodyId",
            "font" => "FontId",
            "kit" => "KitId",
            "building" => "BuildingId",
            _ => unreachable!("every kind in KINDS has an ID type"),
        };
        let _ = writeln!(
            code,
            "/// {kind} IDs.\n#[allow(dead_code)]\npub mod {kind} {{"
        );
        let mut event_code = String::new();
        for (i, name) in list.iter().enumerate() {
            let doc = if *kind == "skeleton" && body_names.contains(&name) {
                format!("The rig of `body/{name}.ron`")
            } else {
                format!("`{kind}/{name}.ron`")
            };
            let _ = writeln!(
                code,
                "    /// {doc}\n    pub const {}: oxel_asset::{ty} = oxel_asset::{ty}({i});",
                name.to_uppercase()
            );
            if *kind == "anim" {
                let rel = format!("anim/{name}.ron");
                let text = sources
                    .iter()
                    .find(|(path, _)| *path == rel)
                    .expect("validated animation has a source")
                    .1;
                let anim: crate::format::Anim =
                    ron::from_str(text).map_err(|e| format!("{rel}: {e}"))?;
                if !anim.events.is_empty() {
                    let events: Vec<_> = anim
                        .events
                        .iter()
                        .map(|(tick, name)| format!("({tick}, {name:?})"))
                        .collect();
                    let _ = writeln!(
                        event_code,
                        "        /// Named events for [`super::{0}`], in file order.\n        pub const {0}: &[(u32, &str)] = &[{1}];",
                        name.to_uppercase(),
                        events.join(", ")
                    );
                }
            }
        }
        if !event_code.is_empty() {
            let _ = writeln!(
                code,
                "    /// Named animation events by typed clip name.\n    pub mod events {{\n{event_code}    }}"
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
    for (rel, path) in files.iter().filter(|(rel, _)| !is_binary(rel)) {
        let _ = writeln!(
            code,
            "    ({rel:?}, include_str!({:?})),",
            path.display().to_string()
        );
    }
    let _ = writeln!(code, "];\n");
    let _ = writeln!(
        code,
        "/// Every binary asset (bodies' glTF meshes), embedded.\npub static BINARIES: &[(&str, &[u8])] = &["
    );
    for (rel, path) in files.iter().filter(|(rel, _)| is_binary(rel)) {
        let _ = writeln!(
            code,
            "    ({rel:?}, include_bytes!({:?})),",
            path.display().to_string()
        );
    }
    let _ = writeln!(code, "];\n");
    let _ = writeln!(
        code,
        "/// Builds the assets. They were validated when the game was built, so this can't fail.\n\
         pub fn asset_set() -> oxel_asset::AssetSet {{\n    \
         oxel_asset::AssetSet::build_with(SOURCES, BINARIES).expect(\"assets were validated at build time\")\n}}"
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
        assert!(
            !code.contains("pub mod events"),
            "empty events add no generated bytes"
        );
        write(
            "anim/bob.ron",
            r#"Anim(skeleton: "body", length: 4, looped: true, interp: Step, tracks: [], events: [(2, "strike")])"#,
        );
        let with_events = generate(&collect(dir.path()).expect("collect")).expect("valid events");
        assert!(with_events.contains("pub mod events"));
        assert!(
            with_events.contains("pub const BOB: &[(u32, &str)] = &[(2, \"strike\")];"),
            "{with_events}"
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
    fn bodies_embed_their_glb_and_name_their_skeleton() {
        use crate::body::tests::{Spec, glb, sources};
        let dir = tempfile::tempdir().expect("tempdir");
        let write = |rel: &str, bytes: &[u8]| {
            let p = dir.path().join(rel);
            std::fs::create_dir_all(p.parent().expect("has parent")).expect("mkdir");
            std::fs::write(p, bytes).expect("write");
        };
        for (rel, text) in sources(&[]) {
            write(rel, text.as_bytes());
        }
        write("body/w.glb", &glb(&Spec::default()));
        let code =
            generate(&collect(dir.path()).expect("collect")).unwrap_or_else(|e| panic!("{e}"));
        for want in [
            "pub mod body {",
            "pub const W: oxel_asset::BodyId = oxel_asset::BodyId(0);",
            "/// The rig of `body/w.ron`\n    pub const W: oxel_asset::SkeletonId = oxel_asset::SkeletonId(0);",
            "(\"body/w.ron\", include_str!(",
            "(\"body/w.glb\", include_bytes!(",
            "oxel_asset::AssetSet::build_with(SOURCES, BINARIES)",
        ] {
            assert!(code.contains(want), "{want}\nin\n{code}");
        }
        assert!(!code.contains("(\"body/w.glb\", include_str!("), "{code}");

        // Text-only tools see no bodies; read_assets sees them all.
        let texts = read_sources(dir.path()).expect("read");
        assert!(
            texts.iter().all(|(rel, _)| !rel.starts_with("body/")),
            "{texts:?}"
        );
        assert_eq!(texts.len(), 3);
        let (texts, bins) = read_assets(dir.path()).expect("read");
        assert_eq!(texts.len(), 4);
        let bins: Vec<&str> = bins.iter().map(|(rel, _)| rel.as_str()).collect();
        assert_eq!(bins, ["body/w.glb"]);

        std::fs::remove_file(dir.path().join("body/w.glb")).expect("rm");
        let err = generate(&collect(dir.path()).expect("collect")).expect_err("no glb");
        assert_eq!(err, "body/w.ron:2:5: mesh file \"w.glb\" doesn't exist");
    }

    #[test]
    fn a_missing_assets_directory_is_an_error() {
        let err = collect(Path::new("/nonexistent/assets")).expect_err("missing");
        assert!(err.contains("assets directory"), "{err}");
    }
}
