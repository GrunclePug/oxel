//! Terrain correction after clip sampling, entirely in body space.

use glam::{DQuat, DVec3};
use oxel_core::anim_state::GroundPose;

use crate::{AnimError, BonePose, Rig, compose};

/// Bakes the universal reach-surface differential field for
/// [`oxel_core::anim_state::GroundMotionMetric`]. Call from a game's build
/// script; runtime only interpolates this field and evaluates a scalar metric.
pub fn bake_ground_motion() -> Vec<[f64; 18]> {
    use oxel_core::anim_state::GroundMotionMetric as Metric;
    let axes = |pitch: f64, lateral: f64| {
        let d = DVec3::new(
            oxel_core::libm::sin(lateral),
            -oxel_core::libm::cos(lateral) * oxel_core::libm::cos(pitch),
            oxel_core::libm::cos(lateral) * oxel_core::libm::sin(pitch),
        );
        [d, (-DVec3::Z + d * d.z).normalize()]
    };
    let mut basis = Vec::with_capacity(Metric::PITCH_COUNT * Metric::LATERAL_COUNT);
    for i in 0..Metric::PITCH_COUNT {
        let pitch = Metric::PITCH_MIN
            + f64::from(u32::try_from(i).expect("pitch table index fits u32")) * Metric::STEP;
        for j in 0..Metric::LATERAL_COUNT {
            let lateral = Metric::LATERAL_MIN
                + f64::from(u32::try_from(j).expect("lateral table index fits u32")) * Metric::STEP;
            let [d, b] = axes(pitch, lateral);
            let [dp, bp] = axes(pitch + 1e-6, lateral);
            let [dm, bm] = axes(pitch - 1e-6, lateral);
            let [dl, bl] = axes(pitch, lateral + 1e-6);
            let [dr, br] = axes(pitch, lateral - 1e-6);
            let vectors = [
                d,
                b,
                (dp - dm) / 2e-6,
                (bp - bm) / 2e-6,
                (dl - dr) / 2e-6,
                (bl - br) / 2e-6,
            ];
            basis.push(std::array::from_fn(|k| vectors[k / 3][k % 3]));
        }
    }
    basis
}

/// Signed knee flex for baked leg geometry and renderer-side correction.
/// Forward bends are positive; zero is a straight leg. Degenerate segments
/// return zero. Callers provide body-space points from a valid rig.
pub fn signed_leg_flex(hip: DVec3, knee: DVec3, ankle: DVec3) -> f64 {
    let upper = hip.distance(knee);
    let lower = knee.distance(ankle);
    if upper * lower <= 1e-12 {
        return 0.0;
    }
    let direction = (ankle - hip).normalize_or_zero();
    let bend = knee - hip - direction * (knee - hip).dot(direction);
    oxel_core::libm::acos(
        ((hip.distance_squared(ankle) - upper * upper - lower * lower) / (2.0 * upper * lower))
            .clamp(-1.0, 1.0),
    ) * if bend.dot(-DVec3::Z) < 0.0 { -1.0 } else { 1.0 }
}

/// Solves a leg from `hip` toward `target`, bending toward `forward`.
/// Returns the knee and reachable ankle. The knee lies in the plane of
/// the target direction and `forward`. Unreachable targets straighten the
/// leg; targets inside the minimum reach fold it as far as its lengths allow.
/// Returns `None` for nonfinite inputs or nonpositive segment lengths.
pub fn solve_two_bone(
    hip: DVec3,
    target: DVec3,
    forward: DVec3,
    thigh: f64,
    calf: f64,
) -> Option<(DVec3, DVec3)> {
    if !hip.is_finite()
        || !target.is_finite()
        || !forward.is_finite()
        || !thigh.is_finite()
        || !calf.is_finite()
        || thigh <= 0.0
        || calf <= 0.0
    {
        return None;
    }
    let delta = target - hip;
    let distance = delta.length();
    let direction = delta.try_normalize().unwrap_or(-DVec3::Y);
    let reach = distance.clamp((thigh - calf).abs().max(1e-12), thigh + calf);
    let along =
        ((thigh * thigh + reach * reach - calf * calf) / (2.0 * reach)).clamp(-thigh, thigh);
    let height = oxel_core::libm::sqrt((thigh * thigh - along * along).max(0.0));
    let projected = forward - direction * forward.dot(direction);
    let bend = projected.try_normalize().unwrap_or_else(|| {
        let axis = if direction.x.abs() < 0.9 {
            DVec3::X
        } else {
            DVec3::Z
        };
        (axis - direction * axis.dot(direction)).normalize()
    });
    Some((
        hip + direction * along + bend * height,
        hip + direction * reach,
    ))
}

/// Applies pelvis lowering and two-bone IK to MPFB game-engine legs.
/// Contact positions name the sole under the ball bone. Foot tilt is limited
/// to 35 degrees; swing weights blend rotations back toward the sampled pose.
/// Does nothing when `ground` is absent, preserving the original palette bits.
///
/// # Errors
/// Returns an error for a pose of the wrong size, or a missing leg bone.
pub fn apply_ground(
    rig: &Rig,
    pose: &mut [BonePose],
    ground: Option<&GroundPose>,
) -> Result<(), AnimError> {
    let Some(ground) = ground else {
        return Ok(());
    };
    rig.check("the grounded pose", pose.len())?;
    let index = |name: &str| {
        rig.bones
            .iter()
            .position(|b| b.name == name)
            .ok_or_else(|| AnimError::MissingBone(name.into()))
    };
    let pelvis = index("pelvis")?;
    let original = compose(rig, pose)?;
    let lowering = ground.lowering;
    let displacement = DVec3::new(
        0.0,
        -lowering.clamp(0.0, GroundPose::MAX_LOWERING),
        ground.shape.and_then(|s| s.pelvis_z).unwrap_or(0.0),
    );
    // Imported root transforms can include scale as well as rotation.
    let displacement = rig.bones[pelvis]
        .parent
        .map(|p| original[p].inverse().transform_vector3(displacement))
        .unwrap_or(displacement);
    pose[pelvis].pos += displacement;
    for (i, (side, contact)) in ["l", "r"].into_iter().zip(ground.feet).enumerate() {
        let weight = contact.weight.clamp(0.0, 1.0);
        if weight == 0.0 && ground.shape.is_some() {
            continue;
        }
        let thigh = index(&format!("thigh_{side}"))?;
        let calf = index(&format!("calf_{side}"))?;
        let foot = index(&format!("foot_{side}"))?;
        let ball = index(&format!("ball_{side}"))?;
        let before = compose(rig, pose)?;
        let at = |i: usize| before[i].transform_point3(DVec3::ZERO);
        let hip = at(thigh);
        let knee = at(calf);
        let ankle = at(foot);
        let (_, foot_rot, _) = before[foot].to_scale_rotation_translation();
        let normal = DVec3::from_array(contact.normal)
            .try_normalize()
            .unwrap_or(DVec3::Y);
        let tilt = DQuat::from_rotation_arc(DVec3::Y, normal);
        let angle = tilt.to_axis_angle().1;
        let tilt = DQuat::IDENTITY.slerp(tilt, (35f64.to_radians() / angle.max(1e-12)).min(1.0));
        let tilt = tilt * DQuat::from_rotation_y(contact.yaw);
        let tilt = if ground.shape.is_none() {
            DQuat::IDENTITY.slerp(tilt, weight)
        } else {
            tilt
        };
        let adjustment = ground.shape.map(|shape| shape.angles[i]);
        if !ground.shape.is_some_and(|s| s.canonical)
            && adjustment.is_some_and(|a| a.iter().all(|v| v.abs() < 1e-14))
            && tilt == DQuat::IDENTITY
        {
            continue;
        }
        let sole_offset = at(ball) - ankle;
        let sole = DVec3::from_array(contact.sole)
            .with_y(contact.sole[1] + original[ball].w_axis.y - contact.authored_height);
        let upper = (knee - hip).length();
        let lower = (ankle - knee).length();
        let (target, pole) = if let Some([pitch, lateral, flex]) = adjustment {
            let base = ankle - hip;
            let theta = oxel_core::libm::atan2(base.z, -base.y) + pitch;
            let phi = oxel_core::libm::asin((base.x / base.length()).clamp(-1.0, 1.0)) + lateral;
            let angle = (signed_leg_flex(hip, knee, ankle) + flex)
                .clamp(-std::f64::consts::PI, std::f64::consts::PI);
            let radius = oxel_core::libm::sqrt(
                (upper * upper + lower * lower + 2.0 * upper * lower * oxel_core::libm::cos(angle))
                    .max(0.0),
            );
            let direction = DVec3::new(
                oxel_core::libm::sin(phi),
                -oxel_core::libm::cos(phi) * oxel_core::libm::cos(theta),
                oxel_core::libm::cos(phi) * oxel_core::libm::sin(theta),
            );
            (
                hip + direction * radius,
                if angle < 0.0 { DVec3::Z } else { -DVec3::Z },
            )
        } else {
            // Blend the end effector before solving. Blending complete solved
            // rotations can swing the knee abruptly while lifting a foot.
            (
                original[foot]
                    .w_axis
                    .truncate()
                    .lerp(sole - tilt * sole_offset, weight),
                -DVec3::Z,
            )
        };
        let Some((new_knee, new_ankle)) = solve_two_bone(hip, target, pole, upper, lower) else {
            continue;
        };
        rotate_bone(rig, pose, thigh, knee - hip, new_knee - hip, 1.0)?;
        let now = compose(rig, pose)?;
        let knee = now[calf].transform_point3(DVec3::ZERO);
        let ankle = now[foot].transform_point3(DVec3::ZERO);
        rotate_bone(rig, pose, calf, ankle - knee, new_ankle - knee, 1.0)?;
        let now = compose(rig, pose)?;
        let parent = rig.bones[foot]
            .parent
            .map(|p| now[p].to_scale_rotation_translation().1)
            .unwrap_or(DQuat::IDENTITY);
        let desired = parent.inverse() * tilt * foot_rot;
        pose[foot].rot = desired;
    }
    Ok(())
}

fn rotate_bone(
    rig: &Rig,
    pose: &mut [BonePose],
    bone: usize,
    from: DVec3,
    to: DVec3,
    weight: f64,
) -> Result<(), AnimError> {
    let Some(from) = from.try_normalize() else {
        return Ok(());
    };
    let Some(to) = to.try_normalize() else {
        return Ok(());
    };
    let matrices = compose(rig, pose)?;
    let parent = rig.bones[bone]
        .parent
        .map(|p| matrices[p].to_scale_rotation_translation().1)
        .unwrap_or(DQuat::IDENTITY);
    let delta = parent.inverse() * DQuat::from_rotation_arc(from, to) * parent;
    pose[bone].rot = pose[bone]
        .rot
        .slerp(delta * pose[bone].rot, weight)
        .normalize();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn baked_metric_measures_bending_and_inactive_plane_bias() {
        use oxel_core::anim_state::{GroundMotion, GroundMotionMetric};
        let basis = Box::leak(bake_ground_motion().into_boxed_slice());
        let metric = GroundMotionMetric::new(basis);
        let old = GroundMotion {
            upper: 1.0,
            authored_axis: [0.0, -1.0, 0.0],
            ..Default::default()
        };
        let mut new = old;
        new.angles[2] = 0.05;
        let expected = 2.0 * oxel_core::libm::sin(0.025);
        assert!((metric.distance(old, new).unwrap() - expected).abs() < 1e-8);
        let biased = GroundMotion {
            authored_axis: [0.01, -1.0, 0.0],
            inactive_bias: [0.01, 0.0, 0.0],
            ..old
        };
        let active = GroundMotion {
            inactive_bias: [0.0; 3],
            ..biased
        };
        assert!((metric.distance(biased, active).unwrap() - 0.01).abs() < 1e-10);
        new.angles[0] = 2.0;
        assert!(metric.distance(old, new).is_none());
        new.angles[0] = f64::NAN;
        assert!(metric.distance(old, new).is_none());
    }

    #[test]
    fn reaches_targets_in_forward_plane_for_body_sizes() {
        for height in [1.4, 1.8, 2.1] {
            for target in [DVec3::new(0.0, -0.6, 0.1), DVec3::new(0.1, -0.5, -0.2)] {
                let upper = height * 0.25;
                let lower = height * 0.24;
                let (knee, ankle) =
                    solve_two_bone(DVec3::ZERO, target, -DVec3::Z, upper, lower).unwrap();
                assert!((ankle - target).length() < 0.001);
                assert!((knee.length() - upper).abs() < 1e-10);
                assert!(((ankle - knee).length() - lower).abs() < 1e-10);
                let normal = target.cross(-DVec3::Z).normalize();
                assert!(knee.dot(normal).abs() < 1e-10);
                let forward =
                    -DVec3::Z - target * (-DVec3::Z).dot(target) / target.length_squared();
                assert!(knee.dot(forward) > 0.0);
            }
        }
    }

    #[test]
    fn out_of_reach_is_straight_and_finite() {
        let target = DVec3::new(1.0, -3.0, 0.5);
        let (knee, ankle) = solve_two_bone(DVec3::ZERO, target, -DVec3::Z, 0.4, 0.35).unwrap();
        assert!((ankle - target.normalize() * 0.75).length() < 1e-10);
        assert!((knee - target.normalize() * 0.4).length() < 1e-8);
        for target in [DVec3::ZERO, DVec3::Y, -DVec3::Z] {
            let (knee, ankle) = solve_two_bone(DVec3::ZERO, target, -DVec3::Z, 0.4, 0.4).unwrap();
            assert!(knee.is_finite() && ankle.is_finite());
        }
        assert!(solve_two_bone(DVec3::ZERO, target, -DVec3::Z, 0.0, 0.4).is_none());
    }

    #[test]
    fn pelvis_uses_lower_foot_and_limit() {
        for (heights, want) in [
            ([0.0, 0.1], 0.0),
            ([-0.12, 0.08], 0.12),
            ([0.0, -0.2], 0.2),
            ([-0.8, -0.4], 0.6),
        ] {
            assert_eq!(GroundPose::required_lowering(heights), want);
        }
    }
}
