//! Seeded open-world terrain for Oxel.
//!
//! A [`Recipe`] (RON text) and its seed fix a whole landscape: a continent
//! and sea, mountain ranges raised by tectonic uplift and carved by
//! stream-power and talus erosion, lakes with one outlet each, rivers that
//! run downhill to a lake, the sea or the map edge, a volcano, climate and
//! biomes. [`World::generate`] builds the global grid; [`World::chunk`]
//! samples one 64 m chunk at fine spacing with heights, normals, surface
//! masks and water. [`TerrainSource`] streams those chunks into a game
//! (SPEC 5.5), with the water bodies over them. Everything is deterministic: no hash-ordered
//! collections, transcendentals only through `libm`, and threaded loops
//! whose results don't depend on the thread count.

mod cache;
pub mod chunk;
mod erosion;
mod flow;
mod generate;
mod noise;
mod par;
pub mod recipe;
mod shape;
pub mod stream;

use std::path::PathBuf;

pub use chunk::{Chunk, SURFACES, Surface, WaterKind};
pub use par::default_threads;
pub use recipe::Recipe;
pub use stream::{COLLISION_RADIUS, TerrainChunk, TerrainSource, required_around};

/// Bumped whenever generation changes, so old caches are rebuilt.
pub const GENERATOR_VERSION: u32 = 1;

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
/// Cell `i = row * n + col` covers the square centred on
/// `(-half + (col + 0.5) * cell, -half + (row + 0.5) * cell)`; rows run
/// north to south (+Z). The fields are plain data for maps and tools;
/// chunk sampling uses data derived from them when the world was built.
#[derive(Clone, Debug)]
pub struct World {
    /// The recipe this world came from.
    pub recipe: Recipe,
    /// Cells per side.
    pub n: usize,
    /// Cell size in metres.
    pub cell: f64,
    /// Half the world's side in metres.
    pub half: f64,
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
    derived: chunk::Derived,
}

impl World {
    /// Generates the world for `recipe` on up to `threads` threads. The
    /// result doesn't depend on `threads`.
    pub fn generate(recipe: &Recipe, threads: usize) -> Self {
        let mut w = generate::generate(recipe, threads);
        w.derive(threads);
        w
    }

    /// Loads the world from `dir`'s cache if one for this recipe and
    /// generator version exists, else generates it and writes the cache.
    /// Returns the world and whether it came from the cache.
    ///
    /// # Errors
    ///
    /// [`TerrainError::Io`] if the cache can't be written.
    pub fn load_or_generate(
        recipe: &Recipe,
        dir: &std::path::Path,
        threads: usize,
    ) -> Result<(Self, bool), TerrainError> {
        let path = dir.join(format!("{}-{:016x}.bin", recipe.name, cache::key(recipe)));
        if let Ok(w) = cache::load(&path, recipe, threads) {
            return Ok((w, true));
        }
        let w = Self::generate(recipe, threads);
        std::fs::create_dir_all(dir).map_err(|source| TerrainError::Io {
            path: dir.to_path_buf(),
            source,
        })?;
        cache::save(&w, &path)?;
        Ok((w, false))
    }

    /// Index of the cell containing `(x, z)`, if inside the world.
    pub fn cell_at(&self, x: f64, z: f64) -> Option<usize> {
        let c = ((x + self.half) / self.cell).floor();
        let r = ((z + self.half) / self.cell).floor();
        let n = flow::fu(self.n);
        (c >= 0.0 && r >= 0.0 && c < n && r < n).then(|| r as usize * self.n + c as usize)
    }

    /// Centre `(x, z)` of cell `i`.
    pub fn cell_centre(&self, i: usize) -> (f64, f64) {
        flow::Grid {
            n: self.n,
            cell: self.cell,
            half: self.half,
        }
        .centre(i)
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
