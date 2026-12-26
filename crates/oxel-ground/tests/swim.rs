//! What a light body gets from still water.
use oxel_ground::{Column, Controls, Domain, Ground, Guest, Immersion, Location, systems::TICK};

/// A round log of 30 cm by 20 cm that only moves along Z.
struct Log {
    mass: f64,
    at: f64,
    speed: f64,
}
impl Guest for Log {
    fn at(&self) -> Location {
        Location::new(0., 0., self.at)
    }
    fn meet(&mut self, ground: &mut dyn Ground, origin: Location, dt: f64) {
        let [x, y, z] = Location::new(0.05, 0.5, self.at).relative_to(origin);
        let push = ground.immerse(Immersion {
            position: [x, y, z],
            velocity: [0., 0., self.speed],
            axle: [1., 0., 0.],
            forward: [0., 0., 1.],
            up: [0., 1., 0.],
            radius: 0.1,
            width: 0.3,
            mobility: 1. / self.mass,
            dt,
            ..Immersion::default()
        });
        self.speed += push.impulse[2] / self.mass;
        self.at += self.speed * dt;
    }
}

/// Thrown flat into still water, it only gets slower, however light it is.
#[test]
fn still_water_gives_a_light_log_no_speed() {
    for mass in [0.2, 1., 5., 50.] {
        let pond = |_: [f64; 2]| Column {
            hardness: 1.,
            joints: 0.,
            water_level: Some(0.5),
            ..Column::default()
        };
        let mut world = Domain::new_box(pond, [[-2.; 2], [2., 6.]]);
        let mut log = Log {
            mass,
            at: 0.,
            speed: 10.,
        };
        for tick in 0..60 {
            let before = log.speed;
            world.step_among(
                TICK,
                Controls::default(),
                Some(Location::ZERO),
                &mut [&mut log],
            );
            // The wave that it drew may push it on a little once it is slow.
            let most = before.abs().max(0.6);
            assert!(
                log.speed.abs() <= most * 1.0001,
                "{mass} kg, tick {tick}: {before} to {} m/s",
                log.speed
            );
        }
    }
}
