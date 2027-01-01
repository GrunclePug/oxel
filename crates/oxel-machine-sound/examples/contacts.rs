//! Reproducible impulses through the same event path as the lab.
mod common;
use glam::DVec3;
use oxel_audio::{
    Listener, SAMPLE_RATE,
    live::{
        Mix, Path, Playback,
        impacts::{Contact, Event, Material, Mud as Print, MudAction, Wade, WadeAction},
    },
};
use oxel_machine_sound::{Sound, Tick, Traffic};
use std::{env, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    use Material::*;
    let folder = PathBuf::from(env::args_os().nth(1).ok_or("supply a directory")?);
    std::fs::create_dir_all(&folder)?;
    let path = Path::new(&Listener::default(), -DVec3::Z * 3., DVec3::ZERO, false);
    for (name, surface) in [
        ("step-asphalt", Stone),
        ("step-gravel", Gravel),
        ("step-sand", Sand),
        ("step-dirt", Earth),
        ("step-mud", Mud),
        ("step-snow", Snow),
        ("step-puddle", Water),
        ("crate", Wood),
        ("wood", Wood),
        ("metal", Steel),
        ("car-rock", Panel),
        ("floor", Gravel),
        ("splash", Stone),
        ("hull", Panel),
    ] {
        let (mut tx, mut play) = Playback::new(Traffic::<0>::default());
        let mut pcm = Vec::new();
        let mut tick = Tick {
            sound: Sound {
                weather: 0.,
                ..Sound::default()
            },
            ..Tick::default()
        };
        for frame in 0..450 {
            let t = frame % 150;
            if name == "step-puddle" || name == "step-mud" {
                if matches!(frame % 60, 12 | 26) {
                    let lifting = frame % 60 == 26;
                    let strength = [1., 1.14, 0.87, 1.07][frame / 60 % 4];
                    let hit = if surface == Mud {
                        Event::Mud(Print {
                            action: if lifting {
                                MudAction::Pull
                            } else {
                                MudAction::Press
                            },
                            speed: 0.55 * strength,
                            area: 0.027,
                            load: 820. * strength,
                            sunk: 0.036,
                            water: 0.,
                            wetness: 0.9,
                        })
                    } else {
                        Event::Wade(Wade {
                            depth: 0.01,
                            speed: 1.6 * strength,
                            normal: 0.5 * strength,
                            area: 0.027,
                            spray: if lifting { 0. } else { strength },
                            gravity: 9.81,
                            when: 0.,
                            action: if lifting {
                                WadeAction::Leave
                            } else {
                                WadeAction::Enter
                            },
                        })
                    };
                    tick.events.record(path, hit);
                }
            } else if name.starts_with("step-") {
                if frame % 60 == 12 {
                    let strength = [1., 1.14, 0.87, 1.07][frame / 60 % 4];
                    tick.events.record(
                        path,
                        Event::Step {
                            surface,
                            mass: 76.,
                            speed: 1.6 * strength,
                            load: 820. * strength,
                            impulse: 820. * strength / 120.,
                            slip: 0.28 * strength,
                            sunk: 0.01,
                            wetness: 0.,
                        },
                    );
                }
            } else if name == "floor" {
                if frame > 10 && frame < 410 && (frame * 179 + frame * frame * 13) % 127 < 12 {
                    let count = (frame % 4 + 1) as u64;
                    tick.events.record(
                        path,
                        Event::Debris {
                            water: false,
                            count,
                            impulse: (0.04 + 0.012 * (frame % 11) as f64) * count as f64,
                        },
                    );
                }
            } else if name == "hull" {
                let crest = (1. - (t as f32 - 27.).abs() / 8.).max(0.);
                tick.water = oxel_machine_sound::Water {
                    path,
                    speed: 7.,
                    bow: 18_000. * crest,
                    spray: 0.24 * crest,
                    wash: 0.,
                };
            } else if t == 22 {
                let (other, kg, second, radius, speed) = match name {
                    "crate" => (Earth, 12., None, 0.46, 3.),
                    "metal" => (Steel, 3.5, Some(7.), 0.18, 2.9),
                    "wood" => (Wood, 2.5, Some(5.), 0.13, 2.4),
                    "car-rock" => (Stone, 1900., Some(425.), 1.4, 6.),
                    _ => (Water, 3., None, 0.07, 5.),
                };
                let speed = speed * [0.55, 1., 0.78, 0.65][frame / 150];
                tick.events.record(
                    path,
                    Event::Contact(Contact {
                        material: [surface, other],
                        mass: [Some(kg), second],
                        radius: [Some(radius), None],
                        size: [radius, 0.25],
                        impulse: speed * second.map_or(kg, |m| kg * m / (m + kg)),
                        speed,
                        wetness: if other == Water { 1. } else { 0. },
                    }),
                );
            }
            tx.write((
                tick,
                Mix {
                    volume: 0.45,
                    speed: 1.,
                    level: false,
                    ..Mix::default()
                },
            ));
            let mut out = [0.; 2 * SAMPLE_RATE as usize / 120];
            play.fill(&mut out);
            pcm.extend(out.into_iter().step_by(2));
        }
        common::write(&folder.join(format!("{name}.wav")), &mut pcm)?;
    }
    Ok(())
}
