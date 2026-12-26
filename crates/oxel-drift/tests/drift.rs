//! A closed ledger, and the same drift at any step.
use oxel_drift::sheet::{Cell, Sheet};
use oxel_drift::{Drift, SIDE, Weather};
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
        let least = held[10..]
            .iter()
            .fold(f64::INFINITY, |a, &b| a.min(b.abs()));
        assert!(least < 0.5, "{least} kg are always owed, {held:?}");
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
