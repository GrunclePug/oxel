//! Rain runs off a slope in an even sheet, also where a wheel has split the cells.
use oxel_ground::{Column, Controls, Domain, Location};

/// Around the wheels every second finer cell was dry and the next one held the water of
/// four, in a zigzag that one saw in every puddle on a slope.
#[test]
fn rain_lies_evenly_on_a_slope_around_the_wheels() {
    let [sx, sz] = [0.2, 0.3];
    let ground = move |[x, z]: [f64; 2]| Column {
        height: sx * x + sz * z,
        soil: [0.05, 0.1, 0.15, 0.1],
        moisture: 0.3,
        ..Column::default()
    };
    let mut world = Domain::new_with_pickup(ground);
    world.set_weather(500. / 3_600_000., 12., false);
    let brake = Controls {
        brake: true,
        ..Controls::default()
    };
    (0..900).for_each(|_| world.step(1. / 60., brake));
    let wheel = world.pose().wheels[0].position;
    // The middles of the finer cells beside the tyre, along both sides of the cells.
    let pitch = 9. / 128.;
    let row = |along: [f64; 2]| -> Vec<f64> {
        let middle = |v: f64, d: f64| ((v / pitch).floor() + 0.5 + d) * pitch;
        let at = |k: i32| {
            let [x, z] = along.map(|d| d * f64::from(k));
            let local = [
                middle(wheel.local[0] + 0.4, x),
                0.,
                middle(wheel.local[2] + 0.4, z),
            ];
            world
                .sample(Location {
                    chart: 0,
                    cell: wheel.cell,
                    local,
                })
                .water
        };
        (-8..8).map(at).collect()
    };
    for along in [[1., 0.], [0., 1.]] {
        let water = row(along);
        let mean = water.iter().sum::<f64>() / water.len() as f64;
        assert!(mean > 1e-4, "it rains too little to say anything: {mean} m");
        for w in &water {
            assert!((w / mean - 1.).abs() < 0.25, "{along:?}: {water:.6?}");
        }
    }
}
