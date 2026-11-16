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
    let body = set
        .bodies
        .iter()
        .find(|b| b.name == "woman")
        .ok_or("woman body missing")?;
    let skeleton = &set.skeletons[usize::try_from(body.skeleton.0)?];
    let rig = oxel_anim::Rig::new(body.skeleton, skeleton);
    let left = skeleton
        .bones
        .iter()
        .position(|b| b.name == "ball_l")
        .ok_or("ball_l missing")?;
    let right = skeleton
        .bones
        .iter()
        .position(|b| b.name == "ball_r")
        .ok_or("ball_r missing")?;
    let rest = oxel_anim::compose(&rig, &rig.rest())?;
    let heights = [rest[left].w_axis.y, rest[right].w_axis.y];
    let mut output = String::from(
        "use oxel_core::anim_state::LegReach;\npub static MOTION: oxel_core::anim_state::GroundMotionMetric = oxel_core::anim_state::GroundMotionMetric::new(&[\n",
    );
    for basis in oxel_anim::bake_ground_motion() {
        writeln!(output, "{basis:?},")?;
    }
    output.push_str("]);\npub static SOLES: &[oxel_core::anim_state::SoleTrack] = &[\n");
    for anim in &set.anims {
        // SOLES is indexed by animation ID; clips on other rigs (the
        // creatures) get an empty track, which grounding treats as unbaked.
        if anim.skeleton != body.skeleton {
            writeln!(
                output,
                "oxel_core::anim_state::SoleTrack {{ motion: None, looped: {}, rest_height: [0.0; 2], frames: &[], legs: &[] }},",
                anim.looped
            )?;
            continue;
        }
        writeln!(
            output,
            "oxel_core::anim_state::SoleTrack {{ motion: Some(&MOTION), looped: {}, rest_height: {:?}, frames: &[",
            anim.looped, heights
        )?;
        for tick in 0..=anim.length {
            let pose = oxel_anim::sample_clip(&rig, anim, f64::from(tick))?;
            let bones = oxel_anim::compose(&rig, &pose)?;
            let pair = [left, right].map(|i| bones[i].w_axis.truncate().to_array());
            writeln!(output, "{pair:?},")?;
        }
        output.push_str("], legs: &[\n");
        for tick in 0..=anim.length {
            let pose = oxel_anim::sample_clip(&rig, anim, f64::from(tick))?;
            let bones = oxel_anim::compose(&rig, &pose)?;
            output.push('[');
            for (side, ball) in ["l", "r"].into_iter().zip([left, right]) {
                let index = |name: String| {
                    skeleton
                        .bones
                        .iter()
                        .position(|b| b.name == name)
                        .ok_or("leg bone missing")
                };
                let hip = bones[index(format!("thigh_{side}"))?].w_axis.truncate();
                let knee = bones[index(format!("calf_{side}"))?].w_axis.truncate();
                let ankle = bones[index(format!("foot_{side}"))?].w_axis.truncate();
                let sole = bones[ball].w_axis.truncate();
                let length = hip.distance(knee) + knee.distance(ankle);
                let upper = hip.distance(knee);
                let flex = oxel_anim::signed_leg_flex(hip, knee, ankle);
                let axis = (knee - hip) / upper;
                let pole = if flex < 0.0 {
                    oxel_core::glam::DVec3::Z
                } else {
                    -oxel_core::glam::DVec3::Z
                };
                let (neutral, _) =
                    oxel_anim::solve_two_bone(hip, ankle, pole, upper, length - upper)
                        .ok_or("invalid leg geometry")?;
                let inactive_bias = (knee - neutral) / upper;
                writeln!(
                    output,
                    "oxel_core::anim_state::LegReach {{ hip: {:?}, ankle: {:?}, sole: {:?}, length: {length:?}, upper: {upper:?}, flex: {flex:?}, axis: {:?}, inactive_bias: {:?} }},",
                    hip.to_array(),
                    ankle.to_array(),
                    sole.to_array(),
                    axis.to_array(),
                    inactive_bias.to_array()
                )?;
            }
            output.push_str("],\n");
        }
        output.push_str("] },\n");
    }
    output.push_str("];\n");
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
    std::fs::write(
        Path::new(&std::env::var("OUT_DIR")?).join("soles.rs"),
        output,
    )?;
    Ok(())
}
