use oxel_ground::divide::{Scenario, open};
use oxel_ground::{Controls, Location};

#[test]
fn the_same_storm_has_one_volume_with_a_separate_camera() {
    let mut a = open(Scenario::ProvingGround, 42);
    let mut b = open(Scenario::ProvingGround, 42);
    let far = Location::at_cell(-(1 << 100), 1 << 103).translated([0.0071, 0., -0.023]);
    let rate = 36. / 3_600_000.;
    let dt = 1. / 60.;
    for (k, temp) in [10., -6.].into_iter().enumerate() {
        for w in [&mut a, &mut b] {
            w.set_weather(rate, temp, false);
        }
        for i in 0..13 {
            // Each tile books its rain four times a second, and all of them at once when
            // the air changes. The storm goes along with the pickup, which settles a bit.
            let all = i == 12;
            if all {
                for w in [&mut a, &mut b] {
                    w.set_weather(rate, temp - 1., false);
                }
            }
            b.set_observer(if i < 6 {
                far.translated([i as f64 * 0.6, 0., -0.2 * i as f64])
            } else {
                Location::new(12.3 - 2.92 * (i - 6) as f64, 0., 16.21)
            });
            let brake = Controls {
                brake: true,
                ..Default::default()
            };
            for w in [&mut a, &mut b] {
                w.step(dt, brake);
            }
            let inputs = [a.diagnostics().weather_m3, b.diagnostics().weather_m3];
            let fell = |seconds: f64| rate * seconds * 27_f64.powi(2);
            let expected = fell(dt * (k * 13 + i + 1) as f64);
            assert!(
                (inputs[0] - inputs[1]).abs() < 1e-12,
                "observer changed input: {inputs:?}"
            );
            assert!(
                (inputs[0] - expected).abs() < if all { 1e-8 } else { fell(0.25) },
                "spatial quadrature: {inputs:?} vs {expected}"
            );
        }
    }
    for w in [&a, &b] {
        assert!((w.inventory().water_equivalent_m3() - w.diagnostics().weather_m3).abs() < 1e-9);
    }
}

#[test]
fn the_tidal_inlet_stays_with_the_coast() {
    let mut a = open(Scenario::SandcastleCoast, 42);
    let mut b = open(Scenario::SandcastleCoast, 42);
    let far = Location::at_cell(1 << 100, -(1 << 102));
    for w in [&mut a, &mut b] {
        w.relocate(far, 0.);
        w.set_weather(0., 15., true);
    }
    b.set_observer(Location::new(18., 0., 2.));
    for _ in 0..8 {
        for w in [&mut a, &mut b] {
            w.step(
                1. / 60.,
                Controls {
                    brake: true,
                    ..Default::default()
                },
            );
        }
    }
    let f = a.diagnostics().tide_m3;
    let g = b.diagnostics().tide_m3;
    assert!(f > 0. && (f - g).abs() < 1e-11, "gauge volumes {f}, {g}");
    assert!((a.inventory().water_equivalent_m3() - f).abs() < 1e-9);
}

#[test]
fn unforced_surveyed_beach_is_in_equilibrium_after_saturation() {
    let mut w = open(Scenario::SandcastleCoast, 42);
    let p = Location::new(16., 0., -2.);
    let q = w.sample(p);
    assert!(q.water > 0.25);
    for _ in 0..60 {
        w.step(
            1. / 60.,
            Controls {
                brake: true,
                ..Default::default()
            },
        );
    }
    let after = w.sample(p);
    let d = w.diagnostics();
    assert!(
        d.transferred_m3 < 1e-9 && d.offscreen_tiles == 0,
        "a still coast transported {} m³ and woke {} remote patches",
        d.transferred_m3,
        d.offscreen_tiles
    );
    assert!((after.water - q.water).abs() < 1e-12);
    assert_eq!(after.flow, [0.; 2]);
}
