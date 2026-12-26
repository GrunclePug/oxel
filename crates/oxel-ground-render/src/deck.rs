//! Clouds over the land, as one even layer at their base, where the weather has
//! them: those that shade a place and rain on it are those in the picture. A thread
//! reads them into three maps around the eye, each four times as wide as the one
//! before. The maps drift with the wind, and new ones fade in when the eye nears
//! their edge or the clouds have changed. The sky and the light on every surface read
//! the same maps, see `deck.wgsl`.
use crate::{
    frame::Frame,
    gpu::Gpu,
    skylight::{Skylight, ease},
};
use glam::{DVec4, Vec2, Vec4};
use oxel_ground::{Location, sky::outlook::Clouds};
use std::sync::mpsc::{Receiver, Sender, channel};
use wgpu::*;

const SIDE: usize = 256;
/// Half the width of each map, m.
const HALF: [f64; MAPS] = [4e3, 16e3, 64e3];
const MAPS: usize = 3;
/// Waves that each can show: 500 m, 500 m and 2 km are the smallest.
const WAVES: [usize; MAPS] = [8, 8, 6];
/// From this many waves on a map is worth it.
const FROM: [usize; MAPS] = [7, 4, 0];
/// Seconds in which new maps fade in.
const FADES: f64 = 1.;
/// Change of cover, and s of the sky, after which old maps will not do.
const OTHER: f64 = 0.03;
const AGES: f64 = 240.;
/// The light of the whole sky depends on the clouds far around. As many of their waves
/// count for it, down to 16 km.
const BROAD: usize = 3;
/// They have no top yet. Whoever is less than this above their base still has them
/// overhead, and from the second height on they are gone, m.
const TOPS: [f64; 2] = [600., 1000.];

/// What the clouds do to the light.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Over {
    /// Share of the sky that they cover, and of the land around that is in their shade.
    pub cover: f64,
    /// Share of the sunlight that gets past them to the eye.
    pub lit: f64,
}
impl Default for Over {
    fn default() -> Self {
        Self { cover: 0., lit: 1. }
    }
}

struct Wish {
    clouds: Clouds,
    /// Middle of the maps, m east and north in the pattern.
    middle: [f64; 2],
    waves: usize,
}
impl Wish {
    /// Whether these clouds are too different from those of its maps, by so many
    /// shares of the sky and seconds.
    fn differs(&self, clouds: &Clouds, waves: usize, [cover, age]: [f64; 2]) -> bool {
        self.waves != waves
            || (self.clouds.cover - clouds.cover).abs() > cover
            || (self.clouds.pattern.age() - clouds.pattern.age()).abs() > age
    }
}
struct Made {
    wish: Wish,
    /// Share of the sky that is covered there, and how thick the cloud is.
    maps: [Vec<[u8; 2]>; MAPS],
}
impl Made {
    fn new(wish: Wish) -> Self {
        let maps = std::array::from_fn(|m| {
            if wish.waves < FROM[m] {
                return Vec::new();
            }
            let along = |k: usize| ((k as f64 + 0.5) / SIDE as f64 * 2. - 1.) * HALF[m];
            let read = |i: usize| {
                let at = [
                    wish.middle[0] + along(i % SIDE),
                    wish.middle[1] + along(i / SIDE),
                ];
                wish.clouds
                    .read(at, WAVES[m].min(wish.waves))
                    .map(|v| (v * 255.).round() as u8)
            };
            (0..SIDE * SIDE).map(read).collect()
        });
        Self { wish, maps }
    }
}
/// Maps on the graphics card.
struct Shown {
    wish: Wish,
    /// Since when they fade in.
    since: f64,
}

pub(crate) struct Deck {
    maker: Sender<Wish>,
    made: Receiver<Made>,
    texture: Texture,
    /// Two sets of maps, and which of them is the newer one.
    sets: [Option<Shown>; 2],
    newer: usize,
    waits: bool,
    /// For the shaders, and for which eye.
    now: Option<([Vec4; 8], Location)>,
    pub over: Over,
}
impl Deck {
    pub fn new(gpu: &Gpu) -> Self {
        let (maker, wishes) = channel::<Wish>();
        let (out, made) = channel();
        std::thread::spawn(move || {
            for wish in wishes {
                if out.send(Made::new(wish)).is_err() {
                    return;
                }
            }
        });
        let size = Extent3d {
            width: SIDE as u32,
            height: SIDE as u32,
            depth_or_array_layers: 2 * MAPS as u32,
        };
        Self {
            maker,
            made,
            texture: texture(&gpu.device, size),
            sets: [None, None],
            newer: 0,
            waits: false,
            now: None,
            over: Over::default(),
        }
    }
    pub fn view(&self) -> TextureView {
        self.texture.create_view(&TextureViewDescriptor {
            dimension: Some(TextureViewDimension::D2Array),
            ..Default::default()
        })
    }
    /// The clouds of a moment, and the sun towards `sun` in the axes of the picture.
    pub fn update(&mut self, gpu: &Gpu, s: &Skylight, sun: [f64; 3], wait: bool) {
        let clouds = &s.clouds;
        let high = clouds.base - s.eye.local[1];
        let under = 1. - ease(-high, TOPS);
        if under == 0. {
            (self.now, self.over) = (None, Over::default());
            return;
        }
        let here = clouds.within(s.eye);
        // Weather by hand and a sky that passes have clouds of their own, each on its way.
        // Nothing leads from one to the other.
        let ours = |wish: &Wish| wish.clouds.pattern.largest() == clouds.pattern.largest();
        for set in &mut self.sets {
            set.take_if(|set| !ours(&set.wish));
        }
        // A map of nothing holds everywhere.
        let empty = |wish: &Wish| wish.clouds.cover.max(clouds.cover) <= 0.;
        let old = self.sets[self.newer]
            .as_ref()
            .is_none_or(|Shown { wish, .. }| {
                let finest = (0..MAPS).find(|m| s.waves >= FROM[*m]).unwrap_or(MAPS - 1);
                let far = |k: usize| (here[k] - wish.middle[k]).abs() > HALF[finest] / 6.;
                !empty(wish) && (far(0) || far(1) || wish.differs(clouds, s.waves, [OTHER, AGES]))
            });
        // While one set fades in there is no room for another.
        let fades = |set: &Shown| ((s.time - set.since) / FADES).clamp(0., 1.);
        let free = self.sets[self.newer]
            .as_ref()
            .is_none_or(|set| fades(set) >= 1. || s.time < set.since);
        if old && free && !self.waits {
            // Ahead of the eye, as far as it comes until the maps are there.
            let _ = self.maker.send(Wish {
                clouds: clouds.clone(),
                middle: here,
                waves: s.waves,
            });
            self.waits = true;
        }
        let made = if self.waits && wait {
            self.made.recv().ok()
        } else {
            self.made.try_recv().ok()
        };
        self.waits &= made.is_none();
        if let Some(Made { wish, maps }) = made.filter(|made| ours(&made.wish)) {
            // The same clouds around another place. While time stands still nothing
            // fades, and somebody may look around.
            let same = self.sets[self.newer]
                .as_ref()
                .is_some_and(|set| !set.wish.differs(&wish.clouds, wish.waves, [0.; 2]));
            self.newer ^= 1;
            for (m, map) in maps.iter().enumerate().filter(|(_, map)| !map.is_empty()) {
                let to = TexelCopyTextureInfo {
                    origin: Origin3d {
                        x: 0,
                        y: 0,
                        z: (self.newer * MAPS + m) as u32,
                    },
                    ..self.texture.as_image_copy()
                };
                let layout = TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(2 * SIDE as u32),
                    rows_per_image: Some(SIDE as u32),
                };
                let size = Extent3d {
                    width: SIDE as u32,
                    height: SIDE as u32,
                    depth_or_array_layers: 1,
                };
                gpu.queue
                    .write_texture(to, bytemuck::cast_slice(map), layout, size);
            }
            let first = self.sets.iter().all(Option::is_none);
            self.sets[self.newer] = Some(Shown {
                wish,
                since: if first || same {
                    s.time - FADES
                } else {
                    s.time
                },
            });
        }
        let share = self.sets[self.newer]
            .as_ref()
            .map_or(0., |set| if s.time < set.since { 1. } else { fades(set) });
        let share = ease(share, [0., 1.]);
        let mut all = [Vec4::ZERO; 8];
        let [mut mean, mut cover, mut dark] = [0.; 3];
        // As much of the clouds as covers this share of the sky.
        let mut add = |share: f64, covers: f64| {
            let mut clouds = clouds.clone();
            clouds.cover = covers;
            mean += share * covers;
            cover += share * clouds.over(s.eye, s.waves.min(BROAD));
            dark += share * clouds.hides(s.eye, sun, s.waves);
        };
        for (k, set) in self.sets.iter().enumerate() {
            let share = if k == self.newer { share } else { 1. - share };
            let Some(Shown { wish, .. }) = set.as_ref().filter(|_| share > 0.) else {
                // Without maps they are one even veil.
                add(share, clouds.cover);
                continue;
            };
            add(share, wish.clouds.cover);
            for m in (0..MAPS).filter(|m| wish.waves >= FROM[*m]) {
                let [u, v] =
                    [0, 1].map(|k| ((here[k] - wish.middle[k]) / (2. * HALF[m]) + 0.5) as f32);
                all[k * MAPS + m] = Vec4::new(u, v, (0.5 / HALF[m]) as f32, share as f32);
            }
        }
        let [sine, cosine] = clouds.north();
        all[6] = DVec4::new(0., sine, cosine, mean).as_vec4();
        self.over = Over {
            cover: under * cover.clamp(0., 1.),
            lit: 1. - under * dark.clamp(0., 1.),
        };
        all[7] = DVec4::new(if mean > 0. { under } else { 0. }, self.over.lit, high, 0.).as_vec4();
        self.now = Some((all, s.eye));
    }
    /// For a picture from `eye`, which a lens may have lifted out of the ground.
    pub fn describe(&self, frame: &mut Frame, eye: Location) {
        let Some((mut now, asked)) = self.now else {
            return;
        };
        let [x, y, z] = eye.relative_to(asked).map(|v| v as f32);
        let [_, sine, cosine, _] = now[6].to_array();
        // East and north, see `Site::compass`.
        let way = Vec2::new(z * sine - x * cosine, x * sine + z * cosine);
        for map in &mut now[..2 * MAPS] {
            let by = way * map.z;
            *map += Vec4::new(by.x, by.y, 0., 0.);
        }
        now[7].z -= y;
        // Fog has no base. Clouds that low would be one.
        now[6].x = now[7].z.max(60.);
        frame.deck = now;
    }
}
/// One empty texel for pictures without such a sky.
pub(crate) fn nothing(device: &Device) -> TextureView {
    let size = Extent3d {
        width: 1,
        height: 1,
        depth_or_array_layers: 1,
    };
    texture(device, size).create_view(&TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..Default::default()
    })
}
fn texture(device: &Device, size: Extent3d) -> Texture {
    device.create_texture(&TextureDescriptor {
        label: Some("Clouds over the land"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::Rg8Unorm,
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        view_formats: &[],
    })
}
