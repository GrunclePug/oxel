//! Directional moments of the incident diffuse field. The sky and ground
//! illuminate tilted faces as well as an upward-facing patch. The irradiance
//! and directional weights are linear in the two weather end points.
use super::{daylight::Survey, gpu::Gpu};
use glam::{DVec3, Vec3, Vec3Swizzles, Vec4};
use half::f16;
use std::f64::consts::{PI, TAU};
use wgpu::*;

pub(super) const SIZE: usize = 33;
pub(super) const AREA: usize = SIZE * SIZE;
/// Three moment textures for a clear and for an overcast sky.
const LAYERS: usize = 3 * 2;
pub(super) const LUMA: Vec3 = Vec3::new(0.2126, 0.7152, 0.0722);
const BED: DVec3 = DVec3::new(0.183, 0.166, 0.144);

/// RGB irradiance of a face, and the first and second moments of its light by
/// brightness: x of the first, then y, z, xx and yy, then xy, xz and yz.
pub(super) type Moments = [Vec4; 3];

// Source power per solid angle over a stratified equal-area sphere.
// The solar disk is included only in the flux reflected by the bed. Direct
// sun reaching a receiver is evaluated independently by the shadow pass.
struct Source {
    direction: Vec3,
    flux: Vec3,
}

fn directions(ground: DVec3, radiance: impl Fn(DVec3) -> DVec3, rings: usize) -> Vec<Source> {
    let opposite = ground * BED / PI;
    let sectors = 2 * rings;
    let subtended = TAU / (rings * sectors) as f64;
    let mut result = Vec::with_capacity(2 * rings * sectors);
    for j in 0..rings {
        let y = (j as f64 + 0.5) / rings as f64;
        let h = (1. - y * y).sqrt();
        for i in 0..sectors {
            let (s, c) = ((i as f64 + 0.5) * TAU / sectors as f64).sin_cos();
            let w = DVec3::new(h * s, y, h * c);
            result.push(Source {
                direction: w.as_vec3(),
                flux: (radiance(w) * subtended).as_vec3(),
            });
            result.push(Source {
                direction: Vec3::new(w.x as f32, -(y as f32), w.z as f32),
                flux: (opposite * subtended).as_vec3(),
            });
        }
    }
    result
}

fn integrate(rays: &[Source], normal: Vec3) -> Moments {
    let mut irradiance = Vec3::ZERO;
    let mut first = Vec3::ZERO;
    let mut diag = Vec3::ZERO;
    let mut cross = Vec3::ZERO;
    for ray in rays {
        let d = ray.direction;
        let cos = normal.dot(d);
        if cos <= 0. {
            continue;
        }
        let rgb = ray.flux * cos;
        let y = rgb.dot(LUMA);
        irradiance += rgb;
        first += d * y;
        diag += d * d * y;
        cross += d.xxy() * d.yzz() * y;
    }
    [
        irradiance.extend(first.x),
        Vec4::new(first.y, first.z, diag.x, diag.y),
        cross.extend(0.),
    ]
}

// Octahedral XZ encoding with Y up. Opposite sides of a fold share the
// same end samples, including the four copies of the bottom pole.
pub(super) fn oct(i: usize) -> Vec3 {
    let point = |k| 2. * k as f32 / (SIZE - 1) as f32 - 1.;
    let x = point(i % SIZE);
    let z = point(i / SIZE);
    let y = 1. - x.abs() - z.abs();
    if y < 0. {
        Vec3::new((1. - z.abs()) * x.signum(), y, (1. - x.abs()) * z.signum())
    } else {
        Vec3::new(x, y, z)
    }
    .normalize()
}

/// The four samples around a direction and its place between them.
pub(super) fn cell(n: Vec3) -> [f32; 4] {
    let n = n / (n.x.abs() + n.y.abs() + n.z.abs());
    let [x, z] = if n.y < 0. {
        [
            (1. - n.z.abs()) * 1f32.copysign(n.x),
            (1. - n.x.abs()) * 1f32.copysign(n.z),
        ]
    } else {
        [n.x, n.z]
    };
    let [x, z] = [x, z].map(|v| (0.5 * v + 0.5) * (SIZE - 1) as f32);
    let [i, j] = [x, z].map(|v| v.floor().clamp(0., (SIZE - 2) as f32));
    [i, j, x - i, z - j]
}

const RINGS: usize = 32;
/// The light on faces that look along each sample, from a sky of this radiance over
/// ground that gets so much.
pub(super) fn moments(ground: DVec3, radiance: impl Fn(DVec3) -> DVec3) -> Vec<Moments> {
    let rays = directions(ground, radiance, RINGS);
    (0..AREA).map(|i| integrate(&rays, oct(i))).collect()
}
/// The light of such a sky on level ground.
pub(super) fn level(radiance: impl Fn(DVec3) -> DVec3) -> DVec3 {
    let rays = directions(DVec3::ZERO, radiance, RINGS);
    rays.iter()
        .map(|ray| ray.flux.as_dvec3() * f64::from(ray.direction.y.max(0.)))
        .sum()
}

fn pixels(site: &Survey) -> Vec<[u16; 4]> {
    let mut out = vec![[0; 4]; AREA * LAYERS];
    for cloud in [false, true] {
        let rays = if cloud {
            directions(
                site.cloud,
                |w| site.cloud * (3. * (1. + 2. * w.y) / (7. * PI)),
                RINGS,
            )
        } else {
            let ground = site.sky + site.column.beam() * f64::from(site.sun.y);
            directions(
                ground,
                |w| {
                    site.column
                        .sky(w.y, w.dot(site.sun.as_dvec3()).clamp(-1., 1.))
                },
                RINGS,
            )
        };
        let start = usize::from(cloud) * 3;
        for i in 0..AREA {
            for (slot, pixel) in integrate(&rays, oct(i)).into_iter().enumerate() {
                out[(start + slot) * AREA + i] =
                    pixel.to_array().map(|x| f16::from_f32(x).to_bits());
            }
        }
    }
    out
}

pub(super) fn table(gpu: &Gpu, survey: &Survey) -> TextureView {
    let size = Extent3d {
        width: SIZE as u32,
        height: SIZE as u32,
        depth_or_array_layers: LAYERS as u32,
    };
    let tex = gpu.device.create_texture(&TextureDescriptor {
        label: Some("Incident irradiance and angular moments"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::Rgba16Float,
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        view_formats: &[],
    });
    gpu.queue.write_texture(
        tex.as_image_copy(),
        bytemuck::cast_slice(&pixels(survey)),
        TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(SIZE as u32 * 8),
            rows_per_image: Some(SIZE as u32),
        },
        size,
    );
    tex.create_view(&Default::default())
}
