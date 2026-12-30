//! Measure the complete callback under load, without an output device.
use glam::DVec3;
use oxel_audio::live::impacts::{Blow, Material};
use oxel_audio::{
    Listener,
    live::{Mix, Path, Playback},
    weather::Weather,
};
use oxel_machine_sound::{Drive, Engine, Machine, Road, Tick, Traffic};
use oxel_machine_sound::{Fire, Water};
use std::{hint::black_box, time::Instant};

fn path(x: f64) -> Path {
    Path::new(
        &Listener::default(),
        DVec3::new(x, 0., -6.),
        DVec3::ZERO,
        false,
    )
}
fn main() {
    let (mut tx, mut play) = Playback::new(Traffic::<12>::default());
    let mut tick = Tick {
        machines: std::array::from_fn(|i| Machine {
            path: path(i as f64 - 6.),
            drive: Drive {
                engine: if i == 0 {
                    Engine::Outboard
                } else {
                    Engine::Pickup
                },
                hz: 96. + i as f32 * 9.,
                load: 0.85,
                gear: 2,
                pipe: 2.7,
                marine: i == 0,
                ..Default::default()
            },
            road: Road {
                speed: 20.,
                slip: 3.,
                weight: [0.45, 0.45, 0., 0.1, 0., 0.],
                ..Road::default()
            },
            ..Default::default()
        }),
        water: Water {
            path: path(4.),
            speed: 11.,
            bow: 6000.,
            spray: 0.18,
            wash: 32000.,
        },
        fire: std::array::from_fn(|i| Fire {
            path: path(20. + 20. * i as f64),
            jet: 2e9,
            heat: 1e9,
            width: 1.2,
        }),
        weather: Weather {
            wind: glam::Vec3::Z * 19.,
            rain: 0.01,
            water: true,
            roof: false,
            ..Default::default()
        },
        ..Default::default()
    };
    let mix = Mix {
        volume: 0.45,
        level: true,
        speed: 1.,
        ..Default::default()
    };
    let mut out = [0.; 1600];
    let mut times = [0.; 7];
    for time in &mut times {
        #[expect(
            clippy::disallowed_methods,
            reason = "measure callback cost outside the simulation"
        )]
        let start = Instant::now();
        let stats = allocation_counter::measure(|| {
            for i in 0..120 {
                tick.machines[0].drive.load = 0.5 + i as f32 / 300.;
                let hit = match i % 6 {
                    0 => Blow::boot(Material::Gravel, 80., 2., 800.),
                    1 => Blow::hit(Material::Steel, 0.4, 10., 2.),
                    2 => Blow::lever(),
                    3 => Blow::fracture(0.25, 600., false),
                    4 => Blow::hit(Material::Wood, 0.4, 7., 2.),
                    _ => Blow::hit(Material::Water, 0.12, 4., 3.),
                };
                tick.events.push(path(3.), hit);
                tx.write((tick, mix));
                play.fill(black_box(&mut out));
                black_box(&out);
            }
        });
        *time = start.elapsed().as_secs_f64() * 500.;
        assert_eq!(stats.count_total, 0);
        assert!(out.iter().all(|x| x.is_finite() && x.abs() < 1.));
    }
    times.sort_by(f64::total_cmp);
    println!(
        "ms per second of stereo, median {:.2}, zero allocations, {times:.2?}",
        times[3]
    );
}
