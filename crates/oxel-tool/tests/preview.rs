//! Tests of `oxel preview` on lavapipe: goldens of the demo's assets (an asset
//! change that alters its look shows up as an image diff), and edge cases.
//! Run with `OXEL_BLESS=1` (`make golden`) to rewrite the goldens.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use oxel_render::{Image, Tolerance, check_golden};

fn manifest() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn demo_assets() -> PathBuf {
    manifest().join("../../games/demo/assets")
}

fn preview(assets: &Path, asset: &str, out: &Path, extra: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_oxel"))
        .args([
            "preview",
            "--adapter",
            "software",
            "--scale",
            "1",
            "--assets",
        ])
        .arg(assets)
        .arg(asset)
        .arg("--out")
        .arg(out)
        .args(extra)
        .output()
        .expect("run oxel")
}

#[test]
fn previews_match_goldens() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut failures = Vec::new();
    let assets = [
        "model/column",
        "model/crate",
        "model/barrel",
        "model/lamp_post",
        "model/boulder",
        "texture/cloth",
        "material/slate",
        "material/tiles",
        "material/oak",
        "material/brass",
        "material/glow",
        "body/woman",
    ];
    for asset in assets {
        let name = asset.replace('/', "-");
        let out = dir.path().join(format!("{name}.png"));
        let run = preview(&demo_assets(), asset, &out, &[]);
        assert!(
            run.status.success(),
            "{asset}: {}",
            String::from_utf8_lossy(&run.stderr)
        );
        let image = Image::read_png(&out).expect("preview written");
        let golden = manifest().join(format!("tests/golden/preview-{name}.png"));
        if let Err(e) = check_golden(&golden, &image, Tolerance::default()) {
            failures.push(e);
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A small looping test animation on the woman's rig: her left arm swings
/// up and back while her right knee lifts and bends, over 24 ticks.
const WAVE: &str = r#"Anim(
    skeleton: "woman",
    length: 24,
    looped: true,
    interp: Linear,
    tracks: [
        (bone: "upperarm_l", rot: [(0, (0.0, 0.0, 50.0)), (12, (0.0, 0.0, 120.0)), (24, (0.0, 0.0, 50.0))]),
        (bone: "thigh_r", rot: [(0, (0.0, 0.0, 0.0)), (12, (0.0, 45.0, 0.0)), (24, (0.0, 0.0, 0.0))]),
        (bone: "calf_r", rot: [(0, (0.0, 0.0, 0.0)), (12, (0.0, -70.0, 0.0)), (24, (0.0, 0.0, 0.0))]),
    ],
)"#;

/// The test animation's strip on the demo's woman matches its golden: a
/// change to posing, the strip's ticks or its labels shows up as a diff.
#[test]
fn animation_strip_matches_golden() {
    let assets = edge_assets();
    let out = tempfile::tempdir().expect("tempdir");
    let file = out.path().join("anim-wave.png");
    let run = preview(assets.path(), "anim/wave", &file, &[]);
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let image = Image::read_png(&file).expect("preview written");
    // Eight frames, three ticks apart: a cycle of 24 ticks.
    assert_eq!(image.width, 8 * 96 + 7 * 6);
    let golden = manifest().join("tests/golden/preview-anim-wave.png");
    check_golden(&golden, &image, Tolerance::default()).unwrap_or_else(|e| panic!("{e}"));
}

/// The demo's assets plus test assets, in a temporary directory.
fn edge_assets() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    for kind in [
        "palette", "texture", "material", "model", "skeleton", "anim", "body",
    ] {
        std::fs::create_dir_all(dir.path().join(kind)).expect("mkdir");
        // The demo need not have every kind (it has no hand-written skeleton).
        let entries = match std::fs::read_dir(demo_assets().join(kind)) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => panic!("read {kind}: {e}"),
        };
        for entry in entries {
            let entry = entry.expect("entry");
            std::fs::copy(entry.path(), dir.path().join(kind).join(entry.file_name()))
                .expect("copy");
        }
    }
    let write = |rel: &str, text: &str| std::fs::write(dir.path().join(rel), text).expect("write");
    write("anim/wave.ron", WAVE);
    // A hand-written skeleton that no body is rigged to, and an animation on it.
    write(
        "skeleton/stick.ron",
        r#"Skeleton(bones: [(name: "root"), (name: "hips", parent: "root", at: (pos: (0.0, 0.9, 0.0)))])"#,
    );
    write(
        "anim/stick_bob.ron",
        r#"Anim(skeleton: "stick", length: 4, looped: true, interp: Step, tracks: [(bone: "hips", pos: [(0, (0.0, 0.0, 0.0)), (4, (0.0, 0.0, 0.0))])])"#,
    );
    // Levels whose thresholds are close together and above the turntable size.
    write(
        "model/hilod.ron",
        r#"Model(parts: [
            (name: "base", shape: Box(size: (1.0, 0.2, 1.0)), material: { "*": "oak" }),
            (name: "ball", shape: Sphere(radius: 0.4, sides: 12, rings: 8), material: { "*": "brass" }, at: (pos: (0.0, 0.6, 0.0))),
        ], lod: [(below_px: 150, drop: ["ball"]), (below_px: 40), (below_px: 38, cull: true), (below_px: 1.05)])"#,
    );
    write(
        "model/tiny.ron",
        r#"Model(parts: [(name: "b", shape: Box(size: (0.02, 0.02, 0.02)), material: { "*": "brass" })])"#,
    );
    write(
        "model/hid.ron",
        r#"Model(parts: [(name: "b", shape: Box(size: (1.0, 1.0, 1.0)), material: { "*": "brass" }, hidden: true)])"#,
    );
    let grate_rows: String = (0..8)
        .map(|y| {
            if y % 2 == 0 {
                "        ########################--------\n"
            } else {
                "        #-#-#-#-#-#-#-#-#-#-#-#-#-#-#-#-\n"
            }
        })
        .collect();
    write(
        "texture/grate.ron",
        &format!(
            "Texture(palette: \"demo\", keys: [('#', \"brass_1\")], transparent: Some('-'), rows: r#\"\n{grate_rows}    \"#)"
        ),
    );
    dir
}

#[test]
fn edge_cases_render_or_fail_cleanly() {
    let assets = edge_assets();
    let out = tempfile::tempdir().expect("tempdir");
    for asset in ["model/hilod", "model/tiny", "texture/grate"] {
        let file = out.path().join(asset.replace('/', "-") + ".png");
        let run = preview(assets.path(), asset, &file, &[]);
        assert!(
            run.status.success(),
            "{asset}: {}",
            String::from_utf8_lossy(&run.stderr)
        );
        let img = Image::read_png(&file).expect("written");
        assert!(
            img.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255),
            "{asset}: holes in the sheet"
        );
    }
    let cases: &[(&str, &[&str], &str)] = &[
        ("model/hid", &[], "draws nothing at full detail"),
        ("model/nope", &[], "has no model/nope.ron"),
        ("lamp_post", &[], "<kind>/<name>"),
        ("palette/demo", &[], "can't preview"),
        (
            "anim/stick_bob",
            &[],
            "a hand-written skeleton that no body is rigged to",
        ),
        ("anim/nope", &[], "has no anim/nope.ron"),
        ("body/nope", &[], "has no body/nope.ron"),
        ("model/crate", &["--size", "30000"], "30000"),
        ("model/crate", &["--size", "33"], "even"),
    ];
    for &(asset, extra, want) in cases {
        let run = preview(assets.path(), asset, &out.path().join("x.png"), extra);
        assert!(!run.status.success(), "{asset} {extra:?} succeeded");
        let err = String::from_utf8_lossy(&run.stderr);
        assert!(err.contains(want), "{asset} {extra:?}: {err}");
    }
    std::fs::write(
        assets.path().join("model/preview_cube.ron"),
        "Model(parts: [])",
    )
    .expect("write");
    let run = preview(assets.path(), "model/crate", &out.path().join("x.png"), &[]);
    assert!(String::from_utf8_lossy(&run.stderr).contains("reserved"));
}
