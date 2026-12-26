//! Reads a person. This is one fixed layout of glTF, written by
//! `assets/build/glb.py`, and not an importer for any file.
use crate::skeleton::JOINTS;
use anyhow::{Context, Result, ensure};
use bytemuck::{Pod, Zeroable};
use image::RgbaImage;
use serde_json::Value;
use std::ops::Range;

pub const PERSON: &[u8] = include_bytes!("../../assets/person.glb");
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
}

/// What a part of the mesh needs from the one who draws it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Body,
    /// Hidden from the eyes that look out of it.
    Head,
    /// The same, with holes in its texture.
    Hair,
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

/// Colour with metal or coverage, and what the light does on the surface.
pub struct Coat {
    pub base: RgbaImage,
    /// Occlusion, roughness and metal.
    pub finish: RgbaImage,
    pub normal: RgbaImage,
}

pub struct Asset {
    pub heads: [[f32; 3]; JOINTS],
    pub points: Vec<Point>,
    pub indices: Vec<u32>,
    pub near: Mesh,
    pub far: Mesh,
    pub shovel: Mesh,
    pub coats: Vec<Coat>,
}

fn number(v: &Value) -> Result<usize> {
    Ok(v.as_u64().context("missing number in the person")? as usize)
}
fn word(b: &[u8]) -> usize {
    u32::from_le_bytes(b[..4].try_into().expect("four bytes")) as usize
}

impl Asset {
    pub fn read(file: &[u8]) -> Result<Self> {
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
            Ok(image::load_from_memory(bytes)?.to_rgba8())
        };

        let mut heads = [[0.; 3]; JOINTS];
        let bones = json["skins"][0]["joints"].as_array().context("the bones")?;
        ensure!(bones.len() == JOINTS);
        let inverse = field(&json["skins"][0]["inverseBindMatrices"], 5126, 64)?;
        for (i, node) in bones.iter().enumerate() {
            ensure!(
                json["nodes"][number(node)?]["name"] == NAMES[i],
                "bones out of order"
            );
            let m: &[[u8; 4]] = inverse[i].as_chunks().0;
            heads[i] = [12, 13, 14].map(|k| -f32::from_le_bytes(m[k]));
        }

        let mut coats = vec![];
        for m in json["materials"].as_array().context("materials")? {
            let pbr = &m["pbrMetallicRoughness"];
            coats.push(Coat {
                base: picture(&pbr["baseColorTexture"])?,
                finish: picture(&pbr["metallicRoughnessTexture"])?,
                normal: picture(&m["normalTexture"])?,
            });
        }

        let mut out = Self {
            heads,
            points: vec![],
            indices: vec![],
            near: Mesh::default(),
            far: Mesh::default(),
            shovel: Mesh::default(),
            coats,
        };
        for mesh in json["meshes"].as_array().context("meshes")? {
            let mut parts = vec![];
            for part in mesh["primitives"].as_array().context("parts")? {
                let kind = match part["extras"]["kind"].as_str() {
                    Some("body") => Kind::Body,
                    Some("head") => Kind::Head,
                    Some("hair") => Kind::Hair,
                    other => anyhow::bail!("unknown part {other:?}"),
                };
                let layer = number(&part["material"])? as i16;
                let a = &part["attributes"];
                let positions = field(&a["POSITION"], 5126, 12)?;
                let normals = field(&a["NORMAL"], 5122, 8)?;
                let tangents = field(&a["TANGENT"], 5122, 8)?;
                let uvs = field(&a["TEXCOORD_0"], 5123, 4)?;
                let joints = field(&a["JOINTS_0"], 5121, 4)?;
                let weights = field(&a["WEIGHTS_0"], 5121, 4)?;
                let count = positions.len();
                for f in [&normals, &tangents, &uvs, &joints, &weights] {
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
                        tangent: std::array::from_fn(|k| short(tangents[i], k)),
                        uv: std::array::from_fn(|k| short(uvs[i], k) as u16),
                        joints: [
                            joints[i].try_into().expect("four bytes for each point"),
                            [0; 4],
                        ],
                        weights: [
                            weights[i].try_into().expect("four bytes for each point"),
                            [0; 4],
                        ],
                    });
                    ensure!(
                        joints[i].iter().all(|&j| usize::from(j) < JOINTS),
                        "unknown bone"
                    );
                }
                let start = out.indices.len() as u32;
                for index in field(&part["indices"], 5125, 4)? {
                    let index = word(index);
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
                Some("near") => out.near = made,
                Some("far") => out.far = made,
                Some("shovel") => out.shovel = made,
                other => anyhow::bail!("unknown mesh {other:?}"),
            }
        }
        ensure!(
            !out.near.parts.is_empty() && !out.far.parts.is_empty(),
            "a level is missing"
        );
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
mod tests {
    use super::*;
    use crate::skeleton::PERSON as BONES;

    fn everybody() -> [(&'static str, Asset); 2] {
        [("person", PERSON), ("suit", SUIT)].map(|(name, file)| (name, Asset::read(file).unwrap()))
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
        for ((who, a), tall) in everybody().iter().zip([1.76..1.82, 1.8..1.88]) {
            for (mesh, most) in [(&a.near, 45_000), (&a.far, 6_000)] {
                let points: Vec<_> = a.used(mesh).into_iter().map(|i| a.points[i]).collect();
                let low = points
                    .iter()
                    .map(|p| p.position[1])
                    .fold(f32::INFINITY, f32::min);
                let high = points.iter().map(|p| p.position[1]).fold(0., f32::max);
                assert!(low.abs() < 0.003, "soles at {low}");
                assert!(tall.contains(&high), "{who} is {high} m tall");
                let corners: u32 = mesh.parts.iter().map(|p| p.indices.len() as u32).sum();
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
                assert!(
                    (0.285..0.315).contains(&length) && front > -back,
                    "{who} has boots of {length} m"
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
}
