//! A closed ledger, and the same drift at any step.
use oxel_ground::drift::sheet::{Cell, Sheet};
use oxel_ground::drift::{Drift, SIDE, Weather};
use oxel_systems::{Span, Time};
use std::f64::consts::FRAC_PI_2;

/// Snow of 50 cm with a rut 42 cm wide and 15 cm deep, along Z.
fn rut() -> Sheet {
    Sheet::new([6, 2], [false, true], |x, _| Cell {
        snow: 250. * if (32..35).contains(&x) { 0.35 } else { 0.5 },
        density: 250.,
        ..Cell::default()
    })
}

/// Heights along the middle after so many seconds of wind, and kg of snow that
/// nobody booked.
fn blown(mut sheet: Sheet, weather: &Weather, seconds: i64, longest: f64) -> (Vec<f64>, f64) {
    let mut drift = Drift::default();
    drift.longest = Some(longest);
    let before = sheet.mass()[0];
    sheet.expose(&mut drift, Time(0));
    sheet.blow(&mut drift, weather, [Time(0), Time(0).ticks(60 * seconds)]);
    let lost = sheet.mass()[0] - before - drift.came[0] + drift.went[0];
    let tops = (0..6 * SIDE).map(|x| sheet.cell(x, SIDE / 2).top());
    (tops.collect(), lost + drift.held()[0])
}

#[test]
fn a_rut_fills_alike_at_two_steps_and_nothing_is_lost() {
    let weather = Weather::steady(10., FRAC_PI_2, -8.);
    for seconds in [300, 1200, 3600] {
        let [fine, coarse] = [4., 60.].map(|longest| blown(rut(), &weather, seconds, longest));
        for lost in [fine.1, coarse.1] {
            assert!(lost.abs() < 1e-6, "{lost} kg after {seconds} s");
        }
        for (x, (a, b)) in fine.0.iter().zip(&coarse.0).enumerate() {
            assert!(
                (a - b).abs() < 0.015,
                "{a} and {b} m at {x} after {seconds} s"
            );
        }
    }
}

/// The ground does not know how the time of the world is cut.
#[test]
fn a_rut_fills_the_same_in_calls_of_any_length() {
    let weather = Weather::steady(12., FRAC_PI_2, -8.);
    // 300 s in calls of 1/240, 1/60, 1/3, 5 and 300 s.
    let all = 300 * Time::SECOND;
    let [first, others @ ..] = [72_000, 18_000, 900, 60, 1].map(|calls| {
        let (mut sheet, mut drift) = (rut(), Drift::default());
        sheet.expose(&mut drift, Time(0));
        sheet.blow(&mut drift, &weather, [Time(0); 2]);
        for call in 0..calls {
            let [from, to] = [call, call + 1].map(|n| Time(all / calls * n));
            drift.turn(&mut sheet, &weather, Span { from, to });
        }
        let tops = (0..6 * SIDE).map(|x| sheet.cell(x, SIDE / 2).top());
        tops.collect::<Vec<_>>()
    });
    assert!(first[33] > 0.4, "It fills up to {} m", first[33]);
    for other in others {
        assert_eq!(first, other);
    }
}

/// A wall keeps all snow for itself at first. What lies in its lee may not grow
/// when the wind changes and the tiles there do not know yet what still comes, nor
/// when the tile of the wall has come to rest.
#[test]
fn gusts_lay_nothing_down_behind_a_wall() {
    const WALL: usize = 2 * SIDE - 6;
    let mut sheet = Sheet::new([6, 4], [false, true], |x, z| Cell {
        snow: 60.,
        fence: (x == WALL && (8..56).contains(&z)).then_some([1.6, 0.]),
        ..Cell::default()
    });
    let before = sheet.cell(0, 0).top();
    let mut drift = Drift::default();
    sheet.expose(&mut drift, Time(0));
    for minute in 0..40 {
        let mut weather = Weather::steady(if minute % 2 == 0 { 12. } else { 14. }, FRAC_PI_2, -8.);
        weather.way = [1., 0.2 * f64::from(minute % 3)];
        let long = weather.way[0].hypot(weather.way[1]);
        weather.way = weather.way.map(|k| k / long);
        let [from, to] = [minute, minute + 1].map(|m| Time(0).ticks(3600 * i64::from(m)));
        sheet.blow(&mut drift, &weather, [from, to]);
    }
    let grown = |x: usize| sheet.cell(x, 2 * SIDE).top() - before;
    let most = (0..WALL).map(grown).fold(0., f64::max);
    assert!(most > 0.05, "{most} m before the wall");
    // Some dust from under the wall lies right behind it.
    for x in WALL + 2..WALL + 28 {
        assert!(
            grown(x) < 0.002,
            "{} m at {} cells behind it",
            grown(x),
            x - WALL
        );
    }
}

#[test]
fn flat_snow_stays_flat() {
    let flat = Sheet::new([4, 4], [false, false], |_, _| Cell {
        snow: 80.,
        ..Cell::default()
    });
    let mut drift = Drift::default();
    let mut sheet = flat.clone();
    sheet.expose(&mut drift, Time(0));
    sheet.blow(
        &mut drift,
        &Weather::steady(14., 0.7, -8.),
        [Time(0), Time(0).ticks(60 * 1800)],
    );
    for (x, z) in (0..64 * 64).map(|i| (i % 64, i / 64)) {
        let [a, b] = [&flat, &sheet].map(|s| s.cell(x, z).top());
        assert!((a - b).abs() < 1e-9, "{a} became {b} at {x}, {z}");
    }
}

/// While a tile is ahead of its neighbour it takes what will still come. When the
/// wind turns, that never comes, and the tile has to give it back.
#[test]
fn a_wind_that_turns_makes_no_snow() {
    for turn in [std::f64::consts::PI, FRAC_PI_2] {
        let mut sheet = Sheet::new([4, 4], [false, false], |x, z| Cell {
            snow: 200.
                * if (20..24).contains(&x) || (36..40).contains(&z) {
                    0.1
                } else {
                    0.5
                },
            density: 200.,
            ..Cell::default()
        });
        let mut drift = Drift::default();
        let start = sheet.mass()[0];
        sheet.expose(&mut drift, Time(0));
        let mut now = Time(0);
        let mut blow = |towards: f64, seconds: f64| {
            let next = now.after(seconds);
            sheet.blow(&mut drift, &Weather::steady(18., towards, -8.), [now, next]);
            now = next;
            let booked = drift.came[0] - drift.went[0] - drift.held()[0];
            let lost = sheet.mass()[0] - start - booked;
            assert!(lost.abs() < 1e-6, "{lost} kg from nowhere");
            drift.held()[0]
        };
        blow(FRAC_PI_2, 90.);
        for flip in 0..10 {
            blow(FRAC_PI_2 + if flip % 2 == 0 { turn } else { 0. }, 15.);
        }
        // Tiles are ahead of each other by up to a step, some 25 kg, and again and
        // again next to nothing is owed. What never comes would stay on top of that.
        let held: Vec<f64> = (0..20).map(|_| blow(FRAC_PI_2 + turn, 30.)).collect();
        let owed = held[10..]
            .iter()
            .fold(f64::INFINITY, |a, &b| a.min((-b).max(0.)));
        assert!(owed < 0.5, "{owed} kg are always owed, {held:?}");
        assert!(
            held[10..].iter().all(|&b| b < 5.),
            "unexpected positive pileup {held:?}"
        );
    }
}

/// Snow sticks less in the cold. What a wind left alone at the melting point drifts in
/// the same wind at -25 C.
#[test]
fn snow_that_cools_begins_to_drift() {
    let mut sheet = Sheet::new([2, 1], [false, true], |_, _| Cell {
        snow: 100.,
        density: 320.,
        ..Cell::default()
    });
    let mut drift = Drift::default();
    sheet.expose(&mut drift, Time(0));
    let times = [0., 60., 120.].map(|s| Time(0).after(s));
    let wind = |celsius: f64| Weather::steady(11., FRAC_PI_2, celsius);
    sheet.blow(&mut drift, &wind(-0.5), [times[0], times[1]]);
    assert_eq!((drift.next(), drift.load([1, 0])), (None, [0.; 2]));
    sheet.blow(&mut drift, &wind(-25.), [times[1], times[2]]);
    assert!(drift.next().is_some() && drift.load([1, 0])[0] > 0.);
}

/// A tower in a wind along the diagonal, which has two equal flanks.
#[test]
fn a_wake_across_the_cells_is_the_same_on_both_sides() {
    const WIDE: usize = 4 * SIDE;
    let sheet = Sheet::new([4, 4], [false, false], |x, z| Cell {
        floor: if (12..15).contains(&x) && (12..15).contains(&z) {
            1.
        } else {
            0.
        },
        ..Cell::default()
    });
    let half = 0.5_f64.sqrt();
    let [drag, back] = [1., -1.].map(|sign| sheet.drag([sign * half, half]));
    let mut calm = 0;
    for (x, z) in (0..WIDE * WIDE).map(|i| (i % WIDE, i / WIDE)) {
        let [a, b] = [drag[z * WIDE + x], drag[x * WIDE + z]];
        assert!(
            (a - b).abs() < 1e-9,
            "{a} at {x}, {z} and {b} on the other flank"
        );
        calm += usize::from(a < 0.5);
    }
    assert!(calm > 20, "{calm} calm cells behind it");
    assert!(back.iter().all(|share| share.is_finite()));
}

/// No wind blows inside a wall. In the lee of one there is little even under a truck.
#[test]
fn it_is_calm_inside_what_stands() {
    let drag = |fences: [(usize, [f64; 2]); 2]| {
        let sheet = Sheet::new([4, 1], [false, true], |x, _| Cell {
            fence: fences.iter().find(|f| f.0 == x).map(|f| f.1),
            ..Cell::default()
        });
        let drag = sheet.drag([1., 0.]);
        fences.map(|(x, _)| drag[x])
    };
    let [wall, lee] = drag([(10, [2., 0.]), (20, [1., 0.5])]);
    let [open, far] = drag([(10, [1., 0.5]), (50, [1., 0.5])]);
    assert!(
        wall == 0. && lee < 0.05,
        "{wall} in a wall and {lee} behind it"
    );
    assert!(
        (0.2..0.6).contains(&open) && far <= open,
        "{open} under a floor, {far}"
    );
}

/// Tiles behind a fence rest and wake again for hours. None of the snow there may be
/// lent by a neighbour that never gives it.
#[test]
fn a_fence_catches_only_snow_that_came() {
    let mut sheet = Sheet::new([20, 1], [false, true], |x, _| Cell {
        snow: 16.5,
        fence: (x == 100).then_some([0.56, 0.]),
        ..Cell::default()
    });
    let mut drift = Drift::default();
    sheet.expose(&mut drift, Time(0));
    let hours = Time(0).ticks(60 * 3600 * 3);
    let weather = Weather::steady(14., FRAC_PI_2, -8.);
    sheet.blow(&mut drift, &weather, [Time(0), hours]);
    let held = drift.held()[0];
    assert!(held.abs() < 20., "{held} kg on the way after 3 hours");
}

/// On the Moon, dry sand moves at a lower friction speed (slightly above sqrt(1.62/9.81)
/// because grain cohesion is independent of g), carries 9.81/1.62 times more per unit
/// keep and excess stress, and fills a rut faster with zero mass error.
#[test]
fn moon_saltation_load_and_threshold() {
    use oxel_ground::drift::law::Surface;

    let air = 1.225;
    let d = 0.25e-3;
    let earth = Surface::sand(d, 0., air, 9.81);
    let moon = Surface::sand(d, 0., air, 1.62);
    let ratio = (1.62 / 9.81_f64).sqrt();
    // Shao & Lu (2000): cohesion term 2.9e-4 / (air * d) stays fixed while weight scales with g.
    let cohesion = 0.111_f64.powi(2) * 2.9e-4 / (air * d);
    let weight_ratio = (moon.start.powi(2) - cohesion) / (earth.start.powi(2) - cohesion);
    assert!(
        (weight_ratio - 1.62 / 9.81).abs() < 1e-6,
        "gravity-scaled weight ratio {weight_ratio} vs {}",
        1.62 / 9.81
    );
    assert!(
        moon.start > ratio * earth.start && moon.start < 0.6 * earth.start,
        "moon start {} vs earth {} (sqrt ratio {ratio})",
        moon.start,
        earth.start
    );

    let excess = 0.05;
    let earth_load = earth.load((earth.keep.powi(2) + excess).sqrt(), air, 9.81);
    let moon_load = moon.load((moon.keep.powi(2) + excess).sqrt(), air, 1.62);
    let per_keep = (moon_load / moon.keep) / (earth_load / earth.keep);
    let expected = 9.81 / 1.62;
    assert!(
        (per_keep - expected).abs() < 1e-9,
        "load/keep ratio {per_keep} vs {expected}"
    );
    assert!(
        moon_load > 2.4 * earth_load,
        "moon load {moon_load} vs earth {earth_load}"
    );

    let weather = Weather::steady(10., FRAC_PI_2, -8.);
    let mut earth_sheet = rut();
    earth_sheet.gravity = 9.81;
    let mut moon_sheet = rut();
    moon_sheet.gravity = 1.62;
    let (earth_tops, earth_lost) = blown(earth_sheet, &weather, 120, 60.);
    let (moon_tops, moon_lost) = blown(moon_sheet, &weather, 120, 60.);
    assert!(earth_lost.abs() < 1e-6, "earth lost {earth_lost} kg");
    assert!(moon_lost.abs() < 1e-6, "moon lost {moon_lost} kg");
    assert!(
        moon_tops[33] > earth_tops[33] + 0.02,
        "moon rut {} m should fill faster than earth {} m",
        moon_tops[33],
        earth_tops[33]
    );
}

/// Capillary adhesion in wet sand and sintering bonds in snow do not shrink with g.
#[test]
fn wet_cohesion_does_not_shrink_on_the_moon() {
    use oxel_ground::drift::law::{Snow, Surface};

    let air = 1.225;
    for water in [0.05, 1.0] {
        let dry_e = Surface::sand(0.25e-3, 0., air, 9.81);
        let wet_e = Surface::sand(0.25e-3, water, air, 9.81);
        let dry_m = Surface::sand(0.25e-3, 0., air, 1.62);
        let wet_m = Surface::sand(0.25e-3, water, air, 1.62);
        let cap_e = wet_e.start.powi(2) - dry_e.start.powi(2);
        let cap_m = wet_m.start.powi(2) - dry_m.start.powi(2);
        assert!(
            (cap_m - cap_e).abs() < 1e-6,
            "water={water}: moon capillary {cap_m} vs earth {cap_e}"
        );
    }

    let loose = |g: f64| {
        Snow {
            grain: 0.37e-3,
            bond: 0.,
            celsius: -8.,
            wetted: false,
        }
        .surface(air, g)
    };
    let bonded = |g: f64| {
        Snow {
            grain: 0.37e-3,
            bond: 1.5,
            celsius: -8.,
            wetted: false,
        }
        .surface(air, g)
    };
    let weight_ratio = loose(1.62).start.powi(2) / loose(9.81).start.powi(2);
    assert!(
        (weight_ratio - 1.62 / 9.81).abs() < 1e-6,
        "dry snow weight ratio {weight_ratio}"
    );
    let bond_e = bonded(9.81).start.powi(2) - loose(9.81).start.powi(2);
    let bond_m = bonded(1.62).start.powi(2) - loose(1.62).start.powi(2);
    assert!(
        (bond_m - bond_e).abs() < 1e-6,
        "moon snow bond {bond_m} vs earth {bond_e}"
    );
}

/// Both ends of the gravity slider (0.05g and 5g) stay finite, conserve mass, and order
/// rut fill rate monotonically.
#[test]
fn extreme_gravities_stay_finite_and_stable() {
    use oxel_systems::STANDARD_GRAVITY;

    let weather = Weather::steady(14., FRAC_PI_2, -8.);
    let mut low = rut();
    low.gravity = 0.05 * STANDARD_GRAVITY;
    let mut high = rut();
    high.gravity = 5. * STANDARD_GRAVITY;
    let (low_tops, low_lost) = blown(low, &weather, 120, 60.);
    let (high_tops, high_lost) = blown(high, &weather, 120, 60.);
    assert!(low_lost.abs() < 1e-5, "0.05g lost {low_lost} kg");
    assert!(high_lost.abs() < 1e-5, "5g lost {high_lost} kg");
    assert!(low_tops.iter().all(|v| v.is_finite()));
    assert!(high_tops.iter().all(|v| v.is_finite()));
    assert!(
        low_tops[33] > high_tops[33],
        "0.05g rut {} m should fill faster than 5g {} m",
        low_tops[33],
        high_tops[33]
    );
}

/// Wind speed-up over both the Claudin sand dome and the Britter-Hunt-Richards bell hill
/// matches measured crest speed-up, phase lead, and lee shelter.
#[test]
fn wind_speedup_over_dome_and_hill() {
    use oxel_ground::drift::CELL;
    use std::f64::consts::TAU;

    let wind = |tiles: usize, round: bool, height: &dyn Fn(f64) -> f64| -> Vec<f64> {
        let sheet = Sheet::new([tiles, 1], [round, true], |x, _| Cell {
            floor: height((x as f64 + 0.5) * CELL),
            ..Cell::default()
        });
        sheet.drag([1., 0.])[..tiles * SIDE]
            .iter()
            .map(|share| share.sqrt())
            .collect()
    };

    // Claudin et al. (2013) sand dome: swing 0.27 +- 0.03, peak 3.2 +- 0.5 m before crest.
    let wave = TAU / 45.;
    let dome = wind(60, true, &|x| 1.1 * (wave * x).cos());
    let first = (45. / CELL) as usize;
    let one = &dome[first..2 * first];
    let (low, high) = one
        .iter()
        .fold((f64::INFINITY, 0_f64), |(a, b), &v| (a.min(v), b.max(v)));
    let swing = (high - low) / (high + low);
    assert!((0.24..=0.30).contains(&swing), "dome swing {swing}");
    let span = &dome[first + first / 2..2 * first + first / 2];
    let peak = (0..span.len())
        .max_by(|&a, &b| span[a].total_cmp(&span[b]))
        .unwrap_or(0);
    let before = 2. * 45. - (peak + first + first / 2) as f64 * CELL;
    assert!(
        (2.7..=3.7).contains(&before),
        "dome peak {before} m before crest"
    );

    // Britter, Hunt & Richards (1981) bell hill: crest 1.6..=1.77, lee at 14 m 0.46 +- 0.1.
    let tiles = 48;
    let middle = 0.5 * (tiles * SIDE) as f64 * CELL;
    let hill = wind(tiles, false, &|x| 2. / (1. + ((x - middle) / 5.).powi(2)));
    let crest = hill[(middle / CELL) as usize];
    let lee = hill[((middle + 14.) / CELL) as usize];
    assert!((1.6..=1.77).contains(&crest), "hill crest {crest}");
    assert!((0.36..=0.56).contains(&lee), "hill lee {lee}");
}
