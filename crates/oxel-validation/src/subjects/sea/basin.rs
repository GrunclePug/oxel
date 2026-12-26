//! Wide tanks: waves that bend, run round an island and drive a current.
use super::{Rows, tank::Tank};
use oxel_sea::airy;
use oxel_sea::surf::{G, Surf};
use std::f64::consts::TAU;

/// Runs tiles with steps as long as they allow.
pub fn run(
    t: &mut Surf,
    end: f64,
    sea: &dyn Fn(f64, f64, f64) -> [f64; 3],
    mut see: impl FnMut(&Surf),
) {
    while t.time < end {
        t.step(t.longest(), sea);
        see(t);
    }
}
/// A low regular wave as the tiles have it: number, and level with velocity.
pub fn low(period: f64, depth: f64, height: f64, way: f64) -> impl Fn(f64, f64, f64) -> [f64; 3] {
    let omega = TAU / period;
    let k = airy::number_in(omega, depth);
    let (s, c) = way.sin_cos();
    move |x, z, t| {
        let grow = (t * omega / TAU / 3.).min(1.);
        let e = grow * 0.5 * height * (k * (x * c + z * s) - omega * t).cos();
        let v = omega / k * e / (depth + e);
        [e, v * c, v * s]
    }
}

pub fn shoal(cell: f64) -> Rows {
    // x runs with the waves from 10 m before the shoal.
    let before = 10.;
    let depth = |x: f64, z: f64| -> f64 {
        let (along, across) = (x - before, z - 10.);
        let (s, c) = 20f64.to_radians().sin_cos();
        let (p, q) = (across * c + along * s, -along * c + across * s);
        let mut h = if q >= 5.84 {
            0.45
        } else {
            (0.45 - 0.02 * (5.84 - q)).max(0.1)
        };
        if (p / 4.).powi(2) + (q / 3.).powi(2) < 1. {
            h += 0.3 - 0.5 * (1. - (p / 5.).powi(2) - (q / 3.75).powi(2)).sqrt();
        }
        h
    };
    let (long, wide) = (26., 20.);
    let n = [(long / cell) as usize, (wide / cell) as usize];
    let mut t = Surf::new(n, cell, |x, z| -depth(x, z));
    t.fill(|_, _| [0.; 3]);
    t.edge(3., 6., [true, true, false, false]);
    let height = 0.0464;
    let wave = low(1., 0.45, height, 0.);
    let sea = |x: f64, z: f64, time: f64| if x < 13. { wave(x, z, time) } else { [0.; 3] };
    let (from, end) = (32., 40.);
    let mut sums = vec![[0f64; 2]; n[0] * n[1]];
    let mut total = 0.;
    run(&mut t, end, &sea, |t| {
        if t.time > from {
            total += 1.;
            for (i, s) in sums.iter_mut().enumerate() {
                let z = t.level(i);
                *s = [s[0] + z, s[1] + z * z];
            }
        }
    });
    let got = |across: f64, along: f64| {
        let i = ((along + before) / cell) as usize + n[0] * ((across + 10.) / cell) as usize;
        let [a, b] = sums[i].map(|v| v / total);
        8f64.sqrt() * (b - a * a).max(0.).sqrt() / height
    };
    let table: Vec<[f64; 4]> = include_str!("../../../../oxel-sea/data/shoal.csv")
        .lines()
        .skip(3)
        .map(|l| {
            let v: Vec<f64> = l
                .split(',')
                .map(|v| v.parse().expect("shoal.csv holds numbers"))
                .collect();
            [v[0], v[1], v[2], v[3] / 23.2]
        })
        .collect();
    let mean = table.iter().map(|r| r[3]).sum::<f64>() / table.len() as f64;
    let (mut wrong, mut spread) = (0., 0.);
    let mut most = 0f64;
    for r in &table {
        let g = got(r[1], r[2]);
        most = most.max(g);
        wrong += (g - r[3]).powi(2);
        spread += ((g - mean).abs() + (r[3] - mean).abs()).powi(2);
    }
    vec![
        ("shoal.index".into(), 1. - wrong / spread),
        ("shoal.error".into(), (wrong / table.len() as f64).sqrt()),
        ("shoal.peak".into(), most),
    ]
}

/// Half of the basin with the round island, cut through its middle.
pub fn island(cell: f64) -> Rows {
    let mut out = vec![];
    for (name, high) in [("a", 0.045), ("b", 0.096), ("c", 0.181)] {
        let d = 0.32;
        let middle = 11.;
        let n = [(21. / cell) as usize, (9. / cell) as usize];
        let mut t = Surf::new(n, cell, |x, z| {
            let r = (x - middle).hypot(z);
            -d + (0.25 * (3.6 - r)).clamp(0., 0.625)
        });
        t.rough = 0.01;
        let h = high * d;
        let g = (0.75 * h / d.powi(3)).sqrt();
        let c = (G * (d + h)).sqrt();
        t.fill(|x, _| {
            let e = h / (g * (x - 4.)).cosh().powi(2);
            [e, c * e / (d + e), 0.]
        });
        let mut top = vec![0f64; n[0] * n[1]];
        run(&mut t, 11., &|_, _, _| [0.; 3], |t| {
            for (i, top) in top.iter_mut().enumerate() {
                if t.depth[i] > 1e-3 && t.bed[i] > -d {
                    *top = top.max(t.level(i));
                }
            }
        });
        for (side, angle) in [("front", 180f64), ("side", 90.), ("lee", 0.)] {
            let best = (0..top.len())
                .filter(|&i| {
                    let [x, z] = t.at(i);
                    let a = z.atan2(x - middle).to_degrees();
                    (a - angle).abs() < 4. && (x - middle).hypot(z) < 3.
                })
                .map(|i| top[i])
                .fold(0., f64::max);
            out.push((format!("island.{name}.{side}"), 100. * best));
        }
    }
    out
}

/// The current that oblique waves drive along a beach without ends.
pub fn along(cell: f64) -> Rows {
    let (depth, slope, period, height) = (0.35, 0.05, 1.02, 0.078);
    let mut out = vec![];
    for (name, rough) in [("smooth", 0.01), ("rough", 0.007f64.powf(1. / 6.) / 21.)] {
        let k = airy::number_in(TAU / period, depth);
        let across = TAU / k / 15.4f64.to_radians().sin();
        let n = [(12. / cell) as usize, (across / cell).round() as usize];
        let way = (TAU / k / (n[1] as f64 * cell)).asin();
        let foot = 4.;
        let mut t = Surf::new(n, cell, |x, _| -depth + (x - foot).max(0.) * slope).endless();
        t.rough = rough;
        t.fill(|_, _| [0.; 3]);
        t.edge(2.5, 8., [true, false, false, false]);
        let wave = low(period, depth, height, way);
        let (from, end) = (120., 140.);
        let mut sum = vec![[0f64; 2]; n[0]];
        run(&mut t, end, &wave, |t| {
            if t.time > from {
                for i in 0..t.depth.len() {
                    if t.depth[i] > 1e-3 {
                        let s = &mut sum[i % n[0]];
                        *s = [s[0] + t.velocity(i)[1], s[1] + 1.];
                    }
                }
            }
        });
        let v: Vec<f64> = sum.iter().map(|s| s[0] / s[1].max(1.)).collect();
        // Where water comes only at times the gauge of the tests saw little.
        let most = (0..n[0])
            .filter(|&i| sum[i][1] > 0.8 * sum[60][1])
            .max_by(|&a, &b| v[a].total_cmp(&v[b]))
            .expect("cell 60 is always wet");
        out.push((format!("along.{name}"), v[most]));
        if name == "smooth" {
            out.push((
                "along.smooth.place".into(),
                foot + depth / slope - (most as f64 + 0.5) * cell,
            ));
        }
    }
    out
}

/// Splits a wave of one period along a flat stretch into the part that goes
/// and the part that comes back. `parts` holds sums of level times cos and
/// sin of the phase, one per cell.
pub fn split(parts: &[[f64; 2]], k: f64, cell: f64) -> [f64; 2] {
    // Z(x) = A e^(ikx) + B e^(-ikx), least squares for complex A and B.
    let n = parts.len() as f64;
    let (mut p, mut q, mut cross) = ([0.; 2], [0.; 2], [0.; 2]);
    for (i, z) in parts.iter().enumerate() {
        let (s, c) = (k * i as f64 * cell).sin_cos();
        p = [p[0] + z[0] * c + z[1] * s, p[1] + z[1] * c - z[0] * s];
        q = [q[0] + z[0] * c - z[1] * s, q[1] + z[1] * c + z[0] * s];
        cross = [cross[0] + c * c - s * s, cross[1] - 2. * s * c];
    }
    // Normal equations: n A + X B = p, conj(X) A + n B = q.
    let det = n * n - cross[0] * cross[0] - cross[1] * cross[1];
    let times = |a: [f64; 2], b: [f64; 2]| [a[0] * b[0] - a[1] * b[1], a[0] * b[1] + a[1] * b[0]];
    let xq = times(cross, q);
    let xp = times([cross[0], -cross[1]], p);
    let a = [(n * p[0] - xq[0]) / det, (n * p[1] - xq[1]) / det];
    let b = [(n * q[0] - xp[0]) / det, (n * q[1] - xp[1]) / det];
    [a[0].hypot(a[1]), b[0].hypot(b[1])]
}
/// Height that comes back from what stands at the end of a tank.
fn back(
    cell: f64,
    depth: f64,
    period: f64,
    height: f64,
    rough: f64,
    end: f64,
    bed: &(dyn Fn(f64) -> f64 + Sync),
) -> f64 {
    let omega = TAU / period;
    let k = airy::number_in(omega, depth);
    let length = TAU / k;
    let f = Tank {
        cell,
        length: 4. * length + end,
        bed: &|x| -depth + bed(x - 4. * length),
        rough,
        band: 1.5 * length,
        most: 1.5 * omega,
    };
    let mut t = f.surf();
    let wave = low(period, depth, height, 0.);
    let mut parts = vec![[0f64; 2]; t.n[0]];
    f.run(
        &mut t,
        &|x, time| {
            let v = wave(x, 0., time);
            [v[0], v[1]]
        },
        30. * period,
        36. * period,
        period / 60.,
        |t| {
            let (s, c) = (omega * t.time).sin_cos();
            for (i, p) in parts.iter_mut().enumerate() {
                let z = t.level(i);
                *p = [p[0] + z * c, p[1] + z * s];
            }
        },
    );
    let range = (1.8 * length / cell) as usize..(3.8 * length / cell) as usize;
    let [a, b] = split(&parts[range], k, cell);
    b.min(a) / a.max(b)
}
pub fn sent_back() -> Rows {
    let cliff = back(1., 5., 8., 0.4, 0.02, 0.5, &|_| 0.);
    vec![("cliff".into(), cliff), ("beach.back".into(), beach(0.02))]
}
/// A plunging wave on one in ten.
pub fn beach(cell: f64) -> f64 {
    let xi: f64 = 1.4;
    let period = 1.5;
    let height = 0.01 * G * period * period / TAU / (xi * xi);
    back(cell, 0.3, period, height, 0.01, 4., &|x| (0.1 * x).max(0.))
}
