//! Navigation meshes for Oxel.
//!
//! [`build_tile`] turns the walkable geometry of one 64 m tile (triangle
//! soup with [`Area`] marks, gathered by [`Geometry::tile_input`]) into a
//! [`Tile`] for a character of a given radius, height, step and slope,
//! following the Recast method: the triangles are voxelized into a
//! heightfield of spans, spans the character can't stand on are filtered
//! out, the walkable area is eroded by the radius, split into monotone
//! regions, the regions' outlines are traced and simplified into contours,
//! the contours become convex polygons, and a detail mesh per polygon
//! records the surface height.
//!
//! A [`NavMesh`] holds tiles keyed by chunk coordinates, connects their
//! shared edges and any [`OffMeshLink`]s (ladders, jumps), and answers
//! queries: nearest point, A* over polygons, string-pulled paths,
//! raycasts along the mesh and seeded random points.
//!
//! Everything is deterministic: no hash-ordered collections, sorted
//! traversal, ties broken by polygon reference, and transcendental math
//! only through `libm`. The same input gives the same tile bytes on every
//! machine ([`Tile::hash`]).
//!
//! Much of this crate is ported from Recast and Detour under the Zlib
//! license. Before replacing or moving that code, read `NOTICE`: it lists
//! the ported parts and what to update.

mod compact;
mod contour;
mod detail;
#[cfg(feature = "doors")]
mod door;
mod geom;
mod heightfield;
mod mesh;
mod polymesh;
mod query;
mod tile;

#[cfg(feature = "doors")]
pub use door::DOOR_LINK_REACH;
pub use geom::{Geometry, PreparedGeometry, TileInput};
pub use mesh::{NavMesh, OffMeshLink, PolyRef};
pub use query::{Corridor, Filter, Path, RayHit, Waypoint, WaypointKind};
pub use tile::{Edge, Poly, PolyDetail, Side, Tile};

use oxel_core::glam::DVec3;

/// Most vertices in one navmesh polygon.
pub const MAX_POLY_VERTS: usize = 6;

/// Errors from building tiles.
#[derive(Debug, thiserror::Error)]
pub enum NavError {
    /// A [`Config`] value is out of range.
    #[error("invalid navmesh config: {0}")]
    Config(String),
    /// The tile's geometry produced more regions, vertices or polygons
    /// than a tile can index.
    #[error("tile {0:?} is too detailed: {1}")]
    TooDetailed(TileCoord, String),
}

/// Surface class of a triangle and of the polygons built on it.
///
/// [`Area::NONE`] is solid but never walkable. When two surfaces meet
/// within one step of each other in the same cell, the larger value wins,
/// so water and game classes override plain ground. Game classes run from
/// [`Area::GAME`] to [`Area::MAX`]; [`Filter`] gives each a cost.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Area(pub u8);

impl Area {
    /// Solid, never walkable.
    pub const NONE: Self = Self(0);
    /// Ordinary walkable ground.
    pub const WALK: Self = Self(1);
    /// A water surface: walkers avoid it, swimmers may cross it.
    pub const WATER: Self = Self(2);
    /// First game-defined cost class.
    pub const GAME: Self = Self(3);
    /// Largest area value.
    pub const MAX: Self = Self(63);
}

/// Integer coordinates of a tile; tile `(x, z)` spans world `x` from
/// `x * tile_size` to `(x + 1) * tile_size`, likewise `z`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TileCoord {
    /// Tile index along x.
    pub x: i32,
    /// Tile index along z.
    pub z: i32,
}

impl TileCoord {
    /// The tile `(x, z)`.
    pub const fn new(x: i32, z: i32) -> Self {
        Self { x, z }
    }

    /// The tile containing world point `(x, z)`.
    pub fn containing(x: f64, z: f64, tile_size: f64) -> Self {
        Self {
            x: libm_floor_i32(x / tile_size),
            z: libm_floor_i32(z / tile_size),
        }
    }

    /// World position of the tile's corner with the smallest x and z (y = 0).
    pub fn origin(self, tile_size: f64) -> DVec3 {
        DVec3::new(
            f64::from(self.x) * tile_size,
            0.0,
            f64::from(self.z) * tile_size,
        )
    }

    /// The neighbouring tile across `side`.
    pub fn neighbour(self, side: Side) -> Self {
        let (dx, dz) = side.offset();
        Self {
            x: self.x + dx,
            z: self.z + dz,
        }
    }
}

fn libm_floor_i32(v: f64) -> i32 {
    // Saturating cast; tile indices stay far inside i32.
    oxel_core::libm::floor(v) as i32
}

/// Character and voxel parameters for building tiles. `docs/nav.md`
/// explains each one.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// Tile side in metres; a whole number of cells. Default 64 (one chunk).
    pub tile_size: f64,
    /// Voxel width and depth in metres. Default 0.2.
    pub cell_size: f32,
    /// Voxel height in metres. Default 0.1.
    pub cell_height: f32,
    /// Lowest world height the heightfield covers. Default -1000.
    pub min_height: f32,
    /// Highest world height the heightfield covers. Default 5000.
    pub max_height: f32,
    /// Character radius in metres; the mesh keeps this far from walls and ledges. Default 0.4.
    pub radius: f32,
    /// Character height in metres; the clearance a span needs above it. Default 1.8.
    pub height: f32,
    /// Highest step the character climbs, in metres. Default 0.4.
    pub climb: f32,
    /// Steepest walkable slope in degrees. Default 45.
    pub max_slope_deg: f32,
    /// Islands of fewer cells than this are dropped (furniture tops),
    /// unless they reach the tile's border. Default 16.
    pub min_region_cells: u32,
    /// Largest distance, in cells, a simplified outline strays from the voxel outline. Default 0.6.
    pub edge_max_error: f32,
    /// Wall edges longer than this many metres are split. Default 12.
    pub edge_max_len: f32,
    /// Spacing of detail height samples in metres; 0 disables interior samples. Default 1.5.
    pub detail_sample_dist: f32,
    /// Largest height error of the detail mesh in metres. Default 0.1.
    pub detail_max_error: f32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            tile_size: 64.0,
            cell_size: 0.2,
            cell_height: 0.1,
            min_height: -1000.0,
            max_height: 5000.0,
            radius: 0.4,
            height: 1.8,
            climb: 0.4,
            max_slope_deg: 45.0,
            min_region_cells: 16,
            edge_max_error: 0.6,
            edge_max_len: 12.0,
            detail_sample_dist: 1.5,
            detail_max_error: 0.1,
        }
    }
}

impl Config {
    /// Per-kind creature bake settings, including controller skin and full rest height.
    /// Bake and retain a separate mesh for each kind; human meshes remain unchanged.
    pub fn for_creature(&self, radius: f64, height: f64) -> Self {
        Self {
            radius: (radius + 0.02) as f32,
            height: (height + 0.04) as f32,
            climb: 0.15,
            ..self.clone()
        }
    }
    /// Checks every value is in range.
    ///
    /// # Errors
    ///
    /// [`NavError::Config`] naming the first bad value.
    pub fn validate(&self) -> Result<(), NavError> {
        let bad = |m: &str| Err(NavError::Config(m.to_owned()));
        if !(self.cell_size > 0.0 && self.cell_height > 0.0) {
            return bad("cell_size and cell_height must be positive");
        }
        let cells = self.tile_size / f64::from(self.cell_size);
        if !((8.0..=2048.0).contains(&cells)
            && (cells - oxel_core::libm::round(cells)).abs() < 1e-4)
        {
            return bad("tile_size must be a whole number of cells, 8 to 2048");
        }
        let layers = (self.max_height - self.min_height) / self.cell_height;
        if !(layers > 1.0 && layers < 65000.0) {
            return bad("max_height - min_height must span 1 to 65000 cell heights");
        }
        if !(self.radius >= 0.0 && self.height > 0.0 && self.climb >= 0.0) {
            return bad("character radius, height and climb must not be negative");
        }
        if !(self.max_slope_deg > 0.0 && self.max_slope_deg < 90.0) {
            return bad("max_slope_deg must be between 0 and 90");
        }
        if !(self.edge_max_error >= 0.0 && self.edge_max_len >= 0.0) {
            return bad("edge limits must not be negative");
        }
        if !(self.detail_sample_dist >= 0.0 && self.detail_max_error > 0.0) {
            return bad(
                "detail_sample_dist must not be negative and detail_max_error must be positive",
            );
        }
        Ok(())
    }

    /// Cells along one tile side.
    pub fn tile_cells(&self) -> i32 {
        oxel_core::libm::round(self.tile_size / f64::from(self.cell_size)) as i32
    }

    /// Exact cell width: the tile side over its cell count, so cell
    /// boundaries land on the tile edges.
    pub(crate) fn cell(&self) -> f64 {
        self.tile_size / f64::from(self.tile_cells())
    }

    /// Position of cell boundary `i` relative to the tile origin.
    pub(crate) fn cell_pos(&self, i: i32) -> f32 {
        (f64::from(i) * self.cell()) as f32
    }

    /// Character radius in whole cells (rounded up).
    pub fn radius_cells(&self) -> i32 {
        (self.radius / self.cell_size - 1e-4).ceil().max(0.0) as i32
    }

    /// Cells of neighbouring geometry each tile voxelizes beyond its edges,
    /// so erosion and ledges at the edge match the neighbour's.
    pub fn border_cells(&self) -> i32 {
        self.radius_cells() + 3
    }

    pub(crate) fn height_cells(&self) -> i32 {
        (self.height / self.cell_height).ceil() as i32
    }

    pub(crate) fn climb_cells(&self) -> i32 {
        (self.climb / self.cell_height).floor() as i32
    }
}

/// Builds the navmesh tile for `input`.
///
/// # Errors
///
/// [`NavError::Config`] for a bad config, [`NavError::TooDetailed`] if the
/// tile needs more regions or vertices than it can index.
pub fn build_tile(input: &TileInput, cfg: &Config) -> Result<Tile, NavError> {
    #[cfg(test)]
    let mut timer = profile::Timer::new();
    cfg.validate()?;
    let mut hf = heightfield::Heightfield::new(cfg);
    #[cfg(test)]
    timer.mark("tile initialization and rasterize overhead");
    hf.rasterize(input, cfg);
    #[cfg(test)]
    let mut timer = profile::Timer::new();
    hf.filter(cfg);
    #[cfg(test)]
    timer.mark("filter");
    let mut chf = compact::Compact::build(&hf, cfg);
    chf.erode(cfg.radius_cells());
    chf.build_regions(cfg.min_region_cells)
        .map_err(|m| NavError::TooDetailed(input.coord, m))?;
    #[cfg(test)]
    timer.mark("compact erosion regions");
    let contours = contour::build(&chf, cfg);
    let pm = polymesh::build(&contours, cfg.tile_cells())
        .map_err(|m| NavError::TooDetailed(input.coord, m))?;
    let detail = detail::build(&pm, &chf, cfg);
    #[cfg(test)]
    timer.mark("contours polygons detail");
    let tile = tile::Tile::assemble(input.coord, cfg, &pm, detail);
    #[cfg(test)]
    timer.mark("tile assembly");
    drop(chf);
    drop(hf);
    #[cfg(test)]
    timer.mark("tile scratch destruction");
    Ok(tile)
}

#[cfg(test)]
mod evidence;
#[cfg(test)]
mod profile;
#[cfg(test)]
mod testlevel;
#[cfg(test)]
mod tests;
