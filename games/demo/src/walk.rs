//! The terrain walk (docs/terrain.md): a small generated island, about
//! 4 km across, seen from a beach, up a river valley and on a ridge, in
//! first and third person, at morning and dusk, and from high above.
//!
//! The walk is a fixed set of shots, each a [`Snapshot`] the renderer draws
//! over the island's terrain. Spots are picked from the world's global grid
//! by fixed rules, so they follow the recipe.

use std::sync::Arc;

use oxel_app::{TERRAIN_SURFACES, Terrain, WorldField};
use oxel_asset::{AssetSet, MaterialId};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::libm;
use oxel_core::snapshot::Sky;
use oxel_core::{
    AnimState, CameraState, Clip, EntityKey, Environment, Instance, InstanceFlags, Skinned,
    Snapshot, Tick,
};
use oxel_terrain::{CellKind, Recipe, Surface, WaterKind, World};

use crate::assets::{anim, body, material, scene};

/// The island's recipe: the generator's small test world.
pub const RECIPE: &str = include_str!("../../../crates/oxel-terrain/recipes/small.ron");

/// Morning and dusk, local solar time.
pub const MORNING: f64 = 9.0;
/// See [`MORNING`].
pub const DUSK: f64 = 18.2;
/// See [`MORNING`]: the cliff faces the afternoon sun.
pub const AFTERNOON: f64 = 15.0;

/// Eye height over the ground in first person.
const EYE: f64 = 1.62;
/// The woman standing in third-person shots.
const HER: EntityKey = EntityKey(900);

/// The terrain materials, in [`TERRAIN_SURFACES`] order.
pub const MATERIALS: [MaterialId; 14] = [
    material::TERRAIN_GRASS,
    material::TERRAIN_FOREST,
    material::TERRAIN_DIRT,
    material::TERRAIN_ROCK,
    material::TERRAIN_SCREE,
    material::TERRAIN_SAND,
    material::TERRAIN_SNOW,
    material::TERRAIN_ROAD,
    material::TERRAIN_ASH,
    material::TERRAIN_LAVA,
    material::TERRAIN_FOREST,
    material::TERRAIN_DIRT,
    material::TERRAIN_SCREE,
    material::TERRAIN_ROCK,
];

/// Generates the island on up to `threads` threads; the result doesn't
/// depend on the thread count.
///
/// # Panics
///
/// If the committed recipe doesn't parse, which its test rules out.
pub fn world(threads: usize) -> Arc<World> {
    let recipe = Recipe::parse(RECIPE).expect("the walk's recipe is valid");
    Arc::new(World::generate(&recipe, threads))
}

/// The island as the renderer's terrain, drawn out to `view_distance`
/// metres.
pub fn terrain(world: &Arc<World>, view_distance: f64) -> Terrain {
    debug_assert_eq!(TERRAIN_SURFACES.len(), MATERIALS.len());
    Terrain {
        field: Arc::new(water_field(world)),
        materials: MATERIALS,
        view_distance,
    }
}

pub(crate) fn water_field(world: &Arc<World>) -> WorldField {
    water_field_with_waves(world, None, None)
}

pub(crate) fn water_field_with_waves(
    world: &Arc<World>,
    lake_waves: Option<oxel_core::water::WaterWaves>,
    river_waves: Option<oxel_core::water::WaterWaves>,
) -> WorldField {
    use oxel_core::water::WaterLook;
    let still = WaterLook {
        scatter: [0.012, 0.032, 0.028],
        absorption: [0.38, 0.14, 0.10],
        ..Default::default()
    };
    let river = WaterLook {
        scatter: [0.055, 0.027, 0.009],
        absorption: [0.16, 0.30, 0.55],
        foam_strength: 0.65,
        waves: river_waves,
        ..Default::default()
    };
    WorldField::new(Arc::clone(world)).with_water_looks(
        still,
        WaterLook {
            waves: lake_waves,
            ..still
        },
        river,
    )
}

/// Terrain with streamed vegetation, as used by the island client.
pub fn forest_terrain(world: &Arc<World>, view_distance: f64) -> Terrain {
    Terrain {
        field: Arc::new(crate::foliage::Field::new(world)),
        ..terrain(world, view_distance)
    }
}

/// The ground height at `(x, z)`, from the fine samples.
pub fn ground(world: &World, x: f64, z: f64) -> f64 {
    f64::from(world.patch(x, z, 1.0, 2).heights[0])
}

/// The walk's three spots on the ground (x, z): a beach, a river valley
/// and a ridge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spots {
    /// Dry sand a little above the sea, nearest the ridge.
    pub beach: [f64; 2],
    /// The river cell nearest the middle of the beach and ridge.
    pub valley: [f64; 2],
    /// The highest land outside the volcano.
    pub ridge: [f64; 2],
    /// The steepest land outside the volcano and the rivers.
    pub cliff: [f64; 2],
    /// The cell below [`Spots::cliff`], the way it falls.
    pub under_cliff: [f64; 2],
    /// Where scree, grass and rock are most evenly mixed (see
    /// [`scree_spot`]).
    pub scree: [f64; 2],
    /// 6 m downhill of [`Spots::scree`], where its close shot stands.
    pub below_scree: [f64; 2],
}

impl Spots {
    /// Picks the spots from `world`'s global grid.
    ///
    /// # Panics
    ///
    /// If the world has no beach, river or ridge, which the recipe's test
    /// rules out.
    pub fn find(world: &World) -> Self {
        let sea = world.recipe.sea_level_m;
        let centre = |i: usize| {
            let (x, z) = world.cell_centre(i);
            [x, z]
        };
        let dist = |a: [f64; 2], b: [f64; 2]| {
            let (dx, dz) = (a[0] - b[0], a[1] - b[1]);
            (dx * dx + dz * dz).sqrt()
        };
        let volcano = world
            .recipe
            .volcano
            .as_ref()
            .map(|v| (v.centre, v.radius_m));
        let land = |i: usize| world.kind[i] == CellKind::Land;
        let ridge = (0..world.height.len())
            .filter(|&i| land(i))
            .filter(|&i| volcano.is_none_or(|((x, z), r)| dist(centre(i), [x, z]) > r * 1.2))
            .max_by(|&a, &b| world.height[a].total_cmp(&world.height[b]).then(b.cmp(&a)))
            .map(centre)
            .expect("the island has high ground");
        let beach = (0..world.height.len())
            .filter(|&i| {
                let h = f64::from(world.height[i]);
                land(i) && h > sea + 1.0 && h < sea + 4.0 && world.river_width[i] == 0.0
            })
            .min_by(|&a, &b| {
                dist(centre(a), ridge)
                    .total_cmp(&dist(centre(b), ridge))
                    .then(a.cmp(&b))
            })
            .map(centre)
            .expect("the island has a beach");
        let mid = [(beach[0] + ridge[0]) / 2.0, (beach[1] + ridge[1]) / 2.0];
        let valley = (0..world.height.len())
            .filter(|&i| land(i) && world.river_width[i] > 0.0)
            .min_by(|&a, &b| {
                dist(centre(a), mid)
                    .total_cmp(&dist(centre(b), mid))
                    .then(a.cmp(&b))
            })
            .map(centre)
            .expect("the island has a river");
        // The steepest land: the largest rise to a neighbour (row-major
        // grid), with the way down toward the lowest neighbour.
        let (nx, nz) = (world.nx, world.nz);
        let neighbours = |i: usize| {
            let (r, c) = (i / nx, i % nx);
            [
                (r > 0).then(|| i - nx),
                (r + 1 < nz).then(|| i + nx),
                (c > 0).then(|| i - 1),
                (c + 1 < nx).then(|| i + 1),
            ]
            .into_iter()
            .flatten()
        };
        let rise = |i: usize| {
            neighbours(i)
                .map(|j| (world.height[i] - world.height[j]).abs())
                .fold(0.0f32, f32::max)
        };
        let steep = (0..world.height.len())
            .filter(|&i| land(i) && world.river_width[i] == 0.0)
            .filter(|&i| volcano.is_none_or(|((x, z), r)| dist(centre(i), [x, z]) > r * 1.2))
            .max_by(|&a, &b| rise(a).total_cmp(&rise(b)).then(b.cmp(&a)))
            .expect("the island has slopes");
        let below = neighbours(steep)
            .min_by(|&a, &b| world.height[a].total_cmp(&world.height[b]).then(a.cmp(&b)))
            .expect("every cell has a neighbour");
        let (scree, below_scree) = scree_spot(world);
        Self {
            beach,
            valley,
            ridge,
            cliff: centre(steep),
            under_cliff: centre(below),
            scree,
            below_scree,
        }
    }
}

/// Spacing (m) of the samples [`scree_spot`] searches.
const SCREE_SEARCH: f64 = 8.0;

/// The dry land sample off the roads, on an 8 m grid over the whole world,
/// where scree, grass and rock are most evenly mixed (the largest smallest
/// of the three weights; ties to the first in row order), and the point
/// 6 m downhill of it.
fn scree_spot(world: &World) -> ([f64; 2], [f64; 2]) {
    let half = world.half_x.min(world.half_z);
    let side = (2.0 * half / SCREE_SEARCH) as usize + 1;
    let c = world.patch(-half, -half, SCREE_SEARCH, side);
    let mix = |i: usize| {
        let m = c.masks[i];
        m[Surface::Scree as usize]
            .min(m[Surface::Grass as usize])
            .min(m[Surface::Rock as usize])
    };
    let best = (0..c.masks.len())
        .filter(|&i| c.water[i] == WaterKind::None && c.road_masks[i] == [0, 0])
        .max_by(|&a, &b| mix(a).cmp(&mix(b)).then(b.cmp(&a)))
        .expect("the world has dry land");
    let at = [
        -half + (best % side) as f64 * SCREE_SEARCH,
        -half + (best / side) as f64 * SCREE_SEARCH,
    ];
    let [nx, _, nz] = c.normals[best];
    let (dx, dz) = (f64::from(nx), f64::from(nz));
    let len = (dx * dx + dz * dz).sqrt();
    let down = if len > 1e-6 {
        [dx / len, dz / len]
    } else {
        [0.0, 1.0]
    };
    (at, [at[0] + 6.0 * down[0], at[1] + 6.0 * down[1]])
}

/// How a shot sees the land.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum View {
    /// Through her eyes at `at`, looking toward `toward`.
    First {
        /// Where she stands (x, z).
        at: [f64; 2],
        /// What she looks toward (x, z); the pitch follows the ground there.
        toward: [f64; 2],
    },
    /// Behind and above her, standing at `at` facing `toward`.
    Third {
        /// Where she stands (x, z).
        at: [f64; 2],
        /// What she faces (x, z).
        toward: [f64; 2],
    },
    /// A free camera at `eye` (x, height over the ground, z) looking at
    /// `target` (x, z, on the ground).
    Free {
        /// The camera.
        eye: [f64; 3],
        /// What it looks at.
        target: [f64; 2],
    },
}

/// One shot of the walk.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    /// File name stem.
    pub name: &'static str,
    /// Local solar time.
    pub hour: f64,
    /// Camera.
    pub view: View,
}

/// The walk's shots: beach, valley and ridge in the morning, the valley
/// and ridge at dusk, and an overview from high above the coast.
pub fn shots(s: &Spots) -> Vec<Shot> {
    let [bx, bz] = s.beach;
    let [rx, rz] = s.ridge;
    // Along the coast: seaward turned a quarter.
    let (sx, sz) = (bx - rx, bz - rz);
    let coast = [bx + sz - 0.6 * sx, bz - sx - 0.6 * sz];
    let seaward = [bx + sx, bz + sz];
    vec![
        Shot {
            name: "beach",
            hour: MORNING,
            view: View::Third {
                at: s.beach,
                toward: coast,
            },
        },
        Shot {
            name: "beach-sea",
            hour: MORNING,
            view: View::First {
                at: s.beach,
                toward: seaward,
            },
        },
        Shot {
            name: "valley",
            hour: MORNING,
            view: View::First {
                at: s.valley,
                toward: s.ridge,
            },
        },
        Shot {
            name: "ridge",
            hour: MORNING,
            view: View::Third {
                at: s.ridge,
                toward: s.beach,
            },
        },
        Shot {
            name: "valley-dusk",
            hour: DUSK,
            view: View::Third {
                at: s.valley,
                toward: s.ridge,
            },
        },
        Shot {
            name: "ridge-dusk",
            hour: DUSK,
            view: View::First {
                at: s.ridge,
                toward: s.beach,
            },
        },
        Shot {
            name: "scree",
            hour: MORNING,
            view: View::Free {
                // Standing 6 m below the scree, looking up at it.
                eye: [s.below_scree[0], EYE, s.below_scree[1]],
                target: s.scree,
            },
        },
        Shot {
            name: "cliff",
            hour: AFTERNOON,
            view: View::Free {
                // Out from the foot of the steepest slope, looking back up
                // at it.
                eye: [
                    s.under_cliff[0] + 5.0 * (s.under_cliff[0] - s.cliff[0]),
                    40.0,
                    s.under_cliff[1] + 5.0 * (s.under_cliff[1] - s.cliff[1]),
                ],
                target: s.cliff,
            },
        },
        Shot {
            name: "overview",
            hour: MORNING,
            view: View::Free {
                // From the far side of the island, with the morning sun
                // behind.
                eye: [-(bx + 1.5 * sx), 900.0, -(bz + 1.5 * sz)],
                target: [0.0, 0.0],
            },
        },
    ]
}

/// The demo's look with aerial perspective scaled for kilometres: the
/// default scale shows haze within a few hundred metres, which on the island
/// would bury the far side in white.
pub fn look() -> oxel_app::Look {
    oxel_app::Look {
        aerial: AERIAL,
        ..crate::client::look()
    }
}

/// The aerial perspective scale of [`look`].
pub const AERIAL: f32 = 2.5;

/// A camera at `from` looking at `to`.
pub fn look_at(from: DVec3, to: DVec3) -> CameraState {
    let d = to - from;
    CameraState {
        pos: from,
        yaw: libm::atan2(-d.x, -d.z),
        pitch: libm::atan2(d.y, (d.x * d.x + d.z * d.z).sqrt()),
        ..Default::default()
    }
}

/// The snapshot of `shot` over `world`: the meadow scene's sky at the
/// shot's hour, no fog (the sky's aerial perspective fades the distance),
/// and the woman where the shot stands her.
///
/// # Panics
///
/// If the demo's assets have no meadow sky, which the build rules out.
pub fn snapshot(assets: &AssetSet, world: &World, shot: &Shot) -> Snapshot {
    let meadow = &assets.scenes[scene::MEADOW.0 as usize];
    let sky = meadow.sky.as_ref().expect("the meadow is outdoors");
    let on_ground = |p: [f64; 2]| DVec3::new(p[0], ground(world, p[0], p[1]), p[1]);
    let mut instances = Vec::new();
    let camera = match shot.view {
        View::First { at, toward } => {
            let eye = on_ground(at) + DVec3::Y * EYE;
            // Most of the way toward eye height over the target, and a
            // little down, so the horizon stays in view.
            let mut c = look_at(eye, on_ground(toward) + DVec3::Y * EYE);
            c.pitch = (0.6 * c.pitch - 3f64.to_radians()).max(-12f64.to_radians());
            c
        }
        View::Third { at, toward } => {
            let feet = on_ground(at);
            let d =
                DVec3::new(toward[0] - at[0], 0.0, toward[1] - at[1]).normalize_or(DVec3::NEG_Z);
            let facing = libm::atan2(-d.x, -d.z);
            instances.push(Instance {
                key: HER,
                model: oxel_asset::ModelId(0),
                pos: feet,
                rot: DQuat::from_rotation_y(facing),
                scale: 1.0,
                flags: InstanceFlags::CASTS_SHADOW,
                fade: 0,
                skinned: Some(Skinned::new(
                    body::WOMAN,
                    AnimState::new(Clip::new(anim::IDLE, Tick(0))),
                )),
            });
            let behind = feet - d * 4.0;
            let eye = DVec3::new(
                behind.x,
                feet.y.max(ground(world, behind.x, behind.z)) + 2.2,
                behind.z,
            );
            // Over her shoulder, tipped half way down toward the target
            // when it lies below.
            let mut c = look_at(eye, feet + DVec3::Y * 1.2 + d * 6.0);
            c.pitch = c.pitch.min(0.5 * look_at(eye, on_ground(toward)).pitch);
            c
        }
        View::Free { eye, target } => {
            let from = DVec3::new(
                eye[0],
                ground(world, eye[0], eye[2]).max(0.0) + eye[1],
                eye[2],
            );
            look_at(from, on_ground(target))
        }
    };
    Snapshot {
        camera,
        instances,
        environment: Environment {
            weather: Default::default(),
            ambient: meadow.ambient,
            fog: None,
            sky: Some(Sky::at(shot.hour, sky)),
        },
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_recipe_parses() {
        assert!(Recipe::parse(RECIPE).is_ok());
    }

    #[test]
    fn spots_are_a_beach_a_valley_and_a_ridge() {
        let w = world(oxel_terrain::default_threads());
        let s = Spots::find(&w);
        let sea = w.recipe.sea_level_m;
        let h = |p: [f64; 2]| ground(&w, p[0], p[1]);
        println!(
            "beach {:?} {:.1} m, valley {:?} {:.1} m, ridge {:?} {:.1} m",
            s.beach,
            h(s.beach),
            s.valley,
            h(s.valley),
            s.ridge,
            h(s.ridge)
        );
        assert!(h(s.beach) > sea && h(s.beach) < sea + 8.0);
        println!("cliff {:?} {:.1} m, cell {} m", s.cliff, h(s.cliff), w.cell);
        let m = w.patch(s.scree[0], s.scree[1], 1.0, 2).masks[0];
        println!("scree {:?} {:.1} m, masks {m:?}", s.scree, h(s.scree));
        for s in [Surface::Scree, Surface::Grass, Surface::Rock] {
            assert!(m[s as usize] >= 48, "{s:?} shows at the scree spot");
        }
        assert!(h(s.ridge) > h(s.valley) + 100.0);
        assert!(
            h(s.cliff) > h(s.under_cliff) + 0.5 * w.cell,
            "steeper than 1 in 2"
        );
        for p in [s.beach, s.valley, s.ridge] {
            assert!(
                p[0].abs() < w.half_x - 300.0 && p[1].abs() < w.half_z - 300.0,
                "{p:?} near the edge"
            );
        }
    }
}
