//! A winch pulls a tree over and drags it into a pond. Roots, soil, cable, stem
//! and water each have their part in it.
use super::Lines;
use crate::{Bench, tick, ticks};
use oxel_ground::Location;
use oxel_validation_scenes::winched::*;
use rayon::prelude::*;

/// What the roots in the plate weigh over stem and crown, as `oxel-plants` has it.
const ROOTS: f64 = 0.2;
pub fn into_a_pond(bench: &mut Bench) {
    let jobs: Vec<Box<dyn Fn() -> f64 + Send + Sync>> =
        vec![Box::new(|| thrown(0.075)), Box::new(|| thrown(0.75))];
    let (peaks, lines) = rayon::join(|| jobs.par_iter().map(|j| j()).collect::<Vec<_>>(), dragged);
    lines.into_iter().for_each(|line| line(bench));
    bench
        .near(
            "soaked soil: moment that throws it over that of dry soil",
            "1",
            peaks[1] / peaks[0],
            0.6,
            0.15,
        )
        .gap("dry moisture 0.075 sits below residual saturation in oxel-soil/pores.rs, reversing suction");
}
/// The largest moment until it goes.
fn thrown(moisture: f64) -> f64 {
    let (mut world, mut winch) = Winch::new(moisture);
    for _ in 0..ticks(30.) {
        winch.step(&mut world, tick());
        if winch.phase > 0 {
            break;
        }
    }
    winch.most
}
/// All the way, on moist soil.
fn dragged() -> Lines {
    let (mut world, mut winch) = Winch::new(0.3);
    let start = world.inventory();
    let (mut along, mut lost) = (0., [0f64; 2]);
    let mut curve = vec![];
    // What the cable had given when the tree came to the water, and the ground.
    let mut ashore = None;
    let mut soil = 0f64;
    // N s that the ground got, as long as something of the tree moves.
    let mut borne = vec![];
    // Ticks in which it has slept on end, and when that began, s. The pond swings on for
    // minutes, and what the fall set flowing dies down.
    let (mut sleeps, mut slept) = (0, 0.);
    for i in 0..ticks(90.) {
        let now = winch.step(&mut world, tick());
        if winch.phase == 0 {
            curve.push([now.leans.to_degrees(), 1e-3 * now.moment]);
        }
        if winch.phase < 2 {
            along += now.along * tick();
        }
        if winch.phase == 1 && ashore.is_none() && now.leans > 1.2 {
            ashore = Some([along, world.diagnostics().ground_impulse_ns[0]]);
        }
        if winch.forest.awake(&world) > 0 {
            borne.push(-world.diagnostics().ground_impulse_ns[1]);
            (sleeps, slept) = (0, f64::from(i + 1) * tick());
        } else {
            sleeps += 1;
            if sleeps > ticks(10.) {
                break;
            }
        }
        let out = winch.forest.carried(&world);
        soil = soil.max(out.iter().take(4).sum());
        if i % 30 == 0 {
            let is = world.inventory();
            let minerals: f64 = (0..4)
                .map(|k| (is.minerals_m3[k] - start.minerals_m3[k] + out[k]).abs())
                .sum();
            let water = (is.water_equivalent_m3() - start.water_equivalent_m3() + out[4]).abs();
            lost = [lost[0].max(minerals), lost[1].max(water)];
        }
    }
    let hole = -world.sample(Location::ZERO).height;
    let (push, held) = (
        world.diagnostics().ground_impulse_ns,
        winch.forest.borne(&world),
    );
    let clod: f64 = {
        let c = winch.forest.carried(&world);
        c.iter()
            .zip(oxel_soil::BULK_DENSITY)
            .map(|(v, rho)| v * rho)
            .sum::<f64>()
            + 1e3 * c[4]
    };
    let floats = {
        let moved = winch.forest.moved(&world);
        moved.iter().map(|d| ends(d).1.y).fold(f64::MIN, f64::max)
    };
    // Water hands on to the ground what it bears of the tree. Over the last
    // four seconds in which the tree moved, since it bobs, and over two in which it sleeps.
    let weight = G * ((1. + ROOTS) * winch.tree.mass() + clod);
    let some = ticks(4.) as usize;
    let moving = match borne[..] {
        [.., last] if borne.len() > some => {
            (last - borne[borne.len() - 1 - some]) / (some as f64 * tick() * weight)
        }
        _ => f64::NAN,
    };
    (0..ticks(2.)).for_each(|_| world.step_empty(tick(), Location::ZERO));
    let asleep = (push[1] - world.diagnostics().ground_impulse_ns[1])
        / (f64::from(ticks(2.)) * tick() * weight);
    let size = winch.tree.dbh * winch.tree.dbh * HIGH;
    let sideways = (push[0] + held[0]).abs() / held[0].abs();
    let ratio = ashore.map_or(f64::NAN, |[a, g]| g / a);
    vec![Box::new(move |b| {
        b.near(
            "roots: largest moment over DBH² H, Lundström 2007",
            "kN m/m³",
            1e-3 * winch.most / size,
            43.7,
            11.,
        )
        .gap("the law of the roots was fitted to weaker soil than there is now, so they hold 4 % too much");
        b.within("roots: soil that they tear out", "m³", soil, 0.1..=1.)
            .must();
        b.within("roots: depth of the hole", "m", hole, 0.2..=0.8)
            .must();
        b.near(
            "cable: pull that the ground bore while the tree fell",
            "1",
            ratio,
            1.,
            0.1,
        )
        .must();
        b.near(
            "ground: push along the cable less that on the tree",
            "1",
            sideways,
            0.,
            1e-9,
        )
        .must();
        b.near(
            "pond: weight of tree and clod on it before it sleeps",
            "1",
            moving,
            1.,
            0.05,
        )
        .must();
        b.near("pond: the same while it sleeps", "1", asleep, 1., 0.05)
            .must()
            .gap("a sleeping tree hands none of its weight to the ground");
        b.within(
            "pond: highest end of the stem over the bed",
            "m",
            floats - BED,
            0.3..=2.,
        )
        .must();
        b.within(
            "pond: when the tree falls asleep for 10 s",
            "s",
            slept,
            10.0..=75.,
        )
        .must();
        b.near("soil lost", "m³", lost[0], 0., 1e-9).must();
        b.near("water lost", "m³", lost[1], 0., 1e-9).must();
        b.curve("moment", ["deg", "kN m"], curve);
    })]
}
