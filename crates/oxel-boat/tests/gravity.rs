//! The same landing craft in different places, and when a player changes the place.
use glam::{DQuat, DVec3};
use oxel_boat::{
    Boat,
    body::{Sea, Water},
    designs,
    shapes::fridsma,
    tow::Tank,
};
use oxel_ground::{
    Column, Controls, Domain, Location,
    systems::{Field, GRAVITY},
};

const MOON: f64 = 1.62;
const TICK: f64 = 1. / 60.;

#[test]
fn the_sleeping_boat_wakes_and_floats_at_the_same_draught() {
    let mut lake = Domain::new_empty(|_: [f64; 2]| Column {
        height: -4.,
        water_level: Some(0.),
        ..Column::default()
    });
    let at = Location::ZERO.translated([1.25, 0., -1.375]);
    let mut boat = Boat::landing_craft(at, 0.);
    let tick = |lake: &mut Domain, boat: &mut Boat| {
        lake.step_among(TICK, Controls::default(), Some(Location::ZERO), &mut [boat]);
    };
    for _ in 0..240 {
        tick(&mut lake, &mut boat);
    }
    assert!(boat.rests());
    let (before, draught) = (boat.pose().at, boat.gauges().draught);
    let port = lake.ports().gravity;
    for gravity in [MOON, 0.05 * GRAVITY, 5. * GRAVITY, GRAVITY] {
        // Only around the boat, not at the camera or origin of its chart.
        *lake.graph_mut().edit(&port) = Field::new(move |p, _, _| {
            let pull = if p.relative_to(at)[0].abs() < 0.5 {
                gravity
            } else {
                GRAVITY
            };
            [0., -pull, 0.]
        });
        tick(&mut lake, &mut boat);
        assert!(!boat.rests(), "still asleep at {gravity}");
        assert_eq!(boat.weight(), boat.body().mass * gravity);
        for _ in 0..360 {
            assert!(boat.pose().at.relative_to(before)[1].abs() < 0.05);
            assert!(boat.body().velocity.is_finite() && boat.body().spin.is_finite());
            if boat.rests() {
                break;
            }
            tick(&mut lake, &mut boat);
        }
        let now = boat.gauges().draught;
        assert!(
            (now - draught).abs() < 0.004,
            "{gravity} m/s²: {draught} to {now} m"
        );
        assert!(boat.rests(), "did not come to rest at {gravity} m/s²");
    }
}

#[test]
fn a_heave_takes_longer_on_the_moon() {
    let [earth, moon] = [GRAVITY, MOON].map(|gravity| {
        let mut v = designs::first(false);
        v.body.gravity = gravity;
        // A guide lets the boat heave without pitching. Start at the top of the swing.
        v.body.free = [0., 1., 0., 0., 0., 0.];
        v.body.at.y += 0.03;
        let dt = 1. / 240.;
        for step in 1..2400 {
            let rising = v.body.velocity.y > 0.;
            v.step(&Sea::default(), dt);
            if rising && v.body.velocity.y <= 0. {
                return f64::from(step) * dt;
            }
        }
        panic!("no heave in {gravity} m/s²");
    });
    let ratio = (GRAVITY / MOON).sqrt();
    assert!(
        (moon / earth / ratio - 1.).abs() < 0.05,
        "{earth} s, {moon} s"
    );
}

#[test]
fn a_planing_hull_rises_and_trims_alike_at_the_same_froude_number() {
    let [earth, moon] = [GRAVITY, MOON].map(|gravity| {
        // Fridsma's 9 inch model. Equal steps in lengths travelled.
        let beam = 0.2286;
        let length = 5. * beam;
        let scale = (GRAVITY / gravity).sqrt();
        let mut tank = Tank {
            hull: fridsma(beam, 5., 20., 28),
            mass: 0.608 * 1000. * beam.powi(3),
            centre: DVec3::new(0., 0.294 * beam, 0.41 * length),
            gyration: [0.25 * length, 0.4 * beam],
            sea: Sea::default(),
            patch: None,
            step: scale / 480.,
        };
        let mut start = tank.rest();
        start.gravity = gravity;
        tank.run(
            3. * (gravity * beam).sqrt(),
            4. * scale,
            &start,
            |_, _, _, _| {},
        )
    });
    assert!(earth.rise > 0. && earth.trim > 1., "{earth:?}");
    // Skin friction changes a little with Reynolds number.
    assert!(
        (earth.rise - moon.rise).abs() < 0.002,
        "{earth:?}, {moon:?}"
    );
    assert!((earth.trim - moon.trim).abs() < 0.2, "{earth:?}, {moon:?}");
}

#[test]
fn the_deck_drains_with_the_square_root_of_gravity() {
    for gravity in [GRAVITY, MOON] {
        let mut v = designs::first(false);
        v.body.gravity = gravity;
        v.body.turn = DQuat::IDENTITY;
        v.body.at.y = v.centre.y;
        let w = &mut v.wells[0];
        w.drains = 0.02;
        let depth = 0.1;
        let volume = 2. * w.half * (w.front - w.back) * depth;
        w.volume = volume;
        v.step(&Sea::default(), TICK);
        let rate = (volume - v.wells[0].volume) / TICK;
        assert!((rate - 0.6 * 0.02 * (2. * gravity * depth).sqrt()).abs() < 1e-10);
    }
}

#[test]
fn a_crest_does_not_move_when_gravity_changes() {
    let sea = Sea {
        amplitude: 0.3,
        number: 1.5,
        heading: 0.,
        time: 0.,
    };
    let mut train = sea.under(GRAVITY);
    train.advance(13.);
    let (level, speed) = (train.level(0., 0.), train.velocity(DVec3::ZERO).length());
    train.gravity = MOON;
    assert_eq!(level, train.level(0., 0.));
    let ratio = train.velocity(DVec3::ZERO).length() / speed;
    assert!((ratio - (MOON / GRAVITY).sqrt()).abs() < 1e-12);
    let period = std::f64::consts::TAU / (MOON * sea.number).sqrt();
    train.advance(0.5 * period);
    assert!((train.level(0., 0.) + level).abs() < 1e-12);
}

#[test]
fn a_beached_boat_with_water_aboard_does_not_jump_on_the_first_tick() {
    use oxel_ground::{
        Ground, Guest,
        systems::{Body, Push, ground::Surface, skin::Skin},
    };

    // A flat slipway carries what the water does not. Like the bed solver it
    // cancels the predicted downward speed at contact, once at the start of a tick.
    struct Slipway(f64);
    impl Ground for Slipway {
        fn gravity(&self) -> f64 {
            self.0
        }
        fn sample(&self, _: f64, _: f64) -> Surface {
            Surface {
                height: -0.15,
                water_depth: 0.15,
                ..Surface::default()
            }
        }
        fn press(&mut self, _: u64, _: &Skin, parts: &[Body], _: &[Push], _: f64) -> Vec<Push> {
            let [hull] = parts else {
                return vec![Push::default(); parts.len()];
            };
            let up = (-(hull.twist[1] + hull.free[1]) / hull.mobility[1][1]).max(0.);
            vec![Push::at(hull.at.chart, [0.; 3], [0., up, 0.])]
        }
    }

    let mut ramp = Slipway(GRAVITY);
    let mut boat = Boat::landing_craft(Location::ZERO, 0.);
    let v = &mut boat.vessel;
    v.body.free = [0., 1., 0., 0., 0., 0.];
    v.body.turn = DQuat::IDENTITY;
    v.body.at.y = v.centre.y - 0.15;
    v.patch = None;
    v.wells[0].volume = 0.1;
    v.wells[0].drains = 0.;
    for _ in 0..360 {
        boat.meet(&mut ramp, Location::ZERO, TICK);
    }
    assert!(boat.rests() && boat.gauges().aground);
    assert!(boat.gauges().aboard > 0. && boat.vessel.wet.volume > 0.);
    let part = boat.vessel.aground;
    ramp.0 = MOON;
    boat.meet(&mut ramp, Location::ZERO, TICK);
    assert!(!boat.rests());
    assert!((boat.vessel.aground - part).abs() < 0.01);
    assert!(boat.body().velocity.y.abs() < 1e-3, "{:?}", boat.body());
}
