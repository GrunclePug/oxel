//! Data-driven, deterministic ecological scatter over a generated [`World`].
//!
//! Replaces hardcoded biome tables with RON-configurable vertical strata,
//! continuous smoothstep ecotone masks (climate, slope, elevation, water depth,
//! shore distance), multi-scale FBM grove/clearing clumping, and chunk-border-
//! consistent Poisson-disc minimum spacing.

use oxel_core::glam::{DQuat, DVec3};
use serde::{Deserialize, Serialize};

use crate::noise::{Noise, hash2, mix, signed_unit};
use crate::shape::smoothstep;
use crate::{Biome, ShoreInfo, WaterKind, World};

/// Smooth `[lo, hi]` acceptance band with soft transition edge `feather`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Band {
    /// Lower bound of full weight.
    pub min: f64,
    /// Upper bound of full weight.
    pub max: f64,
    /// Smoothstep ramp width outside `[min, max]`; 0 gives a hard cutoff.
    #[serde(default)]
    pub feather: f64,
}

impl Band {
    /// Weight in `0..=1` for `value`.
    pub fn weight(self, value: f64) -> f64 {
        if self.feather <= 0.0 {
            if value >= self.min && value <= self.max {
                1.0
            } else {
                0.0
            }
        } else {
            let lo = smoothstep(self.min - self.feather, self.min, value);
            let hi = 1.0 - smoothstep(self.max, self.max + self.feather, value);
            (lo * hi).clamp(0.0, 1.0)
        }
    }
}

/// Where in the land/water continuum a stratum places items.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum WaterDomain {
    /// Dry ground only (`WaterKind::None`).
    #[default]
    Dry,
    /// Shoreline / littoral zone (dry or shallow water near a coast, lake or river).
    Shoreline,
    /// Fully submerged beds (`WaterKind::Sea`, `Lake` or `River`, `depth > 0`).
    Submerged,
    /// Floating on calm water surfaces (`y = water_level`, e.g. lily pads).
    Surface,
}

/// Optional water-kind filter matching [`WaterKind`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WaterFilter {
    /// Ocean / sea water.
    Sea,
    /// Inland lake or oasis pool.
    Lake,
    /// Flowing river channel.
    River,
}

impl WaterFilter {
    fn matches(self, kind: WaterKind) -> bool {
        matches!(
            (self, kind),
            (Self::Sea, WaterKind::Sea)
                | (Self::Lake, WaterKind::Lake)
                | (Self::River, WaterKind::River)
        )
    }
}

/// Biome tag matching [`Biome`] for optional biome gating alongside continuous ecotones.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BiomeTag {
    /// Ocean floor.
    Ocean,
    /// Lake bed.
    Lake,
    /// Coastal beach.
    Beach,
    /// Grassland and meadow.
    Grassland,
    /// Dry steppe.
    Steppe,
    /// Forest.
    Forest,
    /// Marsh / wetland.
    Wetland,
    /// Alpine rock / tundra.
    Alpine,
    /// Snowfield.
    Snow,
    /// Volcanic ash / lava flank.
    Volcanic,
    /// Sand desert / dunes.
    Desert,
    /// Badlands mesas / canyons.
    Badlands,
}

impl BiomeTag {
    fn matches(self, b: Biome) -> bool {
        matches!(
            (self, b),
            (Self::Ocean, Biome::Ocean)
                | (Self::Lake, Biome::Lake)
                | (Self::Beach, Biome::Beach)
                | (Self::Grassland, Biome::Grassland)
                | (Self::Steppe, Biome::Steppe)
                | (Self::Forest, Biome::Forest)
                | (Self::Wetland, Biome::Wetland)
                | (Self::Alpine, Biome::Alpine)
                | (Self::Snow, Biome::Snow)
                | (Self::Volcanic, Biome::Volcanic)
                | (Self::Desert, Biome::Desert)
                | (Self::Badlands, Biome::Badlands)
        )
    }
}

/// One species or geological prop rule inside a [`Stratum`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpeciesRule {
    /// Game-defined species identifier (resolved to models by the game).
    pub species: String,
    /// Relative selection weight when environmental masks pass.
    #[serde(default = "default_one")]
    pub weight: f64,
    /// Optional region tags (matched against caller-supplied region label); empty matches all.
    #[serde(default)]
    pub regions: Vec<String>,
    /// Optional discrete biome filter; empty relies purely on continuous climate/slope/water bands.
    #[serde(default)]
    pub biomes: Vec<BiomeTag>,
    /// Optional water kind filter for `Submerged` / `Surface` / `Shoreline` rules.
    #[serde(default)]
    pub water_kinds: Vec<WaterFilter>,
    /// Continuous elevation band (metres).
    #[serde(default)]
    pub elevation: Option<Band>,
    /// Continuous terrain slope band (rise / run).
    #[serde(default)]
    pub slope: Option<Band>,
    /// Continuous moisture band (0 to 1).
    #[serde(default)]
    pub moisture: Option<Band>,
    /// Continuous temperature band (°C).
    #[serde(default)]
    pub temperature: Option<Band>,
    /// Continuous water depth band (metres; 0 on dry land).
    #[serde(default)]
    pub depth: Option<Band>,
    /// Continuous distance to nearest water shore (metres: `min(to_ocean, to_lake, river_edge)`).
    #[serde(default)]
    pub shore_dist: Option<Band>,
    /// Minimum/maximum uniform scale.
    #[serde(default = "default_scale")]
    pub scale: (f32, f32),
    /// Vertical offset in metres (negative embeds boulders/logs slightly into slopes).
    #[serde(default)]
    pub sink_m: f64,
    /// How strongly the placement tilts toward the ground normal (`0.0` upright, `1.0` flat on slope).
    #[serde(default)]
    pub align_normal: f32,
    /// Maximum tolerated road-verge mask (`0` = keep off roads & verges; `255` = allow verges).
    #[serde(default = "default_verge")]
    pub max_verge: u8,
}

/// One ecological layer (e.g. canopy, geology, understory, ground cover, micro-detritus, aquatic).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stratum {
    /// Stratum name (also hashed into the per-cell seed).
    pub name: String,
    /// Base lattice spacing in metres (`64.0 / cell_m` must be a positive integer).
    pub cell_m: f64,
    /// Minimum separation between placements in this stratum (Poisson-disc rejection, metres).
    #[serde(default)]
    pub min_spacing_m: f64,
    /// Base spawn probability before clumping and species weights (`0..=1`).
    #[serde(default = "default_density")]
    pub density: f64,
    /// Wavelength of FBM grove/clearing clumping noise (metres; `0` disables clumping).
    #[serde(default)]
    pub clump_scale_m: f64,
    /// Strength of FBM clumping (`0` = uniform, `1` = strong groves & open clearings).
    #[serde(default)]
    pub clump_strength: f64,
    /// Clump bias shifting open vs dense balance (`-1..=1`).
    #[serde(default)]
    pub clump_bias: f64,
    /// Land/water placement domain.
    #[serde(default)]
    pub domain: WaterDomain,
    /// Candidate species competing inside this stratum.
    pub rules: Vec<SpeciesRule>,
}

/// A full data-driven ecology table loaded from RON.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EcologyConfig {
    /// Ordered ecological strata.
    pub strata: Vec<Stratum>,
}

/// Maximum water depth (metres) permitted for [`WaterDomain::Shoreline`] placements.
const SHORELINE_MAX_DEPTH_M: f64 = 2.5;
/// Smallest supported lattice spacing in metres (`64.0 / 0.25 = 256` cells per chunk axis).
const MIN_CELL_M: f64 = 0.25;

impl EcologyConfig {
    /// Parses and validates an ecology table from RON text.
    ///
    /// # Errors
    /// Returns an error if the RON is malformed or a stratum specifies an
    /// unsupported `cell_m` (must divide 64.0 evenly within `[0.25, 64.0]`).
    pub fn parse(text: &str) -> Result<Self, String> {
        let cfg: Self = ron::from_str(text).map_err(|e| e.to_string())?;
        cfg.validate()?;
        Ok(cfg)
    }

    /// Checks that every stratum's lattice spacing divides the 64 m column cleanly.
    ///
    /// # Errors
    /// Returns a message naming the offending stratum on invalid `cell_m`.
    pub fn validate(&self) -> Result<(), String> {
        for s in &self.strata {
            if !s.cell_m.is_finite() || s.cell_m < MIN_CELL_M || s.cell_m > 64.0 {
                return Err(format!(
                    "stratum {:?}: cell_m {} must be in [{MIN_CELL_M}, 64.0]",
                    s.name, s.cell_m
                ));
            }
            let cells = 64.0 / s.cell_m;
            if (cells - cells.round()).abs() > 1e-6 {
                return Err(format!(
                    "stratum {:?}: cell_m {} does not divide 64.0 evenly",
                    s.name, s.cell_m
                ));
            }
        }
        Ok(())
    }
}

/// One deterministic placement emitted by [`scatter_column`].
#[derive(Clone, Debug, PartialEq)]
pub struct EcoPlacement {
    /// Stable deterministic seed (also usable as a unique key hash).
    pub seed: u64,
    /// Stratum index in [`EcologyConfig::strata`].
    pub stratum: usize,
    /// Selected species identifier from [`SpeciesRule::species`].
    pub species: String,
    /// World contact position (or water surface position for [`WaterDomain::Surface`]).
    pub pos: DVec3,
    /// Random rotation around +Y in radians.
    pub yaw: f64,
    /// Surface-normal tilt quaternion (`DQuat::IDENTITY` when upright).
    pub tilt: DQuat,
    /// Uniform scale.
    pub scale: f32,
}

fn default_one() -> f64 {
    1.0
}
fn default_density() -> f64 {
    0.5
}
fn default_scale() -> (f32, f32) {
    (0.85, 1.25)
}
fn default_verge() -> u8 {
    64
}

fn unit(seed: u64, salt: u64) -> f64 {
    (signed_unit(mix(seed ^ salt)) + 1.0) * 0.5
}

fn fnv_str(s: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325_u64;
    for b in s.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Deterministic candidate point and priority inside global grid cell `(gx, gz)`.
fn candidate(seed_base: u64, gx: i64, gz: i64, cell_m: f64) -> (u64, f64, f64) {
    let seed = hash2(seed_base, gx, gz);
    let px = (gx as f64 + 0.12 + unit(seed, 1) * 0.76) * cell_m;
    let pz = (gz as f64 + 0.12 + unit(seed, 2) * 0.76) * cell_m;
    (seed, px, pz)
}

/// Chunk-border-consistent Poisson rejection: keeps `(gx, gz)` only if no higher-priority
/// neighbor cell within `min_spacing_m` lies closer than `min_spacing_m`.
fn poisson_accept(
    seed_base: u64,
    (gx, gz): (i64, i64),
    (px, pz): (f64, f64),
    cell_m: f64,
    min_spacing_m: f64,
    my_prio: u64,
) -> bool {
    if min_spacing_m <= 0.0 {
        return true;
    }
    let reach = (min_spacing_m / cell_m).ceil() as i64;
    let min_sq = min_spacing_m * min_spacing_m;
    for dz in -reach..=reach {
        for dx in -reach..=reach {
            if dx == 0 && dz == 0 {
                continue;
            }
            let (ns, nx, nz) = candidate(seed_base, gx + dx, gz + dz, cell_m);
            let n_prio = mix(ns ^ 0x99);
            if n_prio > my_prio || (n_prio == my_prio && (dx < 0 || (dx == 0 && dz < 0))) {
                let ddx = nx - px;
                let ddz = nz - pz;
                if ddx * ddx + ddz * ddz < min_sq {
                    return false;
                }
            }
        }
    }
    true
}

fn rule_weight(
    rule: &SpeciesRule,
    region: &str,
    biome: Biome,
    info: &ShoreInfo,
    shore_d: f64,
) -> f64 {
    if rule.weight <= 0.0 {
        return 0.0;
    }
    if !rule.regions.is_empty() && !rule.regions.iter().any(|r| r == region) {
        return 0.0;
    }
    if !rule.biomes.is_empty() && !rule.biomes.iter().any(|b| b.matches(biome)) {
        return 0.0;
    }
    if !rule.water_kinds.is_empty() && !rule.water_kinds.iter().any(|wf| wf.matches(info.water)) {
        return 0.0;
    }
    if info.road_masks[0] > 0 || info.road_masks[1] > rule.max_verge {
        return 0.0;
    }
    let mut w = rule.weight;
    if let Some(b) = rule.elevation {
        w *= b.weight(info.elevation);
        if w <= 1e-4 {
            return 0.0;
        }
    }
    if let Some(b) = rule.slope {
        w *= b.weight(info.slope);
        if w <= 1e-4 {
            return 0.0;
        }
    }
    if let Some(b) = rule.moisture {
        w *= b.weight(info.moisture);
        if w <= 1e-4 {
            return 0.0;
        }
    }
    if let Some(b) = rule.temperature {
        w *= b.weight(info.temperature);
        if w <= 1e-4 {
            return 0.0;
        }
    }
    if let Some(b) = rule.depth {
        w *= b.weight(info.depth);
        if w <= 1e-4 {
            return 0.0;
        }
    }
    if let Some(b) = rule.shore_dist {
        w *= b.weight(shore_d);
        if w <= 1e-4 {
            return 0.0;
        }
    }
    w
}

/// Evaluates `config` deterministically over half-open 64 m column `(cx, cz)`.
///
/// `region_of(x, z)` supplies an optional region tag (e.g. `"coastal"`), and
/// `excluded(stratum_idx, x, z)` lets the caller mask out town pads, landmarks,
/// or viewpoints cleanly.
pub fn scatter_column(
    world: &World,
    config: &EcologyConfig,
    cx: i32,
    cz: i32,
    region_of: impl Fn(f64, f64) -> &'static str,
    excluded: impl Fn(usize, f64, f64) -> bool,
) -> Vec<EcoPlacement> {
    let mut out = Vec::new();
    let mut shore_lattice: Option<crate::surface::ShoreLattice> = None;
    for (stratum_idx, stratum) in config.strata.iter().enumerate() {
        let needs_shore = stratum.domain == WaterDomain::Shoreline
            || stratum.rules.iter().any(|r| r.shore_dist.is_some());
        let cell_m = stratum.cell_m.clamp(MIN_CELL_M, 64.0);
        let cells = ((64.0 / cell_m).round() as i64).max(1);
        let spacing = 64.0 / cells as f64;
        let name_hash = fnv_str(&stratum.name);
        let seed_base = world.recipe.seed ^ name_hash ^ ((stratum_idx as u64) << 40);
        let clump_noise = (stratum.clump_scale_m > 0.0 && stratum.clump_strength > 0.0)
            .then(|| Noise::new(seed_base ^ 0x51a7_c10b));

        for rz in 0..cells {
            for rx in 0..cells {
                let gx = i64::from(cx) * cells + rx;
                let gz = i64::from(cz) * cells + rz;
                let (seed, px, pz) = candidate(seed_base, gx, gz, spacing);
                if excluded(stratum_idx, px, pz) {
                    continue;
                }
                let Some(ci) = world.cell_at(px, pz) else {
                    continue;
                };
                let prio = mix(seed ^ 0x99);
                if !poisson_accept(
                    seed_base,
                    (gx, gz),
                    (px, pz),
                    spacing,
                    stratum.min_spacing_m,
                    prio,
                ) {
                    continue;
                }

                // Multi-scale FBM clumping (groves & clearings).
                let clump_mul = if let Some(noise) = &clump_noise {
                    let s = stratum.clump_scale_m;
                    let n = (noise.fbm(px / s, pz / s, 3) + 0.65) * 0.77 + stratum.clump_bias;
                    let mask = smoothstep(0.18, 0.78, n);
                    (1.0 - stratum.clump_strength) + stratum.clump_strength * mask
                } else {
                    1.0
                };
                let prob = (stratum.density * clump_mul).clamp(0.0, 1.0);
                if unit(seed, 3) >= prob {
                    continue;
                }

                let mut info = world.shore_info_coarse(px, pz);
                if needs_shore
                    && matches!(info.water, WaterKind::Sea | WaterKind::Lake)
                    && info.depth <= 4.0
                {
                    let grid = shore_lattice.get_or_insert_with(|| world.shore_lattice(cx, cz));
                    info.to_land = info.to_land.min(grid.to_dry_m(world, px, pz, info.to_land));
                }
                match stratum.domain {
                    WaterDomain::Dry if info.water != WaterKind::None => continue,
                    WaterDomain::Submerged | WaterDomain::Surface
                        if info.water == WaterKind::None || info.depth <= 0.02 =>
                    {
                        continue;
                    }
                    WaterDomain::Shoreline => {
                        let sd = info.nearest_shore_m();
                        if sd > 38.0 || info.depth > SHORELINE_MAX_DEPTH_M {
                            continue;
                        }
                    }
                    _ => {}
                }

                let biome = world.biome[ci];
                let region = region_of(px, pz);
                let shore_d = info.nearest_shore_m();

                let mut total_w = 0.0_f64;
                for r in &stratum.rules {
                    total_w += rule_weight(r, region, biome, &info, shore_d);
                }
                if total_w <= 1e-4 {
                    continue;
                }

                // Modulate survival smoothly by total ecotone suitability when < 1.0.
                if total_w < 1.0 && unit(seed, 4) >= total_w {
                    continue;
                }
                let pick = unit(seed, 5) * total_w;
                let mut acc = 0.0_f64;
                let mut chosen = None;
                for r in &stratum.rules {
                    let w = rule_weight(r, region, biome, &info, shore_d);
                    if w <= 0.0 {
                        continue;
                    }
                    acc += w;
                    if pick <= acc {
                        chosen = Some(r);
                        break;
                    }
                }
                let Some(rule) = chosen else {
                    continue;
                };

                let scale = rule.scale.0 + (rule.scale.1 - rule.scale.0) * (unit(seed, 6) as f32);
                let yaw = unit(seed, 7) * std::f64::consts::TAU;
                let y = match stratum.domain {
                    WaterDomain::Surface => info.water_level + rule.sink_m,
                    _ => info.elevation + rule.sink_m,
                };
                let tilt = if rule.align_normal > 0.01 && stratum.domain != WaterDomain::Surface {
                    let n = DVec3::new(
                        f64::from(info.normal[0]),
                        f64::from(info.normal[1]),
                        f64::from(info.normal[2]),
                    )
                    .normalize_or(DVec3::Y);
                    let blended = DVec3::Y
                        .lerp(n, f64::from(rule.align_normal.clamp(0.0, 1.0)))
                        .normalize_or(DVec3::Y);
                    if blended.y < 0.9999 {
                        DQuat::from_rotation_arc(DVec3::Y, blended)
                    } else {
                        DQuat::IDENTITY
                    }
                } else {
                    DQuat::IDENTITY
                };
                out.push(EcoPlacement {
                    seed,
                    stratum: stratum_idx,
                    species: rule.species.clone(),
                    pos: DVec3::new(px, y, pz),
                    yaw,
                    tilt,
                    scale,
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Recipe;
    use oxel_core::libm;

    fn sample_world() -> World {
        let recipe = Recipe::parse(include_str!("../recipes/small.ron")).unwrap();
        World::generate(&recipe, 2)
    }

    #[test]
    fn ecology_scatter_is_deterministic_and_honors_poisson_spacing() {
        let w = sample_world();
        let cfg = EcologyConfig::parse(
            r#"(
                strata: [
                    (
                        name: "canopy",
                        cell_m: 8.0,
                        min_spacing_m: 6.5,
                        density: 0.95,
                        clump_scale_m: 48.0,
                        clump_strength: 0.5,
                        domain: Dry,
                        rules: [
                            (
                                species: "oak",
                                weight: 1.0,
                                slope: Some((min: 0.0, max: 0.45, feather: 0.1)),
                                elevation: Some((min: 2.0, max: 300.0, feather: 2.0)),
                                scale: (0.9, 1.2),
                            ),
                        ],
                    ),
                ],
            )"#,
        )
        .unwrap();
        let a = scatter_column(&w, &cfg, 0, 0, |_, _| "any", |_, _, _| false);
        let b = scatter_column(&w, &cfg, 0, 0, |_, _| "any", |_, _, _| false);
        assert_eq!(a, b);
        assert!(!a.is_empty(), "expected placements in central chunk");
        // Check minimum spacing across both this chunk and adjacent chunk (1, 0).
        let mut all = a;
        all.extend(scatter_column(
            &w,
            &cfg,
            1,
            0,
            |_, _| "any",
            |_, _, _| false,
        ));
        for i in 0..all.len() {
            for j in (i + 1)..all.len() {
                let d = libm::hypot(all[i].pos.x - all[j].pos.x, all[i].pos.z - all[j].pos.z);
                assert!(d >= 6.49, "Poisson spacing violated: {d} m");
            }
        }
    }

    #[test]
    fn aquatic_column_shoreline_bounds_and_half_metre_lattice() {
        let w = sample_world();
        // S2: column (-7, -26) in small.ron has valid aquatic placements despite coarse corners.
        let aquatic = EcologyConfig::parse(
            r#"(
                strata: [(
                    name: "kelp",
                    cell_m: 4.0,
                    density: 1.0,
                    domain: Submerged,
                    rules: [(species: "kelp", weight: 1.0)],
                )],
            )"#,
        )
        .unwrap();
        let sub = scatter_column(&w, &aquatic, -7, -26, |_, _| "any", |_, _, _| false);
        assert!(
            !sub.is_empty(),
            "aquatic column (-7, -26) must not be dropped by coarse prefiltering"
        );

        // S3: deep open ocean emits zero Shoreline placements.
        let shore_cfg = EcologyConfig::parse(
            r#"(
                strata: [(
                    name: "shore",
                    cell_m: 4.0,
                    density: 1.0,
                    domain: Shoreline,
                    rules: [(species: "reeds", weight: 1.0)],
                )],
            )"#,
        )
        .unwrap();
        let offshore_cx = ((-w.half_x + 64.0) / 64.0).floor() as i32;
        let offshore_cz = ((-w.half_z + 64.0) / 64.0).floor() as i32;
        let offshore = scatter_column(
            &w,
            &shore_cfg,
            offshore_cx,
            offshore_cz,
            |_, _| "any",
            |_, _, _| false,
        );
        assert!(
            offshore.is_empty(),
            "deep offshore ocean must emit zero shoreline placements, got {}",
            offshore.len()
        );

        // S3 wet-side precision on a 64 m coarse grid: test all three coastal points
        // (-994, 1246) (dry within 0.50 m), (1746, -402) (dry within 37.50 m, depth ~2.38 m),
        // and (1715.423917, -265.221116) (dry patch at (1696, -288), depth ~1.0 m).
        let mut recipe64 = Recipe::parse(include_str!("../recipes/small.ron")).unwrap();
        recipe64.cell_m = 64.0;
        let w64 = World::generate(&recipe64, 2);
        let p_close = w64.shore_info(-994.0, 1246.0);
        assert!(
            p_close.nearest_shore_m() <= 1.0,
            "64 m grid point (-994, 1246) must report <= 1.0 m to shore, got {:.2} m",
            p_close.nearest_shore_m()
        );
        let p_mid = w64.shore_info(1746.0, -402.0);
        assert!(
            p_mid.nearest_shore_m() <= 38.0,
            "64 m grid point (1746, -402) (depth {:.2} m) must report <= 38.0 m to shore, got {:.2} m",
            p_mid.depth,
            p_mid.nearest_shore_m()
        );
        let p_narrow = w64.shore_info(1715.423917, -265.221116);
        assert!(
            p_narrow.nearest_shore_m() < 31.0,
            "64 m grid point (1715.42, -265.22) must see narrow dry patch (1696, -288) within 31 m, got {:.2} m",
            p_narrow.nearest_shore_m()
        );
        // Shared column lattice matches standalone shore_info bit-for-bit across narrow
        // dry patches, tight 0..1 m bands, 0..5.3 m bands (seed 12786161406612405947),
        // and the 38 m cutoff (seed 7406675395183573570).
        let cx = (1715.423917_f64 / 64.0).floor() as i32;
        let cz = (-265.221116_f64 / 64.0).floor() as i32;
        let lattice = w64.shore_lattice(cx, cz);
        let c_narrow = w64.shore_info_coarse(1715.423917, -265.221116);
        let lat_narrow = c_narrow.to_land.min(lattice.to_dry_m(
            &w64,
            1715.423917,
            -265.221116,
            c_narrow.to_land,
        ));
        assert!(
            (lat_narrow - p_narrow.nearest_shore_m()).abs() < 1e-12,
            "shared column lattice ({lat_narrow:.9} m) must match standalone shore_info ({:.9} m)",
            p_narrow.nearest_shore_m()
        );
        let shore_col = scatter_column(&w64, &shore_cfg, cx, cz, |_, _| "any", |_, _, _| false);
        assert!(
            shore_col
                .iter()
                .any(|p| { libm::hypot(p.pos.x - 1715.423917, p.pos.z - (-265.221116)) < 4.5 }),
            "shoreline scatter in ({cx}, {cz}) must retain candidates near (1715.42, -265.22)"
        );

        // Close contour band (0..1 m) near (-994, 1246): lattice must match bisected shore_info.
        let cx_close = (-994.0_f64 / 64.0).floor() as i32;
        let cz_close = (1246.0_f64 / 64.0).floor() as i32;
        let c_close = w64.shore_info_coarse(-994.0, 1246.0);
        let lat_close = c_close
            .to_land
            .min(w64.shore_lattice(cx_close, cz_close).to_dry_m(
                &w64,
                -994.0,
                1246.0,
                c_close.to_land,
            ));
        assert!(
            (lat_close - p_close.nearest_shore_m()).abs() < 1e-12 && lat_close <= 1.0,
            "close lattice ({lat_close:.9} m) must match standalone shore_info ({:.9} m)",
            p_close.nearest_shore_m()
        );
        let tight_shore = EcologyConfig::parse(
            r#"(
                strata: [(
                    name: "shore",
                    cell_m: 1.0,
                    density: 1.0,
                    domain: Shoreline,
                    rules: [(species: "reeds", weight: 1.0, shore_dist: Some((min: 0.0, max: 1.0, feather: 0.0)))],
                )],
            )"#,
        )
        .unwrap();
        let tight_hits = scatter_column(
            &w64,
            &tight_shore,
            cx_close,
            cz_close,
            |_, _| "any",
            |_, _, _| false,
        );
        assert!(
            tight_hits
                .iter()
                .any(|p| libm::hypot(p.pos.x - (-994.0), p.pos.z - 1246.0) < 1.5),
            "0..1 m shoreline band must retain bisected littoral candidates near (-994, 1246)"
        );

        // Column (-16, 19) at 1 m spacing: require seed 12786161406612405947 in the 0..5.3 m band
        // (its exact contour distance is ~5.1778 m, which a coarse 3x3 lookup missed).
        let band_5_3 = EcologyConfig::parse(
            r#"(
                strata: [(
                    name: "shore",
                    cell_m: 1.0,
                    density: 1.0,
                    domain: Shoreline,
                    rules: [(species: "reeds", weight: 1.0, shore_dist: Some((min: 0.0, max: 5.3, feather: 0.0)))],
                )],
            )"#,
        )
        .unwrap();
        let hits_5_3 = scatter_column(&w64, &band_5_3, -16, 19, |_, _| "any", |_, _, _| false);
        assert!(
            hits_5_3.iter().any(|p| p.seed == 12786161406612405947),
            "column (-16, 19) at 1 m spacing must retain seed 12786161406612405947 in the 0..5.3 m band"
        );
        let lat_close_full = w64.shore_lattice(-16, 19);
        for hit in hits_5_3.iter().take(64) {
            let standalone = w64.shore_info(hit.pos.x, hit.pos.z);
            let coarse = w64.shore_info_coarse(hit.pos.x, hit.pos.z);
            let refined = coarse.to_land.min(lat_close_full.to_dry_m(
                &w64,
                hit.pos.x,
                hit.pos.z,
                coarse.to_land,
            ));
            assert!(
                (refined - standalone.to_land).abs() < 1e-12,
                "(-16, 19) lattice ({refined:.9}) must equal standalone shore_info ({:.9}) at ({:.3}, {:.3})",
                standalone.to_land,
                hit.pos.x,
                hit.pos.z
            );
        }

        // Column (21, 10) at 0.5 m spacing: exact agreement with standalone shore_info on the
        // 38 m shoreline cutoff (seed 7406675395183573570) and sampled candidates.
        let fine_shore = EcologyConfig::parse(
            r#"(
                strata: [(
                    name: "shore",
                    cell_m: 0.5,
                    density: 1.0,
                    domain: Shoreline,
                    rules: [(species: "reeds", weight: 1.0)],
                )],
            )"#,
        )
        .unwrap();
        let col_21_10 = scatter_column(&w64, &fine_shore, 21, 10, |_, _| "any", |_, _, _| false);
        assert!(
            col_21_10.iter().any(|p| p.seed == 7406675395183573570),
            "column (21, 10) must retain seed 7406675395183573570 whose bisected shore distance is < 38 m"
        );
        let lat_21_10 = w64.shore_lattice(21, 10);
        for hit in col_21_10.iter().take(64) {
            let standalone = w64.shore_info(hit.pos.x, hit.pos.z);
            let coarse = w64.shore_info_coarse(hit.pos.x, hit.pos.z);
            let refined =
                coarse
                    .to_land
                    .min(lat_21_10.to_dry_m(&w64, hit.pos.x, hit.pos.z, coarse.to_land));
            assert!(
                (refined - standalone.to_land).abs() < 1e-12,
                "(21, 10) lattice ({refined:.9}) must equal standalone shore_info ({:.9}) at ({:.3}, {:.3})",
                standalone.to_land,
                hit.pos.x,
                hit.pos.z
            );
        }

        // Search miss beyond 42 m must preserve coarse to_land instead of clamping to 42 m.
        let p_far_coarse = w64.shore_info_coarse(1760.0, -416.0);
        let p_far = w64.shore_info(1760.0, -416.0);
        assert!(
            (p_far.to_land - p_far_coarse.to_land).abs() < 1e-9 && p_far.to_land > 42.0,
            "search miss at (1760, -416) must preserve coarse to_land ({:.2} m), got {:.2} m",
            p_far_coarse.to_land,
            p_far.to_land
        );
        let lat_far = w64
            .shore_lattice(
                (1760.0_f64 / 64.0).floor() as i32,
                (-416.0_f64 / 64.0).floor() as i32,
            )
            .to_dry_m(&w64, 1760.0, -416.0, p_far_coarse.to_land);
        assert!(
            lat_far.is_infinite(),
            "lattice search miss at (1760, -416) must return infinity, got {lat_far:.2} m"
        );
        // Exact 42 m boundary at (1374, 686) in column (21, 10) must not accept a dry node
        // at dist == 42 m when no strictly closer node was found (must preserve coarse to_land).
        let p_edge_coarse = w64.shore_info_coarse(1374.0, 686.0);
        let p_edge = w64.shore_info(1374.0, 686.0);
        let lat_edge = lat_21_10.to_dry_m(&w64, 1374.0, 686.0, p_edge_coarse.to_land);
        assert!(
            lat_edge.is_infinite() && (p_edge.to_land - p_edge_coarse.to_land).abs() < 1e-9,
            "exact 42 m boundary at (1374, 686) must miss (lattice={lat_edge}, standalone={:.6}, coarse={:.6})",
            p_edge.to_land,
            p_edge_coarse.to_land
        );

        // S7: cell_m: 0.5 is honored (not silently clamped to 1.0), and unsupported values fail parse.
        assert!(
            EcologyConfig::parse(
                r#"(strata: [(name: "bad", cell_m: 3.0, rules: [(species: "a")])])"#
            )
            .is_err()
        );
        assert!(
            EcologyConfig::parse(
                r#"(strata: [(name: "bad", cell_m: 0.0, rules: [(species: "a")])])"#
            )
            .is_err()
        );
        let one_m = EcologyConfig::parse(
            r#"(strata: [(name: "fine", cell_m: 1.0, density: 1.0, domain: Dry, rules: [(species: "a")])])"#,
        )
        .unwrap();
        let half_m = EcologyConfig::parse(
            r#"(strata: [(name: "fine", cell_m: 0.5, density: 1.0, domain: Dry, rules: [(species: "a")])])"#,
        )
        .unwrap();
        let c1 = scatter_column(&w, &one_m, 0, 0, |_, _| "any", |_, _, _| false).len();
        let c05 = scatter_column(&w, &half_m, 0, 0, |_, _| "any", |_, _, _| false).len();
        assert!(
            c05 > c1 * 2,
            "cell_m: 0.5 must emit ~4x the candidates of 1.0 (got {c05} vs {c1})"
        );
    }
}
