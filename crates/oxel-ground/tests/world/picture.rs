//! What a viewer sees of ground that changes, near and far.
use oxel_ground::{Brush, Column, Domain, Location, Material, Mesh, Tool};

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
