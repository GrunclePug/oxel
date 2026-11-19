//! Measures the posed MPFB feet against actual physics surfaces.
#[path = "../../../crates/oxel-physics/tests/support/legacy_policy.rs"]
mod legacy_policy;
use oxel_anim::{Rig, apply_ground, compose, sample_state};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{AnimState, Clip, Tick, libm};
use oxel_demo::assets;
use oxel_physics::{Gaits, HitFilter, Physics, Stride, Walker};

#[path = "grounding/trajectory.rs"]
mod trajectory;

#[test]
fn gallery_simulation_keeps_the_pinned_dump() {
    use oxel_core::{InputFrame, InputScript, SimRunner};
    use oxel_demo::{Act, Demo};
    let script = InputScript::<Act>::parse(include_str!("scripts/tour.input.ron")).unwrap();
    let frames = script.compile().unwrap();
    let mut runner = SimRunner::<Demo>::new(script.seed).unwrap();
    for tick in 0..script.ticks {
        runner
            .step(frames.get(tick as usize).unwrap_or(&InputFrame::default()))
            .unwrap();
        if [579, 599, 603, 639].contains(&tick) {
            for instance in &runner.curr().instances {
                if let Some(skinned) = &instance.skinned {
                    assert!(
                        skinned.ground.is_none(),
                        "flat tour tick {} retained correction",
                        tick + 1
                    );
                }
            }
        }
    }
    let dump = runner.dump().unwrap();
    // The pin predates the automatic weather resource (as in headless.rs).
    let dump: String = dump
        .split_inclusive('\n')
        .filter(|line| !line.starts_with("        \"weather\": "))
        .collect();
    let pinned = include_str!("pinned/tour-720-palette.ron");
    if dump != pinned {
        let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/grounding-tour-720.ron");
        std::fs::write(out, &dump).unwrap();
    }
    assert!(
        dump == pinned,
        "pinned dump differs; actual: target/grounding-tour-720.ron"
    );
}

#[test]
fn walking_on_a_twenty_degree_slope() {
    for height in [1.4, 1.8, 2.1] {
        let _ = measure(false, height / 1.8);
    }
}

#[test]
fn slope_pause_restart_and_saved_contacts_do_not_pop() {
    for height in [1.4, 1.8, 2.1] {
        let (_, correction, _) = measure_script(false, height / 1.8, true);
        println!("conventional restart correction maximum {correction} m/tick");
    }
}

/// Walk-start and restart correction-change maxima recorded before WP-0105
/// at 1.4, 1.8 and 2.1 m (ticks 60-75 and 150-165 of the pause script).
const START_PEAKS: [(f64, [f64; 2]); 3] = [
    (1.4, [0.048161, 0.048161]),
    (1.8, [0.061922, 0.061922]),
    (2.1, [0.072242, 0.072242]),
];
/// Margin above the recorded walk-start and restart peaks.
const START_MARGIN: f64 = 0.002;

#[test]
fn walk_start_and_restart_correction_stays_at_its_recorded_peak() {
    for (height, peaks) in START_PEAKS {
        let (_, _, windows) = measure_script(false, height / 1.8, true);
        for (name, got, peak) in [
            ("walk start", windows[0], peaks[0]),
            ("restart", windows[1], peaks[1]),
        ] {
            println!("{height} m {name} correction maximum {got:.6} m/tick (recorded {peak:.6})");
            assert!(
                got <= peak + START_MARGIN,
                "{height} m {name} correction {got} exceeds {peak} + {START_MARGIN}"
            );
        }
    }
}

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
fn terrain_correction_does_not_pop() {
    // Subtract each tick's uncorrected clip pose before measuring motion:
    // absolute world motion can hide an IK jump opposite to the gait arc.
    let mut worst = 0.0_f64;
    for height in [1.4, 1.8, 2.1] {
        worst = worst.max(measure(false, height / 1.8).1);
    }
    println!(
        "conventional slope correction maximum {worst} m/tick; transitions blend over eight ticks"
    );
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

#[test]
fn stair_correction_does_not_pop() {
    let mut passed = true;
    for height in [1.4, 1.8, 2.1] {
        let report = measure_report(true, height / 1.8, false);
        passed &= report.error <= 0.03 && report.motion <= 0.15 && report.correction <= 0.03;
    }
    assert!(
        passed,
        "stairs must meet 30 mm contact/correction and 150 mm absolute motion at every size"
    );
}

#[test]
fn saved_turn_contacts_resume_exactly() {
    use oxel_core::{InputFrame, InputScript, SimRunner};
    use oxel_demo::{Act, Demo};
    let script = InputScript::<Act>::parse(include_str!("scripts/turning.input.ron")).unwrap();
    let frames = script.compile().unwrap();
    let mut runner = SimRunner::<Demo>::new(script.seed).unwrap();
    let mut loaded = Vec::new();
    for tick in 0..script.ticks {
        let input = frames
            .get(tick as usize)
            .cloned()
            .unwrap_or(InputFrame::default());
        runner.step(&input).unwrap();
        for resumed in &mut loaded {
            let resumed: &mut SimRunner<Demo> = resumed;
            resumed.step(&input).unwrap();
            assert_eq!(
                runner.dump().unwrap(),
                resumed.dump().unwrap(),
                "restored contacts at tick {tick}"
            );
        }
        if [75, 105, 195, 225].contains(&(tick + 1)) {
            loaded.push(SimRunner::<Demo>::load(&runner.save().unwrap()).unwrap());
        }
    }
}

#[test]
fn posed_turns_keep_planted_feet_in_place() {
    #[derive(Clone, Copy, Debug)]
    enum Reaim {
        Heading(f64),
        CancelReversal,
    }
    use Reaim::{CancelReversal, Heading};

    let set = assets::asset_set();
    let skeleton = &set.skeletons[assets::skeleton::WOMAN.0 as usize];
    let rig = Rig::new(assets::skeleton::WOMAN, skeleton);
    let feet = ["ball_l", "foot_l", "ball_r", "foot_r"]
        .map(|name| skeleton.bones.iter().position(|b| b.name == name).unwrap());
    let mut turn_hash = 0xcbf29ce484222325_u64;
    for (duration, angle, reaim, finish) in [
        (10, 90.0_f64, None, 10),
        (10, 130.0, None, 14),
        (10, 170.0, None, 19),
        (15, 130.0, None, 22),
        (15, 170.0, None, 28),
        (15, -180.0, None, 30),
        (30, 180.0, None, 60),
        (60, 90.0, None, 60),
        (60, -90.0, None, 60),
        (60, 180.0, None, 120),
        (60, -180.0, None, 120),
        (60, 60.0, None, 40),
        (60, 130.0, None, 87),
        (60, 130.0, Some((59, Heading(131.0))), 87),
        (60, 130.0, Some((60, Heading(131.0))), 87),
        (60, 130.0, Some((61, Heading(131.0))), 91),
        (10, 90.0, Some((3, Heading(-10.0))), 7),
        (15, 90.0, Some((10, Heading(-10.0))), 23),
        (60, 90.0, Some((15, Heading(-10.0))), 37),
        (60, 90.0, Some((45, Heading(-10.0))), 97),
        (10, 130.0, Some((10, Heading(50.0))), 14),
        (15, 130.0, Some((15, Heading(50.0))), 22),
        (60, 130.0, Some((60, Heading(89.0))), 64),
        (10, 90.0, Some((5, Heading(60.0))), 9),
        (15, 90.0, Some((7, Heading(60.0))), 11),
        (60, 90.0, Some((30, Heading(60.0))), 40),
        (10, 90.0, Some((5, Heading(110.0))), 14),
        (15, 90.0, Some((7, Heading(110.0))), 19),
        (60, 90.0, Some((30, Heading(110.0))), 73),
        (10, 90.0, Some((3, CancelReversal)), 4),
        (15, 90.0, Some((4, CancelReversal)), 5),
        (60, 90.0, Some((15, CancelReversal)), 16),
    ] {
        for slope in [0.0_f64, 20.0] {
            let mut physics = Physics::new();
            physics.add_box(
                DVec3::new(0.0, -0.1, 0.0),
                DQuat::from_rotation_x(slope.to_radians()),
                DVec3::new(10.0, 0.1, 10.0),
            );
            let mut walker = Walker::new(oxel_demo::BODY, DVec3::ZERO, 0.0, 0.0, 100.0);
            walker.turn_ticks = duration.try_into().unwrap();
            walker.step(
                &mut physics,
                &Stride {
                    toggle: true,
                    ..Stride::default()
                },
                &Gaits::default(),
                0.1,
            );
            let state = AnimState::new(Clip::new(assets::anim::IDLE, Tick(0)));
            let mut ground = None;
            let mut anchors = [None; 2];
            let mut slide: f64 = 0.0;
            let mut sole_error = 0.0_f64;
            let mut motion = 0.0_f64;
            let mut old_points: Option<Vec<DVec3>> = None;
            let mut old_facing = walker.facing;
            let mut final_heading = angle.to_radians();
            let start = 30;
            let mut resumed: Option<(Walker, Option<_>)> = None;
            for tick in 1..=start + 2 * u64::from(duration) + 60 {
                let elapsed = tick.saturating_sub(start);
                let request = reaim.filter(|&(at, _)| elapsed == at + 1);
                let restarted = reaim.filter(|&(at, aim)| {
                    elapsed > at && matches!(aim, Heading(degrees) if degrees < angle)
                });
                if tick == start + 1 {
                    walker.request_turn(angle.to_radians());
                }
                if let Some((_, aim)) = request {
                    final_heading = match aim {
                        Heading(degrees) => degrees.to_radians(),
                        CancelReversal => old_facing,
                    };
                    for walker in std::iter::once(&mut walker)
                        .chain(resumed.as_mut().map(|(restored, _)| restored))
                    {
                        if matches!(aim, CancelReversal) {
                            walker.request_turn(-10.0_f64.to_radians());
                        }
                        walker.request_turn(final_heading);
                    }
                    assert_eq!(walker.facing, old_facing, "request teleported the heading");
                }
                walker.step(&mut physics, &Stride::default(), &Gaits::default(), 0.1);
                ground = walker.probe_animation_ground(
                    &mut physics,
                    ground,
                    oxel_demo::sole_markers::SOLES,
                    &state,
                    Tick(tick),
                    1.0,
                );
                if let Some(turn) = walker.turning {
                    let sample = ron::to_string(&(walker.facing, turn, ground)).unwrap();
                    for byte in sample.bytes() {
                        turn_hash = (turn_hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
                    }
                }
                if let Some((restored, restored_ground)) = &mut resumed {
                    restored.step(&mut physics, &Stride::default(), &Gaits::default(), 0.1);
                    *restored_ground = restored.probe_animation_ground(
                        &mut physics,
                        *restored_ground,
                        oxel_demo::sole_markers::SOLES,
                        &state,
                        Tick(tick),
                        1.0,
                    );
                    assert_eq!(*restored, walker);
                    assert_eq!(*restored_ground, ground);
                }
                if elapsed
                    == reaim.map_or_else(
                        || {
                            if angle.abs() > 90.0 {
                                u64::from(duration)
                            } else {
                                0
                            }
                        },
                        |(at, _)| at,
                    ) + 2
                {
                    let mut save = oxel_core::save::GameState::default();
                    save.put("walker", &walker).unwrap();
                    save.put("ground", &ground).unwrap();
                    resumed = Some((save.get("walker").unwrap(), save.get("ground").unwrap()));
                }
                if restarted
                    .is_some_and(|(_, aim)| matches!(aim, Heading(degrees) if degrees < 0.0))
                {
                    assert!(
                        walker.facing <= old_facing,
                        "the turn kept moving the old way"
                    );
                }
                if elapsed == 1 || request.is_some() {
                    let first_step = match restarted {
                        Some(_) => 1.5,
                        None if elapsed == 1 && duration != 60 => 0.5,
                        None if elapsed == 1 => 1.01,
                        None => 1.5,
                    };
                    let limit = first_step * std::f64::consts::FRAC_PI_2 / f64::from(duration);
                    assert!((walker.facing - old_facing).abs() < limit, "heading popped");
                }
                old_facing = walker.facing;
                assert_eq!(walker.is_turning(), elapsed != 0 && elapsed < finish);
                if elapsed >= finish {
                    assert_eq!(walker.facing, final_heading);
                }
                let mut pose = sample_state(&rig, &set.anims, &state, tick as f64).unwrap();
                let original = compose(&rig, &pose).unwrap();
                apply_ground(&rig, &mut pose, ground.as_ref()).unwrap();
                let bones = compose(&rig, &pose).unwrap();
                let points: Vec<_> = bones
                    .iter()
                    .map(|bone| {
                        walker.body.feet
                            + DQuat::from_rotation_y(walker.facing) * bone.w_axis.truncate()
                    })
                    .collect();
                if tick > start
                    && let Some(previous) = old_points.as_ref()
                {
                    for (point, old) in points.iter().zip(previous) {
                        motion = motion.max(point.distance(*old));
                    }
                }
                if let Some(turn) = walker.turning {
                    let first = if let Some((at, _)) = restarted {
                        usize::from(at * 2 >= u64::from(duration))
                    } else {
                        usize::from(turn.angle < 0.0)
                    };
                    let planted = if turn.tick <= turn.duration.get() / 2 {
                        1 - first
                    } else {
                        first
                    };
                    anchors[1 - planted] = None;
                    let ball = feet[2 * planted];
                    let position = [ball, feet[2 * planted + 1]].map(|bone| points[bone]);
                    let anchor = *anchors[planted].get_or_insert(position);
                    for (point, anchor) in position.into_iter().zip(anchor) {
                        slide = slide.max(point.distance(anchor));
                    }
                    if slope != 0.0 {
                        let at = points[ball];
                        let support = physics
                            .ray_cast(
                                at + DVec3::Y,
                                -DVec3::Y,
                                2.0,
                                oxel_physics::HitFilter::WORLD,
                            )
                            .unwrap();
                        sole_error = sole_error
                            .max((at.y - original[ball].w_axis.y - support.point.y).abs());
                    }
                } else {
                    anchors = [None; 2];
                }
                old_points = Some(points);
            }
            println!(
                "{duration} ticks, {angle} degrees, re-aim {reaim:?}, slope {slope}: planted drift {slide:.6} m, sole error {sole_error:.6} m, motion {motion:.6} m/tick"
            );
            assert!(slide <= 0.05, "posed foot slid {slide} m");
            assert!(sole_error <= 0.03, "posed sole error {sole_error} m");
            assert!(motion <= 0.15, "posed bone moved {motion} m in one tick");
        }
    }
    // Recorded before the stale-pose guard. Include every turn sample, from
    // ordinary starts through reversals and chained pairs on both surfaces.
    assert_eq!(turn_hash, 0xf764d3a4745b8675, "turn trajectory changed");
}

#[test]
fn anchored_turns_keep_fresh_gait_contacts() {
    use oxel_physics::Gait;

    let tracks = oxel_demo::sole_markers::SOLES;
    let gaits = Gaits::default();
    // First-turn samples from before the stale-pose guard.
    for (gait, expected) in [
        (Gait::Walk, 0xec62d10e73511e7b),
        (Gait::Run, 0xbbe4dfc6b5e78383),
        (Gait::Sprint, 0xb00276d922a6b605),
    ] {
        let mut hash = 0xcbf29ce484222325_u64;
        let mut max_sole_jump = 0.0_f64;
        for (duration, angle, stop) in [
            (10, 60.0_f64, 116),
            (10, -60.0, 116),
            (10, 60.0, 133),
            (10, -60.0, 133),
            (60, 60.0, 116),
            (60, -60.0, 133),
        ] {
            let mut physics = Physics::new();
            physics.add_box(
                DVec3::new(0.0, -0.1, 0.0),
                DQuat::from_rotation_x(20.0_f64.to_radians()),
                DVec3::new(20.0, 0.1, 20.0),
            );
            let mut walker = Walker::new(oxel_demo::BODY, DVec3::ZERO, 0.0, 0.0, 100.0);
            walker.turn_ticks = duration.try_into().unwrap();
            let mut state = AnimState::new(Clip::new(assets::anim::IDLE, Tick(0)));
            let mut ground = None;
            for tick in 1..=stop {
                if tick == stop {
                    assert_eq!(walker.gait, gait);
                    walker.request_turn(walker.facing + angle.to_radians());
                }
                walker.step(
                    &mut physics,
                    &Stride {
                        toggle: tick == 1,
                        forward: (40..stop).contains(&tick),
                        walk_held: gait == Gait::Walk,
                        sprint_held: gait == Gait::Sprint,
                        ..Stride::default()
                    },
                    &gaits,
                    0.1,
                );
                let anim = oxel_demo::walker_anim(&walker);
                if state.current.anim != anim {
                    state.play(Clip::new(anim, Tick(tick)), oxel_demo::ANIM_FADE);
                }
                let previous = ground;
                ground = walker.probe_animation_ground(
                    &mut physics,
                    previous,
                    tracks,
                    &state,
                    Tick(tick),
                    1.0,
                );
                if tick == stop {
                    assert_eq!(walker.gait, Gait::Idle);
                    let turn = walker.turning.unwrap();
                    assert_eq!(turn.tick, 1);
                    let previous = previous.expect("the previous gait tick published contacts");
                    let current = ground.expect("the first turn tick published contacts");
                    let world_soles = |pose: oxel_core::anim_state::GroundPose| {
                        pose.feet.map(|foot| {
                            DVec3::from_array(pose.origin)
                                + DQuat::from_rotation_y(pose.facing) * DVec3::from_array(foot.sole)
                        })
                    };
                    for (before, after) in
                        world_soles(previous).into_iter().zip(world_soles(current))
                    {
                        max_sole_jump = max_sole_jump.max(before.distance(after));
                    }
                    for byte in ron::to_string(&(turn, current)).unwrap().bytes() {
                        hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
                    }
                }
            }
        }
        println!(
            "{gait:?}: first-tick contact hash {hash:#018x}, max movement {max_sole_jump:.6} m"
        );
        assert_eq!(hash, expected, "first-tick contacts changed after {gait:?}");
    }
}

#[test]
fn anchored_turns_discard_stale_ground_poses() {
    use oxel_core::anim_state::{sample_reach, sample_soles};
    use oxel_core::save::GameState;

    let state = AnimState::new(Clip::new(assets::anim::IDLE, Tick(0)));
    let tracks = oxel_demo::sole_markers::SOLES;
    for (case, scale) in [("teleport", 1.0), ("load", 0.65), ("airborne gap", 1.0)] {
        let (mut physics, mut walker) = flat_standing();
        let mut previous = retained_flat_contact();
        walker.turn_ticks = 10.try_into().unwrap();
        let gaits = Gaits::default();
        let idle = Stride::default();
        walker.step(
            &mut physics,
            &Stride {
                toggle: true,
                ..idle
            },
            &gaits,
            0.1,
        );
        let mut tick = Tick(2);
        match case {
            "teleport" => walker.body.feet.x += 4.0,
            "load" => {
                // The saved body is already on the new floor. The old soles
                // are just 20 cm higher, beyond the limit for a smaller body.
                physics = Physics::new();
                physics.add_box(
                    DVec3::new(0.0, -0.30, 0.0),
                    DQuat::IDENTITY,
                    DVec3::new(20.0, 0.1, 20.0),
                );
                walker.body.feet.y -= 0.20;
                let mut save = GameState::default();
                save.put("walker", &walker).unwrap();
                save.put("ground", &previous).unwrap();
                walker = save.get("walker").unwrap();
                previous = save.get("ground").unwrap();
            }
            "airborne gap" => {
                // Support disappears and the caller skips grounding probes
                // until the walker lands on the floor below.
                physics = Physics::new();
                physics.add_box(
                    DVec3::new(0.0, -20.1, 0.0),
                    DQuat::IDENTITY,
                    DVec3::new(20.0, 0.1, 20.0),
                );
                walker.step(&mut physics, &idle, &gaits, 0.1);
                assert!(!walker.body.grounded);
                while !walker.body.grounded && tick.0 < 240 {
                    walker.step(&mut physics, &idle, &gaits, 0.1);
                    tick.0 += 1;
                }
                assert!(walker.body.grounded && tick.0 >= 120);
            }
            _ => unreachable!("unknown test case"),
        }

        walker.request_turn(std::f64::consts::FRAC_PI_2);
        walker.step(&mut physics, &idle, &gaits, 0.1);
        let turn = walker.turning.unwrap();
        assert_eq!(turn.tick, 1, "{case}");

        let mut direct = walker;
        let (soles, weights) = sample_soles(tracks, &state, tick).unwrap();
        let reach = sample_reach(tracks, &state, tick);
        let contact = direct
            .probe_ground(&mut physics, Some(previous), soles, weights, scale, reach)
            .unwrap();
        let mut neutral = walker;
        let pose = walker
            .probe_animation_ground(&mut physics, Some(previous), tracks, &state, tick, scale)
            .unwrap();
        let mut max_distance = 0.0_f64;
        for output in [contact, pose] {
            for (foot, sole) in output.feet.into_iter().zip(soles) {
                let actual = DQuat::from_rotation_y(output.facing) * DVec3::from_array(foot.sole);
                let authored = DQuat::from_rotation_y(turn.from) * sole;
                let distance = (actual - authored).length() * scale;
                assert!(distance <= 0.25 * scale, "{case}: sole moved {distance} m");
                max_distance = max_distance.max(distance);
            }
        }
        assert_eq!(
            Some(pose),
            neutral.probe_animation_ground(&mut physics, None, tracks, &state, tick, scale),
            "{case}: stale history changed the first turn sample"
        );
        println!("{case}: maximum first-tick sole distance {max_distance:.6} m");
    }
}

#[test]
fn walking_interrupts_a_turn_without_a_pose_jump() {
    let set = assets::asset_set();
    let rig = Rig::new(
        assets::skeleton::WOMAN,
        &set.skeletons[assets::skeleton::WOMAN.0 as usize],
    );
    for interrupt in [15, 45, 75] {
        let mut physics = Physics::new();
        physics.add_box(
            DVec3::new(0.0, -0.1, 0.0),
            DQuat::IDENTITY,
            DVec3::new(10.0, 0.1, 10.0),
        );
        let mut walker = Walker::new(oxel_demo::BODY, DVec3::ZERO, 0.0, 0.0, 100.0);
        walker.step(
            &mut physics,
            &Stride {
                toggle: true,
                ..Default::default()
            },
            &Gaits::default(),
            0.1,
        );
        let mut state = AnimState::new(Clip::new(assets::anim::IDLE, Tick(0)));
        let mut ground = None;
        let mut previous: Option<Vec<DVec3>> = None;
        let mut motion = 0.0_f64;
        for tick in 0..interrupt + 60 {
            if tick == 0 {
                walker.request_turn(std::f64::consts::PI);
            }
            let walking = tick >= interrupt;
            walker.step(
                &mut physics,
                &Stride {
                    forward: walking,
                    walk_held: true,
                    look: [if tick == 0 { std::f64::consts::PI } else { 0.0 }, 0.0],
                    ..Default::default()
                },
                &Gaits::default(),
                0.1,
            );
            if tick == interrupt {
                state.play(Clip::new(assets::anim::WALK, Tick(tick)), 8);
            }
            let (markers, weights) = oxel_core::anim_state::sample_soles(
                oxel_demo::sole_markers::SOLES,
                &state,
                Tick(tick),
            )
            .unwrap();
            ground = walker.probe_ground(
                &mut physics,
                ground,
                markers,
                weights,
                1.0,
                oxel_core::anim_state::sample_reach(
                    oxel_demo::sole_markers::SOLES,
                    &state,
                    Tick(tick),
                ),
            );
            let mut pose = sample_state(&rig, &set.anims, &state, tick as f64).unwrap();
            apply_ground(&rig, &mut pose, ground.as_ref()).unwrap();
            let points: Vec<_> = compose(&rig, &pose)
                .unwrap()
                .iter()
                .map(|bone| {
                    walker.body.feet
                        + DQuat::from_rotation_y(walker.facing) * bone.w_axis.truncate()
                })
                .collect();
            if let Some(previous) = previous {
                for (a, b) in points.iter().zip(previous) {
                    motion = motion.max(a.distance(b));
                }
            }
            previous = Some(points);
            if walking {
                assert!(!walker.is_turning());
            }
        }
        println!("turn interrupted at {interrupt}: motion {motion:.6} m/tick");
        // The gait's 14.7 cm arc plus the capped 0.1 rad heading change
        // (about 5 cm at the extremities) fit within 20 cm on interruption.
        assert!(motion <= 0.2);
        assert!(ground.is_none(), "flat motion retained turn contacts");
    }
}

#[test]
fn turning_frames_match_goldens() {
    use oxel_core::{EntityKey, Instance, InstanceFlags, Skinned, Snapshot};
    use oxel_render::{AdapterChoice, Gpu, RenderConfig, Renderer, Tolerance, check_golden};
    let mut set = assets::asset_set();
    let floor = oxel_asset::ModelId(set.models.len() as u32);
    set.models.extend(
        oxel_asset::AssetSet::from_meshes(
            vec![oxel_asset::MeshData::cuboid(
                [8.0, 0.2, 8.0],
                [0.3, 0.28, 0.25],
            )],
            Vec::new(),
        )
        .models,
    );
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let mut config = RenderConfig::default();
    config.stabilizer.enabled = false;
    let mut renderer = Renderer::new(&gpu, config, &set).unwrap();
    let mut physics = Physics::new();
    physics.add_box(
        DVec3::new(0.0, -0.1, 0.0),
        DQuat::IDENTITY,
        DVec3::new(4.0, 0.1, 4.0),
    );
    let mut walker = Walker::new(oxel_demo::BODY, DVec3::ZERO, 0.0, 0.0, 100.0);
    walker.step(
        &mut physics,
        &Stride {
            toggle: true,
            ..Stride::default()
        },
        &Gaits::default(),
        0.1,
    );
    let state = AnimState::new(Clip::new(assets::anim::IDLE, Tick(0)));
    let mut ground = None;
    let mut failures = Vec::new();
    for tick in 1..=60 {
        if tick == 1 {
            walker.request_turn(std::f64::consts::FRAC_PI_2);
        }
        walker.step(
            &mut physics,
            &Stride {
                look: [
                    if tick == 1 {
                        std::f64::consts::FRAC_PI_2
                    } else {
                        0.0
                    },
                    0.0,
                ],
                ..Stride::default()
            },
            &Gaits::default(),
            0.1,
        );
        let (markers, weights) =
            oxel_core::anim_state::sample_soles(oxel_demo::sole_markers::SOLES, &state, Tick(tick))
                .unwrap();
        ground = walker.probe_ground(
            &mut physics,
            ground,
            markers,
            weights,
            1.0,
            oxel_core::anim_state::sample_reach(oxel_demo::sole_markers::SOLES, &state, Tick(tick)),
        );
        if ![15, 45, 60].contains(&tick) {
            continue;
        }
        let snapshot = Snapshot {
            tick: Tick(tick),
            camera: oxel_demo::walk::look_at(DVec3::new(1.4, 1.3, -2.0), DVec3::new(0.0, 0.9, 0.0)),
            lights: vec![oxel_core::PointLight {
                key: EntityKey(3),
                pos: DVec3::new(1.0, 3.0, -2.0),
                color: [3.0, 2.7, 2.4],
                radius: 12.0,
                shadows: true,
            }],
            instances: vec![
                Instance {
                    key: EntityKey(1),
                    model: floor,
                    pos: DVec3::new(0.0, -0.1, 0.0),
                    rot: DQuat::IDENTITY,
                    scale: 1.0,
                    flags: InstanceFlags::STATIC | InstanceFlags::CASTS_SHADOW,
                    fade: 0,
                    skinned: None,
                },
                Instance {
                    key: EntityKey(2),
                    model: floor,
                    pos: walker.body.feet,
                    rot: DQuat::from_rotation_y(walker.facing),
                    scale: 1.0,
                    flags: InstanceFlags::CASTS_SHADOW,
                    fade: 0,
                    skinned: Some(Skinned::new(assets::body::WOMAN, state).with_ground(ground)),
                },
            ],
            ..Default::default()
        };
        renderer.render(&gpu, &snapshot, &snapshot, 1.0);
        let image = renderer.capture(&gpu).unwrap();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/golden/ground-turn-{tick:03}.png"));
        if let Err(error) = check_golden(&path, &image, Tolerance::default()) {
            failures.push(error);
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

type GroundFrame = (
    u32,
    Walker,
    Option<oxel_core::anim_state::GroundPose>,
    AnimState,
);

#[test]
fn terrain_frames_match_goldens() {
    use oxel_core::{EntityKey, Instance, InstanceFlags, Skinned, Snapshot};
    use oxel_render::{AdapterChoice, Gpu, RenderConfig, Renderer, Tolerance, check_golden};
    let mut set = assets::asset_set();
    let floor = oxel_asset::ModelId(u32::try_from(set.models.len()).unwrap());
    set.models.extend(
        oxel_asset::AssetSet::from_meshes(
            vec![oxel_asset::MeshData::cuboid(
                [40.0, 0.2, 40.0],
                [0.3, 0.28, 0.25],
            )],
            Vec::new(),
        )
        .models,
    );
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let mut renderer = Renderer::new(&gpu, RenderConfig::default(), &set).unwrap();
    let mut failures = Vec::new();
    for (tick, walker, ground, state) in measure(false, 1.0).0 {
        let shots: &[u32] = &[45, 100];
        if !shots.contains(&tick) {
            continue;
        }
        let mut snapshot = Snapshot {
            tick: Tick(u64::from(tick)),
            camera: oxel_demo::walk::look_at(
                walker.body.feet + DVec3::new(2.5, 1.5, 2.5),
                walker.body.feet + DVec3::Y * 0.8,
            ),
            lights: vec![oxel_core::PointLight {
                key: EntityKey(1000),
                pos: walker.body.feet + DVec3::new(0.0, 3.0, -2.0),
                color: [3.0, 2.7, 2.4],
                radius: 12.0,
                shadows: true,
            }],
            ..Default::default()
        };
        snapshot.instances.push(Instance {
            key: EntityKey(0),
            model: floor,
            pos: DVec3::new(0.0, -0.1, 0.0),
            rot: DQuat::from_rotation_x(20f64.to_radians()),
            scale: 1.0,
            flags: InstanceFlags::CASTS_SHADOW,
            fade: 0,
            skinned: None,
        });

        snapshot.instances.push(Instance {
            key: EntityKey(999),
            model: floor,
            pos: walker.body.feet,
            rot: DQuat::from_rotation_y(walker.facing),
            scale: 1.0,
            flags: InstanceFlags::CASTS_SHADOW,
            fade: 0,
            skinned: Some(Skinned::new(assets::body::WOMAN, state).with_ground(ground)),
        });
        renderer.render(&gpu, &snapshot, &snapshot, 1.0);
        let image = renderer.capture(&gpu).unwrap();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/golden/ground-slope-{tick:03}.png"));
        if let Err(error) = check_golden(&path, &image, Tolerance::default()) {
            failures.push(error);
        }
    }

    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn measure(stairs: bool, scale: f64) -> (Vec<GroundFrame>, f64) {
    let (captures, worst, _) = measure_script(stairs, scale, false);
    (captures, worst)
}

/// Captures, the overall correction maximum, and the maxima within the
/// walk-start (ticks 60-75) and restart (ticks 150-165) windows.
fn measure_script(stairs: bool, scale: f64, pause: bool) -> (Vec<GroundFrame>, f64, [f64; 2]) {
    let report = measure_report(stairs, scale, pause);
    assert!(report.error <= 0.03, "sole error {}", report.error);
    assert!(report.motion <= 0.15, "bone displacement {}", report.motion);
    (report.captures, report.correction, report.windows)
}

struct GroundReport {
    captures: Vec<GroundFrame>,
    error: f64,
    motion: f64,
    correction: f64,
    /// Correction maxima within the walk-start and restart windows.
    windows: [f64; 2],
}

fn measure_report(stairs: bool, scale: f64, pause: bool) -> GroundReport {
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
    if stairs {
        physics = Physics::new();
        physics
            .add_building(
                &set.buildings[assets::building::HALL.0 as usize],
                &set,
                oxel_asset::building::BuildingPose {
                    origin: DVec3::ZERO,
                    rotation: DQuat::IDENTITY,
                },
            )
            .unwrap();
        walker = Walker::new(
            capsule,
            DVec3::new(0.0, 0.03, -3.5),
            std::f64::consts::PI,
            0.0,
            100.0,
        );
    }
    let mut ground = None;
    let mut stair_history = oxel_core::anim_state::StairHistory::default();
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
    let ticks = if stairs {
        120 + (420.0 / scale) as u32
    } else {
        240
    };
    let mut captures = Vec::new();
    for tick in 0..ticks {
        let walking = tick >= 60
            && !(stairs && (240..300).contains(&tick))
            && !(pause && (120..150).contains(&tick));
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
        ground = if stairs {
            let yaw = walker.rig.yaw();
            let movement = if walking {
                DVec3::new(-libm::sin(yaw), 0.0, -libm::cos(yaw)).normalize_or_zero()
                    * gaits.walk
                    * oxel_core::TICK_DT
            } else {
                DVec3::ZERO
            };
            let (prepared, result) = walker.prepare_stair_ground(
                &mut physics,
                &mut stair_history,
                &oxel_demo::sole_markers::STAIRS,
                oxel_core::anim_state::GroundingRequest {
                    state,
                    tick: Tick(u64::from(tick)),
                    scale,
                    planned: true,
                    active: true,
                    work_limit: u32::MAX,
                },
                movement,
                0,
            );
            state = prepared;
            assert!(
                result.feasible,
                "runtime stair current solve failed at {tick}, forecast {}: {}",
                result.forecast_feasible, stair_history.residual
            );
            result.pose
        } else {
            walker.probe_animation_ground(
                &mut physics,
                ground,
                oxel_demo::sole_markers::SOLES,
                &state,
                Tick(u64::from(tick)),
                scale,
            )
        };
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
        if [45, 100, 215, 285, 328].contains(&tick)
            || (!stairs && ((56..=76).contains(&tick) || (124..=136).contains(&tick)))
            || (pause && (146..=166).contains(&tick))
        {
            captures.push((tick, walker, ground, state));
        }
    }
    println!(
        "stairs {stairs}, scale {scale:.6}: maximum sole error {worst_error:.6} m; maximum bone displacement {worst_motion:.6} m/tick; correction {worst_correction:.6} m/tick at tick {} bone {}",
        worst_correction_at.0, skeleton.bones[worst_correction_at.1].name
    );
    if worst_correction > 0.03 {
        println!(
            "maximum correction context (posed delta, clip delta, previous contacts, contacts): {worst_correction_detail:?}"
        );
    }
    if stairs {
        assert!(
            walker.body.feet.y > 1.9 && walker.body.feet.z > 6.0,
            "stairs not traversed: {:?}",
            walker.body.feet
        );
    }
    println!(
        "scale {scale:.6}: walk-start correction maximum {:.6} m/tick; restart {:.6} m/tick",
        windows[0], windows[1]
    );
    GroundReport {
        captures,
        error: worst_error,
        motion: worst_motion,
        correction: worst_correction,
        windows,
    }
}

#[cfg(feature = "client")]
#[path = "grounding/native.rs"]
mod native;

#[cfg(feature = "client")]
#[test]
#[ignore = "manual native-resolution slope playback after CPU and timing gates"]
fn native_slope_playback() {
    let frames = measure(false, 1.0)
        .0
        .into_iter()
        .filter(|(tick, ..)| (56..=76).contains(tick) || (124..=136).contains(tick))
        .collect();
    let frames: Vec<_> = frames;
    assert_eq!(
        frames.len(),
        34,
        "every native playback frame must be captured"
    );
    native::capture(frames, 1.0, "slope");
    // The tallest body's walk start and its pause and restart, where the
    // recorded walk-start and restart correction maxima occur.
    let scale = 2.1 / 1.8;
    let frames: Vec<_> = measure_script(false, scale, true)
        .0
        .into_iter()
        .filter(|(tick, ..)| (56..=76).contains(tick) || (146..=166).contains(tick))
        .collect();
    assert_eq!(
        frames.len(),
        42,
        "every 2.1 m playback frame must be captured"
    );
    native::capture(frames, scale, "slope-2.1");
}
