//! Exercises the same generator used by the demo build script.
#[expect(
    dead_code,
    reason = "build script entry points are unused in this harness"
)]
#[path = "../build.rs"]
mod build;
#[path = "../../../crates/oxel-physics/tests/support/legacy_motion.rs"]
#[expect(dead_code, reason = "this harness only uses the reference bake")]
mod legacy_motion;
#[path = "../../../crates/oxel-physics/tests/support/legacy_motion_bake.rs"]
mod legacy_motion_bake;
#[path = "../../../crates/oxel-physics/tests/support/legacy_sole_emitter.rs"]
mod legacy_sole_emitter;
#[path = "support/legacy_stairs.rs"]
mod legacy_stairs;
use legacy_motion_bake::bake_ground_motion;
use oxel_anim::{Rig, compose, sample_clip, signed_leg_flex, solve_two_bone};

#[test]
fn seven_distinct_rigs_generate_scoped_tables() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let (sources, binaries) = oxel_asset::build::read_assets(&root).unwrap();
    let text: Vec<_> = sources
        .iter()
        .map(|(p, t)| (p.as_str(), t.as_str()))
        .collect();
    let bins: Vec<_> = binaries
        .iter()
        .map(|(p, b)| (p.as_str(), b.as_slice()))
        .collect();
    let mut set = oxel_asset::AssetSet::build_with(&text, &bins).unwrap();
    let single = build::generate_tracks(&set, &["woman"]).unwrap();
    let stair_start = single.find("pub static STAIRS:").unwrap();
    assert_eq!(
        single[stair_start..].replace("&STAIR_MOTION", "&MOTION"),
        include_str!("fixtures/legacy-grounding/stairs-table.txt")
    );
    let template = set
        .bodies
        .iter()
        .find(|b| b.name == "woman")
        .unwrap()
        .clone();
    let skeleton = set.skeletons[usize::try_from(template.skeleton.0).unwrap()].clone();
    let clips: Vec<_> = set
        .anims
        .iter()
        .filter(|a| a.skeleton == template.skeleton)
        .cloned()
        .collect();
    let names: Vec<_> = (0..7).map(|i| format!("walker_{i}")).collect();
    for (i, name) in names.iter().enumerate() {
        let scale = 0.7 + f32::from(u16::try_from(i).unwrap()) * 0.1;
        let id = oxel_asset::SkeletonId(u32::try_from(set.skeletons.len()).unwrap());
        let mut rig = skeleton.clone();
        rig.name = name.clone();
        for bone in &mut rig.bones {
            bone.rest.pos = bone.rest.pos.map(|v| v * scale);
        }
        set.skeletons.push(rig);
        let mut body = template.clone();
        body.name = name.clone();
        body.skeleton = id;
        set.bodies.push(body);
        for clip in &clips {
            let mut clip = clip.clone();
            clip.skeleton = id;
            for track in &mut clip.tracks {
                for key in &mut track.pos {
                    key.value = key.value.map(|v| v * scale);
                }
            }
            set.anims.push(clip);
        }
    }
    let refs: Vec<_> = names.iter().map(String::as_str).collect();
    let output = build::generate_tracks(&set, &refs).unwrap();
    let mut expected = String::from("use oxel_core::anim_state::LegReach;\n");
    for (i, name) in refs.iter().enumerate() {
        let single = build::generate_tracks(&set, &[*name]).unwrap();
        let payload = single
            .strip_prefix("use oxel_core::anim_state::LegReach;\n")
            .unwrap();
        expected.push_str(&format!(
            "pub mod body_{i} {{ use super::LegReach;\n{payload}}}\n"
        ));
        let body = set.bodies.iter().find(|b| b.name == *name).unwrap();
        assert!(payload.contains(&oxel_anim::bake_sole_tracks(&set, body).unwrap()));
        assert!(payload.contains(&sole_payload(
            &legacy_sole_emitter::bake_sole_tracks(&set, body).unwrap()
        )));
        let rig = oxel_anim::Rig::new(
            body.skeleton,
            &set.skeletons[usize::try_from(body.skeleton.0).unwrap()],
        );
        let idle = set
            .anims
            .iter()
            .find(|a| a.skeleton == body.skeleton && a.name == "idle")
            .unwrap();
        let walk = set
            .anims
            .iter()
            .find(|a| a.skeleton == body.skeleton && a.name == "walk")
            .unwrap();
        let stairs = legacy_stairs::bake_stair_geometry(
            &rig,
            &set.skeletons[usize::try_from(body.skeleton.0).unwrap()],
            idle,
            walk,
            8,
        )
        .unwrap();
        assert!(payload.contains(&format!(
            "idle: oxel_asset::AnimId({}), walk: oxel_asset::AnimId({}), fade: 8, soles: SOLES, motion: &STAIR_MOTION, rest: {:?}, frames: &{:?}, start: &{:?}, stop: &{:?}",
            set.anims.iter().position(|a| std::ptr::eq(a, idle)).unwrap(),
            set.anims.iter().position(|a| std::ptr::eq(a, walk)).unwrap(),
            stairs.rest, stairs.frames, stairs.start, stairs.stop
        )));
    }
    assert_eq!(output, expected);
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("tables.rs");
    std::fs::write(&source, output).unwrap();
    let deps = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    let libraries = |name| {
        let prefix = format!("lib{name}-");
        std::fs::read_dir(&deps)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| {
                p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with(&prefix)
                    && p.extension().is_some_and(|x| x == "rlib")
            })
            .collect::<Vec<_>>()
    };
    // Cargo can leave several feature builds in deps. Find a compatible pair;
    // an arbitrary first rlib may refer to another build of the asset crate.
    let mut errors = Vec::new();
    for core in libraries("oxel_core") {
        for asset in libraries("oxel_asset") {
            let result = std::process::Command::new("rustc")
                .arg("--edition=2024")
                .arg("--crate-type=lib")
                .arg("--emit=metadata")
                .arg(&source)
                .arg("--out-dir")
                .arg(directory.path())
                .arg("-L")
                .arg(format!("dependency={}", deps.display()))
                .arg("--extern")
                .arg(format!("oxel_core={}", core.display()))
                .arg("--extern")
                .arg(format!("oxel_asset={}", asset.display()))
                .output()
                .unwrap();
            if result.status.success() {
                return;
            }
            errors.push(String::from_utf8_lossy(&result.stderr).into_owned());
        }
    }
    panic!("no compatible generated table compilation: {errors:?}");
}

fn sole_payload(original: &str) -> String {
    let start = original.find("pub static SOLES:").unwrap();
    original[start..]
        .replace("motion: None, ", "")
        .replace("motion: Some(&MOTION), ", "")
}
