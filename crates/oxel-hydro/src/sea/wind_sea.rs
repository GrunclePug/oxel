//! Fetch-limited directional wind waves and anisotropic Cox–Munk slope variance.
//!
//! One wave state drives both floating bodies (boats, crates, walkers, vehicles) and
//! the water surface that the renderer draws, down to [`CUTOFF_WAVELENGTH_M`]. Waves
//! shorter than that cutoff — and any resolved wave that becomes smaller than a pixel
//! with distance — transfer their exact slope variance into the anisotropic Cox–Munk
//! (1954) micro-slope budget so total slope variance is conserved at every distance.
//!
//! Fetch scaling follows the composite fetch-limited law of Kahma & Calkoen (1992,
//! *J. Phys. Oceanogr.* 22, 1389–1405), capped at the Pierson & Moskowitz (1964,
//! *J. Geophys. Res.* 69, 5181–5190) fully developed sea, with JONSWAP spectral shape
//! (Hasselmann et al. 1973) and `cos^(2s)(theta / 2)` directional spreading
//! (Hasselmann et al. 1980).
use crate::sea::airy;
use oxel_systems::{CELL, GRAVITY, Location, ground::Wave};
use std::f64::consts::{PI, TAU};
use std::sync::Arc;

/// Number of directional wave components shared between physics and rendering.
pub const COMPONENTS: usize = 16;

/// Shortest wavelength (m) resolved explicitly for floating bodies, the finest water vertex
/// mesh (`2 * CELL = 0.28125 m` Nyquist), and fragment normals. Everything shorter lives in
/// the empirical anisotropic Cox–Munk (1954) micro-slope variance budget.
pub const CUTOFF_WAVELENGTH_M: f64 = 0.30;

/// Side length (cells) and exact cell-multiple spacing (m) of the local upwind lee-shelter
/// grid (`32×32` at `114 * CELL = 16.03125 m` ≈ `513 m × 513 m`, packed into 1 KiB of
/// `Frame` with zero texture bindings and zero snap rounding drift).
pub const LEE_SIDE: usize = 32;
pub const LEE_STEP_CELLS: i128 = 114;
pub const LEE_CELL_M: f64 = LEE_STEP_CELLS as f64 * CELL;

/// Fully developed Pierson–Moskowitz (1964) dimensionless energy and peak frequency in `U_10`
/// (`E~ = alpha / (5 * (2*pi*f_p~)^4)` with `alpha = 0.0081`, `f_p~ = 0.130`).
const PM_ENERGY: f64 = 3.64e-3;
const PM_FP: f64 = 0.130;
/// Kahma & Calkoen (1992) composite dimensionless fetch coefficients:
/// `E~ = 5.2e-7 * X~^0.9`, `omega_p~ = 13.7 * X~^(-0.27)` (`f_p~ = 2.180 * X~^(-0.27)`).
const KC_ENERGY_COEFF: f64 = 5.2e-7;
const KC_ENERGY_EXP: f64 = 0.9;
const KC_FP_COEFF: f64 = 13.7 / TAU;
const KC_FP_EXP: f64 = -0.27;
/// Maximum significant steepness `H_s / lambda_p` (breaking safety cap for tiny fetch).
const MAX_SIG_STEEPNESS: f64 = 0.085;
/// Fetch scale (m) over which capillary/short-gravity slope variance builds from a puddle.
const COX_MUNK_FETCH_M: f64 = 25.;

fn smoothstep(edge0: f64, edge1: f64, x: f64) -> f64 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// Exact cell-modular wave turns `k · p / TAU` so phase never loses precision far from origin.
fn turns(place: Location, per_m: [f64; 2]) -> f64 {
    const ONE: f64 = (1_u128 << 64) as f64;
    let part = |cell: i128, k: f64| {
        let step = (CELL * k).rem_euclid(1.) * ONE;
        (cell as u64).wrapping_mul(step as u64)
    };
    let whole = part(place.cell[0], per_m[0]).wrapping_add(part(place.cell[1], per_m[1]));
    whole as f64 / ONE + place.local[0] * per_m[0] + place.local[2] * per_m[1]
}

/// Bulk sea state predicted by Kahma & Calkoen (1992) capped at Pierson–Moskowitz (1964).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SeaState {
    pub significant_height_m: f64,
    pub peak_period_s: f64,
    pub peak_wavelength_m: f64,
    pub peak_omega: f64,
    pub gamma: f64,
    pub dimensionless_fetch: f64,
    pub fetch_ramp: f64,
}

impl SeaState {
    /// Compute bulk fetch-limited wave parameters for 10 m wind `wind_mps`, upwind
    /// open-water fetch `fetch_m`, and downward gravity `gravity` (m/s²).
    pub fn fetch_limited(wind_mps: f64, fetch_m: f64, gravity: f64) -> Self {
        let g = gravity.max(1e-3);
        let u = wind_mps.max(0.);
        let f = fetch_m.max(0.);
        if u <= 1e-3 || f <= 0.1 {
            return Self::default();
        }
        let x_tilde = g * f / (u * u);
        let e_tilde = (KC_ENERGY_COEFF * x_tilde.powf(KC_ENERGY_EXP)).min(PM_ENERGY);
        let fp_tilde = (KC_FP_COEFF * x_tilde.powf(KC_FP_EXP)).max(PM_FP);
        // Viscous capillary-wave wind-onset threshold (~0.5–1.3 m/s; Munk 1947, Kahma &
        // Donelan 1988): light air below ~0.5 m/s leaves a calm lake mirror-flat.
        let onset = smoothstep(0.45, 1.35, u);
        let m0 = onset * e_tilde * (u * u / g).powi(2);
        let fp = fp_tilde * g / u;
        let peak_omega = TAU * fp;
        let peak_period_s = 1. / fp;
        let peak_wavelength_m = TAU * g / (peak_omega * peak_omega);
        let significant_height_m = (4. * m0.sqrt()).min(MAX_SIG_STEEPNESS * peak_wavelength_m);
        // JONSWAP peak enhancement: 3.3 for young fetch-limited seas, 1.0 at PM maturity.
        let maturity = (e_tilde / PM_ENERGY)
            .max((PM_FP / fp_tilde).powi(2))
            .clamp(0., 1.);
        let gamma = 3.3 - 2.3 * maturity * maturity;
        let fetch_ramp = 1. - (-f / COX_MUNK_FETCH_M).exp();
        Self {
            significant_height_m,
            peak_period_s,
            peak_wavelength_m,
            peak_omega,
            gamma,
            dimensionless_fetch: x_tilde,
            fetch_ramp,
        }
    }
}

/// Clean-surface anisotropic slope variance `[along_wind, cross_wind]` after
/// Cox & Munk (1954, *J. Opt. Soc. Am.* 44, 838–850).
///
/// Below the viscous capillary-wave onset (~0.45–1.35 m/s; Munk 1947, Kahma & Donelan 1988),
/// wind energy cannot overcome surface-tension/viscous damping, so light air (`0.4 m/s`)
/// leaves calm water a true mirror instead of smearing reflections.
pub fn cox_munk_variance(wind_mps: f64, fetch_m: f64) -> [f64; 2] {
    let u = wind_mps.max(0.);
    if u <= 1e-4 || fetch_m <= 0.05 {
        return [0.; 2];
    }
    let ramp = 1. - (-fetch_m.max(0.) / COX_MUNK_FETCH_M).exp();
    let onset = smoothstep(0.45, 1.35, u);
    let var_u = 3.16e-3 * u * ramp * onset;
    // Taper the empirical 0.003 intercept over 0..3.5 m/s and apply capillary onset
    // so calm air (<= 0.45 m/s) has zero slope variance and along >= cross everywhere.
    let var_c = (0.003 * smoothstep(0., 3.5, u) + 1.92e-3 * u) * ramp * onset;
    [var_u, var_c]
}

/// One resolved directional Airy wave component (`wavelength >= CUTOFF_WAVELENGTH_M`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Component {
    pub kx: f64,
    pub kz: f64,
    pub k: f64,
    pub wavelength: f64,
    pub omega: f64,
    pub amplitude: f64,
    pub phase0: f64,
    /// Wavenumber projections along wind (`ku`) and across wind (`kc`).
    pub ku: f64,
    pub kc: f64,
}

/// Exact anisotropic slope-variance partition in the wind frame `[along, across]`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VarianceBudget {
    /// Slope variance resolved on screen by drawn waves (`sum s_i^2 * 0.5 * A_i^2 * k_i^2`).
    pub drawn: [f64; 2],
    /// Unresolved slope variance carried into rough Fresnel, anisotropic glint, and mirror blur.
    pub hidden: [f64; 2],
    /// Distance-invariant total target slope variance (`drawn + hidden == total`).
    pub total: [f64; 2],
}

/// Upwind wind-sheltering map (lee behind forests, banks, and islands).
/// Values are in `0..=255` mapping to wind-speed transmission in `[0.0, 1.0]`.
#[derive(Clone, Debug, PartialEq)]
pub struct LeeMap {
    pub origin: Location,
    pub spacing_m: f64,
    pub side: usize,
    pub wind_dir: [f64; 2],
    pub shelter: Vec<u8>,
    pub stamp: u64,
}

impl LeeMap {
    /// Minimum wind-speed share in deep lee right behind a dense forest or island
    /// (Taylor & Salmon 1993; Judd et al. 1996: ~25–30% immediately downwind of a wood).
    const MIN_LEE: f64 = 0.28;

    /// Build a lee-shelter map around `centre` for unit `wind_dir` (`[sin, cos]`, blowing towards).
    /// `obstacle_height(at)` returns obstacle height above water level in metres (terrain + canopy).
    pub fn build(
        centre: Location,
        wind_dir: [f64; 2],
        stamp: u64,
        obstacle_height: impl Fn(Location) -> f64,
    ) -> Self {
        let side = LEE_SIDE;
        let spacing = LEE_CELL_M;
        let half = 0.5 * (side as f64) * spacing;
        // Snap origin to whole sampling pitches (`LEE_STEP_CELLS`) so moving the camera never
        // crawls the grid or drifts relative to `spacing_m`.
        let step_cells = LEE_STEP_CELLS;
        let origin = Location::at_cell(
            (centre.cell[0] - (half / CELL).round() as i128).div_euclid(step_cells) * step_cells,
            (centre.cell[1] - (half / CELL).round() as i128).div_euclid(step_cells) * step_cells,
        );
        let mut heights = vec![0.0_f32; side * side];
        for j in 0..side {
            for i in 0..side {
                let p =
                    origin.translated([(i as f64 + 0.5) * spacing, 0., (j as f64 + 0.5) * spacing]);
                heights[j * side + i] = obstacle_height(p).max(0.) as f32;
            }
        }
        let sample_h = |gx: f64, gz: f64| -> f64 {
            let x = gx.clamp(0., (side - 1) as f64);
            let z = gz.clamp(0., (side - 1) as f64);
            let x0 = (x.floor() as usize).min(side - 2);
            let z0 = (z.floor() as usize).min(side - 2);
            let fx = x - x0 as f64;
            let fz = z - z0 as f64;
            let a = f64::from(heights[z0 * side + x0]);
            let b = f64::from(heights[z0 * side + x0 + 1]);
            let c = f64::from(heights[(z0 + 1) * side + x0]);
            let d = f64::from(heights[(z0 + 1) * side + x0 + 1]);
            (a * (1. - fx) + b * fx) * (1. - fz) + (c * (1. - fx) + d * fx) * fz
        };
        // Probe upwind along `-wind_dir` over 10..160 m (typical forest lee reaches 10-15 H).
        const PROBES_M: [f64; 7] = [10., 20., 35., 55., 80., 115., 160.];
        let mut shelter = vec![255_u8; side * side];
        for j in 0..side {
            for i in 0..side {
                let mut blocked = 0.0_f64;
                for &dist in &PROBES_M {
                    let gx = i as f64 - wind_dir[0] * (dist / spacing);
                    let gz = j as f64 - wind_dir[1] * (dist / spacing);
                    if gx < 0. || gx > (side - 1) as f64 || gz < 0. || gz > (side - 1) as f64 {
                        break;
                    }
                    let h = sample_h(gx, gz);
                    if h > 0.25 {
                        // Angle ratio h/dist: 0.04 (~25 H downwind) to 0.26 (~4 H downwind).
                        blocked = blocked.max(smoothstep(0.04, 0.26, h / dist));
                    }
                }
                let open = 1. - (1. - Self::MIN_LEE) * blocked;
                shelter[j * side + i] = (open.clamp(0., 1.) * 255.).round() as u8;
            }
        }
        Self {
            origin,
            spacing_m: spacing,
            side,
            wind_dir,
            shelter,
            stamp,
        }
    }

    /// Bilinear lee wind-speed factor in `[MIN_LEE, 1.0]` at world `at`, matching GPU
    /// `wind_lee_at` including the smooth `6%` border taper to open water (`1.0`).
    pub fn at(&self, at: Location) -> f64 {
        let [dx, _, dz] = at.relative_to(self.origin);
        let width = self.side as f64 * self.spacing_m;
        let u = dx / width;
        let v = dz / width;
        let edge = u.min(1. - u).min(v.min(1. - v));
        let inside = smoothstep(0., 0.06, edge);
        if inside <= 0. {
            return 1.;
        }
        let last = (self.side - 1) as f64;
        let gx = (u * self.side as f64 - 0.5).clamp(0., last - 1e-6);
        let gz = (v * self.side as f64 - 0.5).clamp(0., last - 1e-6);
        let x0 = gx.floor() as usize;
        let z0 = gz.floor() as usize;
        let x1 = (x0 + 1).min(self.side - 1);
        let z1 = (z0 + 1).min(self.side - 1);
        let fx = gx - x0 as f64;
        let fz = gz - z0 as f64;
        let s = self.side;
        let sample = |x, z| f64::from(self.shelter[z * s + x]) / 255.;
        let a = sample(x0, z0) * (1. - fx) + sample(x1, z0) * fx;
        let b = sample(x0, z1) * (1. - fx) + sample(x1, z1) * fx;
        let val = a * (1. - fz) + b * fz;
        1. + (val - 1.) * inside
    }
}

/// GPU-ready snapshot of [`WindSea`] with phases anchored in `f64` to `anchor`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GpuWindSea {
    /// `[kx, kz, amplitude, phase_at_anchor]` for each resolved wave component.
    pub components: [[f32; 4]; COMPONENTS],
    /// `[u10, fetch_ramp, wind_dir_x, wind_dir_z]`.
    pub wind_meta: [f32; 4],
    /// `[active_count as f32, resolved_var_u, resolved_var_c, cutoff_wavelength_m]`.
    pub spec_meta: [f32; 4],
}

/// Unified fetch-limited directional wave state shared by physics and rendering.
#[derive(Clone, Debug, PartialEq)]
pub struct WindSea {
    pub wind_mps: f64,
    pub towards: f64,
    pub wind_dir: [f64; 2],
    pub fetch_m: f64,
    pub gravity: f64,
    pub state: SeaState,
    pub components: [Component; COMPONENTS],
    pub active: usize,
    /// Realized resolved surface-elevation variance `m0_resolved = 0.5 * sum(a_i^2)` (m²)
    /// after spectral truncation at [`CUTOFF_WAVELENGTH_M`] and any Cox–Munk slope cap.
    /// Reported separately from bulk `state.significant_height_m`; sub-cutoff roughness uses
    /// the empirical Cox–Munk (1954) slope-variance budget rather than integrating the omitted
    /// elevation tail.
    pub resolved_m0: f64,
    /// Full resolved slope variance `[along, across]` at `lee = 1, depth = inf, gust = 1`.
    pub resolved_variance: [f64; 2],
    pub lee: Option<Arc<LeeMap>>,
}

impl Default for WindSea {
    fn default() -> Self {
        Self::new(0., 0., 0., GRAVITY)
    }
}

impl WindSea {
    /// Build a fetch-limited directional wave spectrum for `wind_mps` towards `towards`
    /// (radians from +Z towards +X, matching `oxel_sky::Wind`), open-water fetch `fetch_m`,
    /// and downward gravity `gravity` (m/s²).
    pub fn new(wind_mps: f64, towards: f64, fetch_m: f64, gravity: f64) -> Self {
        let g = gravity.max(1e-3);
        let wind_mps = wind_mps.max(0.);
        let fetch_m = fetch_m.max(0.);
        let wind_dir = [towards.sin(), towards.cos()];
        let state = SeaState::fetch_limited(wind_mps, fetch_m, g);
        let mut sea = Self {
            wind_mps,
            towards,
            wind_dir,
            fetch_m,
            gravity: g,
            state,
            components: [Component::default(); COMPONENTS],
            active: 0,
            resolved_m0: 0.,
            resolved_variance: [0.; 2],
            lee: None,
        };
        if state.significant_height_m <= 1e-5 || state.peak_omega <= 1e-5 {
            return sea;
        }
        let omega_cut = (TAU * g / CUTOFF_WAVELENGTH_M).sqrt();
        let omega_low = 0.55 * state.peak_omega;
        let omega_high = (4.0 * state.peak_omega).min(omega_cut);
        if omega_low >= omega_high {
            return sea;
        }
        // Integrate the full continuous JONSWAP spectrum over [0.45*wp, 6.0*wp] so the
        // resolved band gets only its true fractional energy m0_resolved <= m0.
        const FULL_STEPS: usize = 1024;
        let full_lo = (0.45 * state.peak_omega).ln();
        let full_hi = (6.0 * state.peak_omega).ln();
        let d_ln = (full_hi - full_lo) / FULL_STEPS as f64;
        let mut total_s = 0.0_f64;
        for i in 0..FULL_STEPS {
            let w = (full_lo + (i as f64 + 0.5) * d_ln).exp();
            total_s += airy::jonswap(w, state.peak_omega, state.gamma) * w * d_ln;
        }
        if total_s <= 0. {
            return sea;
        }
        let m0 = (state.significant_height_m * 0.25).powi(2);
        let lo = omega_low.ln();
        let hi = omega_high.ln();
        let bin_d_ln = (hi - lo) / COMPONENTS as f64;
        // Partition [omega_low, omega_high] into COMPONENTS log-spaced bins, placing each
        // component at an incommensurate position inside its bin and integrating S(w) dw
        // over that bin so total resolved energy matches the continuous JONSWAP integral.
        let [ux, uz] = wind_dir;
        let [cx, cz] = [uz, -ux]; // cross-wind unit vector perpendicular to wind_dir
        let mut active = 0;
        let mut res_var = [0.; 2];
        for i in 0..COMPONENTS {
            let b0 = lo + i as f64 * bin_d_ln;
            let b1 = b0 + bin_d_ln;
            const SUB: usize = 32;
            let sub_d = (b1 - b0) / SUB as f64;
            let mut bin_s = 0.0_f64;
            for j in 0..SUB {
                let w = (b0 + (j as f64 + 0.5) * sub_d).exp();
                bin_s += airy::jonswap(w, state.peak_omega, state.gamma) * w * sub_d;
            }
            let m0_i = m0 * (bin_s / total_s);
            let jitter = 0.25 + 0.5 * airy::chance(10_007 + i as u64 * 17);
            let omega = (b0 + jitter * bin_d_ln).exp().min(omega_cut);
            let k = omega * omega / g;
            let wavelength = TAU / k;
            let amplitude = (2. * m0_i).sqrt();
            if amplitude <= 1e-6 {
                continue;
            }
            // Published Hasselmann et al. (1980, J. Phys. Oceanogr. 10, 1264-1280) eqs. (4)-(5)
            // directional spreading `cos^(2s)(theta / 2)`, switching at `f / f_p = 1.05` with
            // wave-age-dependent high-frequency tail exponent `mu = -2.33 - 1.45*(U_10/c_p - 1.17)`.
            // Sampled angles are truncated to the forward half-space `|theta| <= pi / 2` (no
            // upwind-travelling energy).
            let ratio = omega / state.peak_omega;
            let cp = g / state.peak_omega;
            let spread_s = if ratio <= 1.05 {
                6.97 * ratio.powf(4.06)
            } else {
                let mu = (-2.33 - 1.45 * (wind_mps / cp - 1.17)).clamp(-5.0, -1.5);
                9.77 * ratio.powf(mu)
            }
            .clamp(1.5, 12.0);
            // Stratified golden-ratio quantile with alternating +/- signs balances left/right.
            let q = ((i as f64 + 0.5) * 0.618_033_988_75).fract();
            let half_angle = inverse_cos2s_half(q, spread_s);
            let delta_theta = if i % 2 == 0 { half_angle } else { -half_angle };
            let angle = towards + delta_theta;
            let kx = k * angle.sin();
            let kz = k * angle.cos();
            let ku = kx * ux + kz * uz;
            let kc = kx * cx + kz * cz;
            let phase0 = TAU * airy::chance(73_121 + i as u64 * 31);
            res_var[0] += 0.5 * amplitude * amplitude * ku * ku;
            res_var[1] += 0.5 * amplitude * amplitude * kc * kc;
            sea.components[active] = Component {
                kx,
                kz,
                k,
                wavelength,
                omega,
                amplitude,
                phase0,
                ku,
                kc,
            };
            active += 1;
        }
        // Guarantee resolved slope variance never exceeds the Cox–Munk total budget.
        let cm = cox_munk_variance(wind_mps, fetch_m);
        let scale_u = if res_var[0] > cm[0] && res_var[0] > 0. {
            (cm[0] / res_var[0]).sqrt()
        } else {
            1.
        };
        let scale_c = if res_var[1] > cm[1] && res_var[1] > 0. {
            (cm[1] / res_var[1]).sqrt()
        } else {
            1.
        };
        let cap = scale_u.min(scale_c);
        if cap < 1. {
            for c in &mut sea.components[..active] {
                c.amplitude *= cap;
            }
            res_var[0] *= cap * cap;
            res_var[1] *= cap * cap;
        }
        let resolved_m0: f64 = sea.components[..active]
            .iter()
            .map(|c| 0.5 * c.amplitude * c.amplitude)
            .sum();
        sea.active = active;
        sea.resolved_m0 = resolved_m0;
        sea.resolved_variance = res_var;
        sea
    }

    /// Rebuild the spectrum for updated `(wind_mps, towards, fetch_m, gravity)` while
    /// preserving each component's instantaneous phase at `(ref_pos, time_s)` so changing
    /// wind or gravity never causes a phase jump `Δk·p - Δω·t`.
    pub fn rebuild_preserving_phase(
        &self,
        wind_mps: f64,
        towards: f64,
        fetch_m: f64,
        gravity: f64,
        ref_pos: Location,
        time_s: f64,
    ) -> Self {
        let mut next = Self::new(wind_mps, towards, fetch_m, gravity);
        if self.active == 0 || next.active == 0 {
            return next;
        }
        for (i, nc) in next.components[..next.active].iter_mut().enumerate() {
            let old = &self.components[i.min(self.active - 1)];
            let old_per_m = [old.kx / TAU, old.kz / TAU];
            let old_phase =
                (turns(ref_pos, old_per_m) * TAU - old.omega * time_s + old.phase0).rem_euclid(TAU);
            let new_per_m = [nc.kx / TAU, nc.kz / TAU];
            let new_base = (turns(ref_pos, new_per_m) * TAU - nc.omega * time_s).rem_euclid(TAU);
            nc.phase0 = (old_phase - new_base).rem_euclid(TAU);
        }
        next
    }

    /// True when no wind waves or wind slope variance are active (zero CPU cost fast path).
    pub fn is_calm(&self) -> bool {
        self.active == 0 && self.wind_mps <= 1e-4
    }

    /// Conservative upper bound on wave crest elevation (sum of active component amplitudes, m).
    pub fn max_amplitude(&self) -> f64 {
        self.components[..self.active]
            .iter()
            .map(|c| c.amplitude)
            .sum()
    }

    /// Shallow-water wave attenuation factor, identical on CPU and GPU.
    pub fn depth_attenuation(depth_m: f64, k: f64) -> f64 {
        if depth_m <= 0. {
            return 0.;
        }
        smoothstep(0., 0.08, depth_m) * (k * depth_m).tanh()
    }

    /// Resolved-wave amplitude response to a local gust wind-speed multiplier `gust_wind_factor`.
    /// Gust patches strongly modulate short capillary ripples (`cox_munk_variance`), while
    /// resolved gravity waves respond more gently.
    pub fn gust_wave_scale(gust_wind_factor: f64) -> f64 {
        (1. + 0.25 * (gust_wind_factor - 1.)).clamp(0.55, 1.45)
    }

    /// Pixel-footprint visibility `s_i in [0, 1]` of a wave of wavelength `wavelength_m`,
    /// identical on CPU and GPU.
    pub fn pixel_visibility(wavelength_m: f64, pixel_m: f64) -> f64 {
        smoothstep(2.2, 5.5, wavelength_m / pixel_m.max(1e-6))
    }

    /// Lee wind-speed factor at `at` (`1.0` if no lee map is attached).
    pub fn lee_at(&self, at: Location) -> f64 {
        self.lee.as_ref().map_or(1., |m| m.at(at))
    }

    /// Evaluate resolved wind-wave elevation and horizontal orbital velocity at world `at`,
    /// time `time_s`, local water depth `depth_m`, and local gust speed multiplier.
    pub fn eval(&self, at: Location, time_s: f64, depth_m: f64, gust_wind_factor: f64) -> Wave {
        if self.active == 0 || depth_m <= 1e-4 {
            return Wave::default();
        }
        let lee = self.lee_at(at);
        let env = lee * Self::gust_wave_scale(gust_wind_factor);
        let shallow_fade = smoothstep(0., 0.08, depth_m);
        let mut eta = 0.0_f64;
        let mut sx = 0.0_f64;
        let mut sz = 0.0_f64;
        let mut ux = 0.0_f64;
        let mut uy = 0.0_f64;
        let mut uz = 0.0_f64;
        for c in &self.components[..self.active] {
            let a = c.amplitude * env * shallow_fade * (c.k * depth_m).tanh();
            if a <= 1e-6 {
                continue;
            }
            let per_m = [c.kx / TAU, c.kz / TAU];
            let phase = (turns(at, per_m) * TAU - c.omega * time_s + c.phase0).rem_euclid(TAU);
            let (sin_p, cos_p) = phase.sin_cos();
            let h = a * cos_p;
            eta += h;
            let ds = -a * sin_p;
            sx += ds * c.kx;
            sz += ds * c.kz;
            let orb = h * c.omega / c.k;
            ux += orb * c.kx;
            uy += a * c.omega * sin_p;
            uz += orb * c.kz;
        }
        // Breaking limit: trough-to-crest <= 0.78 * depth (amplitude <= 0.35 * depth).
        let cap = 0.35 * depth_m;
        let scale = if eta.abs() > cap && eta.abs() > 1e-12 {
            cap / eta.abs()
        } else {
            1.
        };
        Wave {
            height: eta * scale,
            slope: [sx * scale, sz * scale],
            velocity: [ux * scale, uy * scale, uz * scale],
        }
    }

    /// Exact anisotropic slope-variance bookkeeping at any pixel footprint `pixel_m`.
    /// Guarantees `drawn[a] + hidden[a] == total[a]` and `hidden[a] >= 0` for both axes.
    pub fn variance_budget(
        &self,
        pixel_m: f64,
        depth_m: f64,
        lee: f64,
        gust_wind_factor: f64,
        ripple_scale: f64,
    ) -> VarianceBudget {
        let r = ripple_scale.max(0.);
        let calm = smoothstep(0.0008, 0.018, depth_m);
        let u_eff = self.wind_mps * lee.clamp(0., 1.) * gust_wind_factor.clamp(0.15, 2.0);
        let cm_raw = cox_munk_variance(u_eff, self.fetch_m);
        let cm = [cm_raw[0] * calm * r * r, cm_raw[1] * calm * r * r];
        let env = lee.clamp(0., 1.) * Self::gust_wave_scale(gust_wind_factor) * r;
        let shallow_fade = smoothstep(0., 0.08, depth_m);
        let mut full_res = [0.; 2];
        let mut drawn = [0.; 2];
        for c in &self.components[..self.active] {
            let a = c.amplitude * env * shallow_fade * (c.k * depth_m).tanh();
            let vu = 0.5 * a * a * c.ku * c.ku;
            let vc = 0.5 * a * a * c.kc * c.kc;
            let s = Self::pixel_visibility(c.wavelength, pixel_m);
            let s2 = s * s;
            full_res[0] += vu;
            full_res[1] += vc;
            drawn[0] += s2 * vu;
            drawn[1] += s2 * vc;
        }
        let total = [cm[0].max(full_res[0]), cm[1].max(full_res[1])];
        let hidden = [(total[0] - drawn[0]).max(0.), (total[1] - drawn[1]).max(0.)];
        VarianceBudget {
            drawn,
            hidden,
            total,
        }
    }

    /// Pack components for GPU shading with `f64` modular phases anchored to `anchor`.
    pub fn pack_gpu(&self, anchor: Location, time_s: f64) -> GpuWindSea {
        let mut components = [[0.0_f32; 4]; COMPONENTS];
        for (slot, c) in components.iter_mut().zip(&self.components[..self.active]) {
            let per_m = [c.kx / TAU, c.kz / TAU];
            let phase = (turns(anchor, per_m) * TAU - c.omega * time_s + c.phase0).rem_euclid(TAU);
            *slot = [c.kx as f32, c.kz as f32, c.amplitude as f32, phase as f32];
        }
        let fetch_ramp = if self.fetch_m > 0.05 {
            1. - (-self.fetch_m / COX_MUNK_FETCH_M).exp()
        } else {
            0.
        };
        GpuWindSea {
            components,
            wind_meta: [
                self.wind_mps as f32,
                fetch_ramp as f32,
                self.wind_dir[0] as f32,
                self.wind_dir[1] as f32,
            ],
            spec_meta: [
                self.active as f32,
                self.resolved_variance[0] as f32,
                self.resolved_variance[1] as f32,
                CUTOFF_WAVELENGTH_M as f32,
            ],
        }
    }
}

/// Positive angle `theta in [0, pi/2]` matching quantile `q in [0, 1]` of the positive half
/// of the `cos^(2s)(theta / 2)` directional spreading PDF.
fn inverse_cos2s_half(q: f64, s: f64) -> f64 {
    const N: usize = 256;
    let target = q.clamp(0., 1.);
    let mut cdf = [0.0_f64; N];
    let mut sum = 0.0_f64;
    let d_theta = (0.5 * PI) / N as f64;
    for (i, slot) in cdf.iter_mut().enumerate() {
        let theta = (i as f64 + 0.5) * d_theta;
        sum += (0.5 * theta).cos().powf(2. * s);
        *slot = sum;
    }
    let want = target * sum;
    let idx = cdf.partition_point(|&v| v < want).min(N - 1);
    (idx as f64 + 0.5) * d_theta
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fetch_limited_law_matches_lake_tahoe_and_ocean_regimes() {
        // Small mountain lake (~320 m fetch) at 8 m/s: ~1 decimetre high, 1-3 m long.
        let lake8 = SeaState::fetch_limited(8., 320., GRAVITY);
        assert!(
            (0.08..=0.16).contains(&lake8.significant_height_m),
            "lake 8 m/s Hs={:.3} m",
            lake8.significant_height_m
        );
        assert!(
            (1.2..=2.8).contains(&lake8.peak_wavelength_m),
            "lake 8 m/s Lp={:.2} m",
            lake8.peak_wavelength_m
        );

        // Lake at gentle default breeze (3 m/s): a few cm high, ~0.7 m long.
        let lake3 = SeaState::fetch_limited(3., 320., GRAVITY);
        assert!(
            (0.02..=0.06).contains(&lake3.significant_height_m),
            "lake 3 m/s Hs={:.3} m",
            lake3.significant_height_m
        );
        assert!(
            (0.5..=1.2).contains(&lake3.peak_wavelength_m),
            "lake 3 m/s Lp={:.2} m",
            lake3.peak_wavelength_m
        );

        // Lake Tahoe (~20 km fetch) at 8 m/s: ~0.5-0.8 m high, ~16 m long.
        let tahoe = SeaState::fetch_limited(8., 20_000., GRAVITY);
        assert!(
            (0.50..=0.85).contains(&tahoe.significant_height_m),
            "tahoe 8 m/s Hs={:.3} m",
            tahoe.significant_height_m
        );
        assert!(
            (13.0..=20.0).contains(&tahoe.peak_wavelength_m),
            "tahoe 8 m/s Lp={:.2} m",
            tahoe.peak_wavelength_m
        );

        // Planet ocean coast (~200 km fetch) at 10 m/s: long fully developed swell (> 1.8 m, > 70 m).
        let ocean = SeaState::fetch_limited(10., 200_000., GRAVITY);
        assert!(
            ocean.significant_height_m > 1.8 && ocean.peak_wavelength_m > 70.,
            "ocean 10 m/s Hs={:.2} m Lp={:.1} m",
            ocean.significant_height_m,
            ocean.peak_wavelength_m
        );
        assert!(ocean.gamma < 1.5, "mature sea should approach PM gamma=1");

        // Calm wind or tiny puddle gives zero waves.
        assert_eq!(
            SeaState::fetch_limited(0., 320., GRAVITY).significant_height_m,
            0.
        );
        assert_eq!(
            SeaState::fetch_limited(8., 0., GRAVITY).significant_height_m,
            0.
        );
    }

    #[test]
    fn anisotropic_cox_munk_variance_is_conserved_at_every_distance() {
        for (wind, fetch) in [(3., 320.), (8., 320.), (8., 20_000.), (12., 200_000.)] {
            let sea = WindSea::new(wind, 0.9, fetch, GRAVITY);
            let close = sea.variance_budget(0.002, 5.0, 1.0, 1.0, 1.0);
            // Total slope variance is strictly anisotropic along the wind at moderate/fresh wind.
            assert!(
                close.total[0] > close.total[1],
                "expected along-wind variance > cross-wind for U={wind}: {:?}",
                close.total
            );
            for pixel in [0.002, 0.02, 0.08, 0.25, 1.0, 10.0, 200.0] {
                let b = sea.variance_budget(pixel, 5.0, 1.0, 1.0, 1.0);
                for axis in 0..2 {
                    assert!(b.hidden[axis] >= 0., "negative hidden variance");
                    assert!(
                        (b.drawn[axis] + b.hidden[axis] - close.total[axis]).abs() < 1e-12,
                        "variance not conserved at pixel={pixel}: {b:?} vs {:?}",
                        close.total
                    );
                }
                // Far away, unresolved variance must absorb resolved variance instead of vanishing.
                if pixel >= 50.0 {
                    assert!(b.drawn[0] < 1e-9 && b.drawn[1] < 1e-9);
                    assert!((b.hidden[0] - close.total[0]).abs() < 1e-9);
                }
            }
        }
    }

    #[test]
    fn all_resolved_components_respect_cutoff_and_match_gpu_phase() {
        let sea = WindSea::new(8., 0.9, 320., GRAVITY);
        assert!(sea.active > 0);
        for c in &sea.components[..sea.active] {
            assert!(
                c.wavelength >= CUTOFF_WAVELENGTH_M - 1e-9,
                "wavelength {:.3} < cutoff {CUTOFF_WAVELENGTH_M}",
                c.wavelength
            );
        }
        // Check CPU eval vs GPU packed phase even 2^80 cells from the origin.
        let anchor = Location::at_cell(1_i128 << 80, -(1_i128 << 75));
        let off = [4.3, 0., -7.1];
        let at = anchor.translated(off);
        let t = 1234.5;
        let cpu = sea.eval(at, t, 6.0, 1.0);
        let gpu = sea.pack_gpu(anchor, t);
        let shallow = smoothstep(0., 0.08, 6.0);
        let mut gpu_eta = 0.0_f64;
        for slot in &gpu.components[..sea.active] {
            let kx = f64::from(slot[0]);
            let kz = f64::from(slot[1]);
            let amp = f64::from(slot[2]) * shallow * (kx.hypot(kz) * 6.0).tanh();
            let ph = kx * off[0] + kz * off[2] + f64::from(slot[3]);
            gpu_eta += amp * ph.cos();
        }
        assert!(
            (cpu.height - gpu_eta).abs() < 1e-4,
            "CPU {:.6} vs GPU {:.6} at far cell",
            cpu.height,
            gpu_eta
        );
    }

    #[test]
    fn lee_map_shelters_downwind_of_forest_and_recovers_open_water() {
        // Wall of 18 m trees for z <= 0, open water for z > 0, wind blowing +Z.
        let map = LeeMap::build(Location::new(0., 0., 80.), [0., 1.], 1, |p| {
            let [_, _, z] = p.relative_to(Location::ZERO);
            if z <= 0. { 18. } else { 0. }
        });
        let near_lee = map.at(Location::new(0., 0., 20.));
        let mid_lee = map.at(Location::new(0., 0., 90.));
        let far_open = map.at(Location::new(0., 0., 220.));
        assert!(
            near_lee < 0.40,
            "expected strong lee at 20 m: {near_lee:.3}"
        );
        assert!(
            mid_lee > near_lee + 0.15,
            "expected recovery at 90 m: {mid_lee:.3}"
        );
        assert!(
            far_open > 0.90,
            "expected open wind at 220 m: {far_open:.3}"
        );
    }

    #[test]
    fn calm_sea_costs_zero_and_shallow_waves_respect_breaking_cap() {
        let calm = WindSea::new(0., 0., 320., GRAVITY);
        assert!(calm.is_calm());
        assert_eq!(calm.eval(Location::ZERO, 10., 5., 1.), Wave::default());
        assert_eq!(cox_munk_variance(0., 320.), [0.; 2]);
        // Below the ~0.45 m/s viscous capillary-wave onset, a calm lake stays a glass mirror.
        let breath = cox_munk_variance(0.4, 320.);
        assert!(
            breath[0] < 1e-6 && breath[1] < 1e-6,
            "0.4 m/s calm air should be near-zero mirror variance: {breath:?}"
        );

        let rough = WindSea::new(15., 0.4, 200_000., GRAVITY);
        for depth in [0.005, 0.02, 0.1, 0.5] {
            let w = rough.eval(Location::new(3.1, 0., -2.7), 5.0, depth, 1.3);
            assert!(
                w.height.abs() <= 0.35 * depth + 1e-12,
                "height {:.4} exceeded breaking cap for depth {depth}",
                w.height
            );
        }
    }

    #[test]
    fn rebuild_preserves_phase_coherence_far_from_origin_and_late_in_time() {
        let ref_pos = Location::at_cell(1_i128 << 60, -(1_i128 << 58));
        let t = 1_000_000.25;
        let before = WindSea::new(6.0, 0.5, 320., GRAVITY);
        let after = before.rebuild_preserving_phase(6.4, 0.55, 320., 1.62, ref_pos, t);
        assert!(before.active > 0 && after.active > 0);
        for (i, nc) in after.components[..after.active].iter().enumerate() {
            let oc = &before.components[i.min(before.active - 1)];
            let p_old = (turns(ref_pos, [oc.kx / TAU, oc.kz / TAU]) * TAU - oc.omega * t
                + oc.phase0)
                .rem_euclid(TAU);
            let p_new = (turns(ref_pos, [nc.kx / TAU, nc.kz / TAU]) * TAU - nc.omega * t
                + nc.phase0)
                .rem_euclid(TAU);
            let diff = (p_new - p_old + PI).rem_euclid(TAU) - PI;
            assert!(
                diff.abs() < 1e-6,
                "component {i} jumped phase by {diff:.3e} rad at (2^60, 1e6 s)"
            );
        }
    }

    #[test]
    fn lee_border_fade_and_resolved_m0_accounting_are_consistent() {
        // Exact integer cell multiple eliminates origin-snapping pitch drift.
        assert!((LEE_CELL_M - LEE_STEP_CELLS as f64 * CELL).abs() < 1e-12);
        let map = LeeMap::build(Location::ZERO, [0., 1.], 1, |_| 25.);
        let width = map.side as f64 * map.spacing_m;
        // Center is deeply sheltered; 1% from border is smoothly tapered towards 1.0; outside is 1.0.
        let center = map.at(map.origin.translated([0.5 * width, 0., 0.5 * width]));
        let edge_mid = map.at(map.origin.translated([0.03 * width, 0., 0.5 * width]));
        let outside = map.at(map.origin.translated([-1., 0., 0.5 * width]));
        assert!(center < 0.40 && edge_mid > center + 0.15 && edge_mid < 0.99);
        assert_eq!(outside, 1.);

        // Realized resolved m0 is reported explicitly and bounded by bulk (Hs/4)^2.
        let sea = WindSea::new(8., 0.5, 320., GRAVITY);
        let bulk_m0 = (sea.state.significant_height_m * 0.25).powi(2);
        assert!(sea.resolved_m0 > 0. && sea.resolved_m0 <= bulk_m0 + 1e-12);
        // Cutoff wavelength strictly exceeds the finest terrain mesh Nyquist (2 * CELL = 0.28125 m).
        const { assert!(CUTOFF_WAVELENGTH_M > 2. * CELL) };
    }

    #[test]
    #[ignore = "a measurement"]
    fn wind_sea_cpu_cost() {
        use std::time::Instant;
        let sea = WindSea::new(8., 0.5, 320., GRAVITY);
        let mut sum = 0.0_f64;
        // Typical Lake step: ~32 hull/contact wave queries per tick + occasional LeeMap rebuild.
        let n_steps = 10_000;
        let t0 = Instant::now();
        for s in 0..n_steps {
            let t = s as f64 / 60.;
            for q in 0..32 {
                let p = Location::new(q as f64 * 0.3, 0., (s % 16) as f64 * 0.5);
                sum += sea.eval(p, t, 4.0, 1.05).height;
            }
        }
        let per_step_ms = t0.elapsed().as_secs_f64() * 1e3 / n_steps as f64;
        let t1 = Instant::now();
        let lee = LeeMap::build(Location::ZERO, [0., 1.], 1, |p| {
            let [_, _, z] = p.relative_to(Location::ZERO);
            if z <= 0. { 18. } else { 0. }
        });
        let lee_ms = t1.elapsed().as_secs_f64() * 1e3;
        println!(
            "WindSea CPU: 32 evals/step = {per_step_ms:.4} ms, LeeMap::build = {lee_ms:.4} ms (sum={sum:.3}, lee={:.2})",
            lee.at(Location::new(0., 0., 20.))
        );
    }
}
