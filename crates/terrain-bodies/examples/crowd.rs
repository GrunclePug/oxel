//! What many bodies cost: `cargo run --release -p terrain-bodies --example crowd`.
//! A thousand crates at rest on a field, the same after a blow to ten of them, and
//! a hundred drums on a pond.
use std::time::Instant;
use terrain::{Column, Domain, Location, systems::TICK};
use terrain_bodies::{Bodies, Pose, Shape, Solid};

/// Median and slowest of some ticks, ms.
fn ticks(world: &mut Domain, count: usize) -> [f64; 2] {
    let mut all: Vec<f64> = (0..count)
        .map(|_| {
            let start = Instant::now();
            world.step_empty(TICK, Location::ZERO);
            start.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    all.sort_by(f64::total_cmp);
    [all[count / 2], all[count - 1]]
}
fn say(what: &str, awake: usize, [median, slowest]: [f64; 2]) {
    println!("{what:<44} {awake:>5} awake  {median:>8.3} ms  {slowest:>8.3} ms at most");
}

fn main() {
    let field = |_: [f64; 2]| Column {
        soil: [0., 0., 0.4, 0.],
        ..Column::default()
    };
    let mut world = Domain::new_box(field, [[-36.; 2], [36.; 2]]);
    world.step_empty(TICK, Location::ZERO);
    say("a field of 72 m", 0, ticks(&mut world, 300));
    let bodies = Bodies::join(&mut world);
    let wood = Solid::new(Shape::cuboid([0.4, 0.3, 0.4]), 400.);
    let place =
        |i: usize| Location::new((i % 32) as f64 * 2. - 31., 0.31, (i / 32) as f64 * 2. - 31.);
    let all: Vec<_> = (0..1000)
        .map(|i| bodies.add(&mut world, wood.clone(), Pose::at(place(i))))
        .collect();
    say(
        "with 1000 crates that come to rest",
        1000,
        ticks(&mut world, 30),
    );
    (0..600).for_each(|_| world.step_empty(TICK, Location::ZERO));
    let awake = bodies.awake(&world);
    say("with 1000 crates after 10 s", awake, ticks(&mut world, 300));
    for i in 0..10 {
        bodies.push(&mut world, all[i * 97], place(i * 97), [150., 0., 40.]);
    }
    world.step_empty(TICK, Location::ZERO);
    let awake = bodies.awake(&world);
    say("ten of them get a blow", awake, ticks(&mut world, 30));

    let pond = |_: [f64; 2]| Column {
        hardness: 1.,
        joints: 0.,
        water_level: Some(1.5),
        ..Column::default()
    };
    let mut world = Domain::new_box(pond, [[-18.; 2], [18.; 2]]);
    world.step_empty(TICK, Location::ZERO);
    say("a pond of 36 m", 0, ticks(&mut world, 120));
    let bodies = Bodies::join(&mut world);
    let drum = Solid::new(
        Shape::Cylinder {
            radius: 0.29,
            half: 0.44,
        },
        300.,
    );
    for i in 0..100 {
        let at = Location::new(
            (i % 10) as f64 * 3. - 13.5,
            1.5,
            (i / 10) as f64 * 3. - 13.5,
        );
        bodies.add(
            &mut world,
            drum.clone(),
            Pose::at(at).turned([1., 0., 0.], 1.5),
        );
    }
    (0..60).for_each(|_| world.step_empty(TICK, Location::ZERO));
    let awake = bodies.awake(&world);
    say("with 100 drums that bob", awake, ticks(&mut world, 60));
    (0..1800).for_each(|_| world.step_empty(TICK, Location::ZERO));
    let awake = bodies.awake(&world);
    say("with 100 drums after 30 s", awake, ticks(&mut world, 120));
}
