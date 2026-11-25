//! Terrain colliders: one heightfield per resident terrain chunk (SPEC 5.9),
//! added and removed in chunk-coordinate order so the physics world goes
//! through the same operations on every run.

use std::collections::BTreeMap;

use glam::DVec3;
use oxel_core::{CHUNK_SIZE, ChunkCoord};
use rapier3d_f64::prelude::*;

use crate::{Physics, PhysicsError, world_groups};

/// A square grid of ground heights covering one 64 m chunk.
///
/// Samples are row-major (`z` rows, `x` columns), `side` per row, at
/// `(x, z) = chunk origin + (col, row) * 64 / (side - 1)`, both edges
/// included, so neighbouring chunks share their edge samples.
#[derive(Clone, Copy, Debug)]
pub struct Heightfield<'a> {
    /// Samples per side, at least 2.
    pub side: usize,
    /// Heights in metres (y), `side * side` of them.
    pub heights: &'a [f32],
}

/// What [`Physics::sync_terrain`] changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TerrainSync {
    /// Chunks whose colliders were added.
    pub added: usize,
    /// Chunks whose colliders were removed.
    pub removed: usize,
}

impl Physics {
    /// Builds the heightfield collider of chunk `coord` (its `y` is ignored:
    /// terrain chunks are columns), replacing any it had.
    ///
    /// The collider is in the world group, like scene geometry, so the
    /// character controller, camera casts and hit queries all see it. The
    /// controller's slope limits apply: it climbs up to 45 degrees and slides
    /// down steeper ground, so cliffs are walls.
    ///
    /// # Errors
    ///
    /// [`PhysicsError::Heightfield`] for fewer than 2 samples a side, a
    /// height count that isn't `side * side`, or a height that isn't finite.
    pub fn add_terrain(
        &mut self,
        coord: ChunkCoord,
        field: Heightfield,
    ) -> Result<(), PhysicsError> {
        let coord = column(coord);
        let collider = heightfield_collider(coord, field, self.origin())?;
        self.remove_terrain(coord);
        let handle = self.world.insert_collider(collider, None);
        self.terrain.insert(coord, handle);
        self.synced = false;
        Ok(())
    }

    /// Removes chunk `coord`'s terrain collider. Returns whether it had one.
    pub fn remove_terrain(&mut self, coord: ChunkCoord) -> bool {
        let Some(handle) = self.terrain.remove(&column(coord)) else {
            return false;
        };
        self.world.remove_collider(handle);
        self.synced = false;
        true
    }

    /// Makes the terrain colliders exactly `fields`: removes those of chunks
    /// not listed, then adds the listed chunks that have none, each in
    /// ascending chunk order whatever order `fields` comes in. A chunk that
    /// already has a collider keeps it (its heights never change).
    ///
    /// # Errors
    ///
    /// The first invalid heightfield in chunk order, as for
    /// [`Physics::add_terrain`]; the chunks before it are already added.
    pub fn sync_terrain<'a>(
        &mut self,
        fields: impl IntoIterator<Item = (ChunkCoord, Heightfield<'a>)>,
    ) -> Result<TerrainSync, PhysicsError> {
        let wanted: BTreeMap<ChunkCoord, Heightfield<'a>> =
            fields.into_iter().map(|(c, f)| (column(c), f)).collect();
        let gone: Vec<ChunkCoord> = self
            .terrain
            .keys()
            .filter(|c| !wanted.contains_key(c))
            .copied()
            .collect();
        let mut sync = TerrainSync::default();
        for coord in gone {
            self.remove_terrain(coord);
            sync.removed += 1;
        }
        for (coord, field) in wanted {
            if !self.terrain.contains_key(&coord) {
                self.add_terrain(coord, field)?;
                sync.added += 1;
            }
        }
        Ok(sync)
    }

    /// The chunks that have terrain colliders, ascending.
    pub fn terrain_chunks(&self) -> impl Iterator<Item = ChunkCoord> + '_ {
        self.terrain.keys().copied()
    }

    /// Streams static oriented box colliders `(center, rot, half_extents)` by chunk column,
    /// mirroring [`Physics::sync_terrain`]: removes chunks absent from `chunks` and inserts
    /// new chunks in ascending chunk coordinate order.
    pub fn sync_chunk_boxes<'a>(
        &mut self,
        chunks: impl IntoIterator<Item = (ChunkCoord, &'a [(DVec3, glam::DQuat, DVec3)])>,
    ) -> TerrainSync {
        let wanted: BTreeMap<ChunkCoord, &'a [(DVec3, glam::DQuat, DVec3)]> =
            chunks.into_iter().map(|(c, b)| (column(c), b)).collect();
        let gone: Vec<ChunkCoord> = self
            .chunk_boxes
            .keys()
            .filter(|c| !wanted.contains_key(c))
            .copied()
            .collect();
        let mut sync = TerrainSync::default();
        for coord in gone {
            if let Some(handles) = self.chunk_boxes.remove(&coord) {
                for handle in handles {
                    self.world.remove_collider(handle);
                }
                self.synced = false;
                sync.removed += 1;
            }
        }
        for (coord, boxes) in wanted {
            if !self.chunk_boxes.contains_key(&coord) {
                let mut handles = Vec::with_capacity(boxes.len());
                for &(center, rot, half) in boxes {
                    let collider = ColliderBuilder::cuboid(half.x, half.y, half.z)
                        .position(Pose::from_parts(self.local(center), rot))
                        .collision_groups(world_groups())
                        .build();
                    handles.push(self.world.insert_collider(collider, None));
                }
                self.chunk_boxes.insert(coord, handles);
                self.synced = false;
                sync.added += 1;
            }
        }
        sync
    }
}

/// Terrain chunks are columns: keyed with `y = 0`.
fn column(c: ChunkCoord) -> ChunkCoord {
    ChunkCoord::new(c.x, 0, c.z)
}

fn heightfield_collider(
    coord: ChunkCoord,
    field: Heightfield,
    origin: DVec3,
) -> Result<Collider, PhysicsError> {
    let side = field.side;
    if side < 2 || field.heights.len() != side * side {
        return Err(PhysicsError::Heightfield(format!(
            "{} heights for {side} samples a side",
            field.heights.len()
        )));
    }
    if let Some(i) = field.heights.iter().position(|h| !h.is_finite()) {
        return Err(PhysicsError::Heightfield(format!(
            "height {i} is {}",
            field.heights[i]
        )));
    }
    // parry's grid is column-major with rows along z and columns along x.
    let mut data = Vec::with_capacity(side * side);
    for col in 0..side {
        for row in 0..side {
            data.push(f64::from(field.heights[row * side + col]));
        }
    }
    let heights = Array2::new(side, side, data);
    // The shape spans [-scale/2, scale/2] in x and z around its position:
    // centre it on the chunk, so its samples land on the chunk's grid.
    let centre = coord.origin() + DVec3::new(CHUNK_SIZE / 2.0, 0.0, CHUNK_SIZE / 2.0);
    let centre = DVec3::new(centre.x, 0.0, centre.z) - origin;
    let scale = DVec3::new(CHUNK_SIZE, 1.0, CHUNK_SIZE);
    // Fixed internal edges: a capsule sliding across the grid doesn't catch on
    // the seams between its triangles.
    Ok(ColliderBuilder::heightfield_with_flags(
        heights,
        scale,
        HeightFieldFlags::FIX_INTERNAL_EDGES,
    )
    .position(Pose::from_translation(centre))
    .collision_groups(world_groups())
    .build())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Capsule, Character, HitFilter, Target};

    const SIDE: usize = 17;

    /// A plane rising 0.3 m per metre along x, as chunk `(cx, cz)`'s samples.
    fn ramp(cx: i32) -> Vec<f32> {
        let step = CHUNK_SIZE / 16.0;
        let mut h = Vec::new();
        for _row in 0..SIDE {
            for col in 0..SIDE {
                let x = f64::from(cx) * CHUNK_SIZE
                    + step * f64::from(u8::try_from(col).expect("small"));
                #[expect(clippy::cast_possible_truncation, reason = "heights are f32")]
                h.push((0.3 * x) as f32);
            }
        }
        h
    }

    fn down(p: &mut Physics, x: f64, z: f64) -> Option<f64> {
        p.ray_cast(DVec3::new(x, 500.0, z), -DVec3::Y, 1000.0, HitFilter::WORLD)
            .map(|h| {
                assert_eq!(h.target, Target::World);
                h.point.y
            })
    }

    #[test]
    fn sync_gives_the_same_colliders_in_any_order() {
        let coords = [(1, 0), (-1, 2), (0, 0), (1, 1), (0, 1)];
        let fields: Vec<(ChunkCoord, Vec<f32>)> = coords
            .iter()
            .map(|&(x, z)| (ChunkCoord::new(x, 3, z), ramp(x)))
            .collect();
        fn field((c, h): &(ChunkCoord, Vec<f32>)) -> (ChunkCoord, Heightfield<'_>) {
            (
                *c,
                Heightfield {
                    side: SIDE,
                    heights: h,
                },
            )
        }
        let mut a = Physics::new();
        let mut b = Physics::new();
        let sync = a.sync_terrain(fields.iter().map(field)).expect("valid");
        assert_eq!(
            sync,
            TerrainSync {
                added: 5,
                removed: 0
            }
        );
        b.sync_terrain(fields.iter().rev().map(field))
            .expect("valid");
        let listed: Vec<ChunkCoord> = a.terrain_chunks().collect();
        assert_eq!(listed, b.terrain_chunks().collect::<Vec<_>>());
        // Ascending, as columns at y = 0.
        let mut want: Vec<ChunkCoord> = coords
            .iter()
            .map(|&(x, z)| ChunkCoord::new(x, 0, z))
            .collect();
        want.sort();
        assert_eq!(listed, want);
        // Dropping two and keeping the rest touches only those two.
        let sync = a
            .sync_terrain(fields[2..].iter().map(field))
            .expect("valid");
        assert_eq!(
            sync,
            TerrainSync {
                added: 0,
                removed: 2
            }
        );
        assert_eq!(a.terrain_chunks().count(), 3);
        assert!(a.remove_terrain(ChunkCoord::new(0, 0, 0)));
        assert!(!a.remove_terrain(ChunkCoord::new(0, 0, 0)));
    }

    #[test]
    fn the_collider_lies_on_the_samples() {
        let mut p = Physics::new();
        for x in 0..2 {
            p.add_terrain(
                ChunkCoord::new(x, 0, 0),
                Heightfield {
                    side: SIDE,
                    heights: &ramp(x),
                },
            )
            .expect("valid");
        }
        for (x, z) in [(1.0, 1.0), (31.5, 40.0), (64.0, 10.0), (100.0, 63.0)] {
            let y = down(&mut p, x, z).expect("ground");
            assert!((y - 0.3 * x).abs() < 1e-5, "({x}, {z}): {y}");
        }
        // Nothing past the chunks' edge.
        assert_eq!(down(&mut p, 130.0, 10.0), None);
    }

    #[test]
    fn bad_heightfields_are_refused() {
        let mut p = Physics::new();
        let at = ChunkCoord::new(0, 0, 0);
        for (side, heights) in [
            (1, vec![0.0]),
            (3, vec![0.0; 8]),
            (2, vec![0.0, f32::NAN, 0.0, 0.0]),
        ] {
            let field = Heightfield {
                side,
                heights: &heights,
            };
            assert!(
                matches!(p.add_terrain(at, field), Err(PhysicsError::Heightfield(_))),
                "{side} {heights:?}"
            );
        }
        assert_eq!(p.terrain_chunks().count(), 0);
    }

    #[test]
    fn recentring_keeps_everything_where_it_was() {
        let mut p = Physics::new();
        p.add_box(
            DVec3::new(5.0, 3.0, 5.0),
            glam::DQuat::IDENTITY,
            DVec3::splat(0.5),
        );
        p.add_terrain(
            ChunkCoord::new(0, 0, 0),
            Heightfield {
                side: SIDE,
                heights: &ramp(0),
            },
        )
        .expect("valid");
        let before = (down(&mut p, 5.0, 5.0), down(&mut p, 20.0, 30.0));
        // Near the origin nothing moves; far out the origin goes to the chunk corner.
        assert!(!p.follow(DVec3::new(1000.0, 0.0, -1000.0)));
        assert!(p.follow(DVec3::new(1100.0, 0.0, 30.0)));
        assert_eq!(p.origin(), DVec3::new(1088.0, 0.0, 0.0));
        let after = (down(&mut p, 5.0, 5.0), down(&mut p, 20.0, 30.0));
        assert_eq!(before.0, Some(3.5));
        for (a, b) in [(before.0, after.0), (before.1, after.1)] {
            let (a, b) = (a.expect("hit"), b.expect("hit"));
            assert!((a - b).abs() < 1e-9, "{a} then {b}");
        }
        // A character stands on the ramp the same way.
        let mut c = Character::new(
            Capsule {
                radius: 0.3,
                height: 1.8,
            },
            DVec3::new(20.0, 7.0, 30.0),
        );
        for _ in 0..30 {
            c.step(&mut p, DVec3::ZERO);
        }
        assert!(c.grounded && c.feet.y > 6.0 && c.feet.y < 6.2, "{}", c.feet);
    }

    #[test]
    fn sliding_along_a_chunk_seam_never_catches() {
        // Two chunks whose shared edge is x = 64, on a slope across it.
        let mut p = Physics::new();
        for z in 0..2 {
            for x in 0..2 {
                p.add_terrain(
                    ChunkCoord::new(x, 0, z),
                    Heightfield {
                        side: SIDE,
                        heights: &ramp(x),
                    },
                )
                .expect("valid");
            }
        }
        // Walking along +Z with her centre on the seam.
        let mut c = Character::new(
            Capsule {
                radius: 0.3,
                height: 1.8,
            },
            DVec3::new(64.0, 19.3, 2.0),
        );
        let walk = DVec3::new(0.0, 0.0, 0.1);
        for tick in 0..1000 {
            let z = c.feet.z;
            c.step(&mut p, walk);
            if tick > 10 {
                assert!(c.grounded, "tick {tick}: airborne at {}", c.feet);
                assert!(c.feet.z - z > 0.099, "tick {tick}: caught at {}", c.feet);
                let rest = 0.3 * (oxel_core::libm::sqrt(1.0 + 0.09) - 1.0);
                let off = c.feet.y - 0.3 * c.feet.x - rest;
                assert!(
                    off.abs() < 0.05,
                    "tick {tick}: {off} m off the ground at {}",
                    c.feet
                );
            }
        }
        assert!(c.feet.z > 100.0, "{}", c.feet);
    }

    #[test]
    fn sync_chunk_boxes_adds_and_evicts_oriented_colliders() {
        let mut p = Physics::with_floating_origin();
        let deck = [(
            DVec3::new(10.0, 5.0, 10.0),
            glam::DQuat::IDENTITY,
            DVec3::new(4.0, 0.5, 4.0),
        )];
        let c0 = ChunkCoord::new(0, 0, 0);
        let sync = p.sync_chunk_boxes([(c0, &deck[..])]);
        assert_eq!(
            sync,
            TerrainSync {
                added: 1,
                removed: 0
            }
        );
        assert_eq!(down(&mut p, 10.0, 10.0), Some(5.5));
        // Unchanging sync is a no-op.
        assert_eq!(
            p.sync_chunk_boxes([(c0, &deck[..])]),
            TerrainSync {
                added: 0,
                removed: 0
            }
        );
        // Evicting removes the collider cleanly.
        let sync = p.sync_chunk_boxes(std::iter::empty());
        assert_eq!(
            sync,
            TerrainSync {
                added: 0,
                removed: 1
            }
        );
        assert_eq!(down(&mut p, 10.0, 10.0), None);
    }
}
