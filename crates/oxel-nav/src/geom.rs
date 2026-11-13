//! Input geometry: world triangle soup and the per-tile slices of it.

use oxel_core::glam::{DVec3, Vec3};

use crate::{Area, Config, TileCoord};

/// Walkable and solid geometry in world space, as the game's colliders
/// have it.
///
/// Triangles wind counter-clockwise seen from their front (the glTF and
/// render convention), so a floor's normal points up. Every triangle is
/// solid; one is walkable when its area isn't [`Area::NONE`] and its slope
/// is within [`Config::max_slope_deg`].
#[derive(Clone, Debug, Default)]
pub struct Geometry {
    /// Vertex positions.
    pub verts: Vec<DVec3>,
    /// Triangles as vertex indices, with their area.
    pub tris: Vec<([u32; 3], Area)>,
}

impl Geometry {
    /// Adds a modular building's walkable geometry by each part's collision
    /// choice, with the transform its render instances use: a `None` part
    /// adds nothing, a `Box` part its box, and a `Model` part its full model
    /// at its base shape ([`oxel_asset::ModelAsset::base_mesh`]), never the
    /// displaced render levels.
    ///
    /// # Panics
    /// If the blueprint was resolved against a different model table, or
    /// the geometry would hold more than `u32::MAX` vertices.
    pub fn add_building(
        &mut self,
        building: &oxel_asset::building::BuildingData,
        assets: &oxel_asset::AssetSet,
        pose: oxel_asset::building::BuildingPose,
    ) {
        for (instance, collision) in building.instances.iter().zip(&building.collision) {
            let (pos, rot) = pose.instance(instance);
            match collision {
                oxel_asset::building::Collision::None => continue,
                oxel_asset::building::Collision::Box(bounds) => {
                    let p: [DVec3; 8] = std::array::from_fn(|i| {
                        pos + rot
                            * DVec3::new(
                                bounds[i & 1][0],
                                bounds[(i >> 1) & 1][1],
                                bounds[(i >> 2) & 1][2],
                            )
                    });
                    for [a, b, c, d] in [
                        [0, 4, 6, 2],
                        [1, 3, 7, 5],
                        [0, 1, 5, 4],
                        [2, 6, 7, 3],
                        [0, 2, 3, 1],
                        [4, 5, 7, 6],
                    ] {
                        self.add_triangle(p[a], p[b], p[c], Area::WALK);
                        self.add_triangle(p[a], p[c], p[d], Area::WALK);
                    }
                    continue;
                }
                oxel_asset::building::Collision::Model => {}
            }
            // The base shape, as collision has it: displacement is render only.
            if let Some(mesh) = assets.models[instance.model.0 as usize].base_mesh() {
                for tri in mesh.indices.as_chunks::<3>().0 {
                    let p = tri.map(|i| {
                        pos + rot * DVec3::from_array(mesh.vertices[i as usize].pos.map(f64::from))
                    });
                    self.add_triangle(p[0], p[1], p[2], Area::WALK);
                }
            }
        }
    }
    /// Empty geometry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds one triangle.
    ///
    /// # Panics
    ///
    /// If the geometry already holds `u32::MAX` vertices.
    pub fn add_triangle(&mut self, a: DVec3, b: DVec3, c: DVec3, area: Area) {
        let base = u32::try_from(self.verts.len()).expect("geometry has fewer than 2^32 vertices");
        self.verts.extend([a, b, c]);
        self.tris.push(([base, base + 1, base + 2], area));
    }

    /// Adds an indexed mesh; `indices` index into `verts`.
    ///
    /// # Panics
    ///
    /// If the geometry would hold more than `u32::MAX` vertices.
    pub fn add_mesh(&mut self, verts: &[DVec3], indices: &[[u32; 3]], area: Area) {
        let base = u32::try_from(self.verts.len()).expect("geometry has fewer than 2^32 vertices");
        self.verts.extend_from_slice(verts);
        for t in indices {
            self.tris
                .push(([base + t[0], base + t[1], base + t[2]], area));
        }
    }

    /// Tiles whose area (plus border) the geometry touches, sorted.
    pub fn tiles(&self, cfg: &Config) -> Vec<TileCoord> {
        let Some((lo, hi)) = self.bounds() else {
            return Vec::new();
        };
        let pad = f64::from(cfg.border_cells()) * f64::from(cfg.cell_size);
        let a = TileCoord::containing(lo.x - pad, lo.z - pad, cfg.tile_size);
        let b = TileCoord::containing(hi.x + pad, hi.z + pad, cfg.tile_size);
        let mut out = Vec::new();
        for x in a.x..=b.x {
            for z in a.z..=b.z {
                out.push(TileCoord::new(x, z));
            }
        }
        out
    }

    /// Smallest and largest corner of all vertices, if any.
    pub fn bounds(&self) -> Option<(DVec3, DVec3)> {
        let first = *self.verts.first()?;
        Some(
            self.verts
                .iter()
                .fold((first, first), |(lo, hi), v| (lo.min(*v), hi.max(*v))),
        )
    }

    /// The triangles that reach tile `coord` or its border, relative to the
    /// tile's origin. Building a tile reads only this, so a tile rebuilds
    /// alone when geometry inside it changes.
    pub fn tile_input(&self, coord: TileCoord, cfg: &Config) -> TileInput {
        let origin = coord.origin(cfg.tile_size);
        // One extra cell so triangles touching the border's outer edge count.
        let pad = f64::from(cfg.border_cells() + 1) * f64::from(cfg.cell_size);
        let lo = DVec3::new(origin.x - pad, 0.0, origin.z - pad);
        let hi = DVec3::new(
            origin.x + cfg.tile_size + pad,
            0.0,
            origin.z + cfg.tile_size + pad,
        );
        let mut remap = vec![u32::MAX; self.verts.len()];
        let mut input = TileInput::new(coord);
        for (t, area) in &self.tris {
            let v = t.map(|i| self.verts[i as usize]);
            let tmin = v[0].min(v[1]).min(v[2]);
            let tmax = v[0].max(v[1]).max(v[2]);
            if tmax.x < lo.x || tmin.x > hi.x || tmax.z < lo.z || tmin.z > hi.z {
                continue;
            }
            let idx = t.map(|i| {
                let slot = &mut remap[i as usize];
                if *slot == u32::MAX {
                    *slot = u32::try_from(input.verts.len())
                        .expect("tile input has fewer than 2^32 vertices");
                    input
                        .verts
                        .push((self.verts[i as usize] - origin).as_vec3());
                }
                *slot
            });
            input.tris.push((idx, *area));
        }
        input
    }
}

/// The geometry one tile is built from, in metres relative to the tile's
/// origin ([`TileCoord::origin`]).
#[derive(Clone, Debug, PartialEq)]
pub struct TileInput {
    /// The tile.
    pub coord: TileCoord,
    /// Vertex positions relative to the tile origin.
    pub verts: Vec<Vec3>,
    /// Triangles as vertex indices, with their area.
    pub tris: Vec<([u32; 3], Area)>,
}

impl TileInput {
    /// Empty input for tile `coord`.
    pub fn new(coord: TileCoord) -> Self {
        Self {
            coord,
            verts: Vec::new(),
            tris: Vec::new(),
        }
    }
}
