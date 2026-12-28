//! Render the live voices, surveyed terrain and obstacle paths without
//! a device. Hold weather fixed to compare seasons and times of day.
use super::*;
use crate::sound::air::Surroundings;
use oxel_audio::{
    SAMPLE_RATE,
    live::{Mix, Playback},
};
use oxel_machine_sound::{Machine, Tick, Traffic};
use oxel_vehicle::{Vehicle, fleet};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

const RATE: usize = SAMPLE_RATE as usize;

fn pass(now: f64, eye: Location, truck: &Vehicle, tick: &mut Tick<1>) -> craft::Shown {
    let speed = 15.;
    let centre = DVec3::new(speed * (now - 10.), -0.9, -9.);
    let path = |p| Path::new(&Listener::default(), p, DVec3::X * speed, false);
    let mut machine = Machine::vehicle(path(centre), truck);
    machine.radiate(
        Machine::engine_offsets(truck)[0],
        DVec3::new(centre.z, -centre.y, -centre.x),
        [false; 3],
    );
    tick.machines[0] = machine;
    let mut shown = craft::Shown::new(
        craft::Card::find("pickup").unwrap(),
        eye.translated(centre.to_array()),
    );
    shown.engine = Some(craft::Engine {
        turns: truck.power.drive.crank,
        limit: 550.,
        gear: Some(3),
        stalled: false,
    });
    shown
}

#[test]
#[ignore = "set OXEL_ANIMALS to a directory to record the outdoor scenes"]
fn outdoor_scenes() {
    let dir = PathBuf::from(std::env::var_os("OXEL_ANIMALS").unwrap());
    for map in ["lake", "divide"] {
        let (mut field, mut report) = site(map);
        field.world.set_wind(report.map.wind);

        let mut truck = Vehicle::new(fleet::pickup());
        truck.power.drive.crank = 2_550. * std::f64::consts::TAU / 60.;
        truck.power.drive.motor.p = 67_000.;
        truck.power.drive.motor.pedal.gas = 0.46;
        #[rustfmt::skip]
        let scenes = [
            ("lake", "01-lake-dawn", 25., 15., 162., 0.047, true, 14.),
            ("divide", "02-forest-noon", 155., 25., 160., 0.87, false, 17.),
            ("lake", "03-meadow-evening", -128., -78., 221., 0.10, false, 24.),
            ("lake", "04-water-at-night", 25., 15., 169., -0.27, false, 19.),
            ("lake", "05-truck-passing", -55., -37., 178., 0.20, true, 16.),
            ("divide", "06-chorus-frogs", 0., 16., 150., -0.13, false, 12.),
        ];
        for (region, name, x, z, day, up, morning, celsius) in scenes {
            if map != region {
                continue;
            }
            field.world.set_weather(0., celsius, false);
            let world = &field.world;
            report.crafts = std::sync::Arc::from([]);
            let eye = standing(world, x, z);
            let listener = Listener::default();
            let mut surroundings = Surroundings::default();
            let mut a = Animals::default();
            let (mut tx, mut playback) = Playback::new(Traffic::<1>::default());
            let mix = Mix {
                volume: 0.45,
                speed: 1.,
                level: true,
                ..Default::default()
            };
            let weather = surroundings.weather(world, &report, &listener, eye, None, mix);
            let mut tick = Tick {
                weather,
                ..Default::default()
            };
            let sun = Sun { day, up, morning };
            let mut samples = vec![0.; 2 * RATE * 30];
            let mut trace = String::new();
            let mut heard = std::collections::BTreeSet::new();
            let (mut work, mut sound, mut worst) = (Duration::ZERO, Duration::ZERO, Duration::ZERO);
            let mut timeline = Vec::new();
            let mut first = Duration::ZERO;
            for (frame, block) in samples.chunks_mut(1600).enumerate() {
                let now = (frame * 800) as f64 / RATE as f64;
                if name == "05-truck-passing" {
                    report.crafts = std::sync::Arc::from([pass(now, eye, &truck, &mut tick)]);
                }
                let t = Instant::now();
                let view = View {
                    world,
                    report: &report,
                    eye,
                    listener: &listener,
                    velocity: DVec3::ZERO,
                    underwater: false,
                };
                tick.calls = a.at(&surroundings.banks, view, Time(0).after(now), sun);
                let dt = t.elapsed();
                if frame == 0 {
                    first = dt;
                } else {
                    work += dt;
                    worst = worst.max(dt);
                }
                timeline.push(tick.calls);
                for c in &a.callers {
                    if let Some((p, offset, _)) = c.heard(eye, now)
                        && heard.insert(p.id)
                    {
                        let [dx, dy, dz] = offset.to_array();
                        trace += &format!(
                            "{:.6} {:?} {} {:.3} {dx:.1} {dy:.1} {dz:.1} {}\n",
                            p.start,
                            p.kind,
                            p.take,
                            p.end() - p.start,
                            c.id,
                        );
                    }
                }
                let t = Instant::now();
                tx.write((tick, mix));
                playback.fill(block);
                sound += t.elapsed();
            }
            assert!(!heard.is_empty() && samples.iter().all(|s| s.is_finite() && s.abs() < 1.));
            oxel_audio::wav::write(&dir.join(format!("{name}.wav")), &samples).unwrap();
            std::fs::write(dir.join(format!("{name}.log")), trace).unwrap();
            let mut voices = oxel_audio::live::calls::Voices::default();
            let t = Instant::now();
            for (calls, block) in timeline.iter().zip(samples.chunks_mut(1600)) {
                voices.tune(calls);
                for pair in block.as_chunks_mut::<2>().0 {
                    *pair = [0.; 2];
                    voices.mix(pair, 0.72);
                }
            }
            let isolated = t.elapsed();
            println!(
                "{name} {} starts {} heights first={first:?} control={work:?} peak={worst:?} mixer={sound:?} calls={isolated:?}",
                heard.len(),
                a.ground.cells.len()
            );
            oxel_audio::wav::write(&dir.join(format!("{name}-only.wav")), &samples).unwrap();
        }
    }
}
