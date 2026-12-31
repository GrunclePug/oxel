//! Record the motorcycle and pickup on the same throttle course. Run with
//! an output directory. Uses the vehicle solver, mixer and listener in memory.
use glam::{DQuat, DVec3};
use oxel_audio::{
    Listener, SAMPLE_RATE,
    live::{Mix, Path, Playback, impacts::Blow},
    wav,
};
use oxel_machine_sound::{Machine, Sound, Tick, Traffic};
use oxel_systems::ground::{Ground, Surface};
use oxel_vehicle::{Controls, Road, Vehicle, fleet};
use std::{env, fs, io::Write, path::PathBuf};

struct Paving;

impl Ground for Paving {
    fn sample(&self, _: f64, _: f64) -> Surface {
        Surface::default()
    }
}

impl Road for Paving {}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = PathBuf::from(env::args_os().nth(1).ok_or("supply an output directory")?);
    fs::create_dir_all(&out)?;
    oxel_machine_sound::prepare_recordings();
    for (name, build) in [("twin", fleet::motorcycle()), ("pickup", fleet::pickup())] {
        let mut road = Paving;
        let mut v = Vehicle::new(build).put(0., 0., 0., &road);
        let mut trace = fs::File::create(out.join(format!("{name}.csv")))?;
        writeln!(
            trace,
            "s,speed,throttle,rpm,load,gear,cut,coasting,locked,brake,omega,ratio"
        )?;
        let mut course = Vec::new();
        let mut drive = fs::File::create(out.join(format!("{name}-drive.csv")))?;
        writeln!(drive, "s,axle_rad_s,axle_nm,clutch_w")?;
        let mut gears = Vec::new();
        for frame in -60..60 * 16 {
            let t = f64::from(frame) / 60.;
            let throttle = if t < 3. {
                0.
            } else if t < 4. {
                0.58 * (t - 3.)
            } else if t < 9.5 {
                0.86
            } else if (13.0..14.5).contains(&t) {
                0.48
            } else {
                0.
            };
            v.step(
                1. / 60.,
                Controls {
                    throttle,
                    brake: t < 3.,
                    four_wheel_drive: false,
                    ..Default::default()
                },
                &mut road,
            );
            let m = Machine::vehicle(Path::default(), &v);
            let turn = DQuat::from_array(v.orientation);
            let pipe = Machine::engine_offsets(&v)[0];
            course.push((
                DVec3::from(v.position),
                DVec3::from(v.velocity),
                turn,
                pipe,
                m,
            ));
            if frame < 0 {
                continue;
            }
            let d = &v.power.drive;
            if let Some(link) = m.chain {
                writeln!(
                    drive,
                    "{t:.6},{:.3},{:.3},{:.3}",
                    link.omega, link.torque, link.slip
                )?;
                assert!(link.slip.is_finite() && link.slip >= 0.);
                if d.locked || d.gear <= 0 {
                    assert_eq!(link.slip, 0.);
                }
            }
            if gears.last() != Some(&d.gear) {
                gears.push(d.gear);
            }
            let wheel = v.wheels.last().ok_or("road vehicle has no wheels")?;
            writeln!(
                trace,
                "{t:.6},{:.4},{:.4},{:.1},{:.4},{},{:.4},{},{},{:.4},{:.3},{:.4}",
                v.speed(),
                d.motor.pedal.gas,
                d.crank * 60. / std::f64::consts::TAU,
                m.drive.load,
                d.gear,
                m.drive.cycle.cut,
                u8::from(m.drive.cycle.coasting),
                u8::from(d.locked),
                m.drive.cycle.brake,
                wheel.omega,
                d.ratio(&v.power.gears, v.power.is_low())
            )?;
        }
        println!("{name} gears {gears:?}, end speed {:.2} m/s", v.speed());
        let centre = course[9 * 60].0;
        for view in ["near", "rider", "pass"] {
            let mut pcm = Vec::new();
            let mut last = None;
            let mut tick = Tick::<1>::default();
            let (mut tx, mut play) = Playback::new(Traffic::<1>::default());
            for (i, &(pos, velocity, turn, pipe, mut m)) in course.iter().enumerate() {
                let (offset, speed) = match view {
                    "pass" => (pos - centre + DVec3::new(6., -1., 0.), velocity),
                    // The Rider eye relative to the sprung centre, also used as
                    // a matched open microphone for the pickup.
                    "rider" => (turn * DVec3::new(0., -0.80, 0.03), DVec3::ZERO),
                    _ => (DVec3::new(1.2, -1., 2.6), DVec3::ZERO),
                };
                if view == "near" {
                    m.chain = None;
                }
                m.path = Path::new(&Listener::default(), offset, speed, false);
                m.radiate(pipe, turn.inverse() * -offset, [false; 3]);
                if view != "near"
                    && last
                        .replace(m.drive.gear)
                        .is_some_and(|gear| gear != m.drive.gear)
                {
                    tick.events.push(m.path, Blow::lever());
                }
                tick.machines = [m];
                tick.sound = Sound {
                    tyres: if view == "near" { 0. } else { 1. },
                    weather: 0.,
                    ..Default::default()
                };
                tx.write((
                    tick,
                    Mix {
                        volume: 0.45,
                        speed: 1.,
                        level: true,
                        ..Default::default()
                    },
                ));
                let mut block = [0.; 1600];
                play.fill(&mut block);
                if i >= 60 {
                    pcm.extend(block);
                }
            }
            assert_eq!(pcm.len(), 32 * SAMPLE_RATE as usize);
            assert!(pcm.iter().all(|s| s.is_finite() && s.abs() <= 1.));
            wav::write(&out.join(format!("{name}-{view}.wav")), &pcm)?;
        }
    }
    Ok(())
}
