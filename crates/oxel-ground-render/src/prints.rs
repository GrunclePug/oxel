//! The prints in the ground around the camera, in wrapping textures: their
//! shapes as they were pressed, and for each cell how they show through what
//! has come over them since. A tile stays in its slot while the window moves,
//! so only what changed or came into range is uploaded, and burying a track
//! moves a kilobyte for each of its tiles. The shapes lie in two windows, a fine
//! one around the focus and one with texels twice as wide, which holds them
//! beyond 30 m. Further out a third goes on with how dark and how rough a track is.
use super::gpu::Gpu;
use glam::Vec4;
use half::f16;
use oxel_ground::{CELL, IMPRINT_TEXELS, Imprints, Location, Texel};
use std::collections::VecDeque;
use wgpu::*;

const TILE_CELLS: i128 = 16;
const EDGE: usize = TILE_CELLS as usize * IMPRINT_TEXELS;
/// Tiles along each side of the fine window, 36 m in all, and of the wide one, 72 m.
/// Both have as many texels, so they are layers of one texture.
const SPAN: i128 = 16;
const WIDE_SPAN: i128 = 2 * SPAN;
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
    /// Its place in the world. After [`Prints::invalidate`] it is none that exists.
    key: Key,
    /// Revision of the uploaded marks, or `None` for a blank slot.
    stamp: Option<u64>,
    /// How far the prints in it go below the drawn ground, in metres.
    deep: f32,
    /// Whether anything but zeros was uploaded of its veils.
    veiled: bool,
}
impl Slot {
    /// Whether it has to be uploaded to show the marks of a tile with this revision.
    fn lacks(&mut self, key: Key, stamp: Option<u64>) -> bool {
        if self.stamp.is_none() && stamp.is_none() {
            self.key = key;
        }
        self.key != key || self.stamp != stamp
    }
}

const CELLS_SIDE: usize = TILE_CELLS as usize;
const WIDE_SLOTS: usize = (WIDE_SPAN * WIDE_SPAN) as usize;
/// Mip level at which one texel equals one terrain cell (`EDGE / CELLS_SIDE == 16`).
const CELL_MIP: u32 = IMPRINT_TEXELS.ilog2();

#[derive(Clone)]
struct RootSlot {
    key: Option<Key>,
    roots: [[f32; 2]; CELLS_SIDE * CELLS_SIDE],
}

impl Default for RootSlot {
    fn default() -> Self {
        Self {
            key: None,
            roots: [[0.; 2]; CELLS_SIDE * CELLS_SIDE],
        }
    }
}

struct MipCache {
    shape: Vec<[f32; 2]>,
    block: Vec<[u16; 2]>,
    roots: Vec<RootSlot>,
}

#[derive(Clone, Copy)]
struct TileUpdate {
    key: Key,
    news: [Option<[usize; 4]>; 2],
    blank: bool,
}

impl MipCache {
    fn new() -> Self {
        Self {
            shape: vec![[0.; 2]; EDGE * EDGE],
            block: Vec::with_capacity(EDGE * EDGE),
            roots: vec![RootSlot::default(); WIDE_SLOTS],
        }
    }

    fn invalidate(&mut self) {
        for slot in &mut self.roots {
            slot.key = None;
        }
    }

    fn build(
        &mut self,
        mips: u32,
        update: TileUpdate,
        texels: &[Texel],
        mut emit: impl FnMut([u32; 2], [u32; 2], [u32; 2], &[[u16; 2]]),
    ) {
        let slot = &mut self.roots[index(update.key, WIDE_SPAN)];
        if update.blank {
            slot.key = None;
            for halved in 0..=mips {
                let side = EDGE >> halved;
                emit_blocks(
                    mips,
                    update,
                    &self.shape,
                    &mut self.block,
                    side,
                    halved,
                    &mut emit,
                );
            }
            return;
        }

        let [a, b, c, d] = if slot.key == Some(update.key) {
            union_rect(update.news)
        } else {
            [0, 0, CELLS_SIDE, CELLS_SIDE]
        };
        slot.key = Some(update.key);

        for z in b * IMPRINT_TEXELS..d * IMPRINT_TEXELS {
            let range = z * EDGE + a * IMPRINT_TEXELS..z * EDGE + c * IMPRINT_TEXELS;
            for (dst, src) in self.shape[range.clone()].iter_mut().zip(&texels[range]) {
                *dst = [src.height(), src.mark()];
            }
        }

        let mut side = EDGE;
        for halved in 0..=mips {
            if halved == CELL_MIP {
                for z in b..d {
                    let range = z * CELLS_SIDE + a..z * CELLS_SIDE + c;
                    slot.roots[range.clone()].copy_from_slice(&self.shape[range]);
                }
                self.shape[..CELLS_SIDE * CELLS_SIDE].copy_from_slice(&slot.roots);
            }
            emit_blocks(
                mips,
                update,
                &self.shape,
                &mut self.block,
                side,
                halved,
                &mut emit,
            );
            if halved < CELL_MIP {
                let next = side / 2;
                let step = next / CELLS_SIDE;
                for z in b * step..d * step {
                    for i in z * next + a * step..z * next + c * step {
                        let four = four(i, side).map(|k| self.shape[k]);
                        self.shape[i] = [0, 1].map(|ch| {
                            0.25 * (four[0][ch] + four[1][ch] + four[2][ch] + four[3][ch])
                        });
                    }
                }
            } else {
                for i in 0..side * side / 4 {
                    let four = four(i, side).map(|k| self.shape[k]);
                    self.shape[i] = [0, 1]
                        .map(|ch| 0.25 * (four[0][ch] + four[1][ch] + four[2][ch] + four[3][ch]));
                }
            }
            side /= 2;
        }
    }
}

fn union_rect(news: [Option<[usize; 4]>; 2]) -> [usize; 4] {
    match news {
        [Some([a, b, c, d]), Some([e, f, g, h])] => [a.min(e), b.min(f), c.max(g), d.max(h)],
        [Some(r), None] | [None, Some(r)] => r,
        [None, None] => [0, 0, 0, 0],
    }
}

fn emit_blocks(
    mips: u32,
    update: TileUpdate,
    shape: &[[f32; 2]],
    block: &mut Vec<[u16; 2]>,
    side: usize,
    halved: u32,
    emit: &mut impl FnMut([u32; 2], [u32; 2], [u32; 2], &[[u16; 2]]),
) {
    let windows = [(SPAN, Some(halved)), (WIDE_SPAN, halved.checked_sub(1))];
    for (layer, ((span, level), new)) in (0..).zip(windows.into_iter().zip(update.news)) {
        let level = level.filter(|&l| l < mips);
        let (Some([x0, z0, x1, z1]), Some(level)) = (new, level) else {
            continue;
        };
        // From a certain mip on, a texel holds more than one cell.
        let texel = |cell: usize| cell * side / CELLS_SIDE;
        let end = |cell: usize| (cell * side).div_ceil(CELLS_SIDE);
        let ([a, b], [c, d]) = ([texel(x0), texel(z0)], [end(x1), end(z1)]);
        block.clear();
        if update.blank {
            block.resize((c - a) * (d - b), [0; 2]);
        }
        for row in (b..d).filter(|_| !update.blank) {
            block.extend(
                shape[row * side..][a..c]
                    .iter()
                    .map(|t| t.map(|v| f16::from_f32(v).to_bits())),
            );
        }
        let origin = [(0, a), (1, b)]
            .map(|(k, at)| (update.key[k].rem_euclid(span) as usize * side + at) as u32);
        emit(
            [level, layer],
            origin,
            [(c - a) as u32, (d - b) as u32],
            block,
        );
    }
}

struct HistoryMark {
    origin: [u32; 2],
    span: [[u8; 2]; CELLS_SIDE * CELLS_SIDE],
}

pub struct Prints {
    /// World the slots were read from.
    owner: u64,
    texture: Texture,
    veils: Texture,
    changed_veils: Vec<HistoryMark>,
    /// The tiles in the two windows of shapes. Those of the wide one tell what the
    /// veils hold too.
    fine: Vec<Slot>,
    wide: Vec<Slot>,
    /// Middle and revision of the prints that both windows show, once all is uploaded.
    shows: Option<(Key, u64)>,
    /// Room for a tile as it is read, and bounded mip state for partial uploads.
    texels: Vec<Texel>,
    mips: MipCache,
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
                2,
                // In the last one a tile of the wide window has one texel.
                EDGE.ilog2(),
                TextureFormat::Rg16Float,
            ),
            veils: square(
                "What lies on the prints",
                2 * side * TILE_CELLS as usize,
                2,
                1,
                TextureFormat::Rgba8Unorm,
            ),
            changed_veils: Vec::new(),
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
            fine: vec![Slot::default(); (SPAN * SPAN) as usize],
            wide: vec![Slot::default(); (WIDE_SPAN * WIDE_SPAN) as usize],
            shows: None,
            texels: vec![Texel::default(); EDGE * EDGE],
            mips: MipCache::new(),
        }
    }

    /// Forget what was uploaded.
    pub fn invalidate(&mut self) {
        for slot in self.fine.iter_mut().chain(&mut self.wide) {
            if slot.stamp.is_some() {
                slot.key = [i128::MAX; 2];
            }
            slot.deep = 0.;
        }
        self.shows = None;
        self.mips.invalidate();
        for slot in self.far_slots.iter_mut().filter(|s| s.stamp.is_some()) {
            slot.stamp = Some(u64::MAX);
        }
        self.far_shows = None;
    }

    pub fn views(&self) -> [TextureView; 3] {
        [&self.texture, &self.veils, &self.far].map(|t| t.create_view(&Default::default()))
    }

    /// The spare span channel invalidates motion for this frame only.
    fn clear_history_marks(&mut self, gpu: &Gpu) {
        for HistoryMark { origin, span } in self.changed_veils.drain(..) {
            let ends = span.map(|[low, high]| [low, high, 0, 0]);
            write(
                gpu,
                &self.veils,
                [0, 1],
                origin,
                [TILE_CELLS as u32; 2],
                bytemuck::cast_slice(&ends),
            );
        }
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
        self.clear_history_marks(gpu);
        let middle = [0, 1].map(|a| (focus.cell[a] + TILE_CELLS / 2).div_euclid(TILE_CELLS));
        let now = Some((middle, source.revision()));
        if self.shows != now {
            let all = self.look_near(gpu, source, middle);
            self.shows = now.filter(|_| all);
        }
        self.look_far(gpu, source, middle);
        // The middle is up to half a tile away from the focus.
        let reach = |span: i128| ((span - 1) as f64 * TILE_M / 2.) as f32;
        Vec4::new(
            reach(WIDE_SPAN),
            reach(FAR_SPAN),
            Imprints::BLUR_BY_SNOW,
            f32::from(u8::from(!self.changed_veils.is_empty())),
        )
    }

    /// Bring the shapes up to date, some tiles in each frame. Says whether that is all.
    fn look_near(&mut self, gpu: &Gpu, source: &Imprints, middle: Key) -> bool {
        let mut stale: Vec<(i128, Key, Option<u64>)> = Vec::new();
        // Whose veils to read again. A track shows in those beside it too.
        let mut veiled = [false; (WIDE_SPAN * WIDE_SPAN) as usize];
        for dz in -WIDE_SPAN / 2..WIDE_SPAN / 2 {
            for dx in -WIDE_SPAN / 2..WIDE_SPAN / 2 {
                let key = [middle[0] + dx, middle[1] + dz];
                let stamp = source.stamp(key);
                let at = index(key, WIDE_SPAN);
                veiled[at] |= self.wide[at].key != key;
                let mut any = false;
                for (slots, span) in [(&mut self.fine, SPAN), (&mut self.wide, WIDE_SPAN)] {
                    any |= within(key, middle, span) && slots[index(key, span)].lacks(key, stamp);
                }
                if any {
                    stale.push((dx * dx + dz * dz, key, stamp));
                }
            }
        }
        stale.sort_unstable();
        for (n, &(_, key, stamp)) in stale.iter().enumerate() {
            // Marks of another place must never show, even for one frame.
            let late = n >= UPLOADS_PER_FRAME;
            // The cells that are new in each window, and whether anything is.
            let (mut news, mut any) = ([None; 2], false);
            let windows = [(&mut self.fine, SPAN), (&mut self.wide, WIDE_SPAN)];
            for ((slots, span), new) in windows.into_iter().zip(&mut news) {
                if !within(key, middle, span) {
                    continue;
                }
                let slot = &mut slots[index(key, span)];
                if !slot.lacks(key, stamp) || late && slot.key == key {
                    continue;
                }
                let stamp = stamp.filter(|_| !late);
                let known = std::mem::replace(&mut slot.stamp, stamp);
                let same = std::mem::replace(&mut slot.key, key) == key;
                *new = match (known, stamp) {
                    // It is blank already.
                    (None, None) => continue,
                    // Of a tile that is here already only some cells may be new.
                    (Some(known), Some(_)) if same => source.reshaped(key, known),
                    _ => Some([0, 0, TILE_CELLS as usize, TILE_CELLS as usize]),
                };
                any = true;
            }
            if !any {
                continue;
            }
            for dz in -1..=1 {
                for dx in -1..=1 {
                    let beside = [key[0] + dx, key[1] + dz];
                    veiled[index(beside, WIDE_SPAN)] |= within(beside, middle, WIDE_SPAN);
                }
            }
            if news == [None; 2] {
                continue;
            }
            let blank = late || !source.read(key, &mut self.texels);
            self.upload(gpu, key, news, blank);
        }
        const CELLS: usize = (TILE_CELLS * TILE_CELLS) as usize;
        let (mut veil, mut span) = ([[0; 4]; CELLS], [[0; 2]; CELLS]);
        for (slot, _) in self.wide.iter_mut().zip(veiled).filter(|(_, v)| *v) {
            source.veil(slot.key, &mut veil);
            source.span(slot.key, &mut span);
            slot.deep = span.iter().fold(0, |deep, s| s[0].max(deep)) as f32 * Imprints::SPAN;
            // Most tiles of a window have nothing to show, and had nothing before.
            let bare = veil.iter().all(|v| *v == [0; 4]) && span.iter().all(|s| *s == [0; 2]);
            if !std::mem::replace(&mut slot.veiled, !bare) && bare {
                continue;
            }
            let origin = slot
                .key
                .map(|k| (k.rem_euclid(WIDE_SPAN) * TILE_CELLS) as u32);
            // Include an erased print and the veil around a changing one.
            self.changed_veils.push(HistoryMark { origin, span });
            let ends = span.map(|[low, high]| [low, high, 255, 0]);
            for (layer, texels) in [(0, &veil), (1, &ends)] {
                write(
                    gpu,
                    &self.veils,
                    [0, layer],
                    origin,
                    [TILE_CELLS as u32; 2],
                    bytemuck::cast_slice(texels),
                );
            }
        }
        stale.len() <= UPLOADS_PER_FRAME
    }

    /// Upload parts of a tile, given in cells for each of the two windows, and what they
    /// change in all mips. What a texel of the wide one holds is the mean of four fine ones.
    /// Of a `blank` tile all are zero.
    fn upload(&mut self, gpu: &Gpu, key: Key, news: [Option<[usize; 4]>; 2], blank: bool) {
        let texture = &self.texture;
        let levels = texture.mip_level_count();
        self.mips.build(
            levels,
            TileUpdate { key, news, blank },
            &self.texels,
            |dst, origin, size, block| {
                write(gpu, texture, dst, origin, size, bytemuck::cast_slice(block));
            },
        );
    }

    /// The tiles near the eye with prints so deep that one sees what stands in them.
    pub fn deep_tiles(&self, eye: Location) -> Vec<Key> {
        let near = |s: &&Slot| {
            let [x, z] = s.key.map(|k| k * TILE_CELLS + TILE_CELLS / 2);
            let [x, _, z] = Location::at_cell(x, z).relative_to(eye).map(f64::abs);
            (x - 0.5 * TILE_M).max(0.).hypot((z - 0.5 * TILE_M).max(0.)) < FOLLOWED
        };
        self.wide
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
                ..Slot::default()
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
        // Both outputs vanish. Most of a tile lies beside the tyre tracks.
        if relief == 0. && mark == 0. {
            return [0; 2];
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn dense_build(
        mips: u32,
        update: TileUpdate,
        texels: &[Texel],
        shape: &mut Vec<[f32; 2]>,
        block: &mut Vec<[u16; 2]>,
        mut emit: impl FnMut([u32; 2], [u32; 2], [u32; 2], &[[u16; 2]]),
    ) {
        shape.clear();
        if !update.blank {
            shape.extend(texels.iter().map(|t| [t.height(), t.mark()]));
        }
        let mut side = EDGE;
        for halved in 0..=mips {
            emit_blocks(mips, update, shape, block, side, halved, &mut emit);
            for i in (0..side * side / 4).filter(|_| !update.blank) {
                let four = four(i, side).map(|k| shape[k]);
                shape[i] =
                    [0, 1].map(|c| 0.25 * (four[0][c] + four[1][c] + four[2][c] + four[3][c]));
            }
            side /= 2;
        }
    }

    #[test]
    fn bounded_print_mips_match_dense_across_windows_wraps_and_invalidation() {
        let mips = EDGE.ilog2();
        let all = [0, 0, CELLS_SIDE, CELLS_SIDE];
        let mut bounded = MipCache::new();
        let mut ref_shape = Vec::with_capacity(EDGE * EDGE);
        let mut ref_block = Vec::with_capacity(EDGE * EDGE);
        let mut texels = vec![Texel::default(); EDGE * EDGE];

        let mut records = Vec::new();
        for i in 0..120usize {
            let phase = i % 30;
            // Alternate keys that collide in WIDE_SPAN (32), including negatives.
            let key = match (i / 30) % 4 {
                0 => [-1, -32],
                1 => [31, -32],
                2 => [-1, 0],
                _ => [31, 32],
            };
            if phase == 14 {
                // Invalidate right before a partial rect to verify cold fallback.
                bounded.invalidate();
            }
            let blank = phase == 27;
            let x = i % CELLS_SIDE;
            let z = (13 * i + 5) % CELLS_SIDE;
            let news = match phase {
                0 | 28 => [Some(all), Some(all)],
                24 => [Some([x, z, x + 1, z + 1]), Some([15, 15, 16, 16])],
                25 => [Some([0, 0, 2, 2]), Some([x, z, x + 1, z + 1])],
                26 => [None, Some([x, z, (x + 2).min(16), (z + 2).min(16)])],
                27 => [Some(all), None],
                _ => [
                    Some([x, z, (x + 2).min(16), (z + 2).min(16)]),
                    Some([x, z, (x + 2).min(16), (z + 2).min(16)]),
                ],
            };
            if blank {
                texels.fill(Texel::default());
            } else {
                let rect = union_rect(news);
                for py in rect[1] * IMPRINT_TEXELS..rect[3] * IMPRINT_TEXELS {
                    for px in rect[0] * IMPRINT_TEXELS..rect[2] * IMPRINT_TEXELS {
                        let h = (((py * 7 + px * 13 + i * 29) % 400) as f32 - 200.) * 0.00025;
                        let m = ((px + py + i) % 32) as f32 / 31.;
                        texels[py * EDGE + px] = Texel::new(h, m);
                    }
                }
            }

            let update = TileUpdate { key, news, blank };
            let mut expected = Vec::new();
            dense_build(
                mips,
                update,
                &texels,
                &mut ref_shape,
                &mut ref_block,
                |dst, origin, size, data| expected.push((dst, origin, size, data.to_vec())),
            );
            let mut got = Vec::new();
            bounded.build(mips, update, &texels, |dst, origin, size, data| {
                got.push((dst, origin, size, data.to_vec()));
            });
            assert_eq!(
                got, expected,
                "mismatch at step {i} key={key:?} news={news:?}"
            );
            records.push((update, texels.clone()));
        }

        // Paired ABBA/BAAB CPU benchmark on the same update stream.
        let mut times = [Vec::new(), Vec::new()];
        for kind in [0usize, 1, 1, 0, 1, 0, 0, 1] {
            bounded.invalidate();
            let start = Instant::now();
            for _ in 0..8 {
                for (update, buf) in &records {
                    if kind == 0 {
                        dense_build(
                            mips,
                            *update,
                            buf,
                            &mut ref_shape,
                            &mut ref_block,
                            |dst, origin, size, data| {
                                std::hint::black_box((dst, origin, size, data));
                            },
                        );
                    } else {
                        bounded.build(mips, *update, buf, |dst, origin, size, data| {
                            std::hint::black_box((dst, origin, size, data));
                        });
                    }
                }
            }
            times[kind].push(start.elapsed().as_micros());
        }
        times[0].sort_unstable();
        times[1].sort_unstable();
        let dense_med = (times[0][1] + times[0][2]) / 2;
        let bounded_med = (times[1][1] + times[1][2]) / 2;
        eprintln!("print_mip_bench dense_us={dense_med} bounded_us={bounded_med}");
        assert!(
            bounded_med < dense_med,
            "bounded={bounded_med} dense={dense_med}"
        );
    }
}
