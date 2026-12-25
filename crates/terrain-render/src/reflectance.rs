//! Directional hemispherical reflectance of the same isotropic GGX and
//! height-correlated Smith terms used in `shaders/natural/light.wgsl`.
use super::gpu::{Gpu, texture};
use glam::{Vec2, Vec3};
use wgpu::{TexelCopyBufferLayout, TextureFormat, TextureUsages, TextureView};

const SIDE: u32 = 96;
const SAMPLES: usize = 512;

// A fixed, low-discrepancy quadrature. Reuse each point for the entire table.
fn disk() -> [Vec2; SAMPLES] {
    std::array::from_fn(|i| {
        let radius = ((i as f32 + 0.5) / SAMPLES as f32).sqrt();
        let u = (i as u32).reverse_bits() as f32 / 4294967296.;
        Vec2::from_angle(u * std::f32::consts::TAU) * radius
    })
}

fn integrate(nv: f32, roughness: f32, samples: &[Vec2]) -> Vec2 {
    let nv = nv.max(1e-4);
    let alpha = roughness.max(0.06).powi(2);
    let v = Vec3::new((1. - nv * nv).sqrt(), 0., nv);
    // Stretch the view into a hemisphere in slope space. The tangent basis
    // is analytic because the view lies in the xz plane.
    let view = Vec3::new(alpha * v.x, 0., nv).normalize();
    let bitangent = Vec3::new(-view.z, 0., view.x);
    let warp = 0.5 * (1. + view.z);
    let g_v = ((1. - alpha * alpha) * nv * nv + alpha * alpha).sqrt();
    let mut sum = Vec2::ZERO;
    for point in samples {
        let x = point.x;
        let y = (1. - warp) * (1. - x * x).sqrt() + warp * point.y;
        let z = (1. - x * x - y * y).max(0.).sqrt();
        let h0 = x * Vec3::Y + y * bitangent + z * view;
        let h = Vec3::new(h0.x * alpha, h0.y * alpha, h0.z.max(0.)).normalize();
        let vh = v.dot(h).clamp(0., 1.);
        let nl = 2. * vh * h.z - nv;
        if nl <= 0. {
            continue;
        }
        let g_l = ((1. - alpha * alpha) * nl * nl + alpha * alpha).sqrt();
        // The VNDF reflection pdf cancels D. G2(V,L)/G1(V) is bounded
        // by one even at grazing incidence, unlike sampling the raw NDF.
        let weight = nl * (nv + g_v) / (nl * g_v + nv * g_l);
        let tail = (1. - vh).powi(5);
        sum += Vec2::new(1. - tail, tail) * weight;
    }
    sum / samples.len() as f32
}

pub fn table(gpu: &Gpu) -> TextureView {
    let samples = disk();
    let mut data = Vec::with_capacity((SIDE * SIDE * 4) as usize);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let uv = Vec2::new(x as f32, y as f32) / (SIDE - 1) as f32;
            // Give grazing angles more resolution where glossy Fresnel bends fastest.
            for f in integrate(uv.x * uv.x, 0.06 + 0.94 * uv.y, &samples).to_array() {
                // Store each scalar across two linear UNORM channels so
                // bilinear filtering commutes with 16-bit reconstruction.
                data.extend_from_slice(&((f * 65535.).round() as u16).to_be_bytes());
            }
        }
    }
    let lut = texture(
        &gpu.device,
        "Integrated rough reflectance",
        [SIDE; 2],
        TextureFormat::Rgba8Unorm,
        TextureUsages::COPY_DST | TextureUsages::TEXTURE_BINDING,
    );
    gpu.queue.write_texture(
        lut.as_image_copy(),
        &data,
        TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * SIDE),
            rows_per_image: None,
        },
        lut.size(),
    );
    lut.create_view(&Default::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn white_furnace_and_grazing_sand() {
        let samples = disk();
        for i in 0..=16 {
            for j in 0..=16 {
                let w = integrate(i as f32 / 16., j as f32 / 16., &samples);
                assert!(w.is_finite() && w.min_element() >= 0. && w.element_sum() <= 1.00001);
            }
        }
        let f = Vec2::new(0.04, 1.);
        let normal = integrate(1., 0.06, &samples).dot(f);
        let sand = integrate(0.015, 0.8, &samples).dot(f);
        let polished = integrate(0.015, 0.06, &samples).dot(f);
        assert!((normal - 0.04).abs() < 0.001);
        assert!(
            sand < 0.11 && polished > 0.65,
            "rough {sand}, polished {polished}"
        );
    }
}
