//! File-only listening rig. The dyno sets speed except during cranking,
//! a forced stall, and an unloaded flare between gears.
mod support;
use glam::DVec3;
use oxel_audio::{
    Listener, SAMPLE_RATE,
    live::{Path, Scene},
};
use oxel_machine_sound::{Drive, Engine, Tick, Traffic};
use oxel_vehicle::burn::{
    gas::Gas,
    piston::{Make, Motor, Pedal, rpm},
};
use std::{env, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let folder = PathBuf::from(env::args_os().nth(1).ok_or("supply a directory")?);
    std::fs::create_dir_all(&folder)?;
    let gas = Gas::nasa();
    let pickup = Make::v6(&gas);
    let outboard = Make::marine(&gas, 0.002785, 4., 9., rpm(6200.));
    for name in [
        "start", "stall", "limit", "miss", "lift", "brake", "hub", "pull",
    ] {
        let (engine, make, pipe) = if name == "hub" {
            (Engine::Outboard, &outboard, 0.95)
        } else {
            (Engine::Pickup, &pickup, 3.74)
        };
        let mut motor = if name == "start" {
            Motor::new(Default::default())
        } else {
            Motor::running(Default::default())
        };
        let mut crank = if name == "start" { 0. } else { make.idle };
        let mut scene = Traffic::<1>::default();
        let mut tick = Tick::default();
        let mut samples = Vec::new();
        const DT: f64 = 1. / 240.;
        for i in 0..6 * 240 {
            let t = f64::from(i) * DT;
            let ramp = |a: f64, b: f64| ((t - a) / (b - a)).clamp(0., 1.);
            let mut pedal = Pedal {
                on: true,
                ..Default::default()
            };
            let mut gear = 2;
            let mut depth = 0.;
            match name {
                "start" => {
                    gear = 0;
                    pedal.starter = (0.35..1.55).contains(&t);
                    pedal.on = t >= 1.35;
                    crank = motor.turn(make, crank, |_| 0., DT).max(0.);
                }
                "stall" => {
                    let load = 260. * ramp(2., 2.6);
                    crank = motor.turn(make, crank, |_| load, DT).max(0.);
                }
                "limit" => {
                    pedal.gas = 1.;
                    crank = make.limit
                        * (0.66 + 0.34 * ramp(0., 1.5) + 0.016 * libm::sin(39. * t)
                            - 0.25 * ramp(4.5, 6.));
                }
                "miss" => {
                    pedal.gas = 0.88;
                    if t < 2. {
                        crank = rpm(2100. + 1100. * t);
                    } else if t < 2.85 {
                        gear = 0;
                        crank = motor.turn(make, crank, |_| 0., DT);
                    } else {
                        gear = 3;
                        crank = rpm(5800. - 3100. * ramp(2.85, 3.25) + 950. * ramp(3.25, 6.));
                    }
                }
                "lift" | "brake" => {
                    if t < 2. {
                        pedal.gas = if name == "lift" { 1. } else { 0.56 };
                    }
                    crank = rpm(4000. + 900. * ramp(0., 2.) - 3800. * ramp(2., 6.));
                }
                "hub" => {
                    depth = 0.32 * (ramp(1.2, 1.8) - ramp(4.2, 4.8));
                    crank = rpm(3200.);
                    pedal.gas = 0.65;
                }
                _ => {
                    crank = rpm(1900. + 3650. * ramp(0., 6.));
                    pedal.gas = 1.;
                }
            }
            let made = motor.step(make, pedal, motor.air, crank, DT);
            let m = &mut tick.machines[0];
            m.drive = Drive::piston(engine, make, &motor, crank, gear, pipe, depth > 0.);
            if depth > 0. {
                // Match the outboard's default cooled leg and idle relief.
                let density = motor.air.pressure / (motor.air.gas * 353.15);
                let total = (made.air + made.fuel) / density;
                let relief = 2e-4 * (2. * 1000. * 9.81 * depth / density).sqrt();
                m.drive.discharge(total, (total - relief).max(0.));
            }
            let path = |z, wet| Path::new(&Listener::default(), -DVec3::Z * z, DVec3::ZERO, wet);
            m.path = path(3., false);
            m.engine_paths = Some([
                path(1.8, depth > 0.),
                path(1.8 + pipe, false),
                path(1.5 + pipe, false),
            ]);
            if i % 24 == 0 {
                println!(
                    "{name} {t:.2} {:.0} {:.3} {:.4} {:.4} {:.1} {:.0}",
                    crank / rpm(1.),
                    m.drive.load,
                    made.air,
                    made.fuel,
                    made.torque,
                    made.exhaust
                );
            }
            scene.tune(&tick);
            for _ in 0..SAMPLE_RATE / 240 {
                samples.extend(scene.sample());
            }
        }
        support::write(&folder.join(format!("{name}.wav")), &mut samples)?;
    }
    Ok(())
}
