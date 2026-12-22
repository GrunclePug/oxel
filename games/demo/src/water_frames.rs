//! Repeatable camera views for checking river, lake and sea surfaces.

use std::sync::{Arc, OnceLock};

use oxel_app::{Client, Terrain, TerrainEnv, WorldField};
use oxel_core::glam::{DQuat, DVec2, DVec3, Vec3Swizzles};
use oxel_core::{
    ChunkCoord, ChunkSource, ChunkView, Dump, DumpError, EntityKey, Game, InputFrame, NoChunks,
    PointLight, Sim, Snapshot, Tick,
};
use oxel_render::{TerrainField, TerrainSamples};
use oxel_terrain::{Recipe, World};
use oxel_water::{River, Water, WaterBody, WaterLook, WaterScene, WaterWaves};

use crate::{Act, walk};

mod foliage_shadow;

/// Stable names in capture order.
pub const FRAMES: [&str; 44] = [
    "bend-bank",
    "bend-above",
    "lake-shore",
    "ocean-horizon",
    "lake-under",
    "lake-bed",
    "lake-grazing",
    "lake-waterline",
    "bend-downstream",
    "bend-bank-figure",
    "bend-channel",
    "ocean-beach",
    "lake-grazing-above",
    "bend-downstream-calm",
    "bend-raised-bank",
    "bend-shallows",
    "lake-grazing-calm",
    "bend-channel-calm",
    "lake-bank-figure",
    "lake-chop",
    "lake-under-oblique",
    "lake-under-lamp",
    "lake-crossing",
    "ocean-crossing",
    "bend-low-bank",
    "bend-low-bank-calm",
    "bend-shallows-grazing",
    "lake-chop-waterline",
    "lake-swimmer-head",
    "river-seam",
    "river-seam-yaw-left",
    "river-seam-yaw-right",
    "lake-phase-sweep",
    "lake-head-1m",
    "lake-head-3m",
    "lake-head-6m",
    "below-sea-bend",
    "below-sea-basin",
    "below-sea-under",
    "river-bed-shadow",
    "river-sun-casters",
    "river-foliage-shadow",
    "river-wide-foliage-shadow",
    "river-snell-bank",
];

/// Ticks sampled in the above-water motion sequences.
pub const WAVE_TICKS: [u64; 3] = [0, 30, 60];

/// The shallows sequences also capture the crest approaching the figure.
pub const SHALLOW_TICKS: [u64; 4] = [0, 30, 45, 60];

/// Ticks bracketing both passages through the waterline.
pub const CROSSING_TICKS: [u64; 5] = [0, 15, 30, 45, 60];

/// Default chop sampled on both sides of the eye-column crest and trough.
pub const PHASE_SWEEP_TICKS: [u64; 5] = [0, 30, 60, 80, 105];

/// Whether the camera crosses the surface in this fixture.
pub fn crossing(shot: &str) -> bool {
    matches!(shot, "lake-crossing" | "ocean-crossing")
}

/// Whether to capture a sequence for a named view.
pub fn wave_sequence(shot: &str) -> bool {
    matches!(
        shot,
        "bend-bank"
            | "lake-shore"
            | "ocean-horizon"
            | "bend-downstream"
            | "bend-bank-figure"
            | "bend-channel"
            | "bend-raised-bank"
            | "ocean-beach"
            | "lake-grazing-above"
            | "bend-shallows"
            | "bend-shallows-grazing"
            | "lake-bank-figure"
            | "lake-chop"
            | "bend-low-bank"
            | "river-seam"
    )
}

/// Whether to capture later phases as well as the opening frame.
pub fn capture_sequence(shot: &str) -> bool {
    wave_sequence(shot)
        || matches!(
            shot,
            "lake-grazing-calm" | "bend-channel-calm" | "bend-low-bank-calm"
        )
}

fn world() -> &'static Arc<World> {
    static WORLD: OnceLock<Arc<World>> = OnceLock::new();
    WORLD.get_or_init(|| {
        let mut recipe = Recipe::parse(walk::RECIPE).expect("the demo terrain recipe parses");
        recipe.rivers.min_width_m = 15.0;
        recipe.rivers.max_width_m = 26.0;
        recipe.rivers.width_m_per_sqrt_km2 = 31.0;
        Arc::new(World::generate(&recipe, oxel_terrain::default_threads()))
    })
}

fn terrain_hook(_: &TerrainEnv) -> anyhow::Result<Terrain> {
    Ok(terrain())
}

fn calm_terrain_hook(_: &TerrainEnv) -> anyhow::Result<Terrain> {
    Ok(calm_terrain())
}

fn calm_river_hook(_: &TerrainEnv) -> anyhow::Result<Terrain> {
    Ok(calm_river_terrain())
}

fn chop_waterline_hook(_: &TerrainEnv) -> anyhow::Result<Terrain> {
    Ok(frame_terrain("lake-chop-waterline"))
}

fn seam_world() -> &'static Arc<World> {
    static WORLD: OnceLock<Arc<World>> = OnceLock::new();
    WORLD.get_or_init(|| {
        let recipe = seam_recipe();
        Arc::new(World::generate(&recipe, oxel_terrain::default_threads()))
    })
}

fn seam_recipe() -> Recipe {
    let mut recipe = Recipe::parse(walk::RECIPE).expect("the demo terrain recipe parses");
    recipe.rivers.min_width_m = 24.0;
    recipe.rivers.max_width_m = 44.0;
    recipe.rivers.width_m_per_sqrt_km2 = 42.0;
    recipe
}

fn below_sea_reach(world: &World) -> (DVec3, DVec3) {
    let bend = DVec2::new(-647.0, 1116.5);
    let pad = DVec2::splat(32.0);
    let section = world
        .river_courses_in(bend - pad, bend + pad)
        .into_iter()
        .flat_map(|(_, river)| river.sections().to_vec())
        .min_by(|a, b| {
            a.center
                .xz()
                .distance_squared(bend)
                .total_cmp(&b.center.xz().distance_squared(bend))
        })
        .expect("the seeded inland reach exists");
    (
        section.center,
        DVec3::new(section.tangent.x, 0.0, section.tangent.y),
    )
}

fn below_sea_world() -> &'static Arc<World> {
    static WORLD: OnceLock<Arc<World>> = OnceLock::new();
    WORLD.get_or_init(|| {
        let mut recipe = seam_recipe();
        // Bias the fixture's vertical datum so the inland reach lies just
        // above the rendered ocean, while its carved bed lies below it.
        recipe.sea_level_m += 0.4 - below_sea_reach(seam_world()).0.y;
        recipe.rivers.depth_per_width = 0.046;
        Arc::new(World::generate(&recipe, oxel_terrain::default_threads()))
    })
}

const BASIN: DVec2 = DVec2::new(-560.0, 1060.0);

struct BelowSeaField {
    field: WorldField,
    ground: BelowSeaGround,
}

#[derive(Clone, Copy, PartialEq)]
enum BelowSeaGround {
    River,
    Basin,
    ShadowBed(DVec2),
    SunCasters { center: DVec2, left: DVec2 },
}

/// Level centre of the bed used to measure the cascade transition.
pub const SHADOW_BED_HEIGHT: f64 = -1.35;

impl TerrainField for BelowSeaField {
    fn foliage(&self, cx: i32, cz: i32) -> Vec<oxel_render::foliage::Plant> {
        use crate::assets::model;
        let BelowSeaGround::SunCasters { center, left } = self.ground else {
            return Vec::new();
        };
        let p = center - left * 2.2;
        let chunk = oxel_core::chunk::CHUNK_SIZE;
        if (p.x / chunk).floor() as i32 != cx || (p.y / chunk).floor() as i32 != cz {
            return Vec::new();
        }
        vec![oxel_render::foliage::Plant {
            key: EntityKey(1002),
            pos: DVec3::new(p.x, SHADOW_BED_HEIGHT, p.y),
            yaw: 0.0,
            tilt: oxel_core::glam::DQuat::IDENTITY,
            scale: 1.8,
            near: model::FOLIAGE_SHRUB_NEAR,
            mid: model::FOLIAGE_SHRUB_MID,
            impostors: [model::FOLIAGE_SHRUB_MID; 8],
            range: 96.0,
            near_range: 0.0,
            casts_shadow: true,
        }]
    }

    fn bounds(&self) -> ([f64; 2], [f64; 2]) {
        self.field.bounds()
    }

    fn sea_level(&self) -> Option<f64> {
        Some(0.0)
    }

    fn ocean_domain(&self) -> Option<oxel_render::terrain::OceanDomain> {
        self.field.ocean_domain()
    }

    fn sea_look(&self) -> WaterLook {
        self.field.sea_look()
    }

    fn water_geometry(&self) -> Option<oxel_water::WaterScene> {
        if self.ground == BelowSeaGround::Basin {
            Some(oxel_water::WaterScene::default())
        } else {
            self.field.water_geometry()
        }
    }

    fn sample(&self, origin: [f64; 2], spacing: f64, side: usize) -> TerrainSamples {
        let mut samples = self.field.sample(origin, spacing, side);
        if let BelowSeaGround::ShadowBed(center) | BelowSeaGround::SunCasters { center, .. } =
            self.ground
        {
            for (i, height) in samples.heights.iter_mut().enumerate() {
                let p = DVec2::from_array(origin)
                    + DVec2::new((i % side) as f64, (i / side) as f64) * spacing;
                let offset = p - center;
                let r = offset.length();
                if r >= 17.0 {
                    continue;
                }
                let t = ((r - 13.0) / 4.0).max(0.0);
                let blend = t * t * (3.0 - 2.0 * t);
                let delta = f64::from(*height) - SHADOW_BED_HEIGHT;
                *height = (SHADOW_BED_HEIGHT + delta * blend) as f32;
                let [nx, ny, nz] = samples.normals[i].map(f64::from);
                let mut slope = -DVec2::new(nx, nz) * (blend / ny.max(0.001))
                    + offset * (delta * 1.5 * t * (1.0 - t) / r.max(1.0));
                if let BelowSeaGround::SunCasters { left, .. } = self.ground {
                    let from_ridge = offset - left * 3.0;
                    let bump = (1.0 - from_ridge.length_squared() / 3.24).max(0.0);
                    *height += (2.4 * bump * bump) as f32;
                    slope -= from_ridge * (4.0 * 2.4 / 3.24 * bump);
                }
                samples.normals[i] = DVec3::new(-slope.x, 1.0, -slope.y)
                    .normalize()
                    .as_vec3()
                    .to_array();
            }
        } else if self.ground == BelowSeaGround::Basin {
            for (i, height) in samples.heights.iter_mut().enumerate() {
                let p = DVec2::from_array(origin)
                    + DVec2::new((i % side) as f64, (i / side) as f64) * spacing;
                let r = p.distance(BASIN);
                let bowl = -1.6 + 0.015 * r * r;
                let t = ((r - 19.0) / 9.0).clamp(0.0, 1.0);
                let blend = t * t * (3.0 - 2.0 * t);
                *height = (bowl + (f64::from(*height) - bowl) * blend) as f32;
                if r < 19.0 {
                    let n = (DVec3::Y - 0.03 * DVec3::new(p.x - BASIN.x, 0.0, p.y - BASIN.y))
                        .normalize();
                    samples.normals[i] = n.as_vec3().to_array();
                }
            }
        }
        samples
    }
}

fn below_sea_terrain(ground: BelowSeaGround) -> Terrain {
    Terrain {
        field: Arc::new(BelowSeaField {
            field: WorldField::new(Arc::clone(below_sea_world())).with_water_looks(
                WaterLook::default(),
                WaterLook::default(),
                WaterLook {
                    waves: Some(WaterWaves {
                        amplitude: 0.0,
                        ..WaterWaves::RIVER
                    }),
                    ..Default::default()
                },
            ),
            ground,
        }),
        materials: walk::MATERIALS,
        view_distance: crate::client::ISLAND_VIEW,
    }
}

fn below_sea_river_hook(_: &TerrainEnv) -> anyhow::Result<Terrain> {
    Ok(below_sea_terrain(BelowSeaGround::River))
}

fn below_sea_basin_hook(_: &TerrainEnv) -> anyhow::Result<Terrain> {
    Ok(below_sea_terrain(BelowSeaGround::Basin))
}

fn river_bed_shadow_hook(_: &TerrainEnv) -> anyhow::Result<Terrain> {
    Ok(river_bed_shadow_terrain())
}

fn river_bed_shadow_terrain() -> Terrain {
    let (center, _) = below_sea_reach(below_sea_world());
    below_sea_terrain(BelowSeaGround::ShadowBed(center.xz()))
}

fn river_sun_casters_terrain(_: &TerrainEnv) -> anyhow::Result<Terrain> {
    Ok(frame_terrain("river-sun-casters"))
}

fn river_foliage_shadow_terrain(_: &TerrainEnv) -> anyhow::Result<Terrain> {
    Ok(foliage_shadow::terrain(false))
}

fn river_wide_foliage_shadow_terrain(_: &TerrainEnv) -> anyhow::Result<Terrain> {
    Ok(foliage_shadow::terrain(true))
}

fn seam_terrain_hook(_: &TerrainEnv) -> anyhow::Result<Terrain> {
    Ok(frame_terrain("river-seam"))
}

fn seam_terrain() -> Terrain {
    let cold = WaterLook {
        scatter: [0.012, 0.017, 0.020],
        absorption: [0.45, 0.16, 0.12],
        ..Default::default()
    };
    Terrain {
        field: Arc::new(WorldField::new(Arc::clone(seam_world())).with_water_looks(
            WaterLook {
                foam_depth: 0.40,
                ..cold
            },
            WaterLook {
                foam_depth: 0.12,
                ..cold
            },
            cold,
        )),
        materials: walk::MATERIALS,
        view_distance: crate::client::ISLAND_VIEW,
    }
}

/// Terrain shared by every water frame.
pub fn terrain() -> Terrain {
    walk::terrain(world(), crate::client::ISLAND_VIEW)
}

/// Terrain with calm lakes for the level waterline view.
pub fn calm_terrain() -> Terrain {
    use oxel_water::WaterWaves;
    let waves = WaterWaves {
        amplitude: 0.0,
        ..WaterWaves::LAKE
    };
    Terrain {
        field: Arc::new(walk::water_field_with_waves(world(), Some(waves), None)),
        materials: walk::MATERIALS,
        view_distance: crate::client::ISLAND_VIEW,
    }
}

/// Terrain with the original river optics at zero wave amplitude.
pub fn calm_river_terrain() -> Terrain {
    use oxel_water::WaterWaves;
    let waves = WaterWaves {
        amplitude: 0.0,
        ..WaterWaves::RIVER
    };
    Terrain {
        field: Arc::new(walk::water_field_with_waves(world(), None, Some(waves))),
        materials: walk::MATERIALS,
        view_distance: crate::client::ISLAND_VIEW,
    }
}

/// Terrain used by this fixture in the runner and the image tests.
pub fn frame_terrain(shot: &str) -> Terrain {
    match shot {
        "river-snell-bank" => snell_bank_terrain(),
        "lake-chop-waterline" => Terrain {
            field: Arc::new(walk::water_field_with_waves(
                world(),
                Some(WaterWaves {
                    amplitude: 0.12,
                    ..WaterWaves::LAKE
                }),
                None,
            )),
            materials: walk::MATERIALS,
            view_distance: crate::client::ISLAND_VIEW,
        },
        "river-seam" | "river-seam-yaw-left" | "river-seam-yaw-right" => seam_terrain(),
        "below-sea-bend" | "below-sea-under" => below_sea_terrain(BelowSeaGround::River),
        "below-sea-basin" => below_sea_terrain(BelowSeaGround::Basin),
        "river-bed-shadow" => river_bed_shadow_terrain(),
        "river-foliage-shadow" => foliage_shadow::terrain(false),
        "river-wide-foliage-shadow" => foliage_shadow::terrain(true),
        "river-sun-casters" => {
            let (center, downstream) = below_sea_reach(below_sea_world());
            below_sea_terrain(BelowSeaGround::SunCasters {
                center: center.xz(),
                left: DVec3::Y.cross(downstream).xz(),
            })
        }
        "lake-waterline" | "lake-grazing-calm" | "lake-under-lamp" | "lake-crossing" => {
            calm_terrain()
        }
        "bend-downstream-calm" | "bend-channel-calm" | "bend-low-bank-calm" => calm_river_terrain(),
        _ => terrain(),
    }
}

/// Client used by the fixed water frames.
pub fn client(shot: &str) -> Client<Act> {
    Client::new(
        env!("CARGO_PKG_NAME"),
        env!("CARGO_PKG_VERSION"),
        if shot == "river-wide-foliage-shadow" {
            foliage_shadow::wide_assets
        } else {
            crate::assets::asset_set
        },
    )
    .look(walk::look())
    .terrain(match shot {
        "river-snell-bank" => |_| Ok(snell_bank_terrain()),
        "lake-chop-waterline" => chop_waterline_hook,
        "river-seam" | "river-seam-yaw-left" | "river-seam-yaw-right" => seam_terrain_hook,
        "below-sea-bend" | "below-sea-under" => below_sea_river_hook,
        "below-sea-basin" => below_sea_basin_hook,
        "river-bed-shadow" => river_bed_shadow_hook,
        "river-sun-casters" => river_sun_casters_terrain,
        "river-foliage-shadow" => river_foliage_shadow_terrain,
        "river-wide-foliage-shadow" => river_wide_foliage_shadow_terrain,
        "lake-waterline" | "lake-grazing-calm" | "lake-under-lamp" | "lake-crossing" => {
            calm_terrain_hook
        }
        "bend-downstream-calm" | "bend-channel-calm" | "bend-low-bank-calm" => calm_river_hook,
        _ => terrain_hook,
    })
    .autosave_minutes(0)
}

struct Bend {
    cameras: [(DVec3, DVec3); 3],
    river: River,
}

fn river_cameras(world: &World) -> Option<Bend> {
    let half = DVec2::new(world.half_x, world.half_z);
    let mut best = None;
    for (_, river) in world.river_courses_in(-half, half) {
        for points in river.points().windows(3) {
            let [a, b, c] = [points[0], points[1], points[2]].map(|p| p.position);
            let ab = DVec2::new(b.x - a.x, b.z - a.z);
            let bc = DVec2::new(c.x - b.x, c.z - b.z);
            let dot = ab.normalize().dot(bc.normalize());
            let width_change = (points[0].half_width - points[2].half_width).abs();
            if dot > 0.5
                || dot < -0.7
                || (points[0].half_width - points[1].half_width)
                    .abs()
                    .max(width_change)
                    < 0.05
            {
                continue;
            }
            let center = (a + 6.0 * b + c) / 8.0;
            let outer = (ab.normalize() - bc.normalize()).normalize();
            let side = DVec3::new(outer.x, 0.0, outer.y);
            let mut bank = center + side * (points[1].half_width + 5.0);
            bank.y = world.height_at(bank.x, bank.z) + 2.1;
            let above = center + side * 16.0 + DVec3::Y * 50.0;
            let upstream = ab.normalize();
            let downstream_eye = center + DVec3::new(-upstream.x, 0.577, -upstream.y) * 18.0;
            let grade = ((a.y - b.y).abs() / ab.length()).max((b.y - c.y).abs() / bc.length());
            let score = width_change.min(2.0) - grade * 30.0 + dot;
            if best.as_ref().is_none_or(|(s, _)| score > *s) {
                best = Some((
                    score,
                    Bend {
                        cameras: [(bank, center), (above, center), (downstream_eye, center)],
                        river: river.clone(),
                    },
                ));
            }
        }
    }
    best.map(|(_, views)| views)
}

fn lake_cameras(world: &World) -> Option<[(DVec3, DVec3); 3]> {
    let (id, lake) = world
        .lakes
        .iter()
        .enumerate()
        .max_by_key(|(_, l)| l.cells)?;
    let id = u32::try_from(id).ok()? + 1;
    let deepest = world
        .lake
        .iter()
        .enumerate()
        .filter(|&(_, &l)| l == id)
        .min_by(|&(a, _), &(b, _)| world.height[a].total_cmp(&world.height[b]))?
        .0;
    let (x, z) = world.cell_centre(deepest);
    let level = f64::from(lake.level);
    let center = DVec3::new(x, level, z);
    for direction in [DVec3::X, DVec3::Z, DVec3::NEG_X, DVec3::NEG_Z] {
        let Some(shore) = (1..=256)
            .map(|d| center + direction * f64::from(d))
            .find(|p| world.height_at(p.x, p.z) > level + 0.05)
        else {
            continue;
        };
        let mut eye = shore + direction * 7.0;
        eye.y = world.height_at(eye.x, eye.z) + 2.4;
        if (level + 2.0..level + 9.0).contains(&eye.y) {
            let ground = world.height_at(x, z);
            let under = DVec3::new(x, (level + ground) * 0.5, z);
            let bed = DVec3::new(x, ground + (level - ground).min(2.0) * 0.4, z);
            return Some([
                (eye, shore - direction * 11.0),
                (under, under + direction + DVec3::Y * 1.5),
                (bed, bed + direction * 6.0 - DVec3::Y),
            ]);
        }
    }
    None
}

/// First frame, with the same camera used in the capture and profile runs.
pub fn snapshot(shot: usize) -> anyhow::Result<Snapshot> {
    snapshot_at(shot, 0)
}

/// One sampled tick of the fixed or moving camera paths.
pub fn snapshot_at(shot: usize, tick: u64) -> anyhow::Result<Snapshot> {
    let mut frame = base_snapshot(shot)?;
    sample_camera(shot, tick, &mut frame);
    frame.tick = Tick(tick);
    Ok(frame)
}

fn sample_camera(shot: usize, tick: u64, frame: &mut Snapshot) {
    let Some(name) = FRAMES.get(shot).filter(|name| crossing(name)) else {
        return;
    };
    let phase = DVec2::from_angle((tick % 60) as f64 * std::f64::consts::TAU / 60.0);
    let eye = &mut frame.camera.pos;
    if *name == "ocean-crossing" {
        eye.y += WaterWaves::OCEAN.displacement(eye.xz(), tick as f64, 0.0, 0.0);
    }
    eye.y += -0.11 * phase.x + 0.016 * phase.y;
}

fn base_snapshot(shot: usize) -> anyhow::Result<Snapshot> {
    match FRAMES[shot] {
        "river-seam" => return Ok(seam_snapshot(0.0)),
        "river-seam-yaw-left" => return Ok(seam_snapshot(0.15)),
        "river-seam-yaw-right" => return Ok(seam_snapshot(-0.15)),
        "below-sea-bend" => return Ok(below_sea_snapshot(false, false)),
        "below-sea-basin" => return Ok(below_sea_snapshot(true, false)),
        "below-sea-under" => return Ok(below_sea_snapshot(false, true)),
        "river-bed-shadow" => return Ok(river_bed_shadow_snapshot()),
        "river-sun-casters" => return Ok(river_sun_casters_snapshot()),
        "river-foliage-shadow" => return Ok(foliage_shadow::snapshot(false)),
        "river-wide-foliage-shadow" => return Ok(foliage_shadow::snapshot(true)),
        "river-snell-bank" => return Ok(snell_bank_snapshot()),
        _ => {}
    }
    let world = world();
    let spots = walk::Spots::find(world);
    let assets = crate::assets::asset_set();
    let mut frame = walk::snapshot(&assets, world, &walk::shots(&spots)[1]);
    if shot < 2 || matches!(shot, 8..=10 | 13..=15 | 17 | 24..=26) {
        let Bend { cameras, river } = river_cameras(world).ok_or_else(|| {
            anyhow::anyhow!("no wide, changing 60 degree bend in the water fixture")
        })?;
        let (mut eye, mut target) = cameras[match shot {
            0 | 9 | 14 | 15 | 24..=26 => 0,
            1 => 1,
            _ => 2,
        }];
        if matches!(shot, 24 | 25) {
            let out = DVec3::new(eye.x - target.x, 0.0, eye.z - target.z).normalize();
            let across = out.cross(DVec3::Y);
            let (bank, feet) = (0_i32..=48)
                .flat_map(|i| [i, -i])
                .flat_map(|i| {
                    (1..=128).map(move |j| {
                        target + across * (f64::from(i) * 0.5) + out * (f64::from(j) * 0.25)
                    })
                })
                .find_map(|p| {
                    let (level, _) = river.over(p.xz())?;
                    let ground = world.height_at(p.x, p.z);
                    let wet = p - out * 0.75;
                    let (wet_level, _) = river.over(wet.xz())?;
                    let bank = p + out * 2.0 - across * 0.7;
                    let bank_ground = world.height_at(bank.x, bank.z);
                    ((0.02..0.18).contains(&(ground - level))
                        && (0.05..0.35).contains(&(bank_ground - level))
                        && wet_level > world.height_at(wet.x, wet.z) + 0.04)
                        .then_some((
                            DVec3::new(bank.x, level + 1.0, bank.z),
                            DVec3::new(p.x, ground, p.z),
                        ))
                })
                .ok_or_else(|| anyhow::anyhow!("no gently sloping bank beside the bend"))?;
            let mut figure_shot = walk::shots(&spots).remove(0);
            figure_shot.hour = 12.0;
            frame = walk::snapshot(&assets, world, &figure_shot);
            eye = bank;
            target = eye - out - DVec3::Y / 3.0_f64.sqrt();
            frame.instances[0].pos = feet;
            frame.instances[0].rot = DQuat::from_rotation_y(walk::look_at(feet, feet - out).yaw);
        } else if matches!(shot, 9 | 14) {
            let out = DVec3::new(eye.x - target.x, 0.0, eye.z - target.z).normalize();
            let clearance = if shot == 14 { 1.2 } else { 0.025 };
            let feet = (1..=128)
                .map(|i| target + out * (f64::from(i) * 0.25))
                .find(|p| {
                    let level = river
                        .over(DVec2::new(p.x, p.z))
                        .map_or(target.y, |(y, _)| y);
                    world.height_at(p.x, p.z) > level + clearance
                })
                .ok_or_else(|| anyhow::anyhow!("no dry bank beside the bend"))?;
            let feet = DVec3::new(feet.x, world.height_at(feet.x, feet.z), feet.z);
            let across = out.cross(DVec3::Y);
            let mut figure_shot = walk::shots(&spots).remove(0);
            figure_shot.hour = 12.0;
            frame = walk::snapshot(&assets, world, &figure_shot);
            eye = feet + out * 4.0 - across * if shot == 14 { 0.9 } else { 2.0 };
            eye.y = world.height_at(eye.x, eye.z) + 2.5;
            target = eye
                - out * 8.0
                - DVec3::Y
                    * if shot == 14 {
                        0.8
                    } else {
                        8.0 / 3.0_f64.sqrt()
                    };
            let figure = &mut frame.instances[0];
            figure.pos = feet;
            figure.rot = DQuat::from_rotation_y(walk::look_at(feet, feet - out).yaw);
        } else if matches!(shot, 15 | 26) {
            let out = DVec3::new(eye.x - target.x, 0.0, eye.z - target.z).normalize();
            let (feet, level) = (1..=192)
                .rev()
                .find_map(|i| {
                    let p = target + out * (f64::from(i) / 8.0);
                    let (level, _) = river.over(p.xz())?;
                    let ground = world.height_at(p.x, p.z);
                    (0.12..0.29)
                        .contains(&(level - ground))
                        .then_some((DVec3::new(p.x, ground, p.z), level))
                })
                .ok_or_else(|| anyhow::anyhow!("no shallows beside the bend"))?;
            let mut figure_shot = walk::shots(&spots).remove(0);
            figure_shot.hour = 12.0;
            frame = walk::snapshot(&assets, world, &figure_shot);
            eye = feet + out * 5.0 - out.cross(DVec3::Y) * 1.25;
            eye.y = (world.height_at(eye.x, eye.z) + 1.15).max(level + 1.25);
            let drop = if shot == 26 {
                20.0 * oxel_core::libm::tan(3.0_f64.to_radians())
            } else {
                1.9
            };
            target = eye - out * 20.0 - DVec3::Y * drop;
            frame.instances[0].pos = feet;
            frame.instances[0].rot = DQuat::from_rotation_y(walk::look_at(feet, eye).yaw);
        } else if matches!(shot, 10 | 17) {
            eye.y = target.y.max(world.height_at(eye.x, eye.z)) + 7.0;
        }
        frame.camera = walk::look_at(eye, target);
    } else if let Some(lake_shot) = [2, 4, 5].into_iter().position(|index| index == shot) {
        let cameras = lake_cameras(world)
            .ok_or_else(|| anyhow::anyhow!("no lake bank in the water fixture"))?;
        let (eye, target) = cameras[lake_shot];
        frame.camera = walk::look_at(eye, target);
    } else if matches!(shot, 6 | 7 | 20..=22 | 27 | 28 | 32..=35) {
        let level = |id| f64::from(world.lakes[id as usize - 1].level);
        let (cell, &lake) = world
            .lake
            .iter()
            .enumerate()
            .filter(|&(_, &id)| id != 0)
            .max_by(|&(a, &id_a), &(b, &id_b)| {
                (level(id_a) - f64::from(world.height[a]))
                    .total_cmp(&(level(id_b) - f64::from(world.height[b])))
            })
            .ok_or_else(|| anyhow::anyhow!("no deep lake in the water fixture"))?;
        let (x, z) = world.cell_centre(cell);
        let center = DVec3::new(x, level(lake), z);
        // Frame a submerged shelf, shallow enough for the lamp to light the
        // bed and deep enough for the grazing camera and figure.
        let shallow = || {
            (0..360).find_map(|degrees| {
                let theta = f64::from(degrees).to_radians();
                let radial = DVec3::new(
                    oxel_core::libm::cos(theta),
                    0.0,
                    oxel_core::libm::sin(theta),
                );
                let p = (1..=384)
                    .map(|d| center + radial * (f64::from(d) * 0.5))
                    .find(|q| (1.30..=1.70).contains(&(q.y - world.height_at(q.x, q.z))))?;
                let radius = DVec2::splat(12.0);
                if !world
                    .river_courses_in(p.xz() - radius, p.xz() + radius)
                    .is_empty()
                {
                    return None;
                }
                [DVec3::X, DVec3::Z, DVec3::NEG_X, DVec3::NEG_Z]
                    .into_iter()
                    .find(|d| {
                        [p, p + *d * 3.0]
                            .into_iter()
                            .all(|q| (1.30..=1.70).contains(&(q.y - world.height_at(q.x, q.z))))
                    })
                    .map(|d| (p, d))
            })
        };
        let deep = || {
            [DVec3::X, DVec3::Z, DVec3::NEG_X, DVec3::NEG_Z]
                .into_iter()
                .find_map(|shoreward| {
                    let direction = DVec3::Y.cross(shoreward);
                    (1..=192)
                        .map(|d| center + shoreward * f64::from(d))
                        .find(|&p| {
                            [p, p + direction * 3.0]
                                .into_iter()
                                .all(|q| (2.8..=3.6).contains(&(q.y - world.height_at(q.x, q.z))))
                        })
                        .map(|eye| (eye, direction))
                })
        };
        let (surface, direction) = (if shot == 32 {
            shallow()
        } else if shot == 35 {
            Some((center, DVec3::NEG_X))
        } else {
            deep()
        })
        .ok_or_else(|| anyhow::anyhow!("no submerged shelf in the water fixture"))?;
        let depth = match shot {
            7 | 32 => 0.08,
            20 => 1.1,
            21 | 27 => 0.085,
            22 => 0.0,
            28 => 0.9,
            33..=35 => [1.0, 3.0, 6.0][shot - 33] * oxel_core::libm::sin(40.0_f64.to_radians()),
            _ => 1.5,
        };
        let rise = match shot {
            6 => 0.10,
            20 => 1.0 / 3.0_f64.sqrt(),
            28 | 33..=35 => oxel_core::libm::tan(40.0_f64.to_radians()),
            _ => 0.0,
        };
        let eye = surface - DVec3::Y * depth;
        let forward = direction + DVec3::Y * rise;
        let mut swimmer = walk::shots(&spots).remove(0);
        swimmer.hour = 12.0;
        frame = walk::snapshot(&assets, world, &swimmer);
        frame.camera = walk::look_at(eye, eye + forward);
        let figure = &mut frame.instances[0];
        let (ahead, feet, lamp_depth, lamp_side, color) = match shot {
            7 => (3.0, 1.70, 0.5, 1.15, [3.0, 2.4, 1.8]),
            20 => (3.0, 1.48, 0.8, 0.9, [3.0, 2.4, 1.8]),
            21 | 22 | 27 => (2.3, 1.48, 0.52, 0.55, [15.0, 10.0, 6.0]),
            28 => (1.1, 1.65, 0.52, 0.55, [15.0, 10.0, 6.0]),
            32 => (3.0, 1.48, 0.52, 0.55, [15.0, 10.0, 6.0]),
            33..=35 => (
                [1.0, 3.0, 6.0][shot - 33] * oxel_core::libm::cos(40.0_f64.to_radians()),
                1.65,
                0.52,
                0.55,
                [15.0, 10.0, 6.0],
            ),
            _ => (3.0, 2.5, 1.0, 1.15, [3.0, 2.4, 1.8]),
        };
        figure.pos = surface + direction * ahead - DVec3::Y * feet;
        figure.rot = DQuat::from_rotation_y(frame.camera.yaw);
        let side = direction.cross(DVec3::Y);
        frame.lights.push(PointLight {
            key: EntityKey(101),
            pos: surface + direction * (ahead + 0.2) + side * lamp_side - DVec3::Y * lamp_depth,
            color,
            radius: 6.0,
            shadows: true,
        });
    } else if matches!(shot, 12 | 16 | 18 | 19) {
        let [(bank, shore), ..] = lake_cameras(world)
            .ok_or_else(|| anyhow::anyhow!("no lake bank in the water fixture"))?;
        let ahead = DVec3::new(shore.x - bank.x, 0.0, shore.z - bank.z).normalize();
        let mut eye = shore + DVec3::Y * 1.4 - ahead * 5.0;
        let mut drop = 1.2 / 22.0;
        if matches!(shot, 18 | 19) {
            let feet = (0..=64)
                .map(|i| shore - ahead * (f64::from(i) * 0.25))
                .find(|p| world.height_at(p.x, p.z) > shore.y + 0.025)
                .ok_or_else(|| anyhow::anyhow!("no shallow bank beside the lake"))?;
            let feet = DVec3::new(feet.x, world.height_at(feet.x, feet.z), feet.z);
            if shot == 18 {
                let mut figure_shot = walk::shots(&spots).remove(0);
                figure_shot.hour = 12.0;
                frame = walk::snapshot(&assets, world, &figure_shot);
                eye = feet - ahead * 2.4 + ahead.cross(DVec3::Y) * 0.55;
                eye.y = (shore.y + 1.25).max(world.height_at(eye.x, eye.z) + 1.0);
                frame.instances[0].pos = feet;
                frame.instances[0].rot = DQuat::from_rotation_y(walk::look_at(feet, eye).yaw);
                drop = 1.0 / 3.0_f64.sqrt();
            } else {
                eye = feet - ahead * 10.0;
                eye.y = world.height_at(eye.x, eye.z) + 2.2;
                // Tangent of the fixed 20° viewing angle.
                drop = 0.363_970_234_266_202_34;
            }
        }
        frame.camera = walk::look_at(eye, eye + ahead - DVec3::Y * drop);
    } else if shot == 11 {
        frame.camera.pitch = -6.0_f64.to_radians();
    } else {
        let ahead = frame.camera.rotation() * DVec3::NEG_Z;
        frame.camera.pos += DVec3::new(ahead.x, 0.0, ahead.z).normalize() * 70.0;
        if shot == 23 {
            frame.camera.pos.y = world.recipe.sea_level_m;
            frame.camera.pitch = 0.0;
        } else {
            frame.camera.pos.y = world.recipe.sea_level_m + 3.8;
            frame.camera.pitch = -6.0_f64.to_radians();
        }
    }
    Ok(frame)
}

struct SnellBank;

const SNELL_WATER: f64 = 0.385;
const SNELL_BED: f64 = SNELL_WATER - 1.54;

fn snell_bank_rise(x: f64, z: f64) -> f64 {
    (0.42 * (-x - 7.2 - 0.45 * z)).clamp(0.0, 2.9)
}

impl TerrainField for SnellBank {
    fn bounds(&self) -> ([f64; 2], [f64; 2]) {
        ([-64.0; 2], [64.0; 2])
    }

    fn sea_level(&self) -> Option<f64> {
        None
    }

    fn ocean_domain(&self) -> Option<oxel_render::terrain::OceanDomain> {
        None
    }

    fn sea_look(&self) -> WaterLook {
        WaterLook::default()
    }

    fn water_geometry(&self) -> Option<WaterScene> {
        Some(WaterScene {
            water: Water {
                bodies: vec![WaterBody::River(River::straight(
                    DVec3::new(0.0, SNELL_WATER + 0.015, 15.0),
                    DVec3::new(0.0, SNELL_WATER - 0.040, -40.0),
                    16.0,
                    1.0,
                ))],
            },
            looks: vec![WaterLook {
                waves: Some(WaterWaves::RIVER),
                ..Default::default()
            }],
        })
    }

    fn foliage(&self, cx: i32, cz: i32) -> Vec<oxel_render::foliage::Plant> {
        use crate::assets::model;
        use oxel_render::foliage::Plant;
        if (cx, cz) != (-1, -1) {
            return Vec::new();
        }
        (0_u32..6)
            .map(|i| {
                let z = -8.0 - f64::from(i) * 1.9;
                let x = -13.3 - 0.45 * z;
                Plant {
                    key: EntityKey(1020 + u64::from(i)),
                    pos: DVec3::new(x, SNELL_BED + snell_bank_rise(x, z), z),
                    yaw: f64::from(i) * 0.9,
                    tilt: oxel_core::glam::DQuat::IDENTITY,
                    scale: 0.7,
                    near: model::FOLIAGE_TREE_NEAR,
                    mid: model::FOLIAGE_TREE_MID,
                    impostors: [
                        model::FOLIAGE_TREE_VIEW0,
                        model::FOLIAGE_TREE_VIEW1,
                        model::FOLIAGE_TREE_VIEW2,
                        model::FOLIAGE_TREE_VIEW3,
                        model::FOLIAGE_TREE_VIEW4,
                        model::FOLIAGE_TREE_VIEW5,
                        model::FOLIAGE_TREE_VIEW6,
                        model::FOLIAGE_TREE_VIEW7,
                    ],
                    range: 64.0,
                    near_range: 0.0,
                    casts_shadow: true,
                }
            })
            .collect()
    }

    fn sample(&self, origin: [f64; 2], spacing: f64, side: usize) -> TerrainSamples {
        let mut samples = TerrainSamples {
            side,
            heights: Vec::with_capacity(side * side),
            normals: Vec::with_capacity(side * side),
            weights: Vec::with_capacity(side * side),
            water: vec![f32::NAN; side * side],
        };
        for j in 0..side {
            for i in 0..side {
                let x = origin[0] + i as f64 * spacing;
                let z = origin[1] + j as f64 * spacing;
                let rise = snell_bank_rise(x, z);
                samples.heights.push((SNELL_BED + rise) as f32);
                let normal = if rise > 0.0 && rise < 2.9 {
                    DVec3::new(0.42, 1.0, 0.42 * 0.45).normalize()
                } else {
                    DVec3::Y
                };
                samples.normals.push(normal.as_vec3().to_array());
                let mut weights = [0; oxel_render::TERRAIN_MATERIALS];
                weights[if rise >= 2.0 { 0 } else { 3 }] = 255;
                samples.weights.push(weights);
            }
        }
        samples
    }
}

fn snell_bank_terrain() -> Terrain {
    Terrain {
        field: Arc::new(SnellBank),
        materials: walk::MATERIALS,
        view_distance: 64.0,
    }
}

fn snell_bank_snapshot() -> Snapshot {
    let shot = walk::Shot {
        name: "river-snell-bank",
        hour: 12.0,
        view: walk::View::Third {
            at: [0.0, -1.6],
            toward: [0.0, -2.6],
        },
    };
    let mut frame = walk::snapshot(&crate::assets::asset_set(), world(), &shot);
    frame.instances[0].pos = DVec3::new(0.0, SNELL_BED, -1.6);
    let eye = DVec3::new(0.0, SNELL_WATER - 1.35, 0.0);
    frame.camera = walk::look_at(eye, eye + DVec3::NEG_Z);
    frame.camera.pitch = 0.7;
    frame.camera.vfov = 60.0_f64.to_radians();
    frame
}

fn below_sea_snapshot(basin: bool, submerged: bool) -> Snapshot {
    let world = below_sea_world();
    let (center, downstream) = below_sea_reach(world);
    let left = DVec3::Y.cross(downstream);
    let shot = walk::Shot {
        name: "below-sea",
        hour: 10.0,
        view: walk::View::Third {
            at: center.xz().to_array(),
            toward: (center + downstream).xz().to_array(),
        },
    };
    let mut frame = walk::snapshot(&crate::assets::asset_set(), world, &shot);
    let feet = center + downstream * 3.3;
    let ground = world.height_at(feet.x, feet.z);
    frame.instances[0].pos = DVec3::new(feet.x, ground, feet.z);
    let (eye, target) = if basin {
        frame.instances.clear();
        let floor = DVec3::new(BASIN.x, -1.6, BASIN.y);
        (floor + DVec3::new(0.0, 6.0, 13.0), floor)
    } else if submerged {
        let eye = center - DVec3::Y * 0.065;
        frame.lights.push(PointLight {
            key: EntityKey(101),
            pos: eye + 0.9 * left + 1.8 * downstream - 0.25 * DVec3::Y,
            color: [10.0, 8.5, 7.0],
            radius: 6.0,
            shadows: true,
        });
        (eye, eye + downstream)
    } else {
        (
            center - downstream * 3.0 + 3.6 * DVec3::Y,
            center + downstream * 10.0,
        )
    };
    frame.camera = walk::look_at(eye, target);
    frame.instances.iter_mut().for_each(|instance| {
        instance.rot = DQuat::from_rotation_y(frame.camera.yaw);
    });
    if let Some(sky) = &mut frame.environment.sky {
        sky.sun = (-downstream + left * 0.4 + DVec3::Y * 0.35).normalize();
        sky.moon = -sky.sun;
    }
    frame
}

fn river_bed_shadow_snapshot() -> Snapshot {
    let world = below_sea_world();
    let (center, downstream) = below_sea_reach(world);
    let at = center - downstream * 2.0;
    let feet = DVec3::new(at.x, SHADOW_BED_HEIGHT, at.z);
    let shot = walk::Shot {
        name: "river-bed-shadow",
        hour: 11.0,
        view: walk::View::Third {
            at: at.xz().to_array(),
            toward: (at + downstream).xz().to_array(),
        },
    };
    let mut frame = walk::snapshot(&crate::assets::asset_set(), world, &shot);
    let mut camera = walk::look_at(feet, feet + downstream);
    camera.pitch = -0.52;
    camera.pos = feet + 1.5 * DVec3::Y - 3.0 * (camera.rotation() * DVec3::NEG_Z);
    frame.camera = camera;
    frame.instances[0].pos = feet;
    frame.instances[0].rot = DQuat::from_rotation_y(camera.yaw);
    if let Some(sky) = &mut frame.environment.sky {
        let left = DVec3::Y.cross(downstream);
        sky.sun = (-downstream * 0.55 + left * 0.45 + DVec3::Y * 0.8).normalize();
        sky.moon = -sky.sun;
    }
    frame
}

fn river_sun_casters_snapshot() -> Snapshot {
    use oxel_core::{Instance, InstanceFlags};

    let mut frame = river_bed_shadow_snapshot();
    let (center, _) = below_sea_reach(below_sea_world());
    frame.instances.push(Instance {
        key: EntityKey(1001),
        model: crate::assets::model::CRATE,
        pos: DVec3::new(center.x, SHADOW_BED_HEIGHT + 0.15, center.z),
        rot: DQuat::from_rotation_y(frame.camera.yaw),
        scale: 1.6,
        flags: InstanceFlags::STATIC | InstanceFlags::CASTS_SHADOW | InstanceFlags::SHADOW_ONLY,
        fade: 0,
        skinned: None,
    });
    frame.lights.push(PointLight {
        key: EntityKey(1003),
        pos: DVec3::new(center.x, 1.5, center.z),
        radius: 6.0,
        color: [2.0, 1.75, 1.0],
        shadows: true,
    });
    frame
}

fn seam_snapshot(yaw_offset: f64) -> Snapshot {
    // This reach in the seeded terrain is inland and spans a 64 m column edge.
    let world = seam_world();
    let at = DVec2::new(-633.936_269_970_680_4, 1_118.833_445_105_280_4);
    let heading = DVec2::new(-0.974_005_169_057_760_4, -0.226_525_783_629_068_86);
    let feet = DVec3::new(at.x, world.height_at(at.x, at.y), at.y);
    let ahead = DVec3::new(heading.x, 0.0, heading.y);
    let shot = walk::Shot {
        name: "river-seam",
        hour: 11.0,
        view: walk::View::Third {
            at: at.to_array(),
            toward: (at + heading).to_array(),
        },
    };
    let mut frame = walk::snapshot(&crate::assets::asset_set(), world, &shot);
    let right = ahead.cross(DVec3::Y);
    let mut camera = walk::look_at(feet, feet + ahead);
    camera.pitch = -0.52;
    camera.vfov = 1.047;
    let pivot = feet + 1.5 * DVec3::Y;
    camera.pos = pivot - 3.0 * (camera.rotation() * DVec3::NEG_Z);
    frame.camera = camera;
    frame.instances[0].pos = feet;
    frame.instances[0].rot = DQuat::from_rotation_y(camera.yaw);
    frame.camera.yaw += yaw_offset;
    frame.lights.push(PointLight {
        key: EntityKey(101),
        pos: feet + 0.35 * right + 0.3 * ahead + 0.95 * DVec3::Y,
        color: [10.0, 8.5, 7.0],
        radius: 6.0,
        shadows: true,
    });
    frame
}

/// A prescribed camera with advancing simulation time for capture and timing.
pub struct Fixed<const SHOT: usize = 0> {
    shot: usize,
    frame: Snapshot,
}

impl<const SHOT: usize> Fixed<SHOT> {
    fn at(shot: usize) -> anyhow::Result<Self> {
        Ok(Self {
            shot,
            frame: base_snapshot(shot)?,
        })
    }
}

impl<const SHOT: usize> Game for Fixed<SHOT> {
    const WEATHER: bool = true;
    type Action = Act;
    type Chunk = ();

    fn chunk_source() -> Box<dyn ChunkSource<()>> {
        Box::new(NoChunks)
    }
    fn start_chunks() -> Vec<ChunkCoord> {
        Vec::new()
    }
    fn required_chunks(&self, _: &Sim, _: &mut Vec<ChunkCoord>) {}
    fn new(_: &mut Sim, _: &ChunkView<'_, ()>) -> anyhow::Result<Self> {
        Self::at(SHOT)
    }
    fn new_in_scene(_: &mut Sim, _: &ChunkView<'_, ()>, scene: &str) -> anyhow::Result<Self> {
        let shot = FRAMES
            .iter()
            .position(|&name| name == scene)
            .ok_or_else(|| anyhow::anyhow!("unknown water frame {scene:?}"))?;
        Self::at(shot)
    }
    fn tick(
        &mut self,
        _: &mut Sim,
        _: &ChunkView<'_, ()>,
        _: &InputFrame<Act>,
    ) -> anyhow::Result<()> {
        Ok(())
    }
    fn extract(&self, sim: &Sim, out: &mut Snapshot) {
        out.clone_from(&self.frame);
        sample_camera(self.shot, sim.tick.0, out);
    }
    fn dump(&self, _: &Sim, _: &mut Dump) -> Result<(), DumpError> {
        Ok(())
    }
}
