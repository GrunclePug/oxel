//! A road between a snowbank and a flooded ditch. The same drive runs with or without a window.
mod picture;
mod window;

use anyhow::{Result, ensure};
use clap::Parser;
use glam::{DVec2, DVec3};
use oxel_audio::live::{Mix, Playback};

use oxel_ground::{
    Column, Controls, Domain, Location,
    sky::{Planet, Site, Sky, Spell},
};
use oxel_ground_render::{Gpu, camera::Orbit, offscreen};
use oxel_machine_sound::{Tick, Traffic};
use picture::Picture;
use std::path::PathBuf;

const TICK_HZ: u32 = 60;
const TICK_DT: f64 = oxel_input::window::Clock::<TICK_HZ>::STEP;
const SIZE: [u32; 2] = [1280, 720];

fn pass([x, z]: [f64; 2]) -> Column {
    let ridge = |x: f64| 1. / (1. + x * x);
    let hill = 4. * ridge((z - 60.) / 35.);
    let bank = 1. - ridge((x.abs() - 6.).max(0.) / 35.);
    // A flat cross-section through the lane. The channel ends at the verge.
    let square = |x: f64| x * x;
    let ditch = square((1. - square((x + 5.5) / 3.)).max(0.));
    let peaks = 11. + 34. * ridge((z + 0.7 * x - 150.) / 41.) + 22. * ridge((z - x - 68.) / 31.);
    Column {
        height: 0.45 + hill + bank * peaks - ditch * (1.3 + hill),
        soil: [0.07, 0., 0.08, 0.],
        turf: [0., ((x.abs() - 2.6) * 2.).clamp(0., 1.), 0., 0.],
        compaction: 0.94,
        snow_depth: ((x - 2.8) * 0.22).clamp(0., 0.32),
        water_level: Some(0.),
        ..Column::default()
    }
}

struct Drive {
    world: Domain,
    camera: Orbit,
    sedan: bool,
}

impl Drive {
    fn new(sedan: bool) -> Self {
        let mut world = Domain::new_with_pickup(pass);
        if sedan {
            world.rebuild(oxel_vehicle::fleet::sedan());
            world.relocate(Location::ZERO, 0.);
        }
        let spell = Spell {
            cloud: 0.45,
            ..Spell::fair(0., -3.)
        };
        world.set_sky(
            Sky::new(Planet::earth(), Site::default(), 75.39 * 86400., spell),
            1.,
        );
        let camera = Orbit {
            yaw: -0.34,
            pitch: 0.20,
            range: 9.6,
            ..Orbit::chase(world.pose())
        };
        Self {
            world,
            camera,
            sedan,
        }
    }

    // Follow the centre of the pass. Aim one wheelbase plus one second
    // of travel ahead and steer along the arc through that point.
    fn uphill(&self) -> Controls {
        let car = self.world.pickup().expect("the pass has a pickup");
        let [x, _, _] = self.world.pose().position.relative_to(Location::ZERO);
        let steering = &car.build.steering;
        let wheelbase = car.build.mounts[0].at[2] - steering.about;
        let ahead = wheelbase + car.speed().abs();
        let aim = DVec2::new(-x, ahead);
        let [dx, _, dz] = car.forward();
        let across = aim.perp_dot(DVec2::new(dx, dz).normalize_or_zero());
        let angle = DVec2::new(aim.length_squared(), 2. * wheelbase * across).to_angle();
        Controls {
            throttle: 0.76,
            steer: (angle / steering.lock).clamp(-1., 1.),
            ..Controls::default()
        }
    }

    fn step(&mut self, controls: Controls, dt: f64) -> (Tick<1>, Mix) {
        self.world.step(dt, controls);
        let pose = self.world.pose();
        self.camera.follow(pose, dt);
        let eye = self.camera.eye();
        let car = self.world.pickup().expect("the pass has a car");
        Tick::following(
            car,
            pose.position.relative_to(eye).into(),
            self.camera.target.relative_to(eye).into(),
        )
    }
}

#[derive(Parser)]
struct Options {
    /// Take the sedan up the same pass.
    #[arg(long)]
    sedan: bool,
    /// Drive straight up the hill for ten seconds without opening any devices.
    #[arg(long)]
    headless: bool,
    /// Save the start, each second and the last frame to this directory.
    #[arg(long, requires = "headless", num_args = 0..=1, default_missing_value = "drive")]
    capture: Option<PathBuf>,
    #[arg(long, default_value_t = 10 * TICK_HZ)]
    frames: u32,
}

fn main() -> Result<()> {
    let opts = Options::parse();
    let mut drive = Drive::new(opts.sedan);
    if !opts.headless {
        return window::play(drive);
    }
    let mut film = if let Some(dir) = opts.capture {
        let shots = oxel_camera::capture::Sequence::new(dir, 0, opts.frames, TICK_HZ)?;
        let gpu = Gpu::new(&wgpu::Instance::default(), None)?;
        let target = offscreen(&gpu.device, SIZE);
        let mut picture = Picture::new(gpu, target.format(), SIZE, drive.sedan)?;
        picture.view.wait = true;
        Some((shots, picture, target))
    } else {
        None
    };
    let (mut send, mut play) = Playback::new(Traffic::<1>::default());
    let mut peak = 0_f32;
    let mut samples = [0.; 2 * oxel_audio::FRAMES_PER_TICK];
    for frame in 0..=opts.frames {
        if frame > 0 {
            send.write(drive.step(drive.uphill(), TICK_DT));
            let pose = drive.world.pose();
            let [x, _, _] = pose.position.relative_to(Location::ZERO);
            let up = glam::DQuat::from_array(pose.orientation) * DVec3::Y;
            ensure!(
                x.abs() < 1.6 && up.y > 0.9,
                "left the road at tick {frame}, offset {x} m"
            );
            play.fill(&mut samples);
            for s in samples {
                ensure!(s.is_finite(), "non-finite audio");
                peak = peak.max(s.abs());
            }
        }
        if let Some((shots, picture, target)) = &mut film
            && let Some(path) = shots.path(frame)
        {
            picture.draw(&drive, target);
            picture.view.gpu.screenshot(target)?.save(path)?;
        }
    }
    let [_, _, metres] = drive.world.pose().position.relative_to(Location::ZERO);
    println!(
        "{} ticks, {metres:.2} m forward, peak {peak:.4}",
        opts.frames
    );
    if opts.frames == 10 * TICK_HZ {
        ensure!(metres > 35. && peak > 0., "expected a moving, audible car");
    }
    if film.is_some() {
        drop(film);
        oxel_camera::capture::finish_headless()?;
    }
    Ok(())
}
