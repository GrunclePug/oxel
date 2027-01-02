//! Listen along one walk with and without a wall between the truck and the path.
use glam::DVec3;
use oxel_audio::{
    Listener, SAMPLE_RATE,
    live::{Mix, Path, Playback},
    occlusion::{Screen, obstruction},
};
use oxel_machine_sound::{Drive, Engine, Machine, Tick, Traffic};
use oxel_vehicle::burn::piston::{Motor, Pedal};
use oxel_vehicle::{Vehicle, fleet};

pub fn walk(wall: bool) -> Vec<f32> {
    let truck = Vehicle::new(fleet::pickup());
    let make = &truck.power.make;
    let offsets = Machine::engine_offsets(&truck);
    let pipe = offsets[0].distance(offsets[1]);
    let mut motor = Motor::running(Default::default());
    let mut crank = make.idle;
    let mut screen = Screen::default();
    let centre = DVec3::new(0., -0.8, -8.);
    let velocity = DVec3::X * 1.55;
    let (mut tx, mut playback) = Playback::new(Traffic::<1>::default());
    let mut pcm = vec![0.; 2 * SAMPLE_RATE as usize * 10];
    for (i, frame) in pcm.chunks_mut(800).enumerate() {
        let t = i as f64 * 400. / f64::from(SAMPLE_RATE);
        let dt = frame.len() as f64 / (2. * f64::from(SAMPLE_RATE));
        let ears = Listener {
            pos: velocity * (t - 5.),
            ..Default::default()
        };
        let fraction = screen.update(t, || {
            obstruction(&ears, centre, |a, b| {
                // A 4.5 m wide wall, 3.2 m high, 2.1 m from the footpath.
                let p = a.lerp(b, (-2.1 - a.z) / (b.z - a.z));
                wall && p.x.abs() <= 2.25 && (-1.65..1.55).contains(&p.y)
            })
        });
        let blip = [1.05, 4.40, 7.75]
            .iter()
            .any(|&start| (start..start + 0.24).contains(&t));
        let pedal = Pedal {
            on: true,
            gas: if blip { 0.32 } else { 0. },
            starter: false,
        };
        crank = motor.turn(make, crank, |_| 0., dt).max(0.);
        motor.step(make, pedal, motor.air, crank, dt);
        let mut tick = Tick::<1>::default();
        let vehicle = &mut tick.machines[0];
        vehicle.drive = Drive::piston(Engine::Pickup, make, &motor, crank, 0, pipe, false);
        vehicle.engine_paths = Some(
            offsets.map(|p| Path::new(&ears, centre + p, -velocity, false).occluded(fraction)),
        );
        tx.write((
            tick,
            Mix {
                speed: 1.,
                volume: tick.sound.volume as f32,
                level: tick.sound.level,
                ..Default::default()
            },
        ));
        playback.fill(frame);
    }
    pcm
}
