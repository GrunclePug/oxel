//! The light of a sky that moves on: from noon over dusk to night, in clear air,
//! haze and fog, and under clouds.
//!
//! [`oxel_ground::sky::Paint`] knows how bright such a sky is, but it takes 50 ms to
//! begin and 20 us for each direction. So a thread fills tables for some heights
//! of the sun, and a frame lies between two of them. New air comes in the same way
//! and fades in. A frame never waits, unless somebody wants the same pictures each
//! time.
use super::{
    column,
    daylight::{Conditions, WHITE, again, disc, dulls, luma, overhead, used, veils},
    deck::{CloudLook, Over},
    gpu::Gpu,
    irradiance::{self, AREA, LUMA, Moments, SIZE, tinted},
    shroud::Shrouding,
};
use glam::{DVec3, Vec3, Vec4, Vec4Swizzles};
use half::f16;
use oxel_ground::{
    Location,
    sky::{
        Paint, Veil,
        billows::{Blow, Habit},
        outlook::Clouds,
    },
};
use std::{
    f64::consts::PI,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc::{Sender, channel},
    },
};
use wgpu::*;

/// The sky over the eye in one frame, for
/// [`Renderer::follow`](crate::Renderer::follow).
#[derive(Clone, Debug)]
pub struct Skylight {
    /// A sun that moves on. Without it the light is that of
    /// [`Renderer::set_sun`](crate::Renderer::set_sun).
    pub day: Option<Day>,
    /// The clouds, how many seconds of the sky pass in one in front of the screen, and
    /// whatever blows at them, see [`Blow`](oxel_ground::sky::billows::Blow).
    pub clouds: Clouds,
    pub pace: f64,
    pub blows: Vec<Blow>,
    /// Changes from the last tick of this world, shared by every eye.
    pub changes: Option<Arc<oxel_ground::sky::billows::bricks::Changes>>,
    /// How they grow, and how they are drawn.
    pub habit: Habit,
    pub look: CloudLook,
    /// Share of the land around that is white. Snow lights the clouds, and they light it.
    pub snow: f64,
    /// The clouds of the whole planet, for an eye that sees far.
    pub shroud: Option<Shrouding>,
    pub eye: Location,
    /// Any clock in seconds, by which new air and new clouds fade in.
    pub time: f64,
}
/// What the air does to the light of a sun.
#[derive(Clone, Copy, Debug)]
pub struct Day {
    /// As a [`Moment`](oxel_ground::sky::place::Moment) of a sky has it.
    pub veil: Veil,
    /// Towards the sun in the axes of the picture, of length one. It counts after
    /// it has set, too.
    pub sun: [f64; 3],
}

/// Directions in a table of the sky, by their angle to the sun and their height
/// over the horizon, as in `sky_above` in `light.wgsl`.
const WIDTH: usize = 96;
const HEIGHT: usize = 48;
/// Heights of the sun that have tables: those whose sine has a root that is a
/// multiple of `EVERY`, with the sign of the sine. The lowest is 11.7 degrees below
/// the horizon, where the night has the sky to itself.
const KEYS: usize = 30;
const EVERY: f64 = 0.05;
const LOWEST: f64 = -0.45;
/// Seconds in which new air fades in, and how much other it has to be.
const FADES: f64 = 3.;
const OTHER: f64 = 0.04;
/// Stars and glowing air on level ground without a Moon, 0.002 lux as a share of the
/// sunlight above the air (`oxel_ground::sky::light::dusk`), and their colour.
const NIGHT: f64 = 1.5e-8;
/// Clouds have their sunlight as it is so high up, m.
const ALOFT: f64 = 2500.;
const NIGHTS: DVec3 = DVec3::new(0.78, 0.97, 1.3);
/// An eye gets used to the colour of the light, too, up to this part of the way, as
/// it falls from the first to the second of these powers of ten. Else snow in the blue
/// hour would look painted.
const TINTS: f64 = 0.25;
const TINTED: [f64; 2] = [0., -3.];
/// Over the same way the rods of the eye join in. They see blue-green best, so a blue hour
/// is less violet than its light (Kirk and O'Brien 2011).
const RODS: DVec3 = DVec3::new(0.88, 1.1, 1.);
/// `oxel_ground::sky::light::COLOURS` are single waves. Ozone catches most around
/// 600 nm, so in the bands of a screen, 600 to 650, 510 to 570 and 440 to 480 nm,
/// this much more of it than there (means of Serdyuchenko and others 2014). It is
/// what makes a dusk blue.
const BANDS: [f64; 3] = [3.1, 0.83, 3.8];
/// Hills stand before the lowest few degrees of the sky, as the sine of their
/// height. After sunset most of the glow is down there.
const HILLS: f64 = 0.07;
/// Late in the dusk a thin glow in the west is hundreds of times brighter than the
/// rest of the sky. An eye that is used to the dark sees no colour by it any more, so
/// it ends at about this many times the mean of the sky, from the first on to the
/// second depth of the sun. By eye, too.
const GLOWS: f64 = 12.;
const DEEP: [f64; 2] = [0.02, 0.12];
/// Place of a sun among the tables.
fn place(sine: f64) -> f64 {
    ((sine.signum() * sine.abs().sqrt() - LOWEST) / EVERY).clamp(0., (KEYS - 1) as f64)
}
fn sine(key: usize) -> f64 {
    let root = LOWEST + EVERY * key as f64;
    root * root.abs()
}
pub(super) fn ease(x: f64, [low, high]: [f64; 2]) -> f64 {
    let t = ((x - low) / (high - low)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// A clear sky with the sun at one height over +Z.
struct Key {
    sky: Vec<Vec3>,
    moments: Vec<Moments>,
    /// Light of the sky on level ground, and on vertical faces towards and away from the sun.
    level: DVec3,
    plus: DVec3,
    minus: DVec3,
    all: f64,
}
impl Key {
    fn new(paint: &Paint, sun: f64) -> Self {
        let across = (1. - sun * sun).max(1e-12).sqrt();
        let above = column::above();
        let mut sky: Vec<Vec3> = (0..WIDTH * HEIGHT)
            .map(|i| {
                let [x, y] = [(i % WIDTH, WIDTH), (i / WIDTH, HEIGHT)]
                    .map(|(k, n)| k as f64 / (n - 1) as f64);
                let (up, cos) = (y * y, 1. - 2. * x * x);
                // Only the angles count, so the corners that no direction has go on evenly.
                let look = [0., up, (cos - up * sun) / across];
                (DVec3::from_array(paint.sky(1., look, [0., sun, across])) * above).as_vec3()
            })
            .collect();
        let toward = DVec3::new(0., sun, across);
        let deep = ease(-sun, DEEP) as f32;
        if deep > 0. {
            let level = irradiance::level(|way| read(&sky, way.y, way.dot(toward)).as_dvec3());
            let most = (GLOWS / PI * luma(level)) as f32;
            for light in &mut sky {
                *light /= 1. + deep * light.dot(LUMA) / most;
            }
        }
        let radiance = |up: f64, cos: f64| read(&sky, up.max(HILLS), cos).as_dvec3();
        let [level, plus, minus] =
            irradiance::sides([0., 1.], |way| radiance(way.y, way.dot(toward)));
        let ground = level + DVec3::from_array(paint.sun(0., sun)) * above * sun.max(0.);
        let moments = irradiance::moments(ground, |way| radiance(way.y, way.dot(toward)));
        Self {
            sky,
            moments,
            level,
            plus,
            minus,
            all: luma(ground),
        }
    }
}
/// Between four numbers of a table of the sky.
fn read(sky: &[Vec3], up: f64, cos: f64) -> Vec3 {
    let at = [
        (0.5 * (1. - cos)).clamp(0., 1.).sqrt() * (WIDTH - 1) as f64,
        up.clamp(0., 1.).sqrt() * (HEIGHT - 1) as f64,
    ];
    let [i, j] = [
        (at[0] as usize).min(WIDTH - 2),
        (at[1] as usize).min(HEIGHT - 2),
    ];
    let [s, t] = [at[0] - i as f64, at[1] - j as f64].map(|v| v as f32);
    let row = |j: usize| sky[j * WIDTH + i].lerp(sky[j * WIDTH + i + 1], s);
    row(j).lerp(row(j + 1), t)
}

/// Air of one kind, with a table for each height of the sun that somebody saw.
struct Shade {
    veil: Veil,
    paint: OnceLock<Paint>,
    keys: [OnceLock<Key>; KEYS],
    asked: [AtomicBool; KEYS],
}
impl Shade {
    fn new(mut veil: Veil) -> Arc<Self> {
        veil.ozone = std::array::from_fn(|c| veil.ozone[c] * BANDS[c]);
        Arc::new(Self {
            veil,
            paint: OnceLock::new(),
            keys: std::array::from_fn(|_| OnceLock::new()),
            asked: std::array::from_fn(|_| AtomicBool::new(false)),
        })
    }
    fn paint(&self) -> &Paint {
        self.paint.get_or_init(|| Paint::new(&self.veil))
    }
    fn key(&self, i: usize) -> &Key {
        self.keys[i].get_or_init(|| Key::new(self.paint(), sine(i)))
    }
    /// Whether that sun is in the tables. The thread gets to hear of it, and of
    /// those that come next.
    fn ready(self: &Arc<Self>, i: usize, maker: &Sender<(Arc<Self>, usize)>, wait: bool) -> bool {
        for k in [i, i + 1, (i + 2).min(KEYS - 1), i.saturating_sub(1)] {
            if wait && (k == i || k == i + 1) {
                self.key(k);
            } else if !wait && !self.asked[k].swap(true, Ordering::Relaxed) {
                // It ends with the program.
                let _ = maker.send((self.clone(), k));
            }
        }
        self.keys[i].get().is_some() && self.keys[i + 1].get().is_some()
    }
    /// Shares of the tables below and above this sun. The light after sunset falls
    /// by equal parts, not by equal steps.
    fn shares(&self, i: usize, part: f64) -> [f64; 2] {
        let [a, b] = [i, i + 1].map(|k| self.key(k).all.max(NIGHT));
        let s = if (b / a - 1.).abs() < 1e-3 {
            part
        } else {
            (a * (b / a).powf(part) - a) / (b - a)
        };
        [1. - s, s]
    }
    fn differs(&self, veil: &Veil) -> bool {
        let catches = |veil: &Veil| {
            veil.layers
                .map(|l| l.catches[1] * l.thins)
                .iter()
                .sum::<f64>()
        };
        let near = |veil: &Veil| veil.haze()[1];
        [catches, near]
            .iter()
            .any(|of| (of(&self.veil) / of(veil).max(1e-12) - 1.).abs() > OTHER)
    }
}

/// What the textures hold: tables by number and share, brightness, direction of the
/// sun and light of the clouds.
type Shown = ([usize; 2], [f64; 9]);

pub(super) struct Moving {
    maker: Sender<(Arc<Shade>, usize)>,
    air: Arc<Shade>,
    /// The air that comes, and since when it fades in.
    next: Option<(Arc<Shade>, Option<f64>)>,
    /// Counts the airs.
    turn: usize,
    /// Below a sky of clouds that lets one unit of light through.
    cloudy: Vec<Moments>,
    shown: Option<Shown>,
    pub light: Option<Conditions>,
    sky: Texture,
    irradiance: Texture,
    /// For the way to the textures.
    mixed: Vec<Moments>,
    texels: Vec<[f16; 4]>,
}
impl Moving {
    pub fn new(gpu: &Gpu, first: &Day) -> Self {
        let (maker, wishes) = channel::<(Arc<Shade>, usize)>();
        std::thread::spawn(move || {
            for (air, key) in wishes {
                // Nobody else has it any more, so nobody waits for it.
                if Arc::strong_count(&air) > 1 {
                    air.key(key);
                }
            }
        });
        let texture = |label, [width, height, layers]: [usize; 3]| {
            gpu.device.create_texture(&TextureDescriptor {
                label: Some(label),
                size: Extent3d {
                    width: width as u32,
                    height: height as u32,
                    depth_or_array_layers: layers as u32,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba16Float,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };
        Self {
            maker,
            air: Shade::new(first.veil),
            next: None,
            turn: 0,
            cloudy: irradiance::moments(DVec3::ONE, |way| DVec3::splat(overcast(way.y))),
            shown: None,
            light: None,
            sky: texture("Radiance of a moving sky", [WIDTH, HEIGHT, 1]),
            irradiance: texture("Irradiance under a moving sky", [SIZE, SIZE, 6]),
            mixed: vec![Default::default(); AREA],
            texels: Vec::with_capacity(6 * AREA),
        }
    }
    /// The textures for the bind group.
    pub fn views(&self) -> [TextureView; 2] {
        let sky = TextureViewDescriptor {
            dimension: Some(TextureViewDimension::D2Array),
            ..Default::default()
        };
        [
            self.sky.create_view(&sky),
            self.irradiance.create_view(&Default::default()),
        ]
    }
    /// Takes over the light of a moment. Without the tables for it the last one
    /// stays a little longer.
    pub fn update(&mut self, gpu: &Gpu, s: &Day, over: Over, time: f64, wait: bool) {
        let at = place(s.sun[1]);
        let i = (at as usize).min(KEYS - 2);
        if self.next.is_none() && self.air.differs(&s.veil) {
            self.next = Some((Shade::new(s.veil), None));
        }
        let mut fade = 0.;
        if let Some((next, since)) = &mut self.next
            && next.ready(i, &self.maker, wait)
        {
            // A new world has a new clock.
            let from = since.filter(|t| *t <= time).unwrap_or(time);
            *since = Some(from);
            fade = ((time - from) / FADES).min(1.);
        }
        if fade >= 1.
            && let Some((next, _)) = self.next.take()
        {
            (self.air, fade) = (next, 0.);
            self.turn += 1;
        }
        if !self.air.ready(i, &self.maker, wait) {
            return;
        }
        let airs = [
            (1. - fade, Some(&self.air)),
            (fade, self.next.as_ref().map(|n| &n.0)),
        ];
        let airs = airs.map(|(share, air)| (share, air.filter(|_| share > 0.)));
        let parts = airs.map(|(share, air)| {
            air.map_or([0.; 2], |a| a.shares(i, at - i as f64).map(|s| s * share))
        });
        let sum = |of: &dyn Fn(&Shade) -> DVec3| -> DVec3 {
            airs.iter()
                .filter_map(|(share, air)| Some(*share * of(air.as_deref()?)))
                .sum()
        };

        // They are in the sun when the land no longer is.
        let aloft = sum(&|a| DVec3::from_array(a.paint().sun(ALOFT, s.sun[1]))) * column::above();
        let night = NIGHT * NIGHTS * column::above();
        let up = s.sun[1].max(0.);
        let beam = sum(&|a| DVec3::from_array(a.paint().sun(0., s.sun[1]))) * column::above();
        let blend_key = |pick: fn(&Key) -> DVec3| -> DVec3 {
            airs.iter()
                .zip(parts)
                .filter_map(|((_, air), part)| {
                    Some(
                        pick(air.as_ref()?.key(i)) * part[0]
                            + pick(air.as_ref()?.key(i + 1)) * part[1],
                    )
                })
                .sum()
        };
        let level = blend_key(|k| k.level);
        let plus = blend_key(|k| k.plus);
        let minus = blend_key(|k| k.minus);
        let veils = veils(over.cover);
        let bare = (level + beam * up + night) * WHITE * dulls(over.cover);
        let around = beam * (up * (1. - veils)) + (level + night).lerp(bare, veils);
        let cloud = bare * again(over, luma(around), luma(bare));
        let diffuse = (level + night).lerp(cloud, veils);
        let [here, paler] = overhead(over, luma(level + night), luma(cloud), luma(diffuse));
        let diffuse = (level + night).lerp(cloud * paler, here);
        let night_side = night * irradiance::overcast_side();
        let cloud_side = cloud * paler * irradiance::overcast_side();
        let sky_dipole = irradiance::dipole(
            diffuse,
            (plus + night_side).lerp(cloud_side, here),
            (minus + night_side).lerp(cloud_side, here),
        );
        let around = beam * (up * (1. - veils)) + diffuse;
        let all = luma(around);
        let dark = ease(-all.log10(), TINTED.map(|p| -p));
        let gained = used(all);
        let gain = (around / all).map(|c| c.powf(-TINTS * dark)) * DVec3::ONE.lerp(RODS, dark);
        let gain = gain * gained;

        let solar = DVec3::from_array(s.sun).as_vec3().normalize();
        self.light = Some(Conditions {
            sun: shines(solar),
            solar,
            direct: (beam * gain).as_vec3(),
            diffuse: (diffuse * gain).as_vec3(),
            cloud: (cloud * gain).as_vec3(),
            aloft: (aloft * gain).as_vec3(),
            above: ((level + night) * gain).as_vec3(),
            clear: (1. - veils) as f32,
            here: here as f32,
            // The tables below have the rest in them.
            dulls: paler as f32,
            level: (beam * up).as_vec3(),
            veiled: diffuse.as_vec3(),
            gained: gained as f32,
            extinction: sum(&|a| DVec3::from_array(a.veil.haze())).as_vec3(),
            disc: disc(over.lit),
            // By day air shines alike near and far. After sunset the glow at the
            // horizon is far away, and the haze nearby has the light from above it.
            near: (HILLS * (1. - ease(s.sun[1], [-0.02, 0.1]))) as f32,
            moves: true,
            sky_dipole,
        });
        let azimuth = solar.x.atan2(solar.z);
        let cloud = cloud * gain;
        let now: Shown = (
            [self.turn, i],
            [
                parts[0][0],
                parts[0][1],
                parts[1][0],
                parts[1][1],
                luma(gain).ln(),
                f64::from(azimuth),
                luma(cloud).ln(),
                (cloud.x / cloud.z).ln(),
                over.snow,
            ],
        );
        let same = self.shown.is_some_and(|was| {
            was.0 == now.0 && was.1.iter().zip(now.1).all(|(a, b)| (a - b).abs() < 0.002)
        });
        if !same {
            self.upload(
                gpu,
                i,
                [0, 1].map(|k| (airs[k].1.cloned(), parts[k])),
                (gain, night * gain, cloud),
                ((level + night + beam * up) * gain, over.snow),
                azimuth,
            );
            self.shown = Some(now);
        }
    }
    fn upload(
        &mut self,
        gpu: &Gpu,
        i: usize,
        airs: [(Option<Arc<Shade>>, [f64; 2]); 2],
        (gain, night, cloud): (DVec3, DVec3, DVec3),
        (falls, snow): (DVec3, f64),
        azimuth: f32,
    ) {
        let tables = airs.iter().flat_map(|(air, part)| {
            air.iter()
                .flat_map(move |a| [(a.key(i), part[0]), (a.key(i + 1), part[1])])
        });
        let tables = tables.map(|(key, share)| (key, share as f32));
        let half = |v: Vec4| v.to_array().map(f16::from_f32);
        self.texels.clear();
        for k in 0..WIDTH * HEIGHT {
            let y = (k / WIDTH) as f64 / (HEIGHT - 1) as f64;
            let glow = (night * overcast(y * y)).as_vec3();
            let sky = tables
                .clone()
                .map(|(key, share)| key.sky[k] * share)
                .sum::<Vec3>();
            self.texels
                .push(half((sky * gain.as_vec3() + glow).extend(1.)));
        }
        write(gpu, &self.sky, &self.texels, [WIDTH, HEIGHT, 1]);
        for (k, mixed) in self.mixed.iter_mut().enumerate() {
            let clear = tables.clone().fold([Vec4::ZERO; 3], |sum, (key, share)| {
                std::array::from_fn(|m| sum[m] + key.moments[k][m] * share)
            });
            let clear = tinted(&clear, gain);
            let glow = tinted(&self.cloudy[k], night);
            let snowed = irradiance::snowed(k, falls, snow);
            *mixed = std::array::from_fn(|m| clear[m] + glow[m] + snowed[m]);
        }
        self.texels.clear();
        self.texels.resize(6 * AREA, [f16::ZERO; 4]);
        let turn = azimuth.sin_cos();
        for k in 0..AREA {
            let clear = turned(&self.mixed, irradiance::oct(k), turn);
            let closed = tinted(&self.cloudy[k], cloud);
            let snowed = irradiance::snowed(k, cloud, snow);
            let closed = std::array::from_fn::<_, 3, _>(|m| closed[m] + snowed[m]);
            for (layer, v) in clear.into_iter().chain(closed).enumerate() {
                self.texels[layer * AREA + k] = half(v);
            }
        }
        write(gpu, &self.irradiance, &self.texels, [SIZE, SIZE, 6]);
    }
}
fn write(gpu: &Gpu, texture: &Texture, texels: &[[f16; 4]], [width, height, layers]: [usize; 3]) {
    let layout = TexelCopyBufferLayout {
        offset: 0,
        bytes_per_row: Some(width as u32 * 8),
        rows_per_image: Some(height as u32),
    };
    let size = Extent3d {
        width: width as u32,
        height: height as u32,
        depth_or_array_layers: layers as u32,
    };
    gpu.queue.write_texture(
        texture.as_image_copy(),
        bytemuck::cast_slice(texels),
        layout,
        size,
    );
}
/// Radiance under clouds for one unit on level ground.
fn overcast(up: f64) -> f64 {
    3. * (1. + 2. * up) / (7. * PI)
}
/// Half the width of the sun as it is seen, as `Paint::sun` has it, too.
const DISC: f32 = 0.00465;
/// Where the light comes from that throws shadows: the middle of what is still to be
/// seen of the sun. It comes down to the horizon with it, so shade goes up over the
/// land once. Light that stood still in its height while the sun went on around the
/// horizon would send the gaps between far trees over the land as flashes.
fn shines(sun: Vec3) -> Vec3 {
    if sun.y >= DISC {
        return sun;
    }
    // Later there is no light, but there is still a direction.
    let up = (0.5 * (sun.y + DISC)).max(1e-3);
    let across = (1. - up * up).sqrt() / sun.x.hypot(sun.z).max(1e-6);
    Vec3::new(sun.x * across, up, sun.z * across)
}
/// What a face that looks along `n` gets when the sun stands elsewhere than over +Z.
fn turned(table: &[Moments], n: Vec3, (s, c): (f32, f32)) -> Moments {
    // The face as the table sees it.
    let n = Vec3::new(c * n.x - s * n.z, n.y, s * n.x + c * n.z);
    let [i, j, u, v] = irradiance::cell(n);
    let (i, j) = (i as usize, j as usize);
    let at = |k: usize| &table[k];
    let m: Moments = std::array::from_fn(|m| {
        let row = |j: usize| at(j * SIZE + i)[m].lerp(at(j * SIZE + i + 1)[m], u);
        row(j).lerp(row(j + 1), v)
    });
    // And its moments back into the picture: x to c x + s z, z to c z - s x.
    let bright = m[0].xyz().dot(LUMA);
    let (x, y, z) = (m[0].w, m[1].x, m[1].y);
    let (xx, yy, [xy, xz, yz]) = (m[1].z, m[1].w, m[2].xyz().to_array());
    let zz = bright - xx - yy;
    [
        m[0].xyz().extend(c * x + s * z),
        Vec4::new(
            y,
            c * z - s * x,
            c * c * xx + 2. * s * c * xz + s * s * zz,
            yy,
        ),
        Vec4::new(
            c * xy + s * yz,
            c * s * (zz - xx) + (c * c - s * s) * xz,
            c * yz - s * xy,
            0.,
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_ground::sky::{Planet, Site, Sky, Spell};

    fn veil() -> Veil {
        Sky::new(
            Planet::earth(),
            Site::default(),
            170.5 * 86_400.,
            Spell::fair(0., 15.),
        )
        .moment()
        .veil
    }

    #[test]
    fn suns_find_their_tables() {
        for i in 0..KEYS {
            assert!((place(sine(i)) - i as f64).abs() < 1e-9);
        }
        assert!(place(-1.) == 0. && (place(1.) - (KEYS - 1) as f64).abs() < 1e-9);
    }

    /// Dusk between two tables is that of the table that somebody could have made
    /// there, and no height of the sun makes the light jump.
    #[test]
    fn light_falls_evenly_from_noon_to_night() {
        let air = Shade::new(veil());
        let all = |sine: f64| {
            let at = place(sine);
            let i = (at as usize).min(KEYS - 2);
            let [a, b] = air.shares(i, at - i as f64);
            a * air.key(i).all + b * air.key(i + 1).all
        };
        for degrees in [-7.3, -4.4, -1.1, 3., 21.] {
            let sun = f64::to_radians(degrees).sin();
            let made = Key::new(air.paint(), sun).all;
            assert!(
                (all(sun) / made - 1.).abs() < 0.2,
                "{degrees}: {} and {made}",
                all(sun)
            );
        }
        let mut last = all(1.);
        for k in 1..4000 {
            let now = all(1. - 1.2 * f64::from(k) / 4000.);
            assert!(
                now <= last * 1.0001 && now > 0.94 * last - NIGHT,
                "step {k}: {last} {now}"
            );
            last = now;
        }
    }

    /// At a pace of a thousand a tick takes the sun a fourteenth of a degree down.
    #[test]
    fn shade_goes_up_with_a_setting_sun() {
        let air = Shade::new(veil());
        for step in [0.07_f64, 0.007] {
            let mut last = f32::MAX;
            for k in 0..(6. / step) as usize {
                let (down, round) = (
                    (5. - step * k as f64).to_radians(),
                    (step * k as f64).to_radians(),
                );
                let sun = DVec3::new(
                    down.cos() * round.sin(),
                    down.sin(),
                    down.cos() * round.cos(),
                )
                .as_vec3();
                let way = shines(sun);
                assert!(
                    (way.length() - 1.).abs() < 1e-5
                        && (way.x * sun.z - way.z * sun.x).abs() < 1e-5,
                    "{way} for {sun}"
                );
                if air.paint().sun(0., down.sin())[0] > 0. {
                    assert!(
                        way.y <= last && (way.y - sun.y).abs() < DISC + 2e-3,
                        "{way} for {sun} after {last}"
                    );
                }
                last = way.y;
            }
        }
    }

    /// A table turned towards the sun is the one that is made for that sun.
    #[test]
    fn the_light_on_a_slope_turns_with_the_sun() {
        let glow = |sun: DVec3| {
            move |way: DVec3| DVec3::new(1., 0.8, 0.5) * (0.2 + way.dot(sun).max(0.).powi(3))
        };
        let over = |azimuth: f64| DVec3::new(0.8 * azimuth.sin(), 0.6, 0.8 * azimuth.cos());
        let first = irradiance::moments(DVec3::ONE, glow(over(0.)));
        for azimuth in [0.7, 2.5, -1.9] {
            let made = irradiance::moments(DVec3::ONE, glow(over(azimuth)));
            let turn = (azimuth as f32).sin_cos();
            for (k, made) in made.iter().enumerate() {
                let got = turned(&first, irradiance::oct(k), turn);
                for (a, b) in got.iter().zip(made) {
                    assert!(
                        (*a - *b).abs().max_element() < 0.03,
                        "{azimuth} {k}: {got:?} {made:?}"
                    );
                }
            }
        }
    }
}
