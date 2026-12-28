//! A tarpaulin over a load, tied down by its eyelets, in a rising wind.
use super::{Rows, all, crossings};
use crate::{tick, ticks};
use glam::DVec3;
use oxel_ground::{Domain, Location};
use oxel_validation_scenes::tarp::*;

const SIDES: u32 = 4;
/// Eyelets torn, most crossings at any look, how far the crates went, and at which part
/// of the looks one of them stood out of the sheet as it is drawn. And what is left of
/// it all.
fn blow(
    towards: f64,
    open: bool,
    wind: impl Fn(&mut Tarp, &Domain, f64) -> f64,
    time: f64,
) -> ([f64; 4], Domain, Tarp) {
    let (mut world, mut tarp) = Tarp::new(open, towards);
    let place = |tarp: &Tarp, world: &Domain| -> Vec<Location> {
        tarp.crates
            .iter()
            .map(|c| tarp.bodies.pose(world, c.0).expect("no crate leaves").at)
            .collect()
    };
    let stood = place(&tarp, &world);
    let (mut crossed, mut seen, looks) = (0f64, 0, ticks(time) / ticks(0.1));
    for n in 1..=ticks(time) {
        let wind = wind(&mut tarp, &world, f64::from(n) * tick());
        tarp.go(&mut world, tick(), wind);
        if n % ticks(0.1) == 0 {
            crossed = crossed.max(tarp.see(&world, crossings));
            seen += u32::from(tarp.deep(&world) > 0.001);
        }
    }
    let through = f64::from(seen) / f64::from(looks);
    let went = place(&tarp, &world)
        .into_iter()
        .zip(stood)
        .map(|(a, b)| DVec3::from_array(a.relative_to(b)).length());
    (
        [
            tarp.torn(&world) as f64,
            crossed,
            went.fold(0., f64::max),
            through,
        ],
        world,
        tarp,
    )
}
pub fn tarpaulin() -> Rows {
    const PEAK: f64 = 16.;
    // A tight sheet first, then the storms.
    let mut runs = all(0..=SIDES, |n| match n {
        0 => blow(TOWARDS, false, |_, _, _| 15., 5.),
        n => blow(
            TOWARDS + std::f64::consts::TAU * f64::from(n - 1) / f64::from(SIDES),
            true,
            Tarp::storm,
            PEAK,
        ),
    });
    let [tight, open @ ..] = &runs.iter().map(|r| r.0).collect::<Vec<_>>()[..] else {
        unreachable!()
    };
    let mean = |of: usize| open.iter().map(|o| o[of]).sum::<f64>() / open.len() as f64;
    let (torn, through) = (mean(0), tight[3].max(mean(3)));
    let crossed = open.iter().map(|o| o[1]).fold(tight[1], f64::max);
    let (none, went) = (tight[0], tight[2]);
    let (_, mut world, mut tarp) = runs.swap_remove(1);
    // Run on until all lies still.
    let mut still = f64::INFINITY;
    for n in ticks(PEAK) + 1..=ticks(LIMIT) {
        let time = f64::from(n) * tick();
        let wind = tarp.storm(&world, time);
        tarp.go(&mut world, tick(), wind);
        if wind == 0. && tarp.rests(&world) {
            still = time;
            break;
        }
    }
    vec![
        ("tarp.tight".into(), none),
        ("tarp.open".into(), torn),
        ("tarp.crossed".into(), crossed),
        ("tarp.load".into(), went),
        ("tarp.through".into(), through),
        ("tarp.still".into(), still),
    ]
}
