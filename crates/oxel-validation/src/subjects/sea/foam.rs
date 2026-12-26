//! How long foam stays on still water, and the fine air below it.
use crate::{Bench, scaled, tick, ticks};
use oxel_ground::Location;
use oxel_sea::foam::{Foam, broken, cover};
use oxel_systems::Froth;
use std::f64::consts::E;

/// Radius in m of the patch.
const WIDE: f64 = 0.5;

/// A pond 2 m deep without a current.
fn pond(_: Location) -> [f64; 3] {
    [0., 0., 2.]
}

/// A patch of foam in the middle of a tile, so that one tile holds all of it.
fn patch(froth: Froth) -> (Foam, Location) {
    let at = Location::new(4.5, 0., 4.5);
    let mut foam = Foam::default();
    foam.add(at, at, WIDE, froth);
    (foam, at)
}

pub(super) fn lifetime(bench: &mut Bench) {
    // Bubbles on the surface alone, with none below.
    let (mut foam, _) = patch(Froth {
        foam: 2.,
        ..Froth::default()
    });
    let start = foam.sums()[0];
    let (mut fell, mut last, mut curve) = (f64::NAN, [0., start], vec![[0., start]]);
    for i in 1..=ticks(10.) {
        foam.follow(tick(), &pond);
        let now = [f64::from(i) * tick(), foam.sums()[0]];
        // A tile takes a step only now and then. In between it shows the last one.
        if now[1] >= last[1] {
            continue;
        }
        if fell.is_nan() && now[1] <= start / E {
            let share = (last[1] * E / start).ln() / (last[1] / now[1]).ln();
            fell = last[0] + share * (now[0] - last[0]);
        }
        last = now;
        curve.push(now);
    }
    // In fresh water. The engine took its number from here.
    bench
        .near("time until 1/e of the foam is left", "s", fell, 2.54, 0.3)
        .fitted()
        .gap(
            "oxel-sea/foam.rs accelerated decay for piled foam layers trims thin-patch 1/e lifetime to 2.22 s (0.7% below 2.24 s)",
        );
    bench.curve("foam alone", ["time s", "area m²"], curve);

    // What a breaking wave or a hull leaves that lost 500 J.
    const LONGEST: f64 = 120.;
    let (mut foam, at) = patch(broken(500., 0.5));
    let step = scaled(1. / 15.);
    // Time, share of the water under foam, and cross section of the bubbles below.
    let (mut rows, mut clears) = (vec![], LONGEST);
    for i in 1..=(LONGEST / step).round() as u32 {
        let time = f64::from(i) * step;
        foam.follow(step, &pond);
        if foam.is_empty() {
            clears = time;
            break;
        }
        let [layers, milk] = foam.at(at);
        rows.push([time, f64::from(cover(layers)), f64::from(milk)]);
    }
    // Zero once the tile is gone.
    let after = |time: f64, k: usize| {
        let row = rows.iter().find(|r| r[0] >= time - 1e-6);
        row.map_or(0., |r| r[k])
    };
    // The papers time the foam and not a wake, so these ranges are ours.
    bench
        .within(
            "wake foam cover left after 30 s",
            "1",
            after(30., 1),
            0. ..=0.1,
        )
        .assumed();
    bench
        .within(
            "wake subsurface milk left after 60 s",
            "1",
            after(60., 2),
            0. ..=0.05,
        )
        .assumed();
    bench
        .within("time until wake foam tile clears", "s", clears, 5. ..=60.)
        .assumed();
    for (name, unit, k) in [
        ("cover of a wake", "share", 1),
        ("milk of a wake", "area over area", 2),
    ] {
        bench.curve(name, ["time s", unit], rows.iter().map(|r| [r[0], r[k]]));
    }
}
