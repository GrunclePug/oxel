//! Matched tyre-only listening tests through the exterior mixer. Prescribe
//! wheel motion so both versions see exactly the same pickup contacts.
use glam::DVec3;
use oxel_audio::{
    Listener, SAMPLE_RATE,
    live::{Mix, Path, Playback},
    wav,
};
use oxel_machine_sound::{Machine, Sound, Tick, Traffic};
use oxel_vehicle::{Vehicle, fleet};
use std::{env, path::PathBuf};

const HZ: usize = 120;
const RATE: usize = SAMPLE_RATE as usize;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let folder = PathBuf::from(env::args_os().nth(1).ok_or("supply a directory")?);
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
            for w in &mut pickup.wheels {
                let tread = match name {
                    "spin" if w.mount.at[2] < 0. => {
                        hub + 25. * ((t - 0.5) * 2.).clamp(0., 1.) * (4.5 - t).clamp(0., 1.)
                    }
                    "slide" => hub * (1. - (t - 0.6) * 10.).clamp(0., 1.),
                    _ => hub,
                };
                w.grounded = true;
                w.normal_load = w.mount.load();
                w.material = 1;
                w.patches[0].forward = DVec3::Z.to_array();
                w.patches[0].normal = DVec3::Y.to_array();
                w.velocity = (hub * DVec3::Z).to_array();
                w.omega = tread / w.mount.tyre.radius;
                w.slip = (tread - hub) / hub.max(tread).max(0.01);
            }
            let tick = Tick {
                machines: [Machine::vehicle(path, &pickup)],
                sound: Sound {
                    engine: 0.,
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
                    ..Mix::default()
                },
            ));
            let mut out = [0.; 2 * RATE / HZ];
            play.fill(&mut out);
            if t >= 0. {
                pcm.extend(out);
            }
        }
        let frames = pcm.len() / 2;
        for (i, frame) in pcm.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let fade = (i.min(frames - 1 - i) as f32 / (0.02 * RATE as f32)).min(1.);
            for s in frame {
                *s *= fade;
            }
        }
        let rms = (pcm.iter().map(|s| s * s).sum::<f32>() / pcm.len() as f32).sqrt();
        let peak = pcm.iter().copied().map(f32::abs).fold(0., f32::max);
        assert!(rms > 0.);
        let gain = (0.1 / rms).min(0.98 / peak);
        println!(
            "{name}: raw RMS {rms:.5}, gain {gain:.3}, peak {:.3}",
            peak * gain
        );
        for s in &mut pcm {
            *s *= gain;
        }
        wav::write(&folder.join(format!("{name}.wav")), &pcm)?;
    }
    Ok(())
}
