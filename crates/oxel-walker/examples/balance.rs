//! One CPU thread, the whole walker (including its rendered bones) on a
//! force plate. No window, ground evolution, renderer or frame pacing.
use oxel_ground::{Contact, Ground, Location};
use oxel_systems::ground::Surface;
use oxel_walker::{Intent, Person};
use std::{hint::black_box, time::Instant};
#[derive(Default)]
struct Plate {
    load: f64,
}
impl Ground for Plate {
    fn sample(&self, _: f64, _: f64) -> Surface {
        Surface::default()
    }
    fn apply(&mut self, c: Contact) {
        self.load += c.normal_load * c.dt;
    }
}
fn main() {
    let n = std::env::args()
        .nth(1)
        .map_or(10, |s| s.parse::<u32>().expect("positive reps"));
    for hz in [30, 60, 144] {
        for scene in ["run", "shove", "throw"] {
            let mut times = vec![];
            let mut sum = 0.;
            let mut fallen = 0;
            let mut ticks = 0;
            for rep in 0..=n {
                let mut p = Person::new(Location::ZERO, 0.);
                let mut plate = Plate::default();
                let h = 1. / f64::from(hz);
                for _ in 0..hz {
                    p.meet(&mut plate, Location::ZERO, h);
                }
                match scene {
                    "run" => {
                        p.intent = Intent {
                            go: [0., 1.],
                            run: true,
                            ..Intent::default()
                        }
                    }
                    "shove" => p.shove([0., 0., 330.], 0.4),
                    _ => p.release(
                        Location::new(0., 1.45, 0.),
                        0.,
                        [0.5, 1., 7.],
                        oxel_systems::math::turn([1., 0., 0.], 0.46),
                        [1.6, -0.5, 0.3],
                    ),
                }
                let mut agg = 0.;
                let mut count = 0;
                for _ in 0..hz * 4 {
                    let before = p.lies();
                    let t = Instant::now();
                    p.meet(&mut plate, Location::ZERO, h);
                    let pose = black_box(p.shown().pose());
                    let micros = t.elapsed().as_secs_f64() * 1e6;
                    if rep > 0 && (before || scene == "run") {
                        times.push(micros);
                    }
                    if p.lies() {
                        count += 1;
                    }
                    agg += pose.place.local[1] + pose.joints[4].at[1];
                }
                if rep > 0 {
                    sum += agg + plate.load;
                    fallen += count;
                    ticks += hz * 4;
                }
            }
            assert!(sum.is_finite() && (scene == "run" || fallen > 0));
            times.sort_unstable_by(f64::total_cmp);
            println!(
                "{scene} {hz} Hz, {fallen}/{ticks} down, {} timed, p50 {:.2} p95 {:.2} us/step, checksum {sum:.4}",
                times.len(),
                times[times.len() / 2],
                times[95 * times.len() / 100]
            );
        }
    }
}
