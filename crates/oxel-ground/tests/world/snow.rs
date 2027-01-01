use oxel_ground::divide::{Scenario, open};
use oxel_ground::{Controls, Domain, Location, Material};

fn pour(watched: bool) -> Domain {
    let mut w = open(Scenario::Rollover, 42);
    w.relocate(Location::at_cell(-(1 << 79), 1 << 80), 0.);
    let source = Location::new(0., 0., -8.);
    if watched {
        w.set_observer(source)
    }
    w.release_column(source, 0.8, 1.65, Material::Snow);
    w
}

#[test]
fn snow_reaches_the_toe_during_departure_and_keeps_its_water() {
    let mut watched = pour(true);
    let mut away = pour(true);
    let centre = Location::new(0., 0., -8.);
    let toe = centre.translated([1.12, 0., 0.]);
    let expected = 1.65 * 0.15 * 0.8 * 0.8 * std::f64::consts::PI;
    let mut peak = 0_f64;
    let mut first = None;
    assert_eq!(away.sample(toe).snow, 0.);
    for tick in 1..=181 {
        if tick == 3 {
            away.set_observer(Location::at_cell(1 << 91, -(1 << 92)));
        }
        if tick == 165 {
            away.set_observer(centre);
        }
        for w in [&mut watched, &mut away] {
            w.step(
                1. / 60.,
                Controls {
                    brake: true,
                    ..Default::default()
                },
            );
            let d = w.diagnostics();
            assert!(d.is_finite());
            if tick % 30 == 1 {
                let total = w.inventory().water_equivalent_m3();
                assert!(
                    (total - expected).abs() < 1e-9,
                    "{tick} ΔSWE={}",
                    total - expected
                );
            }
        }
        let actual = away.sample(toe);
        if actual.snow > 0.001 && first.is_none() {
            first = Some(tick);
        }
        peak = peak.max(actual.snow);
        for p in [centre, toe, centre.translated([-0.7, 0., 0.7])] {
            let a = away.sample(p);
            let b = watched.sample(p);
            assert_eq!(a.snow, b.snow, "tick {tick} at {p:?}");
            assert_eq!(a.snow_transport, b.snow_transport);
            if a.snow > 0. {
                assert!((149.999..=917.001).contains(&a.snow_density));
            }
        }
    }
    let h = away.sample(centre).snow;
    eprintln!("t=0 h=1.65 m, t=3 h={h} m, toe max={peak} m, reached={first:?}");
    // Its middle hardly sinks: a pillar half as wide as high ends as a cone of
    // broken snow that still reaches almost as high.
    assert!(
        first.is_some_and(|t| t > 2 && t < 100) && peak > 0.2 && h <= 1.65,
        "a fresh steep pillar remained standing without any export"
    );
    assert!(away.sample(toe).snow_transport[0] > 0.2);
}

#[test]
fn steep_quarry_sheet_drains_without_poisoning_the_remaining_film() {
    let mut w = open(Scenario::QuarryDig, 42);
    w.set_weather(0., -6., false);
    w.set_observer(Location::new(4.15, 1.3, 7.));
    let toe = Location::new(4.5, 0., 7.);
    let mut peak = 0_f64;
    for i in 0..=200 {
        if i == 10 {
            w.release_column(Location::new(2.4, 0., 7.), 0.8, 1.65, Material::Snow);
        }
        w.step(
            1. / 60.,
            Controls {
                brake: true,
                ..Default::default()
            },
        );
        let d = w.diagnostics();
        let s = w.sample(toe);
        peak = peak.max(s.snow);
        assert!(
            d.is_finite() && s.snow.is_finite() && d.snow_steps < 32,
            "tick {i}"
        );
        if i % 15 == 0 {
            let err = w.inventory().water_equivalent_m3() - d.edit_water_m3;
            assert!(err.abs() < 1e-8, "tick {i} error {err}");
        }
    }
    assert!(peak > 0.001, "toe dry, peak {peak}");
}
