//! An authored map on a planet, stepped by a caller.
use glam::DVec3;
use oxel_ground::{Column, Domain, Guest, Location as Place};
use oxel_space::*;
use oxel_systems::{Location, Time};
use std::sync::Arc;

const RADIUS: f64 = 600.;

/// Dunes of 3 m around a flat place, 40 m over the zero of the map.
fn map([x, z]: [f64; 2]) -> Column {
    let far = (x.hypot(z) / 60. - 1.).clamp(0., 1.);
    Column {
        height: 40. + 3. * far * (x / 25.).sin() * (z / 31.).cos(),
        soil: [0., 2., 0., 0.],
        ..Column::default()
    }
}

#[test]
fn a_ship_leaves_a_map_and_the_planet_goes_on_around_it() {
    let up = DVec3::new(0.3, 0.1, 0.8).normalize();
    let (sky, id) = Sky::solar().with_relief("Moon", Rough::moon()).with_map(
        "Moon",
        up,
        0.3,
        RADIUS,
        Arc::new(map),
    );
    let sky = Arc::new(sky);
    let planet = sky.planet(sky.find("Moon").unwrap());
    let (chart, relief) = (planet.globe.chart(id), planet.relief.as_ref().unwrap());
    let height = |x: f64| {
        relief.height(
            chart.up(Location {
                chart: id,
                cell: [(x / oxel_ground::CELL) as i128, 0],
                local: [0.; 3],
            }),
            0.,
        )
    };
    // The map's own inside, and no cliff on the way out.
    for i in 0..600 {
        let x = f64::from(i) * 2.;
        if x < RADIUS * 0.6 {
            let want = map([
                ((x / oxel_ground::CELL).floor() + 0.5) * oxel_ground::CELL,
                0.5 * oxel_ground::CELL,
            ])
            .height;
            assert!(
                (height(x) - want).abs() < 1e-9,
                "{} m and not {want} at {x}",
                height(x)
            );
        }
        assert!(
            (height(x + 2.) - height(x)).abs() < 1.5,
            "a step of {} m at {x} m",
            height(x + 2.) - height(x)
        );
    }

    // Whoever owns the world steps it.
    let mut world = Domain::new_empty(ChartGround::new(
        planet,
        chart,
        Location {
            chart: id,
            ..Location::default()
        },
    ));
    settle(&mut world, planet, id);
    let place = Location {
        chart: id,
        cell: [40, -30],
        local: [0.; 3],
    };
    let mut ship = Flight::standing(sky.clone(), Arc::new(Design::lander()), Time(0), place, 0.);
    for k in &mut ship.ship.stores[..2] {
        k.liquid *= 0.2;
    }
    let run = |world: &mut Domain, ship: &mut Flight, seconds: f64| {
        for _ in 0..(seconds * 60.) as usize {
            let at = ship.at();
            world.step_among(
                1. / 60.,
                oxel_ground::Controls::default(),
                Some(at),
                &mut [ship],
            );
        }
        ship.news()
    };
    let news = run(&mut world, &mut ship, 15.);
    assert!(ship.ship.asleep && news.contains(&News::Landed), "{news:?}");
    let [x, y, z] = ship.pose().place.on(0).relative_to(Place::ZERO);
    assert!(
        (x - 40. * oxel_ground::CELL).abs() < 0.5
            && (z + 30. * oxel_ground::CELL).abs() < 0.5
            && (y - 40.).abs() < 0.3,
        "it stands at {x} {y} {z}"
    );

    ship.pilot.power = Power::Share(Set::Main, 0.5);
    let _ = run(&mut world, &mut ship, 50.);
    assert!(
        matches!(ship.bubble(), Bubble::Free { .. }),
        "it is {} m up",
        ship.instruments().height
    );
    assert!(
        ship.ship.jets().count() >= 4 && ship.ship.shown().len() > ship.ship.design.parts.len()
    );
}
