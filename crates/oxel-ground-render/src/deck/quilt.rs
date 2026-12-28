//! The clouds at large. The box in which they live is some 13 km wide and repeats itself,
//! which nobody misses who looks at it from a rocket. So the land is laid out in hexagons,
//! and each shows another part of the box (Heitz and Neyret 2018). In stored weather
//! the seed of the world also sets their phase, scale and turn. The borders lean
//! towards the sun, so a cloud and its shadow always belong to the same one. How much cloud
//! there is in a part of the land comes from the wide waves of the weather, by a map that is
//! made anew a few rows at a time.
//!
//! `quilt_at` in `deck.wgsl` does the same for the picture.
use crate::{gpu::Gpu, shroud::Shrouding};
use glam::{Vec2, Vec4};
use half::f16;
use oxel_ground::sky::outlook::Clouds;
use rayon::prelude::*;
use wgpu::*;

/// From the middle of a hexagon to that of the next one, m.
const SIDE: f64 = 12e3;
/// Where one gives way to the next, both show their clouds, m.
const SEAM: f64 = 900.;
/// The borders lean by so much at most, m for each m of height.
const LEANS: f64 = 4.;
/// So far over their base clouds are thickest. There the borders are where they are for
/// any sun, m.
const MIDDLE: f64 = 400.;
/// Cells on each side of the map, and how wide they are, m.
const CELLS: usize = 256;
const CELL: f64 = 5e3;
/// Rows that are made anew for each picture.
const ROWS: usize = 2;
/// An eye that jumps so far needs a new map at once, m. So does another weather.
const JUMP: f64 = 50e3;
const OTHER: f64 = 0.05;

/// Where a place shows the box: how far it is moved, m to the east and north, and how much
/// of its clouds are there, 0 to 1.
pub(super) type Patches = [([f64; 2], f64); 6];

pub(super) struct Quilt {
    /// How much of the clouds in the box a part of the land has, 0 to 1, and beyond 1 how
    /// much of as many others between them.
    much: Vec<f32>,
    /// Packed copy for a single upload of the entire map.
    texels: Vec<f16>,
    texture: Texture,
    pub view: TextureView,
    /// Where the eye was when the map was new, and the cover of that weather.
    made: Option<([f64; 3], f64)>,
    next: usize,
    /// The way of the borders for each m of height, m, and the height over the land where they
    /// are for any sun.
    leans: [f64; 2],
    middle: f64,
}

impl Quilt {
    pub fn new(device: &Device) -> Self {
        let texture = map(device, CELLS as u32);
        Self {
            much: vec![1.; CELLS * CELLS],
            texels: Vec::new(),
            view: texture.create_view(&Default::default()),
            texture,
            made: None,
            next: 0,
            leans: [0.; 2],
            middle: 0.,
        }
    }
    /// For an eye at a place in the pattern of the clouds, so `high` over the land, and a sun to
    /// the east, north and up.
    /// Far away the clouds are those of the `planet`. Pictures that are the same each time
    /// `wait` for all of the map.
    pub fn follow(
        &mut self,
        gpu: &Gpu,
        sky: &crate::Skylight,
        (eye, high): ([f64; 2], f64),
        sun: [f64; 3],
        wait: bool,
    ) {
        let clouds = &sky.clouds;
        let planet = sky.shroud.as_ref();
        self.light(clouds, sun);
        let here = [eye[0], eye[1], high];
        let same = self.made.is_some_and(|(at, cover)| {
            let [x, y, z] = [0, 1, 2].map(|k| at[k] - here[k]);
            x.hypot(y).hypot(z) < JUMP && (cover - clouds.cover).abs() < OTHER
        });
        let rows = if same && !wait { ROWS } else { CELLS };
        // A complete turn leaves the cursor where it was, even when a jump
        // interrupts a partial sweep. Each worker owns whole rows.
        let fill = |j, row: &mut [f32]| Self::row(clouds, (eye, high), planet, j, row);
        if rows == CELLS && sky.look.parallel {
            self.texels.resize(self.much.len(), f16::ZERO);
            self.much
                .par_chunks_mut(CELLS)
                .zip(self.texels.par_chunks_mut(CELLS))
                .enumerate()
                .with_min_len(CELLS / 8)
                .for_each(|(j, (row, packed))| {
                    fill(j, row);
                    for (to, &v) in packed.iter_mut().zip(row.iter()) {
                        *to = f16::from_f32(v);
                    }
                });
            self.write(gpu, 0, &self.texels);
        } else {
            if !sky.look.parallel {
                self.texels = Vec::new();
            }
            for _ in 0..rows {
                let j = self.next;
                let row = &mut self.much[j * CELLS..][..CELLS];
                fill(j, row);
                let texels: [f16; CELLS] = std::array::from_fn(|i| f16::from_f32(row[i]));
                self.write(gpu, j, &texels);
                self.next = (j + 1) % CELLS;
            }
        }
        if !same || self.next == 0 {
            self.made = Some((here, clouds.cover));
        }
    }
    pub fn light(&mut self, clouds: &Clouds, sun: [f64; 3]) {
        let lean = [0, 1].map(|k| sun[k] / sun[2].max(0.01));
        let by = lean[0].hypot(lean[1]);
        self.leans = lean.map(|l| l * (LEANS / by.max(LEANS)));
        self.middle = clouds.base + MIDDLE;
    }
    fn row(
        clouds: &Clouds,
        (eye, high): ([f64; 2], f64),
        planet: Option<&Shrouding>,
        j: usize,
        row: &mut [f32],
    ) {
        let [sine, cosine] = clouds.north();
        // The map repeats itself, and each cell stands for the nearest place that has it.
        let near = |k: usize, eye: f64| {
            let at = (k as f64 + 0.5) * CELL;
            let wide = CELLS as f64 * CELL;
            at + wide * ((eye - at) / wide).round()
        };
        let north = near(j, eye[1]);
        for (i, much) in row.iter_mut().enumerate() {
            let at = [near(i, eye[0]), north];
            // Somebody high above is far from all of them.
            let far = (at[0] - eye[0]).hypot(at[1] - eye[1]).hypot(2. * high);
            let there = planet.map(|planet| {
                let [east, north] = [0, 1].map(|k| at[k] - eye[k]);
                planet.cover([north * sine - east * cosine, east * sine + north * cosine])
            });
            *much = clouds.at_large(at, far, there) as f32;
        }
    }
    fn write(&self, gpu: &Gpu, j: usize, texels: &[f16]) {
        let mut to = self.texture.as_image_copy();
        to.origin.y = j as u32;
        let size = Extent3d {
            width: CELLS as u32,
            height: (texels.len() / CELLS) as u32,
            depth_or_array_layers: 1,
        };
        let layout = TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(2 * CELLS as u32),
            rows_per_image: None,
        };
        gpu.queue
            .write_texture(to, bytemuck::cast_slice(texels), layout, size);
    }
    /// What `Frame::deck` has of it from its 13th on, for an eye at a place in the pattern.
    pub fn block(&self, eye: [f64; 2]) -> [Vec4; 3] {
        let at = lattice(eye);
        let first = at.map(f64::floor);
        let [s, t] = [0, 1].map(|k| (at[k] - first[k]) as f32);
        // Whole numbers that a single number still has exactly.
        let [i, j] = first.map(|v| v.rem_euclid(65_536.) as f32);
        let wide = CELLS as f64 * CELL;
        let [x, y] = eye.map(|v| (v / wide).rem_euclid(1.) as f32);
        let [east, north] = self.leans.map(|v| v as f32);
        [
            Vec4::new(s, t, i, j),
            Vec4::new(east, north, self.middle as f32, (1. / SIDE) as f32),
            Vec4::new(x, y, (1. / wide) as f32, (2. * SEAM / SIDE) as f32),
        ]
    }
    /// The parts of the box that show at a place in the pattern, so `high` over the land.
    pub fn at(&self, place: [f64; 2], high: f64, store: Option<&super::store::Store>) -> Patches {
        let up = self.middle - high;
        let place = [0, 1].map(|k| place[k] + self.leans[k] * up);
        let much = store.map_or_else(|| f64::from(self.much(place)), |s| s.fields.at(place));
        let mut all = [([0.; 2], 0.); 6];
        for (k, (hexagon, share)) in hexagons(lattice(place)).into_iter().enumerate() {
            let shift = match store {
                Some(s) => region(hexagon, place, s.phase, self.leans),
                None => shifts(hexagon),
            };
            all[2 * k] = (shift, share * much.min(1.));
            let other = [shift[0] + OTHERS[0], shift[1] + OTHERS[1]];
            all[2 * k + 1] = (other, share * (much - 1.).max(0.));
        }
        all
    }
    fn much(&self, place: [f64; 2]) -> f32 {
        super::flat(&self.much, CELLS, place.map(|v| v / CELL - 0.5)) as f32
    }
    /// How something is moved that acts on the box from a place in the pattern.
    pub fn shift(&self, place: [f64; 2], high: f64) -> [f64; 2] {
        let up = self.middle - high;
        let place = [0, 1].map(|k| place[k] + self.leans[k] * up);
        let best = hexagons(lattice(place))
            .into_iter()
            .fold(([0; 2], -1.), |a, b| if b.1 > a.1 { b } else { a });
        shifts(best.0)
    }
}

/// The same numbers for an eye that is some metres to the east and north of there.
pub(super) fn moved(block: &mut [Vec4], way: Vec2) {
    let [s, t] = lattice(way.as_dvec2().to_array()).map(|v| v as f32);
    block[0] += Vec4::new(s, t, 0., 0.);
    block[2] += (way * block[2].z.abs()).extend(0.).extend(0.);
}

/// How the other clouds between those of the box are moved, m.
const OTHERS: [f64; 2] = [4700., 7900.];

/// Which hexagons are around an eye. For each place in the box they tell where the nearest
/// one is that shows it.
pub(super) struct Nearby {
    eye: [f64; 2],
    all: Vec<([i64; 2], [f64; 2])>,
}
impl Nearby {
    pub fn new(eye: [f64; 2]) -> Self {
        let [i, j] = lattice(eye).map(|v| v.round() as i64);
        let around = (-2..=2).flat_map(|b| (-2..=2).map(move |a| [i + a, j + b]));
        Self {
            eye,
            all: around.map(|one| (one, shifts(one))).collect(),
        }
    }
    pub fn place(&self, at: [f64; 2], wide: f64) -> [f64; 2] {
        let far = |p: [f64; 2]| (p[0] - self.eye[0]).hypot(p[1] - self.eye[1]);
        let mut best = (f64::INFINITY, at);
        for (one, shift) in &self.all {
            let center = [
                (one[0] as f64 + 0.5 * one[1] as f64) * SIDE,
                0.5 * 3f64.sqrt() * one[1] as f64 * SIDE,
            ];
            let copy = [0, 1].map(|k| {
                let at = at[k] - shift[k];
                at + wide * ((center[k] - at) / wide).round()
            });
            let there = hexagons(lattice(copy))
                .into_iter()
                .any(|(hexagon, share)| hexagon == *one && share > 0.5);
            // One that shows it nowhere near is better than none.
            let far = far(copy) + if there { 0. } else { 1e6 };
            if far < best.0 {
                best = (far, copy);
            }
        }
        best.1
    }
}

/// A place in steps along two sides of a triangle of neighbours.
fn lattice([x, y]: [f64; 2]) -> [f64; 2] {
    let up = y / 3f64.sqrt();
    [(x - up) / SIDE, 2. * up / SIDE]
}
/// The three hexagons next to a place, and how much each of them shows there.
fn hexagons(at: [f64; 2]) -> [([i64; 2], f64); 3] {
    let low = at.map(f64::floor);
    let [s, t] = [0, 1].map(|k| at[k] - low[k]);
    let near = if s + t < 1. {
        [([0, 0], 1. - s - t), ([1, 0], s), ([0, 1], t)]
    } else {
        [([1, 1], s + t - 1.), ([0, 1], 1. - s), ([1, 0], 1. - t)]
    };
    let seam = 2. * SEAM / SIDE;
    std::array::from_fn(|k| {
        let ([i, j], here) = near[k];
        let other = near[(k + 1) % 3].1.max(near[(k + 2) % 3].1);
        let share = (((here - other) / seam + 1.) / 1.75).clamp(0., 1.);
        let share = share * share * (3. - 2. * share);
        ([low[0] as i64 + i, low[1] as i64 + j], share)
    })
}
/// Two independent numbers per region (pcg2d of Jarzynski and Olano 2020).
/// The high halves move the volume, the low halves set the scale and turn.
fn phase([i, j]: [i64; 2]) -> [u32; 2] {
    const BY: u32 = 1_664_525;
    let stir = |v: u32| v.wrapping_mul(BY).wrapping_add(1_013_904_223);
    let [mut x, mut y] = [i, j].map(|v| stir(v.rem_euclid(65_536) as u32));
    for _ in 0..2 {
        x = x.wrapping_add(y.wrapping_mul(BY));
        y = y.wrapping_add(x.wrapping_mul(BY));
        x ^= x >> 16;
        y ^= y >> 16;
    }
    [x, y]
}

fn shifts(hexagon: [i64; 2]) -> [f64; 2] {
    phase(hexagon).map(|v| f64::from(v >> 16) / 65_536. * SHIFTED)
}

pub(super) fn salt(seed: u32) -> [i64; 2] {
    [seed & 65535, seed >> 16].map(i64::from)
}

/// Scale and turn about the centre, on the plane normal to the vertical at
/// cloud base. All points along a sunlight ray use the same displacement.
/// Ease it near sunset, when a small change there would tip a tower far over.
fn region([i, j]: [i64; 2], place: [f64; 2], seed: u32, lean: [f64; 2]) -> [f64; 2] {
    let [a, b] = salt(seed);
    let hash = phase([i + a, j + b]);
    let [u, v] = hash.map(|x| f64::from(x & 65535) / 65536.);
    let [x, y] = [
        place[0] - (i as f64 + 0.5 * j as f64) * SIDE,
        place[1] - 0.5 * 3f64.sqrt() * j as f64 * SIDE,
    ];
    let ease = 1. / (1. + 0.70 * (lean[0] * lean[0] + lean[1] * lean[1]));
    let scale = (0.42 - 0.88 * u * u) * ease;
    let turn = (v - 0.5) * 0.60 * ease;
    let [east, north] = hash.map(|x| f64::from(x >> 16) / 65536. * SHIFTED);
    [east + scale * x - turn * y, north + scale * y + turn * x]
}
/// As wide as the box is at least, so that each part of it has its turn, m.
const SHIFTED: f64 = 12_800.;

fn map(device: &Device, side: u32) -> Texture {
    device.create_texture(&TextureDescriptor {
        label: Some("Clouds at large"),
        size: Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::R16Float,
        usage: TextureUsages::COPY_DST | TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_jump_mid_sweep_gives_the_same_map_on_one_core_and_many() {
        let instance = Instance::new(InstanceDescriptor {
            backends: Backends::NOOP,
            backend_options: BackendOptions {
                noop: NoopBackendOptions::enabled(),
                ..Default::default()
            },
            ..InstanceDescriptor::new_without_display_handle()
        });
        let gpu = Gpu::new(&instance, None).unwrap();
        let mut serial = Quilt::new(&gpu.device);
        let mut parallel = Quilt::new(&gpu.device);
        let mut sky = crate::Skylight {
            changes: None,
            day: None,
            clouds: Clouds::by_hand(&Default::default(), 112., 0.4, 1000., 0., 285.),
            pace: 1.,
            blows: vec![],
            habit: Default::default(),
            look: Default::default(),
            snow: 0.,
            shroud: None,
            eye: Default::default(),
            time: 0.,
        };
        let sun = [0., 0.6, 0.8];
        for (x, wait, next) in [
            (0., false, 0),
            (1., false, ROWS),
            (-2. * JUMP, false, ROWS),
            (-2. * JUMP, true, ROWS),
            (-2. * JUMP, false, 2 * ROWS),
        ] {
            let eye = ([x, -7000.], 100.);
            sky.clouds.pattern.drift([1., 2.], 0.25);
            sky.look.parallel = false;
            serial.follow(&gpu, &sky, eye, sun, wait);
            sky.look.parallel = true;
            parallel.follow(&gpu, &sky, eye, sun, wait);
            assert_eq!(parallel.next, next);
            assert_eq!(parallel.made, serial.made);
            assert!(parallel.much == serial.much);
            assert!(serial.texels.is_empty());
            if wait {
                assert!(
                    serial
                        .much
                        .iter()
                        .zip(&parallel.texels)
                        .all(|(&v, &t)| f16::from_f32(v) == t)
                );
            }
        }
        sky.look.parallel = false;
        parallel.follow(&gpu, &sky, ([-2. * JUMP, -7000.], 100.), sun, false);
        assert_eq!(parallel.texels.capacity(), 0);
        gpu.queue.submit([]);
        gpu.wait().unwrap();
    }

    /// Wherever somebody stands there are about as many clouds as in the box, whether it is
    /// the middle of a hexagon or a border.
    #[test]
    fn there_are_clouds_on_every_border() {
        let mut least = f64::INFINITY;
        for k in 0..40_000 {
            let place = [f64::from(k % 200) * 173., f64::from(k / 200) * 191.];
            let shares = hexagons(lattice(place)).map(|h| h.1);
            let sum = shares.iter().sum::<f64>();
            assert!((0.55..1.9).contains(&sum), "{place:?}: {shares:?}");
            least = least.min(shares.into_iter().fold(0., f64::max));
        }
        assert!(least > 0.55, "{least}");
    }
    #[test]
    fn neighbours_show_other_clouds() {
        for i in -20..20 {
            for j in -20..20 {
                let [x, y] = shifts([i, j]);
                for one in [[i + 1, j], [i, j + 1], [i + 1, j - 1]] {
                    let [a, b] = shifts(one);
                    let apart = [x - a, y - b].map(|d| (d / SHIFTED - (d / SHIFTED).round()).abs());
                    assert!(apart[0].max(apart[1]) > 1e-3, "{i} {j} and {one:?}");
                }
            }
        }
    }
    #[test]
    fn regions_have_their_own_phase_and_size() {
        let mut large = 0;
        let mut small = 0;
        for i in -100..100 {
            let at = [i as f64 * SIDE, 0.];
            let read = |p, seed| region([i, 0], p, seed, [0.; 2]);
            let a = read(at, 42);
            assert_ne!(a, read(at, 43));
            let b = read([at[0] + 100., 0.], 42);
            let scale = (100. + b[0] - a[0]).hypot(b[1] - a[1]) / 100.;
            large += usize::from(scale < 0.7);
            small += usize::from(scale > 1.25);
            let next = region([i + 1, 0], [at[0] + SHIFTED, 0.], 42, [0.; 2]);
            assert_ne!(a, next);
        }
        assert!(
            large > 10 && small > large * 2,
            "{large} large and {small} small"
        );
    }

    /// What the land gives to a cell of the box comes from where that cell is to be seen.
    #[test]
    fn a_cell_knows_the_land_below_it() {
        let eye = [31_000., -8_000.];
        let nearby = Nearby::new(eye);
        let mut seen = 0;
        for k in 0..1000 {
            let at = [f64::from(k % 40) * 320., f64::from(k / 40) * 512.];
            let place = nearby.place(at, SHIFTED);
            let back = hexagons(lattice(place)).into_iter().any(|(one, share)| {
                let shift = shifts(one);
                let off = [0, 1].map(|k| (place[k] + shift[k] - at[k]) / SHIFTED);
                share > 0.5 && off.iter().all(|o| (o - o.round()).abs() < 1e-9)
            });
            seen += usize::from(back);
        }
        assert!(seen > 990, "{seen} of 1000");
    }
}
