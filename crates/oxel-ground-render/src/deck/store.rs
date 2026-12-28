//! One application of the place map, in the same texture slot as the box's
//! weather. The upper half is a map from a cube to its slot, zero for none.
//! Below it are the weather tiles and the slices of each disturbed cube.
use super::{Gpu, Skylight};
use half::f16;
use oxel_ground::sky::billows::{
    bricks::{Bricks, Key, LEVELS, MAX_KEYS, SIDE, WIDTH},
    fields::{Fields, STRIDE, TILES},
};
use wgpu::*;

/// Per eye, in addition to the 24 MiB of local air in the world.
const VRAM: usize = 16 << 20;
const ROW: u32 = 4096;
const HALF: u32 = 1024;
const RING: i64 = 512;
const START: u32 = 640;
const MEANS: usize = TILES * STRIDE;
const CELLS: usize = SIDE * SIDE * SIDE;
const _: () = assert!(TILES <= 64 && TILES * STRIDE * STRIDE <= CELLS);
const _: () = assert!(ROW as usize * HALF as usize * 4 <= VRAM);
const _: () = assert!(MAX_KEYS <= 13 * 64 && MEANS + MAX_KEYS <= START as usize);

pub(super) struct Store {
    pub seed: u32,
    pub phase: u32,
    pub fields: Fields,
    pub view: TextureView,
    atlas: Texture,
    pages: [Option<(Key, u64)>; MAX_KEYS],
    scratch: Vec<f16>,
    weather: Vec<[f16; STRIDE * STRIDE]>,
    uploaded: Option<([i64; 2], u64)>,
    source: Option<std::sync::Arc<()>>,
    planet: Option<(i64, super::super::shroud::Shrouding)>,
}

fn write(gpu: &Gpu, atlas: &Texture, [x, y]: [u32; 2], width: u32, data: &[f16]) {
    let height = data.len() as u32 / width;
    let mut to = atlas.as_image_copy();
    to.origin = Origin3d { x, y, z: 0 };
    gpu.queue.write_texture(
        to,
        bytemuck::cast_slice(data),
        TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(2 * width),
            rows_per_image: None,
        },
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
}

fn address([x, y, z]: Key) -> [u32; 2] {
    [
        (x.rem_euclid(RING) + z % 8 * RING) as u32,
        (y.rem_euclid(RING) + z / 8 * RING) as u32,
    ]
}

impl Store {
    pub fn new(device: &Device, seed: u32) -> Self {
        let atlas = device.create_texture(&TextureDescriptor {
            label: Some("Cloud weather and disturbed air"),
            size: Extent3d {
                width: ROW,
                height: 2 * HALF,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::R16Float,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        });
        Self {
            seed,
            phase: seed,
            fields: Fields::new(seed),
            view: atlas.create_view(&Default::default()),
            atlas,
            pages: [None; MAX_KEYS],
            scratch: vec![f16::ZERO; CELLS],
            weather: vec![[f16::ZERO; STRIDE * STRIDE]; TILES * TILES],
            uploaded: None,
            source: None,
            planet: None,
        }
    }

    pub fn follow(&mut self, gpu: &Gpu, s: &Skylight, eye: [f64; 2]) -> bool {
        // Keep one planetary sample for the entire weather interval. A
        // newly visible strip must agree with its already resident border.
        // On a planet the wind chart locates the rising air, even when
        // cover is prescribed. Use the same shifts as Nearby::place.
        self.phase = if s.shroud.is_some() || s.clouds.pattern.largest() == 0 {
            0
        } else {
            self.seed
        };
        let phase = (s.clouds.pattern.age() / 300.).floor() as i64;
        if let Some(shroud) = &s.shroud {
            if self
                .planet
                .as_ref()
                .is_none_or(|(was, p)| *was != phase || p.origin != shroud.origin)
            {
                let mut fixed = shroud.clone();
                fixed.turn = fixed.origin;
                self.planet = Some((phase, fixed));
                self.fields.invalidate();
            }
        } else {
            self.planet = None;
        }
        let [sin, cos] = s.clouds.north();
        let planet = |[east, north]: [f64; 2]| {
            self.planet.as_ref().map_or(s.clouds.cover, |(_, p)| {
                p.cover([north * sin - east * cos, east * sin + north * cos])
            })
        };
        let mut dirty = [0u64; TILES];
        self.fields.follow(
            eye,
            &s.clouds,
            s.shroud
                .as_ref()
                .map(|_| &planet as &(dyn Fn([f64; 2]) -> f64 + Sync)),
            |tile, patch| {
                let [x, y] = tile.map(|i| i.rem_euclid(TILES as i64) as usize);
                dirty[y] |= 1 << x;
                self.weather[y * TILES + x] =
                    patch.map_or([f16::ZERO; STRIDE * STRIDE], |p| p.map(f16::from_f32));
            },
        );
        // A new map has at most one transfer per full row. At a border
        // only a strip of tiles moves. Never submit the clean neighbours.
        for (y, mut row) in dirty.into_iter().enumerate() {
            while row != 0 {
                let start = row.trailing_zeros() as usize;
                let count = (row >> start).trailing_ones() as usize;
                let width = count * STRIDE;
                let first = y * TILES + start;
                for (x, tile) in self.weather[first..first + count].iter().enumerate() {
                    for j in 0..STRIDE {
                        let at = j * width + x * STRIDE;
                        self.scratch[at..at + STRIDE]
                            .copy_from_slice(&tile[j * STRIDE..][..STRIDE]);
                    }
                }
                write(
                    gpu,
                    &self.atlas,
                    [(start * STRIDE) as u32, HALF + (y * STRIDE) as u32],
                    width as u32,
                    &self.scratch[..width * STRIDE],
                );
                row &= u64::MAX.checked_shl((start + count) as u32).unwrap_or(0);
            }
        }
        static EMPTY: std::sync::LazyLock<Bricks> = std::sync::LazyLock::new(|| Bricks::new(0));
        let bricks = s.changes.as_ref().map_or(&*EMPTY, |c| &c.bricks);
        let source = s.changes.as_ref().map(|c| &c.source);
        let same = match (&self.source, source) {
            (Some(last), Some(now)) => std::sync::Arc::ptr_eq(last, now),
            (None, None) => true,
            _ => false,
        };
        let changed = !same || self.uploaded.is_some_and(|(_, v)| v != bricks.generation());
        if !same {
            self.source = source.cloned();
            self.uploaded = None;
            for page in self.pages.iter_mut().flatten() {
                page.1 = 0;
            }
        }
        self.update(gpu, eye, bricks);
        changed
    }

    fn update(&mut self, gpu: &Gpu, eye: [f64; 2], bricks: &Bricks) {
        let centre = eye.map(|v| (v / WIDTH).floor() as i64);
        let state = (centre, bricks.generation());
        if self.uploaded == Some(state) {
            return;
        }
        self.uploaded = Some(state);
        let seen = |key: Key| {
            (0..LEVELS).contains(&key[2])
                && (0..2).all(|k| (-RING / 2..RING / 2).contains(&(key[k] - centre[k])))
        };
        for slot in &mut self.pages {
            if let Some((key, _)) = *slot
                && (!seen(key) || bricks.revision(key) == 0)
            {
                write(gpu, &self.atlas, address(key), 1, &[f16::ZERO]);
                *slot = None;
            }
        }
        for key in bricks.keys().filter(|k| seen(*k)) {
            let revision = bricks.revision(key);
            let found = self
                .pages
                .iter()
                .position(|slot| slot.is_some_and(|(k, _)| k == key));
            let i = found
                .or_else(|| self.pages.iter().position(Option::is_none))
                .expect("one slot per brick");
            if self.pages[i] == Some((key, revision)) {
                continue;
            }
            // A negative page has only the mixed value. The same value
            // remains available beside a fine brick at a distance.
            let (mean, fine) = bricks.coarse(key);
            let slot = (i + 1) as f32;
            write(
                gpu,
                &self.atlas,
                address(key),
                1,
                &[f16::from_f32(if fine { slot } else { -slot })],
            );
            write(
                gpu,
                &self.atlas,
                [(MEANS + i) as u32, HALF],
                1,
                &[f16::from_f32(mean.clamp(-1., 1.))],
            );
            self.pages[i] = Some((key, revision));
            if !fine {
                continue;
            }
            for (j, v) in self.scratch.iter_mut().enumerate() {
                let local = [j % SIDE, j / SIDE / SIDE, j / SIDE % SIDE];
                let cell = [0, 1, 2].map(|k| key[k] * SIDE as i64 + local[k] as i64);
                *v = f16::from_f32(bricks.dry(cell).clamp(-1., 1.));
            }
            let i = i as u32;
            write(
                gpu,
                &self.atlas,
                [START + 256 * (i % 13), HALF + 16 * (i / 13)],
                256,
                &self.scratch,
            );
        }
    }

    pub fn active(&self) -> bool {
        self.pages.iter().any(Option::is_some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn negative_and_high_cubes_have_distinct_addresses() {
        assert_eq!(address([-1, -1, 0]), [511, 511]);
        assert_eq!(address([0, 0, 8]), [0, 512]);
        assert_eq!(address([-1, -1, 15]), [4095, 1023]);
    }
}
