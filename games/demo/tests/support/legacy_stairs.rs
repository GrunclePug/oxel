//! Build-time exact geometry for causal stair contacts.
use oxel_anim::*;
use oxel_asset::{AnimData, SkeletonData};
use oxel_core::anim_state::LegReach;
use oxel_core::glam::DVec3;

/// Owned build output; games emit its rows as a static `StairTracks` table.
#[derive(Clone, Debug)]
pub struct StairGeometry {
    /// Constant idle leg geometry.
    pub rest: [LegReach; 2],
    /// Walking geometry excluding the repeated endpoint.
    pub frames: Vec<[LegReach; 2]>,
    /// Idle-to-walk rows, walking phase then fade elapsed.
    pub start: Vec<[LegReach; 2]>,
    /// Walk-to-idle rows, walking phase then fade elapsed.
    pub stop: Vec<[LegReach; 2]>,
}

/// Bakes composed integer-tick leg geometry, including every crossfade phase.
///
/// # Errors
/// Rejects missing leg bones, incompatible clips, nonconstant idle legs,
/// nonlooping walking clips, or zero/oversized table dimensions.
pub fn bake_stair_geometry(
    rig: &Rig,
    skeleton: &SkeletonData,
    idle: &AnimData,
    walk: &AnimData,
    fade: u32,
) -> Result<StairGeometry, AnimError> {
    if fade == 0 || fade > 60 || walk.length == 0 || walk.length > 600 || !walk.looped {
        return Err(AnimError::StairGeometry(
            "expected a looping gait of 1..600 ticks and a fade of 1..60 ticks".into(),
        ));
    }
    let mut legs = [[0; 4]; 2];
    for (indices, side) in legs.iter_mut().zip(["l", "r"]) {
        for (index, name) in indices.iter_mut().zip(["thigh", "calf", "foot", "ball"]) {
            let name = format!("{name}_{side}");
            *index = skeleton
                .bones
                .iter()
                .position(|b| b.name == name)
                .ok_or(AnimError::MissingBone(name))?;
        }
    }
    let geometry = |pose: &[BonePose]| -> Result<[LegReach; 2], AnimError> {
        let bones = compose(rig, pose)?;
        Ok(legs.map(|indices| {
            let [hip, knee, ankle, sole] = indices.map(|i| bones[i].w_axis.truncate());
            let upper = hip.distance(knee);
            let lower = knee.distance(ankle);
            let flex = signed_leg_flex(hip, knee, ankle);
            let axis = (knee - hip) / upper;
            let d = (ankle - hip).normalize();
            let b = (-DVec3::Z + d * d.z).normalize();
            let beta = oxel_core::libm::atan2(
                lower * oxel_core::libm::sin(flex),
                upper + lower * oxel_core::libm::cos(flex),
            );
            let bias = axis - d * oxel_core::libm::cos(beta) - b * oxel_core::libm::sin(beta);
            LegReach {
                hip: hip.to_array(),
                ankle: ankle.to_array(),
                sole: sole.to_array(),
                axis: axis.to_array(),
                inactive_bias: bias.to_array(),
                upper,
                length: upper + lower,
                flex,
            }
        }))
    };
    let idle_pose = sample_clip(rig, idle, 0.0)?;
    let rest = geometry(&idle_pose)?;
    for tick in 0..=idle.length {
        let other = geometry(&sample_clip(rig, idle, f64::from(tick))?)?;
        for (a, b) in rest.into_iter().zip(other) {
            let vectors = [
                (a.hip, b.hip),
                (a.ankle, b.ankle),
                (a.sole, b.sole),
                (a.axis, b.axis),
                (a.inactive_bias, b.inactive_bias),
            ];
            if vectors
                .into_iter()
                .any(|(a, b)| DVec3::from_array(a).distance(DVec3::from_array(b)) > 1e-10)
                || (a.flex - b.flex).abs() > 1e-10
                || (a.length - b.length).abs() > 1e-10
                || (a.upper - b.upper).abs() > 1e-10
            {
                return Err(AnimError::StairGeometry(
                    "idle leg geometry changes with phase".into(),
                ));
            }
        }
    }
    let mut result = StairGeometry {
        rest,
        frames: Vec::new(),
        start: Vec::new(),
        stop: Vec::new(),
    };
    for phase in 0..walk.length {
        let pose = sample_clip(rig, walk, f64::from(phase))?;
        result.frames.push(geometry(&pose)?);
        for elapsed in 0..=fade {
            let weight = f64::from(elapsed) / f64::from(fade);
            result
                .start
                .push(geometry(&crossfade(&idle_pose, &pose, weight)?)?);
            result
                .stop
                .push(geometry(&crossfade(&pose, &idle_pose, weight)?)?);
        }
    }
    Ok(result)
}
