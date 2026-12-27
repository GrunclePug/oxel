//! Print five short 48 kHz stereo WAVs into the given directory. The pickup
//! drives on a plane with the same engine, gearbox and contacts as in the game.
mod support;
use glam::DVec3;
use oxel_audio::{
    Listener,
    live::{Mix, Path, Playback},
};
use oxel_machine_sound::{Machine, Tick, Traffic};
use oxel_systems::ground::{Ground, Surface};
use oxel_vehicle::{Controls, Road, Vehicle, fleet};
use std::{env, path::PathBuf};

struct Lane {
    grade: f64,
    material: u32,
}
impl Ground for Lane {
    fn sample(&self, _: f64, z: f64) -> Surface {
        Surface {
            height: self.grade * z,
            normal: DVec3::new(0., 1., -self.grade).normalize().to_array(),
            material: self.material,
            ..Surface::default()
        }
    }
}
impl Road for Lane {}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let folder = PathBuf::from(env::args_os().nth(1).ok_or("supply a directory")?);
    std::fs::create_dir_all(&folder)?;
    for (name, grade, material, power, warm) in [
        ("idle", 0., 0, 0., 60),
        ("pulling-away", 0., 0, 1., 120),
        ("uphill", 0.16, 0, 0.85, 60),
        ("gravel", 0., 1, 0.45, 200),
        ("passing-by", 0., 0, 0.65, 300),
    ] {
        let mut lane = Lane { grade, material };
        let mut v = Vehicle::new(fleet::pickup()).put(0., 0., 0., &lane);
        let (mut tx, mut play) = Playback::new(Traffic::<1>::default());
        let mut pcm = Vec::new();
        let mut listener = Listener::default();
        let mut positions = Vec::new();
        let mut gears = Vec::new();
        for step in 0..warm + 360 {
            let throttle = if name == "pulling-away" && step < warm + 35 {
                0.
            } else {
                power
            };
            v.step(
                1. / 60.,
                Controls {
                    throttle,
                    ..Default::default()
                },
                &mut lane,
            );
            // Start the delayed pass a second before the excerpt so the sound
            // of the distant pickup is already crossing the road.
            if step < warm - 60 {
                continue;
            }
            positions.push((
                DVec3::from(v.position),
                DVec3::from(v.velocity),
                Machine::vehicle(Path::default(), &v),
            ));
            if gears.last() != Some(&v.power.drive.gear) {
                gears.push(v.power.drive.gear);
            }
        }
        let middle = positions[240].0;
        for (i, (position, velocity, mut machine)) in positions.into_iter().enumerate() {
            let pass = name == "passing-by";
            let (at, relative) = if pass {
                listener.forward = DVec3::X;
                listener.right = DVec3::Z;
                (position - middle + DVec3::new(5., -1., 0.), velocity)
            } else {
                (DVec3::new(0., -1., -6.), DVec3::ZERO)
            };
            machine.path = Path::new(&listener, at, relative, false);
            let tick = Tick {
                machines: [machine],
                ..Default::default()
            };
            let mix = Mix {
                volume: tick.sound.volume as f32,
                speed: 1.,
                level: true,
                muted: i == 419,
                ..Default::default()
            };
            tx.write((tick, mix));
            let mut out = [0.; 1600];
            play.fill(&mut out);
            if i >= 60 {
                if i == 60 {
                    for (j, frame) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                        for s in frame {
                            *s *= j as f32 / 800.;
                        }
                    }
                }
                pcm.extend(out);
            }
        }
        println!("{name}  {gears:?}  {:.1} m/s at the end", v.speed());
        support::write(&folder.join(format!("{name}.wav")), &mut pcm)?;
    }
    Ok(())
}
