//! Reads the baked surface images of a prop glTF binary and builds linear-light mipmaps.
use anyhow::{Context, Result, ensure};
use gltf::{Gltf, image::Source};
use image::{ImageFormat, RgbaImage};

/// Its surface in two images, each with all of its smaller ones.
pub struct Finish {
    /// Base colour as sRGB, and roughness.
    pub base: Vec<RgbaImage>,
    /// The normal along U and up, occlusion and metal.
    pub fine: Vec<RgbaImage>,
}

pub fn finish(glb: &[u8]) -> Result<Finish> {
    let Gltf { document, blob } = Gltf::from_slice(glb)?;
    let blob = blob.context("a glb without its binary part")?;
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
