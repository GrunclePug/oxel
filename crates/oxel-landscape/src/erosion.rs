//! Hydraulic (stream-power) and thermal (talus) erosion on the global grid.

use crate::flow::{self, Grid};
use crate::par;

/// Implicit stream-power erosion with uplift (Braun and Willett 2013), with
/// m = 0.5 and n = 1: `dh/dt = U - K sqrt(A) S`. Each iteration fills
/// depressions first, as if lakes filled with sediment. Sinks stay fixed.
/// `uplift_step` is the uplift per iteration (U dt) and `k_dt` is K dt.
pub(crate) fn stream_power(
    h: &mut Vec<f64>,
    uplift_step: &[f64],
    sink: &[bool],
    g: Grid,
    step: Step,
    iterations: u32,
    threads: usize,
) {
    let area = vec![g.cell * g.cell; g.len()];
    let alpha = step.d_dt / (g.cell * g.cell);
    let substeps = (alpha / 0.2).ceil().max(1.0);
    let a_sub = alpha / substeps;
    for _ in 0..iterations {
        // With `fill`, depressions fill with sediment; without, they keep their
        // floors and route over a filled copy.
        let mut f = h.clone();
        flow::flood(&mut f, g, sink, true);
        if step.fill {
            h.copy_from_slice(&f);
        }
        let rec = flow::receivers(&f, g, sink, threads);
        let order = flow::stack(&rec);
        let a = flow::accumulate(&order, &rec, &area);
        for &i in &order {
            let (i, r) = (i as usize, rec[i as usize] as usize);
            if r == i || f[i] > h[i] {
                continue;
            }
            let k = step.k_dt * a[i].sqrt() / g.step(i, r);
            h[i] = (h[i] + uplift_step[i] + k * h[r]) / (1.0 + k);
        }
        if alpha > 0.0 {
            for _ in 0..substeps as u32 {
                diffuse(h, sink, g, a_sub, threads);
            }
        }
    }
}

/// Constants of one stream-power run.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Step {
    /// Erodibility times the time step.
    pub k_dt: f64,
    /// Hillslope diffusivity times the time step (m²).
    pub d_dt: f64,
    /// Whether depressions fill with sediment.
    pub fill: bool,
}

/// One explicit step of linear hillslope diffusion (`a` = D dt / dx², at most 0.25).
fn diffuse(h: &mut Vec<f64>, sink: &[bool], g: Grid, a: f64, threads: usize) {
    let old = std::mem::take(h);
    let (nx, nz) = (g.nx, g.nz);
    *h = par::map(nx, nz, threads, |i| {
        if sink[i] {
            return old[i];
        }
        let (r, c) = (i / nx, i % nx);
        let at = |j: usize| old[j];
        let w = if c > 0 { at(i - 1) } else { old[i] };
        let e = if c + 1 < nx { at(i + 1) } else { old[i] };
        let no = if r > 0 { at(i - nx) } else { old[i] };
        let s = if r + 1 < nz { at(i + nx) } else { old[i] };
        old[i] + a * (w + e + no + s - 4.0 * old[i])
    });
}

/// Talus relaxation: material moves from each cell to any neighbour below
/// the stable slope `talus` (tan of the angle). Jacobi passes, so each cell's
/// new height depends only on the previous pass. Sinks are fixed and absorb
/// what reaches them.
pub(crate) fn thermal(
    h: &mut Vec<f64>,
    sink: &[bool],
    g: Grid,
    talus: f64,
    passes: u32,
    threads: usize,
) {
    const RATE: f64 = 0.12;
    for _ in 0..passes {
        let old = std::mem::take(h);
        *h = par::map(g.nx, g.nz, threads, |i| {
            if sink[i] {
                return old[i];
            }
            let mut delta = 0.0;
            for k in 0..8 {
                let Some(j) = g.neighbour(i, k) else { continue };
                let lim = talus * g.cell * flow::D8_LEN[k];
                let diff = old[i] - old[j];
                if diff > lim {
                    delta -= RATE * (diff - lim);
                } else if -diff > lim && !sink[j] {
                    delta += RATE * (-diff - lim);
                }
            }
            old[i] + delta
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thermal_caps_slopes_and_conserves_mass_away_from_sinks() {
        let g = Grid {
            nx: 8,
            nz: 8,
            cell: 1.0,
            half_x: 4.0,
            half_z: 4.0,
        };
        let mut h = vec![0.0; 64];
        h[27] = 20.0;
        let sink = vec![false; 64];
        let before: f64 = h.iter().sum();
        thermal(&mut h, &sink, g, 1.0, 300, 2);
        let after: f64 = h.iter().sum();
        assert!((before - after).abs() < 1e-9, "{before} {after}");
        for i in 0..64 {
            for k in 0..8 {
                if let Some(j) = g.neighbour(i, k) {
                    assert!(h[i] - h[j] <= flow::D8_LEN[k] + 0.05, "slope {i}->{j}");
                }
            }
        }
    }

    #[test]
    fn stream_power_lowers_land_toward_its_outlet() {
        let g = Grid {
            nx: 16,
            nz: 16,
            cell: 50.0,
            half_x: 400.0,
            half_z: 400.0,
        };
        let sink: Vec<bool> = (0..g.len()).map(|i| g.border(i)).collect();
        let mut h: Vec<f64> = (0..g.len())
            .map(|i| {
                if sink[i] {
                    0.0
                } else {
                    100.0 + crate::flow::fu(i % 7)
                }
            })
            .collect();
        let u = vec![0.0; g.len()];
        let before: f64 = h.iter().sum();
        let step = Step {
            k_dt: 0.1,
            d_dt: 500.0,
            fill: true,
        };
        stream_power(&mut h, &u, &sink, g, step, 5, 1);
        let after: f64 = h.iter().sum();
        assert!(after < before, "erosion removes material");
        assert!(h.iter().all(|&v| v >= 0.0));
    }
}
