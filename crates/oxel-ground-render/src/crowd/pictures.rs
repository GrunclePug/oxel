//! Pictures of bark and of twigs on the graphics card.
use crate::Gpu;
use anyhow::{Result, ensure};
use image::RgbImage;
use std::sync::OnceLock;
use wgpu::*;

/// Colour in sRGB without light in it. Relief has the normal along the picture's right and up
/// in red and green, and in blue the height, or on a page of cut-outs what they cover.
pub struct Picture {
    pub colour: RgbImage,
    pub relief: RgbImage,
}
/// What the coats of a [`Crowd`](super::Crowd) show, see [`Skin`](super::Skin).
pub struct Pictures {
    /// Colour and relief of the tiles, then of the pages.
    pub(crate) views: [TextureView; 4],
}

/// From sRGB to light and back, the way back in steps fine enough for the darkest colours.
fn light(v: u8) -> f32 {
    static TABLE: OnceLock<[f32; 256]> = OnceLock::new();
    TABLE.get_or_init(|| {
        std::array::from_fn(|i| {
            let v = i as f32 / 255.;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        })
    })[usize::from(v)]
}
fn shown(v: f32) -> u8 {
    static TABLE: OnceLock<Vec<u8>> = OnceLock::new();
    const STEPS: f32 = 8191.;
    TABLE.get_or_init(|| {
        (0..=STEPS as u32)
            .map(|i| {
                let v = i as f32 / STEPS;
                let v = if v <= 0.003_130_8 {
                    12.92 * v
                } else {
                    1.055 * v.powf(1. / 2.4) - 0.055
                };
                (255. * v).round() as u8
            })
            .collect()
    })[(v.clamp(0., 1.) * STEPS) as usize]
}

/// One level of a picture: light, height or cover, and slopes.
type Texel = [f32; 6];
/// The next smaller version. On a page of cut-outs what is cut away counts for nothing in
/// colour and slope, else leaves would take on the colour of the gaps from afar.
fn halve(texels: &[Texel], side: usize, cut: bool) -> Vec<Texel> {
    let half = side / 2;
    (0..half * half)
        .map(|i| {
            let (x, y) = (2 * (i % half), 2 * (i / half));
            let four =
                [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(a, b)| texels[(y + b) * side + x + a]);
            let cover: f32 = four.iter().map(|t| t[3]).sum();
            std::array::from_fn(|k| {
                if cut && k != 3 && cover > 0. {
                    four.iter().map(|t| t[3] * t[k]).sum::<f32>() / cover
                } else {
                    0.25 * four.iter().map(|t| t[k]).sum::<f32>()
                }
            })
        })
        .collect()
}

fn upload(
    queue: &Queue,
    [colours, reliefs]: [&Texture; 2],
    layer: u32,
    picture: &Picture,
    cut: bool,
) {
    let side = colours.width() as usize;
    let mut texels: Vec<Texel> = picture
        .colour
        .pixels()
        .zip(picture.relief.pixels())
        .map(|(c, r)| {
            let [red, green, blue] = c.0.map(light);
            let [x, y, high] = r.0.map(|v| f32::from(v) / 255.);
            [red, green, blue, high, x, y]
        })
        .collect();
    for level in 0..colours.mip_level_count() {
        let side = side >> level;
        let byte = |v: f32| (255. * v.clamp(0., 1.)).round() as u8;
        let colour: Vec<[u8; 4]> = texels
            .iter()
            .map(|t| [shown(t[0]), shown(t[1]), shown(t[2]), byte(t[3])])
            .collect();
        let relief: Vec<[u8; 2]> = texels.iter().map(|t| [byte(t[4]), byte(t[5])]).collect();
        let write = |texture: &Texture, bytes: &[u8]| {
            queue.write_texture(
                TexelCopyTextureInfo {
                    mip_level: level,
                    origin: Origin3d {
                        x: 0,
                        y: 0,
                        z: layer,
                    },
                    ..texture.as_image_copy()
                },
                bytes,
                TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some((bytes.len() / side) as u32),
                    rows_per_image: None,
                },
                Extent3d {
                    width: side as u32,
                    height: side as u32,
                    depth_or_array_layers: 1,
                },
            );
        };
        write(colours, bytemuck::cast_slice(&colour));
        write(reliefs, bytemuck::cast_slice(&relief));
        if side > 1 {
            texels = halve(&texels, side, cut);
        }
    }
}

impl Pictures {
    /// White, for a crowd that wears none.
    pub(super) fn blank(gpu: &Gpu) -> Self {
        let white = [Picture {
            colour: RgbImage::from_pixel(1, 1, image::Rgb([255; 3])),
            relief: RgbImage::from_pixel(1, 1, image::Rgb([128, 128, 255])),
        }];
        Self::new(&gpu.device, &gpu.queue, &white, &white).expect("one pixel is a square")
    }
    /// Tiles that go on for ever, and pages of cut-outs. It takes as long as some frames, on
    /// any thread.
    ///
    /// # Errors
    /// If those of a kind are not squares of one size, a power of two.
    pub fn new(
        device: &Device,
        queue: &Queue,
        tiles: &[Picture],
        pages: &[Picture],
    ) -> Result<Self> {
        let make = |all: &[Picture], cut: bool| -> Result<[TextureView; 2]> {
            let side = all.first().map_or(1, |p| p.colour.width());
            let fits = |p: &Picture| {
                [&p.colour, &p.relief]
                    .iter()
                    .all(|i| i.dimensions() == (side, side))
            };
            ensure!(
                side.is_power_of_two() && all.iter().all(fits),
                "pictures of a kind must be squares of one size, a power of two"
            );
            let textures = [TextureFormat::Rgba8UnormSrgb, TextureFormat::Rg8Unorm].map(|format| {
                device.create_texture(&TextureDescriptor {
                    label: Some("Pictures of a crowd"),
                    size: Extent3d {
                        width: side,
                        height: side,
                        depth_or_array_layers: all.len().max(1) as u32,
                    },
                    mip_level_count: side.ilog2() + 1,
                    sample_count: 1,
                    dimension: TextureDimension::D2,
                    format,
                    usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                    view_formats: &[],
                })
            });
            std::thread::scope(|threads| {
                for (layer, picture) in all.iter().enumerate() {
                    let to = textures.each_ref();
                    threads.spawn(move || upload(queue, to, layer as u32, picture, cut));
                }
            });
            Ok(textures.map(|t| {
                t.create_view(&TextureViewDescriptor {
                    dimension: Some(TextureViewDimension::D2Array),
                    ..Default::default()
                })
            }))
        };
        let ([a, b], [c, d]) = (make(tiles, false)?, make(pages, true)?);
        Ok(Self {
            views: [a, b, c, d],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needles stay green and cover as much, however small the picture is.
    #[test]
    fn small_versions_keep_colour_and_cover() {
        let side = 64;
        let needle = |i: usize| (i % side).is_multiple_of(7);
        let mut texels: Vec<Texel> = (0..side * side)
            .map(|i| match needle(i) {
                true => [0., 1., 0., 1., 0.5, 0.5],
                false => [1., 1., 1., 0., 0.5, 0.5],
            })
            .collect();
        let cover =
            |texels: &[Texel]| texels.iter().map(|t| t[3]).sum::<f32>() / texels.len() as f32;
        let first = cover(&texels);
        for level in 0..5 {
            texels = halve(&texels, side >> level, true);
            assert!((cover(&texels) - first).abs() < 1e-3);
            for t in texels.iter().filter(|t| t[3] > 0.) {
                assert!(t[0] < 1e-6 && t[1] > 0.999, "{t:?} at {level}");
            }
        }
    }
    #[test]
    fn colours_come_back_as_they_were() {
        for v in 0..=255 {
            assert!(shown(light(v)).abs_diff(v) <= 1, "{v}");
        }
    }
}
