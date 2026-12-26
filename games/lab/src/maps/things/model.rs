//! Reads the files of things. They come from `tools/places/`, all in one format:
//!
//! - glTF binary, metres, Y up, the origin at the middle of the foot at ground level
//! - nodes `near`, `mid` and `far`, the last two not in all, with one mesh each, and
//!   `hull0`, `hull1` and so on, closed and convex
//! - one material: base colour, normal map, and occlusion, roughness and metal in one
use anyhow::{Context, Result, ensure};
use bytemuck::{Pod, Zeroable};
use glam::{DVec3, Vec3};
use gltf::{Document, Gltf, image::Source};
use image::{ImageFormat, RgbaImage};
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
/// Its surface in two images, each with all of its smaller ones.
pub struct Finish {
    /// Base colour as sRGB, and roughness.
    pub base: Vec<RgbaImage>,
    /// The normal along U and up, occlusion and metal.
    pub fine: Vec<RgbaImage>,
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
pub fn finish(glb: &[u8]) -> Result<Finish> {
    let (document, blob) = open(glb)?;
    let material = document.materials().next().context("no material")?;
    let rough = material.pbr_metallic_roughness();
    let image = |texture: gltf::Texture<'_>| {
        let Source::View { view, mime_type } = texture.source().source() else {
            anyhow::bail!("an image outside of the file");
        };
        ensure!(mime_type == "image/jpeg", "an image as {mime_type}");
        let bytes = &blob[view.offset()..view.offset() + view.length()];
        Ok(image::load_from_memory_with_format(bytes, ImageFormat::Jpeg)?.into_rgb8())
    };
    let colour = image(rough.base_color_texture().context("no colour")?.texture())?;
    let normal = image(
        material
            .normal_texture()
            .context("no normal map")?
            .texture(),
    )?;
    let more = rough.metallic_roughness_texture().context("no roughness")?;
    let more = image(more.texture())?;
    let size = colour.dimensions();
    ensure!(
        normal.dimensions() == size && more.dimensions() == size && size.0.is_power_of_two(),
        "images of different sizes"
    );
    let base = RgbaImage::from_fn(size.0, size.1, |x, y| {
        let [r, g, b] = colour.get_pixel(x, y).0;
        image::Rgba([r, g, b, more.get_pixel(x, y).0[1]])
    });
    let fine = RgbaImage::from_fn(size.0, size.1, |x, y| {
        let ([nx, ny, _], [occlusion, _, metal]) =
            (normal.get_pixel(x, y).0, more.get_pixel(x, y).0);
        image::Rgba([nx, ny, occlusion, metal])
    });
    Ok(Finish {
        base: smaller(base, true),
        fine: smaller(fine, false),
    })
}
/// An image and each half as wide as the one before. Colours are averaged as light.
fn smaller(first: RgbaImage, colour: bool) -> Vec<RgbaImage> {
    let light: Vec<f32> = (0..256).map(|v| (v as f32 / 255.).powf(2.2)).collect();
    let mut all = vec![first];
    while let Some(last) = all.last().filter(|i| i.width() > 1) {
        let next = RgbaImage::from_fn(last.width() / 2, last.height() / 2, |x, y| {
            let four = [[0, 0], [1, 0], [0, 1], [1, 1]]
                .map(|[i, k]| last.get_pixel(2 * x + i, 2 * y + k).0);
            image::Rgba(std::array::from_fn(|c| {
                if colour && c < 3 {
                    let mean = four.iter().map(|p| light[p[c] as usize]).sum::<f32>() / 4.;
                    (255. * mean.powf(1. / 2.2)).round() as u8
                } else {
                    (four
                        .iter()
                        .map(|p| u32::from(p[c]))
                        .sum::<u32>()
                        .div_ceil(4)) as u8
                }
            }))
        });
        all.push(next);
    }
    all
}
