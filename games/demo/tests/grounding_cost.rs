//! Manual release timing of the complete streamed island simulation.
use oxel_core::glam::DVec3;
use oxel_core::{InputFrame, InputScript, SimRunner};
use oxel_demo::{
    Act,
    island::{Island, Islander},
};

#[test]
#[ignore = "serial release cancellation timing for both selected walkers on a quiet machine"]
#[expect(
    clippy::disallowed_methods,
    reason = "test timing never controls simulation"
)]
fn simultaneous_cancellation_recovery_cost() {
    use oxel_core::anim_state::{GroundingPolicy, GroundingRequest};
    use oxel_core::glam::DQuat;
    use oxel_core::{AnimState, Clip, EntityKey, Tick};
    use oxel_demo::{assets, sole_markers};
    use oxel_physics::{Capsule, Gaits, Physics, Stride, Walker};
    let mut all = Vec::new();
    let mut peak_work = 0;
    let mut worst_p95 = 0.0_f64;
    for height in [1.4, 1.8, 2.1] {
        let scale = height / 1.8;
        for degrees in [-180.0_f64, -90.0, 90.0, 180.0] {
            for offset in 5..=59 {
                let mut physics = Physics::new();
                physics.add_box(
                    DVec3::new(0.0, -0.1, 0.0),
                    DQuat::from_rotation_x(20f64.to_radians()),
                    DVec3::new(20.0, 0.1, 20.0),
                );
                let mut walkers = [0.0, 2.0].map(|x| {
                    Walker::new(
                        Capsule {
                            radius: oxel_demo::BODY.radius * scale,
                            height: oxel_demo::BODY.height * scale,
                        },
                        DVec3::new(x, 0.1, 0.0),
                        0.0,
                        0.0,
                        100.0,
                    )
                });
                let mut grounds = [None; 2];
                let mut state = AnimState::new(Clip::new(assets::anim::IDLE, Tick(0)));
                let mut policy = GroundingPolicy::default();
                let mut gaits = Gaits::default();
                gaits.walk *= scale;
                let mut times = Vec::new();
                for tick in 0..420_u32 {
                    let start = std::time::Instant::now();
                    let walking = (60..150).contains(&tick) || (200 + offset..320).contains(&tick);
                    if tick == 200 {
                        for walker in &mut walkers {
                            walker.request_turn(walker.facing + degrees.to_radians());
                        }
                    }
                    let input = Stride {
                        toggle: tick == 0,
                        forward: walking,
                        walk_held: true,
                        ..Default::default()
                    };
                    for walker in &mut walkers {
                        walker.step(&mut physics, &input, &gaits, 0.1);
                    }
                    let animation = if walking {
                        assets::anim::WALK
                    } else {
                        assets::anim::IDLE
                    };
                    let at_tick = Tick(u64::from(tick));
                    if state.current.anim != animation {
                        state.play(Clip::new(animation, at_tick), 8);
                    }
                    let candidates = [
                        (EntityKey(0), walkers[0].body.feet),
                        (EntityKey(1), walkers[1].body.feet),
                    ];
                    policy.begin_tick(EntityKey(0), walkers[0].body.feet, &candidates);
                    for i in 0..2 {
                        let result = walkers[i].probe_animation_ground_lod(
                            &mut physics,
                            grounds[i],
                            sole_markers::SOLES,
                            GroundingRequest {
                                state,
                                tick: at_tick,
                                scale,
                                planned: policy.planned(candidates[i].0),
                                active: true,
                                work_limit: policy.remaining,
                            },
                        );
                        assert!(result.work <= policy.remaining, "shared budget at {tick}");
                        policy.charge(result.work);
                        grounds[i] = result.pose;
                        if (208 + offset..320).contains(&tick) || tick >= 328 {
                            assert!(
                                walkers[i].ground_transition.is_none(),
                                "eight-tick transition at {tick}"
                            );
                        }
                    }
                    peak_work = peak_work.max(policy.work_budget - policy.remaining);
                    if (200 + offset..320).contains(&tick) {
                        times.push(start.elapsed().as_secs_f64() * 1000.0);
                    }
                }
                times.sort_by(f64::total_cmp);
                let p95 = times[times.len() * 95 / 100];
                worst_p95 = worst_p95.max(p95);
                all.extend(times);
            }
        }
    }
    all.sort_by(f64::total_cmp);
    println!(
        "two selected walkers, 660 simultaneous cancellations: p95 {:.6} ms, p99 {:.6}, max {:.6}, worst-case p95 {worst_p95:.6}, peak shared work {peak_work}",
        all[all.len() * 95 / 100],
        all[all.len() * 99 / 100],
        all.last().unwrap()
    );
    assert!(
        worst_p95 < 2.0,
        "cancellation exceeds 2 ms tick budget: {worst_p95}"
    );
}

#[test]
#[ignore = "serial release profiling on a quiet machine; full island and four additional walkers"]
fn island_with_four_grounded_walkers_cost() {
    let defaults = oxel_core::anim_state::GroundingPolicy::default();
    let (p95, full_ticks, max_sloped) = measure(defaults.nearest, defaults.work_budget);
    assert_eq!(
        max_sloped, 5,
        "the workload must exercise five slope corrections"
    );
    assert!(
        full_ticks > 100,
        "the workload must include sustained full planning of the selected walkers"
    );
    assert!(p95 < 2.0, "full island exceeds 2 ms tick budget: {p95}");
}

#[test]
#[ignore = "serial release calibration of nearest-count and deterministic budget defaults"]
fn island_grounding_policy_grid() {
    for nearest in [0, 1, 2, 4] {
        for budget in [64, 128, 256] {
            measure(nearest, budget);
        }
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "profiling only; elapsed time never changes simulation state"
)]
fn measure(nearest: usize, budget: u32) -> (f64, usize, usize) {
    let script = InputScript::<Act>::parse(include_str!("scripts/island.input.ron")).unwrap();
    let frames = script.compile().unwrap();
    let mut runner = SimRunner::<Island>::new(script.seed).unwrap();
    let (feet, yaw) = {
        let mut query = runner.sim.world.query::<&Islander>();
        let her = query.iter().next().unwrap();
        (her.swimmer.walker.body.feet, her.swimmer.walker.rig.yaw())
    };
    for offset in [-4.0, -2.0, 2.0, 4.0] {
        let mut pos = feet + DVec3::X * offset;
        pos.y = runner.game.world().height_at(pos.x, pos.z) + 0.1;
        runner
            .game
            .add_walker(&mut runner.sim, pos, yaw + std::f64::consts::FRAC_PI_2);
    }
    runner.game.grounding_policy().range = 256.0;
    runner.game.grounding_policy().nearest = nearest;
    runner.game.grounding_policy().work_budget = budget;
    let mut times = Vec::new();
    let mut full_ticks = 0;
    let mut max_sloped = 0;
    for tick in 0..script.ticks {
        let start = std::time::Instant::now();
        runner
            .step(
                frames
                    .get(usize::try_from(tick).unwrap())
                    .unwrap_or(&InputFrame::default()),
            )
            .unwrap();
        times.push(start.elapsed().as_secs_f64() * 1000.0);
        let policy = runner.game.grounding_policy();
        assert!(policy.remaining <= policy.work_budget);
        let mut planned = 0;
        let mut sloped = 0;
        for her in runner.sim.world.query::<&Islander>().iter() {
            if her.ground.is_some() {
                planned += 1;
            }
            if her.ground.is_some_and(|g| {
                g.feet
                    .iter()
                    .any(|f| (DVec3::from_array(f.normal) - DVec3::Y).length() > 0.001)
            }) {
                sloped += 1;
            }
        }
        if planned > 0 {
            full_ticks += 1;
        }
        max_sloped = max_sloped.max(sloped);
    }
    times.sort_by(f64::total_cmp);
    let mean = times.iter().sum::<f64>() / f64::from(u32::try_from(times.len()).unwrap());
    let p95 = times[times.len() * 95 / 100];
    println!(
        "full island, player + 4 walkers, N {nearest}, budget {budget}, {} ticks: mean {mean:.6} ms, p50 {:.6}, p95 {p95:.6}, p99 {:.6}, max {:.6}; grounded {full_ticks} ticks, max sloped {max_sloped}",
        times.len(),
        times[times.len() / 2],
        times[times.len() * 99 / 100],
        times.last().unwrap()
    );
    (p95, full_ticks, max_sloped)
}
