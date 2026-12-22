//! Streaming terrain into the simulation: a [`ChunkSource`] that
//! samples chunks from a generated [`World`], the policy that names the
//! chunks a tick requires, and the water bodies of the resident chunks.
//!
//! Terrain chunks are columns: coordinates with `y = 0`. Every chunk is a
//! pure function of the world and its coordinate, so what the simulation sees
//! never depends on the order or speed chunks load in.

use std::collections::BTreeMap;
use std::error::Error;
use std::path::PathBuf;
use std::sync::Arc;

use oxel_core::glam::{DVec2, DVec3};
use oxel_core::{CHUNK_SIZE, ChunkCoord, ChunkSource, ChunkView};
use oxel_water::{Area, Pool, River, Water, WaterBody};

use crate::road::{Bridge, RoadPiece};
use crate::settlement::Site;
use crate::{Chunk, Recipe, WaterKind, World};

/// How many chunks around a character's own the simulation requires: 1 is
/// the 3 x 3 block, so there is always at least a chunk of ground (64 m)
/// loaded in every direction around her.
pub const COLLISION_RADIUS: i32 = 1;

/// A loaded terrain chunk: its samples, water, sites, roads and bridges over it.
#[derive(Clone, Debug, PartialEq)]
pub struct TerrainChunk {
    /// The samples: heights for the collider, normals, surface masks and road masks.
    pub chunk: Chunk,
    /// Sea and lake water over the chunk: flat pools over rectangles of
    /// samples, clipped to the chunk, in row order.
    pub pools: Vec<Pool>,
    /// Whole river courses touching the chunk, with stable source cell ids.
    pub rivers: Vec<(u32, River)>,
    /// Settlement sites within or touching this chunk.
    pub sites: Vec<Site>,
    /// Road segments reaching into this chunk.
    pub roads: Vec<RoadPiece>,
    /// Bridges reaching into this chunk.
    pub bridges: Vec<Bridge>,
}

impl TerrainChunk {
    /// Builds chunk `(cx, cz)` of `world`.
    pub fn build(world: &World, cx: i32, cz: i32) -> Self {
        let chunk = world.chunk(cx, cz);
        let pools = pools(&chunk);
        let (x0, z0) = chunk.origin();
        let x1 = x0 + CHUNK_SIZE;
        let z1 = z0 + CHUNK_SIZE;
        let rivers = world.river_courses_in(DVec2::new(x0, z0), DVec2::new(x1, z1));
        let sites = world.sites_in(x0, z0, x1, z1);
        let roads = world.road_pieces_in(x0, z0, x1, z1);
        let bridges = world.bridges_in(x0, z0, x1, z1);
        Self {
            chunk,
            pools,
            rivers,
            sites,
            roads,
            bridges,
        }
    }
}

/// The chunk's sea and lake samples as pools: each sample owns the square
/// of one spacing around it (clipped to the chunk), and runs of samples with
/// the same water and level are merged into rectangles, across a row and
/// then down rows with the same span.
fn pools(c: &Chunk) -> Vec<Pool> {
    let (x0, z0) = c.origin();
    let s = c.spacing;
    let edge = |k: usize, lo: f64| {
        let v = lo + crate::flow::fu(k) * s;
        ((v - s / 2.0).max(lo), (v + s / 2.0).min(lo + CHUNK_SIZE))
    };
    // (first col, last col, level bits) of each run in a row.
    let runs = |row: usize| {
        let mut out: Vec<(usize, usize, u32)> = Vec::new();
        for col in 0..c.side {
            let i = row * c.side + col;
            if !matches!(c.water[i], WaterKind::Sea | WaterKind::Lake) {
                continue;
            }
            let level = c.water_level[i].to_bits();
            match out.last_mut() {
                Some(r) if r.1 + 1 == col && r.2 == level => r.1 = col,
                _ => out.push((col, col, level)),
            }
        }
        out
    };
    rectangles(c.side, runs)
        .into_iter()
        .map(|(r0, r1, (c0, c1, level))| Pool {
            surface: f64::from(f32::from_bits(level)),
            area: Area::TerrainRect {
                min: DVec2::new(edge(c0, x0).0, edge(r0, z0).0),
                max: DVec2::new(edge(c1, x0).1, edge(r1, z0).1),
            },
        })
        .collect()
}

type Run = (usize, usize, u32);

fn rectangles(side: usize, runs: impl Fn(usize) -> Vec<Run>) -> Vec<(usize, usize, Run)> {
    // Open rectangles: (first row, run); closed: (first row, last row, run).
    let mut open: Vec<(usize, Run)> = Vec::new();
    let mut closed: Vec<(usize, usize, Run)> = Vec::new();
    for row in 0..side {
        let now = runs(row);
        let mut next = Vec::with_capacity(now.len());
        for (r0, run) in open.drain(..) {
            if now.contains(&run) {
                next.push((r0, run));
            } else {
                closed.push((r0, row - 1, run));
            }
        }
        for run in now {
            if !next.iter().any(|(_, r)| *r == run) {
                next.push((row, run));
            }
        }
        open = next;
    }
    closed.extend(open.into_iter().map(|(r0, run)| (r0, side - 1, run)));
    closed.sort_by_key(|&(r0, _, (c0, _, _))| (r0, c0));
    closed
}

impl World {
    /// Flat draw surfaces for lakes. Each covers the whole interpolation cell
    /// around a lake sample, including the bank where the ground hides it.
    /// These domains are independent of terrain and simulation chunk LOD.
    pub fn lake_surfaces(&self) -> Vec<Pool> {
        if self.lakes.is_empty() {
            return Vec::new();
        }
        let cols = self.nx - 1;
        let rows = self.nz - 1;
        let nx = self.nx;
        let runs = |row: usize| {
            let mut out: Vec<Run> = Vec::new();
            for col in 0..cols {
                let a = row * nx + col;
                let Some(id) = [a, a + 1, a + nx, a + nx + 1]
                    .into_iter()
                    .map(|i| self.lake[i])
                    .filter(|&id| id != 0)
                    .min()
                else {
                    continue;
                };
                match out.last_mut() {
                    Some(r) if r.1 + 1 == col && r.2 == id => r.1 = col,
                    _ => out.push((col, col, id)),
                }
            }
            out
        };
        let pos_x = |c| (crate::flow::fu(c) + 0.5) * self.cell - self.half_x;
        let pos_z = |r| (crate::flow::fu(r) + 0.5) * self.cell - self.half_z;
        rectangles(rows, runs)
            .into_iter()
            .map(|(r0, r1, (c0, c1, id))| Pool {
                surface: f64::from(self.lakes[id as usize - 1].level),
                area: Area::Rect {
                    min: DVec2::new(pos_x(c0), pos_z(r0)),
                    max: DVec2::new(pos_x(c1 + 1), pos_z(r1 + 1)),
                },
            })
            .collect()
    }
}

/// The chunks the simulation requires for characters at `points`: the
/// `(2 * radius + 1)²` block of columns around each one's chunk, ascending
/// and without repeats. A point too far out for a chunk coordinate adds none.
pub fn required_around(points: &[DVec3], radius: i32) -> Vec<ChunkCoord> {
    let mut out = Vec::new();
    for &p in points {
        let Some(c) = ChunkCoord::containing(p) else {
            continue;
        };
        for dz in -radius..=radius {
            for dx in -radius..=radius {
                if let (Some(x), Some(z)) = (c.x.checked_add(dx), c.z.checked_add(dz)) {
                    out.push(ChunkCoord::new(x, 0, z));
                }
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// The water over the chunks `coords` that `view` shows: every chunk's
/// pools, chunk by chunk in ascending order, then each river course once,
/// ascending by id. The same chunks give the same `Water`, body for body,
/// whatever order they loaded in.
pub fn water(view: &ChunkView<'_, TerrainChunk>, coords: &[ChunkCoord]) -> Water {
    let mut coords = coords.to_vec();
    coords.sort_unstable();
    coords.dedup();
    let mut water = Water::new();
    let mut rivers = BTreeMap::new();
    for c in coords {
        let Some(t) = view.get(c) else { continue };
        for pool in &t.pools {
            water.add(WaterBody::Pool(pool.clone()));
        }
        for (id, r) in &t.rivers {
            rivers.entry(*id).or_insert_with(|| r.clone());
        }
    }
    for r in rivers.into_values() {
        water.add(WaterBody::River(r));
    }
    water
}

enum Source {
    Ready(Arc<World>),
    Recipe {
        recipe: Box<Recipe>,
        cache: Option<PathBuf>,
        threads: usize,
    },
}

/// A [`ChunkSource`] of terrain chunks sampled from a generated world.
pub struct TerrainSource {
    source: Source,
}

impl TerrainSource {
    /// Samples chunks from `world`, which the game may share.
    pub fn new(world: Arc<World>) -> Self {
        Self {
            source: Source::Ready(world),
        }
    }

    /// Generates the world from `recipe` on the loader thread when the first
    /// chunk is loaded, on up to `threads` threads, through the cache in
    /// `cache` if one is given ([`World::load_or_generate`]).
    pub fn from_recipe(recipe: Recipe, cache: Option<PathBuf>, threads: usize) -> Self {
        Self {
            source: Source::Recipe {
                recipe: Box::new(recipe),
                cache,
                threads,
            },
        }
    }

    /// The world, generating it first if this source was made from a recipe.
    ///
    /// # Errors
    ///
    /// A cache that can't be written, [`crate::TerrainError::BadPin`] or
    /// [`crate::TerrainError::Unreachable`]
    /// for a pinned site no road reaches.
    pub fn world(&mut self) -> Result<&Arc<World>, crate::TerrainError> {
        if let Source::Recipe {
            recipe,
            cache,
            threads,
        } = &self.source
        {
            let world = match cache {
                Some(dir) => World::load_or_generate(recipe, dir, *threads)?.0,
                None => World::try_generate(recipe, *threads)?,
            };
            self.source = Source::Ready(Arc::new(world));
        }
        match &self.source {
            Source::Ready(w) => Ok(w),
            Source::Recipe { .. } => unreachable!("the world was just generated"),
        }
    }
}

impl ChunkSource<TerrainChunk> for TerrainSource {
    fn load(&mut self, coord: ChunkCoord) -> Result<TerrainChunk, Box<dyn Error + Send + Sync>> {
        if coord.y != 0 {
            return Err(format!("terrain chunks are columns at y = 0, not y = {}", coord.y).into());
        }
        let world = self.world()?;
        Ok(TerrainChunk::build(world, coord.x, coord.z))
    }
}
