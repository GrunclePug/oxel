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

/// What shows on one side of a surface. Colours are linear and, like the
/// other properties, describe the solid part only. The default is a hole.
#[derive(Clone, Copy, Debug, Default)]
pub struct SurfaceMean {
    pub colour: [f32; 3],
    pub coverage: f32,
    pub slope: [f32; 2],
    /// Mean squared length. Keep the raw moment so it can be filtered again.
    pub square: f32,
    /// Share of diffuse light blocked by relief within the material.
    pub shadow: f32,
    pub height: f32,
}

impl SurfaceMean {
    /// Isotropic part of the slope distribution (Olano and Baker, 2010).
    pub fn spread(self) -> f32 {
        (self.square - self.slope.iter().map(|x| x * x).sum::<f32>()).max(0.)
    }

    fn combine<const N: usize>(parts: [Self; N], weights: [f32; N], area: f32) -> Self {
        let sum: f32 = weights.iter().sum();
        if sum == 0. {
            return Self::default();
        }
        let fractions = weights.map(|w| w / sum);
        let mean = |values: [f32; N]| values.into_iter().zip(fractions).map(|(x, w)| x * w).sum();
        Self {
            coverage: sum / area,
            colour: std::array::from_fn(|i| mean(parts.map(|p| p.colour[i]))),
            slope: std::array::from_fn(|i| mean(parts.map(|p| p.slope[i]))),
            square: mean(parts.map(|p| p.square)),
            shadow: mean(parts.map(|p| p.shadow)),
            height: mean(parts.map(|p| p.height)),
        }
    }

    /// Along a ray, only the gaps in front show what lies behind. Composite
    /// each column in viewing order BEFORE averaging neighbouring columns
    /// (Crassin et al., 2011). Do the opposite side in reverse order.
    pub fn over(self, back: Self) -> Self {
        Self::combine(
            [self, back],
            [self.coverage, (1. - self.coverage) * back.coverage],
            1.,
        )
    }

    /// Four equal areas beside one another, seen from the same side.
    pub fn quarters(four: [Self; 4]) -> Self {
        Self::combine(four, four.map(|p| p.coverage), 4.)
    }
}

impl Picture {
    /// Visit the same levels uploaded by [`Pictures`], finest first. Each
    /// slice is row major, one square with the given side in texels.
    /// With `cut`, blue is coverage. Otherwise it is the height of solid bark.
    ///
    /// # Errors
    /// Colour and relief must be equal squares with a power-of-two side.
    pub fn averages(
        &self,
        cut: bool,
        mut visit: impl FnMut(u32, usize, &[SurfaceMean]),
    ) -> Result<()> {
        let width = self.colour.width();
        ensure!(
            width.is_power_of_two()
                && self.colour.height() == width
                && self.relief.dimensions() == (width, width),
            "expected square colour and relief with a power-of-two side"
        );
        let mut texels: Vec<_> = self
            .colour
            .pixels()
            .zip(self.relief.pixels())
            .map(|(c, r)| {
                let [x, y, b] = r.0.map(|v| f32::from(v) / 255.);
                let slope = [x, y].map(|v| ((255. * v - 128.) / 127.).max(-1.));
                let square = slope[0] * slope[0] + slope[1] * slope[1];
                // For a cut-out, the tangent plane hides part of a cosine
                // hemisphere tilted by the normal. Bark has measured height,
                // with the bottom of a crack receiving 45% of open sky.
                let shadow = if cut {
                    0.5 * (1. - (1. - square).max(0.).sqrt())
                } else {
                    0.55 * (1. - b)
                };
                SurfaceMean {
                    colour: c.0.map(light),
                    coverage: if cut { b } else { 1. },
                    height: if cut { 0. } else { b },
                    slope,
                    square,
                    shadow,
                }
            })
            .collect();
        for level in 0..=width.ilog2() {
            let side = (width >> level) as usize;
            visit(level, side, &texels);
            if side > 1 {
                // The output is always behind the next unread pair of rows.
                for i in 0..texels.len() / 4 {
                    let half = side / 2;
                    let j = 2 * ((i / half) * side + i % half);
                    texels[i] = SurfaceMean::quarters(
                        [j, j + 1, j + side, j + side + 1].map(|k| texels[k]),
                    );
                }
                texels.truncate(texels.len() / 4);
            }
        }
        Ok(())
    }
}

fn upload(
    queue: &Queue,
    [colours, reliefs]: [&Texture; 2],
    layer: u32,
    picture: &Picture,
    cut: bool,
) {
    picture
        .averages(cut, |level, side, texels| {
            let byte = |v: f32| (255. * v.clamp(0., 1.)).round() as u8;
            // Multiply in linear light before hardware interpolation. Even a
            // full-resolution texel may have a transparent neighbour.
            let colour: Vec<[u8; 4]> = texels
                .iter()
                .map(|t| {
                    let [r, g, b] = t.colour.map(|v| shown(v * t.coverage));
                    [r, g, b, byte(if cut { t.coverage } else { t.height })]
                })
                .collect();
            let relief: Vec<[u8; 4]> = texels
                .iter()
                .map(|t| {
                    // Neutral must be exact, even in the empty space
                    // beside a needle: decoding divides by coverage.
                    let [x, y] = t
                        .slope
                        .map(|v| (128. + 127. * v * t.coverage).round() as u8);
                    [
                        x,
                        y,
                        byte(0.5 * t.square * t.coverage),
                        byte(t.shadow * t.coverage),
                    ]
                })
                .collect();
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
        })
        .expect("the array dimensions have been checked");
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
            let textures =
                [TextureFormat::Rgba8UnormSrgb, TextureFormat::Rgba8Unorm].map(|format| {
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
        let needle = |x: u32| x.is_multiple_of(7);
        let page = Picture {
            colour: RgbImage::from_fn(64, 64, |x, _| {
                image::Rgb(if needle(x) { [0, 255, 0] } else { [255; 3] })
            }),
            relief: RgbImage::from_fn(64, 64, |x, _| {
                image::Rgb([128, 128, if needle(x) { 255 } else { 0 }])
            }),
        };
        let mut last = 0;
        page.averages(true, |level, side, texels| {
            let cover = texels.iter().map(|t| t.coverage).sum::<f32>() / (side * side) as f32;
            assert!((cover - 10. / 64.).abs() < 1e-6);
            for t in texels.iter().filter(|t| t.coverage > 0.) {
                assert_eq!(t.slope, [0.; 2]);
                assert!(
                    t.colour[0] < 1e-6 && t.colour[1] > 0.999,
                    "{t:?} at {level}"
                );
            }
            last = level;
        })
        .unwrap();
        assert_eq!(last, 6);
    }

    #[test]
    fn steep_facets_keep_their_spread_and_shadow() {
        let bark = Picture {
            colour: RgbImage::from_fn(2, 2, |x, _| image::Rgb([if x == 0 { 0 } else { 255 }; 3])),
            relief: RgbImage::from_fn(2, 2, |x, _| {
                image::Rgb(if x == 0 { [0, 128, 0] } else { [255, 128, 255] })
            }),
        };
        bark.averages(false, |_, side, texels| {
            if side == 1 {
                let t = texels[0];
                assert_eq!(t.coverage, 1.);
                assert_eq!(t.colour, [0.5; 3]);
                assert!((t.spread() - 1.).abs() < 1e-5);
                assert!((t.shadow - 0.275).abs() < 1e-6);
            }
        })
        .unwrap();
    }

    #[test]
    fn a_wall_keeps_its_own_side_and_a_gap_shows_the_back() {
        let a = SurfaceMean {
            coverage: 1.,
            colour: [1., 0., 0.],
            ..Default::default()
        };
        let b = SurfaceMean {
            colour: [0., 0., 1.],
            ..a
        };
        assert_eq!(a.over(b).colour, a.colour);
        assert_eq!(b.over(a).colour, b.colour);
        let half = SurfaceMean { coverage: 0.5, ..a };
        assert_eq!(half.over(b).colour, [0.5, 0., 0.5]);
        assert_eq!(half.over(half).coverage, 0.75);
        let gap = SurfaceMean::default();
        let wall = SurfaceMean::quarters([a.over(gap), gap.over(b), a.over(gap), gap.over(b)]);
        assert_eq!(wall.coverage, 1.);
    }
    #[test]
    fn colours_come_back_as_they_were() {
        for v in 0..=255 {
            assert!(shown(light(v)).abs_diff(v) <= 1, "{v}");
        }
    }
}
