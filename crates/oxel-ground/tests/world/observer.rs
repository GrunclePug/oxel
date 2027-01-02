//! The camera must not release
//! stored potential energy or change the clock of a distant disturbance.
use oxel_ground::divide::{Scenario, open};
use oxel_ground::{Brush, CELL, Controls, Domain, Location, Material, Tool};

const DT: f64 = 1. / 60.;
const BANK: [[f64; 2]; 8] = [
    [4.95, 18.7],
    [4.56, 16.1],
    [5.1, 16.2],
    [5.15, 8.74],
    [4.921875, 18.6328125],
    [5.203125, 16.2421875],
    [5.203125, 17.015625],
    [4., 12.2],
];

fn setup() -> Domain {
    let mut w = open(Scenario::Rollover, 42);
    w.relocate(Location::at_cell(1 << 96, -(1 << 97)), 0.);
    w.set_observer(Location::new(0.25, 1.13, -1.));
    w
}

#[test]
fn unforced_bank_has_no_initial_discharge() {
    let mut w = setup();
    let p = Location::new(5.203125, 0., 17.015625);
    let first = w.sample(p);
    for _ in 0..6 {
        w.step(
            DT,
            Controls {
                brake: true,
                ..Default::default()
            },
        );
    }
    let last = w.sample(p);
    let tr = w.diagnostics().transferred_m3;
    assert!(
        tr < 1e-10 && (first.water - last.water).abs() < 1e-12,
        "transported {tr} m³ without a disturbance, depth {}→{}, flow {:?}",
        first.water,
        last.water,
        last.flow
    );
}

fn compare(ticks: u32) {
    let mut watched = setup();
    let mut away = setup();
    let mut bank = [0_f64; 4];
    let mut crest = [0_f64; 4];
    let mut first = None;
    let mut peaks = [(0., [0; 2], 0., 0., 0., 0.); 4];
    let mut pitch_diffs = 0;
    let mut observed_flow = 0_f64;
    let mut before = 0.;
    let mut injected = 0.;
    let mut post = 0.;
    for tick in 0..=ticks {
        if tick == 5 {
            away.set_observer(Location::at_cell(-(1 << 98), 1 << 103).translated([0., 10., 0.]));
        }
        if (260..=340).contains(&tick) {
            let r = (340 - tick) as f64 * 0.3;
            away.set_observer(Location::new(0.25 + r, 1.13, -1. - 0.67 * r));
        }
        for w in [&mut watched, &mut away] {
            if tick == 0 {
                w.release_column(Location::new(0., 0., -1.), 0.61, 0.87, Material::Sand);
            }
            if tick == 120 {
                w.release_column(Location::new(-0.4, 0., -0.82), 0.56, 0.56, Material::Sand);
            }
            if matches!(tick, 1 | 2 | 120 | 121) {
                w.brush(
                    Location::new(0.56, 0., -1.),
                    Brush {
                        tool: Tool::PourWater,
                        radius: 0.84,
                        strength: 10.,
                        ..Default::default()
                    },
                    DT,
                );
            }
            if tick > 0 {
                w.step(
                    DT,
                    Controls {
                        brake: true,
                        ..Default::default()
                    },
                );
            }
        }
        assert_eq!(away.diagnostics().tick, tick as u64);
        let mut cmp = |p: Location, peak: &mut [f64; 4]| {
            let a = away.sample(p);
            let b = watched.sample(p);
            let d = [
                a.height - b.height,
                a.water - b.water,
                (a.flow[0] - b.flow[0]).hypot(a.flow[1] - b.flow[1]),
                a.moisture - b.moisture,
            ];
            for (i, err) in d.into_iter().enumerate() {
                assert!(err.is_finite());
                peak[i] = peak[i].max(err.abs());
                if err.abs() > peaks[i].0 {
                    peaks[i] = (err.abs(), p.cell, a.height, b.height, a.water, b.water);
                }
                if err.abs() > 1e-10 {
                    first.get_or_insert((tick, p.cell, i, err));
                }
            }
        };
        for [x, z] in BANK {
            let p = Location::new(x, 0., z);
            cmp(p, &mut bank);
            pitch_diffs += usize::from(away.active_pitch(p) != watched.active_pitch(p));
        }
        for (x, z) in [
            (0, 0),
            (4, 0),
            (-4, 0),
            (8, 0),
            (-8, 2),
            (0, 6),
            (0, -7),
            (9, -5),
            (6, 6),
        ] {
            let p = Location::new(x as f64 * CELL, 0., -1. + z as f64 * CELL);
            cmp(p, &mut crest);
            let s = away.sample(p);
            if (6..119).contains(&tick) {
                observed_flow = observed_flow.max(s.flow[0].hypot(s.flow[1]));
            }
        }
        let h = away.sample(Location::new(-0.4, 0., -0.82)).height;
        match tick {
            119 => before = h,
            120 => injected = h,
            210 => post = h,
            _ => {}
        }
        if tick == 360 {
            // Four nested levels, including shoreline points between the eight fixed gauges.
            for i in -44..45 {
                for j in -8..55 {
                    cmp(
                        Location::new(
                            (i as f64 * 4. + 0.5) * CELL,
                            0.,
                            (j as f64 * 4. + 0.5) * CELL,
                        ),
                        &mut bank,
                    );
                }
            }
        }
    }
    eprintln!(
        "frames={} first={first:?} bank={bank:?} pitch_diffs={pitch_diffs} release={crest:?} offscreen_current={observed_flow} second={before}/{injected}/{post} peaks={peaks:?}",
        ticks + 1
    );
    assert!(observed_flow > 0.01);
    if ticks >= 210 {
        assert!(injected - before > 0.01 && (injected - post).abs() > 0.01);
    }
    assert!(
        first.is_none(),
        "observer changed the physical solution at {first:?}"
    );
}
#[test]
fn camera_departure_does_not_advance_a_distant_bank() {
    compare(70);
}
#[test]
#[ignore = "Two six-second replays and a 5607-point field comparison"]
fn wide_field_on_return() {
    compare(360);
}
