//! Real posed-rig coverage for deterministic grounding detail changes.
use oxel_anim::{Rig, apply_ground, compose, sample_state};
use oxel_core::anim_state::{GroundingRequest, LegReach, SoleTrack};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{AnimState, Clip, Tick, save::GameState};
use oxel_demo::{assets, sole_markers};
use oxel_physics::{Gaits, HitFilter, Physics, Stride, Walker};

#[test]
fn inactive_mode_fades_in_eight_ticks_and_restores() {
    let mut physics = Physics::new();
    physics.add_box(
        DVec3::new(0.0, -0.1, 0.0),
        DQuat::from_rotation_x(20f64.to_radians()),
        DVec3::new(20.0, 0.1, 20.0),
    );
    let mut walker = Walker::new(oxel_demo::BODY, DVec3::new(0.0, 0.1, 0.0), 0.0, 0.0, 100.0);
    let state = AnimState::new(Clip::new(assets::anim::IDLE, Tick(0)));
    let mut ground = None;
    let mut saved = None;
    for tick in 0..40 {
        walker.step(&mut physics, &Stride::default(), &Gaits::default(), 0.1);
        let request = GroundingRequest {
            state,
            tick: Tick(tick),
            scale: 1.0,
            planned: false,
            active: tick < 32,
            work_limit: 0,
        };
        ground = walker
            .probe_animation_ground_lod(&mut physics, ground, sole_markers::SOLES, request)
            .pose;
        if let Some((ref mut restored, ref mut contact)) = saved {
            Walker::step(
                restored,
                &mut physics,
                &Stride::default(),
                &Gaits::default(),
                0.1,
            );
            *contact = Walker::probe_animation_ground_lod(
                restored,
                &mut physics,
                *contact,
                sole_markers::SOLES,
                request,
            )
            .pose;
            assert_eq!(walker, *restored);
            assert_eq!(ground, *contact);
        }
        if tick == 34 {
            let mut save = GameState::default();
            save.put("walker", &walker).unwrap();
            save.put("ground", &ground).unwrap();
            saved = Some((save.get("walker").unwrap(), save.get("ground").unwrap()));
        }
        if (32..39).contains(&tick) {
            assert_eq!(
                walker.ground_transition.map(|t| u64::from(t.elapsed)),
                Some(tick - 31)
            );
            assert!(ground.is_some());
        }
        if tick == 39 {
            assert!(ground.is_none());
            assert!(walker.ground_transition.is_none());
        }
    }
}

#[test]
fn island_water_modes_fade_without_correction_pops() {
    use oxel_core::{InputFrame, InputScript, SimRunner};
    use oxel_demo::{
        Act,
        island::{Island, Islander},
    };
    let script = InputScript::<Act>::parse(include_str!("scripts/island.input.ron")).unwrap();
    let frames = script.compile().unwrap();
    let set = assets::asset_set();
    let skeleton = &set.skeletons[usize::try_from(assets::skeleton::WOMAN.0).unwrap()];
    let rig = Rig::new(assets::skeleton::WOMAN, skeleton);
    let mut runner = SimRunner::<Island>::new(script.seed).unwrap();
    let mut previous: Option<Vec<DVec3>> = None;
    let mut worst = 0.0_f64;
    let mut neutral_in_water = 0;
    for tick in 0..script.ticks {
        runner
            .step(
                frames
                    .get(usize::try_from(tick).unwrap())
                    .unwrap_or(&InputFrame::default()),
            )
            .unwrap();
        let her = *runner.sim.world.query::<&Islander>().iter().next().unwrap();
        let mut pose = sample_state(
            &rig,
            &set.anims,
            &her.anim,
            f64::from(u32::try_from(runner.curr().tick.0).unwrap()),
        )
        .unwrap();
        let original = compose(&rig, &pose).unwrap();
        apply_ground(&rig, &mut pose, her.ground.as_ref()).unwrap();
        let posed = compose(&rig, &pose).unwrap();
        let correction: Vec<_> = posed
            .iter()
            .zip(&original)
            .map(|(p, o)| p.w_axis.truncate() - o.w_axis.truncate())
            .collect();
        if tick > 30
            && let Some(previous) = &previous
        {
            for (i, (a, b)) in correction.iter().zip(previous).enumerate() {
                let change = a.distance(*b);
                worst = worst.max(change);
                let _ = i;
            }
        }
        if her.swimmer.mode == oxel_physics::WaterMode::Swimming && her.ground.is_none() {
            neutral_in_water += 1;
        }
        previous = Some(correction);
    }
    println!("island maximum correction {worst:.9} m; neutral swimming ticks {neutral_in_water}");
    assert!(neutral_in_water > 0);
}

#[test]
fn slope_turns_start_and_finish_without_correction_pops() {
    let set = assets::asset_set();
    let skeleton = &set.skeletons[usize::try_from(assets::skeleton::WOMAN.0).unwrap()];
    let rig = Rig::new(assets::skeleton::WOMAN, skeleton);
    let mut worst = [0.0_f64; 2];
    let feet = ["foot_l", "ball_l", "foot_r", "ball_r"]
        .map(|name| skeleton.bones.iter().position(|b| b.name == name).unwrap());
    for height in [1.4, 1.8, 2.1] {
        for walked in [false, true] {
            for (degrees, expected_ticks) in [
                (-180.0_f64, 120),
                (-130.0, 87),
                (-90.0, 60),
                (90.0, 60),
                (130.0, 87),
                (180.0, 120),
            ] {
                let scale = height / 1.8;
                let mut physics = Physics::new();
                physics.add_box(
                    DVec3::new(0.0, -0.1, 0.0),
                    DQuat::from_rotation_x(20f64.to_radians()),
                    DVec3::new(20.0, 0.1, 20.0),
                );
                let mut walker = Walker::new(
                    oxel_physics::Capsule {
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
                let mut ground = None;
                let mut previous: Option<(Vec<DVec3>, Vec<DVec3>)> = None;
                let start = if walked { 200 } else { 120 };
                let mut measured = [0.0_f64; 2];
                let mut ticks = [0; 2];
                let mut bones = [0; 2];
                let mut turn_ticks = 0;
                let mut anchors = [None; 2];
                let mut slide = 0.0_f64;
                let mut sole_error = 0.0_f64;
                let mut restored =
                    Vec::<(Walker, Option<oxel_core::anim_state::GroundPose>)>::new();
                for tick in 0..400_u32 {
                    let walking = walked && (60..150).contains(&tick);
                    if tick == start {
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
                        state.play(Clip::new(animation, Tick(u64::from(tick))), 8);
                    }
                    ground = walker.probe_animation_ground(
                        &mut physics,
                        ground,
                        sole_markers::SOLES,
                        &state,
                        Tick(u64::from(tick)),
                        scale,
                    );
                    for (resumed, contact) in &mut restored {
                        resumed.step(&mut physics, &input, &gaits, 0.1);
                        *contact = resumed.probe_animation_ground(
                            &mut physics,
                            *contact,
                            sole_markers::SOLES,
                            &state,
                            Tick(u64::from(tick)),
                            scale,
                        );
                        assert_eq!(ground, *contact, "restored turn at {tick}");
                        assert_eq!(walker, *resumed);
                    }
                    if [start + 1, start + 59, start + 61].contains(&tick) {
                        let mut save = GameState::default();
                        save.put("walker", &walker).unwrap();
                        save.put("ground", &ground).unwrap();
                        restored.push((save.get("walker").unwrap(), save.get("ground").unwrap()));
                    }
                    turn_ticks += u32::from(walker.turning.is_some());
                    let mut pose = sample_state(&rig, &set.anims, &state, f64::from(tick)).unwrap();
                    let original = compose(&rig, &pose).unwrap();
                    apply_ground(&rig, &mut pose, ground.as_ref()).unwrap();
                    let posed = compose(&rig, &pose).unwrap();
                    let correction: Vec<_> = posed
                        .iter()
                        .zip(&original)
                        .map(|(p, o)| (p.w_axis.truncate() - o.w_axis.truncate()) * scale)
                        .collect();
                    let positions: Vec<_> = posed
                        .iter()
                        .map(|p| {
                            walker.body.feet
                                + DQuat::from_rotation_y(walker.facing)
                                    * p.w_axis.truncate()
                                    * scale
                        })
                        .collect();
                    if let Some(turn) = walker.turning {
                        let first = usize::from(turn.angle < 0.0);
                        let planted = if turn.tick <= turn.duration.get() / 2 {
                            1 - first
                        } else {
                            first
                        };
                        anchors[1 - planted] = None;
                        let at = [
                            positions[feet[2 * planted]],
                            positions[feet[2 * planted + 1]],
                        ];
                        let anchor = *anchors[planted].get_or_insert(at);
                        for (at, anchor) in at.into_iter().zip(anchor) {
                            slide = slide.max(at.distance(anchor));
                        }
                        let ball = feet[2 * planted + 1];
                        let at = positions[ball];
                        let support = physics
                            .ray_cast(at + DVec3::Y, -DVec3::Y, 2.0, HitFilter::WORLD)
                            .unwrap();
                        sole_error = sole_error
                            .max((at.y - original[ball].w_axis.y * scale - support.point.y).abs());
                    }
                    if tick > 30
                        && let Some((old_positions, old_correction)) = &previous
                    {
                        for i in 0..positions.len() {
                            for (j, distance) in [
                                correction[i].distance(old_correction[i]),
                                positions[i].distance(old_positions[i]),
                            ]
                            .into_iter()
                            .enumerate()
                            {
                                if distance > measured[j] {
                                    measured[j] = distance;
                                    ticks[j] = tick;
                                    bones[j] = i;
                                }
                            }
                        }
                    }
                    previous = Some((positions, correction));
                }
                assert_eq!(turn_ticks, expected_ticks);
                assert!((walker.facing - degrees.to_radians()).abs() < 1e-8);
                assert!(
                    walker.ground_mode == Some(oxel_core::anim_state::GroundSupportMode::Ordinary),
                    "turn never returned to planned grounding"
                );
                assert!(
                    walker.ground_transition.is_none(),
                    "fixed transition never completed"
                );
                println!(
                    "slope turn height {height}, walked {walked}, angle {degrees}: correction {:.9} at {} {}, absolute {:.9} at {} {}",
                    measured[0],
                    ticks[0],
                    skeleton.bones[bones[0]].name,
                    measured[1],
                    ticks[1],
                    skeleton.bones[bones[1]].name
                );
                println!("slope turn planted drift {slide:.9} m, sole error {sole_error:.9} m");
                assert!(slide <= 0.05, "slope turn planted drift {slide} m");
                assert!(sole_error <= 0.03, "slope turn sole error {sole_error} m");
                for i in 0..2 {
                    worst[i] = worst[i].max(measured[i]);
                }
            }
        }
    }
    println!(
        "conventional completed-turn correction maximum {} m",
        worst[0]
    );
    assert!(
        worst[1] <= 0.15,
        "slope turn absolute motion {} m",
        worst[1]
    );
}

#[test]
fn invalid_geometry_and_zero_budget_fall_back_without_panics() {
    let mut physics = Physics::new();
    physics.add_box(
        DVec3::new(0.0, -0.1, 0.0),
        DQuat::from_rotation_x(20f64.to_radians()),
        DVec3::new(20.0, 0.1, 20.0),
    );
    let state = AnimState::new(Clip::new(assets::anim::IDLE, Tick(0)));
    for (length, upper) in [
        (f64::NAN, 0.4),
        (f64::INFINITY, 0.4),
        (0.0, 0.4),
        (0.8, f64::NAN),
        (0.8, f64::INFINITY),
        (0.8, 0.0),
        (0.8, 0.9),
    ] {
        let leg = LegReach {
            axis: [0.0, -1.0, 0.0],
            inactive_bias: [0.0; 3],
            upper,
            length,
            flex: 0.1,
            hip: [0.0, 0.8, 0.0],
            ankle: [0.0, 0.0, 0.0],
            sole: [0.0, 0.0, 0.0],
        };
        let tracks = [SoleTrack {
            legs: Box::leak(Box::new([[leg; 2]; 2])),
            frames: &[[[0.0; 3]; 2]; 2],
            looped: true,
            rest_height: [0.0; 2],
        }];
        let mut walker = Walker::new(oxel_demo::BODY, DVec3::ZERO, 0.0, 0.0, 100.0);
        walker.body.grounded = true;
        let result = walker.probe_animation_ground_lod(
            &mut physics,
            None,
            &tracks,
            GroundingRequest {
                state,
                tick: Tick(0),
                scale: 1.0,
                planned: true,
                active: true,
                work_limit: 32,
            },
        );
        assert!(result.pose.is_none());
        assert_eq!(result.work, 0);
        assert!(!result.feasible);
    }
    let mut walker = Walker::new(oxel_demo::BODY, DVec3::new(0.0, 0.1, 0.0), 0.0, 0.0, 100.0);
    walker.step(&mut physics, &Stride::default(), &Gaits::default(), 0.1);
    let result = walker.probe_animation_ground_lod(
        &mut physics,
        None,
        sole_markers::SOLES,
        GroundingRequest {
            state,
            tick: Tick(0),
            scale: 1.0,
            planned: true,
            active: true,
            work_limit: 0,
        },
    );
    assert_eq!(result.work, 0);
    if let Some(pose) = result.pose {
        assert!(pose.lowering.is_finite());
        assert!(
            pose.feet
                .iter()
                .all(|f| f.sole.iter().chain(&f.normal).all(|v| v.is_finite()))
        );
    }
}
