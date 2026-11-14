//! Input geometry: world triangle soup and the per-tile slices of it.

use oxel_core::glam::{DVec3, Vec3};
use std::collections::BTreeMap;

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
        let closed = closed_faces(&self.verts, &self.tris);
        for (face, (t, area)) in self.tris.iter().enumerate() {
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
            input.closed.push(closed[face]);
        }
        input
    }
}

/// The geometry one tile is built from, in metres relative to the tile's
/// origin ([`TileCoord::origin`]).
/// Use [`Geometry::tile_input`] for culled geometry: it preserves boundary
/// classification from the complete geometry. Manually populated inputs must
/// contain complete shells to recover closed-volume occupancy.
#[derive(Clone, Debug, PartialEq)]
pub struct TileInput {
    /// The tile.
    pub coord: TileCoord,
    /// Vertex positions relative to the tile origin.
    pub verts: Vec<Vec3>,
    /// Triangles as vertex indices, with their area.
    pub tris: Vec<([u32; 3], Area)>,
    pub(crate) closed: Vec<bool>,
}

impl TileInput {
    /// Empty input for tile `coord`.
    pub fn new(coord: TileCoord) -> Self {
        Self {
            coord,
            verts: Vec::new(),
            tris: Vec::new(),
            closed: Vec::new(),
        }
    }
}

/// Recover closed shells by matching opposite half-edges before tile selection.
pub(crate) fn closed_faces(verts: &[DVec3], tris: &[([u32; 3], Area)]) -> Vec<bool> {
    shell_faces(verts, tris)
}

// Solve matched half-edge boundaries, rejecting zero-volume sheets.
fn shell_faces(verts: &[DVec3], tris: &[([u32; 3], Area)]) -> Vec<bool> {
    let key = |v: DVec3| v.to_array().map(|x| if x == 0.0 { 0 } else { x.to_bits() });
    let positions: BTreeMap<_, _> = verts.iter().map(|&v| (key(v), v)).collect();
    let ids: BTreeMap<_, _> = positions.keys().enumerate().map(|(i, &k)| (k, i)).collect();
    let points: Vec<_> = positions.values().copied().collect();
    let faces: Vec<_> = tris
        .iter()
        .map(|(t, _)| {
            let t = t.map(|i| ids[&key(verts[i as usize])]);
            [t, [t[1], t[2], t[0]], [t[2], t[0], t[1]]]
                .into_iter()
                .min()
                .expect("three rotations")
        })
        .collect();
    let mut edges: BTreeMap<(usize, usize), Vec<(usize, usize)>> = BTreeMap::new();
    let mut available = vec![true; faces.len()];
    let mut unique = BTreeMap::new();
    for (i, &t) in faces.iter().enumerate() {
        let canonical = [t, [t[1], t[2], t[0]], [t[2], t[0], t[1]]]
            .into_iter()
            .min()
            .expect("three rotations");
        if unique.insert(canonical, i).is_some()
            || (points[t[1]] - points[t[0]])
                .cross(points[t[2]] - points[t[0]])
                .length_squared()
                == 0.0
        {
            available[i] = false;
            continue;
        }
        for e in 0..3 {
            edges
                .entry((t[e], t[(e + 1) % 3]))
                .or_default()
                .push((i, e));
        }
    }
    // Remove unsupported faces only. An attached sheet cannot propagate
    // openness through a half-edge that still has a shell partner.
    loop {
        let remove: Vec<_> = faces
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                (available[i]
                    && (0..3).any(|e| {
                        !edges
                            .get(&(t[(e + 1) % 3], t[e]))
                            .is_some_and(|v| v.iter().any(|&(j, _)| available[j]))
                    }))
                .then_some(i)
            })
            .collect();
        if remove.is_empty() {
            break;
        }
        for i in remove {
            available[i] = false;
        }
    }
    let mut starts: Vec<_> = (0..faces.len()).collect();
    starts.sort_by_key(|&i| faces[i]);
    let mut result = vec![false; faces.len()];
    for start in starts {
        if !available[start] {
            continue;
        }
        let mut included = vec![false; faces.len()];
        included[start] = true;
        let mut paired = vec![[false; 3]; faces.len()];
        if recover_shell(
            &faces,
            &points,
            &edges,
            &available,
            &mut included,
            &mut paired,
        ) {
            for (i, &inside) in included.iter().enumerate() {
                if inside {
                    result[i] = true;
                    available[i] = false;
                }
            }
        }
    }
    result
}

fn recover_shell(
    faces: &[[usize; 3]],
    points: &[DVec3],
    edges: &BTreeMap<(usize, usize), Vec<(usize, usize)>>,
    available: &[bool],
    included: &mut [bool],
    paired: &mut [[bool; 3]],
) -> bool {
    let next = included
        .iter()
        .enumerate()
        .filter(|(_, yes)| **yes)
        .find_map(|(i, _)| (0..3).find(|&e| !paired[i][e]).map(|e| (i, e)));
    let Some((i, e)) = next else {
        let origin = points[faces[included.iter().position(|&v| v).expect("shell has a seed")][0]];
        let volume: f64 = included
            .iter()
            .enumerate()
            .filter(|(_, yes)| **yes)
            .map(|(i, _)| {
                let [a, b, c] = faces[i].map(|v| points[v] - origin);
                a.dot(b.cross(c))
            })
            .sum();
        return volume > 1e-12;
    };
    let t = faces[i];
    let mut candidates = edges
        .get(&(t[(e + 1) % 3], t[e]))
        .cloned()
        .unwrap_or_default();
    let normal = |t: [usize; 3]| {
        (points[t[1]] - points[t[0]])
            .cross(points[t[2]] - points[t[0]])
            .normalize_or_zero()
    };
    let axis = (points[t[(e + 1) % 3]] - points[t[e]]).normalize_or_zero();
    let n = normal(t);
    let angle = |j| {
        let m = normal(faces[j]);
        let a = oxel_core::libm::atan2(axis.dot(n.cross(m)), n.dot(m));
        if a <= 0.0 {
            a + std::f64::consts::TAU
        } else {
            a
        }
    };
    candidates.sort_by(|a, b| {
        angle(a.0)
            .total_cmp(&angle(b.0))
            .then_with(|| faces[a.0].cmp(&faces[b.0]))
    });
    for (j, f) in candidates {
        if j == i || !available[j] || paired[j][f] {
            continue;
        }
        let was = included[j];
        included[j] = true;
        paired[i][e] = true;
        paired[j][f] = true;
        if recover_shell(faces, points, edges, available, included, paired) {
            return true;
        }
        paired[j][f] = false;
        paired[i][e] = false;
        included[j] = was;
    }
    false
}
