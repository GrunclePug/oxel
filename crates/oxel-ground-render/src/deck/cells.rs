//! Periodic cloud detail from cellular distances, warped by the curl of a noise field.
//! The simulated water still sets the cloud body. See Schneider and Vos (2015).
use crate::{
    gpu::{FLOAT, Gpu, texture_entry},
    noise,
};
use glam::{IVec3, Vec3};
use std::sync::OnceLock;
use wgpu::*;

const SIDE: u32 = 64;
const LEVELS: u32 = 5;

struct Cells {
    points: Vec<Vec3>,
    count: i32,
}

impl Cells {
    fn new(count: i32, seed: u32) -> Self {
        let points = (0..count.pow(3) as u32)
            .map(|i| {
                Vec3::from_array(std::array::from_fn(|axis| {
                    let mut word = (3 * i + axis as u32) ^ seed;
                    word = (word ^ (word >> 16)).wrapping_mul(0x7feb352d);
                    word = (word ^ (word >> 15)).wrapping_mul(0x846ca68b);
                    word ^= word >> 16;
                    // Room to move while keeping a feature in every cell.
                    0.12 + 0.76 * (word >> 8) as f32 / 16777216.
                }))
            })
            .collect();
        Self { points, count }
    }

    fn distances(&self, place: Vec3) -> [f32; 2] {
        let at = place * self.count as f32;
        let base = at.floor().as_ivec3();
        let part = at - base.as_vec3();
        let mut first = f32::INFINITY;
        let mut second = f32::INFINITY;
        for z in -1..=1 {
            for y in -1..=1 {
                for x in -1..=1 {
                    let offset = IVec3::new(x, y, z);
                    let [i, j, k] = (base + offset).to_array().map(|v| v.rem_euclid(self.count));
                    let point = self.points[(i + self.count * (j + self.count * k)) as usize];
                    let d = (offset.as_vec3() + point - part).length_squared();
                    second = second.min(first.max(d));
                    first = first.min(d);
                }
            }
        }
        [first.sqrt(), second.sqrt()]
    }
}

fn towers() -> [Cells; 2] {
    [Cells::new(8, 0x09ae_1ab9), Cells::new(16, 0x4fd7_c92b)]
}

fn curled(index: u32) -> (Vec3, f32) {
    let at = Vec3::new(
        (index % SIDE) as f32,
        (index / SIDE % SIDE) as f32,
        (index / (SIDE * SIDE)) as f32,
    );
    let place = (at + 0.5) / SIDE as f32;
    let gradient = noise::sample(4. * place, 4);
    // The curl of a vector potential folds the walls between the cells.
    let curl = gradient.truncate().cross(Vec3::new(0.61, -0.78, 0.15));
    (place + 0.04 * curl, gradient.w)
}

fn shapes() -> Vec<Vec<[u8; 4]>> {
    let wide = Cells::new(4, 0xb386_e635);
    let [middle, small] = towers();
    let texel = |index: u32| {
        let (bent, body) = curled(index);
        let [a, _] = wide.distances(bent);
        let [b, c] = middle.distances(bent);
        let [d, _] = small.distances(bent);
        // At the same distance from a rising core, some of its sides
        // meet dry air and others feed into the next core. Fold each
        // scale with a continuous field that crosses the cell walls.
        // Bake both into the same table for the eye and its reflections.
        let folds = noise::sample(8. * bent, 8).w;
        let tears = noise::sample(16. * bent + Vec3::splat(0.5), 16).w;
        [
            0.65 - 0.28 * a + 0.35 * body,
            0.5 + 0.32 * (0.5 - b) + 0.70 * folds + 0.19 * tears,
            0.67 - 0.9 * (c - b),
            0.5 + 0.28 * (0.5 - d) + 0.72 * tears,
        ]
        .map(|v| (255. * v.clamp(0., 1.)).round() as u8)
    };
    let mut mips = Vec::with_capacity(LEVELS as usize);
    let mut last = (0..SIDE.pow(3)).map(texel).collect::<Vec<_>>();
    let mut sums = [0i32; 4];
    for texel in &last {
        for (sum, value) in sums.iter_mut().zip(texel) {
            *sum += i32::from(*value);
        }
    }
    let count = SIDE.pow(3) as i32;
    let shift = sums.map(|sum| 128 - (sum + count / 2) / count);
    // Erosion should change the edges, without adding or removing cloud as the
    // height changes or detail filters out.
    for texel in &mut last {
        for (value, offset) in texel.iter_mut().zip(shift) {
            *value = (i32::from(*value) + offset).clamp(0, 255) as u8;
        }
    }
    let mut side = SIDE;
    for _ in 1..LEVELS {
        let next = side / 2;
        let reduced = (0..next.pow(3))
            .map(|i| {
                let origin = 2 * (i % next + side * (i / next % next + side * (i / next.pow(2))));
                let mut sum = [0u16; 4];
                for z in 0..2 {
                    for y in 0..2 {
                        for x in 0..2 {
                            let at = (origin + x + side * (y + side * z)) as usize;
                            for (total, value) in sum.iter_mut().zip(last[at]) {
                                *total += u16::from(value);
                            }
                        }
                    }
                }
                sum.map(|v| ((v + 4) / 8) as u8)
            })
            .collect();
        mips.push(last);
        last = reduced;
        side = next;
    }
    mips.push(last);
    mips
}

pub(crate) fn layout(device: &Device) -> BindGroupLayout {
    device.create_bind_group_layout(&BindGroupLayoutDescriptor {
        label: Some("Cloud cells"),
        entries: &[0, 1].map(|slot| texture_entry(slot, FLOAT, TextureViewDimension::D3)),
    })
}

/// Only the two volume passes need the rain field. Keep it beside the
/// detail noise, leaving a scene texture slot for the reflected light.
pub(crate) struct Detail {
    noise: TextureView,
    pub group: BindGroup,
}

impl Detail {
    pub fn bind(&mut self, device: &Device, layout: &BindGroupLayout, rain: Option<&TextureView>) {
        self.group = volumes(device, layout, &self.noise, rain.unwrap_or(&self.noise));
    }
}

fn volumes(
    device: &Device,
    layout: &BindGroupLayout,
    noise: &TextureView,
    rain: &TextureView,
) -> BindGroup {
    crate::gpu::group(
        device,
        layout,
        &[noise, rain].map(BindingResource::TextureView),
    )
}

pub(crate) fn group(gpu: &Gpu, layout: &BindGroupLayout) -> Detail {
    static SHAPES: OnceLock<Vec<Vec<[u8; 4]>>> = OnceLock::new();
    let size = |side| Extent3d {
        width: side,
        height: side,
        depth_or_array_layers: side,
    };
    let texture = gpu.device.create_texture(&TextureDescriptor {
        label: Some("Cloud cells"),
        size: size(SIDE),
        mip_level_count: LEVELS,
        sample_count: 1,
        dimension: TextureDimension::D3,
        format: TextureFormat::Rgba8Unorm,
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (level, texels) in SHAPES.get_or_init(shapes).iter().enumerate() {
        let side = SIDE >> level;
        gpu.queue.write_texture(
            TexelCopyTextureInfo {
                mip_level: level as u32,
                ..texture.as_image_copy()
            },
            bytemuck::cast_slice(texels),
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * side),
                rows_per_image: Some(side),
            },
            size(side),
        );
    }
    let noise = texture.create_view(&Default::default());
    Detail {
        group: volumes(&gpu.device, layout, &noise, &noise),
        noise,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_wrap_without_turning_walls_into_seams() {
        let cells = Cells::new(16, 0x09ae_1ab9);
        let p = Vec3::new(-0.031, 0.19, 0.983);
        let on = cells.distances(p);
        assert!(on[0] > 0. && on[1] > on[0]);
        for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
            let there = cells.distances(p + axis);
            for (a, b) in on.into_iter().zip(there) {
                assert!((a - b).abs() < 1e-5);
            }
        }
    }

    // On a shell around the nearest cell, the old detail varied by
    // less than two levels out of 255. Each updraught ended in a ball.
    #[test]
    fn small_clouds_have_folds_at_the_same_radius() {
        let levels = shapes();
        for (cells, channel) in towers().into_iter().zip([1, 3]) {
            let mut sum = 0.;
            let mut squares = 0.;
            let mut n = 0.;
            for (i, texel) in levels[0].iter().enumerate().step_by(7) {
                let (bent, _) = curled(i as u32);
                let radius = cells.distances(bent)[0];
                if (radius - 0.5).abs() < 0.01 {
                    let value = f64::from(texel[channel]);
                    sum += value;
                    squares += value * value;
                    n += 1.;
                }
            }
            assert!(n > 500.);
            let deviation = (squares / n - (sum / n).powi(2)).sqrt();
            assert!(
                deviation > 15.,
                "{} cells, deviation {deviation}",
                cells.count
            );
        }
    }

    #[test]
    fn fading_the_detail_does_not_change_the_mean() {
        for (level, texels) in shapes().into_iter().enumerate() {
            assert_eq!(texels.len(), (SIDE >> level).pow(3) as usize);
            for channel in 0..4 {
                let mean =
                    texels.iter().map(|t| f32::from(t[channel])).sum::<f32>() / texels.len() as f32;
                assert!((mean - 128.).abs() < 2., "{level} {channel} {mean}");
            }
        }
    }
}
