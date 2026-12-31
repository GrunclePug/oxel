//! Reads a person. This is one fixed layout of glTF, written by
//! `assets/build/glb.py`, and not an importer for any file.
use crate::skeleton::JOINTS;
use anyhow::{Context, Result, ensure};
use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use image::{RgbaImage, imageops};
use serde_json::Value;
use std::ops::Range;

pub const BODY: &[u8] = include_bytes!("../../assets/body.glb");
pub const PERSON: &[u8] = include_bytes!("../../assets/person.glb");
/// Tiles of the weaves, in the order of the numbers in `assets/build/bake.py`: slope and height.
pub const WEAVES: [&[u8]; 5] = [
    include_bytes!("../../assets/detail/canvas.jpg"),
    include_bytes!("../../assets/detail/knit.jpg"),
    include_bytes!("../../assets/detail/textile.jpg"),
    include_bytes!("../../assets/detail/leather.jpg"),
    include_bytes!("../../assets/detail/skin.jpg"),
];
pub const SUIT: &[u8] = include_bytes!("../../assets/suit.glb");

/// Joints in the order of [`Joint`](crate::skeleton::Joint), as the file names them.
pub const NAMES: [&str; JOINTS] = [
    "Pelvis",
    "Spine",
    "Chest",
    "Neck",
    "Head",
    "ClavicleL",
    "ClavicleR",
    "UpperArmL",
    "UpperArmR",
    "ForearmL",
    "ForearmR",
    "HandL",
    "HandR",
    "ThighL",
    "ThighR",
    "ShinL",
    "ShinR",
    "FootL",
    "FootR",
    "ToesL",
    "ToesR",
    "Thumb1L",
    "Thumb1R",
    "Thumb2L",
    "Thumb2R",
    "Thumb3L",
    "Thumb3R",
    "Index1L",
    "Index1R",
    "Index2L",
    "Index2R",
    "Index3L",
    "Index3R",
    "Middle1L",
    "Middle1R",
    "Middle2L",
    "Middle2R",
    "Middle3L",
    "Middle3R",
    "Ring1L",
    "Ring1R",
    "Ring2L",
    "Ring2R",
    "Ring3L",
    "Ring3R",
    "Little1L",
    "Little1R",
    "Little2L",
    "Little2R",
    "Little3L",
    "Little3R",
];

#[derive(Copy, Clone, Pod, Zeroable, Debug, PartialEq)]
#[repr(C)]
pub struct Point {
    pub position: [f32; 3],
    /// The last number is the layer of the textures.
    pub normal: [i16; 4],
    pub tangent: [i16; 4],
    pub uv: [u16; 2],
    pub joints: [[u8; 4]; 2],
    /// Parts of 255.
    pub weights: [[u8; 4]; 2],
    /// Texture coordinates of the weave, parts of the 128 tiles that `figure.wgsl` counts.
    pub weave: [u16; 2],
    /// Open sky of 255, weave, fitting piece number and the outdoor outfit flag.
    pub cover: [u8; 4],
}

/// What a part of the mesh needs from the one who draws it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Body,
    /// Hidden from the eyes that look out of it.
    Head,
    /// The same, with holes in its texture.
    Hair,
    /// The same, single hairs that are seen from close by.
    Strand,
    /// Closes the neck for the eyes that look out of the head, and for nobody else.
    Lid,
}

pub struct Part {
    pub kind: Kind,
    pub indices: Range<u32>,
}

/// One level of detail, or a thing in the hand, which an outfit may lack.
#[derive(Default)]
pub struct Mesh {
    pub parts: Vec<Part>,
}

/// Colour, and what the light does on the surface.
pub struct Coat {
    pub base: RgbaImage,
    /// Occlusion, roughness and metal, or coverage where the coat has holes.
    pub finish: RgbaImage,
    pub normal: RgbaImage,
}

pub struct Asset {
    pub heads: [[f32; 3]; JOINTS],
    pub points: Vec<Point>,
    pub indices: Vec<u32>,
    pub near: Mesh,
    pub middle: Mesh,
    pub far: Mesh,
    pub shovel: Mesh,
    pub coats: Vec<Coat>,
}

/// One point of the file for each hair.
struct Hairs<'a> {
    root: Vec<&'a [u8]>,
    normal: Vec<&'a [u8]>,
    /// From the root to the middle and to the tip, and half across it.
    ways: [Vec<&'a [u8]>; 3],
    uv: Vec<&'a [u8]>,
    joints: Vec<&'a [u8]>,
    weights: Vec<&'a [u8]>,
}

impl Hairs<'_> {
    /// Makes a blade of three triangles from each, for the nearest level.
    fn grow(&self, out: &mut Asset, layer: i16) -> Result<()> {
        /// Metres that the largest number of a way stands for, and of a side.
        const REACH: [f32; 3] = [0.02, 0.02, 0.001];
        let count = self.root.len();
        ensure!(
            [&self.normal, &self.uv, &self.joints, &self.weights]
                .into_iter()
                .chain(&self.ways)
                .all(|f| f.len() == count),
            "attributes of different lengths"
        );
        ensure!(
            (self.joints.iter().copied().flatten()).all(|&j| usize::from(j) < JOINTS),
            "a hair grows on an unknown bone"
        );
        let short = |b: &[u8], k: usize| i16::from_le_bytes([b[2 * k], b[2 * k + 1]]);
        let three = |b: &[u8]| Vec3::from_array([0, 1, 2].map(|k| f32::from(short(b, k)) / 32767.));
        let start = out.indices.len() as u32;
        for i in 0..count {
            let root: &[[u8; 4]] = self.root[i].as_chunks().0;
            let root = Vec3::from_array([0, 1, 2].map(|k| f32::from_le_bytes(root[k])));
            let [middle, tip, side] = std::array::from_fn(|w| three(self.ways[w][i]) * REACH[w]);
            let normal = three(self.normal[i]);
            let across = side.normalize_or_zero();
            let along = tip.normalize_or_zero() * 32767.;
            let first = out.points.len() as u32;
            // It narrows towards the middle and ends in a point. The light goes round it.
            for (place, turn) in [
                (root - side, -0.55),
                (root + side, 0.55),
                (root + middle - side * 0.8, -0.55),
                (root + middle + side * 0.8, 0.55),
                (root + tip, 0.),
            ] {
                let lit = (normal + across * turn).normalize_or_zero() * 32767.;
                out.points.push(Point {
                    position: place.to_array(),
                    normal: [lit.x as i16, lit.y as i16, lit.z as i16, layer],
                    tangent: [along.x as i16, along.y as i16, along.z as i16, 32767],
                    uv: std::array::from_fn(|k| short(self.uv[i], k) as u16),
                    joints: [self.joints[i].try_into().expect("four bytes"), [0; 4]],
                    weights: [self.weights[i].try_into().expect("four bytes"), [0; 4]],
                    weave: [0; 2],
                    cover: [235, 0, 0, 0],
                });
            }
            out.indices
                .extend([0, 1, 3, 0, 3, 2, 2, 3, 4].map(|k| first + k));
        }
        out.near.parts.push(Part {
            kind: Kind::Strand,
            indices: start..out.indices.len() as u32,
        });
        Ok(())
    }
}

fn number(v: &Value) -> Result<usize> {
    Ok(v.as_u64().context("missing number in the person")? as usize)
}
fn word(b: &[u8]) -> usize {
    u32::from_le_bytes(b[..4].try_into().expect("four bytes")) as usize
}

impl Asset {
    pub fn read(file: &[u8]) -> Result<Self> {
        Self::load(file, true)
    }

    /// Contact geometry has no use for the three large maps of each layer.
    pub fn geometry(file: &[u8]) -> Result<Self> {
        Self::load(file, false)
    }

    fn load(file: &[u8], textures: bool) -> Result<Self> {
        ensure!(
            file.len() > 28 && &file[..4] == b"glTF" && word(&file[8..]) == file.len(),
            "not a whole binary glTF file"
        );
        let end = 20 + word(&file[12..]);
        let json: Value = serde_json::from_slice(file.get(20..end).context("cut off")?)?;
        let bin = file.get(end + 8..).context("cut off")?;
        let view = |index: &Value| -> Result<&[u8]> {
            let v = &json["bufferViews"][number(index)?];
            let start = number(&v["byteOffset"])?;
            bin.get(start..start + number(&v["byteLength"])?)
                .context("view outside the person")
        };
        // Every accessor owns a tight view.
        let field = |index: &Value, format: usize, size: usize| -> Result<Vec<&[u8]>> {
            let a = &json["accessors"][number(index)?];
            ensure!(
                number(&a["componentType"])? == format,
                "unexpected vertex format"
            );
            let bytes = view(&a["bufferView"])?;
            ensure!(
                bytes.len() == size * number(&a["count"])?,
                "unexpected stride"
            );
            Ok(bytes.chunks_exact(size).collect())
        };
        let picture = |t: &Value| -> Result<RgbaImage> {
            let source = &json["textures"][number(&t["index"])?]["source"];
            let bytes = view(&json["images"][number(source)?]["bufferView"])?;
            Ok(image::load_from_memory(bytes)?.into_rgba8())
        };

        let mut heads = [[0.; 3]; JOINTS];
        let bones = json["skins"][0]["joints"].as_array().context("the bones")?;
        let inverse = field(&json["skins"][0]["inverseBindMatrices"], 5126, 64)?;
        ensure!(
            bones.len() == JOINTS && inverse.len() == JOINTS,
            "another number of bones"
        );
        for (i, node) in bones.iter().enumerate() {
            ensure!(
                json["nodes"][number(node)?]["name"] == NAMES[i],
                "bones out of order"
            );
            let m: &[[u8; 4]] = inverse[i].as_chunks().0;
            heads[i] = [12, 13, 14].map(|k| -f32::from_le_bytes(m[k]));
        }

        // Keep a worker per material. Its pictures can reuse the same
        // decoder scratch space instead of starting three more workers.
        let material = |m: &Value| -> Result<Coat> {
            let pbr = &m["pbrMetallicRoughness"];
            let base = picture(&pbr["baseColorTexture"])?;
            let mut finish = picture(&pbr["metallicRoughnessTexture"])?;
            // It may be stored smaller than the rest.
            if finish.dimensions() != base.dimensions() {
                let (wide, high) = base.dimensions();
                finish = imageops::resize(&finish, wide, high, imageops::FilterType::Triangle);
            }
            Ok(Coat {
                base,
                finish,
                normal: picture(&m["normalTexture"])?,
            })
        };
        let materials = json["materials"].as_array().context("materials")?;
        let coats = std::thread::scope(|s| {
            if !textures {
                return Ok(Vec::new());
            }
            let jobs: Vec<_> = materials.iter().map(|m| s.spawn(|| material(m))).collect();
            jobs.into_iter()
                .map(|job| {
                    job.join()
                        .unwrap_or_else(|_| Err(anyhow::anyhow!("a picture is broken")))
                })
                .collect::<Result<Vec<_>>>()
        })?;

        let mut out = Self {
            heads,
            points: vec![],
            indices: vec![],
            near: Mesh::default(),
            middle: Mesh::default(),
            far: Mesh::default(),
            shovel: Mesh::default(),
            coats,
        };
        let layers = materials.len();
        let layer = |part: &Value| -> Result<i16> {
            let layer = number(&part["material"])?;
            ensure!(layer < layers, "a part wears nothing");
            Ok(layer as i16)
        };
        for mesh in json["meshes"].as_array().context("meshes")? {
            if mesh["name"] == "hairs" {
                let part = &mesh["primitives"][0];
                let read =
                    |name: &str, format, size| field(&part["attributes"][name], format, size);
                let hairs = Hairs {
                    root: read("POSITION", 5126, 12)?,
                    normal: read("NORMAL", 5122, 8)?,
                    ways: [
                        read("_MIDDLE", 5122, 8)?,
                        read("_TIP", 5122, 8)?,
                        read("_SIDE", 5122, 8)?,
                    ],
                    uv: read("TEXCOORD_0", 5123, 4)?,
                    joints: read("JOINTS_0", 5121, 4)?,
                    weights: read("WEIGHTS_0", 5121, 4)?,
                };
                hairs.grow(&mut out, layer(part)?)?;
                continue;
            }
            let mut parts = vec![];
            for part in mesh["primitives"].as_array().context("parts")? {
                let kind = match part["extras"]["kind"].as_str() {
                    Some("body") => Kind::Body,
                    Some("head") => Kind::Head,
                    Some("hair") => Kind::Hair,
                    Some("lid") => Kind::Lid,
                    other => anyhow::bail!("unknown part {other:?}"),
                };
                let layer = layer(part)?;
                let a = &part["attributes"];
                let positions = field(&a["POSITION"], 5126, 12)?;
                let normals = field(&a["NORMAL"], 5122, 8)?;
                let tangents = field(&a["TANGENT"], 5120, 4)?;
                let uvs = field(&a["TEXCOORD_0"], 5123, 4)?;
                let joints = field(&a["JOINTS_0"], 5121, 4)?;
                let weights = field(&a["WEIGHTS_0"], 5121, 4)?;
                let weaves = field(&a["TEXCOORD_1"], 5123, 4)?;
                let covers = field(&a["_COVER"], 5121, 4)?;
                let count = positions.len();
                for f in [
                    &normals, &tangents, &uvs, &joints, &weights, &weaves, &covers,
                ] {
                    ensure!(f.len() == count, "attributes of different lengths");
                }
                let base = out.points.len() as u32;
                for i in 0..count {
                    let short = |b: &[u8], k: usize| i16::from_le_bytes([b[2 * k], b[2 * k + 1]]);
                    let [nx, ny, nz] = [0, 1, 2].map(|k| short(normals[i], k));
                    out.points.push(Point {
                        position: std::array::from_fn(|k| {
                            f32::from_le_bytes(
                                positions[i][4 * k..4 * k + 4]
                                    .try_into()
                                    .expect("four bytes"),
                            )
                        }),
                        normal: [nx, ny, nz, layer],
                        tangent: std::array::from_fn(|k| {
                            i16::from((tangents[i][k] as i8).max(-127)) * 258
                        }),
                        uv: std::array::from_fn(|k| short(uvs[i], k) as u16),
                        joints: [
                            joints[i].try_into().expect("four bytes for each point"),
                            [0; 4],
                        ],
                        weights: [
                            weights[i].try_into().expect("four bytes for each point"),
                            [0; 4],
                        ],
                        weave: std::array::from_fn(|k| short(weaves[i], k) as u16),
                        cover: covers[i].try_into().expect("four bytes for each point"),
                    });
                    ensure!(usize::from(covers[i][1]) <= WEAVES.len(), "unknown weave");
                    ensure!(
                        joints[i].iter().all(|&j| usize::from(j) < JOINTS),
                        "unknown bone"
                    );
                }
                let start = out.indices.len() as u32;
                // Short numbers where they reach.
                let short = json["accessors"][number(&part["indices"])?]["componentType"] == 5123;
                let corners: Vec<usize> = if short {
                    field(&part["indices"], 5123, 2)?
                        .iter()
                        .map(|b| usize::from(u16::from_le_bytes([b[0], b[1]])))
                        .collect()
                } else {
                    let wide = field(&part["indices"], 5125, 4)?;
                    wide.into_iter().map(word).collect()
                };
                for index in corners {
                    ensure!(index < count, "corner outside the part");
                    out.indices.push(base + index as u32);
                }
                parts.push(Part {
                    kind,
                    indices: start..out.indices.len() as u32,
                });
            }
            let made = Mesh { parts };
            match mesh["name"].as_str() {
                // The hairs may be there already.
                Some("near") => out.near.parts.extend(made.parts),
                Some("middle") => out.middle = made,
                Some("far") => out.far = made,
                Some("shovel") => out.shovel = made,
                other => anyhow::bail!("unknown mesh {other:?}"),
            }
        }
        ensure!(
            [&out.near, &out.middle, &out.far]
                .iter()
                .all(|m| !m.parts.is_empty()),
            "a level is missing"
        );
        // The outdoor outfit is the one with a jacket (tailor.py).
        // The reference body also uses a textile weave for its shorts.
        if out.points.iter().any(|p| p.cover[2] == 1) {
            for point in &mut out.points {
                point.cover[3] = 1;
            }
        }
        Ok(out)
    }

    /// Points of a mesh, each once.
    pub fn used(&self, mesh: &Mesh) -> Vec<usize> {
        let mut all: Vec<usize> = mesh
            .parts
            .iter()
            .flat_map(|p| p.indices.clone())
            .map(|i| self.indices[i as usize] as usize)
            .collect();
        all.sort_unstable();
        all.dedup();
        all
    }
}

#[cfg(test)]
/// Is the first hit on the outside, how far away, and how far behind it is the next?
pub(super) fn hit(triangles: &[[Vec3; 3]], from: Vec3, way: Vec3) -> Option<(bool, f32, f32)> {
    let (mut first, mut outer, mut second) = (f32::INFINITY, true, f32::INFINITY);
    for [a, b, c] in triangles {
        let (u, v) = (*b - *a, *c - *a);
        let across = way.cross(v);
        let det = u.dot(across);
        if det.abs() < 1e-12 {
            continue;
        }
        let (to, open) = (from - *a, 1. / det);
        let s = to.dot(across) * open;
        let turned = to.cross(u);
        let t = way.dot(turned) * open;
        let far = v.dot(turned) * open;
        if s < 0. || t < 0. || s + t > 1. || far < 1e-4 {
            continue;
        }
        if far < first {
            (first, outer, second) = (far, det > 0., first);
        } else {
            second = second.min(far);
        }
    }
    first.is_finite().then_some((outer, first, second - first))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skeleton::PERSON as BONES;

    fn everybody() -> [(&'static str, Asset); 3] {
        [("person", PERSON), ("suit", SUIT), ("body", BODY)]
            .map(|(name, file)| (name, Asset::read(file).unwrap()))
    }

    #[test]
    fn the_mesh_was_made_around_the_skeleton() {
        for (who, asset) in everybody() {
            for (i, (file, code)) in asset.heads.iter().zip(BONES.heads).enumerate() {
                for (a, b) in file.iter().zip(code) {
                    assert!(
                        (f64::from(*a) - b).abs() < 1e-5,
                        "{who} {}: {file:?} is not {code:?}",
                        NAMES[i]
                    );
                }
            }
        }
    }

    #[test]
    fn a_person_stands_on_the_ground_and_faces_forward() {
        for ((who, a), tall) in everybody().iter().zip([1.76..1.82, 1.8..1.88, 1.76..1.815]) {
            for (mesh, most) in [(&a.near, 95_000), (&a.middle, 26_000), (&a.far, 7_000)] {
                let points: Vec<_> = a.used(mesh).into_iter().map(|i| a.points[i]).collect();
                let low = points
                    .iter()
                    .map(|p| p.position[1])
                    .fold(f32::INFINITY, f32::min);
                let high = points.iter().map(|p| p.position[1]).fold(0., f32::max);
                assert!(low.abs() < 0.003, "soles at {low}");
                assert!(tall.contains(&high), "{who} is {high} m tall");
                // Hairs are drawn only for a face that fills the picture.
                let skin = mesh.parts.iter().filter(|p| p.kind != Kind::Strand);
                let corners: u32 = skin.map(|p| p.indices.len() as u32).sum();
                assert!(corners / 3 < most, "{} triangles", corners / 3);
                for p in &points {
                    assert_eq!(p.weights[0].iter().map(|&w| u32::from(w)).sum::<u32>(), 255);
                }
                // Toes reach further ahead of the ankles than the heels behind.
                let boots = points
                    .iter()
                    .filter(|p| p.position[1] < 0.08)
                    .map(|p| p.position[2]);
                let (back, front) = boots.fold((0f32, 0f32), |(a, b), z| (a.min(z), b.max(z)));
                let length = front - back;
                let feet = if *who == "body" {
                    0.24..0.285
                } else {
                    0.285..0.315
                };
                assert!(
                    feet.contains(&length) && front > -back,
                    "{who} has feet of {length} m"
                );
            }
        }
    }

    #[test]
    fn the_shovel_has_its_edge_at_the_origin() {
        let a = Asset::read(PERSON).unwrap();
        let points = a.used(&a.shovel).into_iter().map(|i| a.points[i].position);
        let (low, high) = points.fold((f32::INFINITY, 0f32), |(l, h), p| {
            (l.min(p[1]), h.max(p[1]))
        });
        assert!(
            low.abs() < 0.003 && (1.15..1.25).contains(&high),
            "{low} to {high}"
        );
    }

    fn skin(a: &Asset, mesh: &Mesh) -> Vec<[Vec3; 3]> {
        mesh.parts
            .iter()
            .filter(|p| matches!(p.kind, Kind::Body | Kind::Head))
            .flat_map(|p| {
                a.indices[p.indices.start as usize..p.indices.end as usize]
                    .as_chunks::<3>()
                    .0
            })
            .map(|t| t.map(|i| &a.points[i as usize]))
            .filter(|t| t.iter().all(|p| p.cover[1] == 5))
            .map(|t| t.map(|p| Vec3::from(p.position)))
            .collect()
    }

    #[test]
    fn skin_around_the_ears_and_jaw_has_no_open_edges() {
        use std::collections::BTreeMap;

        for (who, bytes) in [("person", PERSON), ("body", BODY)] {
            let a = Asset::geometry(bytes).unwrap();
            for mesh in [&a.near, &a.middle, &a.far] {
                let mut edges = BTreeMap::new();
                for tri in skin(&a, mesh) {
                    // A seam in the UVs can have two vertices at one place.
                    let ids = tri.map(|p| (p * 1e6).round().as_ivec3().to_array());
                    for [u, v] in [[0, 1], [1, 2], [2, 0]] {
                        let mut edge = [ids[u], ids[v]];
                        edge.sort_unstable();
                        *edges.entry(edge).or_insert(0) += 1;
                    }
                }
                let mut gaps = vec![];
                for ([u, v], count) in edges {
                    if count != 1 {
                        continue;
                    }
                    let [x, y, z] = std::array::from_fn(|k| (u[k] + v[k]) as f32 * 0.0005);
                    // Only the openings inside the mouth and eye sockets and the cuts under
                    // the hat and inside the collar are intentional. Dimensions in mm.
                    let mouth = x.abs() < 26. && (1598.0..1612.).contains(&y) && z > 135.;
                    let eyes =
                        (12.0..49.).contains(&x.abs()) && (1654.0..1692.).contains(&y) && z > 109.;
                    if (1522.0..1690.).contains(&y) && !mouth && !eyes {
                        gaps.push([x, y, z]);
                    }
                }
                assert!(
                    gaps.is_empty(),
                    "{who}: {} open edges, first at {:?} mm",
                    gaps.len(),
                    gaps[0]
                );
            }
        }
    }

    #[test]
    fn a_broad_jaw_with_a_clear_angle_and_chin() {
        for (who, bytes) in [("person", PERSON), ("body", BODY)] {
            let a = Asset::geometry(bytes).unwrap();
            let tris = skin(&a, &a.near);
            for side in [-1., 1.] {
                let jaw = Vec3::new(side * 0.2, 1.586, 0.064);
                let chin = Vec3::new(side * 0.021, 1.574, 0.25);
                let width = 2. * (0.2 - hit(&tris, jaw, -side * Vec3::X).unwrap().1);
                let reach = 0.25 - hit(&tris, chin, -Vec3::Z).unwrap().1;
                assert!((0.120..0.137).contains(&width), "{who} jaw width {width} m");
                assert!((0.147..0.156).contains(&reach), "{who} chin at {reach} m");
            }
        }
    }

    #[test]
    fn short_separate_lashes_on_each_upper_lid() {
        for (who, bytes) in [("person", PERSON), ("body", BODY)] {
            let a = Asset::geometry(bytes).unwrap();
            assert!(
                a.near.parts.iter().all(|p| p.kind != Kind::Hair),
                "{who}: a painted strip"
            );
            let mut count = [0; 2];
            for hair in a.near.parts.iter().filter(|p| p.kind == Kind::Strand) {
                let indices = &a.indices[hair.indices.start as usize..hair.indices.end as usize];
                for blade in indices.as_chunks::<9>().0 {
                    let point = |i: usize| Vec3::from(a.points[blade[i] as usize].position);
                    let root = (point(0) + point(1)) * 0.5;
                    if (1.671..1.679).contains(&root.y)
                        && root.z > 0.13
                        && (0.018..0.045).contains(&root.x.abs())
                    {
                        let diameter = point(0).distance(point(1));
                        let length = root.distance(point(8));
                        assert!(
                            (0.00007..0.00016).contains(&diameter),
                            "{who} lash diameter {diameter} m"
                        );
                        assert!(
                            (0.0015..0.007).contains(&length),
                            "{who} lash length {length} m"
                        );
                        count[usize::from(root.x > 0.)] += 1;
                    }
                }
            }
            assert!(
                count.iter().all(|n| (80..=160).contains(n)),
                "{who} {count:?} lashes"
            );
        }
    }

    #[test]
    fn eyes_that_look_out_of_a_person_see_no_inner_side() {
        for (who, a) in everybody() {
            let shown = |k: Kind| !matches!(k, Kind::Head | Kind::Hair | Kind::Strand);
            let triangles: Vec<[Vec3; 3]> = a
                .near
                .parts
                .iter()
                .filter(|p| shown(p.kind))
                .flat_map(|p| a.indices[p.indices.start as usize..p.indices.end as usize].chunks(3))
                .map(|t| [0, 1, 2].map(|k| Vec3::from(a.points[t[k] as usize].position)))
                .collect();
            let head = Vec3::from(a.heads[crate::skeleton::Joint::Head as usize]);
            // Between the brows, and right over the neck where the camera goes when it looks down.
            for ahead in [0.10, 0.06, 0.02] {
                // Beside the middle, where rays would run along the seam of both halves.
                let eye = head + Vec3::new(0.003, 0.043, ahead);
                let (mut met, mut inner) = (0, 0);
                for down in 0..24 {
                    for round in 0..48 {
                        let down = (down as f32 * 4. - 4.).to_radians();
                        let round = (round as f32 * 7.5 - 180.).to_radians();
                        let way = Vec3::new(
                            round.sin() * down.cos(),
                            -down.sin(),
                            round.cos() * down.cos(),
                        );
                        if let Some((outer, _, behind)) = hit(&triangles, eye, way) {
                            met += 1;
                            // A turned edge has its cloth right behind it. A hollow has not.
                            inner += usize::from(!outer && behind > 0.006);
                        }
                    }
                }
                assert!(met > 100, "{who} sees nothing of the own body");
                assert_eq!(inner, 0, "{who} looks into the clothes, {inner} of {met}");
            }
        }
    }

    #[test]
    fn a_neck_ends_in_a_lid_for_the_own_eyes_only() {
        let a = Asset::read(PERSON).unwrap();
        for mesh in [&a.near, &a.middle, &a.far] {
            let lids = mesh.parts.iter().filter(|p| p.kind == Kind::Lid);
            assert_eq!(lids.count(), 1);
        }
    }
}
