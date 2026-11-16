//! Build-time humanoid sole and reach tracks.

/// Generates Rust source declaring `SOLES`, indexed by animation ID.
/// Clips on other skeletons receive empty tracks. The body must have the
/// MPFB thigh, calf, foot and ball bones on both sides.
///
/// # Errors
/// Returns an error for an invalid skeleton, missing bones or degenerate legs.
pub fn bake_sole_tracks(
    set: &oxel_asset::AssetSet,
    body: &oxel_asset::BodyData,
) -> Result<String, Box<dyn std::error::Error>> {
    use std::fmt::Write;
    let skeleton = set
        .skeletons
        .get(usize::try_from(body.skeleton.0)?)
        .ok_or("body skeleton missing")?;
    let rig = crate::Rig::new(body.skeleton, skeleton);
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
    let rest = crate::compose(&rig, &rig.rest())?;
    let heights = [rest[left].w_axis.y, rest[right].w_axis.y];
    let mut output = String::from(
        "pub static MOTION: oxel_core::anim_state::GroundMotionMetric = oxel_core::anim_state::GroundMotionMetric::new(&[\n",
    );
    for basis in crate::bake_ground_motion() {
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
            let pose = crate::sample_clip(&rig, anim, f64::from(tick))?;
            let bones = crate::compose(&rig, &pose)?;
            let pair = [left, right].map(|i| bones[i].w_axis.truncate().to_array());
            writeln!(output, "{pair:?},")?;
        }
        output.push_str("], legs: &[\n");
        for tick in 0..=anim.length {
            let pose = crate::sample_clip(&rig, anim, f64::from(tick))?;
            let bones = crate::compose(&rig, &pose)?;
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
                let flex = crate::signed_leg_flex(hip, knee, ankle);
                let axis = (knee - hip) / upper;
                let pole = if flex < 0.0 {
                    oxel_core::glam::DVec3::Z
                } else {
                    -oxel_core::glam::DVec3::Z
                };
                let (neutral, _) = crate::solve_two_bone(hip, ankle, pole, upper, length - upper)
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
    Ok(output)
}
