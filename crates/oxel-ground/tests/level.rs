//! What a player sees of free water: the level that the mesh draws.
use oxel_ground::{Column, Contact, Domain, Location, Mesh, POSTS};

const DT: f64 = 1. / 60.;

/// A pond at 0 m over a bed of bumps, with a wall of 1 m along x = 1.4 m.
fn pond([x, z]: [f64; 2]) -> Column {
    let bumps = 0.06 * (5.1 * x).sin() * (4.3 * z).cos() + 0.2 * (0.7 * x + 0.4 * z).sin();
    Column {
        height: if x > 1.4 { 1. } else { bumps - 0.6 },
        soil: [0., if x > 1.4 { 0. } else { 0.2 }, 0., 0.],
        compaction: 0.6,
        water_level: Some(0.),
        joints: 0.,
        ..Column::default()
    }
}
/// Something stands at a place, so that the ground there gets its finer cells.
fn stand(world: &mut Domain, at: Location, ticks: usize) {
    for _ in 0..ticks {
        world.step_with(DT, at, |ground, origin, dt| {
            let [x, _, z] = at.relative_to(origin);
            let load = 400.;
            ground.apply(Contact {
                wheel: Some(9),
                point: [x, ground.sample(x, z).height, z],
                normal: [0., 1., 0.],
                forward: [0., 0., 1.],
                impulse: [0., -load * dt, 0.],
                normal_load: load,
                pressure: load / 0.03,
                length: 0.26,
                width: 0.12,
                dt,
                ..Contact::default()
            });
        });
    }
}
/// How far the drawn water around a place lies above and below its own level at 0 m, and
/// the steepest that its light says it is.
fn off(mesh: &Mesh, around: Location, reach: i32) -> [f64; 3] {
    let mut off = [0_f64; 3];
    for (i, k) in (-reach..=reach).flat_map(|i| (-reach..=reach).map(move |k| (i, k))) {
        let at = around.translated([0.0173 * f64::from(i), 0., 0.0173 * f64::from(k)]);
        let Some(water) = mesh.water_at(at) else {
            continue;
        };
        off[0] = off[0].max(water);
        off[1] = off[1].max(-water);
    }
    for p in &mesh.pieces {
        let first = p.slot as usize * POSTS;
        let posts = mesh.vertices[first..first + POSTS].iter();
        for v in posts.filter(|v| v.water > 0.) {
            let [x, y, z] = v.water_normal.map(f64::from);
            let leans = x.hypot(z) / y;
            off[2] = off[2].max(leans);
        }
    }
    off
}

#[test]
fn still_water_is_flat_wherever_somebody_stands_in_it() {
    let mut world = Domain::new_empty(pond);
    let mut mesh = Mesh::default();
    for at in [[0., 0.], [0.5, 0.9], [1.0, -0.4]] {
        let at = Location::new(at[0], 0., at[1]);
        stand(&mut world, at, 30);
        // Long enough for the ripples of whoever stood there to run out.
        for _ in 0..600 {
            world.step_empty(DT, at);
        }
        world.mesh(at, 60., 2, &mut mesh);
        let [above, below, slope] = off(&mesh, at, 150);
        println!(
            "{:.2} mm above, {:.2} mm below, slope {slope:.4}",
            1e3 * above,
            1e3 * below
        );
        assert!(
            above < 5e-4 && below < 5e-4 && slope < 5e-3,
            "still water stands {above} m above its level and {below} m below, and leans by {slope}"
        );
    }
}

/// The cells around whoever walks get finer in front of them and wider behind them. That
/// adds no water, moves none and wakes none.
#[test]
fn a_walk_along_a_lake_stirs_nothing() {
    let mut world = Domain::new_empty(pond);
    let mut mesh = Mesh::default();
    let mut fastest = 0_f64;
    for tick in 0..600 {
        let at = Location::new(-30. + 3. * DT * f64::from(tick), 0., 0.3);
        world.step_empty(DT, at);
        let runs = world.unrest();
        fastest = runs.iter().fold(fastest, |a, t| a.max(t.speed));
        if tick % 60 == 59 {
            world.mesh(at, 60., 2, &mut mesh);
            let [above, below, slope] = off(&mesh, at, 150);
            assert!(
                above < 5e-4 && below < 5e-4 && slope < 5e-3,
                "after {tick} ticks the lake stands {above} m above its level and {below} m \
                 below, and leans by {slope}"
            );
        }
    }
    assert!(fastest < 0.02, "some of it runs at {fastest} m/s");
    // Land that has just come into reach takes a second to show that it rests.
    (0..90).for_each(|_| world.step_empty(DT, Location::new(0., 0., 0.3)));
    let d = world.diagnostics();
    assert_eq!(
        [d.substeps, d.water_cells, d.dynamic_tiles],
        [0; 3],
        "nothing moves and the lake is still worked out"
    );
}

#[test]
fn water_stays_at_the_foot_of_a_wall_far_away_as_well() {
    let mut world = Domain::new_empty(pond);
    let at = Location::new(0., 0., 0.);
    (0..120).for_each(|_| world.step_empty(DT, at));
    let mut worst = 0_f64;
    for detail in 0..=3 {
        let mut mesh = Mesh::default();
        world.mesh(at, 60., detail, &mut mesh);
        for (i, k) in (0..120).flat_map(|i| (-900..900).map(move |k| (i, k))) {
            let here = Location::new(0.6 + 0.0131 * f64::from(i), 0., 0.0497 * f64::from(k));
            worst = mesh
                .water_at(here)
                .map_or(worst, |level| worst.max(level.abs()));
        }
    }
    assert!(worst < 0.002, "water is drawn {worst} m off its level");
}
