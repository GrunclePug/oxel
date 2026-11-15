//! Real-rig regression and CPU-only diagnosis for interrupted slope turns.
use oxel_anim::{Rig, apply_ground, compose, sample_state};
use oxel_core::anim_state::{GroundPose, GroundingPolicy, GroundingRequest, sample_soles};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{AnimState, Clip, Tick, save::GameState};
use oxel_demo::{assets, sole_markers};
use oxel_physics::{Capsule, Gaits, HitFilter, Physics, Stride, Walker};

#[test]
fn cancelled_slope_turn_recovers_without_losing_contact() {
    check(measure(2.1, -90.0, 45, false, false));
    std::thread::scope(|scope| {
        for height in [1.4, 1.8, 2.1] {
            for degrees in [-180.0, -90.0, 90.0, 180.0] {
                scope.spawn(move || {
                    for offset in 5..=59 {
                        check(measure(height, degrees, offset, false, false));
                    }
                });
            }
        }
    });
}

#[test]
#[ignore = "CPU-only conventional transition reach diagnosis"]
fn conventional_transition_reach_diagnosis() {
    measure(1.8, -90.0, 51, true, false);
    measure(2.1, 90.0, 34, true, false);
}

#[derive(Debug)]
struct Measurement {
    sole: f64,
    correction: f64,
    absolute: f64,
    final_progress: Option<u8>,
    ready_after_deadline: bool,
}

fn check(result: Measurement) {
    assert!(
        result.correction.is_finite(),
        "recorded correction: {result:?}"
    );
    assert!(result.sole <= 0.03, "posed sole support: {result:?}");
    assert!(result.absolute <= 0.15, "absolute motion: {result:?}");
    assert!(
        result.ready_after_deadline,
        "60-tick recovery deadline: {result:?}"
    );
    assert!(
        result.final_progress.is_none(),
        "return to planning: {result:?}"
    );
}

fn measure(height: f64, degrees: f64, offset: u32, trace: bool, capture: bool) -> Measurement {
    static SET: std::sync::OnceLock<oxel_asset::AssetSet> = std::sync::OnceLock::new();
    let set = SET.get_or_init(assets::asset_set);
    let skeleton = &set.skeletons[usize::try_from(assets::skeleton::WOMAN.0).unwrap()];
    let rig = Rig::new(assets::skeleton::WOMAN, skeleton);
    let balls = ["ball_l", "ball_r"]
        .map(|name| skeleton.bones.iter().position(|b| b.name == name).unwrap());
    let rest = compose(&rig, &rig.rest()).unwrap();
    let scale = height / 1.8;
    let mut physics = Physics::new();
    physics.add_box(
        DVec3::new(0.0, -0.1, 0.0),
        DQuat::from_rotation_x(20f64.to_radians()),
        DVec3::new(20.0, 0.1, 20.0),
    );
    let mut walker = Walker::new(
        Capsule {
            radius: oxel_demo::BODY.radius * scale,
            height: oxel_demo::BODY.height * scale,
        },
        DVec3::new(0.0, 0.1, 0.0),
        0.0,
        0.0,
        100.0,
    );
    let mut gaits = Gaits::default();
    gaits.walk *= scale;
    let mut state = AnimState::new(Clip::new(assets::anim::IDLE, Tick(0)));
    let mut ground: Option<GroundPose> = None;
    let mut previous: Option<(Vec<DVec3>, Vec<DVec3>)> = None;
    let mut result = Measurement {
        sole: 0.0,
        correction: 0.0,
        absolute: 0.0,
        final_progress: None,
        ready_after_deadline: true,
    };
    let mut first_violation = None;
    let mut captures = Vec::new();
    let mut restored = Vec::<(Walker, Option<GroundPose>)>::new();
    for tick in 0..420_u32 {
        let at_tick = Tick(u64::from(tick));
        let walking = (60..150).contains(&tick) || (200 + offset..320).contains(&tick);
        if tick == 200 {
            walker.request_turn(walker.facing + degrees.to_radians());
        }
        let input = Stride {
            toggle: tick == 0,
            forward: walking,
            walk_held: true,
            ..Default::default()
        };
        walker.step(&mut physics, &input, &gaits, 0.1);
        let animation = if walking {
            assets::anim::WALK
        } else {
            assets::anim::IDLE
        };
        if state.current.anim != animation {
            state.play(Clip::new(animation, at_tick), 8);
        }
        let old = ground;
        let mut policy = GroundingPolicy::default();
        let key = oxel_core::EntityKey(0);
        policy.begin_tick(key, walker.body.feet, &[(key, walker.body.feet)]);
        let request = GroundingRequest {
            state,
            tick: at_tick,
            scale,
            planned: policy.planned(key),
            active: true,
            work_limit: policy.remaining,
        };
        let result_tick =
            walker.probe_animation_ground_lod(&mut physics, ground, sole_markers::SOLES, request);
        assert!(
            result_tick.work <= request.work_limit,
            "work budget at {tick}"
        );
        ground = result_tick.pose;
        if let Some(start) = [60, 150, 200, 200 + offset, 320]
            .into_iter()
            .filter(|start| (*start..*start + 7).contains(&tick))
            .max()
        {
            assert_eq!(
                walker.ground_transition.map(|t| u32::from(t.elapsed)),
                Some(tick - start + 1),
                "fixed blend at {tick}"
            );
        }
        if trace && (240..=285).contains(&tick) {
            println!(
                "trace {tick}: same {} lod {:?} plan {:?} contacts {ground:?}",
                old == ground,
                walker.ground_transition.map(|l| l.elapsed),
                walker
                    .ground_plan
                    .map(|p| (p.current_feasible, p.current_residual))
            );
        }
        for (resumed, contact) in &mut restored {
            resumed.step(&mut physics, &input, &gaits, 0.1);
            *contact = resumed
                .probe_animation_ground_lod(&mut physics, *contact, sole_markers::SOLES, request)
                .pose;
            assert_eq!(ground, *contact, "saved contacts at {tick}");
            assert_eq!(walker, *resumed, "saved walker at {tick}");
        }
        if [5, 45, 59].contains(&offset)
            && [199 + offset, 201 + offset, 216 + offset, 232 + offset].contains(&tick)
        {
            let mut save = GameState::default();
            save.put("walker", &walker).unwrap();
            save.put("ground", &ground).unwrap();
            restored.push((save.get("walker").unwrap(), save.get("ground").unwrap()));
        }
        if ((208 + offset..320).contains(&tick) || tick >= 328)
            && walker.ground_transition.is_some()
        {
            result.ready_after_deadline = false;
        }
        if capture
            && ((198..=210).contains(&tick)
                || (198 + offset..=210 + offset).contains(&tick)
                || (318..=330).contains(&tick))
        {
            captures.push((tick, walker, ground, state));
        }
        let mut pose = sample_state(&rig, &set.anims, &state, f64::from(tick)).unwrap();
        let original = compose(&rig, &pose).unwrap();
        apply_ground(&rig, &mut pose, ground.as_ref()).unwrap();
        let posed = compose(&rig, &pose).unwrap();
        if trace && (200 + offset..210 + offset).contains(&tick) {
            let baked =
                oxel_core::anim_state::sample_reach(sole_markers::SOLES, &state, at_tick).unwrap();
            let mut exact = baked;
            let mut contacts = ground.unwrap().feet;
            for (i, side) in ["l", "r"].into_iter().enumerate() {
                let index = |name: &str| {
                    skeleton
                        .bones
                        .iter()
                        .position(|b| b.name == format!("{name}_{side}"))
                        .unwrap()
                };
                let [hip, knee, ankle, ball] = ["thigh", "calf", "foot", "ball"]
                    .map(index)
                    .map(|j| original[j].w_axis.truncate());
                exact[i].hip = hip.to_array();
                exact[i].ankle = ankle.to_array();
                exact[i].sole = ball.to_array();
                exact[i].upper = hip.distance(knee);
                exact[i].length = exact[i].upper + knee.distance(ankle);
                contacts[i].sole[1] += ball.y - contacts[i].authored_height;
            }
            println!(
                "required {tick}: baked {:.9}, exact {:.9}, applied {:.9}, weights {:?}",
                GroundPose::required_blended_reach(&ground.unwrap().feet, baked),
                GroundPose::required_blended_reach(&contacts, exact),
                ground.unwrap().lowering,
                ground.unwrap().feet.map(|f| f.weight)
            );
            for side in ["l", "r"] {
                let index = |name: &str| {
                    skeleton
                        .bones
                        .iter()
                        .position(|b| b.name == format!("{name}_{side}"))
                        .unwrap()
                };
                let [hip, knee, ankle] = ["thigh", "calf", "foot"].map(index);
                let at = |i: usize| original[i].w_axis.truncate();
                let length = at(hip).distance(at(knee)) + at(knee).distance(at(ankle));
                let origin = at(hip) - DVec3::Y * ground.map_or(0.0, |g| g.lowering);
                let compression = length - origin.distance(posed[ankle].w_axis.truncate());
                println!(
                    "reach {tick} {side}: compression {compression:.9}, lowering {:.9}, knee {:?}, transition {:?}",
                    ground.map_or(0.0, |g| g.lowering),
                    posed[knee].w_axis.truncate(),
                    walker.ground_transition.map(|g| g.elapsed)
                );
            }
        }
        let correction: Vec<_> = posed
            .iter()
            .zip(&original)
            .map(|(p, o)| (p.w_axis.truncate() - o.w_axis.truncate()) * scale)
            .collect();
        let positions: Vec<_> = posed
            .iter()
            .map(|p| {
                walker.body.feet
                    + DQuat::from_rotation_y(walker.facing) * p.w_axis.truncate() * scale
            })
            .collect();
        let (_, weights) = sample_soles(sole_markers::SOLES, &state, at_tick).unwrap();
        if tick > 30 {
            for (foot, ball) in balls.into_iter().enumerate() {
                let sole = original[ball].w_axis.truncate();
                if weights[foot] < 0.7 || sole.y > rest[ball].w_axis.y + 0.005 {
                    continue;
                }
                if let Some(turn) = walker.turning {
                    let first = usize::from(turn.angle < 0.0);
                    let planted = if turn.tick <= 30 { 1 - first } else { first };
                    if foot != planted {
                        continue;
                    }
                }
                let at = positions[ball];
                let support = physics
                    .ray_cast(at + DVec3::Y, -DVec3::Y, 2.0, HitFilter::WORLD)
                    .unwrap();
                let error = (at.y - sole.y * scale - support.point.y).abs();
                result.sole = result.sole.max(error);
                if error > 0.03 && first_violation.is_none() {
                    first_violation =
                        Some(format!("sole {tick} {} {error}", skeleton.bones[ball].name));
                }
            }
            if let Some((old_positions, old_correction)) = &previous {
                for i in 0..positions.len() {
                    let change = correction[i].distance(old_correction[i]);
                    let absolute = positions[i].distance(old_positions[i]);
                    result.correction = result.correction.max(change);
                    result.absolute = result.absolute.max(absolute);
                    if absolute > 0.15 && first_violation.is_none() {
                        first_violation = Some(format!(
                            "motion {tick} {} {change} {absolute}",
                            skeleton.bones[i].name
                        ));
                    }
                }
            }
        }
        previous = Some((positions, correction));
    }
    result.final_progress = walker.ground_transition.map(|l| l.elapsed);
    println!(
        "cancel height {height} angle {degrees} k {offset}: {result:?}; first violation {first_violation:?}; saved continuations {}",
        restored.len()
    );
    #[cfg(feature = "client")]
    if capture {
        native::capture(captures, scale, &format!("cancel-{height:.1}-{offset}"));
    }
    result
}

#[cfg(feature = "client")]
#[path = "grounding/native.rs"]
mod native;

#[cfg(feature = "client")]
#[test]
#[ignore = "manual native-resolution cancellation playback after CPU and timing gates"]
fn native_cancellation_playback() {
    check(measure(1.8, -90.0, 51, false, true));
    check(measure(2.1, 90.0, 34, false, true));
    check(measure(2.1, -90.0, 45, false, true));
}
