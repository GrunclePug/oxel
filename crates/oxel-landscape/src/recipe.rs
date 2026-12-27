//! The terrain recipe: a small RON file that, with its seed, fixes a whole world.
//!
//! Positions are `(x, z)` in metres from the world centre (+X east, +Z south,
//! so -Z is north); angles are degrees. See `docs/terrain.md` for each field.

use serde::{Deserialize, Serialize};

use crate::TerrainError;

/// A whole world's recipe.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    /// A name for maps and logs.
    pub name: String,
    /// Seed for every random choice and noise field.
    pub seed: u64,
    /// East-west extent of the world in metres, centred on the origin. A multiple of 256.
    pub size_m: f64,
    /// Optional north-south extent in metres, centred on the origin. A multiple of 256;
    /// defaults to `size_m` (a square world).
    #[serde(default)]
    pub size_z_m: Option<f64>,
    /// Spacing of the global grid in metres.
    pub cell_m: f64,
    /// Spacing of chunk samples in metres; divides 64.
    #[serde(default = "one")]
    pub sample_m: f64,
    /// Height of the sea surface.
    #[serde(default)]
    pub sea_level_m: f64,
    /// Target height above the sea of the highest land outside the volcano;
    /// the last talus round may trim it by a little (about 1%).
    pub peak_m: f64,
    /// Land masses: their union, with a noisy coast, is the continent.
    pub land: Vec<Blob>,
    /// Sea areas subtracted from `land` to carve bays, straits and channels.
    #[serde(default)]
    pub sea: Vec<Blob>,
    /// Coastline and sea floor.
    #[serde(default)]
    pub coast: Coast,
    /// Mountain ranges: tectonic uplift along polylines.
    #[serde(default)]
    pub ranges: Vec<Range>,
    /// Background uplift of all land (rolling hills), relative to a range's 1.0.
    #[serde(default = "hills")]
    pub hills: f64,
    /// Areas with reduced uplift, for low flat ground (towns, farmland).
    #[serde(default)]
    pub plains: Vec<Plain>,
    /// Optional authored climate, biome and landform regions (deserts, mesas, oases, volcanic belts).
    #[serde(default)]
    pub regions: Vec<Region>,
    /// An optional volcano.
    #[serde(default)]
    pub volcano: Option<Volcano>,
    /// Lake basins dug into valleys before the lakes fill.
    #[serde(default)]
    pub lakes: Lakes,
    /// River thresholds and channel sizes.
    #[serde(default)]
    pub rivers: Rivers,
    /// Temperature, wind and rain.
    #[serde(default)]
    pub climate: Climate,
    /// Erosion schedule and constants.
    #[serde(default)]
    pub erosion: Erosion,
    /// Small-scale detail added when chunks are sampled.
    #[serde(default)]
    pub detail: Detail,
    /// Settlements: kinds, counts, preferences, and hand-pinned sites.
    #[serde(default)]
    pub settlements: Settlements,
    /// Road network settings: max grades, widths, bridge rules.
    #[serde(default)]
    pub roads: Roads,
}

/// A round region.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Blob {
    /// Centre `(x, z)` in metres.
    pub centre: (f64, f64),
    /// Radius in metres.
    pub radius_m: f64,
}

/// Coastline noise and the sea floor.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Coast {
    /// Coast wobble as a fraction of a land radius.
    pub noise: f64,
    /// Size of the largest bays and headlands in metres.
    pub scale_m: f64,
    /// Depth of the continental shelf below the sea surface.
    pub shelf_depth_m: f64,
    /// Distance from the coast over which the sea floor falls to the shelf depth.
    pub shelf_width_m: f64,
}

impl Default for Coast {
    fn default() -> Self {
        Self {
            noise: 0.3,
            scale_m: 4000.0,
            shelf_depth_m: 60.0,
            shelf_width_m: 1500.0,
        }
    }
}

/// A mountain range.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Range {
    /// The crest line, two or more `(x, z)` points in metres.
    pub points: Vec<(f64, f64)>,
    /// Half-width of the uplifted belt in metres.
    pub width_m: f64,
    /// Uplift relative to the strongest range (1.0).
    #[serde(default = "one")]
    pub uplift: f64,
}

/// A plain: uplift is scaled down inside it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plain {
    /// Centre `(x, z)` in metres.
    pub centre: (f64, f64),
    /// Radius in metres.
    pub radius_m: f64,
    /// How much uplift is removed at the centre, 0 to 1.
    #[serde(default = "flatten")]
    pub flatten: f64,
}

/// A volcano: a cone added after the main erosion, a crater and lava fields.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Volcano {
    /// Centre `(x, z)` in metres.
    pub centre: (f64, f64),
    /// Radius of the cone's foot in metres.
    pub radius_m: f64,
    /// Height of the cone above the ground beneath it.
    pub height_m: f64,
    /// Radius of the summit crater.
    pub crater_radius_m: f64,
    /// Depth of the crater below its rim.
    pub crater_depth_m: f64,
    /// True for a crater lake; false fills the crater with a lava lake.
    #[serde(default)]
    pub crater_lake: bool,
    /// Number of lava flows running downhill from the rim.
    #[serde(default)]
    pub lava_flows: u32,
    /// Length of each lava flow in metres.
    #[serde(default = "lava_length")]
    pub lava_length_m: f64,
    /// Half-width of a lava flow at its source; flows widen downhill.
    #[serde(default = "lava_width")]
    pub lava_width_m: f64,
}

/// Landform and surface character of an authored climate region.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum RegionStyle {
    /// Temperature and moisture offsets only.
    #[default]
    Normal,
    /// Arid sand desert with wind-sculpted dune ridges.
    Dunes,
    /// Arid badlands with stepped mesa plateaus and canyon walls.
    Mesas,
    /// Lush vegetated oasis or woodland; suppresses volcanic ash, dunes and mesas.
    Lush,
    /// Volcanic ash and basalt ground outside the main cone.
    Volcanic,
}

/// A soft-edged elliptical region that shifts climate, biomes and landforms.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Region {
    /// Centre `(x, z)` in metres.
    pub centre: (f64, f64),
    /// Semi-axes `(rx, rz)` in metres (east-west, north-south).
    pub radius_m: (f64, f64),
    /// Rotation of the ellipse in degrees (clockwise from +X toward +Z).
    #[serde(default)]
    pub angle_deg: f64,
    /// Temperature offset in °C at the centre.
    #[serde(default)]
    pub temp_c: f64,
    /// Moisture offset (-1 to +1) at the centre.
    #[serde(default)]
    pub moisture: f64,
    /// Landform and biome character.
    #[serde(default)]
    pub style: RegionStyle,
    /// Height scale in metres for `Dunes` (ridge amplitude) or `Mesas` (terrace step);
    /// 0 uses a default (18 m for dunes, 45 m for mesas).
    #[serde(default)]
    pub relief_m: f64,
}

/// A hand-placed lake or oasis basin dug before hydrology fills lakes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinnedLake {
    /// Centre `(x, z)` in metres.
    pub centre: (f64, f64),
    /// Basin radius in metres.
    pub radius_m: f64,
    /// Basin depth in metres.
    pub depth_m: f64,
}

/// Lake basins.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Lakes {
    /// Basins to try to place in valleys.
    pub count: u32,
    /// Hand-placed lake or oasis basins dug before random valley basins.
    pub pinned: Vec<PinnedLake>,
    /// Basin radius range in metres.
    pub radius_m: (f64, f64),
    /// Basin depth range in metres.
    pub depth_m: (f64, f64),
    /// Depressions shallower than this are filled with sediment instead of water.
    pub min_depth_m: f64,
    /// Depressions smaller than this are filled with sediment instead of water.
    pub min_area_m2: f64,
    /// Depressions larger than this are filled too: wide shallow basins
    /// become flat alluvial plains rather than sprawling lakes.
    pub max_area_m2: f64,
}

impl Default for Lakes {
    fn default() -> Self {
        Self {
            count: 0,
            pinned: Vec::new(),
            radius_m: (250.0, 600.0),
            depth_m: (15.0, 35.0),
            min_depth_m: 2.0,
            min_area_m2: 20_000.0,
            max_area_m2: 3e6,
        }
    }
}

/// River thresholds and channel sizes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Rivers {
    /// Rain-weighted catchment in km² above which a cell carries a river.
    pub min_catchment_km2: f64,
    /// Channel width in metres per square root of catchment km².
    pub width_m_per_sqrt_km2: f64,
    /// Narrowest channel.
    pub min_width_m: f64,
    /// Widest channel.
    pub max_width_m: f64,
    /// Channel depth as a fraction of width.
    pub depth_per_width: f64,
}

impl Default for Rivers {
    fn default() -> Self {
        Self {
            min_catchment_km2: 1.0,
            width_m_per_sqrt_km2: 3.0,
            min_width_m: 2.5,
            max_width_m: 48.0,
            depth_per_width: 0.08,
        }
    }
}

/// Temperature, wind and rain.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Climate {
    /// Compass direction the prevailing wind blows from (0 north, 90 east).
    pub wind_from_deg: f64,
    /// Mean temperature at sea level at the world's centre.
    pub sea_level_temp_c: f64,
    /// Cooling per km of height.
    pub lapse_c_per_km: f64,
    /// How much warmer the south edge is than the north edge.
    pub north_south_c: f64,
    /// Temperature below which snow lies.
    pub snow_temp_c: f64,
    /// Strength of the rain shadow behind high ground, 0 to 1.
    pub rain_shadow: f64,
}

impl Default for Climate {
    fn default() -> Self {
        Self {
            wind_from_deg: 250.0,
            sea_level_temp_c: 12.0,
            lapse_c_per_km: 6.5,
            north_south_c: 4.0,
            snow_temp_c: -1.0,
            rain_shadow: 0.6,
        }
    }
}

/// Erosion schedule and constants.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Erosion {
    /// Stream-power iterations per resolution level, coarsest first; each
    /// level halves the spacing, and the last runs at `cell_m`.
    pub iterations: Vec<u32>,
    /// Time step per iteration in years.
    pub time_step_yr: f64,
    /// Uplift of a 1.0 range in metres per year.
    pub uplift_m_per_yr: f64,
    /// Stream-power erodibility K (m^(1-2m) / yr, with m = 0.5, n = 1).
    pub erodibility: f64,
    /// Hillslope diffusivity in m² per year: rounds hills and sets valley spacing.
    pub diffusion_m2_per_yr: f64,
    /// Stream-power iterations after the volcano is added (depressions are kept).
    pub post_iterations: u32,
    /// Steepest stable slope of loose material.
    pub talus_deg: f64,
    /// Thermal (talus) relaxation passes.
    pub thermal_passes: u32,
}

impl Default for Erosion {
    fn default() -> Self {
        Self {
            iterations: vec![120, 40, 12],
            time_step_yr: 20_000.0,
            uplift_m_per_yr: 5e-4,
            erodibility: 5e-6,
            diffusion_m2_per_yr: 0.02,
            post_iterations: 4,
            talus_deg: 36.0,
            thermal_passes: 40,
        }
    }
}

/// Small-scale detail added to chunk samples.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Detail {
    /// Amplitude of the soft detail on all land.
    pub amplitude_m: f64,
    /// Extra amplitude of ridged detail on steep rock.
    pub rock_amplitude_m: f64,
    /// Size of the largest detail features.
    pub scale_m: f64,
    /// Short-wavelength micro-relief amplitude (3-12 m hummocks, eroded lips, ripples); 0 disables.
    pub micro_amplitude_m: f64,
    /// Enable extended moisture/shore/biome surface weights (moss, mud, gravel, redrock).
    pub rich_surfaces: bool,
}

impl Default for Detail {
    fn default() -> Self {
        Self {
            amplitude_m: 1.2,
            rock_amplitude_m: 4.0,
            scale_m: 48.0,
            micro_amplitude_m: 0.0,
            rich_surfaces: false,
        }
    }
}

/// Water preference for settlement placement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum WaterPreference {
    /// No water requirement.
    #[default]
    None,
    /// Prefers being on or near the ocean coast.
    Coast,
    /// Prefers being on or near a river.
    River,
    /// Prefers being on or near either coast or river.
    Any,
}

/// A kind of settlement to place.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettlementKindDef {
    /// Identifier / name of this kind (e.g. "city", "town", "village", "farm", "camp").
    pub name: String,
    /// Number of sites of this kind to place procedurally.
    #[serde(default)]
    pub count: u32,
    /// Radius of the settlement footprint in metres.
    pub radius_m: f64,
    /// Maximum platform slope within the footprint.
    #[serde(default = "default_platform_max_slope")]
    pub max_slope: f64,
    /// Blend margin around footprint in metres.
    #[serde(default = "default_blend_m")]
    pub blend_m: f64,
    /// Minimum spacing from other settlements in metres.
    #[serde(default)]
    pub min_spacing_m: f64,
    /// Elevation range `(min_height_m, max_height_m)`.
    #[serde(default = "default_height_range")]
    pub height_range_m: (f64, f64),
    /// Water preference.
    #[serde(default)]
    pub water: WaterPreference,
    /// Road tier (1 for main road connections, 2+ for paths).
    #[serde(default = "one_u32")]
    pub tier: u32,
}

/// A hand-pinned settlement site.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinnedSite {
    /// Settlement name.
    pub name: String,
    /// Settlement kind matching a [`SettlementKindDef`].
    pub kind: String,
    /// Centre `(x, z)` in world metres.
    pub centre: (f64, f64),
    /// Radius in metres of a level bench cut and filled into the ground
    /// around the pin before sites are placed and roads routed, so a site
    /// can stand on a hillside; 0 (the default) leaves the ground as it is.
    /// The bench's edge eases back to the ground over a third of the radius.
    #[serde(default)]
    pub terrace_m: f64,
}

/// Settlements configuration in the recipe.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub struct Settlements {
    /// Settlement kinds to place.
    pub kinds: Vec<SettlementKindDef>,
    /// Hand-pinned sites.
    pub pinned: Vec<PinnedSite>,
    /// Minimum spacing between any two sites in metres.
    pub min_spacing_m: f64,
    /// Generate organic internal street networks (central square, secondary lanes, dirt paths)
    /// inside each settlement platform.
    pub streets: bool,
}

/// Road network parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Roads {
    /// Maximum road grade (rise over run, e.g. 0.15 for 15%).
    #[serde(default = "default_road_max_grade")]
    pub max_grade: f64,
    /// Width of main roads in metres.
    #[serde(default = "default_main_width_m")]
    pub main_width_m: f64,
    /// Width of paths in metres.
    #[serde(default = "default_path_width_m")]
    pub path_width_m: f64,
    /// Width of the banked shoulder / verge in metres.
    #[serde(default = "default_verge_m")]
    pub verge_m: f64,
    /// Maximum length of a bridge crossing in metres.
    #[serde(default = "default_max_bridge_length_m")]
    pub max_bridge_length_m: f64,
    /// Deepest cut or fill of a road bed below or above the natural ground,
    /// in metres, outside bridges and site platforms.
    #[serde(default = "default_max_cut_m")]
    pub max_cut_m: f64,
    /// Number of extra loop edges to add to the spanning tree.
    #[serde(default = "default_extra_loop_edges")]
    pub extra_loop_edges: u32,
    /// Route a road network within each passable landmass component rather than
    /// rejecting sites on separate islands as unreachable.
    #[serde(default)]
    pub per_landmass: bool,
}

impl Default for Roads {
    fn default() -> Self {
        Self {
            max_grade: default_road_max_grade(),
            main_width_m: default_main_width_m(),
            path_width_m: default_path_width_m(),
            verge_m: default_verge_m(),
            max_bridge_length_m: default_max_bridge_length_m(),
            max_cut_m: default_max_cut_m(),
            extra_loop_edges: default_extra_loop_edges(),
            per_landmass: false,
        }
    }
}

fn one() -> f64 {
    1.0
}
fn hills() -> f64 {
    0.12
}
fn flatten() -> f64 {
    0.85
}
fn lava_length() -> f64 {
    3000.0
}
fn lava_width() -> f64 {
    40.0
}
fn default_platform_max_slope() -> f64 {
    0.06
}
fn default_blend_m() -> f64 {
    30.0
}
fn default_height_range() -> (f64, f64) {
    (2.0, 1000.0)
}
fn one_u32() -> u32 {
    1
}
fn default_road_max_grade() -> f64 {
    0.15
}
fn default_main_width_m() -> f64 {
    6.0
}
fn default_path_width_m() -> f64 {
    3.5
}
fn default_verge_m() -> f64 {
    2.5
}
fn default_max_bridge_length_m() -> f64 {
    160.0
}
fn default_max_cut_m() -> f64 {
    3.0
}
fn default_extra_loop_edges() -> u32 {
    2
}

impl Recipe {
    /// Parses and validates a recipe from RON text.
    ///
    /// # Errors
    ///
    /// [`TerrainError::Parse`] for malformed RON, [`TerrainError::Invalid`]
    /// for values out of range.
    pub fn parse(text: &str) -> Result<Self, TerrainError> {
        let recipe: Self = ron::from_str(text)?;
        recipe.validate()?;
        Ok(recipe)
    }

    /// East-west extent of the world in metres.
    pub fn size_x(&self) -> f64 {
        self.size_m
    }

    /// North-south extent of the world in metres.
    pub fn size_z(&self) -> f64 {
        self.size_z_m.unwrap_or(self.size_m)
    }

    /// Number of global grid cells along the east-west (X) axis.
    pub fn cells_x(&self) -> usize {
        // validate() checks the ratio is a whole number in range.
        (self.size_x() / self.cell_m) as usize
    }

    /// Number of global grid cells along the north-south (Z) axis.
    pub fn cells_z(&self) -> usize {
        // validate() checks the ratio is a whole number in range.
        (self.size_z() / self.cell_m) as usize
    }

    /// Checks every value is in range.
    ///
    /// # Errors
    ///
    /// [`TerrainError::Invalid`] naming the first bad value.
    pub fn validate(&self) -> Result<(), TerrainError> {
        let bad = |what: &str| Err(TerrainError::Invalid(what.to_string()));
        if !(self.size_m >= 256.0 && self.size_m <= 262_144.0 && self.size_m % 256.0 == 0.0) {
            return bad("size_m must be a multiple of 256 from 256 to 262144");
        }
        let size_z = self.size_z();
        if !((256.0..=262_144.0).contains(&size_z) && size_z % 256.0 == 0.0) {
            return bad("size_z_m must be a multiple of 256 from 256 to 262144");
        }
        if !(self.cell_m >= 1.0 && self.cell_m <= 256.0) {
            return bad("cell_m must be from 1 to 256");
        }
        let cells_x = self.size_x() / self.cell_m;
        let cells_z = size_z / self.cell_m;
        if cells_x.fract() != 0.0 || cells_x > 8192.0 || cells_z.fract() != 0.0 || cells_z > 8192.0
        {
            return bad("size_m / cell_m and size_z_m / cell_m must be whole numbers up to 8192");
        }
        let levels = self.erosion.iterations.len();
        if levels == 0 || levels > 6 {
            return bad("erosion.iterations needs 1 to 6 levels");
        }
        let div = f64::from(1u32 << (levels - 1));
        let coarse_x = cells_x / div;
        let coarse_z = cells_z / div;
        if coarse_x.fract() != 0.0 || coarse_x < 16.0 || coarse_z.fract() != 0.0 || coarse_z < 16.0
        {
            return bad("the coarsest erosion level needs a whole number of at least 16 cells");
        }
        // Powers of two keep every sample position exact, so shared edges match bit for bit.
        if ![0.25, 0.5, 1.0, 2.0, 4.0, 8.0].contains(&self.sample_m) {
            return bad("sample_m must be 0.25, 0.5, 1, 2, 4 or 8");
        }
        if !(self.peak_m > 0.0 && self.peak_m.is_finite()) {
            return bad("peak_m must be above 0");
        }
        if self.land.is_empty() || self.land.iter().any(|b| !positive(b.radius_m)) {
            return bad("land needs at least one blob with a radius above 0");
        }
        if self.sea.iter().any(|b| !positive(b.radius_m)) {
            return bad("each sea blob needs a radius above 0");
        }
        if self
            .ranges
            .iter()
            .any(|r| r.points.len() < 2 || !positive(r.width_m))
        {
            return bad("each range needs two or more points and a width above 0");
        }
        if self.plains.iter().any(|p| !positive(p.radius_m)) {
            return bad("each plain needs a radius above 0");
        }
        for reg in &self.regions {
            if !positive(reg.radius_m.0)
                || !positive(reg.radius_m.1)
                || !reg.angle_deg.is_finite()
                || !reg.temp_c.is_finite()
                || !reg.moisture.is_finite()
                || !reg.relief_m.is_finite()
                || reg.relief_m < 0.0
            {
                return bad("each region needs positive radii and finite climate/relief values");
            }
        }
        if let Some(v) = &self.volcano
            && !(v.radius_m > v.crater_radius_m && v.crater_radius_m > 0.0 && v.height_m > 0.0)
        {
            return bad("volcano needs radius_m > crater_radius_m > 0 and height_m > 0");
        }
        if let Some(v) = &self.volcano
            && !(positive(v.lava_length_m)
                && positive(v.lava_width_m)
                && v.crater_depth_m.is_finite()
                && v.crater_depth_m >= 0.0)
        {
            return bad(
                "volcano needs lava_length_m > 0, lava_width_m > 0 and crater_depth_m >= 0",
            );
        }
        let half_x = self.size_x() / 2.0;
        let half_z = size_z / 2.0;
        let l = &self.lakes;
        if !(l.radius_m.0 > 0.0 && l.radius_m.1 >= l.radius_m.0 && l.depth_m.1 >= l.depth_m.0) {
            return bad("lakes radius_m and depth_m must be increasing ranges above 0");
        }
        if l.max_area_m2.is_nan() || l.max_area_m2 < l.min_area_m2 {
            return bad("lakes max_area_m2 must be at least min_area_m2");
        }
        for pl in &l.pinned {
            if !positive(pl.radius_m) || !positive(pl.depth_m) {
                return bad("each pinned lake needs positive radius_m and depth_m");
            }
            if pl.centre.0.abs() > half_x || pl.centre.1.abs() > half_z {
                return bad("pinned lake centre must be within the world bounds");
            }
        }
        let r = &self.rivers;
        if !(r.min_catchment_km2 > 0.0 && r.max_width_m >= r.min_width_m && r.min_width_m > 0.0) {
            return bad("rivers need min_catchment_km2 > 0 and 0 < min_width_m <= max_width_m");
        }
        let e = &self.erosion;
        if !(e.time_step_yr > 0.0 && e.erodibility > 0.0 && e.talus_deg > 0.0 && e.talus_deg < 89.0)
        {
            return bad("erosion needs time_step_yr > 0, erodibility > 0 and talus_deg in 0..89");
        }
        if !self.detail.micro_amplitude_m.is_finite() || self.detail.micro_amplitude_m < 0.0 {
            return bad("detail micro_amplitude_m must be finite and >= 0");
        }
        for k in &self.settlements.kinds {
            if !positive(k.radius_m) {
                return bad("each settlement kind needs radius_m > 0");
            }
            if k.blend_m < 0.0 || !k.blend_m.is_finite() {
                return bad("each settlement kind needs blend_m >= 0");
            }
            if k.max_slope <= 0.0 || k.max_slope >= 1.0 || !k.max_slope.is_finite() {
                return bad("each settlement kind needs max_slope in 0..1");
            }
            if k.height_range_m.0 > k.height_range_m.1 {
                return bad("settlement kind height_range_m must be increasing");
            }
        }
        for p in &self.settlements.pinned {
            if !self.settlements.kinds.iter().any(|k| k.name == p.kind) {
                return bad("each pinned site must match a defined settlement kind");
            }
            if p.centre.0.abs() > half_x || p.centre.1.abs() > half_z {
                return bad("pinned site centre must be within the world bounds");
            }
            if !(p.terrace_m >= 0.0 && p.terrace_m <= 2000.0) {
                return bad("pinned site terrace_m must be from 0 to 2000");
            }
        }
        let rd = &self.roads;
        if rd.max_grade <= 0.0 || rd.max_grade > 0.50 || !rd.max_grade.is_finite() {
            return bad("roads max_grade must be in 0..0.5");
        }
        if !positive(rd.main_width_m) || !positive(rd.path_width_m) {
            return bad("roads main_width_m and path_width_m must be > 0");
        }
        if rd.verge_m < 0.0 || !rd.verge_m.is_finite() {
            return bad("roads verge_m must be >= 0");
        }
        if !positive(rd.max_bridge_length_m) {
            return bad("roads max_bridge_length_m must be > 0");
        }
        if !positive(rd.max_cut_m) {
            return bad("roads max_cut_m must be > 0");
        }
        Ok(())
    }

    /// The canonical text of this recipe, used to key the cache.
    pub fn canonical(&self) -> String {
        ron::to_string(self).expect("a recipe of plain numbers and strings always serializes")
    }
}

/// True for a finite number above zero (false for NaN).
fn positive(v: f64) -> bool {
    v > 0.0 && v.is_finite()
}
