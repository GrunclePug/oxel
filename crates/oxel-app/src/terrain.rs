//! A game's terrain for the runner (SPEC 5.19): the hook that hands it to
//! the renderer, and a generated world as the renderer's terrain (the
//! generator's samples, with its surface and road masks mapped onto the
//! renderer's terrain materials).

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;

use oxel_core::glam::DVec2;
use oxel_core::water::{Water, WaterBody, WaterLook, WaterScene, WaterWaves};
use oxel_render::terrain::OceanDomain;
use oxel_render::{TERRAIN_MATERIALS, Terrain, TerrainField, TerrainSamples};
use oxel_terrain::{CellKind, SURFACES, Surface, WaterKind, World};

/// What the runner gives a game's [`TerrainFn`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerrainEnv {
    /// Where to cache generated grids ([`World::load_or_generate`]):
    /// `$XDG_CACHE_HOME/<game>/terrain`, else `~/.cache/<game>/terrain`;
    /// `None` when neither variable is set.
    pub cache: Option<PathBuf>,
    /// How many threads generation may use.
    pub threads: usize,
}

impl TerrainEnv {
    /// The environment for the game called `name`, from the process's
    /// `XDG_CACHE_HOME` and `HOME`, with [`oxel_terrain::default_threads`].
    pub fn for_game(name: &str) -> Self {
        Self {
            cache: cache_dir(
                name,
                std::env::var_os("XDG_CACHE_HOME"),
                std::env::var_os("HOME"),
            ),
            threads: oxel_terrain::default_threads(),
        }
    }
}

/// `<xdg>/<name>/terrain`, or `<home>/.cache/<name>/terrain` when `xdg` is
/// unset, empty or relative (as the XDG base directory rules say).
fn cache_dir(name: &str, xdg: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    let base = match xdg.map(PathBuf::from) {
        Some(x) if x.is_absolute() => x,
        _ => PathBuf::from(home.filter(|h| !h.is_empty())?).join(".cache"),
    };
    Some(base.join(name).join("terrain"))
}

/// A game's terrain hook ([`crate::Client::terrain`]): builds or loads the
/// game's world and returns it as the renderer's terrain, typically a
/// [`WorldField`] over the same `Arc<World>` the game's
/// `oxel_terrain::TerrainSource` streams from. The runner calls it once
/// per run, before the simulation starts: headless on the main thread,
/// windowed on its own thread while the window draws a loading frame.
///
/// # Errors
///
/// Any error ends the run.
pub type TerrainFn = fn(&TerrainEnv) -> anyhow::Result<Terrain>;

/// A generated [`World`] sampled for the renderer.
pub struct WorldField {
    world: Arc<World>,
    sea_look: WaterLook,
    lake_look: WaterLook,
    river_look: WaterLook,
}

impl WorldField {
    /// The renderer's view of `world`.
    pub fn new(world: Arc<World>) -> Self {
        Self {
            world,
            sea_look: WaterLook {
                waves: Some(WaterWaves::OCEAN),
                ..WaterLook::default()
            },
            lake_look: WaterLook {
                waves: Some(WaterWaves::LAKE),
                ..WaterLook::default()
            },
            river_look: WaterLook {
                waves: Some(WaterWaves::RIVER),
                ..WaterLook::default()
            },
        }
    }

    /// Sets the generated water looks, including outside simulation residency.
    /// An absent wave profile inherits the current profile for that kind.
    pub fn with_water_looks(mut self, sea: WaterLook, lake: WaterLook, river: WaterLook) -> Self {
        self.sea_look = WaterLook {
            waves: sea.waves.or(self.sea_look.waves),
            ..sea
        };
        self.lake_look = WaterLook {
            waves: lake.waves.or(self.lake_look.waves),
            ..lake
        };
        self.river_look = WaterLook {
            waves: river.waves.or(self.river_look.waves),
            ..river
        };
        self
    }

    /// The world it samples.
    pub fn world(&self) -> &Arc<World> {
        &self.world
    }
}

/// Where each generator surface goes among the renderer's materials
/// ([`oxel_render::TERRAIN_SURFACES`]: grass, forest, dirt, rock, scree,
/// sand, snow, road, ash, lava, moss, mud, gravel, redrock). River and lake beds draw as dirt.
const SURFACE_MATERIAL: [usize; SURFACES] = {
    let mut m = [0; SURFACES];
    m[Surface::Rock as usize] = 3;
    m[Surface::Scree as usize] = 4;
    m[Surface::Grass as usize] = 0;
    m[Surface::Forest as usize] = 1;
    m[Surface::Sand as usize] = 5;
    m[Surface::Snow as usize] = 6;
    m[Surface::Bed as usize] = 2;
    m[Surface::Lava as usize] = 9;
    m[Surface::Ash as usize] = 8;
    m[Surface::Moss as usize] = 10;
    m[Surface::Mud as usize] = 11;
    m[Surface::Gravel as usize] = 12;
    m[Surface::Redrock as usize] = 13;
    m
};
/// The road and dirt materials' indices.
const ROAD: usize = 7;
const DIRT: usize = 2;

/// One sample's material weights from its surface weights (summing to 255)
/// and road masks (`[road surface, verge]`): the road takes its share
/// first, the verge's packed earth its share of the rest, and the surfaces
/// what is left. The weights sum to 255 give or take rounding.
pub fn weights(mask: [u8; SURFACES], road: [u8; 2]) -> [u8; TERRAIN_MATERIALS] {
    let r = f64::from(road[0]) / 255.0;
    let v = f64::from(road[1]) / 255.0 * (1.0 - r);
    let rest = 1.0 - r - v;
    let mut w = [0.0f64; TERRAIN_MATERIALS];
    for (s, &m) in mask.iter().enumerate() {
        w[SURFACE_MATERIAL[s]] += f64::from(m) * rest;
    }
    w[ROAD] += 255.0 * r;
    w[DIRT] += 255.0 * v;
    // In 0..=255 by construction.
    w.map(|x| x.round().clamp(0.0, 255.0) as u8)
}

impl TerrainField for WorldField {
    fn bounds(&self) -> ([f64; 2], [f64; 2]) {
        (
            [-self.world.half_x, -self.world.half_z],
            [self.world.half_x, self.world.half_z],
        )
    }

    fn sea_level(&self) -> Option<f64> {
        Some(self.world.recipe.sea_level_m)
    }

    fn ocean_domain(&self) -> Option<OceanDomain> {
        let world = &self.world;
        let (nx, nz) = (world.nx, world.nz);
        let cells = (0..nx * nz)
            .map(|i| {
                // Match the four generator samples used to decide whether
                // sea can cover interpolated terrain between cell centres.
                let (x, z) = (i % nx, i / nx);
                let x1 = (x + 1).min(nx - 1);
                let z1 = (z + 1).min(nz - 1);
                let sea = [z * nx + x, z * nx + x1, z1 * nx + x, z1 * nx + x1]
                    .into_iter()
                    .any(|c| world.kind[c] == CellKind::Ocean);
                if sea { 255 } else { 0 }
            })
            .collect();
        Some(OceanDomain {
            origin: [-world.half_x, -world.half_z],
            spacing: world.cell,
            size: [
                u32::try_from(nx).expect("world grids have at most 8192 cells per axis"),
                u32::try_from(nz).expect("world grids have at most 8192 cells per axis"),
            ],
            offset: 0.5,
            cells,
        })
    }

    fn sea_look(&self) -> WaterLook {
        self.sea_look
    }

    fn water_geometry(&self) -> Option<WaterScene> {
        let mut bodies: Vec<_> = self
            .world
            .lake_surfaces()
            .into_iter()
            .map(WaterBody::Pool)
            .collect();
        let mut looks = vec![self.lake_look; bodies.len()];
        let half = DVec2::new(self.world.half_x, self.world.half_z);
        for (_, river) in self.world.river_courses_in(-half, half) {
            bodies.push(WaterBody::River(river));
            looks.push(self.river_look);
        }
        Some(WaterScene {
            water: Water { bodies },
            looks,
        })
    }

    fn sample(&self, origin: [f64; 2], spacing: f64, side: usize) -> TerrainSamples {
        let c = self.world.patch(origin[0], origin[1], spacing, side);
        // Beyond the world's edge the generator has no water: ground below
        // the sea there is under the sea, so the sea runs on to the apron.
        let (half_x, half_z) = (self.world.half_x, self.world.half_z);
        // Exact in f32 for any sea level a recipe takes.
        let sea = self.world.recipe.sea_level_m as f32;
        let water = (0..c.heights.len())
            .map(|i| {
                let x = origin[0] + (i % side) as f64 * spacing;
                let z = origin[1] + (i / side) as f64 * spacing;
                let outside = x.abs() > half_x || z.abs() > half_z;
                match c.water[i] {
                    WaterKind::None if outside && c.heights[i] < sea => sea,
                    WaterKind::None => f32::NAN,
                    _ => c.water_level[i],
                }
            })
            .collect();
        TerrainSamples {
            side: c.side,
            weights: c
                .masks
                .iter()
                .zip(&c.road_masks)
                .map(|(m, r)| weights(*m, *r))
                .collect(),
            heights: c.heights,
            normals: c.normals,
            water,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cache_follows_the_xdg_rules() {
        let os = |s: &str| Some(OsString::from(s));
        let cases = [
            (os("/c"), os("/h"), Some("/c/game/terrain")),
            (os(""), os("/h"), Some("/h/.cache/game/terrain")),
            (os("rel"), os("/h"), Some("/h/.cache/game/terrain")),
            (None, os("/h"), Some("/h/.cache/game/terrain")),
            (None, os(""), None),
            (None, None, None),
        ];
        for (xdg, home, want) in cases {
            assert_eq!(
                cache_dir("game", xdg.clone(), home.clone()),
                want.map(PathBuf::from),
                "{xdg:?} {home:?}"
            );
        }
    }

    #[test]
    fn weights_map_surfaces_and_roads() {
        let mut grass = [0; SURFACES];
        grass[Surface::Grass as usize] = 255;
        let w = weights(grass, [0, 0]);
        assert_eq!(w[0], 255);
        assert_eq!(w.iter().map(|&x| u32::from(x)).sum::<u32>(), 255);
        // A full road hides the ground; a verge turns it to packed earth.
        assert_eq!(weights(grass, [255, 0])[ROAD], 255);
        assert_eq!(weights(grass, [255, 0])[0], 0);
        let verge = weights(grass, [0, 255]);
        assert_eq!((verge[DIRT], verge[0]), (255, 0));
        let mut bed = [0; SURFACES];
        bed[Surface::Bed as usize] = 100;
        bed[Surface::Lava as usize] = 155;
        let w = weights(bed, [0, 0]);
        assert_eq!((w[DIRT], w[9]), (100, 155));
        // Every material but road and dirt gets exactly one surface.
        let mut seen = [0; TERRAIN_MATERIALS];
        for m in SURFACE_MATERIAL {
            seen[m] += 1;
        }
        assert_eq!(seen, [1, 1, 1, 1, 1, 1, 1, 0, 1, 1, 1, 1, 1, 1]);
    }
}
