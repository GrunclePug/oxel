//! Skinned bodies, their levels of detail and equippable garments.

use crate::format::RigKind;
use crate::{MaterialId, SkeletonId};
use std::collections::BTreeMap;

#[cfg(feature = "pipeline")]
pub(crate) mod import;

/// The most garments a body's outfits may wear between them: one bit each
/// in [`BodyPart::covers`].
pub const MAX_GARMENTS: usize = 64;

/// The part every body has: the body itself.
pub const BODY_PART: &str = "body";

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

/// One part of a body: the body itself, or a mesh fitted and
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
    #[cfg(feature = "pipeline")]
    fn derive_tangents(&mut self) {
        use glam::{Vec2, Vec3};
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
/// a body as these.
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
