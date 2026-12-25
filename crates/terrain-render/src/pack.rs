//! Periodic texture layers owned by the active style, with linear mips.
use super::gpu::Gpu;
use anyhow::{Result, ensure};
use glam::Vec4;
use image::RgbaImage;
use std::sync::Arc;
use wgpu::*;

// Half-rate Lanczos-2 at pixel centres. Wrap every tap across the periodic
// cell, bound overshoot with each source pair, then transpose for pass two.
fn reduce(rows: &[Vec4], width: usize, height: usize) -> Vec<Vec4> {
    let mut out = vec![Vec4::ZERO; width * height / 2];
    for (y, row) in rows.chunks_exact(width).enumerate() {
        for x in (0..width).step_by(2) {
            let tap = |n: usize| row[n & (width - 1)];
            let (a, b) = (tap(x), tap(x + 1));
            let sum = (a + b) * 0.43430327 + (tap(x.wrapping_sub(1)) + tap(x + 2)) * 0.116500095
                - (tap(x.wrapping_sub(2)) + tap(x + 3)) * 0.041940033
                - (tap(x.wrapping_sub(3)) + tap(x + 4)) * 0.008863332;
            let mut sample = sum.clamp(a.min(b), a.max(b));
            // Negative lobes followed by clamping bias sparse coverage.
            sample.w = (a.w + b.w) * 0.5;
            out[(x / 2) * height + y] = sample;
        }
    }
    out
}

fn upload(gpu: &Gpu, texture: &Texture, layer: u32, image: &RgbaImage) {
    let mut pixels = image
        .pixels()
        .map(|p| Vec4::from_array(p.0.map(f32::from)))
        .collect::<Vec<_>>();
    for level in 0..texture.mip_level_count() {
        let side = texture.width() >> level;
        let bytes: Vec<[u8; 4]> = pixels
            .iter()
            .map(|v| v.round().to_array().map(|x| x as u8))
            .collect();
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
            bytemuck::cast_slice(&bytes),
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
            let s = side as usize;
            pixels = reduce(&reduce(&pixels, s, s), s, s / 2);
        }
    }
}

/// Upload every layer. A style without maps still gets one white texel.
pub fn texture(gpu: &Gpu, maps: &[Arc<RgbaImage>]) -> Result<TextureView> {
    let blank = [Arc::new(RgbaImage::from_pixel(1, 1, image::Rgba([255; 4])))];
    let maps = if maps.is_empty() { &blank } else { maps };
    let side = maps[0].width();
    ensure!(
        side.is_power_of_two() && maps.iter().all(|m| m.dimensions() == (side, side)),
        "style maps must be square, equally large, and a power of two wide"
    );
    let limits = gpu.device.limits();
    ensure!(
        side <= limits.max_texture_dimension_2d
            && maps.len() <= limits.max_texture_array_layers as usize,
        "style maps are limited to {} pixels a side and {} layers here",
        limits.max_texture_dimension_2d,
        limits.max_texture_array_layers
    );
    let texture = gpu.device.create_texture(&TextureDescriptor {
        label: Some("Style maps"),
        size: Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: maps.len() as u32,
        },
        mip_level_count: side.ilog2() + 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::Rgba8Unorm,
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (layer, map) in maps.iter().enumerate() {
        upload(gpu, &texture, layer as u32, map);
    }
    Ok(texture.create_view(&TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..Default::default()
    }))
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
        anisotropy_clamp: 8,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn final_mip_wraps_both_axes_on_a_two_by_two_tile() {
        let pixels = [Vec4::ZERO, Vec4::ONE, Vec4::splat(2.), Vec4::splat(3.)];
        let last = reduce(&reduce(&pixels, 2, 2), 2, 1);
        assert_eq!(last.len(), 1);
        assert!(last[0].abs_diff_eq(Vec4::splat(1.5), 1e-6));
    }
    #[test]
    fn sparse_alpha_area_is_conserved_at_every_scale() {
        let mut row = vec![Vec4::ZERO; 8];
        row[1].w = 1.;
        for width in [8, 4, 2] {
            row = reduce(&row, width, 1);
            let mean = row.iter().map(|v| v.w).sum::<f32>() / row.len() as f32;
            assert_eq!(mean, 0.125);
        }
    }
    #[test]
    fn packing_mips_preserve_colour_at_zero_relief_and_wrap() {
        let v = Vec4::new(127., 154., 205., 0.);
        let flat = reduce(&[v; 16], 4, 4);
        assert!(flat.iter().all(|f| *f == v));
        let mut row = [Vec4::ZERO; 8];
        row[1] = Vec4::ONE * 100.;
        let before = reduce(&row, 8, 1)[0];
        row[7] = Vec4::ONE * 100.;
        let after = reduce(&row, 8, 1)[0];
        assert!(after.x > before.x && after.x <= 100.);
        row.rotate_left(2);
        assert_eq!(reduce(&row, 8, 1)[3], after);
    }
}
