//! Skinned bodies (SPEC 9.6): a glTF binary with three skinned detail levels
//! and the rig they're skinned to, validated and flattened for the renderer.

use std::collections::{BTreeMap, BTreeSet};

use glam::{DMat4, DQuat, DVec3, EulerRot, Vec2, Vec3};
use gltf::buffer::Source;
use gltf::mesh::{Mode, Semantic};

use crate::format::{Body, Bone, RigKind, Skeleton, Transform};
use crate::{MaterialId, SkeletonId};

/// Detail levels a body has, full detail first.
pub const LEVELS: usize = 3;
/// The triangle count each level aims at.
pub const TRIANGLES: [usize; LEVELS] = [12_000, 6_000, 3_000];
/// How far a level's triangle count may stray from its aim, as a fraction.
pub const TRIANGLE_TOLERANCE: f64 = 0.25;
/// The shortest and tallest a body may stand, in metres.
pub const HEIGHT_RANGE: (f32, f32) = (1.4, 2.1);
/// How far, in metres, a bone's rest position may lie outside the bounding
/// box of the body's full-detail mesh. Joint centres sit inside the flesh, so
/// a fitted rig needs no slack beyond fitting and rounding error; 5 cm allows
/// that while a rig sized for another body (10% off is 15 cm on a 1.5 m body)
/// fails.
pub const RIG_MARGIN: f64 = 0.05;
/// The most a vertex's joint weights may differ from summing to one.
pub const WEIGHT_TOLERANCE: f32 = 1e-3;

/// A built skinned body.
#[derive(Clone, Debug, PartialEq)]
pub struct BodyData {
    /// Skeleton validation profile.
    pub rig: RigKind,
    /// Front shoulder height above the feet for quadrupeds, in metres.
    pub shoulder_height: Option<f32>,
    /// Mesh extent along the forward axis for quadrupeds, in metres.
    pub body_length: Option<f32>,
    /// The file's name; its skeleton has the same name.
    pub name: String,
    /// The rig, registered as `skeleton/<name>`.
    pub skeleton: SkeletonId,
    /// The detail levels, full detail first ([`LEVELS`] of them).
    pub levels: Vec<BodyLevel>,
    /// Which level to draw by projected size: full detail first, at `below_px` infinity.
    pub lods: Vec<BodyLodData>,
    /// Per skeleton bone, the matrix taking the mesh into the bone's rest
    /// space, column-major (glTF's inverse bind matrices, reordered to the
    /// skeleton's bones).
    pub inverse_bind: Vec<[[f32; 4]; 4]>,
    /// Standing height of the full-detail mesh in metres.
    pub height: f32,
    /// Every part of the glTF, the body first and then the others by name;
    /// `levels` is them dressed in `outfit` (see [`BodyData::dress`]).
    pub parts: Vec<BodyPart>,
    /// The garments any outfit wears, by name; [`BodyPart::covers`] bit `g`
    /// stands for garment `g`.
    pub garments: Vec<String>,
    /// Outfits by name: the garments each wears.
    pub outfits: BTreeMap<String, Vec<String>>,
    /// The outfit `levels` wear, if any.
    pub outfit: Option<String>,
}

/// One part of a body (SPEC 9.6): the body itself, or a mesh fitted and
/// skinned to it (eyes, brows, hair, a garment), at every detail level.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BodyPart {
    /// The part's name: `body`, or the glTF mesh name before `.lod<k>`.
    pub name: String,
    /// The part's detail levels, full detail first ([`LEVELS`] of them).
    pub levels: Vec<BodyLevel>,
    /// Per level, per triangle: bit `g` is set when garment `g` of
    /// [`BodyData::garments`] covers the triangle, which is then left out
    /// while that garment is worn.
    pub covers: Vec<Vec<u64>>,
}

impl BodyData {
    /// The detail levels of the body wearing `outfit` (`None` for no
    /// garments): every part that isn't a garment, the outfit's garments,
    /// and the body's triangles none of them covers, in part order. `None`
    /// if there's no such outfit.
    pub fn dress(&self, outfit: Option<&str>) -> Option<Vec<BodyLevel>> {
        Some(self.dress_garments(self.outfit_garments(outfit)?))
    }

    /// The garments `outfit` wears as a set over [`BodyData::garments`]
    /// (bit `g` for garment `g`); 0 for `None`. `None` if there's no such
    /// outfit.
    pub fn outfit_garments(&self, outfit: Option<&str>) -> Option<u64> {
        let worn: &[String] = match outfit {
            Some(o) => self.outfits.get(o)?,
            None => &[],
        };
        Some(
            self.garments
                .iter()
                .zip(0..64)
                .filter(|(g, _)| worn.contains(g))
                .fold(0u64, |m, (_, bit)| m | (1 << bit)),
        )
    }

    /// The detail levels of the body wearing the garments in `worn` (bit `g`
    /// for garment `g` of [`BodyData::garments`]), like [`BodyData::dress`].
    pub fn dress_garments(&self, worn: u64) -> Vec<BodyLevel> {
        let mut levels = vec![BodyLevel::default(); LEVELS];
        for (p, part) in self.parts.iter().enumerate() {
            let tags = self.part_tags(p);
            if !tags.worn(worn) {
                continue;
            }
            for ((out, level), covers) in levels.iter_mut().zip(&part.levels).zip(&part.covers) {
                out.append(level, |t| {
                    covers.get(t).is_none_or(|c| tags.covers(*c).kept(worn))
                });
            }
        }
        levels
    }

    /// Every part at every level side by side, all its triangles kept, with
    /// what each triangle needs to be drawn: a renderer packs this once and
    /// draws any set of garments as a subset of its triangles
    /// ([`Wardrobe::triangles`]).
    pub fn wardrobe(&self) -> Wardrobe {
        let mut levels = vec![BodyLevel::default(); LEVELS];
        let mut tags = vec![Vec::new(); LEVELS];
        for (p, part) in self.parts.iter().enumerate() {
            let tag = self.part_tags(p);
            for (((out, level), covers), list) in levels
                .iter_mut()
                .zip(&part.levels)
                .zip(&part.covers)
                .zip(&mut tags)
            {
                out.append(level, |_| true);
                list.extend(
                    (0..level.triangles.len())
                        .map(|t| tag.covers(covers.get(t).copied().unwrap_or(0))),
                );
            }
        }
        Wardrobe { levels, tags }
    }

    /// Part `p`'s garment bit, if it is a garment, with no covers.
    fn part_tags(&self, p: usize) -> TriangleTag {
        let name = self.parts.get(p).map_or("", |part| part.name.as_str());
        let garment = self
            .garments
            .iter()
            .position(|g| g == name)
            .and_then(|g| u32::try_from(g).ok())
            .and_then(|g| 1u64.checked_shl(g));
        TriangleTag { garment, covers: 0 }
    }
}

/// What a triangle of a [`Wardrobe`] needs to be drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TriangleTag {
    /// The bit of the garment whose part it belongs to, if any: drawn only
    /// while that garment is worn.
    pub garment: Option<u64>,
    /// The garments that cover it: left out while any of them is worn.
    pub covers: u64,
}

impl TriangleTag {
    fn covers(self, covers: u64) -> Self {
        Self { covers, ..self }
    }

    /// Whether its part is drawn wearing `worn`.
    fn worn(self, worn: u64) -> bool {
        self.garment.is_none_or(|g| worn & g != 0)
    }

    /// Whether the triangle is drawn wearing `worn`.
    pub fn kept(self, worn: u64) -> bool {
        self.worn(worn) && self.covers & worn == 0
    }
}

/// Every part of a body at every level, all triangles kept, and each
/// triangle's [`TriangleTag`] (see [`BodyData::wardrobe`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wardrobe {
    /// The levels, full detail first.
    pub levels: Vec<BodyLevel>,
    /// Per level, per triangle, what drawing it needs.
    pub tags: Vec<Vec<TriangleTag>>,
}

impl Wardrobe {
    /// The triangles of level `level` drawn wearing `worn`, in part order:
    /// the same triangles, in the same order, as
    /// [`BodyData::dress_garments`]`(worn)`, over this level's vertices.
    pub fn triangles(&self, level: usize, worn: u64) -> Vec<[u32; 3]> {
        let (Some(l), Some(tags)) = (self.levels.get(level), self.tags.get(level)) else {
            return Vec::new();
        };
        l.triangles
            .iter()
            .zip(tags)
            .filter(|(_, t)| t.kept(worn))
            .map(|(tri, _)| *tri)
            .collect()
    }
}

/// One detail level: an indexed triangle mesh, each vertex skinned to up to four bones.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BodyLevel {
    /// Rest-pose positions in metres.
    pub positions: Vec<[f32; 3]>,
    /// Unit normals, one per vertex.
    pub normals: Vec<[f32; 3]>,
    /// Texture coordinates across the material's map, 0 to 1 (glTF's
    /// `TEXCOORD_0`, v down the image), one per vertex; zero where the
    /// mesh has none.
    pub uvs: Vec<[f32; 2]>,
    /// Rest-pose metres per unit of u (`dP/du`), averaged over the
    /// vertex's triangles; zero where the mesh has no texture coordinates.
    pub tangents: Vec<[f32; 3]>,
    /// Rest-pose metres per unit of v (`dP/dv`), like `tangents`.
    pub bitangents: Vec<[f32; 3]>,
    /// Bone indices into the skeleton's [`crate::SkeletonData::bones`].
    pub joints: Vec<[u16; 4]>,
    /// The weight of each of `joints`, summing to one.
    pub weights: Vec<[f32; 4]>,
    /// Vertex indices, three per triangle.
    pub triangles: Vec<[u32; 3]>,
    /// The material of each triangle.
    pub materials: Vec<MaterialId>,
}

impl BodyLevel {
    /// Appends `other`'s vertices and those of its triangles `keep` accepts
    /// (by triangle index).
    fn append(&mut self, other: &BodyLevel, keep: impl Fn(usize) -> bool) {
        let base = u32::try_from(self.positions.len()).expect("body levels fit u32 indices");
        self.positions.extend_from_slice(&other.positions);
        self.normals.extend_from_slice(&other.normals);
        self.uvs.extend_from_slice(&other.uvs);
        self.tangents.extend_from_slice(&other.tangents);
        self.bitangents.extend_from_slice(&other.bitangents);
        self.joints.extend_from_slice(&other.joints);
        self.weights.extend_from_slice(&other.weights);
        for (t, (tri, &m)) in other.triangles.iter().zip(&other.materials).enumerate() {
            if keep(t) {
                self.triangles.push(tri.map(|v| v + base));
                self.materials.push(m);
            }
        }
    }

    /// Sets `tangents` and `bitangents` from the positions and texture
    /// coordinates: each triangle's `dP/du` and `dP/dv`, averaged over the
    /// triangles using a vertex. Triangles with no texture area are skipped.
    fn derive_tangents(&mut self) {
        let n = self.positions.len();
        let mut sums = vec![(Vec3::ZERO, Vec3::ZERO, 0.0f32); n];
        let p = |i: usize| Vec3::from_array(self.positions[i]);
        let uv = |i: usize| Vec2::from_array(self.uvs[i]);
        for tri in &self.triangles {
            let [a, b, c] = tri.map(|v| usize::try_from(v).expect("u32 fits usize"));
            let (e1, e2) = (p(b) - p(a), p(c) - p(a));
            let (d1, d2) = (uv(b) - uv(a), uv(c) - uv(a));
            let det = d1.x * d2.y - d2.x * d1.y;
            if det.is_nan() || det.abs() <= 1e-12 {
                continue;
            }
            let du = (e1 * d2.y - e2 * d1.y) / det;
            let dv = (e2 * d1.x - e1 * d2.x) / det;
            if !(du.is_finite() && dv.is_finite()) {
                continue;
            }
            for v in [a, b, c] {
                sums[v].0 += du;
                sums[v].1 += dv;
                sums[v].2 += 1.0;
            }
        }
        (self.tangents, self.bitangents) = sums
            .iter()
            .map(|&(t, b, k)| {
                let k = k.max(1.0);
                ((t / k).to_array(), (b / k).to_array())
            })
            .unzip();
    }
}

/// A body's level of detail.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyLodData {
    /// Projected size in canvas pixels below which this applies.
    pub below_px: f32,
    /// The level to draw, or `None` to draw nothing.
    pub level: Option<usize>,
}

/// The bones an arm hangs from: each arm is its clavicle and every bone
/// below it (upper arm, forearm, hand, fingers and twist bones).
pub const ARM_ROOTS: [&str; 2] = ["clavicle_l", "clavicle_r"];

/// Which of `skeleton`'s bones belong to an arm ([`ARM_ROOTS`] and their
/// descendants), one flag per bone in skeleton order.
pub fn arm_bones(skeleton: &crate::SkeletonData) -> Vec<bool> {
    let mut arm: Vec<bool> = Vec::with_capacity(skeleton.bones.len());
    for bone in &skeleton.bones {
        // Parents come before their children.
        let inherited = bone.parent.is_some_and(|p| arm[p]);
        arm.push(inherited || ARM_ROOTS.contains(&bone.name.as_str()));
    }
    arm
}

/// The triangles of `level` that belong to the arms, in mesh order: those
/// whose three vertices carry, on average, at least half their weight on
/// bones `arm` flags (see [`arm_bones`]). The first-person viewmodel draws
/// a body as these (SPEC 7.7).
pub fn arm_triangles(level: &BodyLevel, arm: &[bool]) -> Vec<[u32; 3]> {
    arm_subset(level, &level.triangles, arm)
}

/// Those of `triangles` (over `level`'s vertices) that belong to the arms,
/// in order, as [`arm_triangles`] picks them: the viewmodel's arms in a
/// garment set other than the body's outfit (see [`Wardrobe`]).
pub fn arm_subset(level: &BodyLevel, triangles: &[[u32; 3]], arm: &[bool]) -> Vec<[u32; 3]> {
    let on_arm = |v: u32| -> f32 {
        let Ok(v) = usize::try_from(v) else {
            return 0.0;
        };
        let (Some(joints), Some(weights)) = (level.joints.get(v), level.weights.get(v)) else {
            return 0.0;
        };
        joints
            .iter()
            .zip(weights)
            .filter(|(j, _)| arm.get(usize::from(**j)).copied().unwrap_or(false))
            .map(|(_, w)| *w)
            .sum()
    };
    triangles
        .iter()
        .filter(|t| t.iter().map(|&v| on_arm(v)).sum::<f32>() >= 1.5)
        .copied()
        .collect()
}

/// A problem in a body file: the text to locate it by, which appearance of
/// that text (from 0), and the message.
pub(crate) type Problem = (String, usize, String);

/// A loaded body: its rig as a skeleton, to register, and the built body
/// (with a placeholder skeleton ID).
pub(crate) struct Loaded {
    pub skeleton: Skeleton,
    pub data: BodyData,
}

/// Validates `body` and the glTF `bytes` it names (`None` if there's no such
/// file) and builds it. `materials` maps every game material to its ID.
pub(crate) fn load(
    name: &str,
    body: &Body,
    bytes: Option<&[u8]>,
    materials: &BTreeMap<String, BodyMaterial>,
) -> Result<Loaded, Vec<Problem>> {
    let mut problems = Vec::new();
    let mesh_at = format!("mesh: {:?}", body.mesh);
    let lods = check_lods(body, &mut problems);
    for (key, material) in &body.materials {
        if !materials.contains_key(material) {
            problems.push((
                format!("{key:?}: {material:?}"),
                0,
                format!("material {material:?} doesn't exist"),
            ));
        }
    }
    let file = &body.mesh;
    if file.contains('/') || !file.ends_with(".glb") {
        problems.push((
            mesh_at,
            0,
            format!("mesh {file:?}: name a .glb file beside the body file"),
        ));
        return Err(problems);
    }
    let Some(bytes) = bytes else {
        problems.push((mesh_at, 0, format!("mesh file {file:?} doesn't exist")));
        return Err(problems);
    };
    let read = match read_kind(bytes, body.rig) {
        Ok(read) => read,
        Err(messages) => {
            for m in messages {
                problems.push((mesh_at.clone(), 0, format!("{file}: {m}")));
            }
            return Err(problems);
        }
    };
    let garments = check_outfits(body, &read.parts, &mut problems);
    let mut parts = Vec::new();
    let mut bases = BTreeSet::new();
    for (part_name, meshes) in read.parts {
        let mut part = BodyPart {
            name: part_name,
            levels: Vec::new(),
            covers: Vec::new(),
        };
        for mesh in meshes {
            let (level, covers) = build_level(
                file,
                &mesh,
                body,
                materials,
                &garments,
                &mut bases,
                &mut problems,
            );
            part.levels.push(level);
            part.covers.push(covers);
        }
        parts.push(part);
    }
    for key in body.materials.keys() {
        if !bases.contains(key) {
            problems.push((
                format!("{key:?}:"),
                0,
                format!("{file} has no glTF material {key:?}"),
            ));
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let mut data = BodyData {
        rig: body.rig,
        shoulder_height: read.shoulder_height,
        body_length: read.body_length,
        name: name.to_string(),
        skeleton: SkeletonId(0),
        levels: Vec::new(),
        lods,
        inverse_bind: read.inverse_bind,
        height: read.height,
        parts,
        garments,
        outfits: body.outfits.clone(),
        outfit: body.outfit.clone(),
    };
    data.levels = data
        .dress(data.outfit.as_deref())
        .expect("the outfit was checked to exist");
    Ok(Loaded {
        skeleton: read.skeleton,
        data,
    })
}

/// The most garments a body's outfits may wear between them: one bit each
/// in [`BodyPart::covers`].
pub const MAX_GARMENTS: usize = 64;

/// What a body needs to know of a game material.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BodyMaterial {
    /// Its ID.
    pub id: MaterialId,
    /// Drawn from both sides: the loader adds a back-facing copy of each triangle.
    pub double_sided: bool,
    /// Sampled from a texture or map set, so its triangles need texture coordinates.
    pub textured: bool,
}

/// Checks the outfits against the glTF's parts and returns every garment
/// they wear, by name.
fn check_outfits(
    body: &Body,
    parts: &[(String, Vec<ReadMesh>)],
    problems: &mut Vec<Problem>,
) -> Vec<String> {
    let mut garments = BTreeSet::new();
    for (outfit, worn) in &body.outfits {
        let at = format!("{outfit:?}:");
        for g in worn {
            if g == BODY_PART {
                problems.push((
                    at.clone(),
                    0,
                    format!("outfit {outfit:?} wears {g:?}: the body itself isn't a garment"),
                ));
            } else if !parts.iter().any(|(p, _)| p == g) {
                let names: Vec<&str> = parts
                    .iter()
                    .map(|(p, _)| p.as_str())
                    .filter(|p| *p != BODY_PART)
                    .collect();
                problems.push((
                    at.clone(),
                    0,
                    format!(
                        "outfit {outfit:?} wears {g:?}, which {} has no part of (it has {})",
                        body.mesh,
                        names.join(", ")
                    ),
                ));
            } else {
                garments.insert(g.clone());
            }
        }
    }
    if let Some(outfit) = &body.outfit
        && !body.outfits.contains_key(outfit)
    {
        let known: Vec<&str> = body.outfits.keys().map(String::as_str).collect();
        problems.push((
            "outfit:".into(),
            0,
            format!(
                "outfit {outfit:?} isn't one of outfits ({})",
                if known.is_empty() {
                    "there are none".to_string()
                } else {
                    known.join(", ")
                }
            ),
        ));
    }
    if garments.len() > MAX_GARMENTS {
        problems.push((
            "outfits".into(),
            0,
            format!(
                "outfits wear {} garments; a body has at most {MAX_GARMENTS}",
                garments.len()
            ),
        ));
    }
    garments.into_iter().collect()
}

/// Builds one detail level of a part from its glTF mesh: maps each
/// primitive's glTF material, records the garments covering its triangles,
/// copies double-sided triangles facing the other way, and derives tangents.
/// Records the glTF material names it maps in `bases`.
fn build_level(
    file: &str,
    mesh: &ReadMesh,
    body: &Body,
    materials: &BTreeMap<String, BodyMaterial>,
    garments: &[String],
    bases: &mut BTreeSet<String>,
    problems: &mut Vec<Problem>,
) -> (BodyLevel, Vec<u64>) {
    let mut level = BodyLevel {
        positions: mesh.positions.clone(),
        normals: mesh.normals.clone(),
        uvs: mesh.uvs.clone(),
        joints: mesh.joints.clone(),
        weights: mesh.weights.clone(),
        ..BodyLevel::default()
    };
    let mut covers = Vec::new();
    let name = &mesh.name;
    for prim in &mesh.primitives {
        let gltf_material = &prim.material;
        let (base, covered) = gltf_material
            .split_once('~')
            .unwrap_or((gltf_material.as_str(), ""));
        let mut mask = 0u64;
        for g in covered.split('+').filter(|g| !g.is_empty()) {
            match garments.iter().position(|x| x == g) {
                Some(bit) => mask |= 1 << bit,
                None => problems.push((
                    format!("{base:?}:"),
                    0,
                    format!(
                        "{file}: mesh {name:?} has glTF material {gltf_material:?}, covered by garment {g:?}, which no outfit wears"
                    ),
                )),
            }
        }
        bases.insert(base.to_string());
        let Some(m) = body.materials.get(base) else {
            problems.push((
                "materials".into(),
                0,
                format!(
                    "{file}: mesh {name:?} uses glTF material {gltf_material:?}, which materials doesn't map"
                ),
            ));
            continue;
        };
        let Some(&mat) = materials.get(m) else {
            // Reported against the materials map already.
            continue;
        };
        if mat.textured && !prim.has_uvs {
            problems.push((
                format!("{base:?}:"),
                0,
                format!(
                    "{file}: mesh {name:?} primitive {} has no TEXCOORD_0, but material {m:?} is textured",
                    prim.index
                ),
            ));
        }
        level
            .materials
            .extend(std::iter::repeat_n(mat.id, prim.triangles.len()));
        level.triangles.extend_from_slice(&prim.triangles);
        covers.extend(std::iter::repeat_n(mask, prim.triangles.len()));
        if mat.double_sided {
            // The primitive's vertices again, facing the other way.
            let back = u32::try_from(level.positions.len()).expect("body levels fit u32 indices");
            let first = u32::try_from(prim.first).expect("body levels fit u32 indices");
            let range = prim.first..prim.first + prim.count;
            level.positions.extend_from_within(range.clone());
            level.uvs.extend_from_within(range.clone());
            level.joints.extend_from_within(range.clone());
            level.weights.extend_from_within(range.clone());
            let flipped: Vec<[f32; 3]> =
                level.normals[range].iter().map(|n| n.map(|x| -x)).collect();
            level.normals.extend(flipped);
            let moved = |v: u32| v - first + back;
            level.triangles.extend(
                prim.triangles
                    .iter()
                    .map(|&[a, b, c]| [moved(a), moved(c), moved(b)]),
            );
            level
                .materials
                .extend(std::iter::repeat_n(mat.id, prim.triangles.len()));
            covers.extend(std::iter::repeat_n(mask, prim.triangles.len()));
        }
    }
    level.derive_tangents();
    (level, covers)
}

/// Checks the `lod` list and returns the levels to draw, full detail first.
fn check_lods(body: &Body, problems: &mut Vec<Problem>) -> Vec<BodyLodData> {
    let mut lods = vec![BodyLodData {
        below_px: f32::INFINITY,
        level: Some(0),
    }];
    let mut last = f32::INFINITY;
    let mut last_level = 0;
    for (i, lod) in body.lod.iter().enumerate() {
        let at = || ("below_px".to_string(), i);
        if !(lod.below_px > 0.0 && lod.below_px < last) {
            let (near, n) = at();
            problems.push((
                near,
                n,
                "lod below_px values must be positive and decreasing".into(),
            ));
        }
        last = lod.below_px;
        let level = match (lod.mesh, lod.cull) {
            (Some(m), false) => {
                let m = usize::try_from(m).unwrap_or(usize::MAX);
                if !(1..LEVELS).contains(&m) || m < last_level {
                    let (near, n) = at();
                    problems.push((
                        near,
                        n,
                        format!(
                            "lod mesh must be 1 to {} and not fall back to more detail",
                            LEVELS - 1
                        ),
                    ));
                }
                last_level = m;
                Some(m)
            }
            (None, true) => None,
            _ => {
                let (near, n) = at();
                problems.push((near, n, "a body lod either names a mesh or culls".into()));
                None
            }
        };
        lods.push(BodyLodData {
            below_px: lod.below_px,
            level,
        });
    }
    lods
}

/// What a valid glTF body holds.
struct Read {
    shoulder_height: Option<f32>,
    body_length: Option<f32>,
    skeleton: Skeleton,
    inverse_bind: Vec<[[f32; 4]; 4]>,
    /// Each part's meshes, full detail first: the body, then the rest by name.
    parts: Vec<(String, Vec<ReadMesh>)>,
    height: f32,
}

/// The part every body has: the body itself.
pub const BODY_PART: &str = "body";

/// One glTF mesh: its vertices, joints remapped to skeleton bones, and its
/// triangles by primitive.
struct ReadMesh {
    name: String,
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    joints: Vec<[u16; 4]>,
    weights: Vec<[f32; 4]>,
    primitives: Vec<ReadPrim>,
}

/// One glTF primitive: its glTF material name, the vertices it adds to the
/// mesh, and its triangles (indexing the mesh's vertices).
struct ReadPrim {
    index: usize,
    material: String,
    first: usize,
    count: usize,
    has_uvs: bool,
    triangles: Vec<[u32; 3]>,
}

/// Splits a glTF mesh name `<part>.lod<k>` into the part and the level.
fn part_level(name: &str) -> Option<(&str, usize)> {
    let (part, lod) = name.rsplit_once(".lod")?;
    let level: usize = lod.parse().ok()?;
    let ok = !part.is_empty()
        && part
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        && level < LEVELS
        && lod == level.to_string();
    ok.then_some((part, level))
}

/// Parses and checks the glTF binary, returning every problem found.
fn read_kind(bytes: &[u8], kind: RigKind) -> Result<Read, Vec<String>> {
    if !bytes.starts_with(b"glTF") {
        return Err(vec!["isn't a glTF binary (.glb)".into()]);
    }
    let gltf = gltf::Gltf::from_slice(bytes)
        .map_err(|e| vec![format!("isn't a valid glTF binary: {e}")])?;
    let blob = gltf.blob.as_deref();
    for buffer in gltf.buffers() {
        if !matches!(buffer.source(), Source::Bin) || blob.is_none() {
            return Err(vec![format!(
                "buffer {} isn't embedded; export a .glb with its data inside",
                buffer.index()
            )]);
        }
    }
    let get = |buffer: gltf::Buffer<'_>| match buffer.source() {
        Source::Bin => blob,
        Source::Uri(_) => None,
    };

    let skins: Vec<gltf::Skin<'_>> = gltf.skins().collect();
    let [skin] = skins.as_slice() else {
        return Err(vec![format!(
            "has {} skins; a body is skinned to one rig",
            skins.len()
        )]);
    };
    let (skeleton, bone_of, inverse_bind) = rig(&gltf, skin, get)?;

    let meshes: Vec<gltf::Mesh<'_>> = gltf.meshes().collect();
    let mut problems = Vec::new();
    // Part name -> its meshes by level.
    let mut by_part: BTreeMap<String, [Option<ReadMesh>; LEVELS]> = BTreeMap::new();
    for mesh in &meshes {
        let i = mesh.index();
        let name = mesh.name().unwrap_or("");
        let Some((part, level)) = part_level(name) else {
            problems.push(format!(
                "mesh {i} is named {name:?}; name each mesh <part>.lod<k>, k 0 to {}, such as \"body.lod0\" (part names are lowercase letters, digits and _)",
                LEVELS - 1
            ));
            continue;
        };
        let slots = by_part.entry(part.to_string()).or_default();
        if slots[level].is_some() {
            problems.push(format!("two meshes are named {name:?}"));
            continue;
        }
        let users: Vec<gltf::Node<'_>> = gltf
            .nodes()
            .filter(|n| n.mesh().is_some_and(|m| m.index() == i))
            .collect();
        if users.is_empty()
            || users
                .iter()
                .any(|n| n.skin().is_none_or(|s| s.index() != skin.index()))
        {
            problems.push(format!("mesh {name:?} isn't skinned to the rig"));
        }
        match read_mesh(mesh, &bone_of, get) {
            Ok(m) => slots[level] = Some(m),
            Err(mut p) => problems.append(&mut p),
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    if !by_part.contains_key(BODY_PART) {
        let names: Vec<&str> = by_part.keys().map(String::as_str).collect();
        return Err(vec![format!(
            "has no {BODY_PART:?} part (meshes \"body.lod0\" to \"body.lod{}\"); its parts are {}",
            LEVELS - 1,
            if names.is_empty() {
                "none".to_string()
            } else {
                names.join(", ")
            }
        )]);
    }
    let mut parts: Vec<(String, Vec<ReadMesh>)> = Vec::new();
    for (part, slots) in by_part {
        let mut levels = Vec::new();
        for (k, slot) in slots.into_iter().enumerate() {
            match slot {
                Some(m) => levels.push(m),
                None => problems.push(format!(
                    "part {part:?} has no mesh \"{part}.lod{k}\"; every part has {LEVELS} detail levels"
                )),
            }
        }
        if levels.len() != LEVELS {
            continue;
        }
        let tris: Vec<usize> = levels
            .iter()
            .map(|m| m.primitives.iter().map(|p| p.triangles.len()).sum())
            .collect();
        if part == BODY_PART {
            let budget = match kind {
                RigKind::Humanoid => TRIANGLES,
                RigKind::Quadruped => [6_000, 3_000, 1_500],
            };
            for (k, (&have, &want)) in tris.iter().zip(&budget).enumerate() {
                let slack = (want as f64 * TRIANGLE_TOLERANCE) as usize;
                if have.abs_diff(want) > slack {
                    problems.push(format!(
                        "mesh \"body.lod{k}\" has {have} triangles; detail level {k} has about {want} (within {}%)",
                        (TRIANGLE_TOLERANCE * 100.0) as u32
                    ));
                }
            }
        } else if let Some(k) = (1..LEVELS).find(|&k| tris[k] > tris[k - 1]) {
            problems.push(format!(
                "mesh \"{part}.lod{k}\" has {} triangles, more than \"{part}.lod{}\"'s {}; detail falls with each level",
                tris[k],
                k - 1,
                tris[k - 1]
            ));
        }
        if part == BODY_PART {
            parts.insert(0, (part, levels));
        } else {
            parts.push((part, levels));
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let full = &parts[0].1[0];
    let ys = full.positions.iter().map(|p| p[1]);
    let (lo, hi) = ys.fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), y| {
        (lo.min(y), hi.max(y))
    });
    let height = hi - lo;
    if kind == RigKind::Humanoid && !(HEIGHT_RANGE.0..=HEIGHT_RANGE.1).contains(&height) {
        return Err(vec![format!(
            "the body is {height:.3} m tall; a body is {} to {} m",
            HEIGHT_RANGE.0, HEIGHT_RANGE.1
        )]);
    }
    rig_fits(&skeleton, &full.positions)?;
    let (shoulder_height, body_length) = if kind == RigKind::Quadruped {
        let (shoulder, length) = quadruped(&skeleton, &full.positions)?;
        (Some(shoulder), Some(length))
    } else {
        (None, None)
    };
    Ok(Read {
        shoulder_height,
        body_length,
        skeleton,
        inverse_bind,
        parts,
        height,
    })
}

/// Checks that every bone's rest position, composed to body space, lies
/// inside the mesh's bounding box grown by [`RIG_MARGIN`]; the error names
/// the bone furthest outside it.
fn rig_fits(skeleton: &Skeleton, positions: &[[f32; 3]]) -> Result<(), Vec<String>> {
    let (lo, hi) = positions
        .iter()
        .fold((DVec3::INFINITY, DVec3::NEG_INFINITY), |(lo, hi), p| {
            let p = DVec3::from_array(p.map(f64::from));
            (lo.min(p), hi.max(p))
        });
    let mut world: Vec<(&str, DMat4)> = Vec::with_capacity(skeleton.bones.len());
    let mut worst: Option<(&str, DVec3, f64)> = None;
    for bone in &skeleton.bones {
        let at = &bone.at;
        let local = DMat4::from_scale_rotation_translation(
            DVec3::from_array(at.scale.map(f64::from)),
            at.rotation(),
            at.position(),
        );
        let parent = bone
            .parent
            .as_deref()
            .and_then(|p| world.iter().find(|(n, _)| *n == p))
            .map_or(DMat4::IDENTITY, |(_, m)| *m);
        let m = parent * local;
        let pos = m.w_axis.truncate();
        let out = (lo - pos).max(pos - hi).max(DVec3::ZERO).max_element();
        if out > RIG_MARGIN && worst.is_none_or(|(_, _, w)| out > w) {
            worst = Some((&bone.name, pos, out));
        }
        world.push((&bone.name, m));
    }
    match worst {
        None => Ok(()),
        Some((name, p, out)) => Err(vec![format!(
            "bone {name:?} rests at ({:.3}, {:.3}, {:.3}), {:.3} m outside the mesh's box ({:.3}, {:.3}, {:.3}) to ({:.3}, {:.3}, {:.3}) grown by {RIG_MARGIN} m; fit the rig to this body",
            p.x, p.y, p.z, out, lo.x, lo.y, lo.z, hi.x, hi.y, hi.z
        )]),
    }
}

/// Checks the quadruped contract in body space (+Y up, -Z forward).
fn quadruped(skeleton: &Skeleton, positions: &[[f32; 3]]) -> Result<(f32, f32), Vec<String>> {
    let mut required = vec![
        ("pelvis".to_string(), None),
        ("spine_01".to_string(), Some("pelvis".to_string())),
        ("spine_02".to_string(), Some("spine_01".to_string())),
        ("spine_03".to_string(), Some("spine_02".to_string())),
        ("neck".to_string(), Some("spine_03".to_string())),
        ("head".to_string(), Some("neck".to_string())),
        ("jaw".to_string(), Some("head".to_string())),
        ("tail_01".to_string(), Some("pelvis".to_string())),
        ("tail_02".to_string(), Some("tail_01".to_string())),
        ("tail_03".to_string(), Some("tail_02".to_string())),
    ];
    for leg in ["fl", "fr", "hl", "hr"] {
        let mut parent = if leg.starts_with('f') {
            "spine_03"
        } else {
            "pelvis"
        }
        .to_string();
        for part in ["upperleg", "lowerleg", "foot", "toe"] {
            let name = format!("{part}_{leg}");
            required.push((name.clone(), Some(parent)));
            parent = name;
        }
    }
    let mut errors = Vec::new();
    for (name, parent) in required {
        match skeleton.bones.iter().find(|b| b.name == name) {
            None => errors.push(format!("quadruped is missing bone {name:?}")),
            Some(b) if b.parent != parent => errors.push(format!(
                "quadruped bone {name:?} must have parent {parent:?}, has {:?}",
                b.parent
            )),
            _ => {}
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    let mut world: BTreeMap<&str, DMat4> = BTreeMap::new();
    for b in &skeleton.bones {
        let local = DMat4::from_scale_rotation_translation(
            DVec3::from_array(b.at.scale.map(f64::from)),
            b.at.rotation(),
            b.at.position(),
        );
        let parent = b
            .parent
            .as_deref()
            .and_then(|p| world.get(p))
            .copied()
            .unwrap_or(DMat4::IDENTITY);
        world.insert(&b.name, parent * local);
    }
    let point = |name: &str| world[name].w_axis.truncate();
    let feet = ["foot_fl", "foot_fr", "foot_hl", "foot_hr"].map(|n| point(n).y);
    let floor = feet.into_iter().fold(f64::INFINITY, f64::min);
    let shoulder = point("upperleg_fl").y.max(point("upperleg_fr").y) - floor;
    if !(0.6..=1.0).contains(&shoulder) {
        errors.push(format!(
            "quadruped shoulder height is {shoulder:.3} m; must be 0.6 to 1 m"
        ));
    }
    let (lo, hi) = positions
        .iter()
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
            (lo.min(p[2]), hi.max(p[2]))
        });
    let length = hi - lo;
    if !(0.8..=2.5).contains(&length) {
        errors.push(format!(
            "quadruped body length is {length:.3} m; must be 0.8 to 2.5 m"
        ));
    }
    for leg in ["fl", "fr", "hl", "hr"] {
        let upper = point(&format!("upperleg_{leg}"));
        let foot = point(&format!("foot_{leg}"));
        let toe = point(&format!("toe_{leg}"));
        let left = leg.ends_with('l');
        let wrong_side = ["upperleg", "lowerleg", "foot", "toe"].iter().any(|part| {
            let x = point(&format!("{part}_{leg}")).x;
            if left { x >= 0.0 } else { x <= 0.0 }
        });
        if upper.y <= foot.y || toe.z >= foot.z || wrong_side {
            errors.push(format!(
                "quadruped leg {leg} must have +Y up, -Z toes, -X left and +X right (strict sides)"
            ));
        }
    }
    if point("head").z >= point("neck").z
        || point("spine_03").z >= point("pelvis").z
        || point("tail_03").z <= point("pelvis").z
    {
        errors.push("quadruped must face -Z with its tail behind the pelvis".into());
    }
    if errors.is_empty() {
        Ok((shoulder as f32, length))
    } else {
        Err(errors)
    }
}

/// A skeleton built from the skin's joints, the bone index of each joint (in
/// skin order), and each bone's inverse bind matrix.
type Rig = (Skeleton, Vec<u16>, Vec<[[f32; 4]; 4]>);

/// Builds the skeleton from the skin's joints: they must form one tree. Bones
/// are in depth-first order from the root, so parents come first. The root's
/// rest transform includes every node above it.
fn rig<'s>(
    gltf: &gltf::Gltf,
    skin: &gltf::Skin<'_>,
    get: impl Clone + Fn(gltf::Buffer<'_>) -> Option<&'s [u8]>,
) -> Result<Rig, Vec<String>> {
    let nodes: Vec<gltf::Node<'_>> = gltf.nodes().collect();
    let mut parent: Vec<Option<usize>> = vec![None; nodes.len()];
    for node in &nodes {
        for child in node.children() {
            parent[child.index()] = Some(node.index());
        }
    }
    let joints: Vec<usize> = skin.joints().map(|n| n.index()).collect();
    if joints.is_empty() {
        return Err(vec!["the rig has no joints".into()]);
    }
    if joints.len() > usize::from(u16::MAX) {
        return Err(vec![format!("the rig has {} joints", joints.len())]);
    }
    let mut problems = Vec::new();
    let mut slot: BTreeMap<usize, usize> = BTreeMap::new();
    for (j, &node) in joints.iter().enumerate() {
        if slot.insert(node, j).is_some() {
            problems.push(format!("node {node} is a joint twice"));
        }
    }
    let name = |node: usize| nodes[node].name().unwrap_or("").to_string();
    for &node in &joints {
        if nodes[node].name().is_none_or(str::is_empty) {
            problems.push(format!("joint node {node} has no name"));
        }
    }
    let roots: Vec<usize> = joints
        .iter()
        .copied()
        .filter(|&n| parent[n].is_none_or(|p| !slot.contains_key(&p)))
        .collect();
    if roots.len() != 1 {
        let names: Vec<String> = roots.iter().map(|&n| format!("{:?}", name(n))).collect();
        problems.push(format!(
            "the joints don't form one tree: {} roots ({})",
            roots.len(),
            names.join(", ")
        ));
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let root = roots[0];

    // Depth-first from the root, children in file order.
    let mut order = Vec::new();
    let mut seen = BTreeSet::new();
    let mut stack = vec![root];
    while let Some(n) = stack.pop() {
        if !seen.insert(n) {
            continue;
        }
        order.push(n);
        let kids: Vec<usize> = nodes[n]
            .children()
            .map(|c| c.index())
            .filter(|c| slot.contains_key(c))
            .collect();
        stack.extend(kids.into_iter().rev());
    }
    if order.len() != joints.len() {
        return Err(vec![format!(
            "the joints don't form one tree: {} of {} are below the root {:?}",
            order.len(),
            joints.len(),
            name(root)
        )]);
    }

    // The root's rest transform is its world transform.
    let mut world = local(&nodes[root]);
    let mut up = parent[root];
    let mut guard = 0;
    while let Some(p) = up {
        world = local(&nodes[p]) * world;
        up = parent[p];
        guard += 1;
        if guard > nodes.len() {
            return Err(vec!["the node hierarchy has a cycle".into()]);
        }
    }

    let mut bone_of = vec![0u16; joints.len()];
    let mut bones = Vec::new();
    for (b, &n) in order.iter().enumerate() {
        bone_of[slot[&n]] = u16::try_from(b).expect("joint count was checked to fit u16");
        let at = if n == root {
            let (s, r, t) = world.to_scale_rotation_translation();
            transform(t, r, s)
        } else {
            let (t, r, s) = nodes[n].transform().decomposed();
            transform(
                DVec3::from_array(t.map(f64::from)),
                DQuat::from_array(r.map(f64::from)),
                DVec3::from_array(s.map(f64::from)),
            )
        };
        bones.push(Bone {
            name: name(n),
            parent: (n != root).then(|| parent[n].map(name)).flatten(),
            at,
        });
    }

    let identity = DMat4::IDENTITY
        .to_cols_array_2d()
        .map(|c| c.map(|v| v as f32));
    let mut inverse_bind = vec![identity; joints.len()];
    if skin.inverse_bind_matrices().is_some() {
        let Some(ibm) = skin.reader(get).read_inverse_bind_matrices() else {
            return Err(vec!["the rig's inverse bind matrices can't be read".into()]);
        };
        let ibm: Vec<[[f32; 4]; 4]> = ibm.collect();
        if ibm.len() != joints.len() {
            return Err(vec![format!(
                "the rig has {} joints but {} inverse bind matrices",
                joints.len(),
                ibm.len()
            )]);
        }
        for (j, m) in ibm.into_iter().enumerate() {
            if m.iter().flatten().any(|v| !v.is_finite()) {
                return Err(vec![format!(
                    "joint {:?}'s inverse bind matrix isn't finite",
                    name(joints[j])
                )]);
            }
            inverse_bind[usize::from(bone_of[j])] = m;
        }
    }
    Ok((Skeleton { bones }, bone_of, inverse_bind))
}

/// A node's local transform.
fn local(node: &gltf::Node<'_>) -> DMat4 {
    let m = node.transform().matrix();
    DMat4::from_cols_array_2d(&m.map(|c| c.map(f64::from)))
}

/// A rest transform in the text convention: degrees of yaw, pitch and roll.
fn transform(t: DVec3, r: DQuat, s: DVec3) -> Transform {
    let (yaw, pitch, neg_roll) = r.normalize().to_euler(EulerRot::YXZ);
    // Degrees and metres of a rig are far inside f32's range.
    Transform {
        pos: t.to_array().map(|v| v as f32),
        rot: [yaw, pitch, -neg_roll].map(|a| a.to_degrees() as f32),
        scale: s.to_array().map(|v| v as f32),
    }
}

/// Reads one mesh's primitives into one vertex list, checking every vertex.
fn read_mesh<'s>(
    mesh: &gltf::Mesh<'_>,
    bone_of: &[u16],
    get: impl Clone + Fn(gltf::Buffer<'_>) -> Option<&'s [u8]>,
) -> Result<ReadMesh, Vec<String>> {
    let name = mesh.name().unwrap_or("").to_string();
    let mut problems = Vec::new();
    let mut out = ReadMesh {
        name: name.clone(),
        positions: Vec::new(),
        normals: Vec::new(),
        uvs: Vec::new(),
        joints: Vec::new(),
        weights: Vec::new(),
        primitives: Vec::new(),
    };
    for prim in mesh.primitives() {
        let p = prim.index();
        let at = format!("mesh {name:?} primitive {p}");
        if prim.mode() != Mode::Triangles {
            problems.push(format!("{at} isn't a triangle list"));
            continue;
        }
        let Some(material) = prim.material().name().map(str::to_string) else {
            problems.push(format!(
                "{at} has no named material; give it one and map it in materials"
            ));
            continue;
        };
        let reader = prim.reader(get.clone());
        let Some(positions) = reader.read_positions() else {
            problems.push(format!("{at} has no positions"));
            continue;
        };
        let positions: Vec<[f32; 3]> = positions.collect();
        let base = out.positions.len();
        let count = positions.len();
        if prim.get(&Semantic::Normals).is_none() {
            problems.push(format!("{at} has no normals: every vertex needs a normal"));
            continue;
        }
        let normals: Vec<[f32; 3]> = reader
            .read_normals()
            .map(Iterator::collect)
            .unwrap_or_default();
        let (Some(joints), Some(weights)) = (reader.read_joints(0), reader.read_weights(0)) else {
            problems.push(format!(
                "{at} isn't skinned: it needs JOINTS_0 and WEIGHTS_0"
            ));
            continue;
        };
        let joints: Vec<[u16; 4]> = joints.into_u16().collect();
        let weights: Vec<[f32; 4]> = weights.into_f32().collect();
        let uvs: Option<Vec<[f32; 2]>> = reader.read_tex_coords(0).map(|t| t.into_f32().collect());
        let has_uvs = uvs.is_some();
        let uvs = uvs.unwrap_or_else(|| vec![[0.0; 2]; count]);
        if normals.len() != count
            || joints.len() != count
            || weights.len() != count
            || uvs.len() != count
        {
            problems.push(format!(
                "{at}: its normals, texture coordinates, joints and weights don't match its {count} positions"
            ));
            continue;
        }
        if let Some(v) = uvs
            .iter()
            .position(|t| t.iter().any(|x| !x.is_finite() || x.abs() > 1e3))
        {
            problems.push(format!(
                "{at}: vertex {v}'s texture coordinates aren't finite and within 1000"
            ));
        }
        // Later sets hold a fifth weight and up.
        let mut set = 1;
        while let Some(more) = reader.read_weights(set) {
            if let Some(v) = more.into_f32().position(|w| w.iter().any(|&x| x != 0.0)) {
                problems.push(format!("{at}: vertex {v} has more than four joint weights"));
            }
            set += 1;
        }
        let mut first = |what: &str, v: usize| {
            problems.push(format!("{at}: vertex {v} {what}"));
        };
        if let Some(v) = positions
            .iter()
            .position(|p| p.iter().any(|x| !x.is_finite() || x.abs() > 1e4))
        {
            first("isn't finite and within 10 km", v);
        }
        if let Some(v) = normals.iter().position(|n| {
            let len2: f32 = n.iter().map(|x| x * x).sum();
            !(len2.is_finite() && len2 > 1e-6)
        }) {
            first("has no normal (its normal is zero or not finite)", v);
        }
        if let Some(v) = weights.iter().position(|w| {
            let sum: f32 = w.iter().sum();
            w.iter().any(|x| !(x.is_finite() && *x >= 0.0)) || (sum - 1.0).abs() > WEIGHT_TOLERANCE
        }) {
            let sum: f32 = weights[v].iter().sum();
            first(
                &format!("has joint weights summing to {sum}, not 1 (within {WEIGHT_TOLERANCE})"),
                v,
            );
        }
        if let Some(v) = joints
            .iter()
            .position(|j| j.iter().any(|&k| usize::from(k) >= bone_of.len()))
        {
            first(
                &format!("names a joint past the rig's {}", bone_of.len()),
                v,
            );
        }
        let indices: Vec<u32> = match reader.read_indices() {
            Some(ix) => ix.into_u32().collect(),
            None => (0..u32::try_from(count).unwrap_or(u32::MAX)).collect(),
        };
        if !indices.len().is_multiple_of(3) {
            problems.push(format!("{at}: its index count isn't a multiple of 3"));
        }
        if let Some(&bad) = indices.iter().find(|&&ix| ix as usize >= count) {
            problems.push(format!("{at}: index {bad} is past its {count} vertices"));
        }
        if !problems.is_empty() {
            continue;
        }
        let offset = u32::try_from(base).map_err(|_| vec![format!("{at}: too many vertices")])?;
        let triangles = indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| [t[0] + offset, t[1] + offset, t[2] + offset])
            .collect();
        out.positions.extend(positions);
        out.normals.extend(normals.into_iter().map(|n| {
            let len = n.iter().map(|x| x * x).sum::<f32>().sqrt();
            n.map(|x| x / len)
        }));
        // Zero-weight slots point at the root, so every index is a bone.
        out.joints.extend(joints.iter().zip(&weights).map(|(j, w)| {
            std::array::from_fn(|k| {
                if w[k] == 0.0 {
                    0
                } else {
                    bone_of[usize::from(j[k])]
                }
            })
        }));
        out.weights.extend(weights);
        out.uvs.extend(uvs);
        out.primitives.push(ReadPrim {
            index: p,
            material,
            first: base,
            count,
            has_uvs,
            triangles,
        });
    }
    if problems.is_empty() {
        Ok(out)
    } else {
        Err(problems)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use glam::{DQuat, DVec3};

    use super::*;

    #[test]
    fn quadruped_rejects_bad_hierarchy_size_and_axes() {
        let read = read_kind(
            include_bytes!("../../../games/demo/assets/body/yard_wolf.glb"),
            RigKind::Quadruped,
        )
        .unwrap();
        let positions = &read.parts[0].1[0].positions;
        for (name, parent) in [
            ("head", Some("pelvis")),
            ("upperleg_fl", Some("pelvis")),
            ("pelvis", Some("head")),
        ] {
            let mut skeleton = read.skeleton.clone();
            skeleton
                .bones
                .iter_mut()
                .find(|b| b.name == name)
                .unwrap()
                .parent = parent.map(str::to_string);
            let err = quadruped(&skeleton, positions).unwrap_err().join("\n");
            assert!(err.contains(name) && err.contains("parent"), "{err}");
        }
        let mut missing = read.skeleton.clone();
        missing.bones.retain(|b| b.name != "jaw");
        assert!(quadruped(&missing, positions).unwrap_err()[0].contains("missing bone \"jaw\""));
        for scale in [0.5, 1.5] {
            let mut skeleton = read.skeleton.clone();
            for bone in &mut skeleton.bones {
                bone.at.pos = bone.at.pos.map(|v| v * scale);
            }
            assert!(
                quadruped(&skeleton, positions)
                    .unwrap_err()
                    .iter()
                    .any(|e| e.contains("shoulder height"))
            );
        }
        let long: Vec<_> = positions.iter().map(|p| [p[0], p[1], p[2] * 2.0]).collect();
        assert!(
            quadruped(&read.skeleton, &long)
                .unwrap_err()
                .iter()
                .any(|e| e.contains("body length"))
        );
        let mut backwards = read.skeleton.clone();
        for bone in &mut backwards.bones {
            bone.at.rot = [0.0; 3];
            bone.at.pos[2] = -bone.at.pos[2];
        }
        assert!(quadruped(&backwards, positions).is_err());
    }

    #[test]
    fn quadruped_rejects_centreline_and_wrong_side_joints() {
        let read = read_kind(
            include_bytes!("../../../games/demo/assets/body/yard_wolf.glb"),
            RigKind::Quadruped,
        )
        .unwrap();
        let positions = &read.parts[0].1[0].positions;
        let mut rest = Vec::new();
        for bone in &read.skeleton.bones {
            let local = DMat4::from_scale_rotation_translation(
                DVec3::from_array(bone.at.scale.map(f64::from)),
                bone.at.rotation(),
                bone.at.position(),
            );
            let parent = bone
                .parent
                .as_ref()
                .map(|name| {
                    let index = read
                        .skeleton
                        .bones
                        .iter()
                        .position(|b| &b.name == name)
                        .unwrap();
                    rest[index]
                })
                .unwrap_or(DMat4::IDENTITY);
            rest.push(parent * local);
        }
        for leg in ["fl", "fr", "hl", "hr"] {
            for part in ["upperleg", "lowerleg", "foot", "toe"] {
                let name = format!("{part}_{leg}");
                let index = read
                    .skeleton
                    .bones
                    .iter()
                    .position(|b| b.name == name)
                    .unwrap();
                for target in [0.0, if leg.ends_with('l') { 0.1 } else { -0.1 }] {
                    let mut skeleton = read.skeleton.clone();
                    // Express this fixture with translation-only bones so X = 0
                    // is exact, without roundoff from inverse rest rotations.
                    let points: Vec<_> =
                        rest.iter().map(|m| m.w_axis.truncate().as_vec3()).collect();
                    for (i, bone) in skeleton.bones.iter_mut().enumerate() {
                        let parent = bone
                            .parent
                            .as_ref()
                            .map(|name| {
                                let j = read
                                    .skeleton
                                    .bones
                                    .iter()
                                    .position(|b| &b.name == name)
                                    .unwrap();
                                points[j]
                            })
                            .unwrap_or(glam::Vec3::ZERO);
                        bone.at.pos = (points[i] - parent).to_array();
                        bone.at.rot = [0.0; 3];
                        bone.at.scale = [1.0; 3];
                    }
                    let parent = skeleton.bones[index].parent.as_ref().unwrap();
                    let parent_index = skeleton
                        .bones
                        .iter()
                        .position(|b| &b.name == parent)
                        .unwrap();
                    skeleton.bones[index].at.pos[0] = target - points[parent_index].x;
                    let errors = quadruped(&skeleton, positions).expect_err(&name);
                    assert!(
                        errors.iter().any(|e| e.contains(&format!("leg {leg}"))),
                        "{name}: {errors:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn quadruped_budget_errors_name_the_asset() {
        let spec = Spec {
            triangles: vec![6000, 3000, 500],
            ..Spec::default()
        };
        let mut text = sources(&[]);
        text.retain(|(p, _)| *p != "body/w.ron");
        text.push((
            "body/w.ron",
            "Body(rig: Quadruped, mesh: \"w.glb\", materials: {\"skin\": \"skin\"})",
        ));
        let bytes = glb(&spec);
        let err = crate::AssetSet::build_with(&text, &[("body/w.glb", &bytes)])
            .err()
            .unwrap()
            .to_string();
        assert!(
            err.contains("body/w.ron") && err.contains("about 1500"),
            "{err}"
        );
    }
    use crate::AssetSet;
    use crate::library::validate_with;

    /// How a test body's glTF differs from a valid one.
    #[derive(Clone)]
    pub(crate) struct Spec {
        /// Triangles per mesh, one mesh each.
        pub triangles: Vec<usize>,
        pub height: f32,
        pub normals: bool,
        pub normal: [f32; 3],
        /// The weights of joints 0 and 1 at every vertex.
        pub weights: [f32; 2],
        /// A nonzero WEIGHTS_1: a fifth influence.
        pub fifth_weight: bool,
        /// A third joint outside the root's tree.
        pub two_roots: bool,
        pub material: &'static str,
        /// How much larger than the mesh the rig's translations are.
        pub rig_scale: f32,
        /// The body's meshes are named `<body_name>.lod<k>`.
        pub body_name: &'static str,
        /// Texture coordinates on every mesh.
        pub uvs: bool,
        /// More parts: name, triangles per level, glTF material.
        pub parts: Vec<(&'static str, Vec<usize>, &'static str)>,
    }

    impl Default for Spec {
        fn default() -> Self {
            Self {
                triangles: TRIANGLES.to_vec(),
                height: 1.7,
                normals: true,
                normal: [0.0, 0.0, 1.0],
                weights: [0.25, 0.75],
                fifth_weight: false,
                two_roots: false,
                material: "skin",
                rig_scale: 1.0,
                body_name: "body",
                uvs: true,
                parts: Vec::new(),
            }
        }
    }

    /// The child joint's rest rotation: 90 degrees about +Y.
    const CHILD_ROT: [f32; 4] = [
        0.0,
        std::f32::consts::FRAC_1_SQRT_2,
        0.0,
        std::f32::consts::FRAC_1_SQRT_2,
    ];

    /// The binary chunk being written, with its views and accessors as JSON.
    #[derive(Default)]
    struct Bin {
        data: Vec<u8>,
        views: Vec<String>,
        accessors: Vec<String>,
    }

    impl Bin {
        fn push(
            &mut self,
            bytes: &[u8],
            component: u32,
            count: usize,
            ty: &str,
            extra: &str,
        ) -> usize {
            let offset = self.data.len();
            self.data.extend_from_slice(bytes);
            self.views.push(format!(
                r#"{{"buffer":0,"byteOffset":{offset},"byteLength":{}}}"#,
                bytes.len()
            ));
            self.accessors.push(format!(
                r#"{{"bufferView":{},"componentType":{component},"count":{count},"type":"{ty}"{extra}}}"#,
                self.views.len() - 1
            ));
            self.accessors.len() - 1
        }
    }

    fn f32s(v: impl IntoIterator<Item = f32>) -> Vec<u8> {
        v.into_iter().flat_map(f32::to_le_bytes).collect()
    }

    /// One skinned mesh named `name` in glTF material `material`: a vertical
    /// strip of `tris` triangles, `height` tall, its texture coordinates
    /// running 0 to 1 across and down it.
    fn strip(bin: &mut Bin, s: &Spec, name: &str, tris: usize, material: usize) -> String {
        let quads = tris / 2;
        let n = 2 * (quads + 1);
        let step = s.height / quads as f32;
        let positions = f32s((0..=quads).flat_map(|k| {
            let y = k as f32 * step;
            [0.0, y, 0.0, 0.1, y, 0.0]
        }));
        let p = bin.push(
            &positions,
            5126,
            n,
            "VEC3",
            &format!(r#","min":[0,0,0],"max":[0.1,{},0]"#, quads as f32 * step),
        );
        let normals = f32s((0..n).flat_map(|_| s.normal));
        let nrm = bin.push(&normals, 5126, n, "VEC3", "");
        let joints: Vec<u8> = (0..n)
            .flat_map(|_| [0u16, 1, 0, 0])
            .flat_map(u16::to_le_bytes)
            .collect();
        let j = bin.push(&joints, 5123, n, "VEC4", "");
        let weights = f32s((0..n).flat_map(|_| [s.weights[0], s.weights[1], 0.0, 0.0]));
        let w = bin.push(&weights, 5126, n, "VEC4", "");
        let indices: Vec<u8> = (0..quads)
            .flat_map(|k| {
                let a = 2 * u32::try_from(k).expect("test meshes are small");
                [a, a + 1, a + 2, a + 1, a + 3, a + 2]
            })
            .flat_map(u32::to_le_bytes)
            .collect();
        let i = bin.push(&indices, 5125, quads * 6, "SCALAR", "");
        let mut attributes = format!(r#""POSITION":{p},"JOINTS_0":{j},"WEIGHTS_0":{w}"#);
        if s.normals {
            attributes.push_str(&format!(r#","NORMAL":{nrm}"#));
        }
        if s.uvs {
            let uvs = f32s((0..=quads).flat_map(|k| {
                let v = 1.0 - k as f32 / quads as f32;
                [0.0, v, 1.0, v]
            }));
            let t = bin.push(&uvs, 5126, n, "VEC2", "");
            attributes.push_str(&format!(r#","TEXCOORD_0":{t}"#));
        }
        if s.fifth_weight {
            let j1 = bin.push(&joints, 5123, n, "VEC4", "");
            let w1 = bin.push(
                &f32s((0..n).flat_map(|_| [0.1, 0.0, 0.0, 0.0])),
                5126,
                n,
                "VEC4",
                "",
            );
            attributes.push_str(&format!(r#","JOINTS_1":{j1},"WEIGHTS_1":{w1}"#));
        }
        format!(
            r#"{{"name":"{name}","primitives":[{{"attributes":{{{attributes}}},"indices":{i},"material":{material}}}]}}"#
        )
    }

    /// A glTF binary body. Nodes: 0 an armature holding 1 the root joint,
    /// whose child is 2 "child"; 3 "stray", beside the root; then one node
    /// per mesh. The skin lists child before root, so joint indices must be
    /// remapped to bones.
    pub(crate) fn glb(s: &Spec) -> Vec<u8> {
        let mut bin = Bin::default();
        let mut materials = vec![s.material];
        let mut meshes: Vec<String> = s
            .triangles
            .iter()
            .enumerate()
            .map(|(k, &t)| strip(&mut bin, s, &format!("{}.lod{k}", s.body_name), t, 0))
            .collect();
        for (part, tris, material) in &s.parts {
            let m = materials
                .iter()
                .position(|x| x == material)
                .unwrap_or_else(|| {
                    materials.push(material);
                    materials.len() - 1
                });
            for (k, &t) in tris.iter().enumerate() {
                meshes.push(strip(&mut bin, s, &format!("{part}.lod{k}"), t, m));
            }
        }
        let materials: Vec<String> = materials
            .iter()
            .map(|m| format!(r#"{{"name":"{m}"}}"#))
            .collect();
        let joints: &[usize] = if s.two_roots { &[2, 1, 3] } else { &[2, 1] };
        // Inverse bind matrices translating x by 1, 2, 3 in skin order.
        let ibm = f32s((1..=joints.len()).flat_map(|k| {
            let mut m = [0.0f32; 16];
            for d in 0..4 {
                m[d * 5] = 1.0;
            }
            m[12] = k as f32;
            m
        }));
        let ibm = bin.push(&ibm, 5126, joints.len(), "MAT4", "");
        let mut nodes = vec![
            r#"{"name":"armature","translation":[0.05,0,0],"children":[1,3]}"#.to_string(),
            format!(
                r#"{{"name":"root","translation":[0,{},0],"children":[2]}}"#,
                0.9 * s.rig_scale
            ),
            format!(
                r#"{{"name":"child","translation":[0,{},0],"rotation":[{},{},{},{}]}}"#,
                0.5 * s.rig_scale,
                CHILD_ROT[0],
                CHILD_ROT[1],
                CHILD_ROT[2],
                CHILD_ROT[3]
            ),
            r#"{"name":"stray","translation":[0.2,0,0]}"#.to_string(),
        ];
        let mut scene = vec!["0".to_string()];
        for m in 0..meshes.len() {
            scene.push((nodes.len()).to_string());
            nodes.push(format!(r#"{{"name":"level{m}","mesh":{m},"skin":0}}"#));
        }
        let list = |v: &[String]| v.join(",");
        let joint_list: Vec<String> = joints.iter().map(usize::to_string).collect();
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[{}]}}],"nodes":[{}],"skins":[{{"joints":[{}],"inverseBindMatrices":{ibm}}}],"meshes":[{}],"materials":[{}],"accessors":[{}],"bufferViews":[{}],"buffers":[{{"byteLength":{}}}]}}"#,
            list(&scene),
            list(&nodes),
            list(&joint_list),
            list(&meshes),
            list(&materials),
            list(&bin.accessors),
            list(&bin.views),
            bin.data.len(),
        );
        let mut json = json.into_bytes();
        while json.len() % 4 != 0 {
            json.push(b' ');
        }
        let mut data = bin.data;
        while data.len() % 4 != 0 {
            data.push(0);
        }
        let len = |n: usize| {
            u32::try_from(n)
                .expect("test files are small")
                .to_le_bytes()
        };
        let mut out = Vec::new();
        out.extend_from_slice(b"glTF");
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&len(12 + 8 + json.len() + 8 + data.len()));
        out.extend_from_slice(&len(json.len()));
        out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
        out.extend_from_slice(&json);
        out.extend_from_slice(&len(data.len()));
        out.extend_from_slice(&0x004E_4942u32.to_le_bytes());
        out.extend_from_slice(&data);
        out
    }

    pub(crate) const BODY: &str =
        "Body(\n    mesh: \"w.glb\",\n    materials: { \"skin\": \"skin\" },\n)";

    /// A palette, texture and material `skin`, the body `w`, and `extra`
    /// (replacing a file of the same path).
    pub(crate) fn sources(
        extra: &[(&'static str, &'static str)],
    ) -> Vec<(&'static str, &'static str)> {
        let mut s = vec![
            ("palette/p.ron", r##"Palette(colors: [("a", "#806050")])"##),
            (
                "texture/t.ron",
                "Texture(palette: \"p\", keys: [('#', \"a\")], rows: \"\n########\n########\n########\n########\n########\n########\n########\n########\n\")",
            ),
            ("material/skin.ron", "Material(texture: \"t\")"),
            ("body/w.ron", BODY),
        ];
        for &(path, text) in extra {
            s.retain(|(p, _)| *p != path);
            s.push((path, text));
        }
        s
    }

    fn build(extra: &[(&'static str, &'static str)], glb: &[u8]) -> Result<AssetSet, String> {
        AssetSet::build_with(&sources(extra), &[("body/w.glb", glb)]).map_err(|e| e.to_string())
    }

    #[test]
    fn builds_a_body_and_registers_its_skeleton() {
        let anim = r#"Anim(skeleton: "w", length: 1, looped: false, interp: Step, tracks: [(bone: "child", rot: [(1, (10.0, 0.0, 0.0))])])"#;
        let extra = [
            ("skeleton/a.ron", r#"Skeleton(bones: [(name: "a")])"#),
            ("anim/wave.ron", anim),
        ];
        let set = build(&extra, &glb(&Spec::default())).unwrap_or_else(|e| panic!("{e}"));
        // The rig is registered after the hand-written "a", in name order.
        let names: Vec<&str> = set.skeletons.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["a", "w"]);
        let body = &set.bodies[0];
        assert_eq!((body.name.as_str(), body.skeleton), ("w", SkeletonId(1)));
        assert_eq!(set.anims[0].skeleton, SkeletonId(1));

        let rig = &set.skeletons[1];
        let bones: Vec<(&str, Option<usize>)> = rig
            .bones
            .iter()
            .map(|b| (b.name.as_str(), b.parent))
            .collect();
        assert_eq!(bones, [("root", None), ("child", Some(0))]);
        // The root's rest includes the armature above it.
        let root = rig.bones[0].rest.position();
        assert!(root.distance(DVec3::new(0.05, 0.9, 0.0)) < 1e-6, "{root}");
        let child = &rig.bones[1].rest;
        assert!(child.position().distance(DVec3::new(0.0, 0.5, 0.0)) < 1e-6);
        let want = DQuat::from_array(CHILD_ROT.map(f64::from));
        assert!(
            child.rotation().dot(want).abs() > 1.0 - 1e-6,
            "{:?} vs {want:?}",
            child.rot
        );
        // Inverse bind matrices are reordered to bones: the root's is skin joint 1's.
        assert_eq!(body.inverse_bind[0][3][0], 2.0);
        assert_eq!(body.inverse_bind[1][3][0], 1.0);

        let counts: Vec<(usize, usize)> = body
            .levels
            .iter()
            .map(|l| (l.positions.len(), l.triangles.len()))
            .collect();
        assert_eq!(counts, [(12_002, 12_000), (6002, 6000), (3002, 3000)]);
        for level in &body.levels {
            assert_eq!(level.normals.len(), level.positions.len());
            assert_eq!(level.materials.len(), level.triangles.len());
            assert!(level.materials.iter().all(|&m| m == MaterialId(0)));
            // Skin joint 0 is the child (bone 1), joint 1 the root (bone 0);
            // zero-weight slots point at the root.
            assert_eq!(level.joints[0], [1, 0, 0, 0]);
            assert_eq!(level.weights[0], [0.25, 0.75, 0.0, 0.0]);
            assert_eq!(level.triangles[1], [1, 3, 2]);
        }
        assert!((body.height - 1.7).abs() < 1e-5, "{}", body.height);
        assert_eq!(
            body.lods,
            [BodyLodData {
                below_px: f32::INFINITY,
                level: Some(0)
            }]
        );

        let names = validate_with(&sources(&extra), &[("body/w.glb", &glb(&Spec::default()))])
            .expect("valid");
        let kind = |k: &str| {
            names
                .kinds
                .iter()
                .find(|(n, _)| *n == k)
                .map(|(_, l)| l.clone())
                .expect("every kind is listed")
        };
        assert_eq!(kind("skeleton"), ["a", "w"]);
        assert_eq!(kind("body"), ["w"]);
    }

    #[test]
    fn lods_and_tolerances() {
        let ron = "Body(\n    mesh: \"w.glb\",\n    materials: { \"skin\": \"skin\" },\n    lod: [(below_px: 90, mesh: 1), (below_px: 40, mesh: 2), (below_px: 1, cull: true)],\n)";
        let set =
            build(&[("body/w.ron", ron)], &glb(&Spec::default())).unwrap_or_else(|e| panic!("{e}"));
        let levels: Vec<(f32, Option<usize>)> = set.bodies[0]
            .lods
            .iter()
            .map(|l| (l.below_px, l.level))
            .collect();
        assert_eq!(
            levels,
            [
                (f32::INFINITY, Some(0)),
                (90.0, Some(1)),
                (40.0, Some(2)),
                (1.0, None)
            ]
        );
        // Weights within 1e-3 of one, triangle counts within 25%, and heights
        // at the ends of the range all pass.
        for spec in [
            Spec {
                weights: [0.25, 0.7505],
                ..Spec::default()
            },
            Spec {
                triangles: vec![10_000, 7000, 2500],
                ..Spec::default()
            },
            Spec {
                height: 1.4,
                ..Spec::default()
            },
            Spec {
                height: 1.45,
                ..Spec::default()
            },
            Spec {
                height: 2.1,
                ..Spec::default()
            },
            // The child at y 1.736, 3.6 cm above the mesh: inside the margin.
            Spec {
                rig_scale: 1.24,
                ..Spec::default()
            },
        ] {
            build(&[], &glb(&spec)).unwrap_or_else(|e| panic!("{e}"));
        }
    }

    enum Mesh {
        Glb(Spec),
        Bytes(&'static [u8]),
        Missing,
    }

    /// A check's case: its name, the mesh, sources to add, and the first error.
    type Case = (
        &'static str,
        Mesh,
        Vec<(&'static str, &'static str)>,
        &'static str,
    );

    #[test]
    fn every_check_names_the_file_and_place() {
        let spec = Spec::default;
        let cases: Vec<Case> = vec![
            (
                "two levels",
                Mesh::Glb(Spec {
                    triangles: vec![12_000, 6000],
                    ..spec()
                }),
                vec![],
                "body/w.ron:2:5: w.glb: part \"body\" has no mesh \"body.lod2\"; every part has 3 detail levels",
            ),
            (
                "four levels",
                Mesh::Glb(Spec {
                    triangles: vec![12_000, 6000, 3000, 3000],
                    ..spec()
                }),
                vec![],
                "body/w.ron:2:5: w.glb: mesh 3 is named \"body.lod3\"; name each mesh <part>.lod<k>, k 0 to 2",
            ),
            (
                "a level off its triangle count",
                Mesh::Glb(Spec {
                    triangles: vec![12_000, 6000, 1000],
                    ..spec()
                }),
                vec![],
                "body/w.ron:2:5: w.glb: mesh \"body.lod2\" has 1000 triangles; detail level 2 has about 3000 (within 25%)",
            ),
            (
                "no normals",
                Mesh::Glb(Spec {
                    normals: false,
                    ..spec()
                }),
                vec![],
                "body/w.ron:2:5: w.glb: mesh \"body.lod0\" primitive 0 has no normals: every vertex needs a normal",
            ),
            (
                "a zero normal",
                Mesh::Glb(Spec {
                    normal: [0.0; 3],
                    ..spec()
                }),
                vec![],
                "body/w.ron:2:5: w.glb: mesh \"body.lod0\" primitive 0: vertex 0 has no normal (its normal is zero or not finite)",
            ),
            (
                "a fifth weight",
                Mesh::Glb(Spec {
                    fifth_weight: true,
                    ..spec()
                }),
                vec![],
                "body/w.ron:2:5: w.glb: mesh \"body.lod0\" primitive 0: vertex 0 has more than four joint weights",
            ),
            (
                "weights summing to 0.75",
                Mesh::Glb(Spec {
                    weights: [0.5, 0.25],
                    ..spec()
                }),
                vec![],
                "body/w.ron:2:5: w.glb: mesh \"body.lod0\" primitive 0: vertex 0 has joint weights summing to 0.75, not 1 (within 0.001)",
            ),
            (
                "weights just outside the tolerance",
                Mesh::Glb(Spec {
                    weights: [0.25, 0.752],
                    ..spec()
                }),
                vec![],
                "body/w.ron:2:5: w.glb: mesh \"body.lod0\" primitive 0: vertex 0 has joint weights summing to 1.002",
            ),
            (
                "two root joints",
                Mesh::Glb(Spec {
                    two_roots: true,
                    ..spec()
                }),
                vec![],
                "body/w.ron:2:5: w.glb: the joints don't form one tree: 2 roots (\"root\", \"stray\")",
            ),
            (
                "an unmapped glTF material",
                Mesh::Glb(Spec {
                    material: "cloth",
                    ..spec()
                }),
                vec![],
                "body/w.ron:3:5: w.glb: mesh \"body.lod0\" uses glTF material \"cloth\", which materials doesn't map",
            ),
            (
                "a mesh named without its level",
                Mesh::Glb(Spec {
                    body_name: "body.high",
                    ..spec()
                }),
                vec![],
                "body/w.ron:2:5: w.glb: mesh 0 is named \"body.high.lod0\"; name each mesh <part>.lod<k>",
            ),
            (
                "no body part",
                Mesh::Glb(Spec {
                    body_name: "torso",
                    ..spec()
                }),
                vec![],
                "body/w.ron:2:5: w.glb: has no \"body\" part (meshes \"body.lod0\" to \"body.lod2\"); its parts are torso",
            ),
            (
                "a part gaining detail",
                Mesh::Glb(Spec {
                    parts: vec![("hair", vec![100, 50, 60], "skin")],
                    ..spec()
                }),
                vec![],
                "body/w.ron:2:5: w.glb: mesh \"hair.lod2\" has 60 triangles, more than \"hair.lod1\"'s 50; detail falls with each level",
            ),
            (
                "a textured material without texture coordinates",
                Mesh::Glb(Spec {
                    uvs: false,
                    ..spec()
                }),
                vec![],
                "body/w.ron:3:18: w.glb: mesh \"body.lod0\" primitive 0 has no TEXCOORD_0, but material \"skin\" is textured",
            ),
            (
                "an unknown outfit",
                Mesh::Glb(Spec {
                    parts: vec![("dress", vec![100, 50, 20], "cloth")],
                    ..spec()
                }),
                vec![(
                    "body/w.ron",
                    "Body(\n    mesh: \"w.glb\",\n    materials: { \"skin\": \"skin\", \"cloth\": \"skin\" },\n    outfits: { \"travel\": [\"dress\"] },\n    outfit: \"court\",\n)",
                )],
                "body/w.ron:5:5: outfit \"court\" isn't one of outfits (travel)",
            ),
            (
                "an outfit wearing an unknown garment",
                Mesh::Glb(Spec {
                    parts: vec![("dress", vec![100, 50, 20], "cloth")],
                    ..spec()
                }),
                vec![(
                    "body/w.ron",
                    "Body(\n    mesh: \"w.glb\",\n    materials: { \"skin\": \"skin\", \"cloth\": \"skin\" },\n    outfits: { \"travel\": [\"dress\", \"cloak\"] },\n    outfit: \"travel\",\n)",
                )],
                "body/w.ron:4:16: outfit \"travel\" wears \"cloak\", which w.glb has no part of (it has dress)",
            ),
            (
                "an outfit wearing the body",
                Mesh::Glb(spec()),
                vec![(
                    "body/w.ron",
                    "Body(\n    mesh: \"w.glb\",\n    materials: { \"skin\": \"skin\" },\n    outfits: { \"bare\": [\"body\"] },\n)",
                )],
                "body/w.ron:4:16: outfit \"bare\" wears \"body\": the body itself isn't a garment",
            ),
            (
                "skin covered by a garment no outfit wears",
                Mesh::Glb(Spec {
                    material: "skin~cloak",
                    ..spec()
                }),
                vec![],
                "body/w.ron:3:18: w.glb: mesh \"body.lod0\" has glTF material \"skin~cloak\", covered by garment \"cloak\", which no outfit wears",
            ),
            (
                "a garment whose material's map is missing",
                Mesh::Glb(Spec {
                    parts: vec![("dress", vec![100, 50, 20], "cloth")],
                    ..spec()
                }),
                vec![
                    (
                        "body/w.ron",
                        "Body(\n    mesh: \"w.glb\",\n    materials: { \"skin\": \"skin\", \"cloth\": \"dress\" },\n    outfits: { \"travel\": [\"dress\"] },\n    outfit: \"travel\",\n)",
                    ),
                    (
                        "material/dress.ron",
                        "Material(base: \"dress.base.png\", surface: \"dress.surface.png\")",
                    ),
                ],
                "material/dress.ron:1:16: base map \"dress.base.png\" doesn't exist beside material/dress.ron",
            ),
            (
                "a mapped material the glTF lacks",
                Mesh::Glb(spec()),
                vec![(
                    "body/w.ron",
                    "Body(\n    mesh: \"w.glb\",\n    materials: { \"skin\": \"skin\", \"hair\": \"skin\" },\n)",
                )],
                "body/w.ron:3:34: w.glb has no glTF material \"hair\"",
            ),
            (
                "a game material that doesn't exist",
                Mesh::Glb(spec()),
                vec![(
                    "body/w.ron",
                    "Body(\n    mesh: \"w.glb\",\n    materials: { \"skin\": \"nope\" },\n)",
                )],
                "body/w.ron:3:18: material \"nope\" doesn't exist",
            ),
            (
                "too short",
                Mesh::Glb(Spec {
                    height: 1.35,
                    ..spec()
                }),
                vec![],
                "body/w.ron:2:5: w.glb: the body is 1.350 m tall; a body is 1.4 to 2.1 m",
            ),
            (
                "too tall",
                Mesh::Glb(Spec {
                    height: 2.2,
                    ..spec()
                }),
                vec![],
                "body/w.ron:2:5: w.glb: the body is 2.200 m tall; a body is 1.4 to 2.1 m",
            ),
            (
                // Root at y 1.17, child at 1.82: 0.12 m above the 1.7 m mesh.
                "a rig 1.3x too large",
                Mesh::Glb(Spec {
                    rig_scale: 1.3,
                    ..spec()
                }),
                vec![],
                "body/w.ron:2:5: w.glb: bone \"child\" rests at (0.050, 1.820, 0.000), 0.120 m outside the mesh's box (0.000, 0.000, 0.000) to (0.100, 1.700, 0.000) grown by 0.05 m",
            ),
            (
                "a missing mesh file",
                Mesh::Missing,
                vec![],
                "body/w.ron:2:5: mesh file \"w.glb\" doesn't exist",
            ),
            (
                "a file that isn't glTF",
                Mesh::Bytes(b"\x89PNG\r\n\x1a\n not a body"),
                vec![],
                "body/w.ron:2:5: w.glb: isn't a glTF binary (.glb)",
            ),
            (
                "a broken glTF",
                Mesh::Bytes(b"glTF\x02\0\0\0\x10\0\0\0junk"),
                vec![],
                "body/w.ron:2:5: w.glb: isn't a valid glTF binary: ",
            ),
            (
                "a mesh that isn't a .glb",
                Mesh::Glb(spec()),
                vec![(
                    "body/w.ron",
                    "Body(\n    mesh: \"w.gltf\",\n    materials: { \"skin\": \"skin\" },\n)",
                )],
                "body/w.ron:2:5: mesh \"w.gltf\": name a .glb file beside the body file",
            ),
            (
                "a skeleton of the body's name",
                Mesh::Glb(spec()),
                vec![("skeleton/w.ron", r#"Skeleton(bones: [(name: "a")])"#)],
                "skeleton/w.ron:1:1: skeleton \"w\" clashes with body/w.ron, which brings its own skeleton; rename one",
            ),
            (
                "lods out of order",
                Mesh::Glb(spec()),
                vec![(
                    "body/w.ron",
                    "Body(\n    mesh: \"w.glb\",\n    materials: { \"skin\": \"skin\" },\n    lod: [(below_px: 40, mesh: 1), (below_px: 90, mesh: 2)],\n)",
                )],
                "body/w.ron:4:37: lod below_px values must be positive and decreasing",
            ),
        ];
        for (name, mesh, extra, want) in cases {
            let bytes = match &mesh {
                Mesh::Glb(s) => Some(glb(s)),
                Mesh::Bytes(b) => Some(b.to_vec()),
                Mesh::Missing => None,
            };
            let binaries: Vec<(&str, &[u8])> =
                bytes.iter().map(|b| ("body/w.glb", b.as_slice())).collect();
            let err = AssetSet::build_with(&sources(&extra), &binaries)
                .map(|_| ())
                .expect_err(name)
                .to_string();
            let first = err.lines().next().unwrap_or("");
            assert!(first.starts_with(want), "{name}:\n got {err}\nwant {want}");
        }
    }

    /// An outfit wears its garments and drops the body triangles they
    /// cover; parts that aren't garments are always worn; double-sided
    /// materials get a back-facing copy; tangents follow the texture.
    #[test]
    fn outfits_dress_the_body() {
        let spec = Spec {
            material: "skin~dress",
            parts: vec![
                ("dress", vec![200, 100, 50], "cloth"),
                ("hair", vec![40, 20, 10], "hair"),
            ],
            ..Spec::default()
        };
        let ron = "Body(\n    mesh: \"w.glb\",\n    materials: { \"skin\": \"skin\", \"cloth\": \"skin\", \"hair\": \"strands\" },\n    outfits: { \"travel\": [\"dress\"] },\n    outfit: \"travel\",\n)";
        let extra = [
            ("body/w.ron", ron),
            (
                "material/strands.ron",
                "Material(texture: \"t\", alpha: Cutout, double_sided: true)",
            ),
        ];
        let set = build(&extra, &glb(&spec)).unwrap_or_else(|e| panic!("{e}"));
        let body = &set.bodies[0];
        let names: Vec<&str> = body.parts.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["body", "dress", "hair"]);
        assert_eq!(body.garments, ["dress"]);
        assert_eq!(body.outfit.as_deref(), Some("travel"));
        let skin = MaterialId(0);
        let strands = MaterialId(1);
        let count =
            |level: &BodyLevel, m: MaterialId| level.materials.iter().filter(|&&x| x == m).count();
        // Dressed: the body's covered triangles are gone, the dress (in
        // "skin") and both sides of the hair remain.
        let tris: Vec<(usize, usize)> = body
            .levels
            .iter()
            .map(|l| (count(l, skin), count(l, strands)))
            .collect();
        assert_eq!(tris, [(200, 80), (100, 40), (50, 20)]);
        // Undressed: the whole body and the hair, no dress.
        let bare = body.dress(None).expect("no outfit is always there");
        let tris: Vec<(usize, usize)> = bare
            .iter()
            .map(|l| (count(l, skin), count(l, strands)))
            .collect();
        assert_eq!(tris, [(12_000, 80), (6000, 40), (3000, 20)]);
        assert!(body.dress(Some("court")).is_none());
        assert_eq!(body.outfit_garments(Some("travel")), Some(1));
        assert_eq!(body.outfit_garments(None), Some(0));
        // The wardrobe draws any garment set as the same triangles, in the
        // same order, as dressing the body in it.
        let wardrobe = body.wardrobe();
        let corners = |l: &BodyLevel, tris: &[[u32; 3]]| -> Vec<[[f32; 3]; 3]> {
            tris.iter()
                .map(|t| t.map(|v| l.positions[usize::try_from(v).expect("small")]))
                .collect()
        };
        for worn in [0, 1] {
            let dressed = body.dress_garments(worn);
            for (k, level) in dressed.iter().enumerate() {
                let tris = wardrobe.triangles(k, worn);
                assert_eq!(tris.len(), level.triangles.len(), "worn {worn} level {k}");
                assert_eq!(
                    corners(&wardrobe.levels[k], &tris),
                    corners(level, &level.triangles),
                    "worn {worn} level {k}"
                );
            }
        }
        assert_eq!(body.dress_garments(1), body.levels);

        let hair = &body.parts[2].levels[0];
        assert_eq!(hair.triangles.len(), 80);
        // The back copy: the same vertices facing the other way, wound the other way.
        let n = hair.positions.len() / 2;
        assert_eq!(hair.positions[n], hair.positions[0]);
        assert_eq!(hair.normals[n], [0.0, 0.0, -1.0]);
        let first = hair.triangles[0];
        let back = hair.triangles[40];
        let n = u32::try_from(n).expect("small");
        assert_eq!(back, [first[0] + n, first[2] + n, first[1] + n]);
        // u runs 0 to 1 across the 0.1 m strip, v 1 to 0 up its 1.7 m.
        for (t, b) in hair.tangents.iter().zip(&hair.bitangents) {
            let close = |a: [f32; 3], w: [f32; 3]| (0..3).all(|i| (a[i] - w[i]).abs() < 1e-4);
            assert!(close(*t, [0.1, 0.0, 0.0]), "{t:?}");
            assert!(close(*b, [0.0, -1.7, 0.0]), "{b:?}");
        }
    }

    #[test]
    fn binaries_belong_to_bodies_and_materials() {
        let err = AssetSet::build_with(&sources(&[]), &[("model/x.glb", b"glTF")])
            .map(|_| ())
            .expect_err("a model has no binary");
        assert_eq!(
            err.to_string(),
            "model/x.glb:1:1: binary files are bodies' body/<name>.glb and materials' material/<name>.png"
        );
    }

    /// The clavicles and everything below them are arm bones; the spine and
    /// head aren't. A triangle is an arm's when its vertices average at
    /// least half their weight on arm bones.
    #[test]
    fn arms_are_the_clavicles_and_below() {
        let bone = |name: &str, parent| crate::BoneData {
            name: name.into(),
            parent,
            rest: Transform::default(),
        };
        let skeleton = crate::SkeletonData {
            name: "s".into(),
            bones: vec![
                bone("root", None),
                bone("spine", Some(0)),
                bone("clavicle_l", Some(1)),
                bone("upperarm_l", Some(2)),
                bone("index_01_l", Some(3)),
                bone("head", Some(1)),
                bone("clavicle_r", Some(1)),
            ],
        };
        let arm = arm_bones(&skeleton);
        assert_eq!(arm, [false, false, true, true, true, false, true]);
        // Vertex weights on arm bone 3 against spine bone 1.
        let arm_weight = [1.0, 0.0, 0.5, 0.25, 0.75];
        let level = BodyLevel {
            joints: vec![[3, 1, 0, 0]; arm_weight.len()],
            weights: arm_weight.iter().map(|&w| [w, 1.0 - w, 0.0, 0.0]).collect(),
            triangles: vec![
                [0, 0, 0], // all on the arm
                [1, 1, 1], // none
                [2, 2, 2], // exactly half: kept
                [0, 1, 2], // averages half: kept
                [3, 3, 2], // averages a third
                [4, 4, 1], // averages a half
                [0, 1, 1], // averages a third
            ],
            ..Default::default()
        };
        assert_eq!(
            arm_triangles(&level, &arm),
            [[0, 0, 0], [2, 2, 2], [0, 1, 2], [4, 4, 1]]
        );
    }
}
