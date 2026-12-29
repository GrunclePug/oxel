//! Validates the assets and generates their typed IDs.

include!("src/item_names.rs");

fn main() {
    for path in ["data/melee.ron", "data/archer.ron", "data/creature.ron"] {
        println!("cargo::rerun-if-changed={path}");
        let result = std::fs::read_to_string(path)
            .map_err(|e| format!("{path}: {e}"))
            .and_then(|text| oxel_npc::hostile::Kind::parse(path, &text));
        if let Err(e) = result {
            println!("cargo::error={e}");
        }
    }
    println!("cargo::rerun-if-changed=src/item_names.rs");
    let items = definitions(oxel_asset::ModelId(0), |_, _| ());
    let items: Vec<&str> = items.iter().map(|item| item.name.as_str()).collect();
    for result in [
        oxel_asset::build::compile_with_assets("assets")
            .and_then(|set| sole_tracks(&set).map_err(|e| format!("bake sole markers: {e}"))),
        oxel_quests::build::compile("assets", Some(&items)),
        oxel_lifeskill::build::compile("assets", &items, &["hearth"]),
    ] {
        if let Err(e) = result {
            for line in e.lines() {
                println!("cargo::error={line}");
            }
        }
    }
}

fn sole_tracks(set: &oxel_asset::AssetSet) -> Result<(), Box<dyn std::error::Error>> {
    let lunge = set
        .anims
        .iter()
        .find(|clip| clip.name == "yard_wolf_lunge")
        .ok_or("missing combat lunge yard_wolf_lunge")?;
    let strikes: Vec<_> = lunge
        .events
        .iter()
        .filter(|(_, name)| name == "strike")
        .collect();
    if lunge.looped || strikes.len() != 1 || strikes[0].0.saturating_add(3) > lunge.length {
        return Err("combat lunge must be non-looping with exactly one strike and room for its three-tick damage window".into());
    }
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR")?);
    let output = generate_tracks(set, &["woman"])?;
    let target = out.join("soles.rs");
    if std::fs::read_to_string(&target).as_deref().ok() != Some(output.as_str()) {
        std::fs::write(target, output)?;
    }
    Ok(())
}

/// Generates tables indexed by the requested body order. A single body keeps
/// the original declarations; multiple bodies live in `body_N` modules.
pub fn generate_tracks(
    set: &oxel_asset::AssetSet,
    names: &[&str],
) -> Result<String, Box<dyn std::error::Error>> {
    use std::fmt::Write;
    // The stair table's frames print as `LegReach` values.
    let mut output = String::from("use oxel_core::anim_state::LegReach;\n");
    output.push_str("pub static STAIR_MOTION: oxel_core::anim_state::StairMotionMetric = oxel_core::anim_state::StairMotionMetric::new(&[\n");
    for basis in oxel_anim::bake_stair_motion() {
        writeln!(output, "{basis:?},")?;
    }
    output.push_str("]);\n");
    for (index, &name) in names.iter().enumerate() {
        if names.len() > 1 {
            writeln!(
                output,
                "pub mod body_{index} {{ use super::{{LegReach, STAIR_MOTION}};"
            )?;
        }
        let body = set
            .bodies
            .iter()
            .find(|body| body.name == name)
            .ok_or_else(|| format!("{name} body missing"))?;
        output.push_str(&oxel_anim::bake_sole_tracks(set, body)?);
        let skeleton = set
            .skeletons
            .get(usize::try_from(body.skeleton.0)?)
            .ok_or("body skeleton missing")?;
        let rig = oxel_anim::Rig::new(body.skeleton, skeleton);
        let idle = set
            .anims
            .iter()
            .position(|a| a.name == "idle" && a.skeleton == body.skeleton)
            .ok_or("idle missing")?;
        let walk = set
            .anims
            .iter()
            .position(|a| a.name == "walk" && a.skeleton == body.skeleton)
            .ok_or("walk missing")?;
        let stairs = oxel_anim::bake_stair_geometry(&rig, &set.anims[idle], &set.anims[walk], 8)?;
        writeln!(
            output,
            "pub static STAIRS: oxel_core::anim_state::StairTracks = oxel_core::anim_state::StairTracks {{ idle: oxel_asset::AnimId({idle}), walk: oxel_asset::AnimId({walk}), fade: 8, soles: SOLES, motion: &STAIR_MOTION, rest: {:?}, frames: &{:?}, start: &{:?}, stop: &{:?} }};",
            stairs.rest, stairs.frames, stairs.start, stairs.stop
        )?;
        if names.len() > 1 {
            output.push_str("}\n");
        }
    }
    Ok(output)
}
