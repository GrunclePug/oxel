//! Input geometry: world triangle soup and the per-tile slices of it.

use oxel_core::glam::{DVec3, Vec3};
use std::collections::BTreeSet;
use std::sync::RwLock;

use crate::{Area, Config, TileCoord};

// Keep the original classifier as an independent reference for byte equivalence.
#[cfg(test)]
mod legacy {
    use super::*;
    use std::collections::BTreeMap;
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
            let origin =
                points[faces[included.iter().position(|&v| v).expect("shell has a seed")][0]];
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
}

/// Walkable and solid geometry in world space, as the game's colliders
/// have it.
///
/// Triangles wind counter-clockwise seen from their front (the glTF and
/// render convention), so a floor's normal points up. Every triangle is
/// solid; one is walkable when its area isn't [`Area::NONE`] and its slope
/// is within [`Config::max_slope_deg`].
#[derive(Debug, Default)]
pub struct Geometry {
    /// Vertex positions.
    pub verts: Vec<DVec3>,
    /// Triangles as vertex indices, with their area.
    pub tris: Vec<([u32; 3], Area)>,
    classification: RwLock<Option<Classification>>,
}

#[derive(Debug)]
struct Classification {
    verts: Vec<DVec3>,
    tris: Vec<([u32; 3], Area)>,
    closed: Vec<bool>,
}

impl Clone for Geometry {
    fn clone(&self) -> Self {
        Self {
            verts: self.verts.clone(),
            tris: self.tris.clone(),
            classification: RwLock::default(),
        }
    }
}

impl Geometry {
    /// Prepare immutable geometry for repeated tile selection. The borrow prevents
    /// source edits until the preparation is dropped; prepare again after edits.
    pub fn prepare(&self) -> PreparedGeometry<'_> {
        PreparedGeometry {
            geometry: self,
            closed: closed_faces(&self.verts, &self.tris),
            index: SpatialNode::build(self, (0..self.tris.len()).collect()),
        }
    }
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
        #[cfg(test)]
        let mut timer = crate::profile::Timer::new();
        let mut cache = self
            .classification
            .write()
            .expect("classification lock is not poisoned");
        // Public vectors can be edited directly. Compare exact source data,
        // rather than a hash that could silently reuse a stale classification.
        let valid = cache.as_ref().is_some_and(|c| {
            c.tris == self.tris
                && c.verts.len() == self.verts.len()
                && c.verts
                    .iter()
                    .zip(&self.verts)
                    .all(|(a, b)| a.to_array().map(f64::to_bits) == b.to_array().map(f64::to_bits))
        });
        if !valid {
            #[cfg(test)]
            timer.mark("source validation");
            *cache = Some(Classification {
                verts: self.verts.clone(),
                tris: self.tris.clone(),
                closed: closed_faces(&self.verts, &self.tris),
            });
            #[cfg(test)]
            timer.mark("cold snapshot and topology");
        } else {
            #[cfg(test)]
            timer.mark("source validation");
        }
        let input = self.tile_input_classified(
            coord,
            cfg,
            &cache.as_ref().expect("cache initialized").closed,
        );
        #[cfg(test)]
        timer.mark("tile selection");
        input
    }

    #[cfg(test)]
    pub(crate) fn tile_input_uncached(&self, coord: TileCoord, cfg: &Config) -> TileInput {
        self.tile_input_classified(coord, cfg, &legacy::closed_faces(&self.verts, &self.tris))
    }

    fn tile_input_classified(&self, coord: TileCoord, cfg: &Config, closed: &[bool]) -> TileInput {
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

/// A borrowed, classified spatial index for baking multiple tiles.
#[derive(Debug)]
pub struct PreparedGeometry<'a> {
    geometry: &'a Geometry,
    closed: Vec<bool>,
    index: SpatialNode,
}

#[derive(Debug)]
struct SpatialNode {
    lo: DVec3,
    hi: DVec3,
    faces: Vec<usize>,
    children: Option<Box<[SpatialNode; 2]>>,
}

impl SpatialNode {
    fn build(g: &Geometry, mut faces: Vec<usize>) -> Self {
        let mut lo = DVec3::splat(f64::INFINITY);
        let mut hi = DVec3::splat(f64::NEG_INFINITY);
        for &face in &faces {
            for i in g.tris[face].0 {
                lo = lo.min(g.verts[i as usize]);
                hi = hi.max(g.verts[i as usize]);
            }
        }
        let children = if faces.len() > 16 {
            let axis = if hi.x - lo.x >= hi.z - lo.z { 0 } else { 2 };
            let middle = faces.len() / 2;
            faces.select_nth_unstable_by(middle, |&a, &b| {
                let centre = |f: usize| {
                    g.tris[f]
                        .0
                        .iter()
                        .map(|&i| g.verts[i as usize][axis])
                        .sum::<f64>()
                };
                centre(a).total_cmp(&centre(b)).then(a.cmp(&b))
            });
            let right = faces.split_off(middle);
            Some(Box::new([Self::build(g, faces), Self::build(g, right)]))
        } else {
            return Self {
                lo,
                hi,
                faces,
                children: None,
            };
        };
        Self {
            lo,
            hi,
            faces: Vec::new(),
            children,
        }
    }

    fn query(&self, lo: DVec3, hi: DVec3, faces: &mut Vec<usize>) {
        if self.hi.x < lo.x || self.lo.x > hi.x || self.hi.z < lo.z || self.lo.z > hi.z {
            return;
        }
        if let Some(children) = &self.children {
            for child in children.iter() {
                child.query(lo, hi, faces);
            }
        } else {
            faces.extend(&self.faces);
        }
    }
}

impl PreparedGeometry<'_> {
    /// Select a tile without validating or scanning distant source geometry.
    pub fn tile_input(&self, coord: TileCoord, cfg: &Config) -> TileInput {
        let origin = coord.origin(cfg.tile_size);
        let pad = f64::from(cfg.border_cells() + 1) * f64::from(cfg.cell_size);
        let lo = DVec3::new(origin.x - pad, 0.0, origin.z - pad);
        let hi = DVec3::new(
            origin.x + cfg.tile_size + pad,
            0.0,
            origin.z + cfg.tile_size + pad,
        );
        let mut faces = Vec::new();
        self.index.query(lo, hi, &mut faces);
        faces.sort_unstable();
        let mut vertices: Vec<_> = faces
            .iter()
            .flat_map(|&f| self.geometry.tris[f].0)
            .collect();
        vertices.sort_unstable();
        vertices.dedup();
        let mut remap = vec![u32::MAX; vertices.len()];
        let mut input = TileInput::new(coord);
        for face in faces {
            let (t, area) = self.geometry.tris[face];
            let v = t.map(|i| self.geometry.verts[i as usize]);
            let tmin = v[0].min(v[1]).min(v[2]);
            let tmax = v[0].max(v[1]).max(v[2]);
            if tmax.x < lo.x || tmin.x > hi.x || tmax.z < lo.z || tmin.z > hi.z {
                continue;
            }
            let idx = t.map(|i| {
                let slot = &mut remap[vertices
                    .binary_search(&i)
                    .expect("candidate vertex is indexed")];
                if *slot == u32::MAX {
                    *slot = u32::try_from(input.verts.len())
                        .expect("tile input has fewer than 2^32 vertices");
                    input
                        .verts
                        .push((self.geometry.verts[i as usize] - origin).as_vec3());
                }
                *slot
            });
            input.tris.push((idx, area));
            input.closed.push(self.closed[face]);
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
    #[cfg(test)]
    let mut timer = crate::profile::Timer::new();
    let key = |v: DVec3| v.to_array().map(|x| if x == 0.0 { 0 } else { x.to_bits() });
    let mut positions: Vec<_> = verts
        .iter()
        .enumerate()
        .map(|(i, &v)| (key(v), i))
        .collect();
    positions.sort_by_key(|p| p.0);
    let mut points = Vec::new();
    let mut ids = vec![0; verts.len()];
    for group in positions.chunk_by(|a, b| a.0 == b.0) {
        let id = points.len();
        // Stable sorting preserves the last representative used by the
        // original position map, including the sign of zero coordinates.
        points.push(verts[group.last().expect("position group is nonempty").1]);
        for &(_, i) in group {
            ids[i] = id;
        }
    }
    let faces: Vec<_> = tris
        .iter()
        .map(|(t, _)| {
            let t = t.map(|i| ids[i as usize]);
            [t, [t[1], t[2], t[0]], [t[2], t[0], t[1]]]
                .into_iter()
                .min()
                .expect("three rotations")
        })
        .collect();
    let mut edge_entries = Vec::with_capacity(faces.len() * 3);
    #[cfg(test)]
    timer.mark("topology weld and canonical faces");
    let mut available = vec![true; faces.len()];
    let mut starts: Vec<_> = (0..faces.len()).collect();
    starts.sort_by_key(|&i| faces[i]);
    let mut duplicate = vec![false; faces.len()];
    for group in starts.chunk_by(|&a, &b| faces[a] == faces[b]) {
        for &i in &group[1..] {
            duplicate[i] = true;
        }
    }
    for (i, &t) in faces.iter().enumerate() {
        if duplicate[i]
            || (points[t[1]] - points[t[0]])
                .cross(points[t[2]] - points[t[0]])
                .length_squared()
                == 0.0
        {
            available[i] = false;
            continue;
        }
        for e in 0..3 {
            edge_entries.push(((t[e], t[(e + 1) % 3]), (i, e)));
        }
    }
    edge_entries.sort_by_key(|entry| entry.0);
    let edge_faces: Vec<_> = edge_entries.iter().map(|entry| entry.1).collect();
    // Remove unsupported faces only. An attached sheet cannot propagate
    #[cfg(test)]
    timer.mark("topology edge index");
    // openness through a half-edge that still has a shell partner.
    // Resolve opposite-edge lookups once; shell traversal then follows slices.
    let opposite: Vec<[_; 3]> = faces
        .iter()
        .map(|t| {
            [0, 1, 2].map(|e| {
                let key = (t[(e + 1) % 3], t[e]);
                let begin = edge_entries.partition_point(|entry| entry.0 < key);
                let end = begin + edge_entries[begin..].partition_point(|entry| entry.0 == key);
                &edge_faces[begin..end]
            })
        })
        .collect();
    let mut support: Vec<[usize; 3]> = opposite
        .iter()
        .map(|edges| edges.map(|v| v.iter().filter(|&&(j, _)| available[j]).count()))
        .collect();
    let mut remove: Vec<_> = support
        .iter()
        .enumerate()
        .filter_map(|(i, counts)| (available[i] && counts.contains(&0)).then_some(i))
        .collect();
    while let Some(i) = remove.pop() {
        if !available[i] {
            continue;
        }
        available[i] = false;
        for &partners in &opposite[i] {
            {
                for &(j, f) in partners {
                    if available[j] {
                        support[j][f] -= 1;
                        if support[j][f] == 0 {
                            remove.push(j);
                        }
                    }
                }
            }
        }
    }
    #[cfg(test)]
    timer.mark("topology unsupported propagation");
    let mut result = vec![false; faces.len()];
    let mut included = vec![false; faces.len()];
    let mut paired = vec![[false; 3]; faces.len()];
    for start in starts {
        if !available[start] {
            continue;
        }
        included[start] = true;
        if let Some(members) = recover_shell(
            &faces,
            &points,
            &opposite,
            &available,
            &mut included,
            &mut paired,
            start,
        ) {
            for i in members {
                result[i] = true;
                available[i] = false;
                included[i] = false;
                paired[i] = [false; 3];
            }
        }
        included[start] = false;
    }
    #[cfg(test)]
    timer.mark("topology shell recovery");
    result
}

fn recover_shell(
    faces: &[[usize; 3]],
    points: &[DVec3],
    opposite: &[[&[(usize, usize)]; 3]],
    available: &[bool],
    included: &mut [bool],
    paired: &mut [[bool; 3]],
    start: usize,
) -> Option<BTreeSet<usize>> {
    // A component with exactly one opposite partner per edge has no pairing
    // choices. Traverse it directly; ambiguous components use the search below.
    let mut component = BTreeSet::from([start]);
    let mut pending = vec![start];
    let mut unambiguous = true;
    while let Some(i) = pending.pop() {
        for candidates in &opposite[i] {
            let mut partners = candidates.iter().filter(|&&(j, _)| j != i && available[j]);
            let partner = partners.next().copied();
            if partners.next().is_some() || partner.is_none() {
                unambiguous = false;
                break;
            }
            let (j, _) = partner.expect("one partner was checked");
            if component.insert(j) {
                pending.push(j);
            }
        }
        if !unambiguous {
            break;
        }
    }
    if unambiguous {
        let origin = points[faces[*component.first().expect("component has seed")][0]];
        let volume: f64 = component
            .iter()
            .map(|&i| {
                let [a, b, c] = faces[i].map(|v| points[v] - origin);
                a.dot(b.cross(c))
            })
            .sum();
        if volume > 1e-12 {
            return Some(component);
        }
    }
    struct Frame {
        i: usize,
        e: usize,
        candidates: Vec<(usize, usize)>,
        next: usize,
        undo: Option<(usize, usize, bool)>,
    }
    let mut stack: Vec<Frame> = Vec::new();
    let mut members = BTreeSet::from([start]);
    let mut open: BTreeSet<_> = members
        .iter()
        .flat_map(|&i| (0..3).map(move |e| (faces[i], e, i)))
        .collect();
    loop {
        let next = open.first().map(|&(_, e, i)| (i, e));
        if next.is_none() {
            let origin = points[faces[*members.first().expect("shell has a seed")][0]];
            let volume: f64 = members
                .iter()
                .copied()
                .map(|i| {
                    let [a, b, c] = faces[i].map(|v| points[v] - origin);
                    a.dot(b.cross(c))
                })
                .sum();
            if volume > 1e-12 {
                return Some(members);
            }
        }
        if let Some((i, e)) = next {
            let t = faces[i];
            let mut candidates = opposite[i][e].to_vec();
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
            stack.push(Frame {
                i,
                e,
                candidates,
                next: 0,
                undo: None,
            });
        }
        // Resume the nearest frame with an untried partner. Each frame owns
        // the changes made for its selected partner, exactly as a recursive call.
        loop {
            let frame = stack.last_mut()?;
            let (i, e) = (frame.i, frame.e);
            if let Some((j, f, was)) = frame.undo.take() {
                paired[j][f] = false;
                paired[i][e] = false;
                included[j] = was;
                open.insert((faces[i], e, i));
                if !was {
                    members.remove(&j);
                    for edge in 0..3 {
                        open.remove(&(faces[j], edge, j));
                    }
                } else {
                    open.insert((faces[j], f, j));
                }
            }
            let mut selected = None;
            while let Some(&(j, f)) = frame.candidates.get(frame.next) {
                frame.next += 1;
                if j != i && available[j] && !paired[j][f] {
                    selected = Some((j, f));
                    break;
                }
            }
            if let Some((j, f)) = selected {
                frame.undo = Some((j, f, included[j]));
                if !included[j] {
                    for edge in 0..3 {
                        open.insert((faces[j], edge, j));
                    }
                }
                open.remove(&(faces[i], e, i));
                open.remove(&(faces[j], f, j));
                included[j] = true;
                members.insert(j);
                paired[i][e] = true;
                paired[j][f] = true;
                break;
            }
            stack.pop();
        }
    }
}

#[cfg(test)]
mod cache_tests {
    use super::*;

    #[test]
    fn shared_edge_shells_and_sheet_are_insertion_independent() {
        let mut g = Geometry::new();
        crate::testlevel::add_box(&mut g, DVec3::ZERO, DVec3::splat(2.0));
        crate::testlevel::add_box(&mut g, DVec3::new(2.0, 0.0, 2.0), DVec3::new(4.0, 2.0, 4.0));
        g.add_triangle(
            DVec3::new(2.0, 0.0, 2.0),
            DVec3::new(2.0, 2.0, 2.0),
            DVec3::new(3.0, 1.0, 1.0),
            Area::WALK,
        );
        let expected = closed_faces(&g.verts, &g.tris);
        assert!(expected[..24].iter().all(|&closed| closed));
        assert!(!expected[24]);
        for reverse in [false, true] {
            let mut order: Vec<_> = (0..g.tris.len()).collect();
            if reverse {
                order.reverse();
            } else {
                order.rotate_left(7);
            }
            let tris: Vec<_> = order.iter().map(|&i| g.tris[i]).collect();
            let actual = closed_faces(&g.verts, &tris);
            for (i, &original) in order.iter().enumerate() {
                assert_eq!(actual[i], expected[original]);
            }
        }
    }

    #[test]
    fn detailed_closed_shell_uses_heap_stack_and_canonical_order() {
        let mut base = Geometry::new();
        crate::testlevel::add_box(&mut base, DVec3::ZERO, DVec3::splat(24.0));
        let mut g = Geometry::new();
        for (t, area) in &base.tris {
            let [a, b, c] = t.map(|i| base.verts[i as usize]);
            let at =
                |i: u32, j: u32| a + (b - a) / 24.0 * f64::from(i) + (c - a) / 24.0 * f64::from(j);
            for i in 0..24 {
                for j in 0..24 - i {
                    g.add_triangle(at(i, j), at(i + 1, j), at(i, j + 1), *area);
                    if i + j + 1 < 24 {
                        g.add_triangle(at(i + 1, j), at(i + 1, j + 1), at(i, j + 1), *area);
                    }
                }
            }
        }
        assert!(g.tris.len() > 5000);
        let flags = closed_faces(&g.verts, &g.tris);
        assert!(flags.iter().all(|&v| v));
        let mut reversed = Geometry::new();
        for (t, area) in g.tris.iter().rev() {
            let [a, b, c] = t.map(|i| g.verts[i as usize]);
            reversed.add_triangle(a, b, c, *area);
        }
        let mut reverse_flags = closed_faces(&reversed.verts, &reversed.tris);
        reverse_flags.reverse();
        assert_eq!(flags, reverse_flags);
    }

    #[test]
    fn classification_tracks_all_public_mutations() {
        let cfg = Config::default();
        let coord = TileCoord::new(0, 0);
        let mut g = Geometry::new();
        crate::testlevel::add_box(&mut g, DVec3::ZERO, DVec3::splat(4.0));
        let check = |g: &Geometry| {
            assert_eq!(
                g.tile_input(coord, &cfg),
                g.tile_input_uncached(coord, &cfg)
            );
        };
        check(&g);
        let ptr = g
            .classification
            .read()
            .unwrap()
            .as_ref()
            .unwrap()
            .closed
            .as_ptr();
        check(&g);
        assert_eq!(
            ptr,
            g.classification
                .read()
                .unwrap()
                .as_ref()
                .unwrap()
                .closed
                .as_ptr()
        );
        g.verts[0].y += 0.25;
        check(&g);
        g.tris[0].0.swap(0, 1);
        check(&g);
        g.tris[1].1 = Area::NONE;
        check(&g);
        g.tris.reverse();
        check(&g);
        g.tris.pop();
        check(&g);
        g.add_triangle(DVec3::ZERO, DVec3::X, DVec3::Z, Area::WALK);
        check(&g);
        g.add_mesh(&[DVec3::ZERO, DVec3::Z, DVec3::X], &[[0, 1, 2]], Area::WALK);
        check(&g);
        check(&g.clone());
        g.verts.clear();
        g.tris.clear();
        check(&g);
    }
}
