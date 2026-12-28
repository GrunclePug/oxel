//! Rain and warmth, as far as they shape ground. Moisture travels with the
//! mean winds, is taken up over the sea and falls where air rises.
use crate::globe::*;
use crate::noise;
use crate::sphere::*;
use rayon::prelude::*;

const LEVEL: u8 = 8;

/// Mean air temperature at sea level against latitude in degrees.
pub fn warmth(lat: f64) -> f64 {
    const T: [f64; 7] = [27., 26., 20.5, 10.5, -1., -14., -25.];
    let x = (lat.abs() / 15.).min(5.999);
    let k = x as usize;
    T[k] + (T[k + 1] - T[k]) * (x - k as f64)
}

pub fn rain(g: &mut Draft) {
    let s = &g.sphere;
    let n = count(LEVEL);
    let step = g.level - LEVEL;
    let side = 1usize << step;
    let lat = |p: V3| p[2].clamp(-1., 1.).asin();
    let height: Vec<f64> = (0..n)
        .into_par_iter()
        .map(|k| {
            let id = id_of(LEVEL, k);
            let mut sum = 0.;
            for b in 0..side {
                for a in 0..side {
                    sum += g.cause[index(Id {
                        level: g.level,
                        i: (id.i << step) + a as i32,
                        j: (id.j << step) + b as i32,
                        ..id
                    })]
                    .top as f64;
                }
            }
            sum / (side * side) as f64
        })
        .collect();
    let air: Vec<(u32, u32, f32, f64)> = (0..n)
        .into_par_iter()
        .map(|k| {
            let p = s.centre(id_of(LEVEL, k));
            let f = lat(p);
            let east = unit(cross([0., 0., 1.], p));
            let north = cross(p, east);
            // Trades to 30 degrees, westerlies beyond, bent by slow waves.
            let u = -(3. * f).cos();
            let v = if f.abs() < 0.52 {
                -0.45 * (f * 6.).sin()
            } else {
                0.3 * f.signum()
            };
            let v = v + 0.5 * noise::fbm(g.seed ^ 0xa1, p, 4.5e6, 2, 0.5);
            let w = unit(add(add(scale(east, u), north, v), p, 0.));
            let at = |far: f64| index(s.cell(unit(add(p, w, -far)), LEVEL)) as u32;
            let h = pitch(LEVEL) / RADIUS;
            (
                at(h),
                at(1.7 * h),
                (0.4 + (u * u + v * v).sqrt().min(1.)) as f32,
                f,
            )
        })
        .collect();
    let full: Vec<f64> = (0..n)
        .into_par_iter()
        .map(|k| {
            (0.062 * (warmth(air[k].3.to_degrees()) - 27. - 0.0065 * height[k].max(0.) * 0.6)).exp()
        })
        .collect();
    // Air rises at the equator and in the storm belts, sinks near 25. This and
    // the way over hills stay as they are while the air goes round.
    let lift: Vec<f64> = (0..n)
        .into_par_iter()
        .map(|k| {
            let (a, _, _, f) = air[k];
            let deg = f.to_degrees();
            let lift = 0.085 * (-(deg / 10.).powi(2)).exp()
                + 0.052 * (-((deg.abs() - 50.) / 16.).powi(2)).exp()
                + 0.007;
            let up = (height[k].max(0.) - height[a as usize].max(0.)) * 0.5e-3;
            if up > 0. {
                lift + 0.42 * up
            } else {
                lift * (1. + 1.2 * up).max(0.15)
            }
        })
        .collect();
    let mut wet = full.clone();
    let mut rain = vec![0.; n];
    let mut next = wet.clone();
    for _ in 0..220 {
        next.par_iter_mut()
            .zip(&mut rain)
            .enumerate()
            .with_min_len(4096)
            .for_each(|(k, (next, rain))| {
                let (a, b, ..) = air[k];
                let mut q = 0.6 * wet[a as usize] + 0.4 * wet[b as usize];
                let sea = height[k] < 0.;
                if sea {
                    q += 0.09 * (full[k] - q);
                }
                let over = (q - full[k]).max(0.);
                let fall = (q * lift[k] + over * 0.6).min(q);
                // Half of the rain on land goes back to the air.
                *next = q - fall * if sea { 1. } else { 0.55 };
                *rain = 0.9 * *rain + 0.1 * fall;
            });
        std::mem::swap(&mut wet, &mut next);
    }
    for _ in 0..2 {
        rain = (0..n)
            .into_par_iter()
            .map(|k| {
                let (mut a, mut w) = (2. * rain[k], 2.);
                for d in 0..8 {
                    if let Some(m) = s.neighbour(id_of(LEVEL, k), d) {
                        (a, w) = (a + 0.5 * rain[index(m)], w + 0.5);
                    }
                }
                a / w
            })
            .collect();
    }
    let (mut sum, mut land) = (0., 0.);
    for k in 0..n {
        if height[k] > 0. {
            let a = Metric::area(LEVEL, id_of(LEVEL, k));
            (sum, land) = (sum + a * rain[k], land + a);
        }
    }
    let k = 0.75 * land / sum;
    let scale = 1. / side as f64;
    let field: Vec<[f32; 2]> = (0..g.cause.len())
        .into_par_iter()
        .map(|i| {
            let id = id_of(g.level, i);
            let [r] = blend(
                s,
                LEVEL,
                (
                    id.face,
                    (id.i as f64 + 0.5) * scale,
                    (id.j as f64 + 0.5) * scale,
                ),
                |c| [rain[c] as f32],
            );
            [
                (r as f64 * k) as f32,
                warmth(lat(s.centre(id)).to_degrees()) as f32,
            ]
        })
        .collect();
    g.cause
        .par_iter_mut()
        .zip(field)
        .for_each(|(c, [r, t])| (c.rain, c.warm) = (r, t));
}
