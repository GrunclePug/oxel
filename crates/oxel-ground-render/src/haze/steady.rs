//! A cloud belongs to the world and not to the picture. Frames from a moving
//! camera are held against the same frames from a grid so fine that nothing in
//! them depends on where its cells lie. What a drawn frame has too much or too
//! little may not change from one frame to the next, or the cloud flickers.
use super::*;
use crate::{Renderer, Scene, Settings, Style, Sun, camera::Orbit};
use glam::DVec3;
use half::f16;
use oxel_ground::{Column, Domain, Location, Mesh};

const SIZE: [u32; 2] = [320, 184];
const FINE: Detail = Detail {
    pixels: 2,
    deep: 1024,
    shade: 1024,
};
/// About as many cells across this small picture as a window has.
const USUAL: Detail = Detail {
    pixels: 2,
    ..DETAIL
};
/// Rows of red, green and blue from 0 to 255, as a display gets them but not
/// rounded.
type Picture = Vec<[f32; 3]>;

struct Stage {
    gpu: Gpu,
    /// The usual one and the fine one.
    looks: [Renderer; 2],
    mesh: Mesh,
}
const NO_CARD: &str = "a graphics driver, which may be Mesa's lavapipe";
impl Stage {
    fn new() -> Self {
        let gpu = Gpu::new(&Instance::default(), None).expect(NO_CARD);
        let style = Style {
            name: "Clouds on grey".into(),
            light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f { return m.albedo; }".into(),
            ground: "fn style_ground(g:Ground)->Material { return material(vec3f(0.18),1.,0.,g.n); }".into(),
            sky: "fn style_sky(ray:vec3f)->vec3f { return vec3f(0.18); }".into(),
            air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
            finish: "fn style_finish(uv:vec2f)->vec3f { return behind_at(uv); }".into(),
            ..Style::natural()
        };
        let looks = [USUAL, FINE].map(|detail| {
            let sun = Sun {
                azimuth: 81.,
                elevation: 27.,
            };
            let style = style.clone();
            Renderer::build(&gpu, SIZE, HDR, style, sun, (None, detail), |_| Ok(()))
                .unwrap()
                .0
        });
        let ground = |_: [f64; 2]| Column {
            soil: [0., 0., 0.2, 0.],
            ..Default::default()
        };
        let mut mesh = Mesh::default();
        Domain::new_empty(ground).mesh(Location::ZERO, 600., 2, &mut mesh);
        Self { gpu, looks, mesh }
    }
    fn shoot(
        &mut self,
        look: usize,
        particles: &[Particle],
        camera: &Orbit,
        lag_s: f64,
    ) -> Picture {
        let lens = camera.lens(self.mesh.anchor, SIZE, -1e3);
        let usage = TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC;
        let target = texture(&self.gpu.device, "Shot", SIZE, HDR, usage);
        let mut commands = self.gpu.device.create_command_encoder(&Default::default());
        let scene = Scene {
            mesh: &self.mesh,
            particles,
            imprints: None,
            foam: &[],
            swell: None,
            wakes: &[],
            churns: &[],
            flames: &[],
            globe: None,
            lens: &lens,
            settings: Settings {
                lag_s,
                ..Default::default()
            },
        };
        let view = target.create_view(&Default::default());
        self.looks[look].draw(&self.gpu, &mut commands, &view, scene, &mut ());
        self.gpu.queue.submit([commands.finish()]);
        let bytes = self.gpu.read_pixels(&target).unwrap();
        let texels: Vec<[u16; 4]> = bytemuck::pod_collect_to_vec(&bytes);
        let level = |bits| 255. * f16::from_bits(bits).to_f32();
        texels
            .iter()
            .map(|&[r, g, b, _]| [r, g, b].map(level))
            .collect()
    }
}

/// A plume of dust, mist and snow that a wheel in the middle of the map has
/// blown up over some seconds in a wind along x, `time` seconds later. Each
/// puff keeps its speed.
fn plume(time: f64) -> Vec<Particle> {
    let wind = [2_f32, 0., 0.];
    (0..240_u32)
        .map(|k| {
            let dice = |j: u32| {
                f64::from((k * 8 + j).wrapping_mul(2_654_435_769) >> 8) / f64::from(1 << 24) - 0.5
            };
            let age = 4. * f64::from(k) / 240.;
            let sigma = 0.15 + 0.22 * age;
            let start = [
                2. * age + 2. * sigma * dice(0),
                sigma * (1. + dice(1)),
                -1.6 * age.sqrt() + 2. * sigma * dice(2),
            ];
            let pace = [2.2, 0.3, -2.5 + 0.5 * dice(3)];
            let at: [f64; 3] = std::array::from_fn(|i| start[i] + pace[i] * time);
            let widens = 0.2;
            Particle {
                id: k,
                haze: true,
                position: Location::ZERO.translated(at),
                pace: pace.map(|v| v as f32),
                // All the air has come as far, some lags close to the ground.
                drift: wind.map(|v| v * (time - 0.3 * age) as f32),
                breeze: wind,
                scatter: (sigma + widens * time) as f32,
                widens: widens as f32,
                radius: 0.012,
                drop_diameter: if k % 3 == 1 { 6e-5 } else { 1.8e-5 },
                water: k % 5 == 1,
                material: if k % 5 == 2 {
                    Material::Snow
                } else {
                    Material::Dirt
                },
                mineral_area: [0., 0., 1., 0.],
                ..Default::default()
            }
        })
        .collect()
}

/// A camera at `eye` that looks along `yaw`.
fn camera(eye: DVec3, yaw: f64) -> Orbit {
    let (range, pitch) = (8., 0.15_f64);
    let (s, c) = yaw.sin_cos();
    let (e, h) = pitch.sin_cos();
    let target = eye + DVec3::new(s * h, -e, c * h) * range;
    Orbit {
        target: Location::ZERO.translated(target.to_array()),
        yaw,
        pitch,
        range,
        following: false,
        align: false,
        ..Orbit::default()
    }
}

fn gap(a: &Picture, b: &Picture) -> Picture {
    let less = |(a, b): (&[f32; 3], &[f32; 3])| std::array::from_fn(|c| a[c] - b[c]);
    a.iter().zip(b).map(less).collect()
}
fn rms(picture: &Picture) -> f64 {
    let sum: f64 = picture.iter().flatten().map(|v| f64::from(v * v)).sum();
    (sum / (3 * picture.len()) as f64).sqrt()
}

/// Save frames below each other for a look: drawn, fine, and eight times what
/// lies between them.
fn strip(name: &str, frames: &[[Picture; 2]]) {
    let Ok(folder) = std::env::var("STEADY_STRIPS") else {
        return;
    };
    let [w, h] = SIZE;
    let mut sheet = image::RgbImage::new(3 * w, h * frames.len() as u32);
    for (row, [drawn, fine]) in frames.iter().enumerate() {
        let off = gap(drawn, fine)
            .iter()
            .map(|p| p.map(|v| 128. + 8. * v))
            .collect();
        for (column, picture) in [drawn, fine, &off].into_iter().enumerate() {
            for (i, p) in picture.iter().enumerate() {
                let (x, y) = (i as u32 % w, i as u32 / w);
                let place = [x + column as u32 * w, y + row as u32 * h];
                sheet.put_pixel(place[0], place[1], image::Rgb(p.map(|v| v as u8)));
            }
        }
    }
    sheet.save(format!("{folder}/{name}.png")).unwrap();
}

#[test]
fn a_frozen_cloud_stays_put_while_the_camera_moves() {
    // Cells took one sample of the cloud each. From every camera they hit
    // other places in its billows, so it had another shape in every frame.
    let mut stage = Stage::new();
    let cloud = plume(0.);
    for (name, speed, turn, rate) in [
        ("walk", 1.5, 0., 60.),
        ("drive", 16., 0., 60.),
        ("drive-240", 16., 0., 240.),
        ("turn", 0., 1., 60.),
    ] {
        let frames: Vec<_> = (0..8)
            .map(|n| {
                let t = f64::from(n) / rate;
                let eye = DVec3::new(2.5, 1.6, -11. + speed * t);
                let view = camera(eye, 0.1 - turn * t);
                [0, 1].map(|look| stage.shoot(look, &cloud, &view, 0.))
            })
            .collect();
        strip(name, &frames);
        let off: Vec<Picture> = frames
            .iter()
            .map(|[drawn, fine]| gap(drawn, fine))
            .collect();
        let far = off.iter().map(rms).fold(0., f64::max);
        let flicker = off
            .windows(2)
            .map(|w| rms(&gap(&w[1], &w[0])))
            .fold(0., f64::max);
        assert!(far < 0.4, "{name}: {far} of 255 off");
        let most = if speed == 1.5 { 0.12 } else { 0.4 };
        assert!(flicker < most, "{name}: {flicker} of 255 new in a frame");
    }
}

#[test]
fn a_flowing_cloud_does_not_jump_from_tick_to_tick() {
    // Frames between two ticks show the past of the newest one. The pattern in
    // a cloud went back with its puffs and not with the air it rides on.
    let mut stage = Stage::new();
    let view = camera(DVec3::new(2.5, 1.6, -11.), 0.1);
    // Whatever the step of the world.
    for tick_s in [1. / 30., 1. / 60., 1. / 250.] {
        let mut frames = vec![];
        for tick in 0..6 {
            let cloud = plume(f64::from(tick) * tick_s);
            for lag in [0.75, 0.5, 0.25, 0.] {
                frames.push(stage.shoot(0, &cloud, &view, lag * tick_s));
            }
        }
        // How sharply each frame turns away from the course of the two before.
        let turns = |w: &[Picture]| rms(&gap(&gap(&w[2], &w[1]), &gap(&w[1], &w[0])));
        let turns: Vec<f64> = frames.windows(3).map(turns).collect();
        let within = turns.iter().step_by(4).copied().fold(0., f64::max);
        let most = turns.iter().copied().fold(0., f64::max);
        assert!(
            most < 1.5 * within,
            "{tick_s} s: {most} at a tick, {within} within one"
        );
    }
}

#[test]
fn far_dust_looks_the_same_with_and_without_mist_nearby() {
    let mut stage = Stage::new();
    let view = camera(DVec3::new(2.5, 1.6, -30.), 0.1);
    let far = plume(0.);
    // A splash in front of the camera, to the left of the plume.
    let near: Vec<_> = (0..90_u32)
        .map(|k| {
            let [a, b] = [k % 9, k / 9].map(f64::from);
            Particle {
                id: 1000 + k,
                position: Location::ZERO.translated([5.5 + 0.1 * a, 0.4 + 0.1 * b, -26.]),
                scatter: 0.15,
                water: true,
                ..far[1]
            }
        })
        .collect();
    let both: Vec<_> = near.iter().chain(&far).copied().collect();
    for look in [0, 1] {
        let [none, near, far, both] =
            [&[][..], &near, &far, &both].map(|p| stage.shoot(look, p, &view, 0.));
        let clear = |k: &usize| near[*k] == none[*k];
        let dusty = |k: &usize| far[*k] != none[*k];
        let seen: Vec<_> = (0..far.len()).filter(clear).filter(dusty).collect();
        let hidden = (0..far.len()).filter(|k| !clear(k)).count();
        assert!(
            seen.len() > 1000 && hidden > 1000,
            "{} and {hidden}",
            seen.len()
        );
        let other = seen.iter().filter(|k| far[**k] != both[**k]).count();
        assert_eq!(other, 0, "of {} pixels", seen.len());
    }
}
