//! What a coat costs: laying the texture over a shape, and a step in some situations.
//!
//! `cargo run --release -p oxel-coat --example cost`
use oxel_coat::{shapes::Mesh, *};
use oxel_systems::math::{X, Z, turn};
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

/// Flat mud without an end.
struct Mud;
impl Bed for Mud {
    fn under(&self, at: [f64; 3]) -> Option<Under> {
        Some(Under {
            ground: -at[1],
            water: f64::NEG_INFINITY,
            flow: [0.; 3],
            murk: [0.; 4],
        })
    }
    fn top(&self, _: [f64; 3], deep: f32) -> (Stock, f32) {
        let mut lies = Stock {
            soil: 1.,
            set: 1.,
            ..Stock::default()
        };
        lies.kg[Stuff::Mud as usize] = 1280.;
        lies.kg[Stuff::Water as usize] = 490.;
        (lies.scaled(deep), 15.)
    }
    fn take(&mut self, _: [f64; 3], kg: [f64; STUFFS]) -> [f64; STUFFS] {
        kg
    }
    fn give(&mut self, _: [f64; 3], _: [f64; 3], _: [f64; STUFFS]) {}
}
/// A wheel that rolls through mud, with what it throws: mean and worst step, ms.
fn roll(surface: &Arc<Surface>, speed: f64) {
    let dt = 1. / 60.;
    let clock = Clock(Instant::now());
    let mut coat = Coat::new(surface.clone(), Base::RUBBER);
    let (mut gone, mut spent) = (vec![], [vec![], vec![]]);
    for i in 0..180 {
        gone.clear();
        let s = f64::from(i) * dt;
        let motion = Motion {
            at: [0., 0.30, speed * s],
            velocity: [0., 0., speed],
            spin: [speed / 0.34, 0., 0.],
            turn: turn(X, speed * s / 0.34),
            ..Motion::default()
        };
        let start = clock.ms();
        dip(&mut coat, &motion, &mut Mud, dt);
        let middle = clock.ms();
        coat.step(&motion, &Air::default(), dt, &mut gone);
        spent[0].push(middle - start);
        spent[1].push(clock.ms() - middle);
    }
    let [dips, steps] = spent.map(|s| {
        let worst = s.iter().copied().fold(0., f64::max);
        format!("{:.2} ms, {worst:.2} worst", s.iter().sum::<f64>() / 180.)
    });
    println!(
        "wheel in mud at {speed} m/s: dips {dips}; moves {steps}; {:.1} kg on it, {} lumps",
        coat.kg(),
        gone.len()
    );
}

fn main() {
    let drum = lay("drum", &Mesh::drum(0.34, 0.24, 0.008), 0.01);
    let plate = lay("plate", &Mesh::block([0.7, 0.012, 0.5], 0.01), 0.005);
    // As large as the body of a pickup from all sides.
    let body = lay("body", &Mesh::block([1.8, 1., 5.], 0.05), 0.02);
    for speed in [2., 10., 30.] {
        roll(&drum, speed);
    }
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
