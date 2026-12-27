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

/// The same from a table, for millions of texels. It is off by a tenth of a step at most.
fn quick(table: &[u8], f: f32) -> u8 {
    table[(f.clamp(0., 1.) * (table.len() - 1) as f32 + 0.5) as usize]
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

/// Emit each mip in scan order. One row of partial sums per smaller level
/// replaces the full floating-point images of every coat loading in parallel.
fn mips<const N: usize>(
    side: usize,
    texels: impl Iterator<Item = [f32; N]>,
    pack: impl Fn([f32; N]) -> [u8; 4],
) -> Vec<Vec<u8>> {
    let widths = (0..=side.ilog2()).map(|level| side >> level);
    let mut bytes: Vec<_> = widths
        .clone()
        .map(|w| Vec::with_capacity(4 * w * w))
        .collect();
    let mut rows: Vec<_> = widths.map(|w| vec![[0.; N]; w / 2]).collect();
    for (i, mut value) in texels.enumerate() {
        let (mut x, mut y) = (i % side, i / side);
        for (out, row) in bytes.iter_mut().zip(&mut rows) {
            out.extend_from_slice(&pack(value));
            if row.is_empty() {
                break;
            }
            let sum = &mut row[x / 2];
            for k in 0..N {
                sum[k] += value[k];
            }
            // Only the lower right texel completes a 2 by 2 block.
            if x % 2 == 0 || y % 2 == 0 {
                break;
            }
            value = sum.map(|v| 0.25 * v);
            *sum = [0.; N];
            x /= 2;
            y /= 2;
        }
    }
    bytes
}

/// Colour in linear light with metal or coverage, which weighs the colour
/// where it cuts holes.
fn base(coat: &Coat, holes: bool) -> Vec<Vec<u8>> {
    const STEPS: usize = 1 << 14;
    let table: [f32; 256] = std::array::from_fn(|i| linear(i as u8));
    let back: Vec<u8> = (0..=STEPS)
        .map(|i| encode(i as f32 / STEPS as f32))
        .collect();
    let texels = coat.base.pixels().zip(coat.finish.pixels()).map(|(b, f)| {
        let a = f32::from(f[2]) / 255.;
        let w = if holes { a.max(1e-3) } else { 1. };
        [
            table[b[0] as usize] * w,
            table[b[1] as usize] * w,
            table[b[2] as usize] * w,
            a,
        ]
    });
    mips(coat.base.width() as usize, texels, |t| {
        let w = if holes { t[3].max(1e-3) } else { 1. };
        [
            quick(&back, t[0] / w),
            quick(&back, t[1] / w),
            quick(&back, t[2] / w),
            (t[3] * 255.).round() as u8,
        ]
    })
}

/// Average the normal, occlusion and fourth power of roughness together.
/// Bumps that a smaller level no longer shows make it rougher instead.
fn surface(coat: &Coat) -> Vec<Vec<u8>> {
    let unit = |v: u8| f32::from(v) / 255.;
    let texels = coat
        .normal
        .pixels()
        .zip(coat.finish.pixels())
        .map(|(n, f)| {
            let [x, y] = [n[0], n[1]].map(|v| (f32::from(v) - 128.) / 127.);
            let z = (1. - x * x - y * y).max(0.).sqrt();
            let l = (x * x + y * y + z * z).sqrt();
            [x / l, y / l, z / l, unit(f[0]), unit(f[1]).powi(4)]
        });
    mips(
        coat.normal.width() as usize,
        texels,
        |[x, y, z, occlusion, roughness]| {
            let l = (x * x + y * y + z * z).sqrt().clamp(1e-3, 1.);
            // Width of the lobe of the averaged normals (Toksvig).
            let spread = (1. - l) / l;
            let rough = (roughness + 2. * spread).clamp(0., 1.).sqrt().sqrt();
            let code = |v: f32| (v * 255.).round().clamp(0., 255.) as u8;
            [
                code(x / l * 0.5 + 0.5),
                code(y / l * 0.5 + 0.5),
                code(occlusion),
                code(rough),
            ]
        },
    )
}

/// The weaves that the shader adds near the eye, one layer each.
pub fn weaves(gpu: &Gpu, files: &[&[u8]]) -> Result<TextureView> {
    let tiles = files
        .iter()
        .map(|file| Ok(image::load_from_memory(file)?.into_rgba8()))
        .collect::<Result<Vec<_>>>()?;
    let side = tiles.first().map_or(0, |t| t.width());
    ensure!(
        side.is_power_of_two() && tiles.iter().all(|t| t.dimensions() == (side, side)),
        "weaves need the same size, a power of two"
    );
    let texture = array(
        gpu,
        side,
        tiles.len(),
        TextureFormat::Rgba8Unorm,
        "Weaves of cloth",
    );
    for (layer, tile) in tiles.iter().enumerate() {
        let mut level: Vec<Texel> = tile
            .pixels()
            .map(|p| p.0.map(|v| f32::from(v) / 255.))
            .collect();
        // Cloth gets no brighter where one comes near enough to see its weave.
        let mean = level.iter().map(|t| t[2]).sum::<f32>() / level.len() as f32;
        level.iter_mut().for_each(|t| t[2] += 0.5 - mean);
        let mut wide = side as usize;
        let mut levels = vec![];
        loop {
            let bytes = (level.iter().flatten()).map(|v| (v * 255.).round().clamp(0., 255.) as u8);
            levels.push(bytes.collect());
            if wide == 1 {
                break;
            }
            level = halve(&level, wide);
            wide /= 2;
        }
        write(gpu, &texture, layer, &levels);
    }
    Ok(layered(&texture))
}

fn array(gpu: &Gpu, side: u32, layers: usize, format: TextureFormat, label: &str) -> Texture {
    gpu.device.create_texture(&TextureDescriptor {
        label: Some(label),
        size: Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: layers as u32,
        },
        mip_level_count: side.ilog2() + 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format,
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn layered(texture: &Texture) -> TextureView {
    texture.create_view(&TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..Default::default()
    })
}

fn write(gpu: &Gpu, texture: &Texture, layer: usize, levels: &[Vec<u8>]) {
    for (i, bytes) in levels.iter().enumerate() {
        let size = texture.width() >> i;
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
    let textures = formats.map(|format| array(gpu, side, coats.len(), format, "Coats of a person"));
    std::thread::scope(|s| {
        for (layer, coat) in coats.iter().enumerate() {
            let [colour, bumps] = &textures;
            s.spawn(move || {
                write(gpu, colour, layer, &base(coat, layer == 1));
                write(gpu, bumps, layer, &surface(coat));
            });
        }
    });
    Ok(textures.each_ref().map(layered))
}

#[test]
fn streamed_mips_match_whole_images_at_every_level() {
    // Include signed values like those in a normal map. Compare the float
    // bits before quantisation, one channel at a time.
    for side in [1, 2, 4, 16, 64] {
        let mut level: Vec<Texel> = (0..side * side)
            .map(|i| std::array::from_fn(|k| ((i * 37 + k * 11) % 251) as f32 / 127. - 1.))
            .collect();
        let channels: [_; 4] =
            std::array::from_fn(|k| mips(side, level.iter().copied(), |v| v[k].to_le_bytes()));
        let mut width = side;
        for i in 0..=side.ilog2() as usize {
            for (k, chain) in channels.iter().enumerate() {
                let expected: Vec<_> = level.iter().flat_map(|t| t[k].to_le_bytes()).collect();
                assert_eq!(chain[i], expected);
            }
            level = halve(&level, width);
            width /= 2;
        }
    }
}
