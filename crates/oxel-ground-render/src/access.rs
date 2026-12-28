//! Ambient light blocked by the project's moving bodies: signed SH2
//! coefficients over a body volume and a wheel volume, baked offline.
use super::gpu::Gpu;
use anyhow::{Result, ensure};
use wgpu::*;

/// Three stacked volumes, 64 x 52 x (104 body + 52 wheel) RGBA8 texels each,
/// as one PNG. `None` leaves every body transparent to ambient light.
pub fn table(gpu: &Gpu, png: Option<&[u8]>) -> Result<TextureView> {
    const LAYERS: u32 = (104 + 52) * 3;
    let data = match png {
        Some(png) => image::load_from_memory(png)?.into_rgba8(),
        None => image::RgbaImage::new(64, 52 * LAYERS),
    };
    ensure!(
        data.dimensions() == (64, 52 * LAYERS),
        "unexpected occluder volume dimensions"
    );
    let size = Extent3d {
        width: 64,
        height: 52,
        depth_or_array_layers: LAYERS,
    };
    let tex = gpu.device.create_texture(&TextureDescriptor {
        label: Some("Occluder diffuse visibility"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D3,
        format: TextureFormat::Rgba8Unorm,
        usage: TextureUsages::COPY_DST | TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    gpu.queue.write_texture(
        tex.as_image_copy(),
        &data,
        TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(64 * 4),
            rows_per_image: Some(52),
        },
        size,
    );
    Ok(tex.create_view(&Default::default()))
}
