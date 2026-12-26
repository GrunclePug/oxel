//! What a coat costs: laying the texture over a shape, and a step in some situations.
//!
//! `cargo run --release -p oxel-coat --example cost`
use oxel_coat::{shapes::Mesh, *};
use oxel_systems::math::{Z, turn};
use std::{sync::Arc, time::Instant};

/// Milliseconds that this thread has had a processor, so that other programs do not
/// count. Where the system does not say, the time that passed.
struct Clock(Instant);
impl Clock {
    fn ms(&self) -> f64 {
        let ran = std::fs::read_to_string("/proc/thread-self/schedstat").ok();
        let ran = ran.and_then(|s| s.split(' ').next()?.parse::<f64>().ok());
        ran.map_or_else(|| self.0.elapsed().as_secs_f64() * 1e3, |ns| ns * 1e-6)
    }
}

fn lay(name: &str, mesh: &Mesh, pitch: f64) -> Arc<Surface> {
    let clock = Clock(Instant::now());
    let start = clock.ms();
    let surface = Surface::new(&mesh.corners, &mesh.triangles, pitch);
    println!(
        "{name}: {} triangles, {} tiles, laid in {:.0} ms",
        mesh.triangles.len(),
        surface.tiles(),
        clock.ms() - start
    );
    Arc::new(surface)
}
fn muddy(surface: &Arc<Surface>, base: Base) -> Coat {
    let mut coat = Coat::new(surface.clone(), base);
    coat.spread(Stuff::Mud, 9., 0.55, |_| true);
    coat.spread(Stuff::Gravel, 1., 0.6, |_| true);
    coat.spread(Stuff::Water, 4.5, 1., |_| true);
    coat
}
/// Mean, middle, 99th of a hundred and worst of the steps of three seconds, ms.
fn run(name: &str, mut coat: Coat, air: &Air, motion: impl Fn(f64) -> Motion) {
    let dt = 1. / 60.;
    let clock = Clock(Instant::now());
    let (mut gone, mut awake, mut rounds, mut spent) = (vec![], 0, 0, vec![]);
    for i in 0..180 {
        gone.clear();
        let motion = motion(f64::from(i) * dt);
        let start = clock.ms();
        coat.step(&motion, air, dt, &mut gone);
        spent.push(clock.ms() - start);
        awake += coat.stats().awake;
        rounds += coat.stats().rounds;
    }
    let mean = spent.iter().sum::<f64>() / 180.;
    spent.sort_by(f64::total_cmp);
    println!(
        "{name}: {mean:.2} ms, {:.2} in the middle, {:.2} at 99 %, {:.2} worst, {} of {} tiles \
         awake in {} rounds",
        spent[90],
        spent[178],
        spent[179],
        awake / 180,
        coat.stats().coated,
        rounds / 180
    );
}

fn main() {
    let drum = lay("drum", &Mesh::drum(0.34, 0.24, 0.008), 0.01);
    let plate = lay("plate", &Mesh::block([0.7, 0.012, 0.5], 0.01), 0.005);
    // As large as the body of a pickup from all sides.
    let body = lay("body", &Mesh::block([1.8, 1., 5.], 0.05), 0.02);
    let calm = Air::default();
    let spins = |w: f64| Motion {
        spin: [w, 0., 0.],
        ..Motion::default()
    };
    run(
        "clean drum, turning",
        Coat::new(drum.clone(), Base::RUBBER),
        &calm,
        |_| spins(40.),
    );
    run(
        "muddy drum, slow",
        muddy(&drum, Base::RUBBER),
        &calm,
        |_| spins(3.),
    );
    run(
        "muddy drum, steady",
        muddy(&drum, Base::RUBBER),
        &calm,
        |_| spins(40.),
    );
    run(
        "muddy drum, faster and faster",
        muddy(&drum, Base::RUBBER),
        &calm,
        |t| Motion {
            twist: [20., 0., 0.],
            ..spins(20. * t)
        },
    );
    let clouds = [Cloud::rain(25., [0.; 3])];
    let rain = Air {
        clouds: &clouds,
        ..calm
    };
    let leans = Motion {
        turn: turn(Z, 0.5),
        ..Motion::default()
    };
    run(
        "plate in the rain",
        Coat::new(plate, Base::PAINT),
        &rain,
        |_| leans,
    );
    run(
        "body in the rain",
        Coat::new(body.clone(), Base::PAINT),
        &rain,
        |_| Motion::default(),
    );
    run(
        "muddy body at rest",
        muddy(&body, Base::PAINT),
        &calm,
        |_| Motion::default(),
    );
}
