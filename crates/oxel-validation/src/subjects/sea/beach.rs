//! Waves on a beach in the ground itself, with its tiles and its bodies: the tank of
//! Ting and Kirby 1994, 2.8 times as large, so that its cells are as fine as in
//! [`super::tank`]. Their beach was smooth. On sand, where the bed takes more from
//! them, waves stand highest 1.4 m of theirs further up.
use super::TARGETS;
use crate::{Bench, tick, ticks};
use oxel_ground::{Domain, Location};
use oxel_validation_scenes::beach::*;

pub fn waves(bench: &mut Bench) {
    let run = |world: &mut Domain, periods: f64, see: &mut dyn FnMut(&Domain)| {
        for _ in 0..ticks(periods * period()) {
            world.step_empty(tick(), Location::ZERO);
            see(world);
        }
    };
    let mut world = beach(false);
    let start = world.inventory().water_equivalent_m3();
    run(&mut world, 20., &mut |_| {});
    let mut ends = Ends::new();
    run(&mut world, 5., &mut |world| ends.see(world));
    let best = (FOOT as usize..LONG as usize)
        .max_by(|&a, &b| ends.high(a).total_cmp(&ends.high(b)))
        .expect("a wave");
    bench.target(
        &TARGETS,
        "spill.place",
        ((best - FOOT as usize) as f64 + 0.5) * 0.05 - 0.7,
    );
    bench.target(&TARGETS, "spill.height", ends.high(best) / SCALE);
    for [x, high] in GAUGES {
        let range = &TARGETS.get(&format!("spill.{x}")).range;
        assert!(
            (0.5 * (range.start() + range.end()) - high).abs() < 1e-9,
            "the scene shows another height at {x} m"
        );
        bench.target(&TARGETS, &format!("spill.{x}"), ends.high(cell(x)) / SCALE);
    }
    let held = world.inventory().water_equivalent_m3() - start;
    bench
        .near(
            "water that came from the sea, over what the tank gained",
            "l",
            1e3 * (world.diagnostics().tide_m3 - held),
            0.,
            1e-3,
        )
        .must();

    // A crate in the way changes the waves, so it has a beach of its own.
    let mut world = beach(true);
    let (bodies, load) = freight(&mut world);
    let place = |world: &Domain| {
        bodies
            .pose(world, load)
            .expect("a crate")
            .at
            .relative_to(Location::ZERO)[2]
    };
    let from = place(&world);
    run(&mut world, 20., &mut |_| {});
    bench
        .within(
            "20 waves take a crate towards the beach",
            "m",
            place(&world) - from,
            1.0..=60.,
        )
        .must();
}
