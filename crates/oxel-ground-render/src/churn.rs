//! Fine water around something that stirs it, such as a boat with its
//! propellers. It lies on the water that the world simulates, reaches the
//! style as waves and foam, and goes wherever its owner goes in whole cells.
use super::gpu::Gpu;
use glam::Vec4;
use half::{f16, slice::HalfFloatSliceExt};
use oxel_ground::Location;
use wgpu::*;

/// Blocks in one frame, and most cells along each side of one.
pub const CHURNS: usize = 2;
pub const CHURN_SIDE: usize = 512;

/// A square block of fine water.
#[derive(Clone, Copy)]
pub struct Churn<'a> {
    /// Middle of the lowest cell. The block moves in whole cells and never
    /// turns, so that nothing in it slides while it travels.
    pub at: Location,
    /// Width of a cell in metres, from 0.01 to 0.1.
    pub cell: f64,
    /// Cells along each side, at most [`CHURN_SIDE`]. Along x first.
    pub side: usize,
    /// Metres over which it fades into the water outside.
    pub rim: f64,
    /// Height over the water that the world simulates in metres, share of the
    /// surface under foam, and that times how far the foam here has come since
    /// it was born, along x and z in metres.
    pub top: &'a [[f32; 4]],
    /// Velocity of the surface along x and z in m/s, age of the foam in
    /// seconds, and how milky it is: the cross section of all bubbles below
    /// per area of the surface.
    pub flow: &'a [[f32; 4]],
    /// Changes whenever the cells do.
    pub stamp: u64,
    /// This one goes on where the one before it in the list ends. Otherwise
    /// they add up.
    pub beyond: bool,
}

impl Churn<'_> {
    /// Metres it lifts the water at a place.
    pub(super) fn height_at(&self, at: Location) -> f32 {
        let [x, _, z] = at.relative_to(self.at).map(|d| (d / self.cell).round());
        let inside = |v: f64| (0. ..self.side as f64).contains(&v);
        if inside(x) && inside(z) {
            self.top[z as usize * self.side + x as usize][0]
        } else {
            0.
        }
    }
}

pub struct Churns {
    tops: Texture,
    loaded: [u64; CHURNS],
    texels: Vec<f16>,
}

impl Churns {
    pub fn new(device: &Device) -> Self {
        Self {
            tops: device.create_texture(&TextureDescriptor {
                label: Some("Tops of churned water"),
                size: Extent3d {
                    width: CHURN_SIDE as u32,
                    height: CHURN_SIDE as u32,
                    // Their tops, and then their flows.
                    depth_or_array_layers: 2 * CHURNS as u32,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba16Float,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                view_formats: &[],
            }),
            loaded: [u64::MAX; CHURNS],
            texels: Vec::new(),
        }
    }
    pub fn view(&self) -> TextureView {
        self.tops.create_view(&TextureViewDescriptor {
            dimension: Some(TextureViewDimension::D2Array),
            ..Default::default()
        })
    }
    /// Uploads what changed. Returns for each block the middle of its lowest
    /// cell in the frame of `anchor`, cells per metre or 0 without a block, and
    /// its rim in metres, below zero where it goes on beyond the one before.
    /// Then the cells along its side.
    pub fn update(
        &mut self,
        gpu: &Gpu,
        churns: &[Churn<'_>],
        anchor: Location,
    ) -> [[Vec4; 2]; CHURNS] {
        let mut out = [[Vec4::ZERO; 2]; CHURNS];
        for (layer, churn) in churns.iter().take(CHURNS).enumerate() {
            let side = churn.side;
            assert!((2..=CHURN_SIDE).contains(&side), "a block of {side} cells");
            assert_eq!(
                [churn.top.len(), churn.flow.len()],
                [side * side; 2],
                "a block of {side} cells"
            );
            let [x, _, z] = churn.at.relative_to(anchor).map(|v| v as f32);
            let rim = churn.rim.max(churn.cell) as f32;
            out[layer] = [
                Vec4::new(
                    x,
                    z,
                    1. / churn.cell as f32,
                    if churn.beyond { -rim } else { rim },
                ),
                Vec4::new(side as f32, 0., 0., 0.),
            ];
            if std::mem::replace(&mut self.loaded[layer], churn.stamp) != churn.stamp {
                self.load(gpu, layer, churn);
            }
        }
        out
    }
    fn load(&mut self, gpu: &Gpu, layer: usize, churn: &Churn<'_>) {
        let side = churn.side as u32;
        for (cells, layer) in [(churn.top, layer), (churn.flow, CHURNS + layer)] {
            let flat = cells.as_flattened();
            self.texels.resize(flat.len(), f16::ZERO);
            self.texels.convert_from_f32_slice(flat);
            gpu.queue.write_texture(
                TexelCopyTextureInfo {
                    texture: &self.tops,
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
                    bytes_per_row: Some(8 * side),
                    rows_per_image: Some(side),
                },
                Extent3d {
                    width: side,
                    height: side,
                    depth_or_array_layers: 1,
                },
            );
        }
    }
}
