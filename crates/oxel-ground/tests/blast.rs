//! Reproduce the public edit sequence at the physical solver boundary.
//! Start only this test in the child. A red regression cannot wedge Cargo
//! or abort a concurrent suite, including on platforms without timeout(1).
use oxel_ground::divide::{Scenario, open};
use oxel_ground::{Brush, CELL, Controls, Location, Material, Tool};
use std::{
    process::Command,
    time::{Duration, Instant},
};

const CASE: &str = "OXEL_BLAST_CHILD";
const DT: f64 = 1. / 60.;

fn trial(volume: f64, count: usize) {
    let mut w = open(Scenario::Rollover, 42);
    let origin = Location::new(0., 0., -2.);
    let p = Location {
        local: [CELL / 2., 0., CELL / 2.],
        ..origin
    };
    assert_eq!(w.sample(p).overburden, 0.);
    let radius = 0.06;
    let brush = Brush {
        tool: Tool::Blast,
        material: Material::Sand,
        radius,
        strength: 0.8,
        moisture: 0.,
    };
    let mut injected = 0.;
    let begin = Instant::now();
    // Deposit occupies only part of a true control volume. No arbitrary
    // inventory floor is allowed to turn the assertion into 0 ≈ 0.
    for tick in 0..count {
        let height = volume / (CELL * CELL);
        w.release_column(p, radius, height, Material::Sand);
        injected += height * (std::f64::consts::PI * radius * radius);
        let edit = w.diagnostics().edit_minerals_m3[1];
        assert!(
            edit > 0. && (edit / injected - 1.).abs() < 5e-8,
            "edit {edit:e} vs {injected:e}"
        );
        w.brush(p, brush, DT);
        assert_eq!(edit, w.diagnostics().edit_minerals_m3[1]);
        w.step(
            DT,
            Controls {
                brake: true,
                ..Default::default()
            },
        );
        let got = w.inventory().minerals_m3[1];
        assert!(
            got > 0. && (got / injected - 1.).abs() < 5e-8,
            "tick {tick}: {got:e} vs {injected:e}"
        );
        assert!(w.diagnostics().is_finite());
        assert!(
            w.particles()
                .iter()
                .all(|g| g.velocity.iter().all(|v| v.is_finite())
                    && g.position.local.iter().all(|v| v.is_finite()))
        );
    }
    eprintln!(
        "blast v={volume:e} m3, {count} steps, {:?}, {:e} m3, {} airborne",
        begin.elapsed(),
        w.inventory().minerals_m3[1],
        w.particles().len()
    );
}

#[test]
fn partial_column_blast_completes() {
    if let Ok(spec) = std::env::var(CASE) {
        let (v, n) = spec.split_once(',').unwrap();
        let count = n.parse().unwrap();
        let (done, watch) = std::sync::mpsc::channel();
        // This watchdog lives exclusively in the filtered subprocess.
        std::thread::spawn(move || {
            let seconds = if cfg!(debug_assertions) {
                15
            } else if count <= 4 {
                1
            } else {
                5
            };
            if matches!(
                watch.recv_timeout(Duration::from_secs(seconds)),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            ) {
                eprintln!("Blast exceeded {seconds} s");
                std::process::exit(124);
            }
        });
        trial(v.parse().unwrap(), count);
        done.send(()).unwrap();
        return;
    }
    let mut failed = Vec::new();
    for case in ["1e-5,24", "1e-20,24", "1e-300,24", "1e-315,24"] {
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "partial_column_blast_completes", "--nocapture"])
            .env(CASE, case)
            .status()
            .unwrap();
        if !status.success() {
            failed.push((case, status));
        }
    }
    assert!(failed.is_empty(), "failed blast subprocesses {failed:?}");
}
