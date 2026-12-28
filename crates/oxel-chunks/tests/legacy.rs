//! Shrink the list with each demo migration. New code uses oxel-chunks.
use std::{collections::BTreeSet, fs, path::Path};

fn legacy(text: &str) -> usize {
    let mut code = String::new();
    for line in text.lines() {
        code.extend(line.split("//").next().unwrap_or("").split_whitespace());
    }
    let direct: usize = [
        "oxel_terrain",
        "oxel_core::chunk",
        "oxel_core::Chunks",
        "ChunkCoord",
        "CHUNK_SIZE",
        "ChunkView",
        "ChunkSource",
        "SceneChunks",
        "NoChunks",
        "ChunkError",
    ]
    .iter()
    .map(|name| code.matches(name).count())
    .sum();
    let groups: usize = code
        .split("oxel_core::{")
        .skip(1)
        .map(|s| s.split('}').next().unwrap_or(""))
        .map(|s| s.matches("Chunks").count() + s.matches("chunk").count())
        .sum();
    let aliases = if code.contains("oxel_core") {
        text.lines()
            .map(|line| line.split("//").next().unwrap_or(""))
            .flat_map(|line| line.split(|c: char| !c.is_alphanumeric() && c != '_'))
            .filter(|&word| word == "Chunks")
            .count()
    } else {
        0
    };
    direct + groups + aliases
}

fn visit(root: &Path, dir: &Path, found: &mut BTreeSet<String>) {
    for entry in fs::read_dir(dir).expect("source directory") {
        let entry = entry.expect("source entry");
        let kind = entry.file_type().expect("source type");
        let path = entry.path();
        if kind.is_dir() && entry.file_name() != "target" {
            visit(root, &path, found);
        } else if kind.is_file()
            && (path.extension().is_some_and(|e| e == "rs") || entry.file_name() == "Cargo.toml")
        {
            let relative = path
                .strip_prefix(root)
                .expect("under workspace")
                .to_string_lossy()
                .replace('\\', "/");
            if relative == "crates/oxel-chunks/tests/legacy.rs" {
                continue;
            }
            let text = fs::read_to_string(path).expect("source text");
            let uses_legacy = if entry.file_name() == "Cargo.toml" {
                text.matches("oxel-terrain").count()
            } else {
                legacy(&text)
            };
            if uses_legacy != 0 {
                found.insert(format!("{relative} {uses_legacy}"));
            }
        }
    }
}

#[test]
fn no_new_core_chunks_or_terrain_imports() {
    let one = "use oxel_core::{chunk as old};";
    assert_eq!(legacy(one), 1);
    assert_eq!(legacy(&format!("{one} use oxel_terrain as land;")), 2);
    assert!(legacy("use oxel_core::{\n Chunks as Store,\n};") > 0);
    assert!(legacy("use oxel_core as engine; type C = engine::Chunks<()>;") > 0);
    assert!(legacy("use oxel_core::*; type C = Chunks<()>;") > 0);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut found = BTreeSet::new();
    for dir in ["crates", "games", "examples", "tools"] {
        visit(&root, &root.join(dir), &mut found);
    }
    let old = include_str!("legacy.txt")
        .lines()
        .map(String::from)
        .collect::<BTreeSet<_>>();
    let new = found.difference(&old).collect::<Vec<_>>();
    assert!(new.is_empty(), "use oxel-chunks for new code in {new:?}");
    let gone = old.difference(&found).collect::<Vec<_>>();
    assert!(
        gone.is_empty(),
        "remove migrated paths {gone:?} from legacy.txt"
    );
}
