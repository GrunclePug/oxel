//! The first boat in a world of its own: nothing may lift or move it without a
//! cause, whatever it lies on.
use super::{Rows, all};
use oxel_boat::{Boat, Controls};
use oxel_ground::{Column, Controls as Pedals, Domain, Location};

const PLACES: [&str; 7] = ["firm", "sand", "slope", "beach", "rough", "shallow", "lake"];

fn world(name: &str) -> Domain {
    let make = |water: Option<f64>, height: fn([f64; 2]) -> f64, sand: f64| {
        let ground = move |p: [f64; 2]| Column {
            height: height(p),
            soil: [0., sand, 0., 0.],
            water_level: water,
            moisture: 0.2,
            ..Column::default()
        };
        Domain::new_box(ground, [[-5., -9.], [5., 9.]])
    };
    match name {
        "firm" => make(None, |_| 0., 0.),
        "sand" => make(None, |_| 0., 0.8),
        "slope" => make(None, |[_, z]| z / 8., 0.8),
        "beach" => make(Some(0.), |[_, z]| z / 8., 0.8),
        "rough" => make(None, |[x, z]| 0.06 * (2.1 * x).sin() * (1.7 * z).cos(), 0.8),
        "shallow" => make(Some(0.), |_| -0.25, 0.8),
        _ => make(Some(0.), |_| -2., 0.8),
    }
}
fn run(world: &mut Domain, boat: &mut Boat, seconds: f64, tick: f64, mut watch: impl FnMut(&Boat)) {
    for _ in 0..(seconds / tick).round() as usize {
        let at = boat.pose().at;
        world.step_among(tick, Pedals::default(), Some(at), &mut [&mut *boat]);
        watch(boat);
    }
}

/// Largest speed with the engines off, and how far they lift the boat when they run,
/// as an angle about the transom in degrees. Blades that lie in sand dig, and the
/// stern sinks into their hole: the bow rises there, but the boat does not.
fn rest(name: &str) -> [f64; 2] {
    let tick = crate::tick();
    let mut world = world(name);
    let s = world.sample(Location::ZERO);
    let mut boat = Boat::landing_craft(Location::new(0., s.height + s.water.max(0.35), 0.), 0.);
    run(&mut world, &mut boat, 5., tick, |_| {});
    let mut speed = 0f64;
    run(&mut world, &mut boat, 10., tick, |b| {
        speed = speed.max(b.pose().velocity.length())
    });
    if world.sample(Location::ZERO).water > 0. || name == "beach" {
        return [speed, 0.];
    }
    boat.controls = Controls {
        throttle: 1.,
        ..Default::default()
    };
    let height = |b: &Boat| b.pose().at.relative_to(Location::ZERO)[1];
    let (from, mut rise) = (height(&boat), 0f64);
    run(&mut world, &mut boat, 5., tick, |b| {
        rise = rise.max(height(b) - from)
    });
    [speed, (rise / boat.pose().centre.z).atan().to_degrees()]
}
fn drive(tick: f64) -> [f64; 2] {
    let lake = |_: [f64; 2]| Column {
        height: -4.,
        soil: [0., 0.6, 0., 0.],
        water_level: Some(0.),
        ..Column::default()
    };
    let mut world = Domain::new_empty(lake);
    let mut boat = Boat::landing_craft(Location::ZERO, 0.);
    boat.controls = Controls {
        throttle: 1.,
        ..Default::default()
    };
    run(&mut world, &mut boat, 12., tick, |_| {});
    boat.controls.wheel = 1.;
    run(&mut world, &mut boat, 4., tick, |_| {});
    let g = boat.gauges();
    [g.speed / 18., g.trim / 3.5]
}

pub fn still() -> Rows {
    let mut jobs: Vec<Box<dyn FnOnce() -> [f64; 2] + Send>> = vec![];
    for name in PLACES {
        jobs.push(Box::new(move || rest(name)));
    }
    for rate in [60., 240.] {
        jobs.push(Box::new(move || drive(1. / rate)));
    }
    let got = all(jobs);
    let mut rows: Rows = PLACES
        .iter()
        .zip(&got)
        .map(|(name, g)| (format!("still.{name}"), g[0]))
        .collect();
    rows.push((
        "still.engines".into(),
        got[..PLACES.len()].iter().map(|g| g[1]).fold(0., f64::max),
    ));
    let [a, b] = [got[PLACES.len()], got[PLACES.len() + 1]];
    rows.push((
        "still.tick".into(),
        (0..2).map(|k| (a[k] - b[k]).abs()).fold(0., f64::max),
    ));
    rows
}
