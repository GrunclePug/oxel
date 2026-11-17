//! Physics-free precision audit and independent exact-rig recovery reference.
use oxel_anim::{Rig, apply_ground, compose, sample_state, signed_leg_flex, solve_two_bone};
use oxel_core::anim_state::{GroundPose, LegReach, sample_reach, sample_soles};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{AnimState, Clip, Tick, libm};
use oxel_demo::{assets, sole_markers};
use oxel_physics::{HitFilter, Physics};
use serde::{Deserialize, Serialize};

#[path = "../../../crates/oxel-physics/tests/support/legacy_motion.rs"]
#[expect(
    dead_code,
    reason = "this harness uses a subset of the preserved certificate API"
)]
mod legacy_motion;
#[path = "../../../crates/oxel-physics/tests/support/legacy_motion_bake.rs"]
mod legacy_motion_bake;
#[path = "grounding/reach_blend.rs"]
mod reach_blend;
#[path = "grounding/recovery_qp.rs"]
mod recovery_qp;
#[path = "grounding/recovery_reference.rs"]
mod recovery_reference;

fn asset_set() -> &'static oxel_asset::AssetSet {
    static SET: std::sync::OnceLock<oxel_asset::AssetSet> = std::sync::OnceLock::new();
    SET.get_or_init(assets::asset_set)
}

fn recorded_frames(offset: u32) -> Vec<Frame> {
    let text = match offset {
        23 => include_str!("fixtures/grounding-cancellation-k23.ron"),
        27 => include_str!("fixtures/grounding-cancellation-k27.ron"),
        _ => panic!("only the recorded k23/k27 fixtures exist"),
    };
    ron::from_str(text).unwrap()
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Frame {
    tick: u32,
    state: AnimState,
    ground: Option<GroundPose>,
    facing: f64,
    origin: DVec3,
    residual: Option<(f64, f64, bool)>,
}

fn exact_legs(indices: [[usize; 4]; 2], original: &[oxel_core::glam::DMat4]) -> [LegReach; 2] {
    indices.map(|indices| {
        let at = |index: usize| original[indices[index]].w_axis.truncate();
        let hip = at(0);
        let knee = at(1);
        let ankle = at(2);
        let upper = hip.distance(knee);
        let length = upper + knee.distance(ankle);
        let flex = signed_leg_flex(hip, knee, ankle);
        let (neutral, _) = solve_two_bone(
            hip,
            ankle,
            if flex < 0.0 { DVec3::Z } else { -DVec3::Z },
            upper,
            length - upper,
        )
        .unwrap();
        LegReach {
            hip: hip.to_array(),
            ankle: ankle.to_array(),
            sole: at(3).to_array(),
            axis: ((knee - hip) / upper).to_array(),
            inactive_bias: ((knee - neutral) / upper).to_array(),
            upper,
            length,
            flex,
        }
    })
}

// Independent reconstruction of the planner's scalar model, in body metres.
fn predicted(legs: [LegReach; 2], ground: Option<GroundPose>) -> [[DVec3; 4]; 2] {
    let Some(g) = ground else {
        return [[DVec3::ZERO; 4]; 2];
    };
    let shape = g
        .shape
        .expect("recorded terrain contacts use authored-relative controls");
    std::array::from_fn(|i| {
        let leg = legs[i];
        let root = -DVec3::Y * g.lowering;
        let [pitch, lateral, flex] = shape.angles[i];
        let base = DVec3::from_array(leg.ankle) - DVec3::from_array(leg.hip);
        let theta = libm::atan2(base.z, -base.y) + pitch;
        let phi = libm::asin((base.x / base.length()).clamp(-1.0, 1.0)) + lateral;
        let alpha = (leg.flex + flex).clamp(-std::f64::consts::PI, std::f64::consts::PI);
        let lower = leg.length - leg.upper;
        let radius = |a: f64| {
            libm::sqrt(
                (leg.upper * leg.upper + lower * lower + 2.0 * leg.upper * lower * libm::cos(a))
                    .max(0.0),
            )
        };
        let direction = DVec3::new(
            libm::sin(phi),
            -libm::cos(phi) * libm::cos(theta),
            libm::cos(phi) * libm::sin(theta),
        );
        let beta = libm::atan2(
            lower * libm::sin(alpha),
            leg.upper + lower * libm::cos(alpha),
        );
        let bend = (-DVec3::Z + direction * direction.z).normalize();
        let knee = root
            + leg.upper
                * (direction * libm::cos(beta) + bend * libm::sin(beta)
                    - DVec3::from_array(leg.axis));
        let ankle = root + direction * (base.length() + radius(alpha) - radius(leg.flex)) - base;
        let full = DQuat::from_rotation_arc(DVec3::Y, DVec3::from_array(g.feet[i].normal));
        let tilt = DQuat::IDENTITY.slerp(
            full,
            (35f64.to_radians() / full.to_axis_angle().1.max(1e-12)).min(1.0),
        ) * DQuat::from_rotation_y(g.feet[i].yaw);
        if g.feet[i].weight == 0.0
            || (shape.angles[i].iter().all(|a| a.abs() < 1e-14) && tilt == DQuat::IDENTITY)
        {
            return [root; 4];
        }
        let offset = DVec3::from_array(leg.sole) - DVec3::from_array(leg.ankle);
        [root, knee, ankle, ankle + tilt * offset - offset]
    })
}

fn knee_motion(leg: LegReach, ground: Option<GroundPose>, i: usize) -> legacy_motion::GroundMotion {
    let root = ground.map_or(0.0, |g| g.lowering);
    let angles = ground
        .and_then(|g| g.shape)
        .map_or([0.0; 3], |s| s.angles[i]);
    let base = DVec3::from_array(leg.ankle) - DVec3::from_array(leg.hip);
    let alpha = leg.flex + angles[2];
    let lower = leg.length - leg.upper;
    let inactive = ground.is_none_or(|g| {
        let tilt = DQuat::from_rotation_arc(DVec3::Y, DVec3::from_array(g.feet[i].normal))
            * DQuat::from_rotation_y(g.feet[i].yaw);
        g.feet[i].weight == 0.0
            || (angles.iter().all(|a| a.abs() < 1e-14) && tilt == DQuat::IDENTITY)
    });
    legacy_motion::GroundMotion {
        root: [0.0, -root, 0.0],
        angles: [
            libm::atan2(base.z, -base.y) + angles[0],
            libm::asin(base.x / base.length()) + angles[1],
            libm::atan2(
                lower * libm::sin(alpha),
                leg.upper + lower * libm::cos(alpha),
            ),
        ],
        upper: leg.upper,
        authored_axis: leg.axis,
        inactive_bias: if inactive {
            leg.inactive_bias
        } else {
            [0.0; 3]
        },
    }
}

#[derive(Debug)]
struct Precision {
    position: [f64; 4],
    consecutive: [f64; 4],
    exact: [f64; 4],
    support: f64,
    knee_metric: f64,
}

fn audit_response_precision(offset: u32, height: f64, stride: u32) -> Precision {
    let set = asset_set();
    let skeleton = &set.skeletons[usize::try_from(assets::skeleton::WOMAN.0).unwrap()];
    let rig = Rig::new(assets::skeleton::WOMAN, skeleton);
    let indices = ["l", "r"].map(|side| {
        ["thigh", "calf", "foot", "ball"].map(|name| {
            skeleton
                .bones
                .iter()
                .position(|b| b.name == format!("{name}_{side}"))
                .unwrap()
        })
    });
    let scale = height / 1.8;
    let frames = recorded_frames(offset);
    let mut error_max = [0.0_f64; 4];
    let mut difference_max = [0.0_f64; 4];
    let mut exact_max = [0.0_f64; 4];
    let mut support_max = 0.0_f64;
    let mut previous: Option<[[DVec3; 4]; 2]> = None;
    let mut previous_metric: Option<([legacy_motion::GroundMotion; 2], [DVec3; 2])> = None;
    let mut metric_error = 0.0_f64;
    for frame in frames.iter().filter(|f| f.tick >= 199 && f.tick <= 245) {
        let mut pose = sample_state(&rig, &set.anims, &frame.state, f64::from(frame.tick)).unwrap();
        let original = compose(&rig, &pose).unwrap();
        let baked = if stride > 0
            && frame.state.previous.is_some()
            && frame.state.fade > 0
            && oxel_anim::fade_weight(&frame.state, f64::from(frame.tick)) < 1.0
        {
            reach_blend::sample(&frame.state, Tick(u64::from(frame.tick)), stride)
        } else {
            sample_reach(
                sole_markers::SOLES,
                &frame.state,
                Tick(u64::from(frame.tick)),
            )
            .unwrap()
        };
        let estimate = predicted(baked, frame.ground);
        let exact_leg = exact_legs(indices, &original);
        let exact = predicted(exact_leg, frame.ground);
        apply_ground(&rig, &mut pose, frame.ground.as_ref()).unwrap();
        let posed = compose(&rig, &pose).unwrap();
        let errors = std::array::from_fn(|i| {
            std::array::from_fn(|j| {
                let actual = (posed[indices[i][j]].w_axis.truncate()
                    - original[indices[i][j]].w_axis.truncate())
                    * scale;
                let error = actual - estimate[i][j] * scale;
                error_max[j] = error_max[j].max(error.length());
                exact_max[j] = exact_max[j].max(actual.distance(exact[i][j] * scale));
                if let Some(old) = previous {
                    difference_max[j] = difference_max[j].max(error.distance(old[i][j]));
                }
                error
            })
        });
        let rotation = DQuat::from_rotation_y(frame.facing);
        let n = DVec3::new(0.0, 1.0, libm::tan(20f64.to_radians()));
        for i in 0..2 {
            let authored_error = rotation
                * (original[indices[i][3]].w_axis.truncate() - DVec3::from_array(baked[i].sole))
                * scale;
            let support_error = rotation * errors[i][3] + authored_error.with_y(0.0);
            support_max = support_max.max(support_error.dot(n).abs());
        }
        let metric = legacy_motion::track_metric(
            &sole_markers::SOLES[usize::try_from(frame.state.current.anim.0).unwrap()],
        )
        .unwrap();
        let current_metric =
            std::array::from_fn::<_, 2, _>(|i| knee_motion(exact_leg[i], frame.ground, i));
        if let Some((old_metric, old_points)) = previous_metric {
            for i in 0..2 {
                let actual = exact[i][1].distance(old_points[i]) * scale;
                let estimate = metric.distance(old_metric[i], current_metric[i]).unwrap() * scale;
                metric_error = metric_error.max((actual - estimate).abs());
            }
        }
        previous_metric = Some((current_metric, exact.map(|p| p[1])));
        previous = Some(errors);
    }

    Precision {
        position: error_max,
        consecutive: difference_max,
        exact: exact_max,
        support: support_max,
        knee_metric: metric_error,
    }
}

#[test]
fn exact_reconstruction_matches_both_recorded_windows() {
    for height in [1.4, 1.8, 2.1] {
        for offset in [23, 27] {
            let audit = audit_response_precision(offset, height, 0);
            println!("original precision height {height} k{offset}: {audit:?}");
            assert!(
                audit.exact.iter().all(|e| *e < 1e-6),
                "exact reconstruction: {audit:?}"
            );
        }
    }
}

#[test]
#[ignore = "deferred planner precision requirement; conventional grounding uses support targets"]
fn baked_restart_motion_fits_its_reserved_precision() {
    for height in [1.4, 1.8, 2.1] {
        for offset in [23, 27] {
            let audit = audit_response_precision(offset, height, 0);
            assert!(
                audit.consecutive.iter().all(|e| *e <= 0.002),
                "2 mm motion reserve, height {height} k{offset}: {audit:?}"
            );
            assert!(audit.support <= 0.002, "2 mm support reserve: {audit:?}");
        }
    }
}

#[test]
fn composed_crossfade_bake_restores_motion_precision() {
    for height in [1.4, 1.8, 2.1] {
        for offset in [23, 27] {
            let audit = audit_response_precision(offset, height, 1);
            println!("composed precision height {height} k{offset}: {audit:?}");
            assert!(
                audit.position.iter().all(|e| *e < 1e-6),
                "position: {audit:?}"
            );
            assert!(
                audit
                    .consecutive
                    .iter()
                    .all(|e| *e + audit.knee_metric < 0.001),
                "1 mm motion reserve: {audit:?}"
            );
            assert!(audit.support < 0.001, "1 mm support reserve: {audit:?}");
        }
    }
}

#[test]
#[ignore = "CPU-only interpolation-spacing diagnosis, not runtime acceptance"]
fn crossfade_bake_spacing_grid() {
    for height in [1.4, 1.8, 2.1] {
        for offset in [23, 27] {
            for stride in [1, 2, 4, 8] {
                println!(
                    "spacing height {height} k{offset} stride {stride}: {:?}",
                    audit_response_precision(offset, height, stride)
                );
            }
        }
    }
}
