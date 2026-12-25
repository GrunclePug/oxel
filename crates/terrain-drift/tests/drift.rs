//! A closed ledger, and the same drift at any step.
use std::f64::consts::FRAC_PI_2;
use terrain_drift::sheet::{Cell, Sheet};
use terrain_drift::{Drift, SIDE, Weather};
use terrain_systems::{Span, Time};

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
