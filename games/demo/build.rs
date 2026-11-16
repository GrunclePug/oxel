//! Validates the assets and generates their typed IDs (SPEC 5.6).

include!("src/item_names.rs");

fn main() {
    for path in ["data/melee.ron", "data/archer.ron"] {
        println!("cargo::rerun-if-changed={path}");
        let result = std::fs::read_to_string(path)
            .map_err(|e| format!("{path}: {e}"))
            .and_then(|text| oxel_core::hostile::Kind::parse(path, &text));
        if let Err(e) = result {
            println!("cargo::error={e}");
        }
    }
    println!("cargo::rerun-if-changed=src/item_names.rs");
    let items: Vec<&str> = ITEM_NAMES.iter().map(|(name, _)| *name).collect();
    if let Err(e) = oxel_asset::build::compile_with_recipes("assets", &items, &["hearth"]) {
        // Cargo fails the build and shows each line as an error.
        for line in e.lines() {
            println!("cargo::error={line}");
        }
    }
    if let Err(e) = sole_tracks() {
        println!("cargo::error=bake sole markers: {e}");
    }
}

fn sole_tracks() -> Result<(), Box<dyn std::error::Error>> {
    use std::fmt::Write;
    use std::path::Path;
    let (sources, binaries) = oxel_asset::build::read_assets(Path::new("assets"))?;
    let text: Vec<_> = sources
        .iter()
        .map(|(p, t)| (p.as_str(), t.as_str()))
        .collect();
    let bins: Vec<_> = binaries
        .iter()
        .map(|(p, b)| (p.as_str(), b.as_slice()))
        .collect();
    let set = oxel_asset::AssetSet::build_with(&text, &bins)?;
    // The stair table's frames print as `LegReach` values.
    let mut output = String::from("use oxel_core::anim_state::LegReach;\n");
    const WALKING_BODIES: &[&str] = &["woman"];
    for &name in WALKING_BODIES {
        let body = set
            .bodies
            .iter()
            .find(|body| body.name == name)
            .ok_or_else(|| format!("{name} body missing"))?;
        output.push_str(&oxel_anim::bake_sole_tracks(&set, body)?);
        let skeleton = set
            .skeletons
            .get(usize::try_from(body.skeleton.0)?)
            .ok_or("body skeleton missing")?;
        let rig = oxel_anim::Rig::new(body.skeleton, skeleton);
        let idle = set
            .anims
            .iter()
            .position(|a| a.name == "idle")
            .ok_or("idle missing")?;
        let walk = set
            .anims
            .iter()
            .position(|a| a.name == "walk")
            .ok_or("walk missing")?;
        let stairs = oxel_anim::bake_stair_geometry(&rig, &set.anims[idle], &set.anims[walk], 8)?;
        writeln!(
            output,
            "pub static STAIRS: oxel_core::anim_state::StairTracks = oxel_core::anim_state::StairTracks {{ idle: oxel_asset::AnimId({idle}), walk: oxel_asset::AnimId({walk}), fade: 8, soles: SOLES, motion: &MOTION, rest: {:?}, frames: &{:?}, start: &{:?}, stop: &{:?} }};",
            stairs.rest, stairs.frames, stairs.start, stairs.stop
        )?;
    }
    std::fs::write(
        Path::new(&std::env::var("OUT_DIR")?).join("soles.rs"),
        output,
    )?;
    Ok(())
}
