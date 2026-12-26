//! The prints in the ground around the camera, in wrapping textures: their
//! shapes as they were pressed, and for each cell how they show through what
//! has come over them since. A tile stays in its slot while the window moves,
//! so only what changed or came into range is uploaded, and burying a track
//! moves a kilobyte for each of its tiles. Beyond that window a wider and
//! coarser one goes on with how dark and how rough a track is.
use super::gpu::Gpu;
use glam::Vec4;
use half::f16;
use oxel_ground::{CELL, IMPRINT_TEXELS, Imprints, Location, Texel};
use std::collections::VecDeque;
use wgpu::*;

const TILE_CELLS: i128 = 16;
const EDGE: usize = TILE_CELLS as usize * IMPRINT_TEXELS;
/// Tiles along each side of the window, 36 m in all.
const SPAN: i128 = 16;
const TILE_M: f64 = TILE_CELLS as f64 * CELL;
/// Texels along a tile and tiles along the window of distant tracks, 144 m.
const FAR_EDGE: usize = 32;
const FAR_SPAN: i128 = 64;
/// Height deviation that a distant track shows at most, metres.
const FAR_ROUGH: f32 = 0.008;
/// A long track can come into range at once. Spread it over a few frames.
const UPLOADS_PER_FRAME: usize = 24;
const FAR_UPLOADS_PER_FRAME: usize = 16;

/// Prints deeper than this show what stands in them, metres. A lug is 10 to 15 mm.
const DEEP: f32 = 0.03;
/// Styles follow prints down as far as this from the eye, metres.
const FOLLOWED: f64 = 11.;

type Key = [i128; 2];

#[derive(Clone, Copy, Default)]
struct Slot {
    key: Key,
    /// Revision of the uploaded marks, or `None` for a blank slot.
    stamp: Option<u64>,
    /// How far the prints in it go below the drawn ground, in metres.
    deep: f32,
}

pub struct Prints {
    /// World the slots were read from.
    owner: u64,
    texture: Texture,
    veils: Texture,
    slots: Vec<Slot>,
    texels: Vec<Texel>,
    far: Texture,
    far_slots: Vec<Slot>,
    /// Middle and revision of the prints that were last compared with it.
    far_shows: Option<(Key, u64)>,
    /// Tiles to look at again, first come first served.
    far_due: VecDeque<Key>,
}

impl Prints {
    pub fn new(device: &Device) -> Self {
        let square = |label, side: usize, layers, mip_level_count, format| {
            device.create_texture(&TextureDescriptor {
                label: Some(label),
                size: Extent3d {
                    width: side as u32,
                    height: side as u32,
                    depth_or_array_layers: layers,
                },
                mip_level_count,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };
        let side = SPAN as usize;
        Self {
            owner: 0,
            texture: square(
                "Tyre and body prints",
                side * EDGE,
                1,
                EDGE.ilog2() + 1,
                TextureFormat::Rg16Float,
            ),
            veils: square(
                "What lies on the prints",
                side * TILE_CELLS as usize,
                2,
                1,
                TextureFormat::Rgba8Unorm,
            ),
            far: square(
                "Distant tracks",
                FAR_SPAN as usize * FAR_EDGE,
                1,
                FAR_EDGE.ilog2() + 1,
                TextureFormat::Rg8Snorm,
            ),
            far_slots: vec![Slot::default(); (FAR_SPAN * FAR_SPAN) as usize],
            far_shows: None,
            far_due: VecDeque::new(),
            slots: vec![Slot::default(); (SPAN * SPAN) as usize],
            texels: vec![Texel::default(); EDGE * EDGE],
        }
    }

    /// Forget what was uploaded.
    pub fn invalidate(&mut self) {
        for slot in &mut self.slots {
            slot.stamp = Some(u64::MAX);
        }
        for slot in self.far_slots.iter_mut().filter(|s| s.stamp.is_some()) {
            slot.stamp = Some(u64::MAX);
        }
        self.far_shows = None;
    }

    pub fn views(&self) -> [TextureView; 3] {
        [&self.texture, &self.veils, &self.far].map(|t| t.create_view(&Default::default()))
    }

    /// Bring the windows around `focus` up to date. Returns how far they reach
    /// from there, and how snow blurs what lies below it.
    pub fn update(&mut self, gpu: &Gpu, source: Option<&Imprints>, focus: Location) -> Vec4 {
        let Some(source) = source else {
            return Vec4::ZERO;
        };
        if std::mem::replace(&mut self.owner, source.owner()) != source.owner() {
            self.invalidate();
        }
        let middle = [0, 1].map(|a| (focus.cell[a] + TILE_CELLS / 2).div_euclid(TILE_CELLS));
        let mut stale: Vec<(i128, Key, Option<u64>)> = Vec::new();
        // Whose veils to read again. A track shows in those beside it too.
        let mut veiled = [false; (SPAN * SPAN) as usize];
        let inside = |k: Key| within(k, middle, SPAN);
        for dz in -SPAN / 2..SPAN / 2 {
            for dx in -SPAN / 2..SPAN / 2 {
                let key = [middle[0] + dx, middle[1] + dz];
                let stamp = source.stamp(key);
                let slot = &mut self.slots[index(key, SPAN)];
                veiled[index(key, SPAN)] |= slot.key != key;
                if slot.stamp.is_none() && stamp.is_none() {
                    slot.key = key;
                } else if slot.key != key || slot.stamp != stamp {
                    stale.push((dx * dx + dz * dz, key, stamp));
                }
            }
        }
        stale.sort_unstable();
        for (n, &(_, key, stamp)) in stale.iter().enumerate() {
            let slot = &mut self.slots[index(key, SPAN)];
            // Marks of another place must never show, even for one frame.
            let late = n >= UPLOADS_PER_FRAME;
            if late && slot.key == key {
                continue;
            }
            // Of a tile that is here already only some cells may be new.
            let known = slot.stamp.filter(|&s| slot.key == key && s != u64::MAX);
            let whole = Some([0, 0, TILE_CELLS as usize, TILE_CELLS as usize]);
            let cells = match (known, stamp) {
                (Some(known), Some(_)) => source.reshaped(key, known),
                _ => whole,
            };
            *slot = Slot {
                key,
                stamp: if late { Some(u64::MAX) } else { stamp },
                ..*slot
            };
            for dz in -1..=1 {
                for dx in -1..=1 {
                    let beside = [key[0] + dx, key[1] + dz];
                    veiled[index(beside, SPAN)] |= inside(beside);
                }
            }
            let Some(cells) = cells else { continue };
            if late || !source.read(key, &mut self.texels) {
                self.texels.fill(Texel::default());
            }
            upload(gpu, &self.texture, key, &self.texels, cells);
        }
        const CELLS: usize = (TILE_CELLS * TILE_CELLS) as usize;
        let (mut veil, mut span) = ([[0; 4]; CELLS], [[0; 2]; CELLS]);
        for slot in self.slots.iter_mut().filter(|s| veiled[index(s.key, SPAN)]) {
            source.veil(slot.key, &mut veil);
            let origin = slot.key.map(|k| (k.rem_euclid(SPAN) * TILE_CELLS) as u32);
            let side = TILE_CELLS as u32;
            write(
                gpu,
                &self.veils,
                [0, 0],
                origin,
                [side; 2],
                bytemuck::cast_slice(&veil),
            );
            source.span(slot.key, &mut span);
            slot.deep = span.iter().fold(0, |deep, s| s[0].max(deep)) as f32 * Imprints::SPAN;
            let span = span.map(|[low, high]| [low, high, 0, 0]);
            write(
                gpu,
                &self.veils,
                [0, 1],
                origin,
                [side; 2],
                bytemuck::cast_slice(&span),
            );
        }
        self.look_far(gpu, source, middle);
        // The middle is up to half a tile away from the focus.
        let reach = |span: i128| ((span - 1) as f64 * TILE_M / 2.) as f32;
        Vec4::new(reach(SPAN), reach(FAR_SPAN), Imprints::BLUR_BY_SNOW, 0.)
    }

    /// The tiles near the eye with prints so deep that one sees what stands in them.
    pub fn deep_tiles(&self, eye: Location) -> Vec<Key> {
        let near = |s: &&Slot| {
            let [x, z] = s.key.map(|k| k * TILE_CELLS + TILE_CELLS / 2);
            let [x, _, z] = Location::at_cell(x, z).relative_to(eye).map(f64::abs);
            (x - 0.5 * TILE_M).max(0.).hypot((z - 0.5 * TILE_M).max(0.)) < FOLLOWED
        };
        self.slots
            .iter()
            .filter(|s| s.deep > DEEP)
            .filter(near)
            .map(|s| s.key)
            .collect()
    }

    /// Bring the distant tracks up to date, a few tiles in each frame.
    fn look_far(&mut self, gpu: &Gpu, source: &Imprints, middle: Key) {
        let now = (middle, source.revision());
        let before = self.far_shows.replace(now);
        if before != Some(now) {
            let known = before.filter(|s| s.0 == middle).map(|s| s.1);
            if known.is_none() {
                for slot in &mut self.far_slots {
                    if slot
                        .stamp
                        .is_some_and(|s| s == u64::MAX || !within(slot.key, middle, FAR_SPAN))
                    {
                        far_upload(gpu, &self.far, slot.key, [[0; 2]; FAR_EDGE * FAR_EDGE]);
                        slot.stamp = None;
                    }
                }
                self.far_due.clear();
            }
            for key in source
                .changed_since(known.unwrap_or(0))
                .filter(|&k| within(k, middle, FAR_SPAN))
            {
                if known.is_none() || !self.far_due.contains(&key) {
                    self.far_due.push_back(key);
                }
            }
        }
        for _ in 0..FAR_UPLOADS_PER_FRAME {
            let Some(key) = self.far_due.pop_front() else {
                return;
            };
            let stamp = source.stamp(key);
            let slot = &mut self.far_slots[index(key, FAR_SPAN)];
            if slot.stamp == stamp && (slot.key == key || stamp.is_none()) {
                continue;
            }
            *slot = Slot {
                key,
                stamp,
                deep: 0.,
            };
            source.read(key, &mut self.texels);
            let mut veil = [[0; 4]; (TILE_CELLS * TILE_CELLS) as usize];
            source.veil(key, &mut veil);
            far_upload(gpu, &self.far, key, distant(&self.texels, &veil));
        }
    }
}

fn index(key: Key, span: i128) -> usize {
    let [x, z] = key.map(|k| k.rem_euclid(span) as usize);
    z * span as usize + x
}

fn within(key: Key, middle: Key, span: i128) -> bool {
    (0..2).all(|a| (-span / 2..span / 2).contains(&(key[a] - middle[a])))
}

/// A tile seen from afar: how dark its marks are, and how rough the prints
/// make it, 127 for [`FAR_ROUGH`]. Above zero on the ground, below on snow.
fn distant(texels: &[Texel], veil: &[[u8; 4]]) -> [[i8; 2]; FAR_EDGE * FAR_EDGE] {
    const WIDE: usize = EDGE / FAR_EDGE;
    const N: f32 = (WIDE * WIDE) as f32;
    let part = FAR_EDGE / TILE_CELLS as usize;
    std::array::from_fn(|i| {
        let (x, z) = (i % FAR_EDGE, i / FAR_EDGE);
        let [relief, blur, mark, snow] =
            veil[z / part * TILE_CELLS as usize + x / part].map(f32::from);
        let (mut marks, mut sum, mut squares) = (0., 0., 0.);
        for row in z * WIDE..(z + 1) * WIDE {
            for t in &texels[row * EDGE + x * WIDE..][..WIDE] {
                let (h, m) = (t.height(), t.mark());
                (marks, sum, squares) = (marks + m, sum + h, squares + h * h);
            }
        }
        let mean = sum / N;
        let rough = 127. * ((squares / N - mean * mean).max(0.).sqrt() / FAR_ROUGH).min(1.);
        // What is left of lugs some 7 cm apart under more of their material.
        let left = relief / 255. * (-0.5 * (blur * 0.022).powi(2)).exp();
        let side = if snow > 127. { -1. } else { 1. };
        [127. * marks / N * mark / 255., rough * left].map(|v| (side * v).round() as i8)
    })
}

fn far_upload(gpu: &Gpu, to: &Texture, key: Key, mut texels: [[i8; 2]; FAR_EDGE * FAR_EDGE]) {
    let mut side = FAR_EDGE;
    for level in 0..to.mip_level_count() {
        let origin = key.map(|k| k.rem_euclid(FAR_SPAN) as u32 * side as u32);
        write(
            gpu,
            to,
            [level, 0],
            origin,
            [side as u32; 2],
            bytemuck::cast_slice(&texels[..side * side]),
        );
        side = halve(&mut texels, side);
    }
}

/// The next mip of a square block, in place.
fn halve(texels: &mut [[i8; 2]], side: usize) -> usize {
    let half = side / 2;
    for i in 0..half * half {
        let four = four(i, side).map(|k| texels[k]);
        texels[i] = [0, 1].map(|c| {
            let sum: i32 = four.iter().map(|t| i32::from(t[c])).sum();
            (sum as f32 / 4.).round() as i8
        });
    }
    half
}
/// The texels of a mip below one of the next.
fn four(i: usize, side: usize) -> [usize; 4] {
    let at = 2 * (i / (side / 2) * side + i % (side / 2));
    [at, at + 1, at + side, at + side + 1]
}

/// Write a block of a texture from tightly packed texels.
fn write(
    gpu: &Gpu,
    to: &Texture,
    [level, z]: [u32; 2],
    [x, y]: [u32; 2],
    [width, height]: [u32; 2],
    texels: &[u8],
) {
    gpu.queue.write_texture(
        TexelCopyTextureInfo {
            mip_level: level,
            origin: Origin3d { x, y, z },
            ..to.as_image_copy()
        },
        texels,
        TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(texels.len() as u32 / height),
            rows_per_image: None,
        },
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
}

/// Upload a part of a tile, given in cells, and what it changes in all mips.
fn upload(gpu: &Gpu, texture: &Texture, key: Key, texels: &[Texel], [x0, z0, x1, z1]: [usize; 4]) {
    let mut side = EDGE;
    let mut shape: Vec<[f32; 2]> = texels.iter().map(|t| [t.height(), t.mark()]).collect();
    let mut block = Vec::new();
    for level in 0..texture.mip_level_count() {
        // From a certain mip on, a texel holds more than one cell.
        let texel = |cell: usize| cell * side / TILE_CELLS as usize;
        let end = |cell: usize| (cell * side).div_ceil(TILE_CELLS as usize);
        let ([a, b], [c, d]) = ([texel(x0), texel(z0)], [end(x1), end(z1)]);
        block.clear();
        for row in b..d {
            block.extend(
                shape[row * side..][a..c]
                    .iter()
                    .map(|t| t.map(|v| f16::from_f32(v).to_bits())),
            );
        }
        let origin =
            [(0, a), (1, b)].map(|(k, at)| (key[k].rem_euclid(SPAN) as usize * side + at) as u32);
        let size = [(c - a) as u32, (d - b) as u32];
        write(
            gpu,
            texture,
            [level, 0],
            origin,
            size,
            bytemuck::cast_slice(&block),
        );
        for i in 0..side * side / 4 {
            let four = four(i, side).map(|k| shape[k]);
            shape[i] = [0, 1].map(|c| 0.25 * (four[0][c] + four[1][c] + four[2][c] + four[3][c]));
        }
        side /= 2;
    }
}
