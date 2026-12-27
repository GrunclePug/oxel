//! Each line in data/imports.txt names a package and the engine crates it may use.
//! Include optional, target-specific and build dependencies. Rigs in dev-dependencies
//! may put together whatever they need.
use proc_macro2::{TokenStream, TokenTree};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Deserialize)]
struct Workspace {
    packages: Vec<Package>,
}
#[derive(Deserialize)]
struct Package {
    name: String,
    manifest_path: PathBuf,
    features: BTreeMap<String, Vec<String>>,
    dependencies: Vec<Dependency>,
}
#[derive(Deserialize)]
struct Dependency {
    name: String,
    kind: Option<String>,
    optional: bool,
}

impl Package {
    fn imports(&self) -> impl Iterator<Item = &Dependency> {
        self.dependencies
            .iter()
            .filter(|d| d.kind.as_deref() != Some("dev"))
    }
}

fn sources(dir: &Path, visit: &mut impl FnMut(&Path, &str)) {
    for entry in fs::read_dir(dir).expect("read package directory") {
        let entry = entry.expect("read package entry");
        let path = entry.path();
        if entry.file_type().expect("file type").is_dir() {
            sources(&path, visit);
        } else if let Some("rs" | "wgsl") = path.extension().and_then(|s| s.to_str()) {
            let source = fs::read_to_string(&path).expect("read source");
            visit(&path, &source);
        }
    }
}

// Core also exports these at the crate root. Check identifiers, including in
// grouped imports and aliases, without counting comments and quoted examples.
const OLD: &[&str] = &[
    "CHUNK_SIZE",
    "CellKey",
    "ChunkCoord",
    "ChunkSource",
    "ChunkView",
    "ChunkError",
    "SceneChunks",
    "NoChunks",
    "Chunks",
    "oxel_terrain",
];
fn uses_old_chunks(tokens: TokenStream) -> bool {
    tokens.into_iter().any(|token| match token {
        TokenTree::Group(group) => uses_old_chunks(group.stream()),
        TokenTree::Ident(id) => OLD.iter().any(|name| id == *name),
        _ => false,
    })
}

// No new source files, including tests, may adopt the retired loader.
// The old terrain crate must also lose its manifest edges, including dev ones.
fn retiring(packages: &[Package]) {
    let mut callers = BTreeSet::new();
    for p in packages {
        let mut entries = BTreeSet::new();
        for dep in p.dependencies.iter().filter(|d| d.name == "oxel-terrain") {
            let kind = if dep.optional {
                "optional"
            } else {
                dep.kind.as_deref().unwrap_or("normal")
            };
            entries.insert(format!("terrain-{kind}"));
        }
        if p.name == "oxel-core"
            || !entries.is_empty()
            || p.dependencies.iter().any(|d| d.name == "oxel-core")
        {
            let dir = p.manifest_path.parent().expect("manifest directory");
            sources(dir, &mut |path, text| {
                if path.extension().is_some_and(|ext| ext == "rs")
                    && OLD.iter().any(|name| text.contains(name))
                    && uses_old_chunks(text.parse().expect("Rust tokens"))
                {
                    let file = path.strip_prefix(dir).expect("relative path");
                    entries.insert(file.to_string_lossy().replace('\\', "/"));
                }
            });
        }
        if !entries.is_empty() {
            let name = p.name.trim_start_matches("oxel-");
            callers.insert(format!(
                "{name} {}",
                entries.into_iter().collect::<Vec<_>>().join(" ")
            ));
        }
    }
    let old = include_str!("../data/legacy-chunks.txt");
    assert_eq!(
        callers,
        old.lines().map(str::to_owned).collect(),
        "retire old chunk callers"
    );
}

/// Count all source shipped by each imported package once, including examples
/// and tests. These are package sizes, not linked code or runtime memory.
/// The budget leaves room for ordinary work, and follows down once a fifth of it is unused.
fn footprints(all: &[Package]) {
    let packages: BTreeMap<_, _> = all.iter().map(|p| (p.name.as_str(), p)).collect();
    let mut sizes = BTreeMap::new();
    let mut off = Vec::new();
    for (root, crates, budget) in [
        ("oxel-ground", 10, 165_000),
        ("oxel-sky", 3, 42_000),
        ("oxel-boat", 12, 180_000),
        ("oxel-walker", 11, 178_000),
        ("oxel-plants", 11, 186_000),
    ] {
        let mut pending = vec![root];
        let mut seen = BTreeSet::new();
        let mut total = 0;
        while let Some(name) = pending.pop() {
            if !seen.insert(name) {
                continue;
            }
            let package = packages[name];
            // None of these imports enables optional features today. Refuse to
            // silently undercount if a package starts enabling them.
            assert!(
                package.features.get("default").is_none_or(Vec::is_empty),
                "account for default features of {name}"
            );
            total += *sizes.entry(name).or_insert_with(|| {
                let dir = package.manifest_path.parent().expect("manifest directory");
                let mut count = 0;
                sources(dir, &mut |_, source| count += source.lines().count());
                count
            });
            for dep in package.imports() {
                if !dep.optional && packages.contains_key(dep.name.as_str()) {
                    pending.push(&dep.name);
                }
            }
        }
        if seen.len() != crates || total > budget || total * 5 < budget * 4 {
            off.push(format!(
                "{root}: {} crates with {total} lines, {crates} with {budget} allowed. {seen:?}",
                seen.len()
            ));
        }
    }
    assert!(
        off.is_empty(),
        "Import less, or shrink the budget with the imports.\n{}",
        off.join("\n")
    );
}

// New engine packages (including chunks, net and server) start headless.
fn client(name: &str) -> bool {
    if let Some(engine) = name.strip_prefix("oxel-") {
        return engine.ends_with("-render")
            || engine.ends_with("-audio")
            || engine.ends_with("-sound")
            || matches!(engine, "app" | "lab" | "demo" | "tool" | "experimental")
            || matches!(engine, "render" | "gpu" | "ui" | "window")
            || matches!(engine, "audio" | "sound");
    }
    matches!(
        name,
        "wgpu" | "wgpu-core" | "wgpu-hal" | "wgpu-types" | "ash"
    ) || matches!(name, "winit" | "raw-window-handle" | "sdl2")
        || matches!(name, "egui" | "egui-wgpu" | "egui-winit")
        || matches!(name, "cpal" | "alsa" | "rodio" | "kira")
}

fn cargo(command: &mut Command) -> String {
    let output = command
        .args(["--offline", "--locked"])
        .output()
        .expect("run Cargo");
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{errors}");
    String::from_utf8(output.stdout).expect("Cargo output")
}

fn check(packages: &[Package]) {
    let mut edges = BTreeSet::new();
    let mut exceptions = BTreeSet::new();
    let mut tree = Command::new(env!("CARGO"));
    tree.args(["tree", "--prefix", "none", "--edges", "normal,build"]);
    for package in packages {
        let name = package.name.strip_prefix("oxel-").expect("engine package");
        let headless = !client(&package.name);
        if headless {
            tree.args(["-p", &package.name]);
        }
        let mut imports = vec![name];
        for dep in package.imports() {
            match (name, dep.name.as_str()) {
                // Retire with the pickup and last vehicle-specific contact.
                ("ground" | "bodies", "oxel-vehicle") => {
                    exceptions.insert(format!("{name} vehicle"));
                }
                // The walker may declare draw, but no simulation may enable it.
                ("walker", "oxel-ground-render" | "wgpu") if dep.optional => {
                    exceptions.insert(format!("{name} {}", dep.name));
                }
                (_, target) => {
                    assert!(!headless || !client(target), "{name} requires {target}");
                    if let Some(other) = target.strip_prefix("oxel-") {
                        imports.push(other);
                    }
                }
            }
        }
        imports[1..].sort_unstable();
        imports.dedup();
        edges.insert(imports.join(" "));
    }
    let map = include_str!("../data/imports.txt");
    let allowed = map.lines().map(str::to_owned).collect();
    assert_eq!(edges, allowed, "review added and retired imports");
    let expected = [
        "bodies vehicle",
        "ground vehicle",
        "walker oxel-ground-render",
        "walker wgpu",
    ];
    let remaining = expected.map(str::to_owned).into();
    assert_eq!(exceptions, remaining, "remove retired exceptions");

    // Resolve these roots together, without feature requests from either game.
    for name in cargo(&mut tree)
        .lines()
        .filter_map(|line| line.split_whitespace().next())
    {
        assert!(!client(name), "simulation dependency tree requires {name}");
    }
}

#[test]
fn engine_boundaries() {
    let json =
        cargo(Command::new(env!("CARGO")).args(["metadata", "--no-deps", "--format-version", "1"]));
    let Workspace { packages } = serde_json::from_str(&json).expect("workspace metadata");
    retiring(&packages);
    footprints(&packages);
    check(&packages);
}

#[test]
fn devices_are_client_only() {
    assert!(["wgpu", "winit", "cpal"].into_iter().all(client));
    assert!(!client("oxel-server"));
}

#[test]
#[should_panic(expected = "soil requires oxel-audio")]
fn even_an_allowed_engine_edge_must_be_headless() {
    let soil = r#"{
        "name":"oxel-soil","manifest_path":"","features":{},
        "dependencies":[{"name":"oxel-audio","optional":true}]
    }"#;
    check(&[serde_json::from_str(soil).expect("example")]);
}

#[test]
fn legacy_imports_include_aliases_but_skip_examples_in_comments() {
    let imports = "use oxel_core::{ChunkSource as Loader, Time};";
    let docs = "/// ChunkSource\nconst NAME: &str = \"oxel_terrain\";";
    assert!(uses_old_chunks(imports.parse().expect("imports")));
    assert!(!uses_old_chunks(docs.parse().expect("docs")));
}
