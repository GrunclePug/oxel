//! What a viewer sees of ground that changes, near and far.
use oxel_ground::divide::{Scenario, open};
use oxel_ground::{Brush, Column, Controls, Domain, Location, Material, Mesh, Tool, Vertex};

const DT: f64 = 1. / 60.;

fn plain() -> Domain {
    Domain::new_empty(|_: [f64; 2]| Column {
        soil: [0., 0.5, 0., 0.],
        ..Default::default()
    })
}

fn pour(world: &mut Domain, x: f64, radius: f64, strength: f64) {
    let brush = Brush {
        tool: Tool::PourSoil,
        material: Material::Sand,
        radius,
        strength,
        ..Default::default()
    };
    world.brush(Location::new(x, 0., 0.), brush, DT);
}

fn fresh(world: &Domain, at: Location) -> Mesh {
    let mut mesh = Mesh::default();
    world.mesh(at, 400., 2, &mut mesh);
    mesh
}

/// Height, water and snow at each place.
fn places(mesh: &Mesh) -> Vec<([i128; 2], [f32; 3])> {
    let mut all: Vec<_> = mesh
        .shown()
        .iter()
        .map(|v| {
            let place = mesh.anchor.translated(v.position.map(f64::from)).cell;
            (place, [v.position[1], v.water.max(0.), v.snow])
        })
        .collect();
    all.sort_unstable_by_key(|v| v.0);
    all
}

/// The viewer looks at a place, leaves, and the ground changes there. The
/// level that shows it from afar has old samples of it.
#[test]
fn ground_that_changed_behind_a_leaving_viewer_is_shown_as_it_is() {
    for (x, radius, strength) in [(35., 4., 80.), (300., 15., 250.)] {
        let (home, there) = (Location::ZERO, Location::new(x, 0., 0.));
        let mut world = plain();
        let mut mesh = fresh(&world, home);
        world.step_empty(DT, there);
        world.mesh(there, 400., 2, &mut mesh);
        pour(&mut world, x, radius, strength);
        world.step_empty(DT, home);
        world.mesh(home, 400., 2, &mut mesh);
        let (shown, real) = (places(&mesh), places(&fresh(&world, home)));
        assert!(real.iter().any(|(_, [y, ..])| *y > 1.), "nothing poured");
        let wrong = shown.iter().zip(&real).filter(|(a, b)| a != b).count();
        assert_eq!(wrong, 0, "places off, {x} m away");
    }
}

/// Far levels may lag, but all of a level shows a single moment. Two moments
/// in one would put a step into ground that has none. A picture hears of silt
/// that settles once it adds up to 0.1 mm, and of water once its level has
/// moved by what shows: 0.3 mm in the widest cells. Far away the last millimetres of
/// water fade out twice as fast as they fall.
#[test]
fn every_level_shows_one_moment() {
    let at = Location::ZERO;
    let mut digging = plain();
    let mut flood = open(Scenario::DamBreak, 42);
    let alike = |a: &Vertex, b: &Vertex| {
        let ([x, y, z], [u, v, w]) = (a.position, b.position);
        let water = (a.water.max(0.) - b.water.max(0.)).abs();
        (x, z, a.snow.to_bits()) == (u, w, b.snow.to_bits())
            && (y - v).abs() < 1.1e-4
            && water < 6e-4
    };
    let mut lagged = false;
    for (name, world, at) in [
        ("digging", &mut digging, at),
        ("flood", &mut flood, Location::new(0., 0., 20.)),
    ] {
        let mut mesh = fresh(world, at);
        let mut past = vec![fresh(world, at)];
        for tick in 0..60 {
            if world.has_pickup() {
                let controls = Controls {
                    brake: true,
                    ..Default::default()
                };
                world.step(DT, controls);
            } else {
                if tick % 12 < 3 {
                    // Between two borders of levels first, then on them.
                    pour(world, [45., 17., 11.5, 22.5][tick / 12 % 4], 3., 50.);
                }
                world.step_empty(DT, at);
            }
            world.mesh(at, 400., 2, &mut mesh);
            past.push(fresh(world, at));
            if past.len() > 17 {
                past.remove(0);
            }
            for level in 0..=mesh.pieces.last().unwrap().level {
                // The last fresh one is that of this tick.
                let level: Vec<_> = mesh
                    .pieces
                    .iter()
                    .filter(|p| p.level == level && p.quarters == 15)
                    .collect();
                let as_then = |then: &Mesh| {
                    let both = level
                        .iter()
                        .flat_map(|p| mesh.posts(p.slot).iter().zip(then.posts(p.slot)));
                    both.into_iter().all(|(a, b)| alike(a, b))
                };
                let same: Vec<bool> = past.iter().map(as_then).collect();
                lagged |= !same.last().unwrap();
                assert!(
                    same.contains(&true),
                    "{name}, tick {tick}: level {} shows no moment",
                    level[0].level
                );
            }
        }
    }
    assert!(lagged, "nothing far away ever lagged");
}

/// How far the picture lags goes by the clock of the world, not by how often
/// someone looks.
#[test]
fn who_looks_once_a_second_sees_all_of_that_second() {
    let mut world = plain();
    let mut mesh = fresh(&world, Location::ZERO);
    for x in [40., 90., 180., 300.] {
        pour(&mut world, x, 6., 80.);
        for _ in 0..60 {
            world.step_empty(DT, Location::ZERO);
        }
        world.mesh(Location::ZERO, 400., 2, &mut mesh);
        assert!(
            places(&mesh) == places(&fresh(&world, Location::ZERO)),
            "the sand poured {x} m away is not shown a second later"
        );
    }
}
