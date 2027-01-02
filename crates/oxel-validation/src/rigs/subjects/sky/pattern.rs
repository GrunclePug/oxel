//! Clouds and showers inside a cell of the weather.
use super::TARGETS;
use crate::Rig;
use oxel_sky::pattern::{OCTAVES, Pattern};
use rayon::prelude::*;

/// Wind over the rigs, m/s.
const WIND: [f64; 2] = [9., 8.];

/// Places spread evenly over a square of `span` metres.
fn spot(i: usize, span: f64) -> [f64; 2] {
    [0.754_877_666_246_692_7, 0.569_840_290_998_053_2].map(|g| (i as f64 * g).fract() * span)
}

fn after(time: f64) -> Pattern {
    let mut p = Pattern::default();
    p.drift(WIND, time);
    p
}

pub const COVER: Rig = Rig::new(
    "sky/clouds-far-and-near",
    "design: a far view shows as much cloud as a near one",
    |b| {
        let cover = |octaves| {
            let at = |t: u32| {
                let p = after(f64::from(t) * 216.);
                (0..1000)
                    .map(|i| p.cloud(spot(t as usize * 1000 + i, 3e6), octaves, 0.4))
                    .sum::<f64>()
            };
            // In order, because a sum of floats depends on it.
            let each: Vec<f64> = (0..400).into_par_iter().map(at).collect();
            each.iter().sum::<f64>() / 4e5
        };
        let [few, many] = [3, OCTAVES].map(cover);
        b.target(&TARGETS, "d-cover", few - many);
        b.near(
            "cover near someone where 0.4 was asked",
            "1",
            many,
            0.4,
            0.02,
        )
        .must();
    },
);

pub const RAIN: Rig = Rig::new(
    "sky/rain-of-a-cell",
    "design: the pattern gives a cell the rain that the weather gave it",
    |b| {
        let day = |cell: u32| {
            let x0 = f64::from(cell) * 1.7e6;
            let (mut p, mut sum) = (Pattern::default(), 0.);
            for _ in 0..48 {
                let scale = p.mean([x0, 0.], 150e3, 1.);
                let rain = |i| {
                    let [x, y] = spot(i, 150e3);
                    p.rain([x0 + x, y], OCTAVES, 1.)
                };
                sum += (0..2000).map(rain).sum::<f64>() / 2000. / scale / 48.;
                p.drift(WIND, 1800.);
            }
            sum
        };
        let days: Vec<f64> = (0..12).into_par_iter().map(day).collect();
        // The worst cell counts.
        let off = |x: &&f64| (**x - 1.).abs();
        let worst = days.iter().max_by(|x, y| off(x).total_cmp(&off(y)));
        b.target(&TARGETS, "d-rain", *worst.expect("there are twelve days"));
    },
);

pub const BODEGA: Rig = Rig::new(
    "sky/rainy-days-at-bodega",
    "US Climate Reference Network 2022, Bodega, 23 days with 5 mm or more",
    |b| {
        let asked = 13. / 86_400.;
        let mut hours = vec![[0f64; 24]; 600];
        let mut p = Pattern::default();
        for step in 0..288 {
            for (gauge, hours) in hours.iter_mut().enumerate() {
                hours[step / 12] += 300. * asked * p.rain(spot(gauge, 5e6), OCTAVES, 1.);
            }
            p.drift(WIND, 300.);
        }
        let (mut days, mut wet, mut peak) = (0., 0., 0.);
        for hours in hours {
            let day: f64 = hours.iter().sum();
            if day >= 5. {
                days += 1.;
                wet += hours.iter().filter(|h| **h >= 0.2).count() as f64 / 24.;
                peak += hours.iter().fold(0f64, |a, h| a.max(*h)) / day;
            }
        }
        b.target(&TARGETS, "d-wet-hours", wet / days);
        b.target(&TARGETS, "d-peak-hour", peak / days);
    },
);
