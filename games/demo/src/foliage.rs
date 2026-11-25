//! The generated island's vegetation assets and render field.
use crate::assets::model;
use oxel_app::WorldField;
use oxel_core::{EntityKey, glam::DVec3};
use oxel_render::{TerrainField, TerrainSamples, foliage::Plant};
use oxel_terrain::{World, foliage::Kind};
use std::sync::Arc;

pub struct Field(pub WorldField);

impl Field {
    pub fn new(world: &Arc<World>) -> Self {
        Self(crate::walk::water_field(world))
    }
}

impl TerrainField for Field {
    fn bounds(&self) -> ([f64; 2], [f64; 2]) {
        self.0.bounds()
    }
    fn sea_level(&self) -> Option<f64> {
        self.0.sea_level()
    }
    fn ocean_domain(&self) -> Option<oxel_render::terrain::OceanDomain> {
        self.0.ocean_domain()
    }
    fn sea_look(&self) -> oxel_core::water::WaterLook {
        self.0.sea_look()
    }
    fn water_geometry(&self) -> Option<oxel_core::water::WaterScene> {
        self.0.water_geometry()
    }
    fn sample(&self, origin: [f64; 2], spacing: f64, side: usize) -> TerrainSamples {
        self.0.sample(origin, spacing, side)
    }
    fn foliage(&self, cx: i32, cz: i32) -> Vec<Plant> {
        self.0
            .world()
            .foliage(cx, cz)
            .into_iter()
            .map(|p| {
                let (near, mid, impostors, range) = match p.kind {
                    Kind::Tree => (
                        model::FOLIAGE_TREE_NEAR,
                        model::FOLIAGE_TREE_MID,
                        [
                            model::FOLIAGE_TREE_VIEW0,
                            model::FOLIAGE_TREE_VIEW1,
                            model::FOLIAGE_TREE_VIEW2,
                            model::FOLIAGE_TREE_VIEW3,
                            model::FOLIAGE_TREE_VIEW4,
                            model::FOLIAGE_TREE_VIEW5,
                            model::FOLIAGE_TREE_VIEW6,
                            model::FOLIAGE_TREE_VIEW7,
                        ],
                        384.0,
                    ),
                    Kind::Shrub => (
                        model::FOLIAGE_SHRUB_NEAR,
                        model::FOLIAGE_SHRUB_MID,
                        [model::FOLIAGE_SHRUB_MID; 8],
                        96.0,
                    ),
                    Kind::Grass => (
                        model::FOLIAGE_GRASS_NEAR,
                        model::FOLIAGE_GRASS_MID,
                        [model::FOLIAGE_GRASS_MID; 8],
                        40.0,
                    ),
                };
                // The top two bits reserve foliage keys; the coordinate and cell
                // seed determine the remainder, independent of request order.
                Plant {
                    key: EntityKey((p.seed & ((1 << 60) - 1)) | (1 << 63)),
                    pos: DVec3::from_array(p.pos.to_array()),
                    yaw: p.yaw,
                    tilt: oxel_core::glam::DQuat::IDENTITY,
                    scale: p.scale,
                    near,
                    mid,
                    impostors,
                    range,
                    near_range: 0.0,
                    casts_shadow: true,
                }
            })
            .collect()
    }
}
