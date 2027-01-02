//! Two coated things, as pictures.
//!
//! `cargo run --release -p oxel-scene-render --example coat_look -- target/captures/coat drum`
//!
//! `drum` has mud all over, spins up, and throws it. `rain` is a dusty plate on which it
//! starts to rain. `road` is a drum that rolls out of a muddy field onto a road, and `field`
//! the same from behind. None of them has any code of its own for that: each is a mesh that
//! carries a [`Coat`]. A third argument is the number of pictures.
use anyhow::{Result, bail};
use oxel_coat::{shapes::Mesh as Form, *};
use oxel_ground::{Column, Domain, Location, Material, Mesh, Particle};
use oxel_ground_render::{
    Actors, Gpu, Renderer, Scene, Settings, Style, Sun, camera::Orbit, offscreen,
};
use oxel_scene_render::coat::*;
use oxel_systems::math::{X, Y, Z, compose, increment, norm, turn};
use std::{path::PathBuf, sync::Arc};

const SIZE: [u32; 2] = [1600, 900];

struct Take {
    form: Form,
    coat: Coat,
    paint: Paint,
    motion: Motion,
    /// rad/s² about the spin that it has.
    speeds_up: f64,
    fastest: f64,
    rain: f64,
    seconds: f64,
    /// Seconds of a step.
    tick: f64,
    sun: Sun,
    camera: [f64; 4],
    /// Whether the camera goes along, and how wide the drum rolls, m.
    rolls: Option<f64>,
}

/// Mud 25 cm deep up to z = 2, a paved road beyond, and dry dirt far off.
fn land([x, z]: [f64; 2]) -> Column {
    let road = z > 2.;
    let bumps = 0.02 * (0.9 * x).sin() * (0.7 * z).cos();
    let field = z > -6. && x.abs() < 3.;
    Column {
        height: if road { 0. } else { bumps },
        soil: if field {
            [0.01, 0.03, 0.05, 0.2]
        } else {
            [0.03, 0.05, 0.4, 0.]
        },
        moisture: if field && !road { 0.92 } else { 0.1 },
        asphalt: f64::from(u8::from(road)),
        ..Column::default()
    }
}
fn road(yaw: f64) -> Take {
    let form = Form::drum(0.38, 0.26, 0.008);
    let surface = Arc::new(Surface::new(&form.corners, &form.triangles, 0.01));
    let radius = 0.38;
    let speed = 3.5;
    Take {
        form,
        coat: Coat::new(surface, Base::RUBBER),
        motion: Motion {
            at: [0., radius, -4.],
            velocity: [0., 0., speed],
            spin: [speed / radius, 0., 0.],
            ..Motion::default()
        },
        speeds_up: 0.,
        fastest: speed / radius,
        seconds: 4.,
        camera: [yaw, 0.2, 2.6, 0.3],
        rolls: Some(radius),
        ..drum()
    }
}

fn drum() -> Take {
    let form = Form::drum(0.34, 0.24, 0.008);
    let surface = Arc::new(Surface::new(&form.corners, &form.triangles, 0.01));
    let mut coat = Coat::new(surface, Base::RUBBER);
    coat.spread(Stuff::Mud, 9., 0.55, |p| p[0] > -0.08);
    coat.spread(Stuff::Dirt, 5., 0.55, |p| p[0] < 0.03);
    coat.spread(Stuff::Gravel, 2.5, 0.6, |p| p[0].abs() < 0.05);
    coat.spread(Stuff::Water, 3.6, 1., |_| true);
    Take {
        form,
        coat,
        paint: Paint {
            colour: [0.028, 0.028, 0.03],
            rough: 0.75,
            metal: 0.,
        },
        motion: Motion {
            at: [0., 0.75, 0.],
            spin: [0.5, 0., 0.],
            ..Motion::default()
        },
        speeds_up: 9.,
        fastest: 55.,
        rain: 0.,
        seconds: 7.,
        tick: 1. / 60.,
        sun: Sun {
            azimuth: 75.,
            elevation: 34.,
        },
        camera: [-0.8, 0.12, 1.5, 0.75],
        rolls: None,
    }
}
fn rain() -> Take {
    let form = Form::block([0.7, 0.012, 0.5], 0.01);
    let surface = Arc::new(Surface::new(&form.corners, &form.triangles, 0.005));
    let mut coat = Coat::new(surface, Base::PAINT);
    coat.spread(Stuff::Dirt, 0.05, 0.5, |p| p[1] > 0.004);
    let lean = compose(turn(Y, 0.35), turn(Z, 0.55));
    Take {
        form,
        coat,
        paint: Paint {
            colour: [0.32, 0.018, 0.014],
            rough: 0.28,
            metal: 0.,
        },
        motion: Motion {
            at: [0., 0.6, 0.],
            turn: lean,
            ..Motion::default()
        },
        speeds_up: 0.,
        fastest: 0.,
        rain: 50.,
        seconds: 40.,
        tick: 1. / 30.,
        sun: Sun {
            azimuth: 60.,
            elevation: 40.,
        },
        camera: [0.5, 0.55, 1.25, 0.58],
        rolls: None,
    }
}

/// Pieces on their way to the ground.
#[derive(Default)]
struct Flying(Vec<(Particle, f64)>);
impl Flying {
    fn throw(&mut self, pieces: &[Piece], ground: f64, tick: f64, seed: &mut u32) {
        for p in pieces {
            *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let water = p.of(Stuff::Water);
            let soil: [f64; 4] =
                [Stuff::Gravel, Stuff::Sand, Stuff::Dirt, Stuff::Mud].map(|s| p.of(s));
            let solid: f64 = soil.iter().sum();
            let wet = water > solid;
            let ball = |m3: f64| (m3 / 4.19).cbrt() as f32;
            let volume = if wet { water / 1000. } else { solid / 1500. };
            // A lump is about as high as it was thick.
            let lump = f64::from(p.wide.max(0.003)) * 0.8;
            let flight = |v: Vec3| {
                std::array::from_fn(|k| v[k] - if k == 1 { 9.81 * (tick - p.when) } else { 0. })
            };
            let v = flight(p.velocity);
            let rest = tick - p.when;
            let at = Location::new(
                p.at[0] + v[0] * rest,
                p.at[1] + v[1] * rest,
                p.at[2] + v[2] * rest,
            );
            let mut particle = Particle {
                position: at,
                velocity: v,
                pace: v.map(|v| v as f32),
                id: *seed,
                radius: ball(volume),
                orientation: turn(X, f64::from(*seed % 628) * 0.01),
                angular_velocity: [f64::from(*seed % 31) - 15., 4., 3.],
                water: wet,
                material: Material::Mud,
                moisture: 0.7,
                ..Particle::default()
            };
            if wet {
                particle.drop_diameter = p.wide;
                particle.scatter = 0.004;
            } else {
                particle.solid_radius = (0.5 * lump) as f32;
                particle.solid_count = (volume / (4.19 * (0.5 * lump).powi(3))) as f32;
                particle.mineral_area = soil.map(|kg| (kg / solid.max(1e-12)) as f32);
                particle.scatter = 0.012;
            }
            if volume > 1e-9 {
                self.0.push((particle, ground));
            }
        }
    }
    fn fly(&mut self, tick: f64) {
        for (p, _) in &mut self.0 {
            p.velocity[1] -= 9.81 * tick;
            p.position = p.position.translated(p.velocity.map(|v| v * tick));
            p.pace = p.velocity.map(|v| v as f32);
            p.age_s += tick as f32;
            p.orientation = compose(increment(p.angular_velocity, tick), p.orientation);
        }
        self.0.retain(|(p, ground)| p.position.local[1] > *ground);
    }
}
type Vec3 = [f64; 3];

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let folder = PathBuf::from(args.next().unwrap_or_else(|| "target/captures/coat".into()));
    let name = args.next().unwrap_or_else(|| "drum".into());
    let frames: usize = args.next().map_or(Ok(8), |n| n.parse())?;
    println!("begins");
    let mut take = match name.as_str() {
        "drum" => drum(),
        "rain" => rain(),
        "road" => road(-0.75),
        "field" => road(2.5),
        other => bail!("no take {other:?}, only drum, rain, road and field"),
    };
    let tick = take.tick;
    let begin = std::time::Instant::now();
    let at = |what: &str| println!("{:6.1} s: {what}", begin.elapsed().as_secs_f64());
    at("laid");
    std::fs::create_dir_all(&folder)?;
    let mut world = if take.rolls.is_some() {
        Domain::new_empty(land)
    } else {
        Domain::new_empty(|[x, z]: [f64; 2]| Column {
            height: 0.02 * (0.7 * x).sin() * (0.5 * z).cos(),
            soil: [0.03, 0.05, 0.4, 0.],
            moisture: 0.1,
            ..Column::default()
        })
    };
    let ground = world.sample(Location::new(0., 0., 0.)).height;
    at("a world");
    let gpu = Gpu::new(&wgpu::Instance::default(), None)?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut renderer = Renderer::new(&gpu, SIZE, format, Style::natural(), take.sun, None)?;
    let mut coats = Coats::default();
    coats.restyle(&renderer.kit(&gpu))?;
    let shape = coats.shape(&gpu, &take.form, take.coat.surface());
    let thing = coats.thing(&gpu, shape, take.paint);
    // The one that rolls wears its coat over a clean thing, as one with a shader of its own.
    let clean = Coat::new(take.coat.surface().clone(), *take.coat.base());
    let layer = take.rolls.map(|_| coats.layer(&gpu, shape));
    at("pipelines");
    let image = offscreen(&gpu.device, SIZE);
    let view = image.create_view(&Default::default());
    let mut mesh = Mesh::default();
    let [yaw, pitch, range, height] = take.camera;
    let see = |z: f64| Orbit {
        target: Location::new(0., ground + height, z),
        yaw,
        pitch,
        range,
        following: false,
        align: false,
        ..Orbit::default()
    };
    let origin = Location::ZERO;
    if take.rolls.is_none() {
        take.motion.at[1] += ground;
    }
    let steps = (take.seconds / tick) as usize;
    let clouds = [Cloud::rain(take.rain, [0.; 3], 9.81)];
    let air = Air {
        clouds: if take.rain > 0. { &clouds } else { &[] },
        ..Air::default()
    };
    let (mut flying, mut gone, mut seed) = (Flying::default(), vec![], 1);
    let (mut slowest, mut spent) = (0f64, 0.);
    for step in 0..=steps {
        if step * frames / steps != (step + 1) * frames / steps || step == 0 {
            let [x, y, z] = take.motion.at;
            let at = Location::new(x, y, z);
            if let Some(layer) = layer {
                coats.show(&gpu, thing, &clean, at, take.motion.turn);
                coats.show(&gpu, layer, &take.coat, at, take.motion.turn);
            } else {
                coats.show(&gpu, thing, &take.coat, at, take.motion.turn);
            }
            let along = take.rolls.map_or(0., |_| take.motion.at[2]);
            let camera = see(along);
            world.mesh(camera.target, 300., 3, &mut mesh);
            let floor = world.sample(camera.eye()).height;
            let lens = camera.lens(mesh.anchor, SIZE, floor);
            let particles: Vec<Particle> = flying.0.iter().map(|p| p.0).collect();
            let mut commands = gpu.device.create_command_encoder(&Default::default());
            let scene = Scene {
                mesh: &mesh,
                particles: &particles,
                imprints: None,
                foam: &[],
                swell: None,
                wakes: &[],
                churns: &[],
                flames: &[],
                globe: None,
                lens: &lens,
                settings: Settings {
                    time: step as f64 * tick,
                    ..Settings::default()
                },
            };
            renderer.draw(&gpu, &mut commands, &view, scene, &mut coats);
            gpu.queue.submit([commands.finish()]);
            gpu.screenshot(&image)?
                .save(folder.join(format!("{name}-{step:05}.png")))?;
            let kg = take.coat.by_stuff().map(|v| (v * 1e4).round() * 0.1);
            println!(
                "{:5.1} s, {:4.1} rad/s: {kg:?} g, {} pieces in the air, {:?}",
                step as f64 * tick,
                norm(take.motion.spin),
                particles.len(),
                take.coat.stats(),
            );
        }
        gone.clear();
        if let Some(radius) = take.rolls {
            // As deep as the wheel of a pickup sinks in mud, and as flat on the road.
            let [x, _, z] = take.motion.at;
            let sinks = if z < 1.9 { 0.09 } else { 0.012 };
            let top = if z < 1.9 {
                0.
            } else {
                world.sample(Location::new(x, 0., z)).height
            };
            let height = top + radius - sinks;
            take.motion.at[1] += (height - take.motion.at[1]) * (1. - (-tick / 0.05).exp());
            dip(&mut take.coat, &take.motion, &mut world.bed(origin), tick);
            world.step_empty(tick, Location::new(x, 0., z));
        }
        let start = std::time::Instant::now();
        take.coat.step(&take.motion, &air, tick, &mut gone);
        let ms = start.elapsed().as_secs_f64() * 1e3;
        slowest = slowest.max(ms);
        spent += ms;
        flying.fly(tick);
        flying.throw(&gone, ground, tick, &mut seed);
        take.motion.at =
            std::array::from_fn(|k| take.motion.at[k] + take.motion.velocity[k] * tick);
        take.motion.turn = compose(increment(take.motion.spin, tick), take.motion.turn);
        let faster = (norm(take.motion.spin) + take.speeds_up * tick).min(take.fastest);
        take.motion.spin = [faster, 0., 0.];
        take.motion.twist = [
            if faster < take.fastest {
                take.speeds_up
            } else {
                0.
            },
            0.,
            0.,
        ];
    }
    println!(
        "{:.3} ms a step, {slowest:.2} at worst",
        spent / (steps + 1) as f64
    );
    Ok(())
}
