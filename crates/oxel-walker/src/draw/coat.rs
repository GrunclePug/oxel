//! Textures of a person with their smaller levels.
use super::asset::Coat;
use anyhow::{Result, ensure};
use image::RgbaImage;
use oxel_ground_render::Gpu;
use wgpu::*;

fn linear(v: u8) -> f32 {
    let f = f32::from(v) / 255.;
    if f <= 0.04045 {
        f / 12.92
    } else {
        ((f + 0.055) / 1.055).powf(2.4)
    }
}
fn encode(f: f32) -> u8 {
    let c = if f <= 0.0031308 {
        f * 12.92
    } else {
        1.055 * f.powf(1. / 2.4) - 0.055
    };
    (c * 255.).round().clamp(0., 255.) as u8
}

type Texel = [f32; 4];

fn halve(from: &[Texel], side: usize) -> Vec<Texel> {
    let half = side / 2;
    (0..half * half)
        .map(|i| {
            let (x, y) = (2 * (i % half), 2 * (i / half));
            let four = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(u, v)| from[(y + v) * side + x + u]);
            std::array::from_fn(|k| 0.25 * four.iter().map(|t| t[k]).sum::<f32>())
        })
        .collect()
}

/// Colour in linear light with metal or coverage, which weighs the colour
/// where it cuts holes.
fn base(coat: &Coat, holes: bool) -> Vec<Vec<u8>> {
    let table: [f32; 256] = std::array::from_fn(|i| linear(i as u8));
    let mut side = coat.base.width() as usize;
    let mut level: Vec<Texel> = coat
        .base
        .pixels()
        .zip(coat.finish.pixels())
        .map(|(b, f)| {
            let a = f32::from(if holes { b[3] } else { f[2] }) / 255.;
            let w = if holes { a.max(1e-3) } else { 1. };
            [
                table[b[0] as usize] * w,
                table[b[1] as usize] * w,
                table[b[2] as usize] * w,
                a,
            ]
        })
        .collect();
    let mut out = vec![];
    loop {
        out.push(
            level
                .iter()
                .flat_map(|t| {
                    let w = if holes { t[3].max(1e-3) } else { 1. };
                    [
                        encode(t[0] / w),
                        encode(t[1] / w),
                        encode(t[2] / w),
                        (t[3] * 255.).round() as u8,
                    ]
                })
                .collect(),
        );
        if side == 1 {
            return out;
        }
        level = halve(&level, side);
        side /= 2;
    }
}

/// The slope of the normal, occlusion and roughness. Bumps that a smaller
/// level no longer shows make it rougher instead, so that nothing glitters.
fn surface(coat: &Coat) -> Vec<Vec<u8>> {
    let unit = |v: u8| f32::from(v) / 255.;
    let mut side = coat.normal.width() as usize;
    let mut normal: Vec<Texel> = coat
        .normal
        .pixels()
        .map(|n| {
            let [x, y] = [n[0], n[1]].map(|v| (f32::from(v) - 128.) / 127.);
            let z = (1. - x * x - y * y).max(0.).sqrt();
            let l = (x * x + y * y + z * z).sqrt();
            [x / l, y / l, z / l, 0.]
        })
        .collect();
    // Occlusion and the fourth power of the roughness, which adds up.
    let mut finish: Vec<Texel> = coat
        .finish
        .pixels()
        .map(|f| [unit(f[0]), unit(f[1]).powi(4), 0., 0.])
        .collect();
    let mut out = vec![];
    loop {
        let level = normal.iter().zip(&finish).flat_map(|(n, f)| {
            let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2])
                .sqrt()
                .clamp(1e-3, 1.);
            // Width of the lobe of the averaged normals (Toksvig).
            let spread = (1. - l) / l;
            let rough = (f[1] + 2. * spread).clamp(0., 1.).powf(0.25);
            let code = |v: f32| (v * 255.).round().clamp(0., 255.) as u8;
            [
                code(n[0] / l * 0.5 + 0.5),
                code(n[1] / l * 0.5 + 0.5),
                code(f[0]),
                code(rough),
            ]
        });
        out.push(level.collect());
        if side == 1 {
            return out;
        }
        normal = halve(&normal, side);
        finish = halve(&finish, side);
        side /= 2;
    }
}

/// Both texture arrays, one layer per coat. The second coat has holes.
pub fn upload(gpu: &Gpu, coats: &[Coat]) -> Result<[TextureView; 2]> {
    ensure!(!coats.is_empty(), "nothing to wear");
    let side = coats[0].base.width();
    let same = |i: &RgbaImage| i.width() == side && i.height() == side && side.is_power_of_two();
    ensure!(
        coats
            .iter()
            .all(|c| same(&c.base) && same(&c.finish) && same(&c.normal)),
        "textures of one person need the same size, a power of two"
    );
    let formats = [TextureFormat::Rgba8UnormSrgb, TextureFormat::Rgba8Unorm];
    let textures = formats.map(|format| {
        gpu.device.create_texture(&TextureDescriptor {
            label: Some("Coats of a person"),
            size: Extent3d {
                width: side,
                height: side,
                depth_or_array_layers: coats.len() as u32,
            },
            mip_level_count: side.ilog2() + 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        })
    });
    let write = |texture: &Texture, layer: usize, levels: Vec<Vec<u8>>| {
        for (i, bytes) in levels.iter().enumerate() {
            let size = side >> i;
            gpu.queue.write_texture(
                TexelCopyTextureInfo {
                    mip_level: i as u32,
                    origin: Origin3d {
                        x: 0,
                        y: 0,
                        z: layer as u32,
                    },
                    ..texture.as_image_copy()
                },
                bytes,
                TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * size),
                    rows_per_image: None,
                },
                Extent3d {
                    width: size,
                    height: size,
                    depth_or_array_layers: 1,
                },
            );
        }
    };
    std::thread::scope(|s| {
        for (layer, coat) in coats.iter().enumerate() {
            let [colour, bumps] = &textures;
            s.spawn(move || write(colour, layer, base(coat, layer == 1)));
            s.spawn(move || write(bumps, layer, surface(coat)));
        }
    });
    Ok(textures.map(|t| {
        t.create_view(&TextureViewDescriptor {
            dimension: Some(TextureViewDimension::D2Array),
            ..Default::default()
        })
    }))
}
