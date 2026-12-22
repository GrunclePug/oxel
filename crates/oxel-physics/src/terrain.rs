//! Terrain colliders: one heightfield per resident terrain chunk,
//! added and removed in chunk-coordinate order so the physics world goes
//! through the same operations on every run.

use std::collections::BTreeMap;

use glam::{DQuat, DVec3};
use oxel_core::{CHUNK_SIZE, ChunkCoord};
use rapier3d_f64::prelude::*;

use crate::{MIN_HULL_THICKNESS, Physics, PhysicsError, thickness, world_groups};

/// A pre-built static collision shape (oriented box, convex hull, or triangle mesh)
/// that can be uniformly scaled and instanced across streamed chunks without
/// rebuilding triangle BVHs or convex hulls from scratch.
#[derive(Clone)]
pub struct StaticShape {
    inner: StaticShapeInner,
}

#[derive(Clone)]
enum StaticShapeInner {
    Box {
        center: DVec3,
        rot: DQuat,
        half: DVec3,
    },
    Hull {
        shape: SharedShape,
        unit_thickness: f64,
        points: Vec<DVec3>,
    },
    Mesh {
        shape: SharedShape,
    },
}

impl std::fmt::Debug for StaticShape {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.inner {
            StaticShapeInner::Box { center, rot, half } => f
                .debug_struct("StaticShape::Box")
                .field("center", center)
                .field("rot", rot)
                .field("half", half)
                .finish(),
            StaticShapeInner::Hull { unit_thickness, .. } => f
                .debug_struct("StaticShape::Hull")
                .field("unit_thickness", unit_thickness)
                .finish(),
            StaticShapeInner::Mesh { .. } => f.write_str("StaticShape::Mesh(..)"),
        }
    }
}

impl StaticShape {
    /// Builds a reusable static shape from one [`oxel_asset::Collider`] at unit scale.
    ///
    /// # Errors
    /// Returns [`PhysicsError::Hull`] for a degenerate hull or [`PhysicsError::Mesh`] for
    /// an invalid triangle mesh.
    pub fn from_collider(collider: &oxel_asset::Collider) -> Result<Self, PhysicsError> {
        match collider {
            oxel_asset::Collider::Box { center, rot, half } => Ok(Self {
                inner: StaticShapeInner::Box {
                    center: center.as_dvec3(),
                    rot: rot.as_dquat(),
                    half: half.as_dvec3(),
                },
            }),
            oxel_asset::Collider::Hull { points } => {
                let pts: Vec<DVec3> = points.iter().map(|p| p.as_dvec3()).collect();
                let unit_thickness = thickness(&pts).ok_or(PhysicsError::Hull(pts.len()))?;
                let shape = if unit_thickness < MIN_HULL_THICKNESS {
                    SharedShape::round_convex_hull(&pts, MIN_HULL_THICKNESS / 2.0)
                } else {
                    SharedShape::convex_hull(&pts)
                }
                .ok_or(PhysicsError::Hull(pts.len()))?;
                Ok(Self {
                    inner: StaticShapeInner::Hull {
                        shape,
                        unit_thickness,
                        points: pts,
                    },
                })
            }
            oxel_asset::Collider::Mesh { vertices, indices } => {
                let verts: Vec<DVec3> = vertices.iter().map(|p| p.as_dvec3()).collect();
                Self::from_mesh(verts, indices.clone())
            }
        }
    }

    /// Builds a reusable triangle-mesh static shape with merged vertices and fixed internal
    /// edges so characters slide smoothly across triangle seams.
    ///
    /// # Errors
    /// Returns [`PhysicsError::Mesh`] when rapier cannot build the mesh.
    pub fn from_mesh(vertices: Vec<DVec3>, indices: Vec<[u32; 3]>) -> Result<Self, PhysicsError> {
        let flags = TriMeshFlags::MERGE_DUPLICATE_VERTICES | TriMeshFlags::FIX_INTERNAL_EDGES;
        let shape = SharedShape::trimesh_with_flags(vertices, indices, flags)
            .map_err(|e| PhysicsError::Mesh(format!("{e:?}")))?;
        Ok(Self {
            inner: StaticShapeInner::Mesh { shape },
        })
    }

    /// Returns a uniformly scaled copy of this shape, scaling pre-built BVHs and convex
    /// hulls in place without rebuilding them.
    ///
    /// # Errors
    /// Returns [`PhysicsError::Scale`] unless `scale` is positive and finite, or
    /// [`PhysicsError::Hull`] if scaling collapses a convex hull.
    pub fn scaled(&self, scale: f64) -> Result<Self, PhysicsError> {
        if !(scale.is_finite() && scale > 0.0) {
            return Err(PhysicsError::Scale(scale));
        }
        if (scale - 1.0).abs() <= 1e-12 {
            return Ok(self.clone());
        }
        let svec = DVec3::splat(scale);
        match &self.inner {
            StaticShapeInner::Box { center, rot, half } => Ok(Self {
                inner: StaticShapeInner::Box {
                    center: *center * scale,
                    rot: *rot,
                    half: *half * scale,
                },
            }),
            StaticShapeInner::Hull {
                shape,
                unit_thickness,
                points,
            } => {
                let scaled_thickness = unit_thickness * scale;
                let scaled_shape = if scaled_thickness < MIN_HULL_THICKNESS {
                    let scaled_pts: Vec<DVec3> = points.iter().map(|&p| p * scale).collect();
                    SharedShape::round_convex_hull(&scaled_pts, MIN_HULL_THICKNESS / 2.0)
                } else if let Some(poly) = shape.as_convex_polyhedron() {
                    poly.clone().scaled(svec).map(SharedShape::new)
                } else {
                    let scaled_pts: Vec<DVec3> = points.iter().map(|&p| p * scale).collect();
                    SharedShape::convex_hull(&scaled_pts)
                }
                .ok_or(PhysicsError::Hull(points.len()))?;
                Ok(Self {
                    inner: StaticShapeInner::Hull {
                        shape: scaled_shape,
                        unit_thickness: scaled_thickness,
                        points: points.iter().map(|&p| p * scale).collect(),
                    },
                })
            }
            StaticShapeInner::Mesh { shape } => {
                let mesh = shape
                    .as_trimesh()
                    .expect("StaticShape::Mesh always wraps a TriMesh")
                    .clone()
                    .scaled(svec);
                Ok(Self {
                    inner: StaticShapeInner::Mesh {
                        shape: SharedShape::new(mesh),
                    },
                })
            }
        }
    }

    fn build_collider(&self, local_pos: DVec3, rot: DQuat) -> Collider {
        match &self.inner {
            StaticShapeInner::Box {
                center,
                rot: local_rot,
                half,
            } => ColliderBuilder::cuboid(half.x, half.y, half.z)
                .position(Pose::from_parts(
                    local_pos + rot * *center,
                    rot * *local_rot,
                ))
                .collision_groups(world_groups())
                .build(),
            StaticShapeInner::Hull { shape, .. } | StaticShapeInner::Mesh { shape } => {
                ColliderBuilder::new(shape.clone())
                    .position(Pose::from_parts(local_pos, rot))
                    .collision_groups(world_groups())
                    .build()
            }
        }
    }
}

/// One placed static shape for chunk-streamed collision ([`Physics::sync_chunk_shapes`]).
#[derive(Clone, Debug)]
pub struct PlacedShape {
    /// Pre-built static shape (already scaled if needed).
    pub shape: StaticShape,
    /// Placement origin in realm coordinates.
    pub pos: DVec3,
    /// Placement orientation in realm coordinates.
    pub rot: DQuat,
}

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

    /// Streams static collision shapes (boxes, convex hulls, and triangle meshes) by chunk
    /// column, mirroring [`Physics::sync_terrain`]: removes chunks absent from `chunks` and
    /// inserts newly resident chunks in ascending chunk coordinate order.
    pub fn sync_chunk_shapes<'a>(
        &mut self,
        chunks: impl IntoIterator<Item = (ChunkCoord, &'a [PlacedShape])>,
    ) -> TerrainSync {
        let wanted: BTreeMap<ChunkCoord, &'a [PlacedShape]> =
            chunks.into_iter().map(|(c, s)| (column(c), s)).collect();
        let gone: Vec<ChunkCoord> = self
            .chunk_shapes
            .keys()
            .filter(|c| !wanted.contains_key(c))
            .copied()
            .collect();
        let mut sync = TerrainSync::default();
        for coord in gone {
            if let Some(handles) = self.chunk_shapes.remove(&coord) {
                for handle in handles {
                    self.world.remove_collider(handle);
                }
                self.synced = false;
                sync.removed += 1;
            }
        }
        for (coord, shapes) in wanted {
            if !self.chunk_shapes.contains_key(&coord) {
                let mut handles = Vec::with_capacity(shapes.len());
                for placed in shapes {
                    let collider = placed
                        .shape
                        .build_collider(self.local(placed.pos), placed.rot);
                    handles.push(self.world.insert_collider(collider, None));
                }
                self.chunk_shapes.insert(coord, handles);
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
