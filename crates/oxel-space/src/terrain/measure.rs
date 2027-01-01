//! The numbers that were taken from real height grids, taken from the model
//! with the same definitions: water is routed over the bare heights again, so
//! the network that made them has no say.
use std::cmp::Reverse;
use std::collections::BinaryHeap;

pub type Rows = Vec<(String, f64)>;

fn order(z: f64) -> u64 {
    ((z + 20_000.) * 1e6) as u64
}
fn median(v: &mut [f64]) -> f64 {
    percentile(v, 0.5)
}
pub fn percentile(v: &mut [f64], q: f64) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_unstable_by(f64::total_cmp);
    v[((v.len() - 1) as f64 * q).round() as usize]
}
/// Straight line through points with weights: slope and value at zero.
fn line(p: &[(f64, f64, f64)]) -> (f64, f64) {
    let w: f64 = p.iter().map(|p| p.2).sum();
    let (x, y) = (
        p.iter().map(|p| p.0 * p.2).sum::<f64>() / w,
        p.iter().map(|p| p.1 * p.2).sum::<f64>() / w,
    );
    let k = p.iter().map(|p| p.2 * (p.0 - x) * (p.1 - y)).sum::<f64>()
        / p.iter().map(|p| p.2 * (p.0 - x).powi(2)).sum::<f64>();
    (k, y - k * x)
}
/// Medians of `y` in five bins per decade of `x`.
fn bins(p: &[(f64, f64)], from: f64, least: usize) -> Vec<(f64, f64, f64)> {
    let mut b: Vec<Vec<f64>> = Vec::new();
    for &(x, y) in p {
        let k = ((x.log10() - from) * 5.).floor();
        if k >= 0. {
            let k = k as usize;
            if b.len() <= k {
                b.resize(k + 1, Vec::new());
            }
            b[k].push(y);
        }
    }
    b.iter_mut()
        .enumerate()
        .filter(|(_, v)| v.len() >= least)
        .map(|(k, v)| (from + (k as f64 + 0.5) / 5., median(v), v.len() as f64))
        .collect()
}

/// Rivers of a square grid, `n` cells wide. Sea is what lies below 0.
pub fn drainage(z: &[f32], n: usize, pitch: f64) -> Rows {
    let cells = n * n;
    let near = |k: usize| {
        let (x, y) = ((k % n) as i32, (k / n) as i32);
        [
            (1, 0),
            (1, 1),
            (0, 1),
            (-1, 1),
            (-1, 0),
            (-1, -1),
            (0, -1),
            (1, -1),
        ]
        .into_iter()
        .enumerate()
        .filter_map(move |(d, (a, b))| {
            let (x, y) = (x + a, y + b);
            (x >= 0 && y >= 0 && x < n as i32 && y < n as i32).then(|| {
                (
                    y as usize * n + x as usize,
                    if d & 1 == 1 { 2f64.sqrt() } else { 1. },
                )
            })
        })
    };
    let edge = |k: usize| k.is_multiple_of(n) || k % n == n - 1 || k < n || k >= cells - n;
    let sea = |k: usize| z[k] < 0.;
    let mut fill: Vec<f64> = z.iter().map(|&v| v as f64).collect();
    let mut state = vec![0u8; cells];
    let mut to = vec![usize::MAX; cells];
    let mut walk = Vec::with_capacity(cells);
    let mut heap = BinaryHeap::new();
    for k in (0..cells).filter(|&k| edge(k) || sea(k)) {
        state[k] = 1;
        heap.push(Reverse((order(fill[k]), k)));
    }
    while let Some(Reverse((_, k))) = heap.pop() {
        walk.push(k);
        if !edge(k) && !sea(k) {
            let best = near(k)
                .filter(|m| state[m.0] == 2)
                .map(|(m, l)| ((fill[k] - fill[m]) / l, m))
                .max_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((s, m)) = best
                && s > 0.
            {
                to[k] = m;
            }
        }
        state[k] = 2;
        for (m, _) in near(k) {
            if state[m] == 0 {
                state[m] = 1;
                fill[m] = fill[m].max(fill[k]);
                to[m] = k;
                heap.push(Reverse((order(fill[m]), m)));
            }
        }
    }
    // Catchment, longest way down, a bed without pits, unknown water.
    let mut area = vec![pitch * pitch; cells];
    let mut long = vec![0f64; cells];
    let mut bed: Vec<f64> = z.iter().map(|&v| v as f64).collect();
    let mut open: Vec<bool> = (0..cells).map(|k| edge(k) && !sea(k)).collect();
    let mut step = vec![0f64; cells];
    for &k in walk.iter().rev() {
        let r = to[k];
        if r == usize::MAX {
            continue;
        }
        step[k] = pitch
            * if k % n != r % n && k / n != r / n {
                2f64.sqrt()
            } else {
                1.
            };
        area[r] += area[k];
        long[r] = long[r].max(long[k] + step[k]);
        bed[r] = bed[r].min(bed[k]);
        open[r] |= open[k];
    }
    let land = (0..cells).filter(|&k| !sea(k)).count().max(1) as f64;
    let mut rows = Rows::new();
    let mut row = |n: &str, v: f64| rows.push((n.into(), v));
    row(
        "pit_share",
        (0..cells)
            .filter(|&k| !sea(k) && fill[k] - z[k] as f64 > 0.5)
            .count() as f64
            / land,
    );
    for (name, least) in [
        ("drainage_density_0.1km2", 1e5),
        ("drainage_density_1km2", 1e6),
    ] {
        row(
            name,
            (0..cells)
                .filter(|&k| !sea(k) && area[k] >= least)
                .map(|k| step[k])
                .sum::<f64>()
                / 1e3
                / (land * pitch * pitch / 1e6),
        );
    }
    // Slope of rivers over a kilometre against their catchment.
    let steep: Vec<(f64, f64)> = (0..cells)
        .filter(|&k| !sea(k) && area[k] >= 1e6)
        .filter_map(|k| {
            let (mut at, mut far) = (k, 0.);
            while far < 1e3 && to[at] != usize::MAX {
                far += step[at];
                at = to[at];
            }
            let s = (bed[k] - bed[at]) / far.max(1.);
            (far >= 500. && s > 1e-5).then_some((area[k], s.log10()))
        })
        .collect();
    let b: Vec<_> = bins(&steep, 6., 60)
        .into_iter()
        .map(|(x, y, n)| (x, y, n.min(3e3).sqrt()))
        .collect();
    if b.len() > 3 {
        row("theta_slope_area", -line(&b).0);
    }
    let hack: Vec<(f64, f64)> = (0..cells)
        .filter(|&k| !sea(k) && !open[k] && area[k] >= 1e6 && to[k] != usize::MAX)
        .map(|k| (area[k] / 1e6, (long[k] / 1e3).log10()))
        .collect();
    let b: Vec<_> = bins(&hack, 0., 60)
        .into_iter()
        .map(|(x, y, _)| (x, y, 1.))
        .collect();
    if b.len() > 3 {
        let (h, c) = line(&b);
        row("hack_exponent", h);
        row("hack_coefficient", 10f64.powf(c));
    }
    // Whole basins of 30 to 500 km2: steepness from chi, and their shape.
    let mut own = vec![usize::MAX; cells];
    let mut chi = vec![0f64; cells];
    let mut basins: Vec<(Vec<(f64, f64, f64)>, f64, f64, f64, f64)> = Vec::new();
    for &k in &walk {
        let r = to[k];
        if r == usize::MAX {
            continue;
        }
        if own[r] != usize::MAX {
            own[k] = own[r];
            chi[k] =
                chi[r] + 0.5 * step[k] * ((1e6 / area[k]).powf(0.45) + (1e6 / area[r]).powf(0.45));
        } else if (3e7..5e8).contains(&area[k])
            && !open[k]
            && (area[r] > 5e8 || open[r] || to[r] == usize::MAX)
        {
            own[k] = basins.len();
            basins.push((Vec::new(), f64::MAX, f64::MIN, 0., 0.));
        }
        if own[k] != usize::MAX {
            let b = &mut basins[own[k]];
            let h = z[k] as f64;
            (b.1, b.2, b.3, b.4) = (b.1.min(h), b.2.max(h), b.3 + h, b.4 + 1.);
            if area[k] >= 1e6 {
                b.0.push((chi[k], bed[k], 1.));
            }
        }
    }
    let mut ks: Vec<f64> = basins
        .iter()
        .filter(|b| b.0.len() >= 40)
        .map(|b| line(&b.0).0 * 1e6f64.powf(0.45))
        .collect();
    let mut shape: Vec<f64> = basins
        .iter()
        .map(|b| (b.3 / b.4 - b.1) / (b.2 - b.1).max(1e-6))
        .collect();
    if !ks.is_empty() {
        row("ksn_045_basin", median(&mut ks));
        row("hypsometric_integral", median(&mut shape));
    }
    rows
}

/// Slope and height difference over a base of `lag` cells.
pub fn base(z: &[f32], n: usize, pitch: f64, lag: usize) -> (f64, f64) {
    let (mut slope, mut sum, mut count) = (Vec::new(), 0., 0.);
    for y in 0..n - lag {
        for x in 0..n - lag {
            let k = y * n + x;
            let c = [z[k], z[k + lag], z[k + lag * n]];
            if c.iter().any(|v| *v < 0.) {
                continue;
            }
            let (a, b) = ((c[1] - c[0]) as f64, (c[2] - c[0]) as f64);
            slope.push((a * a + b * b).sqrt() / (lag as f64 * pitch));
            sum += a * a + b * b;
            count += 2.;
        }
    }
    (median(&mut slope), f64::sqrt(sum / f64::max(count, 1.)))
}

/// Median slope from central differences, and the share of land below 2
/// degrees after averaging to about 90 m.
pub fn slopes(z: &[f32], n: usize, pitch: f64) -> (f64, f64) {
    let grid = |by: usize| -> (Vec<f64>, usize) {
        let m = n / by;
        let mean = |k: usize| {
            let v = (0..by * by).map(|c| z[(k / m * by + c / by) * n + k % m * by + c % by]);
            if v.clone().any(|v| v < 0.) {
                f64::NAN
            } else {
                v.map(|v| v as f64).sum::<f64>() / (by * by) as f64
            }
        };
        ((0..m * m).map(mean).collect(), m)
    };
    let slope = |by: usize| -> Vec<f64> {
        let (g, m) = grid(by);
        let h = 2. * pitch * by as f64;
        (0..m * m)
            .filter(|k| (1..m - 1).contains(&(k % m)) && (1..m - 1).contains(&(k / m)))
            .map(|k| ((g[k + 1] - g[k - 1]).powi(2) + (g[k + m] - g[k - m]).powi(2)).sqrt() / h)
            .filter(|s| s.is_finite())
            .collect()
    };
    let flat = slope((90. / pitch).round().max(1.) as usize);
    (
        median(&mut slope(1)),
        flat.iter().filter(|s| **s < 0.03492).count() as f64 / flat.len().max(1) as f64,
    )
}

/// Median of highest minus lowest point in discs of 5 km.
pub fn relief(z: &[f32], n: usize, pitch: f64) -> f64 {
    let by = ((5e3 / pitch / 34.) as usize).max(1);
    let m = n / by;
    let r = (2.5e3 / pitch / by as f64 - 0.5).round() as i32;
    let of = |k: usize, f: fn(f32, f32) -> f32, s: f32| {
        (0..by * by)
            .map(|c| z[(k / m * by + c / by) * n + k % m * by + c % by])
            .fold(s, f)
    };
    let hi: Vec<f32> = (0..m * m).map(|k| of(k, f32::max, f32::MIN)).collect();
    let lo: Vec<f32> = (0..m * m).map(|k| of(k, f32::min, f32::MAX)).collect();
    let disc: Vec<i32> = (-r..=r)
        .flat_map(|y| {
            (-r..=r)
                .filter(move |x| ((x * x + y * y) as f64) <= (r as f64 + 0.3).powi(2))
                .map(move |x| y * m as i32 + x)
        })
        .collect();
    let e = r as usize + 1;
    let mut v: Vec<f64> = (0..m * m)
        .filter(|k| {
            (e..m - e).contains(&(k % m))
                && (e..m - e).contains(&(k / m))
                && k % 3 == 0
                && lo[*k] >= 0.
        })
        .map(|k| {
            let at = |c: &i32| (k as i32 + c) as usize;
            let top = disc.iter().map(|c| hi[at(c)]).fold(f32::MIN, f32::max);
            let low = disc.iter().map(|c| lo[at(c)]).fold(f32::MAX, f32::min);
            (top - low.max(0.)) as f64
        })
        .collect();
    median(&mut v)
}

/// Spread of the Laplacian on cells of `by`, half its 16 to 84 % range.
pub fn curvature(z: &[f32], n: usize, pitch: f64, by: usize) -> f64 {
    let m = n / by;
    let g: Vec<f64> = (0..m * m)
        .map(|k| {
            (0..by * by)
                .map(|c| z[(k / m * by + c / by) * n + k % m * by + c % by] as f64)
                .sum::<f64>()
                / (by * by) as f64
        })
        .collect();
    let mut v: Vec<f64> = (0..m * m)
        .filter(|k| (1..m - 1).contains(&(k % m)) && (1..m - 1).contains(&(k / m)) && g[*k] > 0.)
        .map(|k| {
            (g[k + 1] + g[k - 1] + g[k + m] + g[k - m] - 4. * g[k]) / (pitch * by as f64).powi(2)
        })
        .collect();
    0.5 * (percentile(&mut v, 0.84) - percentile(&mut v, 0.16))
}
