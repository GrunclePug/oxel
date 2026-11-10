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
    /// Side of the square world in metres, centred on the origin. A multiple of 256.
    pub size_m: f64,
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

/// Lake basins.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Lakes {
    /// Basins to try to place in valleys.
    pub count: u32,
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
}

impl Default for Detail {
    fn default() -> Self {
        Self {
            amplitude_m: 1.2,
            rock_amplitude_m: 4.0,
            scale_m: 48.0,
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

    /// Number of global grid cells along a side.
    pub fn cells(&self) -> usize {
        // validate() checks the ratio is a whole number in range.
        (self.size_m / self.cell_m) as usize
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
        if !(self.cell_m >= 1.0 && self.cell_m <= 256.0) {
            return bad("cell_m must be from 1 to 256");
        }
        let cells = self.size_m / self.cell_m;
        if cells.fract() != 0.0 || cells > 8192.0 {
            return bad("size_m / cell_m must be a whole number up to 8192");
        }
        let levels = self.erosion.iterations.len();
        if levels == 0 || levels > 6 {
            return bad("erosion.iterations needs 1 to 6 levels");
        }
        let coarse = cells / f64::from(1u32 << (levels - 1));
        if coarse.fract() != 0.0 || coarse < 16.0 {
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
        let l = &self.lakes;
        if !(l.radius_m.0 > 0.0 && l.radius_m.1 >= l.radius_m.0 && l.depth_m.1 >= l.depth_m.0) {
            return bad("lakes radius_m and depth_m must be increasing ranges above 0");
        }
        if l.max_area_m2.is_nan() || l.max_area_m2 < l.min_area_m2 {
            return bad("lakes max_area_m2 must be at least min_area_m2");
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
