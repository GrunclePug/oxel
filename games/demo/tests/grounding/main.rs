#![cfg(test)]

//! Measures the posed MPFB feet against actual physics surfaces.
mod body_tables;
mod cost;
mod recovery;

#[path = "../../../../crates/oxel-character/tests/support/legacy_policy.rs"]
mod legacy_policy;
use oxel_character::{Gaits, Stride, Walker};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{AnimState, Clip, Tick};
use oxel_demo::assets;
use oxel_physics::Physics;

/// A walker standing at the controller's 2 cm skin clearance on a flat floor.
fn flat_standing() -> (Physics, Walker) {
    let mut physics = Physics::new();
    physics.add_box(
        DVec3::new(0.0, -0.1, 0.0),
        DQuat::IDENTITY,
        DVec3::new(20.0, 0.1, 20.0),
    );
    let mut walker = Walker::new(oxel_demo::BODY, DVec3::Y * 0.02, 0.0, 0.0, 100.0);
    walker.body.grounded = true;
    (physics, walker)
}

// Retained horizontal correction on flat support exercises the transition
// even though ordinary settled flat contacts are omitted entirely.
fn retained_flat_contact() -> oxel_core::anim_state::GroundPose {
    let (mut physics, mut walker) = flat_standing();
    walker.body.feet.y = 0.06;
    let state = AnimState::new(Clip::new(assets::anim::IDLE, Tick(0)));
    let (soles, weights) =
        oxel_core::anim_state::sample_soles(oxel_demo::sole_markers::SOLES, &state, Tick(0))
            .unwrap();
    let mut pose = walker
        .probe_ground(&mut physics, None, soles, weights, 1.0, None)
        .unwrap();
    pose.origin[1] = 0.02;
    pose.elevation = 0.02;
    pose.lowering = 0.0;
    for (foot, sole) in pose.feet.iter_mut().zip(soles) {
        foot.height_offset = 0.0;
        foot.sole = (sole + DVec3::X * 0.02).to_array();
    }
    pose
}

#[test]
fn transition_re_probe_and_probe_ground_share_the_support_reference() {
    let (mut physics, mut walker) = flat_standing();
    let mut state = AnimState::new(Clip::new(assets::anim::IDLE, Tick(0)));
    state.play(Clip::new(assets::anim::WALK, Tick(1)), 8);
    let mut ground = Some(retained_flat_contact());
    let mut transition_ticks = 0;
    for tick in 1..=12 {
        let (soles, weights) =
            oxel_core::anim_state::sample_soles(oxel_demo::sole_markers::SOLES, &state, Tick(tick))
                .unwrap();
        let legs =
            oxel_core::anim_state::sample_reach(oxel_demo::sole_markers::SOLES, &state, Tick(tick))
                .unwrap();
        // The ordinary probe, with the same input, measures no correction.
        let mut direct = walker;
        let probed = direct.probe_ground(&mut physics, ground, soles, weights, 1.0, Some(legs));
        let expected = probed.map_or(soles.map(|s| s.y), |p| p.feet.map(|f| f.sole[1]));
        let in_transition = walker.ground_transition.is_some() || tick == 1;
        ground = walker.probe_animation_ground(
            &mut physics,
            ground,
            oxel_demo::sole_markers::SOLES,
            &state,
            Tick(tick),
            1.0,
        );
        if let Some(pose) = ground {
            transition_ticks += usize::from(in_transition);
            for (i, foot) in pose.feet.iter().enumerate() {
                assert!(
                    (foot.sole[1] - expected[i]).abs() < 1e-9,
                    "tick {tick} foot {i}: re-probed sole {} against probed {}",
                    foot.sole[1],
                    expected[i]
                );
            }
        }
    }
    assert!(transition_ticks >= 7, "the gait transition was re-probed");
}

#[test]
fn flat_support_pays_no_crossfade_or_turn_reserve() {
    use oxel_core::anim_state::GroundPose;
    // A crossfade from idle to walk in place.
    let (mut physics, mut walker) = flat_standing();
    let mut state = AnimState::new(Clip::new(assets::anim::IDLE, Tick(0)));
    state.play(Clip::new(assets::anim::WALK, Tick(1)), 8);
    let mut ground = Some(retained_flat_contact());
    let mut checked = 0;
    for tick in 1..=12 {
        ground = walker.probe_animation_ground(
            &mut physics,
            ground,
            oxel_demo::sole_markers::SOLES,
            &state,
            Tick(tick),
            1.0,
        );
        let legs =
            oxel_core::anim_state::sample_reach(oxel_demo::sole_markers::SOLES, &state, Tick(tick))
                .unwrap();
        if let Some(pose) = ground {
            let floor = GroundPose::required_blended_reach(&pose.feet, legs) + 0.01;
            assert!(
                pose.lowering <= floor.max(0.0) + 1e-9,
                "crossfade tick {tick}: lowering {} above the 1 cm reserve floor {floor}",
                pose.lowering
            );
            checked += 1;
        }
    }
    assert!(checked > 0, "the crossfade published contacts");
    // A quarter turn in place.
    let (mut physics, mut walker) = flat_standing();
    let still = Stride::default();
    walker.step(
        &mut physics,
        &Stride {
            toggle: true,
            ..Stride::default()
        },
        &Gaits::default(),
        0.1,
    );
    walker.request_turn(std::f64::consts::FRAC_PI_2);
    let state = AnimState::new(Clip::new(assets::anim::IDLE, Tick(0)));
    let mut ground = None;
    let mut turned = 0;
    for tick in 1..=70 {
        walker.step(&mut physics, &still, &Gaits::default(), 0.1);
        turned += usize::from(walker.turning.is_some());
        ground = walker.probe_animation_ground(
            &mut physics,
            ground,
            oxel_demo::sole_markers::SOLES,
            &state,
            Tick(tick),
            1.0,
        );
        let legs =
            oxel_core::anim_state::sample_reach(oxel_demo::sole_markers::SOLES, &state, Tick(tick))
                .unwrap();
        if let Some(pose) = ground {
            let floor = GroundPose::required_blended_reach(&pose.feet, legs) + 0.01;
            assert!(
                pose.lowering <= floor.max(0.0) + 1e-9,
                "turn tick {tick}: lowering {} above the 1 cm reserve floor {floor}",
                pose.lowering
            );
        }
    }
    assert!(turned > 30, "the walker turned in place");
}

#[test]
#[ignore = "manual release timing on the same stress path as the four-walker guard"]
fn single_walker_grounding_cost() {
    slope_grounding_cost(1, false);
}

#[test]
#[ignore = "manual release timing on a quiet development machine; includes four grounded walkers"]
fn four_walkers_grounding_cost() {
    slope_grounding_cost(4, false);
}

#[test]
#[ignore = "manual release timing of the same four walkers with the game grounding policy"]
fn four_walkers_budgeted_grounding_cost() {
    slope_grounding_cost(4, true);
}

#[expect(
    clippy::disallowed_methods,
    reason = "manual profiling only; wall-clock time never affects simulated state"
)]
fn slope_grounding_cost(count: u32, budgeted: bool) {
    use std::time::Instant;
    let enforce_budget = !budgeted || quiet_grounding_preflight();
    let mut physics = Physics::new();
    physics.add_box(
        DVec3::new(0.0, -0.1, 0.0),
        DQuat::from_rotation_x(20f64.to_radians()),
        DVec3::new(20.0, 0.1, 20.0),
    );
    let mut walkers: Vec<_> = (0..count)
        .map(|i| {
            Walker::new(
                oxel_demo::BODY,
                DVec3::new(f64::from(i), 0.1, 0.0),
                0.0,
                0.0,
                100.0,
            )
        })
        .collect();
    let mut contacts = vec![None; usize::try_from(count).unwrap()];
    let mut state = AnimState::new(Clip::new(assets::anim::IDLE, Tick(0)));
    let mut times = Vec::new();
    let mut policy = legacy_policy::GroundingPolicy::default();
    for tick in 0..240 {
        let walking = tick >= 60 && !(120..150).contains(&tick);
        let animation = if walking {
            assets::anim::WALK
        } else {
            assets::anim::IDLE
        };
        if state.current.anim != animation {
            state.play(Clip::new(animation, Tick(tick)), 8);
        }
        let start = Instant::now();
        let mut indices: Vec<_> = (0..walkers.len()).collect();
        if budgeted {
            let candidates: Vec<_> = walkers
                .iter()
                .enumerate()
                .map(|(i, w)| {
                    (
                        oxel_core::EntityKey(u64::try_from(i + 1).unwrap()),
                        w.body.feet,
                    )
                })
                .collect();
            policy.begin_tick(oxel_core::EntityKey(1), walkers[0].body.feet, &candidates);
            let order = policy.order();
            indices.sort_by_key(|&i| {
                (
                    order
                        .iter()
                        .position(|k| k.0 == u64::try_from(i + 1).unwrap())
                        .unwrap_or(usize::MAX),
                    i,
                )
            });
        }
        for index in indices {
            let walker = &mut walkers[index];
            let contact = &mut contacts[index];
            walker.step(
                &mut physics,
                &Stride {
                    forward: walking,
                    walk_held: true,
                    ..Stride::default()
                },
                &Gaits::default(),
                0.1,
            );
            *contact = if budgeted {
                let result = walker.probe_animation_ground_lod(
                    &mut physics,
                    *contact,
                    oxel_demo::sole_markers::SOLES,
                    oxel_core::anim_state::GroundingRequest {
                        state,
                        tick: Tick(tick),
                        scale: 1.0,
                        planned: policy
                            .planned(oxel_core::EntityKey(u64::try_from(index + 1).unwrap())),
                        active: true,
                        work_limit: policy.remaining,
                    },
                );
                policy.charge(result.work);
                result.pose
            } else {
                walker.probe_animation_ground(
                    &mut physics,
                    *contact,
                    oxel_demo::sole_markers::SOLES,
                    &state,
                    Tick(tick),
                    1.0,
                )
            };
            if tick > 30 {
                assert!(contact.is_some(), "slope walker lost contact at {tick}");
            }
        }
        times.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    times.sort_by(f64::total_cmp);
    let mean = times.iter().sum::<f64>() / f64::from(u32::try_from(times.len()).unwrap());
    let p95 = times[times.len() * 95 / 100];
    println!(
        "{count} slope walkers: mean {mean:.6} ms, p50 {:.6}, p95 {p95:.6}, p99 {:.6}, max {:.6}",
        times[times.len() / 2],
        times[times.len() * 99 / 100],
        times.last().unwrap()
    );
    if enforce_budget {
        assert!(
            p95 < 2.0,
            "{count} walkers exceed the 2 ms tick budget: {p95} ms"
        );
    } else {
        println!(
            "four-walker evidence only: busy or unavailable quiet preflight; skipping timing assertion"
        );
    }
}

// Test instrumentation only: machine load never selects simulation work.
fn quiet_grounding_preflight() -> bool {
    fn cpu() -> Option<(f64, f64, u32)> {
        let stat = std::fs::read_to_string("/proc/stat").ok()?;
        let fields: Vec<f64> = stat
            .lines()
            .next()?
            .split_whitespace()
            .skip(1)
            .take(8)
            .map(str::parse)
            .collect::<Result<_, _>>()
            .ok()?;
        let idle = fields.get(3)? + fields.get(4)?;
        let cpus = u32::try_from(
            stat.lines()
                .filter(|l| {
                    l.strip_prefix("cpu")
                        .is_some_and(|s| s.starts_with(|c: char| c.is_ascii_digit()))
                })
                .count(),
        )
        .ok()?;
        Some((fields.iter().sum(), idle, cpus))
    }
    let Some((old_total, old_idle, _)) = cpu() else {
        println!("quiet preflight: CPU counters unavailable");
        return false;
    };
    std::thread::sleep(std::time::Duration::from_secs(1));
    let sample = cpu().zip(
        std::fs::read_to_string("/proc/loadavg")
            .ok()
            .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok()),
    );
    let Some(((total, idle, cpus), load)) = sample else {
        println!("quiet preflight: CPU/load counters unavailable");
        return false;
    };
    let busy = 1.0 - (idle - old_idle) / (total - old_total);
    let quiet = busy.is_finite() && busy <= 0.25 && load <= f64::from(cpus) * 0.25;
    println!(
        "quiet preflight: load1 {load:.2}, {cpus} CPUs, busy {:.1}%, quiet {quiet}",
        busy * 100.0
    );
    quiet
}

#[cfg(feature = "client")]
type GroundFrame = (
    u32,
    Walker,
    Option<oxel_core::anim_state::GroundPose>,
    AnimState,
);

#[cfg(feature = "client")]
fn slope_frames(scale: f64, pause: bool) -> Vec<GroundFrame> {
    use oxel_anim::{Rig, apply_ground, compose, sample_state};
    use oxel_physics::HitFilter;

    let set = assets::asset_set();
    let skeleton = &set.skeletons[assets::skeleton::WOMAN.0 as usize];
    let rig = Rig::new(assets::skeleton::WOMAN, skeleton);
    let balls = ["ball_l", "ball_r"]
        .map(|name| skeleton.bones.iter().position(|b| b.name == name).unwrap());
    let capsule = oxel_physics::Capsule {
        radius: oxel_demo::BODY.radius * scale,
        height: oxel_demo::BODY.height * scale,
    };
    let mut physics = Physics::new();
    physics.add_box(
        DVec3::new(0.0, -0.1, 0.0),
        DQuat::from_rotation_x(20f64.to_radians()),
        DVec3::new(20.0, 0.1, 20.0),
    );
    let mut walker = Walker::new(capsule, DVec3::new(0.0, 0.1, 0.0), 0.0, 0.0, 100.0);
    let mut ground = None;
    let mut previous: Option<Vec<DVec3>> = None;
    let mut worst_error: f64 = 0.0;
    let mut worst_motion: f64 = 0.0;
    let mut previous_correction: Option<Vec<DVec3>> = None;
    let mut worst_correction: f64 = 0.0;
    let mut worst_correction_at = (0, 0);
    let mut worst_correction_detail = None;
    let mut windows = [0.0f64; 2];
    let mut state = AnimState::new(Clip::new(assets::anim::IDLE, Tick(0)));
    // Scaling an instance scales its authored stride in world metres too.
    let mut gaits = Gaits::default();
    gaits.walk *= scale;
    let second_window = if pause { 146..=166 } else { 124..=136 };
    let mut captures = Vec::new();
    for tick in 0..240_u32 {
        let walking = tick >= 60 && !(pause && (120..150).contains(&tick));
        walker.step(
            &mut physics,
            &Stride {
                forward: walking,
                walk_held: true,
                ..Stride::default()
            },
            &gaits,
            0.1,
        );
        let animation = if walking {
            assets::anim::WALK
        } else {
            assets::anim::IDLE
        };
        if state.current.anim != animation {
            state.play(Clip::new(animation, Tick(u64::from(tick))), 8);
        }
        let mut pose = sample_state(&rig, &set.anims, &state, f64::from(tick)).unwrap();
        let original = compose(&rig, &pose).unwrap();
        let soles = balls.map(|i| original[i].w_axis.truncate());
        let rest = compose(&rig, &rig.rest()).unwrap();
        let (markers, _) = oxel_core::anim_state::sample_soles(
            oxel_demo::sole_markers::SOLES,
            &state,
            Tick(tick as u64),
        )
        .unwrap();
        for (marker, bone) in markers.iter().zip(soles) {
            assert!(
                (*marker - bone).with_y(0.0).length() < 0.03,
                "baked marker horizontal arc differs from sampled bone"
            );
        }
        let old_ground = ground;
        let old_walker = walker;
        ground = walker.probe_animation_ground(
            &mut physics,
            ground,
            oxel_demo::sole_markers::SOLES,
            &state,
            Tick(u64::from(tick)),
            scale,
        );
        if pause && [80, 125, 155, 180].contains(&tick) {
            let mut save = oxel_core::save::GameState::default();
            save.put("contacts", &old_ground).unwrap();
            save.put("walker", &old_walker).unwrap();
            let restored = save.get("contacts").unwrap();
            let mut restored_walker: Walker = save.get("walker").unwrap();
            let resumed = restored_walker.probe_animation_ground(
                &mut physics,
                restored,
                oxel_demo::sole_markers::SOLES,
                &state,
                Tick(u64::from(tick)),
                scale,
            );
            assert_eq!(ground, resumed, "saved contact continuation at {tick}");
        }
        apply_ground(&rig, &mut pose, ground.as_ref()).unwrap();
        let matrices = compose(&rig, &pose).unwrap();
        let rotation = DQuat::from_rotation_y(walker.facing);
        let positions: Vec<_> = matrices
            .iter()
            .map(|m| walker.body.feet + rotation * m.w_axis.truncate() * scale)
            .collect();
        let correction: Vec<_> = matrices
            .iter()
            .zip(&original)
            .map(|(a, b)| (a.w_axis.truncate() - b.w_axis.truncate()) * scale)
            .collect();
        if tick > 30 {
            for i in 0..2 {
                if soles[i].y > rest[balls[i]].w_axis.y + 0.005 {
                    continue;
                }
                let at = positions[balls[i]];
                let hit = physics
                    .ray_cast(at + DVec3::Y, -DVec3::Y, 2.0, HitFilter::WORLD)
                    .unwrap();
                let error = (at.y - soles[i].y * scale - hit.point.y).abs();
                worst_error = worst_error.max(error);
            }
            if let Some(previous) = &previous {
                for (a, b) in positions.iter().zip(previous) {
                    worst_motion = worst_motion.max(a.distance(*b));
                }
            }
            if let Some(old_correction) = &previous_correction {
                for (index, (a, b)) in correction.iter().zip(old_correction).enumerate() {
                    if a.distance(*b) > worst_correction {
                        worst_correction_at = (tick, index);
                        let posed_delta = positions[index] - previous.as_ref().unwrap()[index];
                        let clip_delta = posed_delta - rotation * (*a - *b);
                        worst_correction_detail =
                            Some((posed_delta, clip_delta, old_ground, ground));
                    }
                    worst_correction = worst_correction.max(a.distance(*b));
                    if (60..76).contains(&tick) {
                        windows[0] = windows[0].max(a.distance(*b));
                    }
                    if (150..166).contains(&tick) {
                        windows[1] = windows[1].max(a.distance(*b));
                    }
                }
            }
        }
        previous_correction = Some(correction);
        previous = Some(positions);
        if (56..=76).contains(&tick) || second_window.contains(&tick) {
            captures.push((tick, walker, ground, state));
        }
    }
    println!(
        "scale {scale:.6}: maximum sole error {worst_error:.6} m; maximum bone displacement {worst_motion:.6} m/tick; correction {worst_correction:.6} m/tick at tick {} bone {}",
        worst_correction_at.0, skeleton.bones[worst_correction_at.1].name
    );
    if worst_correction > 0.03 {
        println!(
            "maximum correction context (posed delta, clip delta, previous contacts, contacts): {worst_correction_detail:?}"
        );
    }
    println!(
        "scale {scale:.6}: walk-start correction maximum {:.6} m/tick; restart {:.6} m/tick",
        windows[0], windows[1]
    );
    assert!(worst_error <= 0.03, "sole error {worst_error}");
    assert!(worst_motion <= 0.15, "bone displacement {worst_motion}");
    captures
}

#[cfg(feature = "client")]
mod native;

#[cfg(feature = "client")]
#[test]
#[ignore = "manual native-resolution slope playback after CPU and timing gates"]
fn native_slope_playback() {
    let frames = slope_frames(1.0, false);
    assert_eq!(
        frames.len(),
        34,
        "every native playback frame must be captured"
    );
    native::capture(frames, 1.0, "slope");
    // The tallest body's walk start and its pause and restart, where the
    // recorded walk-start and restart correction maxima occur.
    let scale = 2.1 / 1.8;
    let frames = slope_frames(scale, true);
    assert_eq!(
        frames.len(),
        42,
        "every 2.1 m playback frame must be captured"
    );
    native::capture(frames, scale, "slope-2.1");
}
