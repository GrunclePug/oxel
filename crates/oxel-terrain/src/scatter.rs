//! Simulation resource placement on a fixed eight-metre lattice.
use crate::noise::{hash2, mix, signed_unit};
use crate::{Biome, WaterKind, World};
use oxel_core::chunk::CellKey;
use oxel_core::glam::DVec3;

/// Per-kind placement settings supplied by the game.
pub struct Rule<K> {
    /// Stable resource kind.
    pub kind: K,
    /// Per-cell probability by biome. Absent biomes have zero density.
    pub density: Vec<(Biome, f64)>,
    /// Minimum upward normal component, in [0, 1].
    pub min_up: f32,
}

/// Immutable placement with stable identity and independent harvest seed.
#[derive(Clone, Debug, PartialEq)]
pub struct Placement<K> {
    /// Kind and global cell coordinates.
    pub key: CellKey<K>,
    /// Ground contact point.
    pub pos: DVec3,
    /// Seed derived from world, kind and cell.
    pub seed: u64,
}

/// Scatter from simulation-owned world data, in kind then z/x order.
/// Each 8 m cell belongs to its floor-divided 64 m chunk, including at negative
/// coordinates. Jitter stays inside that cell. Invalid tuning produces no nodes.
/// Each kind must have a distinct, stable numeric ID for its seed.
pub fn scatter<K: Copy + Ord + Into<u32>>(
    world: &World,
    cx: i32,
    cz: i32,
    rules: &[Rule<K>],
) -> Vec<Placement<K>> {
    let mut rules: Vec<_> = rules.iter().collect();
    rules.sort_by_key(|r| r.kind);
    rules.dedup_by_key(|r| r.kind);
    let mut out = Vec::new();
    for rule in rules {
        if !rule.min_up.is_finite() || !(0.0..=1.0).contains(&rule.min_up) {
            continue;
        }
        for z in 0..8 {
            for x in 0..8 {
                let gx = i64::from(cx) * 8 + x;
                let gz = i64::from(cz) * 8 + z;
                let seed = hash2(world.recipe.seed ^ u64::from(rule.kind.into()), gx, gz);
                let unit = |salt| (signed_unit(mix(seed ^ salt)) + 1.0) * 0.5;
                let px = (gx as f64 + 0.25 + unit(1) * 0.5) * 8.0;
                let pz = (gz as f64 + 0.25 + unit(2) * 0.5) * 8.0;
                let Some(i) = world.cell_at(px, pz) else {
                    continue;
                };
                let density = rule
                    .density
                    .iter()
                    .find(|(b, _)| *b == world.biome[i])
                    .map_or(0.0, |(_, d)| *d);
                if !density.is_finite() || !(0.0..=1.0).contains(&density) || unit(3) >= density {
                    continue;
                }
                let p = world.patch(px, pz, 1.0, 2);
                if p.water[0] != WaterKind::None || p.normals[0][1] < rule.min_up {
                    continue;
                }
                out.push(Placement {
                    key: CellKey {
                        kind: rule.kind,
                        x: gx,
                        z: gz,
                    },
                    pos: DVec3::new(px, f64::from(p.heights[0]), pz),
                    seed,
                });
            }
        }
    }
    out
}
