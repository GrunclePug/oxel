//! Periodic texture layers owned by the active style, with mips of their mean.
use super::{gpu::Gpu, scans};
use anyhow::{Result, ensure};
use image::RgbaImage;
use std::{borrow::Cow, sync::Arc};
use wgpu::*;

/// The built-in scans are decoded only while making the texture. A style
/// can be cloned or used to compile shaders without holding those pixels.
#[derive(Clone)]
pub enum Maps {
    Scans,
    Layers(Vec<Map>),
}

/// One periodic layer of a style.
#[derive(Clone)]
pub struct Map {
    pub image: Arc<RgbaImage>,
    /// Whether R, G and B are square roots of what they mean, so that dark tones get more
    /// steps. What is farther away then shows the mean of the colours and not of the roots.
    pub roots: bool,
}

/// The next level: the mean of each two by two texels.
fn halved(texels: &[[u8; 4]], side: usize, roots: bool) -> Vec<[u8; 4]> {
    let mut out = Vec::with_capacity(texels.len() / 4);
    for rows in texels.chunks_exact(2 * side) {
        let (a, b) = rows.split_at(side);
        let (a, b) = (a.as_chunks::<2>().0, b.as_chunks::<2>().0);
        out.extend(a.iter().zip(b).map(|(a, b)| {
            std::array::from_fn(|k| {
                let four = [a[0][k], a[1][k], b[0][k], b[1][k]].map(u32::from);
                if roots && k < 3 {
                    let squares: u32 = four.iter().map(|v| v * v).sum();
                    (0.5 * (squares as f32).sqrt()).round() as u8
                } else {
                    ((four.iter().sum::<u32>() + 2) / 4) as u8
                }
            })
        }));
    }
    out
}

fn upload(gpu: &Gpu, texture: &Texture, layer: u32, map: &Map) {
    let mut texels: Cow<'_, [[u8; 4]]> = Cow::Borrowed(map.image.as_raw().as_chunks().0);
    for level in 0..texture.mip_level_count() {
        let side = texture.width() >> level;
        gpu.queue.write_texture(
            TexelCopyTextureInfo {
                mip_level: level,
                origin: Origin3d {
                    x: 0,
                    y: 0,
                    z: layer,
                },
                ..texture.as_image_copy()
            },
            bytemuck::cast_slice(&texels),
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * side),
                rows_per_image: None,
            },
            Extent3d {
                width: side,
                height: side,
                depth_or_array_layers: 1,
            },
        );
        if side > 1 {
            texels = halved(&texels, side as usize, map.roots).into();
        }
    }
}

/// Upload every layer. A style without maps still gets one white texel.
pub fn texture(gpu: &Gpu, maps: &Maps) -> Result<TextureView> {
    match maps {
        Maps::Scans => {
            let mut scans = gpu
                .scans
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            gpu.loading()?;
            if let Some(view) = &*scans {
                return Ok(view.clone());
            }
            let texture = array(gpu, scans::SIDE, scans::LAYERS)?;
            scans::each(|layer, map| {
                gpu.loading()?;
                upload(gpu, &texture, layer as u32, &map);
                gpu.loading()
            })?;
            let view = layered(&texture);
            *scans = Some(view.clone());
            Ok(view)
        }
        Maps::Layers(maps) => layers(gpu, maps),
    }
}

fn layers(gpu: &Gpu, maps: &[Map]) -> Result<TextureView> {
    let blank = [Map {
        image: Arc::new(RgbaImage::from_pixel(1, 1, image::Rgba([255; 4]))),
        roots: false,
    }];
    let maps = if maps.is_empty() { &blank } else { maps };
    let side = maps[0].image.width();
    ensure!(
        side.is_power_of_two() && maps.iter().all(|m| m.image.dimensions() == (side, side)),
        "style maps must be square, equally large, and a power of two wide"
    );
    let texture = array(gpu, side, maps.len())?;
    std::thread::scope(|threads| {
        for (layer, map) in maps.iter().enumerate() {
            let texture = &texture;
            threads.spawn(move || upload(gpu, texture, layer as u32, map));
        }
    });
    Ok(layered(&texture))
}

fn array(gpu: &Gpu, side: u32, layers: usize) -> Result<Texture> {
    let limits = gpu.device.limits();
    ensure!(
        side <= limits.max_texture_dimension_2d
            && layers <= limits.max_texture_array_layers as usize,
        "style maps are limited to {} pixels a side and {} layers here",
        limits.max_texture_dimension_2d,
        limits.max_texture_array_layers
    );
    Ok(gpu.device.create_texture(&TextureDescriptor {
        label: Some("Style maps"),
        size: Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: layers as u32,
        },
        mip_level_count: side.ilog2() + 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::Rgba8Unorm,
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        view_formats: &[],
    }))
}

fn layered(texture: &Texture) -> TextureView {
    texture.create_view(&TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..Default::default()
    })
}

pub fn sampler(device: &Device) -> Sampler {
    device.create_sampler(&SamplerDescriptor {
        label: Some("Periodic patterns"),
        address_mode_u: AddressMode::Repeat,
        address_mode_v: AddressMode::Repeat,
        address_mode_w: AddressMode::Repeat,
        mag_filter: FilterMode::Linear,
        min_filter: FilterMode::Linear,
        mipmap_filter: MipmapFilterMode::Linear,
        anisotropy_clamp: 16,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn natural_ground_is_uploaded_once_per_device() {
        let gpu = Gpu::new(&Instance::default(), None).unwrap();
        let first = texture(&gpu, &crate::Style::natural().maps).unwrap();
        let other = texture(&gpu.beside(), &crate::Style::natural().maps).unwrap();
        assert_eq!(first, other);
    }

    /// A half black and half white ground is as bright from afar as from near.
    #[test]
    fn far_ground_has_the_mean_light_of_near_ground() {
        let mut texels: Vec<[u8; 4]> = (0..64)
            .map(|i| [255 * ((i + i / 8) % 2) as u8; 4])
            .collect();
        let plain = texels.clone();
        for side in [8, 4, 2] {
            texels = halved(&texels, side, true);
        }
        // Half of the light, whose root is 0.707, and half of the height.
        assert_eq!(texels, [[180, 180, 180, 128]]);
        assert_eq!(halved(&plain, 8, false), [[128; 4]; 16]);
    }
}
