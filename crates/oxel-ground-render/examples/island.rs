//! A world of your own with a machine of your own, drawn to an image.
//!
//! `cargo run --release -p oxel-ground-render --example island -- island.png`
//!
//! Nothing here comes from the bundled maps or the pickup: the ground is a
//! function, and the road roller is a few lines that press on it.
use anyhow::Result;
use oxel_ground::{Column, Contact, Domain, Ground, Location, Mesh};
use oxel_ground_render::{Gpu, Renderer, Scene, Settings, Style, Sun, camera::Orbit, offscreen};

const SIZE: [u32; 2] = [1600, 900];
const TICK: f64 = 1. / 60.;

/// A sandy island with a rocky hill and a lagoon, in metres from its middle.
fn island([x, z]: [f64; 2]) -> Column {
    let bump = |cx: f64, cz: f64, r: f64| (-((x - cx).powi(2) + (z - cz).powi(2)) / (r * r)).exp();
    let dunes = 0.16 * (0.55 * x + 0.9 * (0.21 * z).sin()).sin() * (0.17 * z).cos();
    let hill = 13. * bump(26., 46., 15.) * (1. + 0.16 * (0.7 * x).sin() * (0.6 * z).cos());
    let height = 3.4 * bump(0., 0., 62.) - 1.5 - 2.6 * bump(-20., 16., 13.) + dunes + hill;
    let rocky = ((hill - 2.) / 3.).clamp(0., 1.);
    let grown = ((height - 2.1) / 0.6).clamp(0., 1.) * (1. - rocky);
    Column {
        height,
        soil: [0.05, 0.7 * (1. - grown), 0.7 * grown, 0.].map(|d| d * (1. - rocky)),
        compaction: 0.2,
        moisture: 0.08 + 0.3 * grown,
        water_level: Some(0.),
        ..Column::default()
    }
}

/// A towed steel drum. It rolls at a fixed speed and rests on what it presses.
struct Roller {
    at: Location,
    heading: f64,
}
impl Roller {
    const KG: f64 = 5200.;
    const RADIUS: f64 = 0.55;
    const WIDTH: f64 = 1.7;
    const SPEED: f64 = 2.4;

    fn roll(&mut self, dt: f64) {
        self.heading += 0.16 * dt;
        let (s, c) = self.heading.sin_cos();
        self.at = self
            .at
            .translated([s * Self::SPEED * dt, 0., c * Self::SPEED * dt]);
    }
    /// Press on the ground below. `origin` is the zero of its coordinates.
    fn press(&self, ground: &mut dyn Ground, origin: Location, dt: f64) {
        let (s, c) = self.heading.sin_cos();
        let [x, _, z] = self.at.relative_to(origin);
        let bed = ground.sample(x, z);
        let load = Self::KG * 9.81;
        // The deeper a drum sinks, the longer it touches.
        let mut length = 0.12;
        let mut sinkage = 0.;
        for _ in 0..4 {
            let pressure = load / (length * Self::WIDTH);
            sinkage = ground
                .strength(x, z, pressure, length)
                .map_or(0., |s| s.sinkage);
            length = (2. * Self::RADIUS * sinkage).sqrt().max(0.12);
        }
        ground.apply(Contact {
            point: [x, bed.height, z],
            normal: bed.normal,
            forward: [s, 0., c],
            impulse: [0., -load * dt, 0.],
            normal_load: load,
            pressure: load / (length * Self::WIDTH),
            length,
            width: Self::WIDTH,
            sinkage,
            hub_speed: Self::SPEED,
            dt,
            ..Contact::default()
        });
    }
}

fn main() -> Result<()> {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "island.png".into());
    let mut world = Domain::new_empty(island);
    let mut roller = Roller {
        at: Location::new(4., 0., -19.),
        heading: 0.2,
    };
    for _ in 0..600 {
        roller.roll(TICK);
        world.step_with(TICK, roller.at, |ground, origin, dt| {
            roller.press(ground, origin, dt);
        });
    }

    let gpu = Gpu::new(&wgpu::Instance::default(), None)?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut renderer = Renderer::new(&gpu, SIZE, format, Style::natural(), Sun::default(), None)?;
    let mut target = Location::new(7., 0., -9.);
    target.local[1] = world.sample(target).height;
    let camera = Orbit {
        target,
        yaw: 0.45,
        pitch: 0.3,
        range: 11.,
        following: false,
        align: false,
        ..Orbit::default()
    };
    let mut mesh = Mesh::default();
    world.mesh(camera.target, 1800., 3, &mut mesh);
    let floor = world.sample(camera.eye()).height;
    let lens = camera.lens(mesh.anchor, SIZE, floor);
    let image = offscreen(&gpu.device, SIZE);
    let mut commands = gpu.device.create_command_encoder(&Default::default());
    let scene = Scene {
        mesh: &mesh,
        particles: world.particles(),
        imprints: Some(world.imprints()),
        foam: &[],
        swell: None,
        wakes: &[],
        churns: &[],
        flames: &[],
        globe: None,
        lens: &lens,
        settings: Settings::default(),
    };
    let view = image.create_view(&Default::default());
    renderer.draw(&gpu, &mut commands, &view, scene, &mut ());
    gpu.queue.submit([commands.finish()]);
    gpu.screenshot(&image)?.save(&path)?;
    println!("wrote {path}");
    Ok(())
}
