//! The same pedal test for the listening copy and the level measurement.
use glam::DVec3;
use oxel_audio::{
    Listener, SAMPLE_RATE,
    live::{Mix, Path, Playback},
};
use oxel_machine_sound::{Drive, Engine, Machine, Tick, Traffic};
use oxel_vehicle::burn::piston::{Motor, Pedal, rpm};
use oxel_vehicle::{Vehicle, fleet};

/// A cold start, a free blip, the same engine against a brake, and key off.
pub fn neutral() -> Vec<f32> {
    let vehicle = Vehicle::new(fleet::pickup());
    let make = &vehicle.power.make;
    let paths = Machine::engine_offsets(&vehicle)
        .map(|p| Path::new(&Listener::default(), p + 7. * DVec3::Z, DVec3::ZERO, false));
    let (mut tx, mut playback) = Playback::new(Traffic::<1>::default());
    let mut motor = Motor::new(Default::default());
    let mut crank = 0.;
    let mut tick = Tick::<1>::default();
    tick.machines[0].engine_paths = Some(paths);
    let mut pcm = vec![0.; 2 * SAMPLE_RATE as usize * 10];
    for (i, frame) in pcm.chunks_mut(800).enumerate() {
        let t = i as f64 * 400. / f64::from(SAMPLE_RATE);
        let dt = frame.len() as f64 / (2. * f64::from(SAMPLE_RATE));
        let standing = (5.5..7.1).contains(&t);
        let gas = if (2.3..2.75).contains(&t) {
            0.45
        } else if standing {
            0.68
        } else {
            0.
        };
        let pedal = Pedal {
            on: (0.4..8.2).contains(&t),
            starter: (0.4..1.).contains(&t),
            gas,
        };
        let brake = |w: f64| if standing { 0.012 * w * w.abs() } else { 0. };
        crank = motor.turn(make, crank, brake, dt).max(0.);
        if !pedal.on && crank < rpm(80.) {
            crank = 0.;
        }
        motor.step(make, pedal, motor.air, crank, dt);
        tick.machines[0].drive = Drive::piston(
            Engine::Pickup,
            make,
            &motor,
            crank,
            i32::from(standing),
            4.3,
            false,
        );
        tx.write((
            tick,
            Mix {
                volume: tick.sound.volume as f32,
                speed: 1.,
                level: tick.sound.level,
                ..Default::default()
            },
        ));
        playback.fill(frame);
    }
    pcm
}
