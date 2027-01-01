//! Which waves throw a lip, and what it does.
use super::{Rows, tank::Tank};
use oxel_hydro::sea::airy::Cnoidal;
use oxel_hydro::sea::lip::Lips;
use oxel_hydro::sea::surf::Surf;
use std::f64::consts::TAU;

/// The two waves of Ting and Kirby with lips; `see` may look on.
pub fn tank(
    period: f64,
    height: f64,
    cell: f64,
    periods: f64,
    mut see: impl FnMut(&Surf, &Lips),
) -> Lips {
    let (d, s) = (0.4, 1. / 35.);
    let w = Cnoidal::new(d, height, period);
    let foot = 2.5 * w.length.min(6. * d / s);
    let bed = move |x: f64| -d + (x - foot).max(0.) * s;
    let f = Tank {
        cell,
        length: foot + (d + 1.2 * height) / s,
        bed: &bed,
        rough: 0.01,
        band: w.length.min(0.8 * foot),
        most: 4. * TAU / period,
    };
    let mut t = f.surf();
    let mut lips = Lips::new(&t, period);
    while t.time < periods * period {
        let dt = t.longest();
        let ramp = |time: f64| (time / 4.).min(1.);
        t.step(dt, |x, _, time| {
            let [l, u] = w.at(x, time);
            [l * ramp(time), u * ramp(time), 0.]
        });
        lips.step(&mut t, dt);
        see(&t, &lips);
    }
    lips
}
pub fn lips() -> Rows {
    let mut out = vec![];
    for (name, period, height) in [("spill", 2., 0.125), ("plunge", 5., 0.128)] {
        let mut l = tank(period, height, 0.05, 14., |_, _| {});
        // The first waves run up a tank at rest; the last lip may still fly.
        let told: Vec<_> = l
            .told
            .iter()
            .filter(|t| t.time > 6. * period && t.time < 13.5 * period)
            .collect();
        let mean = |f: &dyn Fn(&oxel_hydro::sea::lip::Told) -> f64| {
            told.iter().map(|t| f(t)).sum::<f64>() / told.len() as f64
        };
        out.push((
            format!("kind.{name}"),
            told.iter().filter(|t| t.water > 0.).count() as f64 / told.len() as f64,
        ));
        if name == "plunge" {
            out.push(("lip.water".into(), mean(&|t| t.water / t.height.powi(2))));
            out.push(("lip.hollow".into(), mean(&|t| t.hollow / t.height.powi(2))));
            out.push(("lip.tip".into(), mean(&|t| t.tip)));
            for s in &l.flying {
                l.given = [l.given[0] + s.water, l.given[1] + s.water * s.speed[0]];
            }
            let off = (0..2)
                .map(|k| ((l.taken[k] - l.given[k]) / l.taken[k]).abs())
                .fold(0., f64::max);
            out.push(("book.lip".into(), off));
        }
    }
    out
}
