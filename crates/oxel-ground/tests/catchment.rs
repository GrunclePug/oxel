//! Follow the same water while all four simulation levels pass over it.
use oxel_ground::{CELL, Catchment, Column, Domain, Geology, Location};

const TILE: f64 = 16. * CELL;
const LAKE: i128 = 889; // 2,000.25 m from the origin.
const DT: f64 = 1. / 60.;
const RAIN: f64 = 0.00001; // 36 mm/h

struct Basin(f64);

impl Geology for Basin {
    fn catchments(&self) -> Vec<Catchment> {
        vec![Catchment {
            tile: [LAKE, 0],
            spring_m3_s: self.0,
        }]
    }

    fn column(&self, [x, z]: [i128; 2]) -> Column {
        if x.div_euclid(16) == LAKE && z.div_euclid(16) == 0 {
            Column {
                height: -1. + (x % 16) as f64 / 32.,
                water_level: Some(0.),
                ..Column::default()
            }
        } else {
            Column {
                height: 1.,
                ..Column::default()
            }
        }
    }
}

fn lake() -> Location {
    Location::at_cell(16 * LAKE + 8, 8)
}

fn check(world: &Domain, rise: f64) {
    let mut added = 0.;
    for z in 0..16 {
        for x in 0..16 {
            let key = [LAKE * 16 + x, z];
            let w = world.physics_cell(key).env.water;
            let level = w.bed + w.depth;
            assert!((level - rise).abs() < 1e-10, "{key:?}: {level} for {rise}");
            assert!(w.vx.hypot(w.vz) < 1e-10, "spurious wave at {key:?}");
            added += (w.depth - world.generated_cell(key).env.water.depth) * CELL * CELL;
        }
    }
    assert!((added - rise * TILE * TILE).abs() < 1e-10);
}

#[test]
fn a_lake_two_km_away_receives_rain_once_even_on_arrival() {
    use oxel_ground::{Reach, Resolution};
    for hz in [30, 60, 144] {
        let mut world = Domain::new_empty(Basin(0.));
        // Keep just the tile at the centre. Otherwise the driver's storm
        // also rains on the cliffs and their runoff enters the gauge.
        assert!(world.set_resolution(Resolution {
            fine: Reach::default(),
            half: Reach::default(),
            quarter: Reach::default(),
            eighth: Reach::default(),
            ..Resolution::default()
        }));
        let dt = 1. / f64::from(hz);
        for _ in 0..7 {
            world.step_empty(dt, Location::ZERO);
        }
        world.set_weather(RAIN, 12., false);
        for (position, stride, time) in [(Location::ZERO, 8., 0.5), (lake(), 1., 1.)] {
            for _ in 0..hz / 2 {
                world.step_empty(dt, position);
            }
            assert_eq!(world.active_pitch(lake()), Some(stride * CELL));
            check(&world, RAIN * time);
        }
    }
}

#[test]
fn a_spring_resumes_on_the_same_rows_after_a_save() {
    let rate = 0.0001;
    let mut world = Domain::new_empty(Basin(rate * TILE * TILE));
    for i in 1..=60 {
        world.step_empty(DT, Location::ZERO);
        if i == 30 {
            let bytes = world.checkpoint().expect("save the spring");
            world = Domain::new_empty(Basin(rate * TILE * TILE));
            world.restore(&bytes).expect("resume the spring");
        }
    }
    check(&world, rate);
    assert!((world.inventory().water_equivalent_m3() - rate * TILE.powi(2)).abs() < 1e-9);
}

#[test]
fn pass_a_filled_lake_in_both_directions_at_300_metres_per_second() {
    let mut world = Domain::new_empty(Basin(0.));
    world.set_weather(RAIN, 12., false);
    world.step_empty(DT, Location::ZERO);
    world.set_weather(0., 12., false);
    let volume = world.inventory().water_equivalent_m3();
    let mut seen = [false; 4];
    for i in (-6..=6).chain((-6..6).rev()) {
        let driver = lake().translated([f64::from(i) * DT * 300., 0., 0.]);
        world.step_empty(DT, driver);
        let stride = (world
            .active_pitch(lake())
            .expect("the catchment remains active")
            / CELL) as u32;
        seen[stride.ilog2() as usize] = true;
        check(&world, RAIN * DT);
        assert!((world.inventory().water_equivalent_m3() - volume).abs() < 1e-9);
    }
    assert_eq!(seen, [true; 4]);
}

#[test]
fn rain_reaches_an_unvisited_lake_before_the_player() {
    let mut world = Domain::new_empty(|_: [f64; 2]| Column {
        height: -1.,
        water_level: Some(0.),
        ..Column::default()
    });
    rain_on(&mut world, 0.01);
    let at = lake();
    world.step_empty(DT, Location::ZERO);
    assert_eq!(world.active_pitch(at), None);
    for _ in 0..2 {
        world.wait(3600.);
        world.step_empty(DT, Location::ZERO);
        world.step_empty(DT, Location::ZERO);
        let rain = world.ground_weather(at).expect("weather station").rain / 1000.;
        assert!(rain > 0.);
        for _ in 0..2 {
            let added = world.physics_cell(at.cell).env.water.depth - 1.;
            assert!((added - rain).abs() < 1e-12, "{added} m for {rain} m");
        }
        assert_eq!(world.active_pitch(at), None);
    }
    world.step_empty(DT, at);
    let rain = world.ground_weather(at).expect("weather station").rain / 1000.;
    let arrived = world.physics_cell(at.cell).env.water;
    assert!((arrived.depth - 1. - rain).abs() < 1e-10);
    assert!(arrived.vx.hypot(arrived.vz) < 1e-10);
}

#[test]
fn a_spring_feeds_its_neighbour_before_a_player_arrives() {
    struct Reach;
    const DISCHARGE: f64 = 0.02;
    impl Geology for Reach {
        fn column(&self, [x, z]: [i128; 2]) -> Column {
            if (LAKE..LAKE + 2).contains(&x.div_euclid(16)) && z.div_euclid(16) == 0 {
                Column {
                    height: -0.5,
                    water_level: Some(0.),
                    ..Column::default()
                }
            } else {
                Column {
                    height: 1.,
                    ..Column::default()
                }
            }
        }
        fn catchments(&self) -> Vec<Catchment> {
            vec![Catchment {
                tile: [LAKE, 0],
                spring_m3_s: DISCHARGE,
            }]
        }
    }
    let gauge = lake().translated([TILE, 0., 0.]);
    let mut reference = None;
    for hz in [144, 60, 30] {
        let mut world = Domain::new_empty(Reach);
        assert!(world.active_pitch(gauge).is_none());
        for _ in 0..2 * hz {
            world.step_empty(1. / f64::from(hz), Location::ZERO);
        }
        let rise = world.physics_cell(gauge.cell).env.water.depth - 0.5;
        let given = world.inventory().water_equivalent_m3();
        eprintln!("{hz} Hz, rise {rise} m, supplied {given} m³");
        assert!(rise > 0.);
        // The face solve precedes the source. Allow one step of incoming
        // depth at the tested rate relative to the shortest step.
        let first = *reference.get_or_insert(rise);
        assert!((rise - first).abs() <= DISCHARGE / (TILE * TILE * f64::from(hz)));
        assert!((given - 2. * DISCHARGE).abs() < 1e-9);
    }
}

#[test]
fn a_one_tick_storm_delivers_its_whole_footprint() {
    let mut world = Domain::new_empty(|_: [f64; 2]| Column::default());
    let rain = 1e-5;
    for _ in 0..7 {
        world.step_empty(DT, Location::ZERO);
    }
    let start = world.inventory().water_equivalent_m3();
    world.set_weather(rain, 12., false);
    world.step_empty(DT, Location::ZERO);
    world.set_weather(0., 12., false);
    world.step_empty(DT, Location::ZERO);
    let added = world.inventory().water_equivalent_m3() - start;
    let expected = rain * DT * 27_f64.powi(2);
    assert!((added - expected).abs() < 1e-10, "{added} for {expected}");
}

#[test]
fn station_rain_spills_over_a_distant_sill() {
    struct Spillway;
    impl Geology for Spillway {
        fn column(&self, [x, z]: [i128; 2]) -> Column {
            let key = [x.div_euclid(16) - LAKE, z.div_euclid(16)];
            match key {
                [0, 0] => Column {
                    height: -0.5,
                    water_level: Some(0.),
                    ..Column::default()
                },
                [1, 0] => Column {
                    height: 0.001,
                    ..Column::default()
                },
                _ => Column {
                    height: 1.,
                    ..Column::default()
                },
            }
        }
        fn catchments(&self) -> Vec<Catchment> {
            vec![Catchment {
                tile: [LAKE, 0],
                spring_m3_s: 0.,
            }]
        }
    }
    let mut world = Domain::new_empty(Spillway);
    rain_on(&mut world, 0.01);
    let at = Location::at_cell((LAKE + 1) * 16, 8);
    world.step_empty(DT, Location::ZERO);
    assert_eq!(world.active_pitch(at), None);
    world.wait(3600.);
    for _ in 0..60 {
        world.step_empty(DT, Location::ZERO);
    }
    let rain = world.ground_weather(lake()).expect("weather station").rain / 1000.;
    let depth = world.physics_cell(at.cell).env.water.depth;
    eprintln!("station rain {rain} m, spill {depth} m");
    assert!(rain > 0.001);
    assert!(depth > 0. && world.active_pitch(at).is_some());
    let balance = world.inventory().water_equivalent_m3();
    assert!(
        balance.abs() < 1e-9,
        "spill changed the balance by {balance} m³"
    );
}

fn rain_on(world: &mut Domain, rain: f64) {
    use oxel_ground::sky::{Planet, Site, Sky, Spell};
    world.set_sky(
        Sky::new(
            Planet::earth(),
            Site::default(),
            0.,
            Spell {
                cloud: 1.,
                rain,
                showers: 0.,
                ..Spell::fair(0., 18.)
            },
        ),
        1.,
    );
}

#[test]
fn a_live_spring_takes_each_station_reading_once() {
    let rate = 0.0003;
    let mut world = Domain::new_empty(Basin(rate));
    rain_on(&mut world, 0.01);
    for tick in 1..=48 {
        if tick == 9 || tick == 37 {
            world.wait(1800.);
        }
        let at = if (17..=32).contains(&tick) {
            lake()
        } else {
            Location::ZERO
        };
        world.step_empty(DT, at);
        if tick % 8 == 0 {
            let rain = world.ground_weather(lake()).expect("weather station").rain / 1000.;
            let given = rate * DT * f64::from(tick);
            let w = world.physics_cell(lake().cell).env.water;
            let level = w.depth + w.bed;
            let expected = rain + given / TILE.powi(2);
            assert!(
                (level - expected).abs() < 1e-9,
                "step {tick}: {level} for {expected}"
            );
            assert!((world.inventory().water_equivalent_m3() - given).abs() < 1e-9);
        }
    }
}

#[test]
fn a_level_pool_collects_a_tapered_shower_without_starting_a_wave() {
    let mut world = Domain::new_empty(|_: [f64; 2]| Column {
        height: -1.,
        water_level: Some(0.),
        ..Column::default()
    });
    let at = Location::new(0.37, 0., -0.15);
    for _ in 0..90 {
        world.step_empty(DT, at);
    }
    world.set_weather(RAIN, 12., false);
    for _ in 0..60 {
        world.step_empty(DT, at);
    }
    let volume = world.inventory().water_equivalent_m3();
    assert!((volume - RAIN * 27_f64.powi(2)).abs() < 1e-9, "{volume} m³");
    assert_eq!(world.diagnostics().water_cells, 0);
}

#[test]
fn a_light_shower_ends_before_the_next_weather_turn() {
    use oxel_ground::sky::Spell;
    let mut world = Domain::new_empty(Basin(0.));
    rain_on(&mut world, 1e-6);
    world.step_empty(DT, Location::ZERO);
    world.wait(1800.);
    world.step_empty(DT, Location::ZERO);
    world.set_spell(Spell::fair(0., 18.));
    world.wait(1800.);
    for _ in 0..4 {
        world.step_empty(DT, Location::ZERO);
    }
    let rain = world.ground_weather(lake()).expect("weather station").rain / 1000.;
    assert!(rain > 0. && rain < 1e-5, "{rain} m");
    check(&world, rain);
}
