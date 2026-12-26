//! What a wheel that rolls over soft ground takes along and throws.
use oxel_coat::{shapes::Mesh, *};
use oxel_systems::math::{Vec3, X, turn};
use std::sync::Arc;

struct Flat(Stock, f64);
impl Bed for Flat {
    fn under(&self, at: Vec3) -> Option<Under> {
        Some(Under {
            ground: -at[1],
            water: f64::NEG_INFINITY,
            flow: [0.; 3],
            murk: [0.; 4],
        })
    }
    fn top(&self, _: Vec3, deep: f32) -> (Stock, f32) {
        (self.0.scaled(deep), 15.)
    }
    fn take(&mut self, _: Vec3, kg: [f64; STUFFS]) -> [f64; STUFFS] {
        self.1 += kg.iter().sum::<f64>();
        kg
    }
    fn give(&mut self, _: Vec3, _: Vec3, kg: [f64; STUFFS]) {
        self.1 -= kg.iter().sum::<f64>();
    }
}
fn main() {
    let drum = Mesh::drum(0.44, 0.28, 0.04);
    let drum = Arc::new(Surface::new(&drum.corners, &drum.triangles, 0.02));
    // The strips of the lab: dirt, dry and damp, and mud.
    for (name, parts, moisture) in [
        ("dry dirt", [0.06, 0.1, 0.84, 0.], 0.03),
        ("damp dirt", [0.06, 0.1, 0.84, 0.], 0.12),
        ("moist dirt", [0.06, 0.1, 0.84, 0.], 0.5),
        ("mud", [0.04, 0.06, 0.25, 0.65f32], 0.85),
        ("wet mud", [0.04, 0.06, 0.25, 0.65], 1.),
    ] {
        let mut lies = Stock {
            soil: 1.,
            set: f32::from(moisture > 0.25),
            ..Stock::default()
        };
        let mut solid = 0.;
        for (k, stuff) in [Stuff::Gravel, Stuff::Sand, Stuff::Dirt, Stuff::Mud]
            .into_iter()
            .enumerate()
        {
            lies.kg[k] = parts[k] * stuff.density() * stuff.loose();
            solid += lies.kg[k] / stuff.density();
        }
        lies.kg[Stuff::Water as usize] = moisture * (1. - solid) * 1000.;
        for v in [3f64, 6., 12., 22.] {
            let mut coat = Coat::new(drum.clone(), Base::RUBBER);
            let mut bed = Flat(lies, 0.);
            let mut gone = vec![];
            let dt = 1. / 60.;
            let (mut angle, mut kg, mut up, mut pieces) = (0., 0., 0., 0);
            let steps = 240;
            let mut start = 0.;
            for i in 0..steps {
                let motion = Motion {
                    at: [0., 0.44 - 0.03, v * i as f64 * dt],
                    turn: turn(X, angle),
                    velocity: [0., 0., v],
                    spin: [v / 0.44, 0., 0.],
                    ..Motion::default()
                };
                dip(&mut coat, &motion, &mut bed, dt);
                coat.step(
                    &motion,
                    &Air {
                        humidity: 1.,
                        ..Air::default()
                    },
                    dt,
                    &mut gone,
                );
                angle += v / 0.44 * dt;
                if i < steps / 2 {
                    gone.clear();
                    start = bed.1;
                    continue;
                }
                pieces += gone.len();
                for p in gone.drain(..) {
                    kg += p.kg();
                    up += p.kg() * f64::from(u8::from(p.velocity[1] > 1.));
                }
            }
            let time = 0.5 * steps as f64 * dt;
            println!(
                "{name:10} {v:4.0} m/s: takes {:6.2} kg/s, throws {:6.2} ({:3.0} % upwards, {:5.0} pieces a tick), carries {:.3} kg",
                (bed.1 - start) / time,
                kg / time,
                100. * up / kg.max(1e-9),
                pieces as f64 / (0.5 * steps as f64),
                coat.kg()
            );
        }
    }
}
