//! The same measurements on the model as on Earth.
use crate::terrain::globe::*;
use crate::terrain::sphere::*;
use crate::terrain::store::Globe;
use rayon::prelude::*;

pub fn quantile(v: &mut [(f32, f64)], q: &[f64]) -> Vec<f64> {
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    let total: f64 = v.iter().map(|a| a.1).sum();
    let mut out = Vec::new();
    let (mut sum, mut k) = (0., 0);
    for &q in q {
        while k + 1 < v.len() && sum + v[k].1 < q * total {
            sum += v[k].1;
            k += 1;
        }
        out.push(v[k].0 as f64);
    }
    out
}

/// Numbers of the whole planet, named as in `data/expected.json`.
pub fn globe(g: &Globe) -> Vec<(String, f64)> {
    let z: Vec<f32> = (0..g.len()).map(|k| g.mean(k)).collect();
    let z = &z[..];
    let area: Vec<f64> = (0..z.len())
        .into_par_iter()
        .map(|k| Metric::area(g.level, id_of(g.level, k)))
        .collect();
    let total: f64 = area.iter().sum();
    let mut histogram = vec![0.; 200];
    for (h, a) in z.iter().zip(&area) {
        histogram[(((h + 11_000.) / 100.) as usize).min(199)] += a / total;
    }
    // Peaks of the histogram smoothed over 100 m, as measured on Earth.
    let smooth: Vec<f64> = (0..200)
        .map(|i| {
            let (mut s, mut w) = (0., 0.);
            for j in 0..200 {
                let e = (-0.5 * (i as f64 - j as f64).powi(2)).exp();
                (s, w) = (s + e * histogram[j], w + e);
            }
            s / w
        })
        .collect();
    let peak = |r: std::ops::Range<usize>| {
        r.max_by(|&a, &b| smooth[a].total_cmp(&smooth[b]))
            .expect("neither range is empty")
    };
    let (sea, land) = (peak(0..95), peak(100..200));
    let mut rows = Vec::new();
    let mut row = |n: &str, v: f64| rows.push((n.to_string(), v));
    // Heights from `lo` to `hi`, each with its area.
    let between = |lo: f32, hi: f32| {
        let all = z.iter().copied().zip(area.iter().copied());
        all.filter(move |&(z, _)| z >= lo && z < hi)
    };
    let share = |lo, hi| between(lo, hi).map(|v| v.1).sum::<f64>() / total;
    let mean = |lo, hi| {
        let (s, w) = between(lo, hi).fold((0., 0.), |t, (z, a)| (t.0 + z as f64 * a, t.1 + a));
        s / w
    };
    let dry = share(0., 1e5);
    row("land_share", dry);
    row("ocean_peak_height", sea as f64 * 100. - 10_950.);
    row("ocean_peak_share", smooth[sea]);
    row("land_peak_height", land as f64 * 100. - 10_950.);
    row("land_peak_share", smooth[land]);
    row("mean_land_height", mean(0., 1e5));
    row("mean_ocean_depth", -mean(-1e5, 0.));
    // One row for each of some percents of what `v` holds.
    let percents = |name: &str, v: &mut [(f32, f64)], at: &[u8]| {
        let q: Vec<f64> = at.iter().map(|&p| f64::from(p) / 100.).collect();
        let found = quantile(v, &q).into_iter().zip(at);
        found
            .map(|(v, p)| (format!("{name}_p{p}"), v))
            .collect::<Vec<_>>()
    };
    let mut v: Vec<(f32, f64)> = between(0., f32::INFINITY).collect();
    for (n, q) in percents("land_height", &mut v, &[5, 25, 50, 75, 95]) {
        row(&n, q);
    }
    for km in 1..5 {
        row(
            &format!("share_of_land_above_{km}000m"),
            share(km as f32 * 1e3, 1e5) / dry,
        );
    }
    row("share_0_to_-200m", share(-200., 0.));
    row("share_-200_to_-2500m", share(-2500., -200.));
    let land = |f: &dyn Fn(usize) -> bool| {
        (0..z.len())
            .filter(|&k| z[k] >= 0. && f(k))
            .map(|k| area[k])
            .sum::<f64>()
            / total
            / dry
    };
    let mut known = vec![0u8; z.len()];
    let closed: Vec<bool> = (0..z.len())
        .map(|k| ends_inland(g, &mut known, k))
        .collect();
    row("closed_basin_share", land(&|k| closed[k]));
    // Lakes are smaller than these cells, so take them at their own size.
    let lakes: f64 = (0..z.len())
        .filter(|&k| g.flow(k).to == SINK && g.flow(k).pool > g.flow(k).z)
        .map(|k| lake(&g.flow(k), &g.cause(k)))
        .sum();
    row(
        "lake_share",
        lakes / (4. * std::f64::consts::PI * RADIUS * RADIUS) / dry,
    );

    // From coasts out to deep water, and inland, along the ground.
    let s = &g.sphere;
    let at = |f: &(dyn Fn(usize) -> bool + Sync)| -> Vec<(usize, V3)> {
        (0..z.len())
            .into_par_iter()
            .filter(|&k| f(k))
            .map(|k| (k, s.centre(id_of(g.level, k))))
            .collect()
    };
    let beside = |k: usize, f: &dyn Fn(usize) -> bool| {
        (0..8)
            .filter_map(|d| s.neighbour(id_of(g.level, k), d))
            .any(|m| f(index(m)))
    };
    let coast = at(&|k| z[k] >= 0. && beside(k, &|m| z[m] < 0.));
    let deep = nearest(s, g.level, &at(&|k| z[k] < -200.), |_, _| true);
    let mut wide: Vec<(f32, f64)> = coast
        .iter()
        .filter(|c| c.1[2] > -0.87)
        .map(|c| (deep[c.0].0, area[c.0]))
        .collect();
    row(
        "shelf_width_mean",
        wide.iter().map(|w| w.0 as f64 * w.1).sum::<f64>() / wide.iter().map(|w| w.1).sum::<f64>(),
    );
    for (n, q) in percents("shelf_width", &mut wide, &[25, 50, 75]) {
        row(&n, q);
    }
    let edge = nearest(
        s,
        g.level,
        &at(&|k| z[k] < -200. && beside(k, &|m| (-200. ..0.).contains(&z[m]))),
        |_, _| true,
    );
    let middle = |f: &dyn Fn(usize) -> bool| {
        quantile(
            &mut (0..z.len())
                .filter(|&k| f(k))
                .map(|k| (z[k], area[k]))
                .collect::<Vec<_>>(),
            &[0.5],
        )[0]
    };
    let half = pitch(g.level) as f32 * 0.5e-3;
    for km in [0f32, 20., 40., 100., 200., 400.] {
        row(
            &format!("margin_height_{km}km"),
            middle(&|k| z[k] < -200. && (edge[k].0 - km).abs() < half.max(0.1 * km)),
        );
    }
    row(
        "margin_height_-100km",
        middle(&|k| (-200. ..0.).contains(&z[k]) && (edge[k].0 - 100.).abs() < 10.),
    );
    let sea = nearest(s, g.level, &coast, |_, _| true);
    for (lo, hi) in [
        (0f32, 5f32),
        (25., 50.),
        (100., 200.),
        (400., 800.),
        (1600., 3000.),
    ] {
        let v = middle(&|k| {
            z[k] >= 0.
                && (lo..hi).contains(&sea[k].0)
                && s.centre(id_of(g.level, k))[2].abs() < 0.866
        });
        row(&format!("coast_{lo}_{hi}km"), v);
    }
    let mut slopes: Vec<(f32, f64)> = (0..z.len())
        .into_par_iter()
        .filter(|&k| z[k] >= 0.)
        .filter_map(|k| {
            let id = id_of(g.level, k);
            let a = index(g.sphere.neighbour(id, 0)?);
            let b = index(g.sphere.neighbour(id, 2)?);
            (z[a] >= 0. && z[b] >= 0.).then(|| {
                let h = pitch(g.level) as f32;
                (
                    ((z[a] - z[k]).powi(2) + (z[b] - z[k]).powi(2)).sqrt() / h,
                    area[k],
                )
            })
        })
        .collect();
    for (n, q) in percents("slope_10km", &mut slopes, &[50, 84, 95]) {
        row(&n, q);
    }
    rows
}

/// Follow a river down and remember the answer for all cells on its way.
fn ends_inland(g: &Globe, known: &mut [u8], k: usize) -> bool {
    let mut path = Vec::new();
    let mut at = k;
    let end = loop {
        if known[at] > 0 {
            break known[at];
        }
        path.push(at);
        match g.flow(at).to {
            SINK => break 2,
            DEEP => break 1,
            d => match g.sphere.neighbour(id_of(g.level, at), d as usize) {
                Some(m) => at = index(m),
                None => break 1,
            },
        }
    };
    for p in path {
        known[p] = end;
    }
    end == 2
}
