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
