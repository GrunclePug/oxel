//! Invariant tests for loads on the snow of a column (conservation, step-size
//! convergence, and monotonicity).
use terrain_hydro::Column;
use terrain_soil::native::snow::Press;

fn pack(density: f64) -> Column {
    let mut c = Column {
        snow_depth: 0.24,
        snow_swe: 0.24e-3 * density,
        snow_temp_c: -5.,
        ..Default::default()
    };
    c.water.bed = 8.24;
    c
}
fn plate(pascals: f64, covered: f64) -> Press {
    Press {
        pascals,
        covered,
        dt: 1. / 240.,
        ..Default::default()
    }
}

#[test]
fn a_load_moves_the_surface_and_no_ice() {
    for density in [60., 150., 300., 500.] {
        let mut c = pack(density);
        let lost: f64 = (0..48)
            .map(|k| c.press_snow(plate(60e3, 1.), k as f64 / 240.))
            .sum();
        assert!(lost > 0. && c.snow_swe == pack(density).snow_swe);
        assert!(
            (c.snow_depth + lost - 0.24).abs() < 1e-5,
            "{lost} m off {density} kg/m3"
        );
        assert!((c.water.bed - 8. - c.snow_depth).abs() < 1e-12);
        assert!((c.snow_pressed_m - lost).abs() < 1e-5);
    }
}

#[test]
fn a_standing_load_packs_once_however_the_time_is_cut() {
    let end = |hz: u32, seconds: u32, covered: f64| {
        let mut c = pack(150.);
        for k in 0..hz * seconds {
            let now = f64::from(k) / f64::from(hz);
            c.press_snow(
                Press {
                    dt: 1. / f64::from(hz),
                    ..plate(60e3, covered)
                },
                now,
            );
        }
        0.24 - c.snow_depth
    };
    let all = end(240, 1, 1.);
    assert!(all > 0.1);
    for covered in [0.01, 0.05, 0.3, 1.] {
        for (hz, seconds) in [(60, 1), (240, 4), (960, 1)] {
            let got = end(hz, seconds, covered);
            assert!(
                (got - covered * all).abs() < 1e-5,
                "{got} for {} at {hz} Hz",
                covered * all
            );
        }
    }
}

#[test]
fn a_rolling_load_packs_the_same_in_one_step_or_in_many() {
    // Two passes at 2.5 m/s over a contact of 0.25 m, then an hour of rest.
    for (density, snow_bond, covered) in [
        (100., 0., 1.),
        (150., 0., 1.),
        (300., 0.3, 1.),
        (150., 0.7, 0.3),
        (300., 0.3, 0.5),
    ] {
        let end = |steps: u32| {
            let mut c = Column {
                snow_bond,
                ..pack(density)
            };
            let share = 1. / f64::from(steps);
            for k in 1..=steps {
                let part = Press {
                    passes: 2. * share,
                    dt: 0.2 * share,
                    width: 0.3,
                    pascals: 50e3,
                    covered,
                };
                c.press_snow(part, 0.2 * share * f64::from(k));
            }
            let snow = c.snow(3600.);
            [snow.density(), snow.hardness()]
        };
        let many = end(96);
        for steps in [1, 2, 6, 24] {
            for (got, want) in end(steps).into_iter().zip(many) {
                assert!(
                    (got / want - 1.).abs() < 0.01,
                    "{got} in {steps} steps, {want} in 96, {density} kg/m3 {covered}"
                );
            }
        }
    }
}

#[test]
fn a_heavy_tyre_leaves_as_little_of_any_snow_and_a_light_one_loses_none() {
    let left = |density: f64, pascals: f64, covered: f64, steps: u32| {
        let mut c = pack(density);
        let share = 1. / f64::from(steps);
        let mut gone = 0.;
        for k in 1..=steps {
            let part = Press {
                passes: 2. * share,
                dt: 0.4 * share,
                width: 0.26,
                pascals,
                covered,
            };
            let now = 0.4 * share * f64::from(k);
            c.press_snow(part, now);
            gone += c.squeeze_snow(part, now)[0];
        }
        assert!((c.snow_swe + gone - 0.24e-3 * density).abs() < 1e-15);
        assert!((c.water.bed - 8. - c.snow_depth).abs() < 1e-12);
        c.snow_depth
    };
    for density in [100., 200., 300.] {
        assert!((left(density, 150e3, 1., 96) - 0.027).abs() < 0.003);
        let some = pack(density);
        assert_eq!(
            some.clone().squeeze_snow(
                Press {
                    passes: 1.,
                    width: 0.26,
                    ..plate(50e3, 1.)
                },
                0.
            ),
            [0.; 2]
        );
    }
    for (density, covered) in [(120., 1.), (200., 1.), (200., 0.4)] {
        let many = left(density, 150e3, covered, 96);
        for steps in [2, 6, 24] {
            let got = left(density, 150e3, covered, steps);
            assert!(
                (got - many).abs() < 0.03 * (0.24 - many),
                "{got} m in {steps} steps, {many} in 96, {density} {covered}"
            );
        }
    }
}

#[test]
fn what_carries_a_load_carries_a_lighter_one_too() {
    let mut c = pack(150.);
    let mut now = 0.;
    let mut press = |c: &mut Column, pascals| {
        (0..60)
            .map(|_| {
                now += 1. / 240.;
                c.press_snow(plate(pascals, 1.), now)
            })
            .sum::<f64>()
    };
    press(&mut c, 100e3);
    assert_eq!(press(&mut c, 100e3), 0.);
    assert_eq!(press(&mut c, 30e3), 0.);
    assert!(press(&mut c, 200e3) > 0.);
}

#[test]
fn odd_loads_and_solid_ice_do_nothing() {
    for load in [
        plate(0., 1.),
        plate(-1., 1.),
        plate(f64::NAN, 1.),
        plate(f64::INFINITY, 1.),
        plate(6e4, 0.),
        plate(6e4, -0.3),
        plate(6e4, f64::NAN),
    ] {
        let mut c = pack(150.);
        assert_eq!(c.press_snow(load, 0.), 0.);
        assert_eq!(c, pack(150.));
    }
    let mut ice = pack(150.);
    ice.snow_depth = ice.snow_swe * 1000. / 917.;
    assert_eq!(ice.press_snow(plate(3e6, 1.), 0.), 0.);
    assert_eq!(Column::default().press_snow(plate(3e6, 1.), 0.), 0.);
}

#[test]
fn a_tyre_meets_the_snow_where_it_will_leave_it() {
    for density in [100., 150., 300.] {
        let mut c = pack(density);
        let [way, work] = c.snow(0.).gives(50e3, 0.3);
        // One pass at 5 m/s over a contact of 0.25 m, in steps of 1/240 s.
        let steps = 12;
        for k in 0..steps {
            let passes = 1. / f64::from(steps);
            c.press_snow(
                Press {
                    passes,
                    width: 0.3,
                    ..plate(50e3, 1.)
                },
                f64::from(k) / 240.,
            );
        }
        let sunk = 0.24 - c.snow_depth;
        // The snow falls for a quarter of this pass and is only kneaded for the rest,
        // which the tyre cannot know beforehand.
        assert!(
            (way - sunk).abs() < 0.03 * sunk,
            "{way} m foretold, {sunk} m sunk in {density} kg/m3"
        );
        assert!(work > 0. && work < 50e3 * way);
        assert!(c.snow(0.06).gives(50e3, 0.3)[0] < 0.01);
    }
}
