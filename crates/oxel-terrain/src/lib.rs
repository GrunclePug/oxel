#![deprecated(note = "Use oxel_chunks for residency and oxel_landscape for generation")]
//! Seeded open-world terrain for Oxel.
//!
//! A [`Recipe`] (RON text) and its seed fix a whole landscape: a continent
//! and sea, mountain ranges raised by tectonic uplift and carved by
//! stream-power and talus erosion, lakes with one outlet each, rivers that
//! run downhill to a lake, the sea or the map edge, a volcano, climate and
//! biomes. Settlement sites are scored and flattened into gently graded
//! building pads, and roads and paths are routed and smoothed into splines
//! with banked shoulders and bridges. [`World::generate`] builds the global
//! grid; [`World::chunk`] samples one 64 m chunk at fine spacing with heights,
//! normals, surface masks, road masks and water. [`TerrainSource`] streams
//! those chunks into a game, with the water bodies over them.
//! Everything is deterministic: no hash-ordered collections, transcendentals
//! only through `libm`, and threaded loops whose results don't depend on the
//! thread count.

mod cache;
pub mod chunk;
pub mod ecology;
mod erosion;
mod flow;
pub mod foliage;
mod generate;
mod noise;
mod par;
pub mod recipe;
pub mod road;
pub mod scatter;
pub mod settlement;
mod shape;
pub mod stream;

use std::path::PathBuf;

pub use chunk::{Chunk, SURFACES, ShoreInfo, Surface, WaterKind};
pub use ecology::{
    Band, BiomeTag, EcoPlacement, EcologyConfig, SpeciesRule, Stratum, WaterDomain, WaterFilter,
    scatter_column,
};
pub use par::default_threads;
pub use recipe::{
    PinnedLake, PinnedSite, Recipe, Region, RegionStyle, Roads, SettlementKindDef, Settlements,
    WaterPreference,
};
pub use road::{Bridge, Road, RoadKind, RoadPiece, Switchback, switchbacks};
pub use settlement::Site;
pub use stream::{COLLISION_RADIUS, TerrainChunk, TerrainSource, required_around};

/// Bumped whenever generation changes, so old caches are rebuilt.
pub const GENERATOR_VERSION: u32 = 5;

/// Errors from parsing recipes and reading or writing the cache.
#[derive(Debug, thiserror::Error)]
pub enum TerrainError {
    /// The recipe isn't valid RON for [`Recipe`].
    #[error("parse recipe: {0}")]
    Parse(#[from] ron::error::SpannedError),
    /// A recipe value is out of range.
    #[error("invalid recipe: {0}")]
    Invalid(String),
    /// Reading or writing a cache file failed.
    #[error("terrain cache {path}: {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// The cause.
        source: std::io::Error,
    },
    /// A cache file is truncated or from another recipe or version.
    #[error("terrain cache {0}: not a cache of this recipe")]
    BadCache(PathBuf),
    /// A pinned settlement site no road can reach.
    #[error("no road can reach settlement site {0}")]
    Unreachable(String),
    /// A pinned settlement site that can't stand where it is pinned: its
    /// footprint or blend covers water, or no blend keeps its edge walkable.
    #[error("pinned settlement site {name}: {problem}")]
    BadPin {
        /// The site's name.
        name: String,
        /// What is wrong with the spot.
        problem: String,
    },
}

/// What a global grid cell is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellKind {
    /// Dry land (rivers included).
    Land = 0,
    /// The sea.
    Ocean = 1,
    /// A lake.
    Lake = 2,
}

/// Biome of a global grid cell, from temperature, moisture and slope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Biome {
    /// The sea.
    Ocean = 0,
    /// A lake.
    Lake = 1,
    /// Low land by the sea.
    Beach = 2,
    /// Grassland and meadow.
    Grassland = 3,
    /// Dry grass and scrub.
    Steppe = 4,
    /// Forest.
    Forest = 5,
    /// Marsh on wet flats.
    Wetland = 6,
    /// Rock, scree and tundra above the tree line or on cliffs.
    Alpine = 7,
    /// Permanent snow.
    Snow = 8,
    /// Lava fields.
    Volcanic = 9,
    /// Arid sand desert and dunes.
    Desert = 10,
    /// Arid canyon badlands and stepped mesas.
    Badlands = 11,
}

/// A lake: every cell of it drains to `outlet`, whose height is `level`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lake {
    /// Height of the lake surface.
    pub level: f32,
    /// Index of the cell the lake spills through (not part of the lake).
    pub outlet: u32,
    /// Number of cells under water.
    pub cells: u32,
}

/// The global grid of a generated world.
///
/// Cell `i = row * nx + col` covers the square centred on
/// `(-half_x + (col + 0.5) * cell, -half_z + (row + 0.5) * cell)`; rows run
/// north to south (+Z). The fields are plain data for maps and tools;
/// chunk sampling uses data derived from them when the world was built.
#[derive(Clone, Debug)]
pub struct World {
    /// The recipe this world came from.
    pub recipe: Recipe,
    /// Grid columns (east-west, +X).
    pub nx: usize,
    /// Grid rows (north-south, +Z).
    pub nz: usize,
    /// Cell size in metres.
    pub cell: f64,
    /// Half the world's east-west extent in metres.
    pub half_x: f64,
    /// Half the world's north-south extent in metres.
    pub half_z: f64,
    /// Ground height (lake bed under lakes, sea floor under the sea).
    pub height: Vec<f32>,
    /// Land, sea or lake.
    pub kind: Vec<CellKind>,
    /// Lake index + 1 for lake cells, else 0.
    pub lake: Vec<u32>,
    /// The lakes.
    pub lakes: Vec<Lake>,
    /// The cell each cell drains into; sinks (sea, map edge) drain into themselves.
    pub receiver: Vec<u32>,
    /// Rain-weighted catchment in km² (the river's flow).
    pub flow_km2: Vec<f32>,
    /// River channel width in metres, 0 where there is no river.
    pub river_width: Vec<f32>,
    /// River channel depth in metres.
    pub river_depth: Vec<f32>,
    /// Mean temperature in °C.
    pub temperature: Vec<f32>,
    /// Moisture, 0 (dry) to 1 (wet).
    pub moisture: Vec<f32>,
    /// Biome.
    pub biome: Vec<Biome>,
    /// Lava cover, 0 to 1.
    pub lava: Vec<f32>,
    /// Placed settlement sites.
    pub sites: Vec<Site>,
    /// Routed roads and paths.
    pub roads: Vec<Road>,
    /// Bridges over water and gorges.
    pub bridges: Vec<Bridge>,
    derived: chunk::Derived,
}

impl World {
    /// Generates the world for `recipe` on up to `threads` threads. The
    /// result doesn't depend on `threads`.
    ///
    /// A pinned site no road can reach (one on another island) is kept
    /// without a road; [`World::try_generate`] reports it instead.
    pub fn generate(recipe: &Recipe, threads: usize) -> Self {
        Self::build(recipe, threads).0
    }

    /// Generates the world like [`World::generate`], failing if a road
    /// can't reach every settlement site.
    ///
    /// # Errors
    ///
    /// [`TerrainError::BadPin`] for a pinned site whose footprint or blend
    /// covers sea, lake or river, or whose edge can't be blended walkably,
    /// and [`TerrainError::Unreachable`] naming a pinned site cut off from
    /// the road network by water or cliffs.
    pub fn try_generate(recipe: &Recipe, threads: usize) -> Result<Self, TerrainError> {
        let (w, bad_pins, unreached) = Self::build(recipe, threads);
        if let Some((name, problem)) = bad_pins.into_iter().next() {
            return Err(TerrainError::BadPin { name, problem });
        }
        match unreached.into_iter().next() {
            Some(name) => Err(TerrainError::Unreachable(name)),
            None => Ok(w),
        }
    }

    /// The world, the pins that can't stand where pinned (name, problem),
    /// and the names of the sites no road reaches.
    fn build(recipe: &Recipe, threads: usize) -> (Self, Vec<(String, String)>, Vec<String>) {
        let (mut w, bad_pins) = generate::generate(recipe, threads);
        w.derive(threads);
        // Roads follow the sampled ground and bridge the derived river curves.
        let (mut roads, bridges, unreached) = road::route(&w, threads);
        if recipe.settlements.streets {
            roads.extend(road::settlement_streets(&w, &roads));
        }
        w.roads = roads;
        w.bridges = bridges;
        w.derive_roads();
        (w, bad_pins, unreached)
    }

    /// Loads the world from `dir`'s cache if one for this recipe and
    /// generator version exists, else generates it and writes the cache.
    /// Returns the world and whether it came from the cache.
    ///
    /// # Errors
    ///
    /// [`TerrainError::Io`] if the cache can't be written, and
    /// [`TerrainError::Unreachable`] as for [`World::try_generate`].
    pub fn load_or_generate(
        recipe: &Recipe,
        dir: &std::path::Path,
        threads: usize,
    ) -> Result<(Self, bool), TerrainError> {
        let path = dir.join(format!("{}-{:016x}.bin", recipe.name, cache::key(recipe)));
        if let Ok(w) = cache::load(&path, recipe, threads) {
            return Ok((w, true));
        }
        let w = Self::try_generate(recipe, threads)?;
        std::fs::create_dir_all(dir).map_err(|source| TerrainError::Io {
            path: dir.to_path_buf(),
            source,
        })?;
        cache::save(&w, &path)?;
        Ok((w, false))
    }

    /// Index of the cell containing `(x, z)`, if inside the world.
    pub fn cell_at(&self, x: f64, z: f64) -> Option<usize> {
        let c = ((x + self.half_x) / self.cell).floor();
        let r = ((z + self.half_z) / self.cell).floor();
        let nx = flow::fu(self.nx);
        let nz = flow::fu(self.nz);
        (c >= 0.0 && r >= 0.0 && c < nx && r < nz).then(|| r as usize * self.nx + c as usize)
    }

    /// Centre `(x, z)` of cell `i`.
    pub fn cell_centre(&self, i: usize) -> (f64, f64) {
        flow::Grid {
            nx: self.nx,
            nz: self.nz,
            cell: self.cell,
            half_x: self.half_x,
            half_z: self.half_z,
        }
        .centre(i)
    }

    /// Settlement sites touching or near the bounding box `[x0, z0]..[x1, z1]`.
    pub fn sites_in(&self, x0: f64, z0: f64, x1: f64, z1: f64) -> Vec<Site> {
        self.sites
            .iter()
            .filter(|s| {
                let r = s.radius_m + s.blend_m;
                s.centre.0 + r >= x0
                    && s.centre.0 - r <= x1
                    && s.centre.1 + r >= z0
                    && s.centre.1 - r <= z1
            })
            .cloned()
            .collect()
    }

    /// Bridges touching the bounding box `[x0, z0]..[x1, z1]`.
    pub fn bridges_in(&self, x0: f64, z0: f64, x1: f64, z1: f64) -> Vec<Bridge> {
        self.bridges
            .iter()
            .filter(|b| {
                let min_x = b.from.0.min(b.to.0);
                let max_x = b.from.0.max(b.to.0);
                let min_z = b.from.1.min(b.to.1);
                let max_z = b.from.1.max(b.to.1);
                min_x <= x1 && max_x >= x0 && min_z <= z1 && max_z >= z0
            })
            .copied()
            .collect()
    }

    /// FNV-1a hash of the global grid, for determinism checks.
    pub fn hash(&self) -> u64 {
        let mut bytes = Vec::new();
        cache::encode(self, &mut bytes);
        let mut h = chunk::Fnv::new();
        h.bytes(&bytes);
        h.0
    }
}

#[cfg(test)]
mod tests;
