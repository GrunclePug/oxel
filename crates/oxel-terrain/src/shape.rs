//! The recipe's large-scale shapes as pure functions of position: the
//! continent, tectonic uplift, the volcano's cone and crater.

use oxel_core::{Rng, libm};

use crate::noise::Noise;
use crate::recipe::{Recipe, RegionStyle, Volcano};

/// Noise streams; each field forks its own so adding one never shifts another.
pub(crate) mod stream {
    pub const COAST: u64 = 1;
    pub const RANGE_WARP: u64 = 2;
    pub const RANGE_MOD: u64 = 3;
    pub const HILLS: u64 = 4;
    pub const INIT: u64 = 5;
    pub const UPSAMPLE: u64 = 6;
    pub const VOLCANO: u64 = 7;
    pub const LAKES: u64 = 8;
    pub const LAKE_SHAPE: u64 = 9;
    pub const LAVA: u64 = 10;
    pub const JITTER: u64 = 11;
    pub const DETAIL: u64 = 12;
    pub const ROCK: u64 = 13;
    pub const PATCH: u64 = 14;
    pub const ALLUVIUM: u64 = 15;
    pub const SETTLEMENTS: u64 = 16;
    pub const REGION: u64 = 17;
}

/// Seed for a noise stream.
pub(crate) fn noise_seed(seed: u64, stream: u64) -> u64 {
    Rng::new(seed).fork(stream).next_u64()
}

pub(crate) fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Distance from `p` to segment `a`-`b`, and the parameter of the closest point.
pub(crate) fn segment_distance(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    let (dx, dz) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dz * dz;
    let t = if len2 > 0.0 {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dz) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (qx, qz) = (a.0 + dx * t - p.0, a.1 + dz * t - p.1);
    ((qx * qx + qz * qz).sqrt(), t)
}

/// Blended influence of authored climate/landform regions at a point.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RegionSample {
    pub temp_c: f64,
    pub moisture: f64,
    pub dunes: f64,
    pub mesas: f64,
    pub lush: f64,
    pub volcanic: f64,
    pub dune_relief_m: f64,
    pub mesa_step_m: f64,
}

pub(crate) struct Shape<'a> {
    pub r: &'a Recipe,
    coast: Noise,
    warp: Noise,
    modulation: Noise,
    hills: Noise,
    pub init: Noise,
    volcano: Noise,
    region: Noise,
}

impl<'a> Shape<'a> {
    pub(crate) fn new(r: &'a Recipe) -> Self {
        let n = |s| Noise::new(noise_seed(r.seed, s));
        Self {
            r,
            coast: n(stream::COAST),
            warp: n(stream::RANGE_WARP),
            modulation: n(stream::RANGE_MOD),
            hills: n(stream::HILLS),
            init: n(stream::INIT),
            volcano: n(stream::VOLCANO),
            region: n(stream::REGION),
        }
    }

    /// Positive on land, negative at sea: 1 minus the nearest land blob's
    /// relative distance, plus coast noise, minus any carved `sea` blobs.
    pub(crate) fn land(&self, x: f64, z: f64) -> f64 {
        let c = &self.r.coast;
        let s = c.scale_m;
        // Domain warp bends the blobs into bays and headlands; the noise
        // term then roughens the line and raises islets offshore.
        let ws = 1.6 * s;
        let wx = x + 0.6 * s * self.coast.fbm(x / ws + 71.0, z / ws, 4);
        let wz = z + 0.6 * s * self.coast.fbm(x / ws, z / ws - 71.0, 4);
        let mut best = f64::MAX;
        for b in &self.r.land {
            let (dx, dz) = (wx - b.centre.0, wz - b.centre.1);
            best = best.min((dx * dx + dz * dz).sqrt() / b.radius_m);
        }
        let mut v = 1.0 - best
            + c.noise * self.coast.fbm(x / s, z / s, 6)
            + 0.5 * c.noise * (self.coast.ridged(x / (0.3 * s) + 5.0, z / (0.3 * s), 4) - 0.5);
        if !self.r.sea.is_empty() {
            let mut sea_best = f64::MAX;
            for b in &self.r.sea {
                let (dx, dz) = (wx - b.centre.0, wz - b.centre.1);
                sea_best = sea_best.min((dx * dx + dz * dz).sqrt() / b.radius_m);
            }
            let sea_v =
                1.0 - sea_best - 0.5 * c.noise * self.coast.fbm(x / s + 19.0, z / s - 19.0, 4);
            v = v.min(-sea_v);
        }
        v
    }

    /// Evaluates authored climate and landform regions at `(x, z)`.
    pub(crate) fn region(&self, x: f64, z: f64) -> RegionSample {
        if self.r.regions.is_empty() {
            return RegionSample::default();
        }
        let mut out = RegionSample::default();
        let mut best_mesa_w = 0.0;
        for (k, reg) in self.r.regions.iter().enumerate() {
            let (dx, dz) = (x - reg.centre.0, z - reg.centre.1);
            let a = -reg.angle_deg.to_radians();
            let (ca, sa) = (libm::cos(a), libm::sin(a));
            let lx = dx * ca - dz * sa;
            let lz = dx * sa + dz * ca;
            let d = libm::hypot(lx / reg.radius_m.0, lz / reg.radius_m.1);
            if d > 1.5 {
                continue;
            }
            let s = (0.35 * reg.radius_m.0.min(reg.radius_m.1)).max(80.0);
            let off = f64::from(u32::try_from(k).expect("few regions")) * 43.1;
            let t = d + 0.22 * self.region.fbm(x / s + off, z / s - off, 3);
            let w = smoothstep(1.05, 0.55, t);
            if w <= 0.0 {
                continue;
            }
            out.temp_c += w * reg.temp_c;
            out.moisture += w * reg.moisture;
            match reg.style {
                RegionStyle::Normal => {}
                RegionStyle::Dunes => {
                    out.dunes = out.dunes.max(w);
                    let amp = if reg.relief_m > 0.0 {
                        reg.relief_m
                    } else {
                        18.0
                    };
                    out.dune_relief_m = out.dune_relief_m.max(w * amp);
                }
                RegionStyle::Mesas => {
                    out.mesas = out.mesas.max(w);
                    if w > best_mesa_w {
                        best_mesa_w = w;
                        out.mesa_step_m = if reg.relief_m > 0.0 {
                            reg.relief_m
                        } else {
                            45.0
                        };
                    }
                }
                RegionStyle::Lush => {
                    out.lush = out.lush.max(w);
                }
                RegionStyle::Volcanic => {
                    out.volcanic = out.volcanic.max(w);
                }
            }
        }
        let suppress = 1.0 - out.lush;
        out.dunes *= suppress;
        out.dune_relief_m *= suppress;
        out.mesas *= suppress;
        out.volcanic *= suppress;
        out
    }

    /// Wind-sculpted dune ridge factor in `[0, 1]` at `(x, z)` for `wavelength_m`.
    pub(crate) fn dune_ridge(&self, x: f64, z: f64, wind_from_deg: f64, wavelength_m: f64) -> f64 {
        let a = wind_from_deg.to_radians();
        let (ux, uz) = (libm::sin(a), -libm::cos(a));
        let along = x * ux + z * uz;
        let across = -x * uz + z * ux;
        let warp = 0.55
            * wavelength_m
            * self.region.fbm(
                along / (3.2 * wavelength_m) + 11.0,
                across / (2.4 * wavelength_m),
                3,
            );
        let phase = std::f64::consts::TAU * (along + warp) / wavelength_m;
        let crest = libm::pow((1.0 - libm::sin(phase).abs()).clamp(0.0, 1.0), 1.4);
        let chain = 0.65
            + 0.35
                * self.region.fbm(
                    across / (3.5 * wavelength_m) - 23.0,
                    along / (5.0 * wavelength_m),
                    2,
                );
        (crest * chain).clamp(0.0, 1.0)
    }

    /// Relative uplift (1.0 on the crest of a full-strength range).
    pub(crate) fn uplift(&self, x: f64, z: f64) -> f64 {
        let land = self.land(x, z);
        if land <= 0.0 {
            return 0.0;
        }
        let coastal = smoothstep(0.0, 0.12, land);
        let hills = self.r.hills * (0.6 + 0.6 * self.hills.fbm(x / 2500.0, z / 2500.0, 4));
        let mut ranges: f64 = 0.0;
        for (k, rg) in self.r.ranges.iter().enumerate() {
            let w = rg.width_m;
            let off = f64::from(u32::try_from(k).expect("few ranges")) * 31.7;
            // Warp the crest so it wanders like a real range.
            let wx = x + 0.45 * w * self.warp.fbm(x / (2.0 * w) + off, z / (2.0 * w), 4);
            let wz = z + 0.45 * w * self.warp.fbm(x / (2.0 * w), z / (2.0 * w) - off, 4);
            let mut d = f64::MAX;
            for seg in rg.points.windows(2) {
                d = d.min(segment_distance((wx, wz), seg[0], seg[1]).0);
            }
            let t = d / w;
            if t < 1.0 {
                let prof = (1.0 - t * t) * (1.0 - t * t);
                let m = 0.65 + 0.35 * self.modulation.fbm(x / (1.2 * w) + off, z / (1.2 * w), 4);
                ranges = ranges.max(rg.uplift * prof * m);
            }
        }
        let mut flat = 1.0;
        for p in &self.r.plains {
            let (dx, dz) = (x - p.centre.0, z - p.centre.1);
            // A ragged, soft edge so the plain blends into the hills.
            let t = (dx * dx + dz * dz).sqrt() / p.radius_m
                + 0.3
                    * self
                        .hills
                        .fbm(x / (0.6 * p.radius_m) + 53.0, z / (0.6 * p.radius_m), 4);
            flat *= 1.0 - p.flatten * smoothstep(1.1, 0.4, t);
        }
        (hills + ranges).max(0.0) * coastal * flat
    }

    /// Height of the volcano's cone (without the crater) at `(x, z)`.
    pub(crate) fn cone(&self, v: &Volcano, x: f64, z: f64) -> f64 {
        let (dx, dz) = (x - v.centre.0, z - v.centre.1);
        let r = (dx * dx + dz * dz).sqrt();
        if r >= v.radius_m {
            return 0.0;
        }
        // Concave stratovolcano flanks rising to a sharp rim at the crater's
        // edge; the crater itself is cut later.
        let k = 3.0;
        let cr = v.crater_radius_m;
        let t = r.max(cr) / v.radius_m;
        let foot = libm::exp(-k);
        let prof = (libm::exp(-k * t) - foot) / (1.0 - foot);
        let rough = 1.0 + 0.06 * self.volcano.fbm(x / 180.0, z / 180.0, 4);
        let lip = (r - cr) / (0.35 * cr);
        let rim = 0.04 * v.height_m * libm::exp(-lip * lip);
        (v.height_m * prof * rough + rim) * smoothstep(1.0, 0.9, r / v.radius_m)
    }

    /// Depth to cut for the crater at `(x, z)`: a bowl, steep at the walls.
    pub(crate) fn crater(&self, v: &Volcano, x: f64, z: f64) -> f64 {
        let (dx, dz) = (x - v.centre.0, z - v.centre.1);
        let t = (dx * dx + dz * dz).sqrt() / v.crater_radius_m;
        if t >= 1.0 {
            return 0.0;
        }
        v.crater_depth_m * (1.0 - t * t * t)
    }

    /// Volcanic ash over the cone's upper flanks, 0 to 1, with a ragged edge.
    pub(crate) fn ash(&self, v: &Volcano, x: f64, z: f64) -> f64 {
        let (dx, dz) = (x - v.centre.0, z - v.centre.1);
        let t = (dx * dx + dz * dz).sqrt() / v.radius_m
            + 0.12 * self.volcano.fbm(x / 400.0 + 9.0, z / 400.0, 4);
        smoothstep(0.55, 0.3, t)
    }
}
