//! Films of a few neighbouring frames, which show what a still picture hides:
//! whether an effect keeps its shape while the camera moves.
#[cfg(test)]
mod grounds;
mod scenes;
mod sheet;

use crate::{
    craft::Shown,
    drive::STEP,
    field::Field,
    game::Game,
    looks,
    options::Options,
    replay::surface,
    stage::{self, Stage},
};
use anyhow::{Context, Result, bail};
use clap::{Args, ValueEnum};
use image::RgbaImage;
use oxel_camera::capture::{Flicker, Judge, KEPT, Layer, blur};
use oxel_ground::{Domain, Location, Mesh, Particle};
use oxel_ground_render::{
    Actors, Churn, Gpu, Renderer, Settings, Style, Wake,
    camera::{Lens, NEAR, Orbit},
    offscreen,
};
use scenes::{EFFECTS, IN_A_REPLAY, Part, Scene};
use serde_json::{Map, Value, json};
use std::{collections::VecDeque, fs, path::PathBuf};
use wgpu::{Texture, TextureFormat, TextureView};

#[derive(Clone, Args, Debug)]
pub struct Film {
    /// Film neighbouring frames of every effect without a window. Writes a sheet
    /// of pictures for each and one number for how much it flickers. With
    /// --headless it films around where the replay ends.
    #[arg(long, value_name = "DIRECTORY")]
    pub film: Option<PathBuf>,
    /// Only these, with commas between them.
    #[arg(long, requires = "film", value_delimiter = ',')]
    effect: Vec<String>,
    /// How the camera moves, all of them by default.
    #[arg(long, requires = "film", value_delimiter = ',')]
    moves: Vec<Move>,
    /// As fast as someone walks or drives, both by default.
    #[arg(long, requires = "film", value_delimiter = ',')]
    pace: Vec<Pace>,
    /// Frames per second.
    #[arg(long, requires = "film", default_value_t = 60, value_parser = clap::value_parser!(u32).range(24..=1000))]
    rate: u32,
    /// Neighbouring frames of each movement. In a longer film the ground and the trees have
    /// time to change their level of detail.
    #[arg(long, requires = "film", default_value_t = 8, value_parser = clap::value_parser!(u32).range(KEPT as i64..=3600))]
    length: u32,
    /// Save every frame whole as it comes, too.
    #[arg(long, requires = "film")]
    whole: bool,
    /// Height of the eye over the water in the middle of the film, in metres,
    /// negative for under it.
    #[arg(long, requires = "film", allow_negative_numbers = true)]
    above_water: Option<f64>,
    /// Let the world go on meanwhile.
    #[arg(long, requires = "film", conflicts_with = "headless")]
    alive: bool,
}

/// Every way a camera can move, taken alone.
#[derive(Clone, Copy, Debug, PartialEq, ValueEnum)]
enum Move {
    Still,
    Glide,
    Turn,
    Orbit,
    Approach,
    /// Straight down, for the way into water.
    Dive,
}
#[derive(Clone, Copy, Debug, PartialEq, ValueEnum)]
enum Pace {
    Walk,
    Drive,
}
impl Pace {
    fn speed(self) -> f64 {
        match self {
            Self::Walk => 1.4,
            Self::Drive => 15.,
        }
    }
    /// Of a head or a chase camera, in radians per second.
    fn spin(self) -> f64 {
        match self {
            Self::Walk => 40_f64.to_radians(),
            Self::Drive => 120_f64.to_radians(),
        }
    }
}
impl Move {
    /// The camera `t` seconds from the middle of the film.
    fn camera(self, from: &Orbit, pace: Pace, t: f64) -> Orbit {
        let (s, c) = from.yaw.sin_cos();
        let (e, h) = from.pitch.sin_cos();
        let way = pace.speed() * t;
        let mut to = Orbit { ..*from };
        match self {
            Self::Still => {}
            Self::Glide => to.target = from.target.translated([-c * way, 0., s * way]),
            Self::Approach => {
                to.target = from.target.translated([s * h * way, -e * way, c * h * way])
            }
            Self::Dive => to.target = from.target.translated([0., -way, 0.]),
            Self::Orbit => to.yaw += way / from.range,
            Self::Turn => {
                to.yaw += pace.spin() * t;
                let swung = to.eye().relative_to(to.target);
                to.target = from.eye().translated(swung.map(|v| -v));
            }
        }
        to
    }
}

/// A renderer and what it puts into the world besides the ground.
pub struct Eye<'a> {
    pub renderer: &'a mut Renderer,
    pub actors: &'a mut dyn Actors,
}
/// What is filmed.
trait Place {
    fn world(&self) -> &Domain;
    fn particles(&self) -> Vec<Particle>;
    fn wakes(&self) -> Vec<Wake<'_>> {
        vec![]
    }
    fn churns(&self) -> Vec<Churn<'_>> {
        vec![]
    }
    /// How low the camera may go.
    fn floor(&self, camera: &Orbit) -> f64 {
        camera.floor(|p| self.world().sample(p).height)
    }
    /// Go to `t` seconds after the first frame.
    fn pass(&mut self, t: f64) -> Settings;
}
/// A scene with a clock of its own.
struct Own {
    scene: Scene,
    /// How far it has come, seconds.
    time: f64,
    alive: bool,
}
impl Place for Own {
    fn world(&self) -> &Domain {
        &self.scene.world
    }
    fn particles(&self) -> Vec<Particle> {
        self.scene.particles()
    }
    fn pass(&mut self, t: f64) -> Settings {
        let t = if self.alive { t } else { 0. };
        // As in the game, a frame shows a moment between two steps.
        while self.time < t - 1e-9 {
            self.scene.advance(STEP);
            self.time += STEP;
        }
        Settings {
            time: 5. + t,
            lag_s: self.time - t,
            ..Settings::default()
        }
    }
}
/// Where a replay has ended.
struct End<'a> {
    world: &'a Domain,
    crafts: &'a [Shown],
    settings: Settings,
    /// The film begins in a craft, and what is in there stays there beside a wall too.
    within: bool,
}
impl Place for End<'_> {
    fn world(&self) -> &Domain {
        self.world
    }
    fn particles(&self) -> Vec<Particle> {
        self.world.particles().to_vec()
    }
    fn wakes(&self) -> Vec<Wake<'_>> {
        stage::wakes(self.crafts)
    }
    fn churns(&self) -> Vec<Churn<'_>> {
        stage::churns(self.crafts)
    }
    fn floor(&self, camera: &Orbit) -> f64 {
        if self.within {
            f64::MIN
        } else {
            camera.floor(|p| self.world.sample(p).height)
        }
    }
    fn pass(&mut self, _: f64) -> Settings {
        self.settings
    }
}
struct Studio<'a> {
    /// Of what is filmed, for its frames.
    name: &'a str,
    gpu: &'a Gpu,
    size: [u32; 2],
    target: Texture,
    view: TextureView,
    mesh: Mesh,
}
/// What one movement showed.
pub struct Take {
    name: String,
    flicker: Flicker,
    strips: RgbaImage,
}

/// Of the picture, of one on plain ground, and of the depths.
fn styles(look: usize) -> [Style; 3] {
    [looks::style(look), plain_style(look), depth_style()]
}
/// The look of the game on ground of one colour. The grain of the ground behind
/// a cloud would else count as part of the cloud.
fn plain_style(look: usize) -> Style {
    Style {
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f {
            let up=vec3f(0.,1.,0.);
            let direct=frame.insolation.xyz*(frame.sun.w*max(frame.sun.y,0.)*frame.ambient.w);
            return m.albedo*(direct+sky_irradiance(p,up,up,9u));
        }"
        .into(),
        ground: "fn style_ground(g:Ground)->Material { return material(vec3f(0.07),1.,0.,g.n); }"
            .into(),
        ..looks::style(look)
    }
}
/// Which look shows how far away everything is, for other programs to read.
///
/// Three digits of five bits each hold the logarithm of the depth over eighteen
/// octaves. They sit in the middle of eight codes, out of reach of rounding.
fn depth_style() -> Style {
    let flat = "return vec3f(0.5); }";
    Style {
        name: "Depth".into(),
        light: format!(
            "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f {{ {flat}"
        )
        .into(),
        ground: "fn style_ground(g:Ground)->Material { return material(vec3f(0.5),1.,0.,g.n); }"
            .into(),
        water: format!("fn style_water(w:Water)->vec3f {{ {flat}").into(),
        depths: format!(
            "fn style_depths(d:Depths)->vec3f {{ {flat} fn style_roof(w:Water)->vec3f {{ {flat}"
        )
        .into(),
        sky: format!("fn style_sky(ray:vec3f)->vec3f {{ {flat}").into(),
        clouds: "fn style_clouds(ray:vec3f,clear:vec3f,cloud:vec4f)->vec3f { return clear; }"
            .into(),
        air: format!("fn style_air(p:vec3f,c:vec3f)->vec3f {{ {flat}").into(),
        grain: format!("fn style_grain(albedo:vec3f,light:vec3f)->vec3f {{ {flat}").into(),
        spray: format!("fn style_spray(tint:vec3f,light:vec3f)->vec3f {{ {flat}").into(),
        finish: "fn style_finish(uv:vec2f)->vec3f {
            let z=behind_depth(uv);
            let whole=select(0u,1u+u32(saturate(log2(max(z,1e-9))/18.+1.)*32766.),z>0.);
            let digits=vec3f(vec3u(whole>>10u,whole>>5u,whole)&vec3u(31u));
            let code=(digits*8.+4.)/255.;
            return select(pow((code+0.055)/1.055,vec3f(2.4)),code/12.92,code<=vec3f(0.04045));
        }"
        .into(),
        maps: oxel_ground_render::Maps::Layers(vec![]),
        tuning: [[0.; 4]; 8],
    }
}
/// Metres along the view, or 0 for the sky.
fn unpack_depth([r, g, b, _]: [u8; 4]) -> f32 {
    let whole = [r, g, b]
        .iter()
        .fold(0_u32, |all, code| all << 5 | u32::from(code >> 3));
    if whole == 0 {
        return 0.;
    }
    NEAR as f32 / ((whole as f32 - 0.5) / 32766. * 18. - 18.).exp2()
}
fn luminance([r, g, b, _]: [u8; 4]) -> f32 {
    0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b)
}

/// The mean depth on each pixel of whatever is in the air, over that of what
/// lies behind.
fn depths(
    particles: &[Particle],
    lens: &Lens,
    behind: &[f32],
    [wide, high]: [usize; 2],
) -> Vec<f32> {
    // Wide clouds are smooth, so each goes on the coarsest grid that shows it.
    let sides = [1, 4, 16_usize];
    let mut grids = sides.map(|side| vec![[0_f32; 2]; wide.div_ceil(side) * high.div_ceil(side)]);
    for p in particles {
        let at = glam::DVec3::from_array(p.position.relative_to(lens.anchor)).as_vec3();
        let clip = lens.view_proj * at.extend(1.);
        if clip.w < 0.1 {
            continue;
        }
        let edges = [p.strip, p.arc, p.fan]
            .iter()
            .flatten()
            .map(|v| v * v)
            .sum::<f32>()
            / 12.;
        let spread = (p.scatter.powi(2) + p.radius.powi(2) + edges).sqrt();
        let pixels = (spread / lens.pixel_at(clip.w)).max(1.);
        let level = if pixels < 8. {
            0
        } else if pixels < 32. {
            1
        } else {
            2
        };
        let (side, sigma) = (sides[level], pixels / sides[level] as f32);
        let grid = [wide.div_ceil(side), high.div_ceil(side)];
        // How much of the light on a pixel meets it.
        let size = if p.drop_diameter > 0. {
            p.drop_diameter
        } else {
            2. * p.solid_radius
        };
        let dense = p.radius.powi(3) / (size.max(1e-6) * spread * spread);
        let centre = [clip.x / clip.w * 0.5 + 0.5, 0.5 - clip.y / clip.w * 0.5];
        let centre =
            [centre[0] * wide as f32, centre[1] * high as f32].map(|c| c / side as f32 - 0.5);
        let span = |k: usize| {
            let end = |v: f32| v.clamp(0., grid[k] as f32) as usize;
            end(centre[k] - 2.5 * sigma)..end(centre[k] + 2.5 * sigma + 1.)
        };
        for y in span(1) {
            for x in span(0) {
                let r = (x as f32 - centre[0]).hypot(y as f32 - centre[1]) / sigma;
                let weight = dense * (-0.5 * r * r).exp();
                let sum = &mut grids[level][y * grid[0] + x];
                *sum = [sum[0] + weight, sum[1] + weight * clip.w];
            }
        }
    }
    (0..wide * high)
        .map(|k| {
            let (mut weight, mut sum) = (0., 0.);
            for (side, grid) in sides.iter().zip(&grids) {
                let [w, s] = grid[k / wide / side * wide.div_ceil(*side) + k % wide / side];
                (weight, sum) = (weight + w, sum + s);
            }
            let (near, behind) = (sum / weight.max(1e-12), behind[k]);
            // A shadow on the ground is part of the cloud that throws it.
            if weight > 1e-4 && (behind == 0. || near < behind) {
                near
            } else {
                behind
            }
        })
        .collect()
}
impl<'a> Studio<'a> {
    fn new(gpu: &'a Gpu, name: &'a str, size: [u32; 2]) -> Self {
        let target = offscreen(&gpu.device, size);
        let view = target.create_view(&Default::default());
        Self {
            name,
            gpu,
            size,
            target,
            view,
            mesh: Mesh::default(),
        }
    }
    fn picture(
        &self,
        eye: &mut Eye<'_>,
        (world, (wakes, churns), settings): (&Domain, (&[Wake<'_>], &[Churn<'_>]), Settings),
        particles: &[Particle],
        lens: &Lens,
    ) -> Result<RgbaImage> {
        let mut commands = self.gpu.device.create_command_encoder(&Default::default());
        let mut swell = oxel_ground::swell::Picture::default();
        swell.take(world.swell());
        let scene = oxel_ground_render::Scene {
            mesh: &self.mesh,
            particles,
            imprints: Some(world.imprints()),
            foam: &world.foam().shown().collect::<Vec<_>>(),
            swell: Some(&swell),
            wakes,
            churns,
            flames: &[],
            globe: None,
            lens,
            settings,
        };
        eye.renderer.weather(self.gpu, &world.lately());
        eye.renderer.wind_sea(world.wind_sea(), world.wind_flow());
        eye.renderer
            .draw(self.gpu, &mut commands, &self.view, scene, eye.actors);
        self.gpu.queue.submit([commands.finish()]);
        self.gpu.screenshot(&self.target)
    }
    /// One picture, and of what part of it each of `parts` is.
    fn frame(
        &mut self,
        eyes: &mut [Eye<'_>],
        place: &dyn Place,
        settings: Settings,
        camera: &Orbit,
        parts: &[Part],
    ) -> Result<(RgbaImage, Vec<Layer>)> {
        let [eye, plain, depth] = eyes else {
            bail!("a film needs a picture, a plain one and depths")
        };
        let (world, particles) = (place.world(), place.particles());
        let wakes = place.wakes();
        let churns = place.churns();
        let setting = (world, (&wakes[..], &churns[..]), settings);
        world.mesh(camera.target, 1800., 2, &mut self.mesh);
        let floor = place.floor(camera);
        let make_lens = || camera.lens(self.mesh.anchor, self.size, floor);
        let lens = make_lens();
        let size = self.size.map(|n| n as usize);
        let read = |image: &RgbaImage, value: fn([u8; 4]) -> f32| -> Vec<f32> {
            image.pixels().map(|p| value(p.0)).collect()
        };
        let whole = self.picture(eye, setting, &particles, &lens)?;
        let mut with = None;
        let mut layers = Vec::new();
        for part in parts {
            let mut layer = Layer {
                size,
                value: vec![],
                depth: vec![],
                weight: vec![],
                lens: make_lens(),
                surface: false,
            };
            if let Part::Particles(which) = part {
                let (taken, left): (Vec<_>, Vec<_>) = particles.iter().partition(|p| which(p));
                if with.is_none() {
                    with = Some(read(
                        &self.picture(plain, setting, &particles, &lens)?,
                        luminance,
                    ));
                }
                let without = read(&self.picture(plain, setting, &left, &lens)?, luminance);
                let added: Vec<_> = with
                    .iter()
                    .flatten()
                    .zip(&without)
                    .map(|(a, b)| a - b)
                    .collect();
                layer.value = blur(&added, size, 3);
                // Less than this is rounding.
                layer.weight = layer
                    .value
                    .iter()
                    .map(|v| if v.abs() > 2. { v.abs() } else { 0. })
                    .collect();
                let behind = read(&self.picture(depth, setting, &[], &lens)?, unpack_depth);
                layer.depth = depths(&taken, &lens, &behind, size);
            } else {
                layer.surface = true;
                layer.value = blur(
                    &read(&self.picture(eye, setting, &[], &lens)?, luminance),
                    size,
                    3,
                );
                let broad = blur(&layer.value, size, 33);
                layer.weight = layer
                    .value
                    .iter()
                    .zip(&broad)
                    .map(|(v, b)| (v - b).abs())
                    .collect();
                layer.depth = read(&self.picture(depth, setting, &[], &lens)?, unpack_depth);
            }
            layers.push(layer);
        }
        Ok((whole, layers))
    }
    /// Film one movement around `from`, and judge each part.
    fn take(
        &mut self,
        eyes: &mut [Eye<'_>],
        place: &mut dyn Place,
        opts: &Options,
        from: &Orbit,
        (movement, pace): (Move, Pace),
        parts: &[Part],
    ) -> Result<Vec<Take>> {
        let film = &opts.film;
        let name = match movement {
            Move::Still => "still".into(),
            _ => format!("{movement:?} {pace:?}").to_lowercase(),
        };
        let whole = film
            .film
            .as_ref()
            .filter(|_| film.whole)
            .map(|f| f.join(format!("{} {name}", self.name).replace(' ', "-")));
        if let Some(directory) = &whole {
            fs::create_dir_all(directory)?;
        }
        // A long film has no room in memory, so only the last frames of it stay there.
        let mut pictures = VecDeque::new();
        let mut parts_of_it: Vec<_> = parts
            .iter()
            .map(|_| (Judge::default(), RgbaImage::default()))
            .collect();
        for i in 0..film.length {
            let t = f64::from(i) / f64::from(film.rate);
            let settings = Settings {
                quality: opts.quality(),
                rays: opts.rays && self.gpu.rays,
                ..place.pass(t)
            };
            let middle = 0.5 * f64::from(film.length - 1) / f64::from(film.rate);
            let camera = movement.camera(from, pace, t - middle);
            let (picture, layers) = self.frame(eyes, place, settings, &camera, parts)?;
            if let Some(directory) = &whole {
                picture.save(directory.join(format!("{i}.png")))?;
            }
            pictures.truncate(KEPT - 1);
            pictures.push_front(picture);
            for ((judge, strips), layer) in parts_of_it.iter_mut().zip(layers) {
                if judge.add(layer) {
                    *strips = oxel_camera::capture::sheet::strips(&pictures, judge);
                }
            }
        }
        Ok(parts_of_it
            .into_iter()
            .map(|(judge, strips)| Take {
                name: name.clone(),
                flicker: judge.flicker(),
                strips,
            })
            .collect())
    }
}

impl Film {
    /// The camera moved up or down until its eye has the height that was asked
    /// for.
    fn placed(&self, world: &Domain, mut camera: Orbit, usual: Option<f64>) -> Orbit {
        if let Some(level) = self.above_water.or(usual) {
            let eye = camera.eye();
            camera.target.local[1] += surface(world, eye) + level - eye.local[1];
        }
        camera
    }
    /// Those asked for, or all. A dive only where there is water to look at.
    fn moves(&self, water: bool) -> Vec<(Move, Pace)> {
        let all = Move::value_variants()
            .iter()
            .filter(|m| water || **m != Move::Dive);
        let wanted: Vec<_> = if self.moves.is_empty() {
            all.copied().collect()
        } else {
            self.moves.clone()
        };
        let paces = if self.pace.is_empty() {
            Pace::value_variants()
        } else {
            &self.pace
        };
        let mut out = Vec::new();
        for &pace in paces {
            // Standing still is the same at any speed.
            let moves = wanted
                .iter()
                .copied()
                .filter(|m| *m != Move::Still || pace == paces[0]);
            out.extend(moves.map(|m| (m, pace)));
        }
        out
    }
}
/// Writes the sheets and the numbers of all effects.
struct Report<'a> {
    opts: &'a Options,
    sheet: sheet::Sheet<'a>,
    /// Whether the shadows are by rays.
    rays: bool,
    rows: Map<String, Value>,
}
impl<'a> Report<'a> {
    fn new(opts: &'a Options, gpu: &'a Gpu) -> Result<Self> {
        fs::create_dir_all(
            opts.film
                .film
                .as_ref()
                .context("a film needs a directory")?,
        )?;
        println!(
            "{:<12} {:<16} {:>8} {:>8} {:>9}",
            "", "", "change", "jitter", "leap"
        );
        Ok(Self {
            opts,
            sheet: sheet::Sheet::new(gpu),
            rays: opts.rays && gpu.rays,
            rows: Map::new(),
        })
    }
    fn effect(&mut self, name: &str, takes: &[Take]) -> Result<()> {
        let film = &self.opts.film;
        let percent = |v: f64| (v * 1e4).round() / 100.;
        let mut worst = Flicker::default();
        let mut moves = Map::new();
        for take in takes {
            let Flicker {
                change,
                jitter,
                leap,
                at,
            } = take.flicker;
            println!(
                "{name:<12} {:<16} {:>7.1}% {:>7.1}% {leap:>6} px after frame {at}",
                take.name,
                100. * change,
                100. * jitter
            );
            worst = Flicker {
                change: worst.change.max(change),
                jitter: worst.jitter.max(jitter),
                leap: worst.leap.max(leap),
                at: 0,
            };
            moves.insert(take.name.clone(), json!({"change": percent(change), "jitter": percent(jitter), "leap": leap, "after": at}));
        }
        // In a world that goes on, even motion is no fault.
        let flicker = if film.alive {
            worst.jitter
        } else {
            worst.change
        };
        println!("{name:<12} {:<16} {:>7.1}%\n", "flicker", 100. * flicker);
        self.rows.insert(
            name.into(),
            json!({"flicker": percent(flicker), "leap": worst.leap, "moves": moves}),
        );
        let state = if film.alive {
            "world alive"
        } else {
            "world frozen"
        };
        let caption = format!(
            "{state}, {} frames a second, flicker {:.1} %",
            film.rate,
            100. * flicker
        );
        let directory = film.film.as_ref().expect("checked at the start");
        for (page, takes) in takes.chunks(4).enumerate() {
            let file = directory.join(format!("{name}-{}.png", page + 1));
            self.sheet.draw(name, &caption, takes)?.save(file)?;
        }
        Ok(())
    }
    fn finish(self) -> Result<()> {
        let film = &self.opts.film;
        let out = json!({"rate": film.rate, "alive": film.alive, "length": film.length, "rays": self.rays, "size": self.opts.size(), "effects": self.rows});
        let file = film
            .film
            .as_ref()
            .expect("checked at the start")
            .join("flicker.json");
        fs::write(file, serde_json::to_string_pretty(&out)?)?;
        Ok(())
    }
}

fn orbit(target: Location, yaw: f64, pitch: f64, range: f64) -> Orbit {
    Orbit {
        target,
        yaw,
        pitch,
        range,
        following: false,
        align: false,
        ..Orbit::default()
    }
}
/// Those of `known` that were asked for, or all.
fn chosen<T>(
    film: &Film,
    known: &'static [T],
    name: fn(&T) -> &'static str,
) -> Result<Vec<&'static T>> {
    if let Some(odd) = film
        .effect
        .iter()
        .find(|n| known.iter().all(|k| name(k) != **n))
    {
        bail!(
            "Unknown effect {odd:?}. Choose from {}",
            known.iter().map(name).collect::<Vec<_>>().join(", ")
        );
    }
    Ok(known
        .iter()
        .filter(|k| film.effect.is_empty() || film.effect.iter().any(|n| n == name(k)))
        .collect())
}

/// Films every effect in a place of its own.
pub fn run(opts: &Options) -> Result<()> {
    let film = &opts.film;
    let effects = chosen(film, EFFECTS, |e| e.name)?;
    let gpu = crate::memory::open(&oxel_ground_render::Driver::native(), None)?;
    let first = oxel_ground_render::Sun {
        azimuth: 116.,
        elevation: 28.,
    };
    let mut renderers = styles(opts.look())
        .into_iter()
        .map(|style| {
            Renderer::new(
                &gpu,
                opts.size(),
                TextureFormat::Rgba8Unorm,
                style,
                first,
                None,
            )
        })
        .collect::<Result<Vec<_>>>()?;
    let mut report = Report::new(opts, &gpu)?;
    for effect in effects {
        let mut takes = Vec::new();
        let mut set = None;
        for moves in film.moves(film.above_water.or(effect.above_water).is_some()) {
            // A world that goes on starts again for each movement.
            if film.alive || set.is_none() {
                let scene = effect.scene();
                for renderer in &mut renderers {
                    renderer.reset();
                    renderer.set_sun(&gpu, scene.sun);
                }
                set = Some((
                    Studio::new(&gpu, effect.name, opts.size()),
                    Own {
                        scene,
                        time: 0.,
                        alive: film.alive,
                    },
                ));
            }
            let (studio, place) = set.as_mut().expect("just set up");
            let from = orbit(
                place.scene.centre,
                place.scene.yaw,
                place.scene.pitch,
                place.scene.range,
            );
            let from = film.placed(&place.scene.world, from, effect.above_water);
            let mut nobody = [(); 3];
            let mut eyes: Vec<_> = (renderers.iter_mut().zip(&mut nobody))
                .map(|(renderer, actors)| Eye { renderer, actors })
                .collect();
            takes.extend(studio.take(&mut eyes, place, opts, &from, moves, &[effect.part])?);
        }
        report.effect(effect.name, &takes)?;
    }
    report.finish()
}

/// Films what is in view where a replay has ended.
pub fn at_the_end(gpu: &Gpu, opts: &Options, field: &Field, game: &Game) -> Result<()> {
    let film = &opts.film;
    let world = &field.world;
    let seen = |part: &Part| match part {
        Part::Particles(which) => world.particles().iter().any(which),
        Part::Surface => true,
    };
    let mut parts = chosen(film, IN_A_REPLAY, |p| p.0)?;
    parts.retain(|p| seen(&p.1));
    let mut stages = styles(opts.look())
        .into_iter()
        .map(|style| {
            Stage::in_style(
                gpu,
                opts.size(),
                TextureFormat::Rgba8Unorm,
                &game.desk,
                style,
                opts.base_body,
            )
        })
        .collect::<Result<Vec<_>>>()?;
    for stage in &mut stages {
        stage.patient = true;
        stage.dress(
            gpu,
            &game.desk,
            &field.report,
            (
                &game.crafts,
                game.woods.as_ref(),
                &game.tree_coats,
                game.things.as_ref(),
            ),
            game.pose,
        )?;
        stage
            .renderer
            .follow_clouds(gpu, Some(&game.light()), true, field.report.features.clouds);
    }
    let mut eyes: Vec<_> = stages.iter_mut().map(Stage::eye).collect();
    let mut place = End {
        world,
        crafts: &game.crafts,
        settings: Settings {
            brush: None,
            ..game.settings()
        },
        within: game.desk.looks_out().is_some(),
    };
    let mut studio = Studio::new(gpu, "replay", opts.size());
    let mut report = Report::new(opts, gpu)?;
    let judged: Vec<_> = parts.iter().map(|p| p.1).collect();
    let from = game.view();
    let from = film.placed(
        world,
        Orbit {
            fov: from.fov,
            roll: from.roll,
            ..orbit(from.target, from.yaw, from.pitch, from.range)
        },
        game.desk.above_water,
    );
    let mut takes: Vec<_> = parts.iter().map(|_| Vec::new()).collect();
    for moves in film.moves(film.above_water.or(game.desk.above_water).is_some()) {
        let each = studio.take(&mut eyes, &mut place, opts, &from, moves, &judged)?;
        takes
            .iter_mut()
            .zip(each)
            .for_each(|(all, take)| all.push(take));
    }
    for (part, takes) in parts.iter().zip(&takes) {
        report.effect(part.0, takes)?;
    }
    report.finish()
}
