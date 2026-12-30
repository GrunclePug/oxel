//! A pulse released at the head of a flooded valley. Gauge the first
//! crossing of a fixed rise and the peak before the far wall reflects it.
use crate::Bench;
use oxel_ground::{CELL, Column, Domain, Location};

const GAUGES: [f64; 3] = [110., 135., 160.];
const WIDTH: f64 = 16. * CELL;
const DT: f64 = 1. / 30.;

struct Run {
    curves: [Vec<[f64; 2]>; 3],
    volume: f64,
    work: usize,
}

fn run(reach: Option<f64>) -> Run {
    let bed = |[x, z]: [f64; 2]| Column {
        height: -2. + 0.25 * (2. * z / WIDTH - 1.).powi(2) - 0.001 * x,
        water_level: Some(0.5 * (-0.5 * (x / 10.).powi(2)).exp()),
        ..Column::default()
    };
    let mut world = Domain::new_box(bed, [[0., 0.], [100. * WIDTH, WIDTH]]);
    world.set_water_reach(reach);
    let mut curves = std::array::from_fn(|_| Vec::new());
    let mut volume = 0_f64;
    let mut work = 0;
    for i in 1..=45 * 30 {
        world.step_empty(DT, Location::ZERO);
        work += world.diagnostics().water_cells;
        if i == 1 {
            let pitch = |x| world.active_pitch(Location::new(x, 0., WIDTH / 2.));
            assert_eq!(pitch(95.), Some(CELL));
            for x in GAUGES {
                assert_eq!(
                    pitch(x),
                    Some(if reach.is_some() { 8. * CELL } else { CELL })
                );
            }
        }
        if i % 30 == 0 {
            volume = volume.max(world.inventory().water_equivalent_m3().abs());
        }
        for (curve, x) in curves.iter_mut().zip(GAUGES) {
            let sample = world.sample(Location::new(x, 0., WIDTH / 2.));
            let level = sample.height + sample.water;
            curve.push([f64::from(i) * DT, level]);
        }
    }
    Run {
        curves,
        volume,
        work,
    }
}

pub(super) fn flood(bench: &mut Bench) {
    let fine = run(None);
    let far = run(Some(100.));
    for (name, data) in [("fine", &fine), ("coarse", &far)] {
        bench
            .near(
                &format!("largest volume error, {name}"),
                "m³",
                data.volume,
                0.,
                1e-8,
            )
            .must();
    }
    bench
        .within(
            "cells advanced over all fine",
            "1",
            far.work as f64 / fine.work as f64,
            0. ..=0.99,
        )
        .must();
    for (i, x) in GAUGES.into_iter().enumerate() {
        let gauge = |run: &Run| {
            let series = &run.curves[i];
            let peak = series.iter().map(|p| p[1]).fold(0_f64, f64::max);
            let arrival = series
                .windows(2)
                .find_map(|pair| {
                    let [[t, a], [_, b]] = [pair[0], pair[1]];
                    (a < 0.05 && b >= 0.05).then_some(t + DT * (0.05 - a) / (b - a))
                })
                .unwrap_or(f64::NAN);
            (arrival, peak)
        };
        let (time, level) = gauge(&fine);
        let (coarse_time, coarse_level) = gauge(&far);
        for (what, measured, reference) in [
            ("arrival at 5 cm", coarse_time, time),
            ("peak rise", coarse_level, level),
        ] {
            bench
                .near(
                    &format!("{what} at {x} m over fine"),
                    "1",
                    measured / reference,
                    1.,
                    0.1,
                )
                .must();
        }
        for (name, data) in [("fine", &fine), ("coarse", &far)] {
            bench.curve(
                &format!("{name} at {x} m"),
                ["s", "m"],
                data.curves[i].iter().copied(),
            );
        }
    }
}
