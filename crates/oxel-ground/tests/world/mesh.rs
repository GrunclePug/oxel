use oxel_ground::divide::{Scenario, open};
use oxel_ground::{Brush, Location, Tool};

#[test]
fn infiltration_changes_live_terrain_wetness_without_creating_water() {
    let mut world = open(Scenario::ProvingGround, 42);
    // Dry ground beside the track. The bed of the ford is soaked and takes nothing in.
    let p = Location::new(3.5, 0., -3.);
    assert_eq!(world.sample(p).water, 0.);
    world.brush(
        p,
        Brush {
            tool: Tool::PourWater,
            radius: 0.7,
            strength: 3.,
            ..Default::default()
        },
        1. / 60.,
    );
    let start = world.inventory();
    let a = world.sample(p);
    assert!(a.water > 0. && a.moisture < 1.);
    for _ in 0..12 {
        world.step(1. / 60., Default::default());
    }
    let inv = world.inventory();
    let b = world.sample(p);
    let soaked = inv.pore_m3 - start.pore_m3;
    assert!(soaked > 0.);
    assert!((inv.water_equivalent_m3() - start.water_equivalent_m3()).abs() < 1e-9);
    assert!(
        b.moisture > a.moisture,
        "pore gain {soaked} m³ had no effect on sampled wetness {}",
        b.moisture
    );
}
