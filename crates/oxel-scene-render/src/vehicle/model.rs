//! Reads the models of vehicles, which `tools/vehicles/convert.py` has written: a list of
//! nodes, each at its joint, with one mesh and with a word on how it moves. They come with
//! the program, so this knows no more of glTF than what is in them.
use crate::vehicle::Shape;
use anyhow::{Context, Result, bail, ensure};
use glam::DVec3;
use oxel_ground_render::SolidVertex;
use serde_json::Value;

pub struct Model {
    pub nodes: Vec<Node>,
}
/// A part that moves as one, or an empty place.
pub struct Node {
    pub name: String,
    /// Where its joint is while the vehicle stands, from the ground between its axles.
    pub joint: DVec3,
    pub shape: Shape,
    /// Nodes with the same number have the same shape.
    pub mesh: Option<u64>,
    /// How it moves, see the script.
    pub extras: Value,
}

fn number(v: &Value) -> Result<usize> {
    Ok(v.as_u64().context("a number is missing")? as usize)
}
fn floats<const N: usize>(v: &Value, default: f32) -> [f32; N] {
    std::array::from_fn(|i| v[i].as_f64().map_or(default, |x| x as f32))
}
struct File<'a> {
    json: Value,
    bytes: &'a [u8],
}
impl File<'_> {
    fn view(&self, index: usize) -> Result<&[u8]> {
        let v = &self.json["bufferViews"][index];
        let start = v["byteOffset"].as_u64().unwrap_or(0) as usize;
        let end = start + number(&v["byteLength"])?;
        self.bytes.get(start..end).context("a view past the end")
    }
    /// All numbers of an accessor, `width` for each item. Whole ones that stand for a
    /// share of one become that.
    fn read(&self, accessor: &Value) -> Result<(Vec<f32>, usize)> {
        let a = &self.json["accessors"][number(accessor)?];
        let width = match a["type"].as_str() {
            Some("SCALAR") => 1,
            Some("VEC2") => 2,
            Some("VEC3") => 3,
            Some("VEC4") => 4,
            other => bail!("{other:?} is no list of corners"),
        };
        let kind = number(&a["componentType"])?;
        let size = match kind {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            5125 | 5126 => 4,
            other => bail!("numbers of kind {other}"),
        };
        let share = a["normalized"].as_bool().unwrap_or(false);
        let index = number(&a["bufferView"])?;
        let all = self.view(index)?;
        let all = &all[a["byteOffset"].as_u64().unwrap_or(0) as usize..];
        let stride = self.json["bufferViews"][index]["byteStride"].as_u64();
        let stride = stride.map_or(width * size, |s| s as usize);
        let count = number(&a["count"])?;
        ensure!(count == 0 || (count - 1) * stride + width * size <= all.len());
        let one = |b: &[u8]| {
            let short = || [b[0], b[1]];
            let long = || [b[0], b[1], b[2], b[3]];
            let (v, most) = match kind {
                5120 => (f32::from(b[0] as i8), 127.),
                5121 => (f32::from(b[0]), 255.),
                5122 => (f32::from(i16::from_le_bytes(short())), 32767.),
                5123 => (f32::from(u16::from_le_bytes(short())), 65535.),
                5125 => (u32::from_le_bytes(long()) as f32, 1.),
                _ => (f32::from_le_bytes(long()), 1.),
            };
            if share { v / most } else { v }
        };
        let items = (0..count).flat_map(|i| (0..width).map(move |k| i * stride + k * size));
        Ok((items.map(|at| one(&all[at..])).collect(), width))
    }
    /// Which corner comes after which. A float would lose the last of many.
    fn order(&self, accessor: &Value) -> Result<Vec<u32>> {
        let a = &self.json["accessors"][number(accessor)?];
        let all = self.view(number(&a["bufferView"])?)?;
        let all = &all[a["byteOffset"].as_u64().unwrap_or(0) as usize..];
        let count = number(&a["count"])?;
        Ok(match number(&a["componentType"])? {
            5121 => all[..count].iter().map(|b| u32::from(*b)).collect(),
            5123 => {
                let (pairs, _) = all[..2 * count].as_chunks::<2>();
                pairs
                    .iter()
                    .map(|b| u32::from(u16::from_le_bytes(*b)))
                    .collect()
            }
            _ => {
                let (fours, _) = all[..4 * count].as_chunks::<4>();
                fours.iter().map(|b| u32::from_le_bytes(*b)).collect()
            }
        })
    }
}

impl Model {
    pub fn read(file: &[u8]) -> Result<Self> {
        let word = |at: usize| -> Result<usize> {
            let bytes = file.get(at..at + 4).context("the file is too short")?;
            Ok(u32::from_le_bytes(bytes.try_into()?) as usize)
        };
        ensure!(file.starts_with(b"glTF") && word(4)? == 2, "no glTF 2 file");
        let end = 20 + word(12)?;
        let file = File {
            json: serde_json::from_slice(&file[20..end])?,
            bytes: &file[end + 8..],
        };
        let mut nodes = vec![];
        for node in file.json["nodes"].as_array().context("no nodes")? {
            let name = node["name"].as_str().context("a node without a name")?;
            let [x, y, z] = floats(&node["translation"], 0.).map(f64::from);
            let [size, ..] = floats::<3>(&node["scale"], 1.);
            let mut shape = Shape::default();
            if let Some(mesh) = node["mesh"].as_u64() {
                let mesh = &file.json["meshes"][mesh as usize];
                for part in mesh["primitives"].as_array().context("an empty mesh")? {
                    add(&file, part, &mut shape).with_context(|| name.to_owned())?;
                }
            }
            for corner in &mut shape.corners {
                corner.position = corner.position.map(|x| x * size);
            }
            nodes.push(Node {
                name: name.to_owned(),
                joint: DVec3::new(x, y, z),
                shape,
                mesh: node["mesh"].as_u64(),
                extras: node["extras"].clone(),
            });
        }
        Ok(Self { nodes })
    }
}

/// Add the corners and triangles of one material.
fn add(file: &File<'_>, part: &Value, shape: &mut Shape) -> Result<()> {
    let of = &part["attributes"];
    let (places, 3) = file.read(&of["POSITION"])? else {
        bail!("places have three numbers");
    };
    let (normals, 3) = file.read(&of["NORMAL"])? else {
        bail!("normals have three numbers");
    };
    ensure!(places.len() == normals.len(), "a normal for each corner");
    let count = places.len() / 3;
    // Linear, with the shade of the corner in it, and then its clear coat.
    let (colours, 4) = file.read(&of["COLOR_0"])? else {
        bail!("colours have four numbers");
    };
    let material = match part["material"].as_u64() {
        Some(i) => &file.json["materials"][i as usize],
        None => &Value::Null,
    };
    let pbr = &material["pbrMetallicRoughness"];
    let share = |v: &Value| v.as_f64().map_or(1., |x| x as f32);
    let (rough, metal) = (
        share(&pbr["roughnessFactor"]),
        share(&pbr["metallicFactor"]),
    );
    let first = shape.corners.len() as u32;
    shape.corners.extend((0..count).map(|i| {
        let three = |of: &[f32]| std::array::from_fn(|k| of[3 * i + k]);
        SolidVertex {
            position: three(&places),
            normal: three(&normals),
            colour: std::array::from_fn(|k| colours[4 * i + k]),
            rough: rough.max(0.06),
            metal,
            coat: colours[4 * i + 3],
            ..Default::default()
        }
    }));
    let order = file.order(&part["indices"])?;
    ensure!(
        order.len().is_multiple_of(3) && order.iter().all(|&i| (i as usize) < count),
        "a triangle without its corners"
    );
    shape.indices.extend(order.into_iter().map(|i| first + i));
    Ok(())
}
