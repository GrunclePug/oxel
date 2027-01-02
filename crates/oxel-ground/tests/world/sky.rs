//! The weather works on the ground: near and far, looked at or not.
use oxel_ground::sky::{Planet, Site, Sky, Spell};
use oxel_ground::{Column, Domain, Location, Wind};

const DAY: f64 = 86_400.;

fn hills([x, z]: [f64; 2]) -> Column {
    Column {
        height: 2. * (x / 11.).sin() + 1.5 * (z / 17.).cos(),
        soil: [0., 0.1, 0.4, 0.1],
        moisture: 0.4,
        ..Column::default()
    }
}
fn world(snow: f64, day: f64, spell: Spell, pace: f64) -> Domain {
    let mut world = Domain::new_empty(move |at: [f64; 2]| Column {
        snow_depth: snow,
        ..hills(at)
    });
    world.set_sky(
        Sky::new(Planet::earth(), Site::default(), day * DAY, spell),
        pace,
    );
    world
}
fn place(x: f64, z: f64) -> Location {
    Location::ZERO.translated([x, 0., z])
}
fn run(world: &mut Domain, seconds: f64, at: Location) {
    for _ in 0..(seconds * 60.) as usize {
        world.step_empty(1. / 60., at);
    }
}
const SNOWS: Spell = Spell {
    rain: 6. / 3600.,
    cloud: 1.,
    showers: 0.,
    ..COLD
};
const COLD: Spell = Spell {
    pressure: 101_325.,
    t: 266.,
    humidity: 0.7,
    wind: [4., 0.],
    firm: 0.0035,
    cloud: 0.2,
    rain: 0.,
    showers: 0.,
    dust: 0.,
};

#[test]
fn snow_falls_on_all_of_the_land_alike() {
    let mut w = world(0., 15.4, SNOWS, 60.);
    run(&mut w, 60., place(0., 0.));
    // An hour of 6 mm.
    let near = w.sample(place(3., 4.));
    let far = w.sample(place(470., -820.));
    println!("{} {} {} m", near.snow_swe, far.snow_swe, near.snow);
    assert!(
        (near.snow_swe - 0.006).abs() < 0.0012 && near.snow > 0.03,
        "{near:?}"
    );
    assert!((far.snow_swe - near.snow_swe).abs() < 0.0006, "{far:?}");
    let given = w.inventory().water_equivalent_m3();
    assert!(given.abs() < 1e-9, "{given} m3 appeared");
}

#[test]
fn an_unseen_place_goes_the_way_of_a_watched_one() {
    // Two days with a snowfall, a thaw and a shower.
    let days = |w: &mut Domain, at: Location, mut other: Option<Location>| {
        let thaw = Spell {
            t: 277.,
            cloud: 0.2,
            rain: 0.,
            ..SNOWS
        };
        for (k, spell) in [
            SNOWS,
            COLD,
            thaw,
            thaw,
            Spell {
                rain: 3. / 3600.,
                ..thaw
            },
        ]
        .into_iter()
        .enumerate()
        {
            w.set_spell(spell);
            if let Some(place) = other.take_if(|_| k == 3) {
                w.set_observer(place);
            }
            run(w, 48., at);
        }
        // The tiles take their turns within 8 s.
        w.set_pace(0.);
        run(w, 26., at);
    };
    let (home, away) = (place(0., 0.), place(300., 40.));
    let world = || world(0.08, 60.3, SNOWS, 960.);
    let (mut here, mut there, mut looked) = (world(), world(), world());
    days(&mut here, home, None);
    days(&mut there, away, None);
    days(&mut looked, away, Some(home));
    let mut most = [0f64; 3];
    for k in 0..400 {
        let at = place(f64::from(k % 20) * 0.7 - 7., f64::from(k / 20) * 0.7 - 7.);
        let [a, b, c] = [&here, &there, &looked].map(|w| w.sample(at));
        assert_eq!(
            (b.snow_swe, b.moisture, b.height),
            (c.snow_swe, c.moisture, c.height)
        );
        for (most, gap) in most.iter_mut().zip([
            a.snow_swe - b.snow_swe,
            a.snow - b.snow,
            a.moisture - b.moisture,
        ]) {
            *most = most.max(gap.abs());
        }
    }
    let end = here.sample(home);
    println!(
        "{most:?} apart, {} m of snow, wet {}",
        end.snow, end.moisture
    );
    assert!(
        most[0] < 0.001 && most[1] < 0.005 && most[2] < 0.1,
        "{most:?}"
    );
    for w in [&here, &there, &looked] {
        let given = w.inventory().water_equivalent_m3();
        assert!(given.abs() < 1e-7, "{given} m3 appeared");
    }
}

#[test]
fn weather_of_the_planet_passes_over_the_land() {
    let january = 20.4 * DAY;
    let mut w = world(0.1, 20.4, COLD, 1.);
    w.follow_planet(Some(oxel_ground::sky::passing::earth(january)));
    let (mut pressures, mut fell) = ([f64::INFINITY, 0.], 0.);
    for _ in 0..40 {
        w.wait(6. * 3600.);
        run(&mut w, 0.5, place(0., 0.));
        let sky = w.sky().unwrap();
        pressures = [
            sky.pressure.min(pressures[0]),
            sky.pressure.max(pressures[1]),
        ];
        fell += sky.rain + sky.snow;
    }
    let given = w.inventory().water_equivalent_m3();
    println!("{pressures:?} Pa, {fell} kg/(m2 s), {given} m3 off");
    // Ten days in January at 45 degrees north without a low would be odd.
    assert!(
        pressures[1] - pressures[0] > 800. && fell > 0.,
        "{pressures:?} {fell}"
    );
    assert!(given.abs() < 1e-7, "{given} m3 appeared");
}

/// Whoever takes the sky away has the weather in hand again, on ground that the sky
/// left as it is. The next sky goes on from there.
#[test]
fn a_sky_goes_and_another_one_comes() {
    let at = place(3., 4.);
    let mut w = world(0., 15.4, SNOWS, 60.);
    run(&mut w, 60., at);
    let left = w.sample(at).snow_swe;
    assert!(left > 0.004 && w.graph().systems().iter().any(|s| s.name == "sky"));
    w.take_sky();
    assert!(
        w.sky().is_none()
            && !w
                .graph()
                .systems()
                .iter()
                .any(|s| s.name == "sky" || s.name == "weather")
    );
    let breeze = Wind {
        speed: 3.,
        towards: 1.,
        roughness: 0.01,
    };
    w.set_wind(breeze);
    w.set_weather(0., -5., false);
    run(&mut w, 20., at);
    assert_eq!(w.wind(), breeze);
    assert!((w.sample(at).snow_swe - left).abs() < 1e-9);
    // By hand it falls again, around the driver.
    w.set_weather(20. / 3.6e6, -5., false);
    run(&mut w, 20., at);
    let more = w.sample(at).snow_swe;
    assert!(more > left + 2e-5, "{left} {more}");
    w.set_sky(
        Sky::new(Planet::earth(), Site::default(), 100.4 * DAY, SNOWS),
        60.,
    );
    run(&mut w, 60., at);
    assert!(w.sample(at).snow_swe > more + 0.004);
    // What fell by hand has a book of its own.
    let given = w.inventory().water_equivalent_m3() - w.diagnostics().weather_m3;
    assert!(given.abs() < 1e-9, "{given} m3 appeared");
}

/// Whoever looks at a world sees what falls, set by hand or by a sky. By hand it
/// wetted the ground and nobody saw a drop.
#[test]
fn what_falls_shows_whoever_set_the_weather() {
    let mut w = Domain::new_empty(hills);
    let hour = 5. / 3600.;
    w.set_weather(0.001 * hour, 12., false);
    w.set_wind(Wind {
        speed: 8.,
        towards: 0.5 * std::f64::consts::PI,
        roughness: 0.01,
    });
    let rain = w.falling();
    assert!(
        (rain.rain - hour).abs() < 1e-12
            && rain.snow == 0.
            && rain.wind[0] > 6.
            && rain.from > 100.,
        "{rain:?}"
    );
    w.set_weather(0.001 * hour, -3., false);
    let snow = w.falling();
    assert!(
        (snow.snow - hour).abs() < 1e-12 && snow.rain == 0.,
        "{snow:?}"
    );
    let wet = Spell {
        cloud: 1.,
        rain: hour,
        showers: 0.,
        ..Spell::fair(0., 12.)
    };
    w.set_sky(
        Sky::new(Planet::earth(), Site::default(), 200. * DAY, wet),
        1.,
    );
    let sky = w.falling();
    assert!(
        sky.rain > 0.2 * hour && sky.snow == 0. && sky.from > 100.,
        "{sky:?}"
    );
}
