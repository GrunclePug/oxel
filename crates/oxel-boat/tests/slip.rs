//! Slide the same keel through each bed with the same downward motion. No propeller
//! or buoyancy in this test, so that only the sliding contact changes.
use glam::{DQuat, DVec3};
use oxel_boat::{
    Boat, limbs,
    tuning::{Slip, Surface},
};
use oxel_ground::{Column, Domain, Location};

fn resistance(slip: &Slip, water: f64, sand: bool) -> f64 {
    let mut world = Domain::new_box(
        move |_: [f64; 2]| Column {
            soil: [0., if sand { 0.8 } else { 0. }, 0., 0.],
            water_level: (water > 0.).then_some(water),
            ..Column::default()
        },
        [[-8., -8.], [8., 8.]],
    );
    let mut v = Boat::landing_craft(Location::ZERO, 0.).vessel;
    let (hull, _) = limbs::skins(&v);
    v.body.turn = DQuat::IDENTITY;
    v.body.at = v.centre - DVec3::new(0., 0.05, v.hull.length() / 2.);
    v.body.velocity = DVec3::new(0., -0.1, 2.);
    let mut ratio = 0.;
    world.step_with(1. / 60., Location::ZERO, |ground, origin, dt| {
        // The carriage prescribes the velocity throughout the measurement.
        // Otherwise the keel pitches out of a hard surface within this step.
        let mut body = v.hull_body(Location::ZERO, dt);
        body.mobility = [[0.; 6]; 6];
        let push = ground.slide(1, &hull, &[body], &[], dt, slip.sliding());
        let [_, up, forward, ..] = push[0].six;
        assert!(up > 0. && forward < 0., "{origin:?} {push:?}");
        ratio = -forward / up;
    });
    ratio
}

#[test]
fn a_film_of_water_eases_the_hull_on_each_surface() {
    let pair = |surface, sand| {
        let slip = Slip {
            surface,
            ..Slip::default()
        };
        let result = [0., 0.5 * slip.film, slip.film].map(|film| resistance(&slip, film, sand));
        println!("{surface:?} sand={sand}: {result:?}");
        assert!(result[0] > result[1] && result[1] > result[2]);
        result
    };
    let concrete = pair(Surface::Concrete, false);
    let wood = pair(Surface::Wood, false);
    let ice = pair(Surface::Ice, false);
    for k in 0..3 {
        assert!(concrete[k] > wood[k] && wood[k] > ice[k]);
    }
    let sand = pair(Surface::Concrete, true);
    assert_eq!(sand, pair(Surface::Ice, true));
}
