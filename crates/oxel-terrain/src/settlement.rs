//! Settlement site placement and platform fitting (SPEC 5.19).
//!
//! Sites are placed where real towns grow (sheltered coast, river crossings,
//! fertile valleys, plains), on dry ground a road can reach, and each gets
//! a gently graded platform. Chunk sampling eases the ground onto the
//! platform across a blend margin wide enough that no step on it is higher
//! than [`WALKER_STEP_M`].

use oxel_core::{Rng, libm};

use crate::flow::{Grid, fu, u};
use crate::recipe::{Recipe, SettlementKindDef, WaterPreference};
use crate::road::Routing;
use crate::shape::stream;

/// The tallest step a walking character climbs without jumping, metres:
/// the character controller's autostep height (`oxel-physics`).
pub const WALKER_STEP_M: f64 = 0.15;

/// Steepest grade a platform's edge blend is planned for: below
/// [`WALKER_STEP_M`] per metre, leaving room for interpolation.
const BLEND_GRADE: f64 = 0.13;

/// Grid cells of dry land a site keeps between its blend's outer edge and
/// any sea, lake or river cell: chunk sampling reads water from the cells
/// around a point and draws river channels between cell centres.
const DRY_MARGIN_CELLS: f64 = 1.0;

/// A placed settlement site.
#[derive(Clone, Debug, PartialEq)]
pub struct Site {
    /// Settlement name.
    pub name: String,
    /// Settlement kind (e.g. "city", "town", "village", "farm", "camp").
    pub kind: String,
    /// Centre `(x, z)` in world metres.
    pub centre: (f64, f64),
    /// Footprint polygon vertices `(x, z)` in world metres, counter-clockwise.
    pub footprint: Vec<(f64, f64)>,
    /// Platform height in metres at the centre.
    pub platform_height: f64,
    /// Platform gradient `(grad_x, grad_z)`: height at `(x, z)` is
    /// `platform_height + grad_x * (x - cx) + grad_z * (z - cz)`.
    pub platform_gradient: (f64, f64),
    /// Footprint radius in metres: the platform covers this disc.
    pub radius_m: f64,
    /// Blend margin around the platform in metres.
    pub blend_m: f64,
    /// Road connection tier (1 for main road, 2+ for paths).
    pub tier: u32,
    /// Maximum allowed platform slope inside the footprint.
    pub max_slope: f64,
}

impl Site {
    /// Returns the origin and up-alignment rotation on the fitted platform
    /// plane. Returns `None` outside the footprint.
    pub fn platform_frame(
        &self,
        x: f64,
        z: f64,
    ) -> Option<(oxel_core::glam::DVec3, oxel_core::glam::DQuat)> {
        use oxel_core::glam::{DQuat, DVec3};
        if !self.contains(x, z) {
            return None;
        }
        let normal =
            DVec3::new(-self.platform_gradient.0, 1.0, -self.platform_gradient.1).normalize();
        Some((
            DVec3::new(x, self.platform_height_at(x, z), z),
            DQuat::from_rotation_arc(DVec3::Y, normal),
        ))
    }
    /// Platform height at `(x, z)`.
    pub fn platform_height_at(&self, x: f64, z: f64) -> f64 {
        self.platform_height
            + self.platform_gradient.0 * (x - self.centre.0)
            + self.platform_gradient.1 * (z - self.centre.1)
    }

    /// True if `(x, z)` is inside the footprint polygon.
    pub fn contains(&self, x: f64, z: f64) -> bool {
        let (cx, cz) = self.centre;
        let (dx, dz) = (x - cx, z - cz);
        if dx * dx + dz * dz > self.radius_m * self.radius_m * 1.4 {
            return false;
        }
        let mut inside = false;
        let n = self.footprint.len();
        let mut j = n - 1;
        for i in 0..n {
            let (xi, zi) = self.footprint[i];
            let (xj, zj) = self.footprint[j];
            if ((zi > z) != (zj > z)) && (x < (xj - xi) * (z - zi) / (zj - zi) + xi) {
                inside = !inside;
            }
            j = i;
        }
        inside
    }
}

/// A footprint polygon with `points` vertices inside the platform disc.
fn make_footprint(cx: f64, cz: f64, radius: f64, rng: &mut Rng, points: usize) -> Vec<(f64, f64)> {
    let step = 2.0 * std::f64::consts::PI / fu(points);
    (0..points)
        .map(|k| {
            let angle = fu(k) * step;
            let r = radius * (0.84 + 0.16 * rng.range_f64(0.0, 1.0));
            (cx + r * libm::cos(angle), cz + r * libm::sin(angle))
        })
        .collect()
}

/// Cells whose centres lie within `reach` of `(cx, cz)`.
fn cells_within(g: Grid, cx: f64, cz: f64, reach: f64) -> Vec<usize> {
    let lo_x = ((cx - reach + g.half_x) / g.cell).floor().max(0.0);
    let hi_x = ((cx + reach + g.half_x) / g.cell).ceil().min(fu(g.nx - 1));
    let lo_z = ((cz - reach + g.half_z) / g.cell).floor().max(0.0);
    let hi_z = ((cz + reach + g.half_z) / g.cell).ceil().min(fu(g.nz - 1));
    let mut out = Vec::new();
    let mut r = lo_z;
    while r <= hi_z {
        let mut c = lo_x;
        while c <= hi_x {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "row and column are clamped to 0..nz and 0..nx"
            )]
            let i = r as usize * g.nx + c as usize;
            let (x, z) = g.centre(i);
            if libm::hypot(x - cx, z - cz) <= reach {
                out.push(i);
            }
            c += 1.0;
        }
        r += 1.0;
    }
    out
}

/// Least-squares plane through the dry ground within `radius` of `(cx, cz)`,
/// tilted no more than half of `max_slope`: `(height at centre, gradient)`.
fn fit_platform_plane(
    cx: f64,
    cz: f64,
    radius: f64,
    max_slope: f64,
    h: &[f64],
    water: &[bool],
    g: Grid,
) -> (f64, (f64, f64)) {
    // Dry cells only: lake beds, sea floor and river channels would drag the
    // pad below the water beside it.
    let cells: Vec<usize> = cells_within(g, cx, cz, radius.max(g.cell))
        .into_iter()
        .filter(|&i| !water[i])
        .collect();
    if cells.is_empty() {
        return (g.bilinear(h, cx, cz), (0.0, 0.0));
    }
    let (mut sh, mut sx, mut sz, mut sxx, mut szz, mut sxz, mut sxh, mut szh) =
        (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    for &i in &cells {
        let (x, z) = g.centre(i);
        let (dx, dz, v) = (x - cx, z - cz, h[i]);
        sh += v;
        sx += dx;
        sz += dz;
        sxx += dx * dx;
        szz += dz * dz;
        sxz += dx * dz;
        sxh += dx * v;
        szh += dz * v;
    }
    let n = fu(cells.len());
    let (mx, mz, mh) = (sx / n, sz / n, sh / n);
    // Centred normal equations for h = a + gx * dx + gz * dz.
    let (cxx, czz, cxz) = (sxx / n - mx * mx, szz / n - mz * mz, sxz / n - mx * mz);
    let (cxh, czh) = (sxh / n - mx * mh, szh / n - mz * mh);
    let det = cxx * czz - cxz * cxz;
    let (mut gx, mut gz) = if det.abs() > 1e-9 {
        ((cxh * czz - czh * cxz) / det, (czh * cxx - cxh * cxz) / det)
    } else {
        (0.0, 0.0)
    };
    let cap = max_slope * 0.5;
    let len = libm::hypot(gx, gz);
    if len > cap {
        gx *= cap / len;
        gz *= cap / len;
    }
    (mh - gx * mx - gz * mz, (gx, gz))
}

/// The narrowest blend margin, from `base` up in 20% steps, that keeps the
/// eased ground under [`BLEND_GRADE`] at every ring cell; `None` where the
/// ground around is too steep or too far off the platform for any margin
/// up to `cap`.
fn blend_margin(
    g: Grid,
    rt: &Routing,
    centre: (f64, f64),
    radius: f64,
    plane: (f64, (f64, f64)),
    base: f64,
    cap: f64,
) -> Option<f64> {
    let at = |x: f64, z: f64| plane.0 + plane.1.0 * (x - centre.0) + plane.1.1 * (z - centre.1);
    let tilt = libm::hypot(plane.1.0, plane.1.1);
    let ring = cells_within(g, centre.0, centre.1, radius + cap + g.cell);
    let mut margin = base;
    while margin <= cap {
        // Eased ground h = plane + (ground - plane) * s(u), u = (d - radius) / margin:
        // its slope is at most tilt + ground slope * s + |ground - plane| * s'(u) / margin.
        let fits = ring.iter().all(|&i| {
            let (x, z) = g.centre(i);
            let d = libm::hypot(x - centre.0, z - centre.1);
            let u = (d - radius) / margin;
            if !(0.0..=1.0).contains(&u) {
                return true;
            }
            let s = u * u * (3.0 - 2.0 * u);
            let ds = 6.0 * u * (1.0 - u);
            let grade = tilt + rt.slope[i] * s + (rt.h[i] - at(x, z)).abs() * ds / margin;
            grade <= BLEND_GRADE
        });
        if fits {
            return Some(margin);
        }
        margin *= 1.2;
    }
    None
}

/// Builds a site at `(cx, cz)`, with what keeps it from standing there: a
/// footprint or blend within [`DRY_MARGIN_CELLS`] cells of sea, lake or
/// river, or no blend margin up to `cap` metres that keeps its edge walkable
/// (the blend is then `cap`).
pub(crate) fn make_site(
    name: String,
    k: &SettlementKindDef,
    (cx, cz): (f64, f64),
    g: Grid,
    rt: &Routing,
    rng: &mut Rng,
) -> (Site, Option<String>) {
    let plane = fit_platform_plane(cx, cz, k.radius_m, k.max_slope, &rt.h, &rt.water, g);
    let base = k.blend_m.max(30.0);
    let cap = (base * 4.0).max(160.0);
    let (blend_m, mut problem) = match blend_margin(g, rt, (cx, cz), k.radius_m, plane, base, cap) {
        Some(m) => (m, None),
        None => (
            cap,
            Some(format!(
                "no blend margin up to {cap:.0} m keeps its edge walkable"
            )),
        ),
    };
    let clear = k.radius_m + blend_m + DRY_MARGIN_CELLS * g.cell;
    if cells_within(g, cx, cz, clear).iter().any(|&i| rt.water[i]) {
        problem = Some(format!(
            "sea, lake or river lies within {clear:.0} m (radius {:.0} m, blend {blend_m:.0} m, \
             margin {:.0} m)",
            k.radius_m,
            DRY_MARGIN_CELLS * g.cell
        ));
    }
    let site = Site {
        name,
        kind: k.name.clone(),
        centre: (cx, cz),
        footprint: make_footprint(cx, cz, k.radius_m, rng, 16),
        platform_height: plane.0,
        platform_gradient: plane.1,
        radius_m: k.radius_m,
        blend_m,
        tier: k.tier,
        max_slope: k.max_slope,
    };
    (site, problem)
}

/// Cuts and fills a level bench into the global grid around every pin with
/// a `terrace_m`: level ground (the mean dry height within half the radius)
/// out to the radius, eased back to the ground by half the radius again.
pub(crate) fn cut_terraces(r: &Recipe, g: Grid, height: &mut [f32], water: &[bool]) {
    for p in &r.settlements.pinned {
        let radius = p.terrace_m;
        if radius <= 0.0 {
            continue;
        }
        let (cx, cz) = p.centre;
        let core: Vec<f64> = cells_within(g, cx, cz, (radius * 0.5).max(g.cell))
            .into_iter()
            .filter(|&i| !water[i])
            .map(|i| f64::from(height[i]))
            .collect();
        if core.is_empty() {
            continue;
        }
        let level = core.iter().sum::<f64>() / fu(core.len());
        for i in cells_within(g, cx, cz, radius * 1.5) {
            let (x, z) = g.centre(i);
            let t = crate::shape::smoothstep(radius, radius * 1.5, libm::hypot(x - cx, z - cz));
            let h = f64::from(height[i]);
            #[expect(clippy::cast_possible_truncation, reason = "heights are stored as f32")]
            let eased = (level + (h - level) * t) as f32;
            height[i] = eased;
        }
    }
}

/// Places the pinned sites, then scores candidate cells and places the
/// recipe's procedural sites, deterministically. Also returns the pins that
/// can't stand where pinned, as `(name, problem)`; they are placed anyway.
pub(crate) fn place_sites(
    r: &Recipe,
    g: Grid,
    rt: &Routing,
    to_ocean: &[f64],
    to_water: &[f64],
) -> (Vec<Site>, Vec<(String, String)>) {
    let mut rng = Rng::new(r.seed).fork(stream::SETTLEMENTS);
    let mut sites = Vec::new();
    let mut bad_pins = Vec::new();
    let kind_of = |name: &str| {
        r.settlements
            .kinds
            .iter()
            .find(|k| k.name == name)
            .expect("validated: pinned kinds are defined")
    };

    // 1. Hand-pinned sites, exactly where pinned.
    for p in &r.settlements.pinned {
        let k = kind_of(&p.kind);
        let (s, mut problem) = make_site(p.name.clone(), k, p.centre, g, rt, &mut rng);
        let bench = p.terrace_m * 1.5;
        if bench > 0.0
            && cells_within(g, p.centre.0, p.centre.1, bench)
                .iter()
                .any(|&i| rt.water[i])
        {
            problem = Some(format!(
                "its {bench:.0} m terrace covers sea, lake or river"
            ));
        }
        if let Some(problem) = problem {
            bad_pins.push((p.name.clone(), problem));
        }
        sites.push(s);
    }

    // 2. The network's component: the first pinned site's, else the largest.
    let target = sites
        .first()
        .and_then(|s| rt.anchor(g, s.centre, s.radius_m))
        .map(|c| rt.comp[c])
        .filter(|&c| c != 0)
        .or_else(|| {
            let mut size = Vec::new();
            for &c in &rt.comp {
                let c = c as usize;
                if c >= size.len() {
                    size.resize(c + 1, 0usize);
                }
                size[c] += 1;
            }
            (1..size.len())
                .max_by_key(|&c| (size[c], std::cmp::Reverse(c)))
                .map(u)
        });
    let Some(target) = target else {
        return (sites, bad_pins);
    };
    let to_river = crate::flow::distance(g, &rt.river);

    // 3. Procedural sites.
    let cells_u = u(g.len());
    let mut counter = 1u32;
    for k in &r.settlements.kinds {
        let spacing = k
            .min_spacing_m
            .max(r.settlements.min_spacing_m)
            .max(k.radius_m * 2.5);
        let reach = k.radius_m + k.blend_m.max(30.0);
        for _ in 0..k.count {
            let mut scored: Vec<(f64, usize)> = Vec::new();
            for _ in 0..4000 {
                let c = rng.below(cells_u) as usize;
                if !rt.pass[c] || rt.comp[c] != target {
                    continue;
                }
                let (x, z) = g.centre(c);
                let height = rt.h[c];
                if height < k.height_range_m.0 || height > k.height_range_m.1 {
                    continue;
                }
                if let Some(v) = &r.volcano {
                    let (dx, dz) = (x - v.centre.0, z - v.centre.1);
                    if dx * dx + dz * dz < v.radius_m * v.radius_m * 0.7 {
                        continue;
                    }
                }
                if sites.iter().any(|s: &Site| {
                    let (dx, dz) = (x - s.centre.0, z - s.centre.1);
                    dx * dx + dz * dz < spacing * spacing
                }) {
                    continue;
                }
                // The platform and its blend stay dry: no sea, lake or river.
                if to_water[c] < reach {
                    continue;
                }
                let around = cells_within(g, x, z, k.radius_m);
                let (sum, max) = around.iter().fold((0.0f64, 0.0f64), |(s, m), &i| {
                    (s + rt.slope[i], m.max(rt.slope[i]))
                });
                let avg = sum / fu(around.len().max(1));
                if avg > k.max_slope * 1.8 || max > 0.22 {
                    continue;
                }
                let mut score = 100.0 - avg * 250.0;
                for p in &r.plains {
                    let (dx, dz) = (x - p.centre.0, z - p.centre.1);
                    if dx * dx + dz * dz < p.radius_m * p.radius_m {
                        score += 60.0;
                    }
                }
                let coast = to_ocean[c] <= reach + 600.0;
                let river = to_river[c] <= reach + 300.0;
                score += match k.water {
                    WaterPreference::Coast if coast => 80.0,
                    WaterPreference::Coast => -50.0,
                    WaterPreference::River if river => 80.0,
                    WaterPreference::River => -40.0,
                    WaterPreference::Any if coast || river => 50.0,
                    WaterPreference::Any | WaterPreference::None => 0.0,
                };
                let span = (k.height_range_m.1 - k.height_range_m.0).max(1.0);
                score -= (height - k.height_range_m.0) / span * 20.0;
                scored.push((score, c));
            }
            // The best-scoring candidate whose blend margin works out and stays dry.
            scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
            for &(_, c) in scored.iter().take(40) {
                let name = format!("{}_{}", k.name, counter);
                if let (s, None) = make_site(name, k, g.centre(c), g, rt, &mut rng) {
                    counter += 1;
                    sites.push(s);
                    break;
                }
            }
        }
    }
    (sites, bad_pins)
}
