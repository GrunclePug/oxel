//! Print five drives and a dyno sweep as 48 kHz stereo WAVs into the given directory. The pickup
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
    support::write(&folder.join("sweep.wav"), &mut sweep())?;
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
                Machine::engine_offsets(&v).map(|p| glam::DQuat::from_array(v.orientation) * p),
            ));
            if gears.last() != Some(&v.power.drive.gear) {
                gears.push(v.power.drive.gear);
            }
        }
        let middle = positions[240].0;
        for (i, (position, velocity, mut machine, offsets)) in positions.into_iter().enumerate() {
            let pass = name == "passing-by";
            let (at, relative) = if pass {
                listener.forward = DVec3::X;
                listener.right = DVec3::Z;
                (position - middle + DVec3::new(5., -1., 0.), velocity)
            } else {
                (DVec3::new(0., -1., -6.), DVec3::ZERO)
            };
            machine.path = Path::new(&listener, at, relative, false);
            machine.engine_paths =
                Some(offsets.map(|p| Path::new(&listener, at + p, relative, false)));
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

/// A stationary pickup on a dyno. Use the same speed and load trace to
/// compare induction, shifts and overrun without road or tyre noise.
fn sweep() -> Vec<f32> {
    use oxel_audio::live::Scene;
    use oxel_machine_sound::Drive;
    let points = [
        (0., 650., 0.),
        (1.6, 650., 0.),
        (1.7, 800., 0.7),
        (2., 1500., 1.),
        (4.6, 4700., 1.),
        (4.7, 4600., 0.),
        (5., 2900., 0.),
        (5.1, 2900., 1.),
        (8.2, 4600., 1.),
        (8.3, 4500., 0.),
        (8.6, 3200., 0.),
        (8.7, 3200., 0.6),
        (10., 3500., 0.6),
        (10.1, 3500., 0.),
        (12.5, 1500., 0.),
        (14., 700., 0.),
    ];
    let mut scene = Traffic::<1>::default();
    let mut tick = Tick::default();
    tick.machines[0].path = Path::new(&Listener::default(), -3. * DVec3::Z, DVec3::ZERO, false);
    let mut samples = Vec::new();
    for pair in points.windows(2) {
        let (a, low, off): (f32, f32, f32) = pair[0];
        let (b, high, on) = pair[1];
        let ticks = ((b - a) * 240.).round() as usize;
        for i in 0..ticks {
            let t = i as f32 / ticks as f32;
            tick.machines[0].drive = Drive {
                hz: (low + (high - low) * t) * 6. / 120.,
                load: off + (on - off) * t,
                pipe: 4.11,
                ..Default::default()
            };
            scene.tune(&tick);
            for _ in 0..oxel_audio::SAMPLE_RATE / 240 {
                samples.extend(scene.sample());
            }
        }
    }
    samples
}
