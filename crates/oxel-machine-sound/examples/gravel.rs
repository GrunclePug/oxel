//! Matched pickup listening tests through the exterior mixer. Prescribe
//! wheel motion so both versions see exactly the same pickup contacts.
mod common;
use glam::DVec3;
use oxel_audio::{
    Listener, SAMPLE_RATE,
    live::{Mix, Path, Playback},
};
use oxel_machine_sound::{Machine, Sound, Tick, Traffic};
use oxel_vehicle::{Vehicle, fleet};
use std::{env, path::PathBuf};

const HZ: usize = 120;
const RATE: usize = SAMPLE_RATE as usize;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let folder = PathBuf::from(env::args_os().nth(1).ok_or("supply a directory")?);
    for (name, material, wetness) in [
        ("asphalt", 0, 0.),
        ("wet", 0, 1.),
        ("gravel-2", 1, 0.),
        ("sand", 2, 0.),
        ("dirt", 3, 0.),
        ("mud", 4, 0.9),
        ("snow", 5, 0.),
    ] {
        let folder = folder.join(name);
        for (mix, engine) in [("mix", 1.), ("tyres", 0.)] {
            let folder = folder.join(mix);
            std::fs::create_dir_all(&folder)?;
            let mut pickup = Vehicle::new(fleet::pickup());
            let path = Path::new(&Listener::default(), -DVec3::Z * 3., DVec3::ZERO, false);
            for (name, speed) in [
                ("roll-05", 5.),
                ("roll-15", 15.),
                ("roll-25", 25.),
                ("spin", 2.),
                ("slide", 20.),
            ] {
                let (mut tx, mut play) = Playback::new(Traffic::<1>::default());
                let mut pcm = Vec::new();
                for step in 0..(5 * HZ + HZ / 2) {
                    let t = step as f64 / HZ as f64 - 0.5;
                    let hub = if name == "slide" {
                        (speed - 5.5 * (t - 0.7).max(0.)).max(0.)
                    } else {
                        speed
                    };
                    let spin = if name == "spin" {
                        ((t - 0.5) * 2.).clamp(0., 1.) * (4.5 - t).clamp(0., 1.)
                    } else {
                        0.
                    };
                    for w in &mut pickup.wheels {
                        let tread = match name {
                            "spin" if w.mount.at[2] < 0. => hub + 25. * spin,
                            "slide" => hub * (1. - (t - 0.6) * 10.).clamp(0., 1.),
                            _ => hub,
                        };
                        w.grounded = true;
                        w.normal_load = w.mount.load();
                        w.material = material;
                        w.cargo.moisture = wetness;
                        w.patches[0].forward = DVec3::Z.to_array();
                        w.patches[0].normal = DVec3::Y.to_array();
                        w.velocity = (hub * DVec3::Z).to_array();
                        w.omega = tread / w.mount.tyre.radius;
                        w.slip = (tread - hub) / hub.max(tread).max(0.01);
                    }
                    // Use the pickup gear ratios and the same crank and charge
                    // history on every road. Release the clutch as the wheels lock.
                    let gear = match name {
                        "roll-25" => 5,
                        "roll-15" | "slide" => 3,
                        _ => 1,
                    };
                    let omega = pickup.wheels.iter().map(|w| w.omega).sum::<f64>()
                        / pickup.wheels.len() as f64;
                    let power = &mut pickup.power;
                    let drive = &mut power.drive;
                    drive.gear = gear;
                    drive.crank = (omega * power.gears.ratio(gear, false)).max(power.make.idle);
                    let charge = if name == "slide" && t > 0.6 {
                        0.30
                    } else {
                        0.46 + 0.45 * spin
                    };
                    drive.motor.p = charge * drive.motor.air.pressure;
                    let tick = Tick {
                        machines: [Machine::vehicle(path, &pickup)],
                        sound: Sound {
                            engine,
                            weather: 0.,
                            ..Sound::default()
                        },
                        ..Default::default()
                    };
                    tx.write((
                        tick,
                        Mix {
                            volume: 0.45,
                            speed: 1.,
                            level: engine > 0.,
                            ..Mix::default()
                        },
                    ));
                    let mut out = [0.; 2 * RATE / HZ];
                    play.fill(&mut out);
                    if t >= 0. {
                        pcm.extend(out.into_iter().step_by(2));
                    }
                }
                common::write(&folder.join(format!("{name}.wav")), &mut pcm)?;
            }
        }
    }
    Ok(())
}
