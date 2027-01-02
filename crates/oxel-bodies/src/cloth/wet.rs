//! Per-vertex wet-cloth state: soaking, evaporation, capillary wicking, bending
//! softening, Archimedes buoyancy, capillary cling and semi-implicit underwater drag.
use crate::cloth::params::{WetAtmosphere, WetParams};
use crate::cloth::sheet::Fabric;
use glam::Vec3A;

/// Relative humidity `[0, 1]` from specific humidity (kg/kg) and temperature (K),
/// using the Magnus-Tetens saturation vapour pressure (Alduchov & Eskridge 1996).
fn relative_humidity(specific_humidity: f32, temp_k: f32) -> f32 {
    if !specific_humidity.is_finite() || !temp_k.is_finite() || specific_humidity <= 0. {
        return 0.;
    }
    let a = WetAtmosphere::default();
    let tc = (temp_k - a.zero_c).clamp(-a.max_temp_c, a.max_temp_c);
    let es = a.sat_pa * (a.magnus_a * tc / (tc + a.magnus_b)).exp();
    let qs = a.vapor_ratio * es / (a.std_pressure - (1. - a.vapor_ratio) * es).max(1.);
    (specific_humidity / qs.max(1e-6)).clamp(0., 1.)
}

/// Zero-allocation steady-state wet-cloth field indexed by `Weave` point layout (`0..n`).
#[derive(Clone, Debug, Default)]
pub struct Wet {
    /// Wetness saturation `[0, 1]` per point.
    pub level: Vec<f32>,
    /// Submersion fraction `[0, 1]` per point from the latest water sample.
    pub submerged: Vec<f32>,
    /// Water flow velocity at submerged points, m/s.
    pub flow: Vec<Vec3A>,
    /// Reusable buffer for capillary wicking diffusion (zero per-step allocations).
    scratch: Vec<f32>,
    /// Last wetness values pushed into `Weave::apply_wet`, so slow gradual drying always
    /// triggers mass/bending updates and exact dry restoration.
    applied: Vec<f32>,
    /// Fast-path flag: `false` while all `level == 0` and all `submerged == 0`.
    pub active: bool,
}

impl Wet {
    /// Allocates dry wet-state buffers for `n` cloth vertices.
    pub fn new(n: usize) -> Self {
        Self {
            level: vec![0.; n],
            submerged: vec![0.; n],
            flow: vec![Vec3A::ZERO; n],
            scratch: vec![0.; n],
            applied: vec![0.; n],
            active: false,
        }
    }
    /// Records the current `level` as the baseline applied to `Weave`.
    pub fn mark_applied(&mut self) {
        if self.applied.len() != self.level.len() {
            self.applied.resize(self.level.len(), 0.);
        }
        self.applied.copy_from_slice(&self.level);
    }

    /// Whether any vertex is wet or submerged.
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Sets the wetness saturation `[0, 1]` of vertex `k`.
    pub fn set(&mut self, k: usize, w: f32) {
        if let Some(slot) = self.level.get_mut(k) {
            let v = if w.is_finite() { w.clamp(0., 1.) } else { 0. };
            *slot = v;
            if v > 0. {
                self.active = true;
            }
        }
    }

    /// Sets every vertex to wetness saturation `w` (`[0, 1]`).
    pub fn soak(&mut self, w: f32) {
        let v = if w.is_finite() { w.clamp(0., 1.) } else { 0. };
        self.level.fill(v);
        self.active = v > 0. || self.submerged.iter().any(|&s| s > 0.);
    }

    /// Resets wetness, submersion and water flow to completely dry.
    pub fn reset(&mut self) {
        self.level.fill(0.);
        self.submerged.fill(0.);
        self.flow.fill(Vec3A::ZERO);
        self.scratch.fill(0.);
        self.applied.fill(0.);
        self.active = false;
    }

    /// Clears the latest submersion and water-flow samples before a new query pass.
    pub fn clear_submersion(&mut self) {
        if !self.active {
            return;
        }
        self.submerged.fill(0.);
        self.flow.fill(Vec3A::ZERO);
    }

    /// Records submersion fraction `[0, 1]` and water velocity (m/s) at vertex `k`.
    pub fn set_submerged(&mut self, k: usize, frac: f32, water_vel: Vec3A) {
        if k < self.submerged.len() {
            let f = if frac.is_finite() {
                frac.clamp(0., 1.)
            } else {
                0.
            };
            self.submerged[k] = f;
            self.flow[k] = if water_vel.is_finite() {
                water_vel
            } else {
                Vec3A::ZERO
            };
            if f > 0. {
                self.active = true;
            }
        }
    }

    /// Absorbs rainfall (`rate_mm_s`, mm/s) on upward-facing exposed cloth vertices over `dt` (s).
    /// Hydrophobic fabrics (`water_hold <= 1e-4`) shed rain without absorbing it.
    pub fn rain(
        &mut self,
        area: &[f32],
        normals: &[Vec3A],
        rate_mm_s: f32,
        dt: f32,
        fabric: &Fabric,
    ) {
        if !rate_mm_s.is_finite()
            || !dt.is_finite()
            || rate_mm_s <= 0.
            || dt <= 0.
            || fabric.water_hold <= 1e-4
            || fabric.weight <= 0.
        {
            return;
        }
        // 1 mm/s of rain deposits 1e-3 m/s * 1000 kg/m³ = 1 kg/(m² s).
        let cap = (fabric.weight * fabric.water_hold) as f32;
        let base = rate_mm_s * 1e-3 * 1000.0 * dt / cap;
        let n = self.level.len().min(area.len()).min(normals.len());
        for k in 0..n {
            if area[k] <= 0. {
                continue;
            }
            let up = normals[k].y.abs().clamp(0., 1.);
            if up > 0. {
                let next = (self.level[k] + base * up).min(1.);
                if next > self.level[k] {
                    self.level[k] = next;
                    self.active = true;
                }
            }
        }
    }

    /// Advances soaking, evaporation and capillary wicking over `dt` (s) in shade (`sun_wm2 = 0`).
    /// Returns `true` when any vertex's wetness changed enough to refresh masses or bending.
    #[expect(
        clippy::too_many_arguments,
        reason = "standalone cloth wetness kernel takes physical state without coupling to Cloth"
    )]
    pub fn step(
        &mut self,
        dt: f32,
        edges: &[[u32; 2]],
        cell: f32,
        fabric: &Fabric,
        params: &WetParams,
        wind_speed: f32,
        humidity: f32,
        temp_k: f32,
    ) -> bool {
        self.step_with_sun(
            dt, edges, cell, fabric, params, wind_speed, humidity, temp_k, 0.,
        )
    }

    /// Advances soaking, wind/solar evaporation and capillary wicking over `dt` (s).
    /// Direct sunlight (`sun_wm2`, W/m², `1000` = clear noon sun) boosts evaporation over shade.
    #[expect(
        clippy::too_many_arguments,
        reason = "standalone cloth wetness kernel takes physical state without coupling to Cloth"
    )]
    pub fn step_with_sun(
        &mut self,
        dt: f32,
        edges: &[[u32; 2]],
        cell: f32,
        fabric: &Fabric,
        params: &WetParams,
        wind_speed: f32,
        humidity: f32,
        temp_k: f32,
        sun_wm2: f32,
    ) -> bool {
        if !self.active || !dt.is_finite() || dt <= 0. {
            return false;
        }
        let n = self.level.len();
        let atm = WetAtmosphere::default();
        let ref_hold = 1. + 0.5;
        let min_hold = 0.5 * 0.1;
        let hydrophilic = (fabric.water_hold as f32 / ref_hold).clamp(min_hold, ref_hold);
        let rh = relative_humidity(humidity, temp_k);
        let temp_factor =
            ((temp_k - atm.zero_c) / atm.ref_c).clamp(atm.min_temp_factor, atm.max_temp_factor);
        let still = params.still_air_dry.clamp(0., 1.);
        let sun_scale = sun_evap_factor(sun_wm2, params);
        let evap = params.dry_rate.max(0.)
            * (still + (1. - still) * wind_speed.max(0.).sqrt())
            * (1.0 - rh).max(atm.min_rh_gap)
            * temp_factor
            * sun_scale;
        let soak_k = params.soak_rate.max(0.) * hydrophilic;

        let mut max_se = 0.0f32;
        for k in 0..n {
            let prev = self.level[k];
            let sub = self.submerged[k];
            let mut w = prev;
            if sub > 0. {
                w += (1.0 - w) * (1.0 - (-soak_k * sub * dt).exp());
            }
            if sub < 1. && w > 0. {
                w = (w - evap * (1.0 - sub) * dt).max(0.);
            }
            w = w.clamp(0., 1.);
            self.level[k] = w;
            max_se = max_se.max((w - prev).abs());
        }
        let _ = max_se;

        // Capillary wicking along cloth edges, bounded by vertex degree for strict monotonicity.
        let mut max_wick = 0.0f32;
        if fabric.water_hold > 0.5 * 0.1
            && params.wick_diffusivity > 0.
            && cell.is_finite()
            && cell > 1e-6
            && !edges.is_empty()
        {
            if self.scratch.len() != n {
                self.scratch.resize(n, 0.);
            }
            self.scratch.fill(0.);
            let mut max_deg = 0.0f32;
            for &[a, b] in edges {
                let (ai, bi) = (a as usize, b as usize);
                if ai < n && bi < n && ai != bi {
                    self.scratch[ai] += 1.;
                    self.scratch[bi] += 1.;
                    max_deg = max_deg.max(self.scratch[ai]).max(self.scratch[bi]);
                }
            }
            if max_deg > 0. {
                let stable_cap = (0.5 / max_deg).min(0.25);
                let alpha = (params.wick_diffusivity * dt / (cell * cell)).min(stable_cap);
                self.scratch.fill(0.);
                for &[a, b] in edges {
                    let (ai, bi) = (a as usize, b as usize);
                    if ai < n && bi < n && ai != bi {
                        let flux = alpha * (self.level[bi] - self.level[ai]);
                        self.scratch[ai] += flux;
                        self.scratch[bi] -= flux;
                    }
                }
                for (w, &dw) in self.level.iter_mut().zip(&self.scratch) {
                    let next = (*w + dw).clamp(0., 1.);
                    max_wick = max_wick.max((next - *w).abs());
                    *w = next;
                }
            }
        }

        let _ = max_wick;
        self.active =
            self.level.iter().any(|&w| w > 1e-4) || self.submerged.iter().any(|&s| s > 0.);
        if !self.active {
            self.level.fill(0.);
        }
        if self.applied.len() != n {
            self.applied.resize(n, 0.);
        }
        let max_drift = self
            .level
            .iter()
            .zip(&self.applied)
            .map(|(&a, &b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        let needs_dry_restore = !self.active && self.applied.iter().any(|&a| a > 0.);
        max_drift > 1e-3 || needs_dry_restore
    }

    /// Wet-to-dry mass multiplier at vertex `k` (`1 + water_hold * level`), dimensionless
    /// (Chau et al. 2017; ASTM D2402).
    pub fn mass_factor(&self, k: usize, fabric: &Fabric) -> f32 {
        let w = self.level.get(k).copied().unwrap_or(0.);
        1.0 + fabric.water_hold.max(0.) as f32 * w
    }

    /// Wet bending-rigidity multiplier at vertex `k` in `[0.1, 1.0]`, scaled by hydrophilicity.
    pub fn bend_factor(&self, k: usize, fabric: &Fabric, params: &WetParams) -> f32 {
        let w = self.level.get(k).copied().unwrap_or(0.);
        let wh = fabric.water_hold.max(0.) as f32;
        let hydro = wh / (wh + 0.5);
        (1.0 - params.bend_soften.max(0.) * hydro * w).clamp(0.1, 1.0)
    }

    /// Effective gravitational acceleration at vertex `k` (m/s²), accounting for Archimedes
    /// buoyancy on the submerged fraction while absorbed water is neutrally buoyant.
    pub fn effective_gravity(
        &self,
        k: usize,
        g: Vec3A,
        fabric: &Fabric,
        params: &WetParams,
    ) -> Vec3A {
        let sub = self.submerged.get(k).copied().unwrap_or(0.);
        if sub <= 0. {
            return g;
        }
        let rho_f = (fabric.fiber_density as f32).max(1.0);
        let mf = self.mass_factor(k, fabric).max(1.0);
        let sub_scale = ((1.0 - params.water_density.max(0.) / rho_f) / mf).clamp(-1.0, 1.0);
        let scale = (1.0 - sub) + sub * sub_scale;
        g * scale
    }

    /// Added-water inertia factor `1 / (1 + m_added / m_cloth)` for submerged external
    /// accelerations at vertex `k` (step-size invariant).
    pub fn submerged_accel_scale(
        &self,
        k: usize,
        area: f32,
        light: f32,
        params: &WetParams,
    ) -> f32 {
        let sub = self.submerged.get(k).copied().unwrap_or(0.);
        if sub <= 0. || light <= 0. || area <= 0. {
            return 1.0;
        }
        let m_ratio =
            params.water_added_thick.max(0.) * params.water_density.max(0.) * area * sub * light;
        1.0 / (1.0 + m_ratio)
    }

    /// Semi-implicit, step-size-invariant underwater drag velocity update at vertex `k` (m/s).
    /// Applies quadratic normal/tangential water drag over substep `h` (s).
    #[expect(
        clippy::too_many_arguments,
        reason = "per-vertex drag kernel takes explicit kinematics and fabric area without borrowing Cloth"
    )]
    pub fn water_drag_step(
        &self,
        k: usize,
        v: Vec3A,
        normal: Vec3A,
        area: f32,
        light: f32,
        h: f32,
        params: &WetParams,
    ) -> Vec3A {
        let sub = self.submerged.get(k).copied().unwrap_or(0.);
        if sub <= 0. || light <= 0. || area <= 0. || h <= 0. {
            return v;
        }
        let flow = self.flow[k];
        let rel = v - flow;
        let n_sq = normal.length_squared();
        let n = if n_sq > 1e-12 {
            normal * n_sq.sqrt().recip()
        } else {
            Vec3A::ZERO
        };
        let rel_n = n * rel.dot(n);
        let rel_t = rel - rel_n;
        let scale = params.water_density.max(0.) * area * sub * light * h;
        let c_n = 0.5 * params.water_drag.max(0.) * rel_n.length() * scale;
        let c_t = 0.5 * params.water_skin_drag.max(0.) * rel_t.length() * scale;
        flow + rel_n / (1.0 + c_n) + rel_t / (1.0 + c_t)
    }

    /// Laplace capillary cling force (N) on a contacting surface at vertex `k`.
    /// Menisci vanish when submerged underwater (`*(1 - submerged)`).
    pub fn cling_force(&self, k: usize, area: f32, _fabric: &Fabric, params: &WetParams) -> f32 {
        let w = self.level.get(k).copied().unwrap_or(0.);
        let sub = self.submerged.get(k).copied().unwrap_or(0.);
        params.cling_pa.max(0.) * area.max(0.) * w * (1.0 - sub)
    }
}

/// Solar radiation drying multiplier (`>= 1.0`) shared by cloth and strands.
pub(crate) fn sun_evap_factor(sun_wm2: f32, params: &WetParams) -> f32 {
    if !sun_wm2.is_finite() || sun_wm2 <= 0. {
        return 1.;
    }
    let ref_wm2 = params.sun_ref_wm2.max(1.);
    let norm = (sun_wm2 / ref_wm2).min(params.sun_max_norm.max(0.));
    1. + params.sun_dry_boost.max(0.) * norm
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cotton_holds_water_rubber_does_not_and_buoyancy_reduces_weight() {
        let cotton = Fabric::cotton();
        let rubber = Fabric::rubber(0.5, 1e-3, 1e6, 1e-4);
        let shell = Fabric::shell();
        let params = WetParams::default();
        let g = Vec3A::new(0., -9.81, 0.);

        let mut wet = Wet::new(2);
        assert!(!wet.is_active());
        assert_eq!(wet.mass_factor(0, &cotton), 1.0);
        assert_eq!(wet.effective_gravity(0, g, &cotton, &params), g);

        wet.soak(1.0);
        assert!(wet.is_active());
        assert!((wet.mass_factor(0, &cotton) - 3.2).abs() < 1e-6);
        assert!((wet.mass_factor(0, &rubber) - 1.0).abs() < 1e-6);
        // Cotton softens ~37%, shell ~4%, rubber 0%.
        assert!((wet.bend_factor(0, &cotton, &params) - 0.6333).abs() < 0.01);
        assert!((wet.bend_factor(0, &shell, &params) - 0.959).abs() < 0.01);
        assert!((wet.bend_factor(0, &rubber, &params) - 1.0).abs() < 1e-6);

        wet.set_submerged(0, 1.0, Vec3A::ZERO);
        let g_sub = wet.effective_gravity(0, g, &cotton, &params);
        let expected_scale = (1.0 - 1000.0 / 1520.0) / 3.2;
        assert!((g_sub.y - g.y * expected_scale).abs() < 1e-4);
        assert!(g_sub.y < 0. && g_sub.y.abs() < g.y.abs());
    }

    #[test]
    fn semi_implicit_water_drag_is_bounded_across_rates_and_fast_flow() {
        let params = WetParams::default();
        let flow = Vec3A::new(10.0, 0.0, 0.0);
        let normal = Vec3A::new(1.0, 0.0, 0.0);
        let area = 0.0025; // 5 cm x 5 cm cell
        let light = 1.0 / (0.135 * area * 3.2);

        let mut wet = Wet::new(1);
        wet.set_submerged(0, 1.0, flow);

        for hz in [15.0f32, 60.0, 240.0] {
            let h = 1.0 / hz;
            let mut v = Vec3A::new(-2.0, 1.5, 0.5);
            for _ in 0..20 {
                let prev_err = (v - flow).length();
                v = wet.water_drag_step(0, v, normal, area, light, h, &params);
                assert!(v.is_finite(), "non-finite velocity at {hz} Hz");
                let err = (v - flow).length();
                assert!(
                    err <= prev_err + 1e-5,
                    "water drag grew relative speed at {hz} Hz: {prev_err} -> {err}"
                );
            }
            assert!(
                (v - flow).length() < 1.0,
                "cloth failed to approach 10 m/s flow at {hz} Hz: {v:?}"
            );
        }
    }

    #[test]
    fn capillary_wicking_spreads_monotonically_without_overshoot() {
        let cotton = Fabric::cotton();
        let params = WetParams {
            dry_rate: 0.0,
            wick_diffusivity: 5e-3,
            ..WetParams::default()
        };
        let n = 7;
        let edges: Vec<[u32; 2]> = (0..n as u32 - 1).map(|i| [i, i + 1]).collect();
        let mut wet = Wet::new(n);
        wet.set(0, 1.0);
        let total_before: f32 = wet.level.iter().sum();

        for _ in 0..50 {
            wet.step(0.05, &edges, 0.05, &cotton, &params, 0., 0.01, 293.15);
            for &w in &wet.level {
                assert!((0.0..=1.0).contains(&w), "wicking overshot: {w}");
            }
            for pair in wet.level.windows(2) {
                assert!(
                    pair[0] + 1e-6 >= pair[1],
                    "wicking lost monotonicity: {:?}",
                    wet.level
                );
            }
        }
        let total_after: f32 = wet.level.iter().sum();
        assert!((total_after - total_before).abs() < 1e-5);
        assert!(wet.level[3] > 0.01, "moisture failed to wick along strip");
    }

    #[test]
    fn warm_dry_wind_evaporates_faster_than_cold_humid_still_air() {
        let cotton = Fabric::cotton();
        let params = WetParams::default();
        let mut warm = Wet::new(4);
        let mut cold = Wet::new(4);
        warm.soak(0.8);
        cold.soak(0.8);

        for _ in 0..30 {
            warm.step(1.0, &[], 0.05, &cotton, &params, 6.0, 0.002, 303.15);
            cold.step(1.0, &[], 0.05, &cotton, &params, 0.0, 0.004, 275.15);
        }
        assert!(
            warm.level[0] < cold.level[0] - 0.1,
            "warm dry wind ({}) should dry much faster than cold humid still air ({})",
            warm.level[0],
            cold.level[0]
        );
    }

    #[test]
    fn rain_wets_horizontal_cloth_and_leaves_vertical_or_hydrophobic_dry() {
        let cotton = Fabric::cotton();
        let rubber = Fabric::rubber(0.5, 1e-3, 1e6, 1e-4);
        let area = [0.01f32, 0.01, 0.01, 0.0];
        let normals = [Vec3A::Y, Vec3A::NEG_Y, Vec3A::X, Vec3A::Y];

        let mut wet_cotton = Wet::new(4);
        wet_cotton.rain(&area, &normals, 0.01, 10.0, &cotton);
        assert!(wet_cotton.is_active());
        assert!(wet_cotton.level[0] > 0.3);
        assert!(
            (wet_cotton.level[1] - wet_cotton.level[0]).abs() < 1e-6,
            "two-sided horizontal cloth catches rain regardless of face winding"
        );
        assert_eq!(
            wet_cotton.level[2], 0.0,
            "vertical cloth stays dry in vertical rain"
        );
        assert_eq!(wet_cotton.level[3], 0.0, "zero-area padding stayed dry");

        let mut wet_rubber = Wet::new(4);
        wet_rubber.rain(&area, &normals, 0.01, 10.0, &rubber);
        assert!(!wet_rubber.is_active());
        assert_eq!(wet_rubber.level[0], 0.0);
    }

    #[test]
    fn cling_peaks_in_air_and_vanishes_when_submerged() {
        let cotton = Fabric::cotton();
        let params = WetParams::default();
        let area = 0.02;
        let mut wet = Wet::new(1);
        assert_eq!(wet.cling_force(0, area, &cotton, &params), 0.0);

        wet.set(0, 1.0);
        let in_air = wet.cling_force(0, area, &cotton, &params);
        assert!((in_air - params.cling_pa * area).abs() < 1e-6);

        wet.set_submerged(0, 0.5, Vec3A::ZERO);
        let half_sub = wet.cling_force(0, area, &cotton, &params);
        assert!((half_sub - 0.5 * in_air).abs() < 1e-6);

        wet.set_submerged(0, 1.0, Vec3A::ZERO);
        assert_eq!(wet.cling_force(0, area, &cotton, &params), 0.0);
    }

    #[test]
    fn sunlight_accelerates_drying_over_shade() {
        let cotton = Fabric::cotton();
        let params = WetParams::default();
        let mut sun = Wet::new(1);
        let mut shade = Wet::new(1);
        sun.set(0, 1.0);
        shade.set(0, 1.0);
        for _ in 0..30 {
            sun.step_with_sun(1.0, &[], 0.05, &cotton, &params, 1.5, 0.006, 293.15, 900.0);
            shade.step_with_sun(1.0, &[], 0.05, &cotton, &params, 1.5, 0.006, 293.15, 0.0);
        }
        assert!(
            sun.level[0] < shade.level[0] - 0.15,
            "900 W/m² sun ({}) should dry markedly faster than shade ({})",
            sun.level[0],
            shade.level[0]
        );
    }
}
