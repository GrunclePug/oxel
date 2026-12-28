//! What the trees cost in a tick, and what makes up a falling one. Run it alone:
//! `cargo run --release -p oxel-plants --example cost`
use oxel_ground::{Column, Domain, Location, Wind};
use oxel_plants::{
    Tree, around::*, beam::Chain, forest::*, grove::*, math::*, moving::*, roots::*, soil::Ground,
    species::*, strength::*,
};
use std::time::Instant;

const TICK: f64 = 1. / 60.;
fn loam(_: [f64; 2]) -> Column {
    Column {
        soil: [0.1, 0.4, 0.7, 0.],
        moisture: 0.3,
        ..Column::default()
    }
}
fn world(stems: f64, wind: f64) -> (Domain, Forest) {
    let mut world = Domain::new_empty(loam);
    let forest = Forest::join(&mut world);
    if stems > 0. {
        forest.grow(&mut world, 3, move |_: Location| {
            Some(Cover::of([Layer {
                dead: 0.05,
                ..Layer::new(
                    vec![(&SPRUCE, 0.4), (&PINE, 0.3), (&BIRCH, 0.3)],
                    stems,
                    45.,
                )
            }]))
        });
        forest.watch(&mut world, Some(Location::ZERO));
    }
    world.set_wind(Wind {
        speed: wind,
        towards: 0.5,
        roughness: 0.1,
    });
    (world, forest)
}
/// Time of the trees in the last tick, ms.
fn trees(world: &Domain) -> f64 {
    let all = world.graph().systems();
    let ours = all.iter().find(|s| s.name == "trees");
    ours.map_or(0., |s| s.last_us / 1e3)
}
/// Prints the middle and the worst tick, against what they may be.
fn tell(name: &str, mut took: Vec<f64>, may: [f64; 2]) {
    took.sort_by(f64::total_cmp);
    let (middle, worst) = (took[took.len() / 2], took[took.len() - 1]);
    println!(
        "{name:<26} {middle:6.3} ms of {:.2}, worst {worst:6.3} ms of {:.2}, in {} ticks",
        may[0],
        may[1],
        took.len()
    );
}
/// The best of five, as others may work on the same machine.
fn part(name: &str, times: usize, mut f: impl FnMut()) {
    let mut one = || {
        let start = Instant::now();
        (0..times).for_each(|_| f());
        start.elapsed().as_secs_f64()
    };
    let best = (0..5).map(|_| one()).fold(f64::INFINITY, f64::min);
    println!("{name:<26} {:6.1} us", 1e6 * best / times as f64);
}

fn main() {
    let (mut w, forest) = world(2200., 12.);
    let run = |w: &mut Domain, ticks: usize| -> Vec<f64> {
        let one = |_| {
            w.step_empty(TICK, Location::ZERO);
            trees(w)
        };
        (0..ticks).map(one).collect()
    };
    // It takes some seconds to find out what wind the trees of a new wood stand.
    let mut learns = vec![];
    while !forest.knows(&w) && learns.len() < 60 * 60 {
        learns.extend(run(&mut w, 1));
    }
    tell("a forest that is new", learns, [1., 4.]);
    tell("a forest in gusts", run(&mut w, 480), [0.05, 4.]);

    let (mut w, forest) = world(0., 0.);
    let one = Tree::new(&SPRUCE, 0.30, 25.4);
    let name = forest.plant(&mut w, one, Location::ZERO, 0.);
    forest.saw(&mut w, name, 0.4, [1., 0., 0.]);
    run(&mut w, 60);
    tell("one tree falls", run(&mut w, 420), [0.5, 4.]);

    // Twelve and more at once, from the first second of the storm. Each run does the same work in
    // the same tick, so the fastest of them is the one that no other program disturbed.
    let mut all: Vec<(usize, f64)> = vec![];
    for _ in 0..7 {
        let (mut w, forest) = world(800., 40.);
        for i in 0..60 * 20 {
            w.step_empty(TICK, Location::ZERO);
            let now = (forest.awake(&w), trees(&w));
            match all.get_mut(i) {
                Some(best) => *best = (now.0, best.1.min(now.1)),
                None => all.push(now),
            }
        }
    }
    let took = |many: bool| all.iter().filter(move |t| (t.0 >= 12) == many).map(|t| t.1);
    tell("a storm, under 12 awake", took(false).collect(), [2., 4.]);
    tell("a storm, 12 or more", took(true).collect(), [2., 4.]);
    let slow = all.iter().filter(|t| t.1 > 4.).count();
    let most = all.iter().map(|t| t.0).fold(0, usize::max);
    println!("{slow} ticks over 4 ms, at most {most} awake at once");

    let tree = Tree::thick(&SPRUCE, 0.3);
    let ground = Ground::new([0.1, 0.35, 0.55, 0.], 1.2, 0.3);
    let now = ground.strata();
    let grown = || Roots::grow(&tree, &ground, |_| now, &LAW);
    part("roots grow", 50, || drop(grown()));
    part("a chain for a blow", 50, || {
        drop(Chain::struck(&tree, 1e15, 0.7));
    });
    part("strongest pull", 50, || {
        tightest(&tree, grown(), 15.);
    });
    part("wind it stands", 50, || {
        stands(&tree, &ground);
    });
    let mut t = Moving::struck(&tree, DVec3::ZERO, grown(), 0.7);
    let around = Around::of(&t, |_| Bed::flat(0.), |_| None, |_| DVec3::ZERO);
    t.speed = DVec3::X;
    part("one step of 1/480 s", 480, || {
        t.once(1. / 480., &around, &mut [], &mut []);
    });
}
