//! Seeded, stratified foliage placement in half-open 64 metre columns.

use oxel_core::glam::DVec3;

use crate::noise::{hash2, mix, signed_unit};
use crate::{Biome, WaterKind, World};

/// The three foliage layers, each scattered on its own lattice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Canopy trees.
    Tree,
    /// Understorey bushes.
    Shrub,
    /// Ground cover.
    Grass,
}

/// One immutable placement, independent of loading order and rendering.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plant {
    /// Stable seed for visual variation.
    pub seed: u64,
    /// Vegetation layer.
    pub kind: Kind,
    /// Ground contact point, in metres.
    pub pos: DVec3,
    /// Rotation around +Y, in radians.
    pub yaw: f64,
    /// Uniform size multiplier.
    pub scale: f32,
}

fn density(biome: Biome, moisture: f32) -> [f64; 3] {
    let wet = f64::from(moisture.clamp(0.0, 1.0));
    match biome {
        Biome::Forest => [0.45 + 0.45 * wet, 0.35, 0.35],
        Biome::Grassland => [0.02 + 0.06 * wet, 0.12, 0.85],
        Biome::Steppe => [0.0, 0.12, 0.3],
        Biome::Wetland => [0.08, 0.3, 0.65],
        Biome::Alpine => [0.0, 0.04, 0.08],
        _ => [0.0; 3],
    }
}

impl World {
    /// Scatters plants from biome, moisture and fine ground masks. Candidates
    /// occupy the middle half of disjoint cells, giving a minimum separation
    /// of half a cell even at chunk boundaries. Wet ground, steep faces,
    /// settlement pads and roads are excluded. No mutable RNG is consumed.
    pub fn foliage(&self, cx: i32, cz: i32) -> Vec<Plant> {
        let mut out = Vec::new();
        for (layer, kind, cells) in [
            (0, Kind::Tree, 8),
            (1, Kind::Shrub, 16),
            (2, Kind::Grass, 32),
        ] {
            let spacing = 64.0 / f64::from(cells);
            for z in 0..cells {
                for x in 0..cells {
                    let gx = i64::from(cx) * i64::from(cells) + i64::from(x);
                    let gz = i64::from(cz) * i64::from(cells) + i64::from(z);
                    let seed = hash2(self.recipe.seed ^ layer, gx, gz);
                    let unit = |salt| (signed_unit(mix(seed ^ salt)) + 1.0) * 0.5;
                    let px = (gx as f64 + 0.25 + unit(1) * 0.5) * spacing;
                    let pz = (gz as f64 + 0.25 + unit(2) * 0.5) * spacing;
                    let Some(i) = self.cell_at(px, pz) else {
                        continue;
                    };
                    if unit(3) >= density(self.biome[i], self.moisture[i])[layer as usize] {
                        continue;
                    }
                    if !self
                        .sites_in(px - 2.0, pz - 2.0, px + 2.0, pz + 2.0)
                        .is_empty()
                    {
                        continue;
                    }
                    let p = self.patch(px, pz, 1.0, 2);
                    if p.water[0] != WaterKind::None
                        || p.normals[0][1] < 0.8
                        || p.road_masks[0].iter().any(|&v| v > 0)
                    {
                        continue;
                    }
                    out.push(Plant {
                        seed,
                        kind,
                        pos: DVec3::new(px, f64::from(p.heights[0]), pz),
                        yaw: unit(4) * std::f64::consts::TAU,
                        scale: (0.8 + unit(5) * 0.4) as f32,
                    });
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_are_repeatable_in_any_order_and_keep_their_roots_dry() {
        let recipe = crate::Recipe::parse(include_str!("../recipes/small.ron")).unwrap();
        let world = World::generate(&recipe, 1);
        let mut found = 0;
        let coords = [(-3, -3), (-2, -3), (-1, -3), (0, 0), (1, 0), (2, 0), (3, 0)];
        let expected: Vec<_> = coords.iter().map(|&(x, z)| world.foliage(x, z)).collect();
        std::thread::scope(|s| {
            let handles: Vec<_> = coords
                .iter()
                .rev()
                .map(|&(x, z)| {
                    let w = &world;
                    s.spawn(move || w.foliage(x, z))
                })
                .collect();
            for (h, e) in handles.into_iter().zip(expected.iter().rev()) {
                assert_eq!(&h.join().unwrap(), e);
            }
        });
        for (&(cx, cz), plants) in coords.iter().zip(expected) {
            for p in plants {
                found += 1;
                assert!(p.pos.x >= f64::from(cx) * 64.0 && p.pos.x < f64::from(cx + 1) * 64.0);
                assert!(p.pos.z >= f64::from(cz) * 64.0 && p.pos.z < f64::from(cz + 1) * 64.0);
                let ground = world.patch(p.pos.x, p.pos.z, 1.0, 2);
                assert_eq!(ground.water[0], WaterKind::None);
                assert_eq!(p.pos.y, f64::from(ground.heights[0]));
                assert_eq!(ground.road_masks[0], [0, 0]);
                assert!(ground.normals[0][1] >= 0.8);
            }
        }
        assert!(found > 0, "the fixture must exercise actual placement");
    }

    #[test]
    fn biome_and_moisture_control_the_layers() {
        assert!(density(Biome::Forest, 1.0)[0] > density(Biome::Forest, 0.0)[0]);
        assert!(density(Biome::Forest, 0.0)[0] > density(Biome::Grassland, 1.0)[0]);
        assert!(density(Biome::Grassland, 0.5)[2] > density(Biome::Forest, 0.5)[2]);
        assert_eq!(density(Biome::Alpine, 1.0)[0], 0.0);
        for b in [
            Biome::Ocean,
            Biome::Lake,
            Biome::Beach,
            Biome::Snow,
            Biome::Volcanic,
        ] {
            assert_eq!(density(b, 1.0), [0.0; 3]);
        }
    }

    #[test]
    fn actual_scatter_distributions_follow_the_masks_and_stream_into_chunks() {
        let recipe = crate::Recipe::parse(include_str!("../recipes/small.ron")).unwrap();
        let mut world = World::generate(&recipe, 1);
        assert_eq!(
            crate::TerrainChunk::build(&world, 0, 0).foliage,
            world.foliage(0, 0)
        );
        let count = |w: &World| {
            let mut counts = [0; 3];
            for cx in -2..=2 {
                for cz in -2..=2 {
                    for p in w.foliage(cx, cz) {
                        counts[match p.kind {
                            Kind::Tree => 0,
                            Kind::Shrub => 1,
                            Kind::Grass => 2,
                        }] += 1;
                    }
                }
            }
            counts
        };
        world.biome.fill(Biome::Forest);
        world.moisture.fill(1.0);
        let wet = count(&world);
        world.moisture.fill(0.0);
        let dry = count(&world);
        world.biome.fill(Biome::Grassland);
        let meadow = count(&world);
        assert!(
            wet[0] > dry[0] && dry[0] > meadow[0],
            "wet {wet:?}, dry {dry:?}, meadow {meadow:?}"
        );
        assert!(meadow[2] > wet[2]);
        world.biome.fill(Biome::Alpine);
        let alpine = count(&world);
        assert_eq!(alpine[0], 0);
        assert!(alpine[1] < dry[1]);
    }
}
