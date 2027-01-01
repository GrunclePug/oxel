//! Two coated things that touch and come apart again.
use crate::{
    coat::{Coat, Motion},
    surface::chance,
};
use oxel_soil::matter::coating::{ALL, STUFFS, Stock, parts};
use oxel_systems::math::{
    Vec3, add, compose, cross, dot, increment, inverse, norm, rotate, scale, sub,
};

/// Where two things touch, in the axes of the place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Patch {
    /// Its middle, m, and its own velocity: that of the hub over a wheel that rolls.
    pub at: Vec3,
    pub velocity: Vec3,
    /// From the second thing to the first.
    pub normal: Vec3,
    /// How far it reaches along the surface, m.
    pub reach: f64,
}

/// Where a thing is some time after the start of the step.
pub(crate) fn later(m: &Motion, s: f64) -> Motion {
    Motion {
        at: add(m.at, scale(m.velocity, s)),
        turn: compose(increment(m.spin, s), m.turn),
        ..*m
    }
}
pub(crate) fn velocity(m: &Motion, at: Vec3) -> Vec3 {
    add(m.velocity, cross(m.spin, sub(at, m.at)))
}

/// Share out what lies between two things wherever they come apart during `dt` seconds.
/// Matter goes both ways, and what one gains the other loses. Returns the kg that
/// changed sides, to the first and to the second.
///
/// A texel comes apart as it leaves the patch, so two things that rest on each other
/// exchange nothing until one moves.
pub fn touch(
    first: (&mut Coat, &Motion),
    second: (&mut Coat, &Motion),
    patch: &Patch,
    dt: f64,
) -> [f64; 2] {
    let ((a, ma), (b, mb)) = (first, second);
    let through = [ma, mb].map(|m| norm(sub(velocity(m, patch.at), patch.velocity)));
    let fastest = through[0].max(through[1]);
    let mut moved = [0.; 2];
    if dt <= 0. || fastest <= 0. || patch.reach <= 0. {
        return moved;
    }
    // No texel gets past the patch unseen.
    let rounds = (fastest * dt / patch.reach).ceil().clamp(1., 64.) as usize;
    let span = dt / rounds as f64;
    for round in 0..rounds {
        let s = span * (round as f64 + 0.5);
        let at = add(patch.at, scale(patch.velocity, s));
        let leaves = 1. - (-fastest * span / (2. * patch.reach)).exp();
        let places = (later(ma, s), later(mb, s));
        // The finer texture says what touches what.
        let part = if a.surface().pitch <= b.surface().pitch {
            exchange(a, &places.0, b, &places.1, patch, at, leaves)
        } else {
            let [y, x] = exchange(b, &places.1, a, &places.0, patch, at, leaves);
            [x, y]
        };
        moved = [moved[0] + part[0], moved[1] + part[1]];
    }
    if moved[0] > 0. || moved[1] > 0. {
        a.refresh();
        a.sweep();
        b.refresh();
        b.sweep();
    }
    moved
}

fn exchange(
    fine: &mut Coat,
    mf: &Motion,
    wide: &mut Coat,
    mw: &Motion,
    patch: &Patch,
    at: Vec3,
    leaves: f64,
) -> [f64; 2] {
    let (sf, sw) = (fine.surface().clone(), wide.surface().clone());
    let own = inverse(mf.turn, sub(at, mf.at));
    let (tick, mut moved) = (fine.count(), [0.; 2]);
    // Whole steps of the wide one are so many of the fine one.
    let ratio = (sw.unit() / sf.unit()).round() as u32;
    let reach = patch.reach + sf.pitch;
    for spot in sf.within(own, reach) {
        if f64::from(chance([tick, spot, 40, 0])) >= leaves {
            continue;
        }
        let here = sf.spots[spot as usize];
        let place = add(mf.at, rotate(mf.turn, here.at.map(f64::from)));
        let off = sub(place, at);
        let flat = sub(off, scale(patch.normal, dot(off, patch.normal)));
        let faces = dot(rotate(mf.turn, here.out.map(f64::from)), patch.normal).abs() > 0.7;
        if norm(flat) > patch.reach || !faces {
            continue;
        }
        let there = inverse(mw.turn, sub(place, mw.at));
        let Some(other) = sw.near(there, 2. * sw.pitch) else {
            continue;
        };
        // The same area of both.
        let share = (here.area / sw.spots[other as usize].area).min(1.);
        let (x, y) = (fine.stock(spot), wide.stock(other));
        if x.mass() + y.mass() <= 0. {
            continue;
        }
        let both = joined(&x, &y);
        let [hold_x, hold_y] = [(&*fine, spot), (&*wide, other)].map(|(coat, i)| {
            let state = both.state(coat.base(), coat.habits(), coat.celsius(i));
            (
                state.sticks * coat.surface().uneven[i as usize],
                state.tears,
            )
        });
        let keeps = keeps(hold_x.0, hold_y.0, hold_x.1, sf.uneven[spot as usize]);
        for (k, stuff) in ALL.into_iter().enumerate().take(STUFFS) {
            let more = keeps * both.kg[k] - x.kg[k];
            let kg = f64::from(more.abs() * here.area);
            let steps = (kg / sw.unit() + f64::from(chance([tick, spot, 41, k as u32]))) as u32;
            if steps == 0 {
                continue;
            }
            if more > 0. {
                let most = (y.kg[k] * share * sw.spots[other as usize].area) as f64 / sw.unit();
                let got = wide.take_with(other, stuff, steps.min(most.ceil() as u32));
                let over = fine.put(spot, stuff, got.0 * ratio, got.1);
                wide.put(other, stuff, over / ratio, got.1);
                moved[0] += f64::from(got.0 - over / ratio) * sw.unit();
            } else {
                let there = (f64::from(x.kg[k] * here.area) / sw.unit() + 1e-3) as u32;
                let got = fine.take_with(spot, stuff, steps.min(there) * ratio);
                let over = wide.put(other, stuff, got.0 / ratio, got.1);
                fine.put(spot, stuff, over * ratio + got.0 % ratio, got.1);
                moved[1] += f64::from(got.0 / ratio - over) * sw.unit();
            }
        }
        let set = both.set;
        fine.set(spot, set);
        wide.set(other, set);
    }
    moved
}

/// The share of a layer that the first of two surfaces keeps, by the hold of both and the
/// strength of the layer in Pa. Where it tears differs from place to place.
pub(crate) fn keeps(first: f32, second: f32, itself: f32, uneven: f32) -> f32 {
    let share = parts(first, second, itself);
    let spread = 1. - (2. * share - 1.).abs();
    (share + 0.5 * (uneven - 1.) * spread).clamp(0., 1.)
}
/// What lies on both, pressed into one layer, kg/m².
pub(crate) fn joined(x: &Stock, y: &Stock) -> Stock {
    let fines = |s: &Stock| s.kg[2] + s.kg[3];
    let all = fines(x) + fines(y);
    Stock {
        kg: std::array::from_fn(|k| x.kg[k] + y.kg[k]),
        soil: x.soil + y.soil,
        snow: x.snow + y.snow,
        set: if all > 0. {
            (x.set * fines(x) + y.set * fines(y)) / all
        } else {
            0.
        },
    }
}
