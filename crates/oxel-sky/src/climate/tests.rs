use super::*;
use crate::{Planet, planet::MARS};

#[test]
fn radiation_and_surface_temperatures_are_different() {
    // NASA NSSDC Earth, Mars and Moon Fact Sheets, black-body temperatures,
    // mean surface air temperature and equatorial lunar day/night extremes.
    let moon = Planet::moon().orbit;
    for (o, a, expected) in [(EARTH, 0.3, 254.), (MARS, 0.25, 209.8), (moon, 0.11, 270.4)] {
        println!("effective {:.2} K", effective(o, a));
        assert!((effective(o, a) - expected).abs() < 1.5);
    }
    let mars = Balance::mars();
    for (o, balance, target) in [(EARTH, Balance::default(), 288.), (MARS, mars, 214.)] {
        let mean = (0..180)
            .map(|i| {
                let lat = ((f64::from(i) + 0.5) / 90. - 1.).asin().to_degrees();
                balance.belt(o, lat).mean + ZERO
            })
            .sum::<f64>()
            / 180.;
        println!("global {mean:.2} K");
        assert!((mean - target).abs() < 1.);
    }
    for (hour, expected) in [(0., 95.), (0.5, 390.)] {
        let t = airless(moon, 0.11, 0., hour * moon.day);
        println!("Moon {t:.1} K");
        assert!((t - expected).abs() < 10.);
    }
}

#[test]
fn sea_level_and_seasons() {
    // Köppen (1936), northern sea-level ranges in table 3 of Kramm et al.
    // (2020), doi:10.4236/ns.2020.123012.
    let air = Balance::default();
    for (lat, min, max) in [
        (0., 24., 28.),
        (20., 23., 29.),
        (40., 9., 17.),
        (60., -8., 7.),
        (80., -20., -10.),
    ] {
        let t = air.belt(EARTH, lat).mean;
        println!("{lat}° {t:.2} °C");
        assert!((min..=max).contains(&t));
    }
    // NWS 1991–2020 station normals. Portland OR airport 41.6–69.6 F,
    // Denver CO 31.7–75.1 F. Approximate distances to the Pacific.
    for (lat, inland, swing) in [(45.6, 110e3, 7.78), (39.9, 1500e3, 12.06)] {
        let y = air.belt(EARTH, lat).year(inland, 0.);
        println!("swing {:.2} K", y.swing);
        assert!((y.swing - swing).abs() < 1.6);
        assert!(y.temperature(200. * EARTH.day) > y.temperature(20. * EARTH.day));
    }
}

#[test]
fn a_more_distant_sun_grows_the_ice_cap() {
    let ice = |distance: f64| {
        let orbit = Orbit {
            sun: EARTH.sun / distance.powi(2),
            ..EARTH
        };
        (0..180)
            .map(|k| {
                let lat = (k as f64 / 90. - 1.).asin().to_degrees();
                Balance::default()
                    .belt(orbit, lat)
                    .year(0., 0.)
                    .biome(1.)
                    .ice
            })
            .sum::<f64>()
    };
    assert!(ice(0.97) < ice(1.) && ice(1.) < ice(1.03));
}

#[test]
fn biomes_meet_without_steps() {
    let y = Balance::default().belt(EARTH, 40.).year(1e6, 0.);
    for i in 0..100 {
        let b = y.biome(i as f64 * 0.01);
        let all = b.woodland() + b.tundra + b.ice + b.desert + b.steppe;
        assert!((all - 1.).abs() < 1e-10);
    }
    assert!(y.biome(0.).desert > 0.99 && y.biome(1.).woodland() > 0.99);
    assert!((y.biome(0.02 * y.mean + 0.14).steppe - 0.5).abs() < 1e-8);
}

#[test]
fn the_orbit_sets_the_seasons() {
    let air = Balance::default();
    let level = Orbit {
        tilt: 0.,
        stretch: 0.,
        ..EARTH
    };
    let still = air.belt(level, 45.).year(0., 0.);
    assert!(still.swing < 1e-10);
    let oval = Orbit {
        stretch: 0.1,
        ..level
    };
    assert!(air.belt(oval, 45.).year(0., 0.).swing > 1.);
    let south = air.belt(EARTH, -45.);
    let summer = 5. * EARTH.day;
    let winter = summer + EARTH.year * 0.5;
    let year = south.year(0., 0.);
    assert!(year.temperature(summer) > year.temperature(winter));
    let light = |time, rise| south.sunlight(time, [0., rise]);
    assert!(light(winter, -0.5) > light(winter, 0.5));
    assert!(light(summer, 0.) > light(winter, 0.));
    let moon = Planet::moon().orbit;
    let fast = Orbit {
        day: EARTH.day,
        ..moon
    };
    assert!(airless(fast, 0.11, 0., 0.) > airless(moon, 0.11, 0., 0.));
}
