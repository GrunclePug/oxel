//! Measured load on the moving tread. Each layer pair wraps in angle only.
//! Filter area fractions before combining them with the tyre's own finish.
use glam::Vec4;
use oxel_ground::{Tread, TreadCell};
use oxel_ground_render::Gpu;
use wgpu::*;

const WIDTH: usize = 32;
const ROWS: usize = 448;
const COUNT: usize = WIDTH * ROWS;
const LEVELS: u32 = ROWS.ilog2() + 1;

#[derive(Copy, Clone, Default)]
struct Sample {
    minerals: Vec4,
    frozen_wet: Vec4,
}

// Match the effective projected cross-section of the measured mineral pack.
// The snow uses the same 0.85 mm optical grain proxy as the ground.
fn sample(c: &TreadCell) -> Sample {
    let kg = Vec4::from_array(c.mineral_kg.map(|x| x as f32));
    let mass = kg.element_sum();
    let snow = c.snow_kg as f32;
    let area = Tread::BIN_AREA_M2 as f32;
    if mass == 0. && snow == 0. && c.water_kg == 0. {
        return Sample::default();
    }
    let solid = kg * (1.5 / (2648.5725 * 0.004 * area));
    let ice = snow * (1.5 / (917. * 0.00085 * area));
    let tau = solid.element_sum() + ice;
    let scale = if tau > 0. { -(-tau).exp_m1() / tau } else { 0. };
    let minerals = solid * scale;
    let snow_cover = ice * scale;
    // An explicit liquid film and pore moisture are separate stocks.
    let water_depth = c.water_kg as f32 / (1000. * area);
    let fill = (water_depth / 0.006).clamp(0., 1.);
    Sample {
        minerals,
        frozen_wet: Vec4::new(
            snow_cover,
            snow_cover * (c.snow_density / 917.).clamp(0., 1.),
            minerals.element_sum() * c.moisture.clamp(0., 1.),
            fill * fill * (3. - 2. * fill),
        ),
    }
}

// Downsample in place. The final 1×7 -> 1×3 -> 1×1 levels need fractional
// overlaps, otherwise a thin band at the wrap disappears when zooming out.
fn reduce(buf: &mut [Sample], w: usize, h: usize) -> (usize, usize) {
    let nx = (w / 2).max(1);
    let ny = h / 2;
    if w > 1 {
        debug_assert!(w.is_multiple_of(2) && h.is_multiple_of(2));
        for j in 0..ny {
            for i in 0..nx {
                let p = 2 * (j * w + i);
                let [a, b, c, d] = [buf[p], buf[p + 1], buf[p + w], buf[p + w + 1]];
                buf[j * nx + i] = Sample {
                    minerals: (a.minerals + b.minerals + c.minerals + d.minerals) * 0.25,
                    frozen_wet: (a.frozen_wet + b.frozen_wet + c.frozen_wet + d.frozen_wet) * 0.25,
                };
            }
        }
    } else {
        for j in 0..ny {
            let a = j * h;
            let b = a + h;
            let mut mean = Sample::default();
            let first = a / ny;
            for (index, sample) in buf[first..b.div_ceil(ny)].iter().enumerate() {
                let k = first + index;
                let overlap = b.min((k + 1) * ny) - a.max(k * ny);
                let w = overlap as f32 / h as f32;
                mean.minerals += sample.minerals * w;
                mean.frozen_wet += sample.frozen_wet * w;
            }
            buf[j] = mean;
        }
    }
    (nx, ny)
}

const SECTORS: usize = 28;
const ROWS_PER_SECTOR: usize = ROWS / SECTORS;
const BLOCK: usize = WIDTH * ROWS_PER_SECTOR;
const JOIN: usize = ROWS_PER_SECTOR.ilog2() as usize;
const JOIN_WIDTH: usize = WIDTH >> JOIN;
const JOIN_LEN: usize = SECTORS * JOIN_WIDTH;
const _: () = assert!(
    ROWS_PER_SECTOR.is_power_of_two()
        && SECTORS * BLOCK == COUNT
        && SECTORS <= u32::BITS as usize
        && WIDTH.is_multiple_of(1 << JOIN)
);

struct Level {
    w: usize,
    h: usize,
    pixels: Vec<[u8; 4]>,
}

impl Level {
    fn new(level: usize) -> Self {
        let w = (WIDTH >> level).max(1);
        let h = ROWS >> level;
        Self {
            w,
            h,
            pixels: vec![[0; 4]; 8 * w * h],
        }
    }
    fn store(&mut self, wheel: usize, offset: usize, samples: &[Sample]) {
        let len = self.w * self.h;
        let base = wheel * 2 * len;
        let (solid, wet) = self.pixels[base..base + 2 * len].split_at_mut(len);
        let encode = |v: Vec4| (v * 255.).round().to_array().map(|x| x as u8);
        for (i, p) in samples.iter().enumerate() {
            solid[offset + i] = encode(p.minerals);
            wet[offset + i] = encode(p.frozen_wet);
        }
    }
    fn upload(&self, gpu: &Gpu, texture: &Texture, level: u32, first: usize, last: usize) {
        let len = self.w * self.h;
        gpu.queue.write_texture(
            TexelCopyTextureInfo {
                origin: Origin3d {
                    x: 0,
                    y: 0,
                    z: first as u32 * 2,
                },
                mip_level: level,
                ..texture.as_image_copy()
            },
            bytemuck::cast_slice(&self.pixels[2 * len * first..2 * len * (last + 1)]),
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(self.w as u32 * 4),
                rows_per_image: Some(self.h as u32),
            },
            Extent3d {
                width: self.w as u32,
                height: self.h as u32,
                depth_or_array_layers: 2 * (last - first + 1) as u32,
            },
        );
    }
}

struct Coatings {
    levels: [Level; LEVELS as usize],
    seen: [Option<(usize, [u64; SECTORS])>; 4],
    occupied: [u32; 4],
    // Each of the 28 lug pairs becomes one row at level 4. Retain
    // unquantized values to integrate across sectors for all coarser mips.
    joined: [[Sample; JOIN_LEN]; 4],
    scratch: Vec<Sample>,
}

impl Coatings {
    fn new() -> Self {
        Self {
            levels: std::array::from_fn(Level::new),
            seen: [None; 4],
            occupied: [0; 4],
            joined: [[Sample::default(); JOIN_LEN]; 4],
            scratch: vec![Sample::default(); BLOCK.max(JOIN_LEN)],
        }
    }
    fn refresh(&mut self, wheel: usize, state: &Tread) -> usize {
        assert_eq!(
            (state.across, state.around, state.cells.len()),
            (WIDTH, ROWS, COUNT)
        );
        if state.revision == 0 {
            self.seen[wheel] = None;
            self.occupied[wheel] = 0;
            return 0;
        }
        // Two live vehicles can both be on revision 1. The boxed grid
        // identifies one allocation, and reset_mesh covers world replacement.
        let grid = state.cells.as_ptr().addr();
        let saved = self.seen[wheel].replace((grid, state.sector_revision));
        let mut changes = 0;
        for (s, &stamp) in state.sector_revision.iter().enumerate() {
            if saved
                .as_ref()
                .is_some_and(|(id, old)| *id == grid && old[s] == stamp)
            {
                continue;
            }
            changes += 1;
            let source = &state.cells[s * BLOCK..(s + 1) * BLOCK];
            for (dest, c) in self.scratch.iter_mut().zip(source) {
                *dest = sample(c);
            }
            let (mut w, mut h) = (WIDTH, ROWS_PER_SECTOR);
            for level in &mut self.levels[..JOIN] {
                level.store(wheel, s * w * h, &self.scratch[..w * h]);
                (w, h) = reduce(&mut self.scratch, w, h);
            }
            debug_assert_eq!((w, h), (JOIN_WIDTH, 1));
            let used = self.scratch[..JOIN_WIDTH]
                .iter()
                .any(|t| t.minerals != Vec4::ZERO || t.frozen_wet != Vec4::ZERO);
            self.occupied[wheel] = (self.occupied[wheel] & !(1 << s)) | ((used as u32) << s);
            self.joined[wheel][s * JOIN_WIDTH..(s + 1) * JOIN_WIDTH]
                .copy_from_slice(&self.scratch[..JOIN_WIDTH]);
        }
        if changes > 0 {
            self.scratch[..JOIN_LEN].copy_from_slice(&self.joined[wheel]);
            for level in &mut self.levels[JOIN..] {
                level.store(wheel, 0, &self.scratch[..level.w * level.h]);
                if level.h > 1 {
                    reduce(&mut self.scratch, level.w, level.h);
                }
            }
        }
        changes
    }
}

pub struct Films {
    texture: Texture,
    cache: Coatings,
}
impl Films {
    pub fn new(device: &Device) -> Self {
        let texture = device.create_texture(&TextureDescriptor {
            label: Some("Physical tread deposits"),
            size: Extent3d {
                width: WIDTH as u32,
                height: ROWS as u32,
                depth_or_array_layers: 8,
            },
            mip_level_count: LEVELS,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8Unorm,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        });
        Self {
            texture,
            cache: Coatings::new(),
        }
    }
    pub fn view(&self) -> TextureView {
        self.texture.create_view(&Default::default())
    }
    pub fn invalidate(&mut self) {
        self.cache.seen = [None; 4];
        self.cache.occupied = [0; 4];
    }
    pub fn update(&mut self, gpu: &Gpu, treads: [&Tread; 4], visible: bool) -> [bool; 4] {
        let mut first = 4;
        let mut last = 0;
        for (i, t) in treads.into_iter().enumerate() {
            if (visible || t.revision == 0)
                && self.cache.refresh(i, t) > 0
                && self.cache.occupied[i] != 0
            {
                first = first.min(i);
                last = i;
            }
        }
        if first <= last {
            for (i, level) in self.cache.levels.iter().enumerate() {
                level.upload(gpu, &self.texture, i as u32, first, last);
            }
        }
        self.cache.occupied.map(|mask| visible && mask != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_physical_grids_can_share_a_revision() {
        use oxel_divide::{Scenario, open};
        let world = open(Scenario::ProvingGround, 42);
        let mut cache = Coatings::new();
        let mut a = world.tread(0).clone();
        a.revision = 1;
        a.sector_revision[0] = 1;
        let mut b = a.clone();
        a.cells[0].snow_kg = 0.001;
        b.cells[0].mineral_kg[2] = 0.002;
        cache.refresh(0, &a);
        assert!(cache.levels[0].pixels[COUNT][0] > 0);
        cache.refresh(0, &b);
        assert!(cache.levels[0].pixels[0][2] > 0);
        assert_eq!(cache.levels[0].pixels[COUNT][0], 0);
        assert_ne!(cache.occupied[0], 0);
        b.cells[0].mineral_kg = [0.; 4];
        b.revision = 2;
        b.sector_revision[0] = 2;
        assert_eq!(cache.refresh(0, &b), 1);
        assert_eq!(cache.occupied[0], 0);
    }
    #[test]
    fn changed_lugs_match_a_whole_tyre_rebuild_at_every_mip() {
        use oxel_divide::{Scenario, open};
        let world = open(Scenario::ProvingGround, 42);
        let mut cache = Coatings::new();
        let mut tyres = std::array::from_fn::<_, 4, _>(|i| world.tread(i).clone());
        for tick in 1..=60usize {
            let i = tick % 4;
            let tyre = &mut tyres[i];
            assert_eq!(cache.refresh(i, tyre), 0);
            if tick == 29 {
                *tyre = world.tread(i).clone();
                assert_eq!(cache.refresh(i, tyre), 0);
            }
            let first = tyre.revision == 0;
            for _ in 0..2 {
                tyre.revision += 1;
                let j = (tyre.revision as usize * 13 + tick) % SECTORS;
                tyre.sector_revision[j] = tyre.revision;
                for (n, c) in tyre.cells[j * BLOCK..(j + 1) * BLOCK]
                    .iter_mut()
                    .enumerate()
                {
                    c.mineral_kg[n % 4] = (n + 1) as f64 * 1e-6;
                    c.snow_kg = (n % 9) as f64 * 7e-6;
                    c.snow_density = 300.;
                    c.moisture = 0.21;
                }
            }
            assert_eq!(cache.refresh(i, tyre), if first { SECTORS } else { 2 });
            let mut all: Vec<_> = tyre.cells.iter().map(sample).collect();
            for (k, level) in cache.levels.iter().enumerate() {
                let n = level.w * level.h;
                let mut reference = Level::new(k);
                reference.store(i, 0, &all[..n]);
                let span = 2 * i * n..2 * (i + 1) * n;
                assert!(
                    level.pixels[span.clone()] == reference.pixels[span],
                    "frame {tick} wheel {i} level {k} diverged"
                );
                if n > 1 {
                    reduce(&mut all, level.w, level.h);
                }
            }
        }
    }
    #[test]
    fn wet_empty_recess_has_no_deposited_minerals() {
        let c = TreadCell {
            recess_m: 0.007,
            moisture: 1.,
            water_kg: 0.0002,
            ..Default::default()
        };
        let wet = sample(&c);
        assert_eq!(wet.minerals, Vec4::ZERO);
        assert_eq!(wet.frozen_wet.truncate(), glam::Vec3::ZERO);
        assert!(wet.frozen_wet.w > 0.);
    }
    #[test]
    fn coverage_is_derived_from_carried_mass_only() {
        let kg = Tread::BIN_AREA_M2 * 2648.572459 * 0.004 / 1.5;
        let c = TreadCell {
            mineral_kg: [0., 0.75 * kg, 0., 0.25 * kg],
            moisture: 0.3,
            ..Default::default()
        };
        let p = sample(&c);
        let coverage = 1. - (-1f32).exp();
        assert!((p.minerals.element_sum() - coverage).abs() < 1e-6);
        assert!((p.minerals.y - 3. * p.minerals.w).abs() < 1e-6);
        assert!((p.frozen_wet.z - 0.3 * coverage).abs() < 1e-6);
        assert_eq!(p.frozen_wet.w, 0.);
        let s = sample(&TreadCell {
            snow_kg: 0.0001,
            snow_density: 300.,
            ..Default::default()
        });
        assert_eq!(s.minerals, Vec4::ZERO);
        assert!((917. * s.frozen_wet.y / s.frozen_wet.x - 300.).abs() < 1e-4);
    }
    #[test]
    fn area_survives_the_odd_length_wrap() {
        let mut v = vec![Sample::default(); COUNT];
        v[COUNT - 1].minerals.x = 1.;
        v[0].frozen_wet.y = 0.8;
        let (mut w, mut h) = (WIDTH, ROWS);
        for _ in 1..LEVELS {
            (w, h) = reduce(&mut v, w, h);
            let cut = &v[..w * h];
            let area = COUNT as f32 / (w * h) as f32;
            assert!((area * cut.iter().map(|p| p.minerals.x).sum::<f32>() - 1.).abs() < 1e-6);
            assert!((area * cut.iter().map(|p| p.frozen_wet.y).sum::<f32>() - 0.8).abs() < 1e-6);
        }
        assert_eq!((w, h), (1, 1));
    }
}
