//! Squares of waves that ride on the drawn water, such as the wake of a boat.
//! They lift the vertices of the water and tilt its normals.
use super::gpu::Gpu;
use glam::Vec4;
use half::f16;
use oxel_ground::Location;
use wgpu::*;

/// Cells along each side of a square.
pub const WAKE_SIDE: usize = 128;
/// Squares in one frame.
pub const WAKES: usize = 4;

/// A square of surface waves over still water.
#[derive(Clone, Copy)]
pub struct Wake<'a> {
    /// Middle of the lowest cell.
    pub at: Location,
    /// Width of a cell in metres.
    pub cell: f64,
    /// Velocity along x and z with which the whole pattern travels, m/s. The
    /// shown moment trails the simulated one, and the pattern with it.
    pub drift: [f64; 2],
    /// Height over still water in metres, [`WAKE_SIDE`] squared, along x first.
    pub cells: &'a [f32],
    /// Changes whenever the cells do.
    pub stamp: u64,
}

impl Wake<'_> {
    /// Metres it lifts the water at a place, where the shown moment trails the
    /// simulated one by `lag_s`.
    pub(super) fn height_at(&self, at: Location, lag_s: f64) -> f32 {
        let [x, _, z] = at.relative_to(self.at);
        let cell = |d: f64, drift: f64| ((d + drift * lag_s) / self.cell).round();
        let [i, k] = [cell(x, self.drift[0]), cell(z, self.drift[1])];
        let inside = |v: f64| (0. ..WAKE_SIDE as f64).contains(&v);
        if inside(i) && inside(k) {
            self.cells[k as usize * WAKE_SIDE + i as usize]
        } else {
            0.
        }
    }
}

pub struct Wakes {
    texture: Texture,
    loaded: [u64; WAKES],
    texels: Vec<[u16; 4]>,
}

impl Wakes {
    pub fn new(device: &Device) -> Self {
        Self {
            texture: device.create_texture(&TextureDescriptor {
                label: Some("Waves of boats"),
                size: Extent3d {
                    width: WAKE_SIDE as u32,
                    height: WAKE_SIDE as u32,
                    depth_or_array_layers: WAKES as u32,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba16Float,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                view_formats: &[],
            }),
            loaded: [u64::MAX; WAKES],
            texels: vec![[0; 4]; WAKE_SIDE * WAKE_SIDE],
        }
    }
    pub fn view(&self) -> TextureView {
        self.texture.create_view(&TextureViewDescriptor {
            dimension: Some(TextureViewDimension::D2Array),
            ..Default::default()
        })
    }
    /// Uploads what changed. Returns for each square the middle of its lowest
    /// cell in the frame of `anchor`, and cells per metre or 0 without a square.
    pub fn update(
        &mut self,
        gpu: &Gpu,
        wakes: &[Wake<'_>],
        anchor: Location,
        lag_s: f64,
    ) -> [Vec4; WAKES] {
        let mut out = [Vec4::ZERO; WAKES];
        for (layer, wake) in wakes.iter().take(WAKES).enumerate() {
            assert_eq!(
                wake.cells.len(),
                WAKE_SIDE * WAKE_SIDE,
                "a wake has {WAKE_SIDE} cells to a side"
            );
            let [x, _, z] = wake.at.relative_to(anchor);
            let [x, z] = [x - wake.drift[0] * lag_s, z - wake.drift[1] * lag_s];
            out[layer] = Vec4::new(x as f32, z as f32, 1. / wake.cell as f32, 0.);
            if std::mem::replace(&mut self.loaded[layer], wake.stamp) != wake.stamp {
                self.load(gpu, layer, wake);
            }
        }
        out
    }
    fn load(&mut self, gpu: &Gpu, layer: usize, wake: &Wake<'_>) {
        let n = WAKE_SIDE;
        // The shader draws a spline, which flattens the waves of a few cells. What goes
        // into it is as much higher: 1 / (1 - e) with e = (1 - cos t) / 3 for a wave that
        // turns by t from cell to cell, up to the square of e.
        const RAISE: [f32; 5] = [1. / 36., -5. / 18., 1.5, -5. / 18., 1. / 36.];
        const RISE: [f32; 5] = [1. / 12., -2. / 3., 0., 2. / 3., -1. / 12.];
        let along = |cells: &[f32], step: usize, weights: [f32; 5]| -> Vec<f32> {
            let of = |i: usize| {
                let at = i / step % n;
                let near = |k: usize| (at + k).saturating_sub(2).min(n - 1);
                (0..5)
                    .map(|k| weights[k] * cells[i + near(k) * step - at * step])
                    .sum()
            };
            (0..n * n).map(of).collect()
        };
        let raised = along(&along(wake.cells, 1, RAISE), n, RAISE);
        let [across, down] = [1, n].map(|step| along(&raised, step, RISE));
        let per = 1. / wake.cell as f32;
        for (i, texel) in self.texels.iter_mut().enumerate() {
            *texel =
                [raised[i], across[i] * per, down[i] * per, 0.].map(|v| f16::from_f32(v).to_bits());
        }
        gpu.queue.write_texture(
            TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: Origin3d {
                    x: 0,
                    y: 0,
                    z: layer as u32,
                },
                aspect: TextureAspect::All,
            },
            bytemuck::cast_slice(&self.texels),
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(8 * n as u32),
                rows_per_image: Some(n as u32),
            },
            Extent3d {
                width: n as u32,
                height: n as u32,
                depth_or_array_layers: 1,
            },
        );
    }
}
