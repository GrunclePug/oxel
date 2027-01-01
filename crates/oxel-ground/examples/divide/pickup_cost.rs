//! Run alone with the play profile. Time just the reference pickup's
//! graph entry, excluding terrain updates, streaming and the renderer.
use oxel_ground::divide::{Divide, Scenario, Track};
use oxel_ground::{Controls, Domain, Location};

fn main() {
    let map = Divide::new(Scenario::ProvingGround, 42);
    let mut world = Domain::new_with_pickup(map);
    let start = world.pose().position;
    let input = Controls {
        throttle: 0.65,
        ..Controls::default()
    };
    let mut times = Vec::new();
    let mut widest = 0_f64;
    for tick in 0..240 {
        world.step(1. / 60., input);
        let [x, _, z] = world.pose().position.relative_to(Location::ZERO);
        let [middle, _] = map.track_at(z).expect("on the graded road");
        widest = widest.max((x - middle).abs());
        if tick >= 60 {
            let pickup = world
                .graph()
                .systems()
                .into_iter()
                .find(|s| s.name == "pickup")
                .expect("reference pickup");
            times.push(pickup.last_us / 1000.);
        }
    }
    let distance = world.pose().position.relative_to(start)[2];
    let truck = world.pickup().expect("reference pickup");
    println!(
        "advance {distance:.4} m, maximum offset {widest:.4} m, speed {:.4} m/s, fuel {:.8} kg",
        truck.speed(),
        truck.power.fuel_kg
    );
    assert!(widest < Track::default().half && distance > 10.);
    times.sort_by(f64::total_cmp);
    println!(
        "{} pickup ticks, median {:.3} ms, p95 {:.3} ms",
        times.len(),
        times[times.len() / 2],
        times[times.len() * 95 / 100]
    );
}
