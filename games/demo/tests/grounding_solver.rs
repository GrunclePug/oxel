//! CPU-only instrumentation of the production source. Compiling it here with
//! cfg(test) exposes diagnostics without adding clocks or capture to the engine.
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{AnimState, Clip, Tick};
use oxel_demo::{assets, sole_markers};
use oxel_physics::{Capsule, Character, HitFilter, Physics};

#[path = "../../../crates/oxel-physics/tests/support/grounding_planner_reference.rs"]
#[expect(
    dead_code,
    reason = "this reference harness does not use the metric factor API"
)]
mod instrumented;

#[test]
fn slope_forecast_repeats_requested_movement() {
    use instrumented::{Gaits, Stride, Walker};
    let mut physics = Physics::new();
    physics.add_box(
        DVec3::new(0.0, -0.1, 0.0),
        DQuat::from_rotation_x(20f64.to_radians()),
        DVec3::new(20.0, 0.1, 20.0),
    );
    let mut walker = Walker::new(oxel_demo::BODY, DVec3::new(0.0, 0.1, 0.0), 0.0, 0.0, 100.0);
    let stride = Stride {
        forward: true,
        walk_held: true,
        ..Stride::default()
    };
    let mut previous = walker.body.feet;
    for _ in 0..80 {
        previous = walker.body.feet;
        walker.step(&mut physics, &stride, &Gaits::default(), 0.1);
    }
    let observed = (walker.body.feet - previous).with_y(0.0);
    let requested = -DVec3::Z * Gaits::default().walk * oxel_core::TICK_DT;
    let mut repeated_observed = walker.body;
    let mut repeated_requested = walker.body;
    let mut observed_error = 0.0_f64;
    let mut requested_error = 0.0_f64;
    for _ in 0..16 {
        walker.step(&mut physics, &stride, &Gaits::default(), 0.1);
        repeated_observed.step(&mut physics, observed);
        repeated_requested.step(&mut physics, requested);
        observed_error = observed_error.max(repeated_observed.feet.distance(walker.body.feet));
        requested_error = requested_error.max(repeated_requested.feet.distance(walker.body.feet));
    }
    println!("slope forecast: observed {observed_error:.9} m, requested {requested_error:.9} m");
    assert!(requested_error < 1e-9);
    assert!((observed_error - 0.046900639).abs() < 1e-9);
}

#[test]
#[ignore = "serial release CPU performance diagnosis, writes target/grounding-solver"]
fn stress_solver_diagnosis() {
    diagnose(None);
}

#[test]
#[ignore = "serial release CPU prototype diagnosis"]
fn stress_conic_diagnosis() {
    diagnose(Some(0.000001));
}

#[expect(
    clippy::disallowed_methods,
    reason = "test-only timing, never simulation policy"
)]
fn diagnose(conic: Option<f64>) {
    use instrumented::{Gaits, Stride, Walker, diagnostics};
    diagnostics::use_conic(conic);
    let out =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/grounding-solver");
    std::fs::create_dir_all(&out).unwrap();
    let mut physics = Physics::new();
    physics.add_box(
        DVec3::new(0.0, -0.1, 0.0),
        DQuat::from_rotation_x(20f64.to_radians()),
        DVec3::new(20.0, 0.1, 20.0),
    );
    let mut walker = Walker::new(oxel_demo::BODY, DVec3::new(0.0, 0.1, 0.0), 0.0, 0.0, 100.0);
    let mut contact = None;
    let mut state = AnimState::new(Clip::new(assets::anim::IDLE, Tick(0)));
    println!(
        "tick,clip,phase,total_ms,forecast_ms,construction_ms,qp_ms,search_ms,outer,sweeps,trials,rows,initial,worst_initial_dt,worst_initial,final,worst_final_dt,worst_final,qp_last,qp_max,exit"
    );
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
        diagnostics::reset();
        let start = std::time::Instant::now();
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
        contact = walker.probe_animation_ground(
            &mut physics,
            contact,
            sole_markers::SOLES,
            &state,
            Tick(tick),
            1.0,
        );
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        let s = diagnostics::take();
        println!(
            "{tick},{animation:?},{},{ms:.6},{:.6},{:.6},{:.6},{:.6},{},{},{},{},{:.12},{},{},{:.12},{},{},{:.12},{:.12},{}",
            tick - state.current.start.0,
            s.forecast_ms,
            s.construction_ms,
            s.qp_ms,
            s.search_ms,
            s.outer,
            s.sweeps,
            s.trials,
            s.rows,
            s.initial.0,
            s.initial.1,
            s.initial.2,
            s.final_residual.0,
            s.final_residual.1,
            s.final_residual.2,
            s.qp_last,
            s.qp_max,
            s.exit
        );
        if !s.capture.is_empty() {
            std::fs::write(out.join(format!("tick-{tick:03}.txt")), &s.capture).unwrap();
        }
    }
}

#[test]
#[ignore = "isolated CPU solver replay of target/grounding-solver captures"]
fn captured_solver_window() {
    instrumented::diagnostics::use_conic(None);
    for block in include_str!("../../../crates/oxel-physics/tests/fixtures/grounding-window.txt")
        .split("tick ")
        .skip(1)
    {
        let (tick, text) = block.split_once('\n').unwrap();
        instrumented::diagnostics::reset();
        let (_, residual) = instrumented::diagnostics::replay(text);
        let s = instrumented::diagnostics::take();
        println!(
            "replay {tick} residual {residual:.12} QP {} outer {} sweeps {} exit {}",
            s.qp_last, s.outer, s.sweeps, s.exit
        );
        for line in s.iterations {
            println!("{tick}: {line}");
        }
    }
}

#[test]
#[ignore = "CPU-only structural prototype: exact banded QP instead of slow dual sweeps"]
fn captured_banded_qp() {
    instrumented::diagnostics::use_reference(true);
    instrumented::diagnostics::use_conic(None);
    for block in include_str!("../../../crates/oxel-physics/tests/fixtures/grounding-window.txt")
        .split("tick ")
        .skip(1)
    {
        let (tick, text) = block.split_once('\n').unwrap();
        instrumented::diagnostics::reset();
        let (_, residual) = instrumented::diagnostics::replay(text);
        let s = instrumented::diagnostics::take();
        println!(
            "banded {tick} residual {residual:.12} QP_ms {:.6} construction {:.6} search {:.6} outer {} trials {} exit {} worst {:?} QP_last {:.12} QP_max {:.12}",
            s.qp_ms,
            s.construction_ms,
            s.search_ms,
            s.outer,
            s.trials,
            s.exit,
            s.final_residual,
            s.qp_last,
            s.qp_max
        );
    }
}

#[test]
#[ignore = "CPU-only norm-preserving convex subproblem prototype"]
fn captured_conic_solver() {
    for weight in [0.01, 0.0001, 0.000001] {
        instrumented::diagnostics::use_conic(Some(weight));
        for block in
            include_str!("../../../crates/oxel-physics/tests/fixtures/grounding-window.txt")
                .split("tick ")
                .skip(1)
        {
            let (tick, text) = block.split_once('\n').unwrap();
            instrumented::diagnostics::reset();
            let (_, residual) = instrumented::diagnostics::replay(text);
            let s = instrumented::diagnostics::take();
            println!(
                "conic {weight} tick {tick} residual {residual:.12} QP_ms {:.6} construction {:.6} search {:.6} outer {} sweeps {} trials {} exit {} worst {:?} QP_last {:.12} QP_max {:.12}",
                s.qp_ms,
                s.construction_ms,
                s.search_ms,
                s.outer,
                s.sweeps,
                s.trials,
                s.exit,
                s.final_residual,
                s.qp_last,
                s.qp_max
            );
        }
    }
}
