//! Six-second comparisons at the game's default mix. These drive the sound
//! controls directly, so each change can be heard in isolation.
mod support;
use glam::DVec3;
use oxel_audio::{
    Listener,
    live::{
        Mix, Path, Playback,
        impacts::{Blow, Event, Material},
    },
};
use oxel_machine_sound::{Fire, Road, Tick, Traffic, Water};
use std::{env, path::PathBuf};

fn path(x: f64, distance: f64) -> Path {
    Path::new(
        &Listener::default(),
        DVec3::new(x, 0., -distance),
        DVec3::ZERO,
        false,
    )
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let folder = PathBuf::from(env::args_os().nth(1).ok_or("supply a directory")?);
    std::fs::create_dir_all(&folder)?;
    for name in [
        "surfaces",
        "knocks",
        "skid-and-shift",
        "bow-and-wake",
        "rain-and-dive",
        "launch",
        "fire",
        "timber-and-tools",
    ] {
        let (mut tx, mut play) = Playback::new(Traffic::<1>::default());
        let mut pcm = Vec::new();
        let mut tick = Tick::default();
        let mut mix = Mix {
            speed: 1.,
            level: true,
            ..Mix::default()
        };
        for i in 0..360 {
            let t = i as f32 / 60.;
            mix.volume = tick.sound.volume as f32 * (5. * t).min(1.) * (5. * (6. - t)).min(1.);
            mix.muted = i == 359;
            let mut strike = |x, b| tick.events.push(path(x, 1.5), b);
            match name {
                "surfaces" => {
                    if i % 30 == 10 {
                        let what = [
                            Material::Stone,
                            Material::Gravel,
                            Material::Sand,
                            Material::Earth,
                            Material::Mud,
                            Material::Snow,
                        ][i / 60];
                        let side = if i % 60 < 30 { -0.25 } else { 0.25 };
                        strike(side, Blow::boot(what, 80., 1.7, 870.));
                    }
                }
                "knocks" => match i {
                    27 | 92 => {
                        let j = if i == 27 { 3. } else { 18. };
                        strike(-1., Blow::hit(Material::Wood, 0.31, j, 1.5));
                        strike(-1., Blow::hit(Material::Stone, 0.31, j, 1.5));
                    }
                    143 | 207 => strike(
                        0.,
                        Blow::hit(Material::Steel, if i == 143 { 0.09 } else { 0.52 }, 2., 2.),
                    ),
                    250 | 262 | 267 | 293 | 309 | 312 | 320 => tick.events.record(
                        path(1., 1.5),
                        Event::Debris {
                            water: false,
                            count: 1,
                            impulse: 0.035 + (i % 7) as f64 * 0.013,
                        },
                    ),
                    _ => {}
                },
                "skid-and-shift" => {
                    let m = &mut tick.machines[0];
                    m.path = path(0., 3.);
                    let slip = ((t - 1.8) * 5.).clamp(0., 1.) * ((4.7 - t) * 2.).clamp(0., 1.);
                    m.road = Road {
                        speed: 18. - 2. * t,
                        slip: slip * 7.,
                        weight: [1., 0., 0., 0., 0., 0.],
                        ..Road::default()
                    };
                    if i == 50 || i == 309 {
                        strike(0.2, Blow::lever());
                    }
                }
                "bow-and-wake" | "rain-and-dive" => {
                    let dive = name == "rain-and-dive";
                    mix.underwater = dive && (2.0..4.6).contains(&t);
                    tick.weather.rain = if dive { 0.009 } else { 0. };
                    tick.weather.water = true;
                    let power = if dive {
                        0.14
                    } else {
                        (0.52 * t).min(1.) * ((4.1 - t) * 4.).clamp(0., 1.)
                    };
                    let splash = ((t - 2.8) * 8.).abs().min(1.);
                    tick.water = Water {
                        path: path(-1., 4.),
                        speed: 11. * power,
                        bow: 6000. * power,
                        spray: power * (0.11 + 0.8 * (1. - splash)),
                        wash: 32_000. * power,
                    };
                }
                "launch" => {
                    let power = ((t - 0.45) * 8.).clamp(0., 1.) * ((4.6 - t) * 10.).clamp(0., 1.);
                    tick.fire[0] = Fire {
                        path: path(12., 65.),
                        jet: 1.5e9 * power,
                        heat: 8e8 * power,
                        width: 1.6,
                    };
                }
                "fire" => {
                    tick.fire[0] = Fire {
                        path: path(0.8, 3.),
                        jet: 0.,
                        heat: 95_000.,
                        width: 0.45,
                    }
                }
                "timber-and-tools" => match i {
                    21 | 55 | 83 => strike(-1., Blow::saw(0.28)),
                    134 => strike(-1., Blow::fracture(0.28, 1250., false)),
                    189 => strike(0., Blow::hit(Material::Wood, 0.5, 120., 3.)),
                    242 => strike(0.7, Blow::lever()),
                    263..=320 if i % 5 == 0 => {
                        strike(0.7, Blow::hit(Material::Steel, 0.055, 1.4, 3.))
                    }
                    _ => {}
                },
                _ => unreachable!(),
            }
            tx.write((tick, mix));
            let mut block = [0.; 1600];
            play.fill(&mut block);
            pcm.extend(block);
        }
        support::write(&folder.join(format!("{name}.wav")), &mut pcm)?;
    }
    Ok(())
}
