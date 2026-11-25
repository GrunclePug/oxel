//! An off-camera west-bank tree row whose shadow crosses a column join.

use super::*;
use crate::assets::model;
use oxel_asset::{AssetSet, MeshData, ModelId};
use oxel_core::chunk::CHUNK_SIZE;
use oxel_core::snapshot::Sky;
use oxel_core::water::{RiverPoint, Water, WaterBody, WaterScene};
use oxel_core::{CameraState, Environment};
use oxel_render::foliage::Plant;
use oxel_render::terrain::{OceanDomain, TERRAIN_MATERIALS};

struct Bank {
    canopy: Option<ModelId>,
}

fn canopy_id(assets: &AssetSet) -> ModelId {
    ModelId(u32::try_from(assets.models.len()).expect("demo models fit u32"))
}

pub(super) fn wide_assets() -> AssetSet {
    let mut assets = crate::assets::asset_set();
    // Keep the fixture mesh out of the shared model IDs and use a continuous
    // silhouette so the measured step comes from residency.
    let mut mesh = MeshData::cuboid([230.0, 0.25, 28.0], [0.20, 0.33, 0.14]);
    for vertex in &mut mesh.vertices {
        vertex.pos[0] += 120.0;
        vertex.pos[1] += 42.0;
    }
    assets
        .models
        .extend(AssetSet::from_meshes(vec![mesh], Vec::new()).models);
    assets
}

impl TerrainField for Bank {
    fn bounds(&self) -> ([f64; 2], [f64; 2]) {
        (
            [
                if self.canopy.is_some() {
                    -640.0
                } else {
                    -128.0
                },
                -128.0,
            ],
            [192.0; 2],
        )
    }

    fn foliage(&self, cx: i32, cz: i32) -> Vec<Plant> {
        if let Some(canopy) = self.canopy {
            let (x, z) = match (cx, cz) {
                (-7, 0) => (-447.0, 50.0),
                // This column is past the draw ring and inside the worker lead.
                // Its crown reaches back into the receiver's light-space volume.
                (-9, 1) => (-513.0, 78.0),
                _ => return Vec::new(),
            };
            return vec![Plant {
                key: EntityKey(2000 + u64::try_from(cz).expect("two fixture columns")),
                pos: DVec3::new(x, 0.8, z),
                yaw: 0.0,
                tilt: oxel_core::glam::DQuat::IDENTITY,
                scale: 1.0,
                near: canopy,
                mid: canopy,
                impostors: [canopy; 8],
                range: 800.0,
                near_range: 0.0,
                casts_shadow: true,
            }];
        }
        (0..36_u32)
            .filter_map(|i| {
                let x = -37.0 + f64::from(i % 3) * 0.9;
                let z = 18.5 + f64::from(i) * 2.6;
                if (cx, cz)
                    != (
                        (x / CHUNK_SIZE).floor() as i32,
                        (z / CHUNK_SIZE).floor() as i32,
                    )
                {
                    return None;
                }
                Some(Plant {
                    key: EntityKey(2000 + u64::from(i)),
                    pos: DVec3::new(x, 0.8, z),
                    yaw: f64::from(i) * 2.4,
                    tilt: oxel_core::glam::DQuat::IDENTITY,
                    scale: 2.0,
                    near: model::FOLIAGE_TREE_NEAR,
                    mid: model::FOLIAGE_TREE_MID,
                    impostors: [model::FOLIAGE_TREE_VIEW0; 8],
                    range: 112.0,
                    near_range: 0.0,
                    casts_shadow: true,
                })
            })
            .collect()
    }

    fn sea_level(&self) -> Option<f64> {
        Some(0.0)
    }

    fn ocean_domain(&self) -> Option<OceanDomain> {
        Some(OceanDomain {
            origin: [-128.0; 2],
            spacing: 320.0,
            size: [1, 1],
            offset: 0.0,
            cells: vec![0],
        })
    }

    fn sea_look(&self) -> WaterLook {
        WaterLook::default()
    }

    fn water_geometry(&self) -> Option<WaterScene> {
        Some(WaterScene {
            water: Water {
                bodies: vec![WaterBody::River(River::new(
                    [-128.0, 192.0]
                        .map(|z| RiverPoint {
                            position: DVec3::new(0.0, 0.38, z),
                            half_width: 9.0,
                        })
                        .to_vec(),
                    0.5,
                ))],
            },
            looks: vec![WaterLook {
                waves: Some(WaterWaves {
                    amplitude: 0.0,
                    ..WaterWaves::RIVER
                }),
                ..Default::default()
            }],
        })
    }

    fn sample(&self, origin: [f64; 2], spacing: f64, side: usize) -> TerrainSamples {
        let mut weights = [0; TERRAIN_MATERIALS];
        weights[0] = 255;
        let row: Vec<_> = (0..side)
            .map(|i| {
                let x = (origin[0] + i as f64 * spacing).abs();
                let bank = ((x - 6.0) / 4.0).clamp(0.0, 1.0);
                let height = SHADOW_BED_HEIGHT + (0.8 - SHADOW_BED_HEIGHT) * bank;
                let water = if x < 9.0 { 0.38 } else { f32::NAN };
                (height as f32, water)
            })
            .collect();
        TerrainSamples {
            side,
            heights: row
                .iter()
                .map(|&(h, _)| h)
                .cycle()
                .take(side * side)
                .collect(),
            normals: vec![[0.0, 1.0, 0.0]; side * side],
            weights: vec![weights; side * side],
            water: row
                .iter()
                .map(|&(_, w)| w)
                .cycle()
                .take(side * side)
                .collect(),
        }
    }
}

pub(super) fn terrain(wide: bool) -> Terrain {
    Terrain {
        field: Arc::new(Bank {
            canopy: wide.then(|| canopy_id(&crate::assets::asset_set())),
        }),
        materials: walk::MATERIALS,
        view_distance: 160.0,
    }
}

pub(super) fn snapshot(wide: bool) -> Snapshot {
    let sun = DVec3::new(-1.0, if wide { 0.115 } else { 0.2 }, 0.0).normalize();
    Snapshot {
        camera: CameraState {
            pos: DVec3::new(1.0, 9.5, 42.0),
            yaw: std::f64::consts::PI,
            pitch: -0.41,
            ..Default::default()
        },
        environment: Environment {
            sky: Some(Sky {
                hour: 16.0,
                sun,
                moon: -sun,
                pole: DVec3::Y,
                illuminance: 32.0,
                haze: 1.0,
                daylight: 1.0,
            }),
            ..Default::default()
        },
        ..Default::default()
    }
}
