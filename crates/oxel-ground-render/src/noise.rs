//! One periodic octave of gradient noise with its analytic derivative.
//! Styles add octaves of it to resolve detail between mesh samples. Baking the
//! derivative keeps normals consistent with the heights they belong to.
use super::gpu::Gpu;
use glam::{Vec3, Vec4};
use half::f16;
use wgpu::*;

/// Texels per lattice cell and cells per period along each axis.
const CELL: usize = 4;
pub const PERIOD: usize = 32;
const SIDE: usize = CELL * PERIOD;

fn hash(x: usize, y: usize, z: usize, period: usize) -> Vec3 {
    // PCG3D on wrapped lattice coordinates.
    let mut v = [x, y, z].map(|a| {
        ((a % period) as u32)
            .wrapping_mul(1664525)
            .wrapping_add(1013904223)
    });
    for _ in 0..2 {
        v[0] = v[0].wrapping_add(v[1].wrapping_mul(v[2]));
        v[1] = v[1].wrapping_add(v[2].wrapping_mul(v[0]));
        v[2] = v[2].wrapping_add(v[0].wrapping_mul(v[1]));
        v = v.map(|a| a ^ (a >> 16));
    }
    let unit = v.map(|a| (a & 0xffff) as f32 / 65535.);
    // Uniform on the sphere, so no direction is favoured.
    let y = 2. * unit[0] - 1.;
    let (s, c) = (std::f32::consts::TAU * unit[1]).sin_cos();
    let r = (1. - y * y).sqrt();
    Vec3::new(r * c, y, r * s)
}

/// Gradient in lattice units, then the value.
pub(super) fn sample(p: Vec3, period: usize) -> Vec4 {
    let base = p.floor();
    let f = p - base;
    let [i, j, k] = base
        .to_array()
        .map(|v| (v as i32).rem_euclid(period as i32) as usize);
    let u = f * f * f * (f * (f * 6. - 15.) + 10.);
    let du = 30. * f * f * (f * (f - 2.) + 1.);
    let mut value = 0.;
    let mut gradient = Vec3::ZERO;
    for corner in 0..8_usize {
        let o = [corner & 1, (corner >> 1) & 1, corner >> 2];
        let g = hash(i + o[0], j + o[1], k + o[2], period);
        let d = f - Vec3::from_array(o.map(|v| v as f32));
        let side = |a: usize| {
            if o[a] == 1 {
                (u[a], du[a])
            } else {
                (1. - u[a], -du[a])
            }
        };
        let [(wx, dx), (wy, dy), (wz, dz)] = [side(0), side(1), side(2)];
        let n = g.dot(d);
        value += wx * wy * wz * n;
        gradient += g * (wx * wy * wz) + Vec3::new(dx * wy * wz, wx * dy * wz, wx * wy * dz) * n;
    }
    gradient.extend(value)
}

pub fn table(gpu: &Gpu) -> TextureView {
    let mut texels: Vec<Vec4> = (0..SIDE * SIDE * SIDE)
        .map(|i| {
            let at = [i % SIDE, i / SIDE % SIDE, i / (SIDE * SIDE)];
            sample(
                Vec3::from_array(at.map(|v| (v as f32 + 0.5) / CELL as f32)),
                PERIOD,
            )
        })
        .collect();
    // Unit variance lets a style reason about thresholds in deviations.
    let variance = texels.iter().map(|t| t.w * t.w).sum::<f32>() / texels.len() as f32;
    let scale = variance.sqrt().recip();
    texels.iter_mut().for_each(|t| *t *= scale);
    let levels = 3;
    let texture = gpu.device.create_texture(&TextureDescriptor {
        label: Some("Gradient noise"),
        size: Extent3d {
            width: SIDE as u32,
            height: SIDE as u32,
            depth_or_array_layers: SIDE as u32,
        },
        mip_level_count: levels,
        sample_count: 1,
        dimension: TextureDimension::D3,
        format: TextureFormat::Rgba16Float,
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let mut side = SIDE;
    for level in 0..levels {
        let bits: Vec<[u16; 4]> = texels
            .iter()
            .map(|t| t.to_array().map(|v| f16::from_f32(v).to_bits()))
            .collect();
        gpu.queue.write_texture(
            TexelCopyTextureInfo {
                mip_level: level,
                ..texture.as_image_copy()
            },
            bytemuck::cast_slice(&bits),
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(8 * side as u32),
                rows_per_image: Some(side as u32),
            },
            Extent3d {
                width: side as u32,
                height: side as u32,
                depth_or_array_layers: side as u32,
            },
        );
        let half = side / 2;
        texels = (0..half * half * half)
            .map(|i| {
                let at = [i % half, i / half % half, i / (half * half)].map(|v| 2 * v);
                (0..8)
                    .map(|o| {
                        let [x, y, z] = [at[0] + (o & 1), at[1] + ((o >> 1) & 1), at[2] + (o >> 2)];
                        texels[x + side * (y + side * z)]
                    })
                    .sum::<Vec4>()
                    / 8.
            })
            .collect();
        side = half;
    }
    texture.create_view(&Default::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn derivative_matches_the_height_and_the_volume_wraps() {
        for p in [
            Vec3::new(3.31, 0.77, 11.92),
            Vec3::new(31.4, 31.9, 0.2),
            Vec3::new(8., 9.5, 30.01),
        ] {
            let e = 1e-2;
            let fd =
                Vec3::from_array([Vec3::X, Vec3::Y, Vec3::Z].map(|a| {
                    (sample(p + a * e, PERIOD).w - sample(p - a * e, PERIOD).w) / (2. * e)
                }));
            assert!((fd - sample(p, PERIOD).truncate()).length() < 2e-2);
            let far = sample(p + Vec3::splat(PERIOD as f32), PERIOD);
            assert!((far - sample(p, PERIOD)).length() < 1e-3);
        }
        let p = Vec3::new(-1.39, 7.33, -9.53);
        assert!((sample(p, 4) - sample(p + Vec3::splat(12.), 4)).length() < 1e-4);
    }
}
