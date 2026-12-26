//! Maps of the waves that run on over the water of the world: one of their fine
//! cells and one of their wide ones. They lie still and keep their middle at the eye.
//! A map is a torus, so when the eye moves only the squares that enter it are
//! written, and otherwise those that went on to their next beat.
use super::gpu::Gpu;
use glam::Vec4;
use half::f16;
use oxel_ground::{
    CELL, Location,
    swell::{CELLS, HOP, Picture},
};
use std::collections::HashMap;
use wgpu::*;

/// Squares along a map, and cells.
const SQUARES: usize = 28;
const WIDE: usize = SQUARES * HOP;
type SlotKey = (usize, [usize; 2]);
type HeldSquare = ([i128; 2], u64, u64);

pub struct Swells {
    maps: Texture,
    /// By map and place in it: the square there, its stamp and the last frame with it.
    held: HashMap<SlotKey, HeldSquare>,
    frames: u64,
    texels: Vec<[f16; 2]>,
}

impl Swells {
    pub fn new(device: &Device) -> Self {
        Self {
            maps: device.create_texture(&TextureDescriptor {
                label: Some("Waves of the world"),
                size: Extent3d {
                    width: WIDE as u32,
                    height: WIDE as u32,
                    depth_or_array_layers: 2,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rg16Float,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                view_formats: &[],
            }),
            held: HashMap::new(),
            frames: 0,
            texels: vec![],
        }
    }
    pub fn view(&self) -> TextureView {
        self.maps.create_view(&TextureViewDescriptor {
            dimension: Some(TextureViewDimension::D2Array),
            ..Default::default()
        })
    }
    /// Uploads what changed around the eye. Returns for each map where `anchor` lies
    /// in it in cells, cells per metre or 0 without any waves, and how far the shown
    /// moment is on its way from the last beat to the next. Then the eye in the frame
    /// of `anchor`, and how far the fine map reaches from there, m.
    pub fn update(
        &mut self,
        gpu: &Gpu,
        waves: Option<&Picture>,
        anchor: Location,
        eye: Location,
        lag_s: f64,
    ) -> [Vec4; 3] {
        let none = Picture::default();
        let waves = waves.unwrap_or(&none);
        if waves.squares.is_empty() && self.held.is_empty() {
            return [Vec4::ZERO; 3];
        }
        self.frames += 1;
        let count = SQUARES as i128;
        // The eye, and the anchor, in squares of each map.
        let whole = |at: Location, layer: usize| -> [(i128, f64); 2] {
            [0, 1].map(|k| {
                // Cells of the ground along a square: 120 or 480.
                let side = (CELLS[layer] / CELL * HOP as f64).round() as i128;
                (
                    at.cell[k].div_euclid(side),
                    (at.cell[k].rem_euclid(side) as f64 * CELL + at.local[2 * k]) / CELLS[layer],
                )
            })
        };
        for shown in &waves.squares {
            let layer = shown.layer;
            let corner = shown.corner.translated([0.5 * CELL, 0., 0.5 * CELL]);
            let square = whole(corner, layer).map(|(s, _)| s);
            let middle = whole(eye, layer).map(|(s, _)| s);
            if (0..2).any(|k| !(-count / 2..count / 2).contains(&(square[k] - middle[k]))) {
                continue;
            }
            let place = square.map(|t| t.rem_euclid(count) as usize);
            let old = self
                .held
                .insert((layer, place), (square, shown.stamp, self.frames));
            if old.is_some_and(|(s, stamp, _)| (s, stamp) == (square, shown.stamp)) {
                continue;
            }
            self.texels.clear();
            self.texels
                .extend((0..HOP * HOP).map(|i| shown.heights(i).map(f16::from_f32)));
            self.load(gpu, layer, place);
        }
        let frames = self.frames;
        let gone: Vec<_> = self
            .held
            .iter()
            .filter(|(_, h)| h.2 != frames)
            .map(|(k, _)| *k)
            .collect();
        for key in gone {
            self.held.remove(&key);
            self.texels.clear();
            self.texels.resize(HOP * HOP, [f16::ZERO; 2]);
            self.load(gpu, key.0, key.1);
        }
        let on = (waves.between[0] - lag_s) / waves.between[1].max(1e-6);
        let map = |layer: usize| {
            let [x, z] = whole(anchor, layer)
                .map(|(square, within)| (square.rem_euclid(count) * HOP as i128) as f64 + within);
            Vec4::new(
                x as f32,
                z as f32,
                1. / CELLS[layer] as f32,
                on.clamp(0., 1.) as f32,
            )
        };
        let [cx, _, cz] = eye.relative_to(anchor).map(|v| v as f32);
        // The eye is anywhere in the middle square.
        let reach = ((SQUARES / 2 - 1) * HOP - 2) as f32 * CELLS[0] as f32;
        [map(0), map(1), Vec4::new(cx, cz, reach, 0.)]
    }
    fn load(&self, gpu: &Gpu, layer: usize, place: [usize; 2]) {
        let n = HOP as u32;
        gpu.queue.write_texture(
            TexelCopyTextureInfo {
                texture: &self.maps,
                mip_level: 0,
                origin: Origin3d {
                    x: place[0] as u32 * n,
                    y: place[1] as u32 * n,
                    z: layer as u32,
                },
                aspect: TextureAspect::All,
            },
            bytemuck::cast_slice(self.texels.as_flattened()),
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * n),
                rows_per_image: Some(n),
            },
            Extent3d {
                width: n,
                height: n,
                depth_or_array_layers: 1,
            },
        );
    }
}
