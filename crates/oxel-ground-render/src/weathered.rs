//! The ground at one moment of its weather. Land takes rain, snow and sun in turns,
//! a square of it at a time. `weathered.wgsl` brings each vertex from the moment of
//! its last turn to the one that the picture shows, with what the stations of the
//! sky said lately.
use super::gpu::{FLOAT, Gpu, texture_entry};
use glam::{Vec4, vec4};
use half::f16;
use oxel_ground::sky::lately::{Lately, Tracks};
use oxel_ground::sky::stations::{RISES, Readings, STOREY};
use wgpu::*;

/// Moments that the table has room for. Land takes a turn at least every 16 s and
/// the stations speak at most every 16/15 s, see `oxel-ground`.
const MOMENTS: usize = 24;
/// Rows of stations above each other.
const ROWS: usize = 16;
/// Stations along each axis of a row, and texels for each.
const N: usize = RISES.len();
const TEXELS: usize = Tracks::LANES / 4;
/// Vectors of the frame that it fills.
pub(crate) const BLOCK: usize = 3 + MOMENTS / 2;

pub(crate) fn entry(binding: u32) -> BindGroupLayoutEntry {
    BindGroupLayoutEntry {
        visibility: ShaderStages::VERTEX | ShaderStages::COMPUTE,
        ..texture_entry(binding, FLOAT, TextureViewDimension::D3)
    }
}

pub(crate) struct Weathered {
    table: Texture,
    /// The moment in each place of the table.
    held: [Option<Readings>; MOMENTS],
    /// 1 while some ground is damp, 2 while turns would show.
    what: f32,
    block: [Vec4; BLOCK],
}
impl Weathered {
    pub fn new(device: &Device) -> Self {
        Self {
            table: device.create_texture(&TextureDescriptor {
                label: Some("Weather of the land"),
                size: Extent3d {
                    width: (TEXELS * N) as u32,
                    height: (MOMENTS * N) as u32,
                    depth_or_array_layers: ROWS as u32,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D3,
                format: TextureFormat::Rgba16Float,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                view_formats: &[],
            }),
            held: [const { None }; MOMENTS],
            what: 0.,
            block: [Vec4::ZERO; BLOCK],
        }
    }
    pub fn view(&self) -> TextureView {
        self.table.create_view(&Default::default())
    }
    pub fn block(&self) -> [Vec4; BLOCK] {
        self.block
    }
    /// How far the weather moves the ground on from what its vertices say, in steps that are too
    /// small to see. Under the sky one is a minute: the most snow that falls, 10 cm in an hour, is
    /// 2 mm in that. In rain by hand, and while single drops
    /// wet it, one is a small part of the way from dry to wet.
    pub fn ahead(&self) -> f64 {
        let sky = if self.block[0].w > 1. {
            f64::from(self.block[2].x) / 60.
        } else {
            0.
        };
        sky + 32. * f64::from(self.block[2].y + self.block[2].w)
    }
    pub fn follow(&mut self, gpu: &Gpu, lately: &Lately) {
        let mut block = [Vec4::ZERO; BLOCK];
        block[2].y = lately.damp as f32;
        // Things get wet as level ground beside them does, as `weathered.wgsl` has it.
        let damp = lately.said.first().map_or(0., |r| {
            f64::from(lately.tracks_at([0.; 2], r.lowest()).damp)
        });
        block[2].z = (1. - (-8. * damp.max(lately.damp)).exp()).max(lately.spots) as f32;
        block[2].w = lately.spots as f32;
        if lately.said.is_empty() {
            block[0].w = f32::from(u8::from(lately.damp > 0.));
            self.block = block;
            return;
        }
        let skip = lately.said.len().saturating_sub(MOMENTS);
        let said = &lately.said[skip..];
        for held in &mut self.held {
            held.take_if(|held| !said.iter().any(|r| r.is(held)));
        }
        let mut news = false;
        for r in said {
            if self.place(r).is_none() {
                let free = self
                    .held
                    .iter()
                    .position(Option::is_none)
                    .expect("as many places as moments");
                self.write(gpu, free, &r.tracks().collect::<Vec<_>>());
                self.held[free] = Some(r.clone());
                news = true;
            }
        }
        if news {
            let damp = || {
                said.iter()
                    .flat_map(Readings::tracks)
                    .any(|t| t.damp > 1e-3)
            };
            self.what = if lately.matters() {
                2.
            } else {
                f32::from(u8::from(damp()))
            };
        }
        let at = |r: &Readings| self.place(r).expect("just written") as f32;
        let [(a, _), (b, share)] = lately
            .between()
            .map(|(i, share)| (at(&lately.said[i.max(skip)]), share as f32));
        let rows = said[0].tracks().count() / (N * N);
        let every = rows.div_ceil(ROWS);
        let up = 1. / (STOREY * every as f64);
        block[0] = vec4(
            a,
            b,
            share,
            self.what.max(f32::from(u8::from(lately.damp > 0.))),
        );
        block[1] = vec4(
            said[0].lowest() as f32,
            up as f32,
            (rows.div_ceil(every) - 1) as f32,
            said.len() as f32,
        );
        block[2].x = lately.clock as f32;
        for (two, said) in block[3..].iter_mut().zip(said.chunks(2)) {
            let [a, b] = [&said[0], &said[said.len() - 1]];
            *two = vec4(a.clock() as f32, at(a), b.clock() as f32, at(b));
        }
        self.block = block;
    }
    fn place(&self, r: &Readings) -> Option<usize> {
        self.held
            .iter()
            .position(|held| held.as_ref().is_some_and(|held| held.is(r)))
    }
    /// Puts what the stations said at a moment into a place of the table.
    fn write(&self, gpu: &Gpu, place: usize, stations: &[Tracks]) {
        let rows = stations.len() / (N * N);
        let every = rows.div_ceil(ROWS);
        let high = rows.div_ceil(every);
        let mut texels = vec![[0u16; 4]; TEXELS * N * N * high];
        for (k, layer) in texels.chunks_mut(TEXELS * N * N).enumerate() {
            for (i, station) in stations[k * every * N * N..][..N * N].iter().enumerate() {
                for (j, lanes) in station.lanes().as_chunks::<4>().0.iter().enumerate() {
                    layer[i / N * (TEXELS * N) + j * N + i % N] =
                        lanes.map(|v| f16::from_f32(v).to_bits());
                }
            }
        }
        gpu.queue.write_texture(
            TexelCopyTextureInfo {
                origin: Origin3d {
                    x: 0,
                    y: (place * N) as u32,
                    z: 0,
                },
                ..self.table.as_image_copy()
            },
            bytemuck::cast_slice(&texels),
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some((8 * TEXELS * N) as u32),
                rows_per_image: Some(N as u32),
            },
            Extent3d {
                width: (TEXELS * N) as u32,
                height: N as u32,
                depth_or_array_layers: high as u32,
            },
        );
    }
}
