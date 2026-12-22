//! Real posed-rig coverage for deterministic grounding detail changes.
use oxel_character::{Gaits, Stride, Walker};
use oxel_core::anim_state::{GroundingRequest, LegReach, SoleTrack};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{AnimState, Clip, Tick, save::GameState};
use oxel_demo::{assets, sole_markers};
use oxel_physics::Physics;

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
