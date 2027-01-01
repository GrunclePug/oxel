//! `film <scene> [frames] [ticks between them] [yaw] [range] [pitch] [Hz]`:
//! `shove` knocks them forward, `throw` starts in free flight and `sprint` runs on firm ground.
//! `mud-shove` and `snow-shove` do it there.
//! Draws without a window to `target/captures/walker/<scene>-<n>.png`.
use anyhow::{Context, Result};
use oxel_ground::{Column, Domain, Location, Mesh};
use oxel_ground_render::{
    Actors, Gpu, Renderer, Scene, Settings, Style, Sun, camera::Orbit, offscreen,
};
use oxel_walker::{
    Intent, Person,
    draw::{Figure, Look, Outfit},
};

const SIZE: [u32; 2] = [960, 720];

fn ground(scene: &str, [x, z]: [f64; 2]) -> Column {
    let wave = 0.10 * (0.5 * x + 0.3 * z).sin() + 0.06 * (0.9 * z - 0.4 * x).sin();
    let firm = Column {
        height: wave,
        hardness: 1.,
        joints: 0.1,
        ..Column::default()
    };
    match scene {
        "throw" | "shove" | "sprint" => Column { height: 0., ..firm },
        "snow" | "run" => Column {
            snow_depth: 0.35,
            snow_density: 180.,
            ..firm
        },
        "sand" => Column {
            soil: [0., 0.6, 0., 0.],
            moisture: 0.03,
            ..firm
        },
        "mud" => Column {
            soil: [0., 0., 0.1, 0.4],
            moisture: 0.75,
            ..firm
        },
        "moon" => Column {
            soil: [0., 0.5, 0., 0.],
            moisture: 0.,
            ..firm
        },
        "ford" => Column {
            height: wave - 0.12 * z.clamp(0., 14.),
            water_level: Some(-0.3),
            ..firm
        },
        "swim" | "hurry" | "tread" | "dive" => Column {
            height: wave - 3.2,
            soil: [0., 0.4, 0., 0.],
            water_level: Some(0.),
            ..firm
        },
        "hill" => Column {
            height: wave + 0.45 * (z - 1.).max(0.),
            soil: [0.05, 0., 0.3, 0.],
            ..firm
        },
        _ => Column {
            soil: [0.02, 0.05, 0.3, 0.],
            compaction: 0.5,
            ..firm
        },
    }
}

fn main() -> Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let base_body = args.iter().any(|arg| arg == "--base-body");
    args.retain(|arg| arg != "--base-body");
    let scene = args.first().context("which scene?")?.clone();
    let number = |i: usize, usual: f64| args.get(i).map_or(Ok(usual), |a| a.parse::<f64>());
    let (frames, every) = (number(1, 6.)? as usize, number(2, 8.)? as usize);
    let (yaw, range) = (number(3, -1.2)?, number(4, 3.6)?);

    let (kind, shoved) = match scene.strip_suffix("-shove") {
        Some(kind) => (kind.to_owned(), true),
        None => (scene.clone(), scene == "shove"),
    };
    let mut world = Domain::new_empty(move |p: [f64; 2]| ground(&kind, p));
    let mut who = Person::new(Location::ZERO, 0.);
    if scene == "moon" {
        who.gravity = 1.62;
    }
    let gpu = Gpu::new(&wgpu::Instance::default(), None)?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut figure = if base_body {
        Figure::base_body(&gpu)?
    } else {
        Figure::new(&gpu)?
    };
    let mut renderer = Renderer::new(&gpu, SIZE, format, Style::natural(), Sun::default(), None)?;
    figure.restyle(&renderer.kit(&gpu))?;
    let water = ["swim", "hurry", "tread", "dive"].contains(&scene.as_str());
    let pitch = number(5, if water { 0.12 } else { 0.22 })?;
    let hz = number(6, 60.)?;
    anyhow::ensure!(
        (15. ..=240.).contains(&hz) && every > 0,
        "15–240 Hz and a positive picture interval"
    );
    let ticks = |n: i32| (f64::from(n) * hz / 60.).round() as usize;
    let fall = shoved || scene == "throw";
    let warm = ticks(if water {
        900
    } else if fall {
        60
    } else {
        200
    });
    std::fs::create_dir_all("target/captures/walker")?;
    // One for all pictures: the renderer uploads only what the last update changed.
    let mut mesh = Mesh::default();
    for tick in 0..warm + frames * every {
        if tick == warm + ticks(15) {
            match scene.as_str() {
                _ if shoved => who.shove([0., 0., 330.], 0.4),
                "throw" => who.release(
                    Location::new(0., 1.45, 0.),
                    0.,
                    [0.5, 1., 7.],
                    oxel_systems::math::turn([1., 0., 0.], 0.46),
                    [1.6, -0.5, 0.3],
                ),
                _ => (),
            }
        }
        let run = ["run", "moon", "hurry", "sprint"].contains(&scene.as_str());
        let jump = scene == "jump" && tick + ticks(20) > warm;
        // They begin on the bed and need a while to the surface.
        let go = !fall && tick > ticks(if water { 600 } else { 20 }) && scene != "tread";
        let crouch = scene == "dive" && (warm..warm + ticks(150)).contains(&tick);
        who.intent = Intent {
            go: [0., f64::from(u8::from(go))],
            run,
            jump,
            crouch,
            ..Intent::default()
        };
        let at = who.at();
        world.step_among(1. / hz, Default::default(), Some(at), &mut [&mut who]);
        if tick < warm || (tick - warm) % every != 0 {
            continue;
        }
        let outfit = if scene == "moon" && !base_body {
            Outfit::SUIT
        } else {
            Outfit::OUTDOORS
        };
        figure.show(&[Look {
            outfit,
            ..Look::new(who.shown().pose())
        }]);
        let target = match who.swimming() {
            Some(_) => who.hips(),
            None if fall => {
                let mut focus = who.hips();
                focus.local[1] = 0.88;
                focus
            }
            None => who
                .at()
                .translated([0., if range < 2. { 0.1 } else { 0.8 }, 0.]),
        };
        let camera = Orbit {
            target,
            yaw,
            pitch,
            range,
            following: false,
            align: false,
            ..Orbit::default()
        };
        world.mesh(camera.target, 600., 3, &mut mesh);
        let floor = world.sample(camera.eye()).height;
        let lens = camera.lens(mesh.anchor, SIZE, floor);
        let image = offscreen(&gpu.device, SIZE);
        let mut commands = gpu.device.create_command_encoder(&Default::default());
        let picture = Scene {
            mesh: &mesh,
            particles: world.particles(),
            imprints: Some(world.imprints()),
            foam: &world.foam().shown().collect::<Vec<_>>(),
            swell: None,
            wakes: &[],
            churns: &[],
            flames: &[],
            globe: None,
            lens: &lens,
            settings: Settings::default(),
        };
        let view = image.create_view(&Default::default());
        renderer.draw(&gpu, &mut commands, &view, picture, &mut figure);
        gpu.queue.submit([commands.finish()]);
        let path = format!(
            "target/captures/walker/{scene}-{}.png",
            (tick - warm) / every
        );
        gpu.screenshot(&image)?.save(&path)?;
    }
    Ok(())
}
