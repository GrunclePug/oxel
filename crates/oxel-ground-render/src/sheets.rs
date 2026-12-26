//! Maps of what lies on the water of the world: how much of it foams, how far
//! that foam has come and how milky bubbles make it. They lie still, each twice as
//! wide and as coarse as the one before, and keep their middle at the eye. A map is a
//! torus, so when the eye moves only the tiles that enter it are written. The first maps
//! have a second one each, of the share under foam that was churned just now.
use super::gpu::Gpu;
use glam::Vec4;
use half::{f16, slice::HalfFloatSliceExt};
use oxel_ground::{CELL, Location, foam};
use std::collections::HashMap;
use wgpu::*;

/// Texels along a map, and maps.
const WIDE: usize = 1024;
const LEVELS: usize = 4;
const FRESH: usize = 2;
type Texel = [f32; 4];
type SlotKey = (usize, [usize; 2]);
type HeldTile = ([i128; 2], u64, u64);

pub struct Sheets {
    maps: Texture,
    /// By map and place in it: the tile there, its stamp and the last frame with it.
    held: HashMap<SlotKey, HeldTile>,
    frames: u64,
    cells: [Vec<Texel>; LEVELS],
    fresh: [Vec<Texel>; FRESH],
    texels: Vec<f16>,
}

impl Sheets {
    pub fn new(device: &Device) -> Self {
        Self {
            maps: device.create_texture(&TextureDescriptor {
                label: Some("Foam on the water"),
                size: Extent3d {
                    width: WIDE as u32,
                    height: WIDE as u32,
                    depth_or_array_layers: (LEVELS + FRESH) as u32,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba16Float,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                view_formats: &[],
            }),
            held: HashMap::new(),
            frames: 0,
            cells: Default::default(),
            fresh: Default::default(),
            texels: vec![],
        }
    }
    pub fn view(&self) -> TextureView {
        self.maps.create_view(&TextureViewDescriptor {
            dimension: Some(TextureViewDimension::D2Array),
            ..Default::default()
        })
    }
    /// Uploads what changed around the eye. Returns where `anchor` lies in the first
    /// map in cells, cells per metre, and how many maps there are or 0 without any
    /// foam. Then the eye in the frame of `anchor`, and how far the first map reaches
    /// from there, m.
    pub fn update(
        &mut self,
        gpu: &Gpu,
        tiles: &[foam::Shown],
        anchor: Location,
        eye: Location,
    ) -> [Vec4; 2] {
        if tiles.is_empty() && self.held.is_empty() {
            return [Vec4::ZERO; 2];
        }
        self.frames += 1;
        let side = foam::SIDE as i128;
        let middle = eye.cell.map(|c| c.div_euclid(side));
        for shown in tiles {
            let tile = shown.corner.cell.map(|c| c.div_euclid(side));
            let mut drawn = false;
            for level in 0..LEVELS {
                // Tiles along this map.
                let count = (WIDE << level) as i128 / side;
                if (0..2).any(|k| !(-count / 2..count / 2).contains(&(tile[k] - middle[k]))) {
                    continue;
                }
                let place = tile.map(|t| t.rem_euclid(count) as usize);
                let now = (tile, shown.stamp, self.frames);
                let old = self.held.insert((level, place), now);
                if old.is_some_and(|(t, stamp, _)| (t, stamp) == (now.0, now.1)) {
                    continue;
                }
                if !std::mem::replace(&mut drawn, true) {
                    self.look(shown);
                }
                self.load(gpu, level, place, false);
            }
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
            self.load(gpu, key.0, key.1, true);
        }
        let period = (WIDE << (LEVELS - 1)) as i128;
        let [x, z] = [0, 1].map(|k| {
            (anchor.cell[k].rem_euclid(period) as f64 + anchor.local[2 * k] / CELL) as f32
        });
        let [cx, _, cz] = eye.relative_to(anchor).map(|v| v as f32);
        // The eye is anywhere in the middle tile.
        let reach = (WIDE / 2 - foam::SIDE - 2) as f32 * CELL as f32;
        [
            Vec4::new(x, z, 1. / CELL as f32, LEVELS as f32),
            Vec4::new(cx, cz, reach, 0.),
        ]
    }
    /// What a tile looks like, for every map.
    fn look(&mut self, shown: &foam::Shown) {
        let [layers, x, z] = [foam::FOAM, foam::CAME, foam::CAME + 1].map(|lane| shown.lane(lane));
        let air: [&[f32]; 4] = std::array::from_fn(|k| shown.lane(foam::AIR + k));
        self.cells[0].clear();
        self.cells[0].extend((0..foam::AREA).map(|i| {
            let per = 1. / layers[i].max(1e-6);
            [
                foam::cover(layers[i]),
                x[i] * per,
                z[i] * per,
                foam::milk(air.map(|a| a[i])),
            ]
        }));
        for level in 1..LEVELS {
            let n = foam::SIDE >> level;
            let (finer, wider) = self.cells.split_at_mut(level);
            let from = &finer[level - 1];
            wider[0].clear();
            wider[0].extend((0..n * n).map(|i| {
                let first = i / n * 4 * n + i % n * 2;
                let four = [0, 1, 2 * n, 2 * n + 1].map(|k| from[first + k]);
                let foam: f32 = four.iter().map(|t| t[0]).sum();
                let came =
                    |k: usize| four.iter().map(|t| t[0] * t[k]).sum::<f32>() / foam.max(1e-6);
                [
                    0.25 * foam,
                    came(1),
                    came(2),
                    0.25 * four.iter().map(|t| t[3]).sum::<f32>(),
                ]
            }));
        }
        let fresh = shown.lane(foam::FRESH);
        for (level, cells) in self.fresh.iter_mut().enumerate() {
            let (n, wide) = (foam::SIDE >> level, 1 << level);
            cells.clear();
            cells.extend((0..n * n).map(|i| {
                let first = i / n * wide * foam::SIDE + i % n * wide;
                let sum: f32 = (0..wide * wide)
                    .map(|k| foam::cover(fresh[first + k / wide * foam::SIDE + k % wide]))
                    .sum();
                [sum / (wide * wide) as f32, 0., 0., 0.]
            }));
        }
    }
    fn load(&mut self, gpu: &Gpu, level: usize, place: [usize; 2], empty: bool) {
        let n = foam::SIDE >> level;
        let second = self.fresh.get(level).map(|cells| (LEVELS + level, cells));
        for (layer, cells) in [(level, &self.cells[level])].into_iter().chain(second) {
            self.texels.clear();
            self.texels.resize(4 * n * n, f16::ZERO);
            if !empty {
                self.texels.convert_from_f32_slice(cells.as_flattened());
            }
            gpu.queue.write_texture(
                TexelCopyTextureInfo {
                    texture: &self.maps,
                    mip_level: 0,
                    origin: Origin3d {
                        x: (place[0] * n) as u32,
                        y: (place[1] * n) as u32,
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
}
