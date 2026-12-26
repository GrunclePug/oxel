//! Tracks of the pickup and what comes over them, as a film.
//!
//! `cargo run --release -p oxel-ground-render --example prints -- target/captures/prints [ground] [frames] [takes] [look.wgsl]`
//!
//! The ground is dirt, sand, mud or snow. The pickup drives a loop and leaves.
//! A camera follows the bare tracks to where they are far away. Then it glides
//! low along them and turns, first over bare ground, then under 1, 3 and 10 cm
//! of what falls on it, and at last where all of that was dug off again. Nothing
//! but the camera moves within a take, so whatever flickers there is the
//! renderer's fault. `takes` ends the film early. A file replaces the ground of
//! the natural style, to try a change without building anything.
use anyhow::Result;
use oxel_ground::{Brush, Column, Controls, Domain, Material, Mesh, Tool, TyreKind};
use oxel_ground_render::{Gpu, Renderer, Scene, Settings, Style, Sun, camera::Orbit, offscreen};
use std::path::PathBuf;

const SIZE: [u32; 2] = [1280, 720];
const TICK: f64 = 1. / 60.;

fn ground(
    name: &str,
) -> (
    impl Fn([f64; 2]) -> Column + Send + Sync + 'static,
    Material,
) {
    let (soil, moisture, snow, cover) = match name {
        "sand" => ([0., 0.3, 0., 0.], 0.12, 0., Material::Dirt),
        "mud" => ([0., 0., 0.1, 0.4], 0.6, 0., Material::Snow),
        "snow" => ([0., 0., 0.5, 0.], 0.1, 0.12, Material::Snow),
        _ => ([0.02, 0., 0.48, 0.], 0.12, 0., Material::Snow),
    };
    // Gentle waves, so that light and shade have something to show.
    let column = move |[x, z]: [f64; 2]| Column {
        height: 0.5 + 0.08 * (0.31 * x).sin() * (0.23 * z).cos(),
        soil,
        moisture,
        snow_depth: snow,
        snow_density: 250.,
        ..Column::default()
    };
    (column, cover)
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let folder = PathBuf::from(
        args.next()
            .unwrap_or_else(|| "target/captures/prints".into()),
    );
    let (column, cover) = ground(&args.next().unwrap_or_default());
    let frames: u32 = args.next().map_or(Ok(24), |n| n.parse())?;
    let takes: usize = args.next().map_or(Ok(6), |n| n.parse())?;
    std::fs::create_dir_all(&folder)?;

    let mut world = Domain::new_with_pickup(column);
    let start = world.pose().position;
    for tick in 0..900 {
        let steer = if tick < 240 { 0. } else { 0.45 };
        world.step(
            TICK,
            Controls {
                throttle: 0.5,
                steer,
                tyre: TyreKind::OffRoad,
                ..Controls::default()
            },
        );
    }
    let track = world.pose().wheels[0].position.relative_to(start)[0];
    println!(
        "{} cells of prints, {} kB, track at {track} m",
        world.imprints().len(),
        world.imprints().bytes() / 1024
    );

    let gpu = Gpu::new(&wgpu::Instance::default(), None)?;
    let mut style = Style::natural();
    if let Some(file) = args.next() {
        style.ground = std::fs::read_to_string(file)?.into();
    }
    let mut renderer = Renderer::new(
        &gpu,
        SIZE,
        wgpu::TextureFormat::Rgba8Unorm,
        style,
        Sun::default(),
        None,
    )?;
    let image = offscreen(&gpu.device, SIZE);
    let view = image.create_view(&Default::default());
    let mut mesh = Mesh::default();
    let mut left = takes;
    let mut film = |world: &mut Domain, take: &str| -> Result<()> {
        if left == 0 {
            return Ok(());
        }
        left -= 1;
        // Prints come to the card a few at a time. Give them some frames.
        for frame in std::iter::repeat_n(0, 12).chain(0..frames) {
            let t = f64::from(frame) / f64::from(frames.max(2) - 1);
            // Three metres along the straight part, turning by half a radian,
            // from close above the track to a look along it.
            let near = (1.5 + 3. * t, 0.35 + 0.5 * t, 0.75 - 0.5 * t, 1.6 + 3. * t);
            // Twelve metres at the height of someone who follows the pickup.
            let far = (12. * t - 9., 0.3 * t, 0.22, 7.);
            let (way, yaw, pitch, range) = if take == "0-along" { far } else { near };
            let mut target = start.translated([-0.8, 0., way]);
            target.local[1] = world.sample(target).height;
            let camera = Orbit {
                target,
                yaw,
                pitch,
                range,
                following: false,
                align: false,
                ..Orbit::default()
            };
            world.set_observer(target);
            world.mesh(target, 600., 2, &mut mesh);
            let floor = world.sample(camera.eye()).height;
            let lens = camera.lens(mesh.anchor, SIZE, floor);
            let mut commands = gpu.device.create_command_encoder(&Default::default());
            let scene = Scene {
                mesh: &mesh,
                particles: &[],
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
            renderer.draw(&gpu, &mut commands, &view, scene, &mut ());
            gpu.queue.submit([commands.finish()]);
            gpu.screenshot(&image)?
                .save(folder.join(format!("{take}-{frame:03}.png")))?;
        }
        Ok(())
    };
    let rest = |world: &mut Domain| {
        for _ in 0..60 {
            world.step(
                TICK,
                Controls {
                    brake: true,
                    ..Controls::default()
                },
            );
        }
    };
    let middle = start.translated([-0.8, 0., 3.]);
    let surface = world.sample(middle).height;
    film(&mut world, "0-along")?;
    film(&mut world, "0-bare")?;
    let mut fallen = 0.;
    for (take, depth) in [
        ("1-under-1cm", 0.01),
        ("2-under-3cm", 0.03),
        ("3-under-10cm", 0.1),
    ] {
        world.release_column(middle, 14., depth - fallen, cover);
        fallen = depth;
        rest(&mut world);
        film(&mut world, take)?;
    }
    let shovel = Brush {
        tool: Tool::Excavate,
        radius: 60.,
        strength: 1.,
        ..Brush::default()
    };
    for _ in 0..4 {
        let deep = world.sample(middle).height - surface;
        world.brush(middle, shovel, deep.max(0.));
    }
    rest(&mut world);
    film(&mut world, "4-dug-out")?;
    println!("wrote {}", folder.display());
    Ok(())
}
