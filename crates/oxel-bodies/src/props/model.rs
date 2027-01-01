//! Reads the files of things. They come from `tools/places/`, all in one format:
//!
//! - glTF binary, metres, Y up, the origin at the middle of the foot at ground level
//! - nodes `near`, `mid` and `far`, the last two not in all, with one mesh each, and
//!   `hull0`, `hull1` and so on, closed and convex
//! - one material: base colour, normal map, and occlusion, roughness and metal in one
use anyhow::{Context, Result, ensure};
use bytemuck::{Pod, Zeroable};
use glam::{DVec3, Vec3};
use gltf::{Document, Gltf};
use std::ops::Range;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Corner {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub colour: [u8; 4],
}
/// One detail, as ranges of the corners and of the numbers of its triangles. Those count
/// from its first corner.
#[derive(Clone, Debug)]
pub struct Level {
    pub corners: Range<u32>,
    pub indices: Range<u32>,
}
/// All details, finest first.
pub struct Mesh {
    pub corners: Vec<Corner>,
    pub indices: Vec<u32>,
    pub levels: Vec<Level>,
    /// Middle and radius of a ball around it.
    pub ball: (Vec3, f32),
}
pub const LEVELS: [&str; 3] = ["near", "mid", "far"];

fn open(glb: &[u8]) -> Result<(Document, Vec<u8>)> {
    let Gltf { document, blob } = Gltf::from_slice(glb)?;
    Ok((document, blob.context("a glb without its binary part")?))
}
/// The convex pieces, by their numbers.
pub fn hulls(glb: &[u8]) -> Result<Vec<Vec<DVec3>>> {
    let (document, blob) = open(glb)?;
    let mut all = vec![];
    for node in document.nodes() {
        let Some(number) = node.name().and_then(|n| n.strip_prefix("hull")) else {
            continue;
        };
        let number: u32 = number.parse().context("a hull without a number")?;
        let mut points = vec![];
        for part in node.mesh().context("a hull without a mesh")?.primitives() {
            let reader = part.reader(|_| Some(&blob));
            let places = reader.read_positions().context("a hull without corners")?;
            points.extend(places.map(|p| Vec3::from(p).as_dvec3()));
        }
        // A mesh has a corner once for each of its sides.
        points.sort_by(|a, b| {
            let by = |k: usize| a[k].total_cmp(&b[k]);
            by(0).then(by(1)).then(by(2))
        });
        points.dedup();
        ensure!(points.len() >= 4, "hull {number} is flat");
        all.push((number, points));
    }
    ensure!(!all.is_empty(), "nothing to run into");
    all.sort_by_key(|h| h.0);
    Ok(all.into_iter().map(|h| h.1).collect())
}
pub fn mesh(glb: &[u8]) -> Result<Mesh> {
    let (document, blob) = open(glb)?;
    let (mut corners, mut indices, mut levels) = (vec![], vec![], vec![]);
    for name in LEVELS {
        let Some(node) = document.nodes().find(|n| n.name() == Some(name)) else {
            continue;
        };
        let part = (node.mesh().and_then(|m| m.primitives().next()))
            .with_context(|| format!("{name} without a mesh"))?;
        let reader = part.reader(|_| Some(&blob));
        let first = [corners.len(), indices.len()].map(|n| n as u32);
        let places = reader.read_positions().context("no positions")?;
        let mut normals = reader.read_normals().context("no normals")?;
        let mut uvs = reader.read_tex_coords(0).context("no uv")?.into_f32();
        let mut colours = reader.read_colors(0).map(|c| c.into_rgba_u8());
        for position in places {
            corners.push(Corner {
                position,
                normal: normals.next().context("too few normals")?,
                uv: uvs.next().context("too few uv")?,
                colour: (colours.as_mut().and_then(|c| c.next())).unwrap_or([255; 4]),
            });
        }
        indices.extend(reader.read_indices().context("no triangles")?.into_u32());
        let level = Level {
            corners: first[0]..corners.len() as u32,
            indices: first[1]..indices.len() as u32,
        };
        let count = level.corners.len() as u32;
        ensure!(
            indices[first[1] as usize..].iter().all(|i| *i < count),
            "{name} has a triangle without a corner"
        );
        levels.push(level);
    }
    ensure!(!levels.is_empty(), "nothing to see");
    let places = || corners.iter().map(|c| Vec3::from(c.position));
    let low = places().fold(Vec3::INFINITY, Vec3::min);
    let high = places().fold(Vec3::NEG_INFINITY, Vec3::max);
    let middle = 0.5 * (low + high);
    let radius = places().map(|p| p.distance(middle)).fold(0., f32::max);
    Ok(Mesh {
        corners,
        indices,
        levels,
        ball: (middle, radius),
    })
}
