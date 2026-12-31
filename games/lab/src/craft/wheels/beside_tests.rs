//! Somebody beside a dropped motorcycle, with everything that is solid there. They press the
//! key once, wherever they stand.
use super::*;
use crate::craft::{Keys, bumps::Bumps, person};
use glam::{DQuat, DVec3};
use oxel_bodies::{Bodies, Pose, Shape, Solid};
use oxel_ground::Column;
use oxel_walker::skeleton::Joint;
use std::f64::consts::{FRAC_PI_4, PI};

type Land = fn([f64; 2]) -> Column;

/// Firm rolled gravel as between the strips of the Grounds.
fn rolled(height: f64) -> Column {
    Column {
        height,
        soil: [0.02, 0., 0., 0.],
        compaction: 0.6,
        moisture: 0.1,
        hardness: 0.95,
        ..Column::default()
    }
}

/// Dirt with some stones, as on the hills there.
fn hill(height: f64) -> Column {
    Column {
        height,
        soil: [0.08, 0.03, 0.29, 0.],
        compaction: 0.6,
        moisture: 0.1,
        hardness: 0.95,
        joints: 0.3,
        ..Column::default()
    }
}

struct Scene {
    world: Domain,
    bodies: Bodies,
    bumps: Bumps,
    crafts: Vec<(&'static Card, Box<dyn Craft>)>,
    hz: i32,
    /// Seconds since the start.
    time: f64,
}
const BIKE: usize = 0;
const WHO: usize = 1;

impl Scene {
    /// A bike that falls from this lean, and somebody `who` m to its left and ahead of it.
    fn new(hz: i32, land: Land, heading: f64, lean: f64, who: [f64; 2], faces: f64) -> Self {
        let mut world = Domain::new_empty(land);
        let bodies = Bodies::join(&mut world);
        let mut crafts: Vec<(&'static Card, Box<dyn Craft>)> = vec![
            (&MOTORCYCLE, (MOTORCYCLE.build)()),
            (&person::CARD, (person::CARD.build)()),
        ];
        for (_, craft) in &mut crafts {
            craft.launch(&mut world, &bodies);
        }
        let (s, c) = heading.sin_cos();
        let [left, ahead] = who;
        let at = Location::new(left * c + ahead * s, 0., ahead * c - left * s);
        crafts[BIKE].1.place(&mut world, Location::ZERO, heading);
        crafts[BIKE].1.lay([lean, 0.], 0.1, 0.);
        crafts[WHO].1.place(&mut world, at, faces);
        Self {
            world,
            bodies,
            bumps: Bumps::default(),
            crafts,
            hz,
            time: 0.,
        }
    }
    fn bike(&mut self) -> &Vehicle {
        let candidate = self.crafts[BIKE].1.traffic();
        candidate.expect("nobody rides it").vehicle
    }
    fn bike_at(&self) -> DVec3 {
        let at = self.crafts[BIKE].1.show(&self.world).at;
        at.relative_to(Location::ZERO).into()
    }
    fn who(&mut self) -> &mut oxel_walker::Person {
        self.crafts[WHO].1.walker().expect("on foot")
    }
    fn step(&mut self, key: bool, throttle: f64) {
        let dt = 1. / f64::from(self.hz);
        let helm = Helm {
            controls: Controls {
                throttle,
                ..Controls::default()
            },
            tapped: if key {
                Keys::from_iter([egui::Key::F])
            } else {
                Keys::default()
            },
            ..Helm::default()
        };
        self.crafts[BIKE].1.steer(None, dt);
        self.crafts[WHO].1.steer(Some(&helm), dt);
        for (_, craft) in &mut self.crafts {
            craft.act(&mut self.world, dt);
        }
        if let Ok([(_, bike), (_, who)]) = self.crafts.get_disjoint_mut([BIKE, WHO]) {
            bike.guide(who.walker(), &helm, dt);
        }
        self.bumps.meet(&mut self.world, &mut self.crafts);
        let mut met = self.bumps.guests(&mut self.crafts);
        let focus = met[WHO].at();
        let mut guests: Vec<&mut (dyn Guest + Send)> = met.iter_mut().map(|m| m as _).collect();
        self.world
            .step_among(dt, Controls::default(), Some(focus), &mut guests);
        self.time += dt;
    }
    fn wait(&mut self, seconds: f64) {
        for _ in 0..(seconds * f64::from(self.hz)).round() as i32 {
            self.step(false, 0.);
        }
    }
    /// Press the key once and see when the bike stands without them, s.
    fn lifts(&mut self, most: f64) -> Result<f64, String> {
        let from = self.time;
        self.step(true, 0.);
        while self.time - from < most {
            self.step(false, 0.);
            let parked = self.bike().stand_load() > 100. && !self.bike().needs_lift();
            if parked && self.who().hands == [None; 2] {
                return Ok(self.time - from);
            }
        }
        let says = self.crafts[BIKE].1.says();
        let lean = self.bike().lean()[0].to_degrees();
        let at = self.who().at().relative_to(Location::ZERO);
        Err(format!(
            "lean {lean:.0}°, they are at {at:.1?} and say {says:?}"
        ))
    }
}

/// He knelt with both hands on a kerb and nothing happened. They stood at the wheels and
/// walked against them. It was picked up from one spot beside the saddle, and from nowhere
/// else.
fn picked_up_from_all_around(hz: i32) {
    let mut faults = vec![];
    for lean in [if hz == 60 { -1.3 } else { 1.3 }] {
        for k in 0..8 {
            let turn = FRAC_PI_4 * f64::from(k) + 0.2;
            let far = if k % 2 == 0 { 2.9 } else { 1.8 };
            let who = [far * turn.sin(), far * turn.cos()];
            let flat: Land = |_| rolled(0.);
            let mut scene = Scene::new(hz, flat, 0.7 * f64::from(k), lean, who, 1.9 * turn);
            scene.wait(1.5);
            assert!(scene.bike().needs_lift(), "it stands before they come");
            match scene.lifts(18.) {
                Ok(took) => eprintln!("{hz} Hz, {lean} from {who:.1?}: {took:.1} s"),
                Err(why) => faults.push(format!("{hz} Hz, {lean} from {who:.1?}: {why}")),
            }
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
}
#[test]
fn one_press_picks_the_motorcycle_up_from_anywhere_at_30_hz() {
    picked_up_from_all_around(30);
}
#[test]
fn one_press_picks_the_motorcycle_up_from_anywhere_at_60_hz() {
    picked_up_from_all_around(60);
}
#[test]
fn one_press_picks_the_motorcycle_up_from_anywhere_at_144_hz() {
    picked_up_from_all_around(144);
}

/// Slopes to all sides. No stand holds on the steep ones: there they keep
/// hold of it, upright.
fn comes_up_on_a_slope(deg: f64, land: Land) {
    let mut faults = vec![];
    {
        for k in 0..4 {
            for lean in [-1.3, 1.3] {
                let heading = 0.5 * PI * f64::from(k) + 0.3;
                let mut scene = Scene::new(60, land, heading, lean, [2. * lean, 0.4], 0.);
                scene.wait(1.5);
                let from = scene.bike_at();
                let done = scene.lifts(18.);
                let stands = done.is_ok();
                let up = scene.bike().up()[1] > 0.9;
                let held = scene.who().hands.iter().all(Option::is_some);
                let went = (scene.bike_at() - from).length();
                let text = format!("{deg}°, heading {heading:.1}, {lean}: {done:.1?}, {went:.1} m");
                eprintln!("{text}");
                if !(stands || up && held) || went > 2.5 {
                    faults.push(text);
                }
            }
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
}
#[test]
fn it_comes_up_on_slopes_of_8_degrees() {
    comes_up_on_a_slope(8., |[x, _]| hill(0.1405 * x));
}
#[test]
fn it_comes_up_on_slopes_of_16_degrees() {
    comes_up_on_a_slope(16., |[x, _]| hill(0.2867 * x));
}
/// The picture of the player: it lies on a wheel stop. Along it, across it, and with the
/// stop where they have to walk.
#[test]
fn a_kerb_under_it_or_in_the_way_does_not_matter() {
    let mut faults = vec![];
    for (name, at, turn) in [
        ("under the saddle", [0.9, -0.2], 0.),
        ("across", [0.7, 0.], 0.5 * PI),
        ("under the feet", [1.5, -0.2], 0.),
        ("on the way", [0.2, -1.7], 0.5 * PI),
    ] {
        for lean in [-1.3, 1.3] {
            let flat: Land = |_| rolled(0.);
            let side = f64::signum(lean);
            let mut scene = Scene::new(60, flat, 0., lean, [-1.5 * side, -1.2], 0.);
            let kerb = Solid::new(Shape::cuboid([0.1, 0.06, 0.9]), 2400.);
            let turn = DQuat::from_rotation_y(turn).to_array();
            let place = Pose {
                turn,
                ..Pose::at(Location::new(at[0] * side, 0.055, at[1]))
            };
            scene.bodies.lay(&mut scene.world, kerb, place, true);
            scene.wait(1.5);
            match scene.lifts(18.) {
                Ok(took) => eprintln!("{name}, {lean}: {took:.1} s"),
                Err(why) => faults.push(format!("{name}, {lean}: {why}")),
            }
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
}

/// With the legs: hips over the boots and well off the ground, knees too, the back in one
/// line, and both hands on the bike while they pull on it. It takes three to five seconds.
#[test]
fn a_lift_is_a_squat_with_a_straight_back() {
    for hz in [30, 60, 144] {
        for lean in [-1.3, 1.3] {
            let flat: Land = |_| rolled(0.);
            let mut scene = Scene::new(hz, flat, 0., lean, [1.6 * lean, 0.], 0.);
            scene.wait(1.5);
            scene.step(true, 0.);
            let (mut held, mut up, mut lowest) = (None, None, f64::MAX);
            let mut grabs = None;
            let lay = scene.bike().lean()[0].abs();
            while scene.time < 16. && up.is_none() {
                scene.step(false, 0.);
                let time = scene.time;
                let who = scene.who();
                if who.hands.iter().any(Option::is_none) {
                    continue;
                }
                let from = *grabs.get_or_insert(time);
                if held.is_none() && lay - scene.bike().lean()[0].abs() < 0.03 {
                    continue;
                }
                let who = scene.who();
                let since = time - *held.get_or_insert(time);
                let pose = who.shown().pose();
                let at = |j: Joint| DVec3::from(pose.joints[j as usize].at);
                let floor = pose.place.relative_to(Location::ZERO)[1];
                let high = |j: Joint| at(j).y + floor;
                lowest = lowest.min(high(Joint::Pelvis));
                assert!(high(Joint::Pelvis) > 0.44, "{hz} Hz: hips on the ground");
                let knees = high(Joint::ShinL).min(high(Joint::ShinR));
                assert!(knees > 0.2, "{hz} Hz at {since:.1} s: kneels, {knees:.2} m");
                let hands = high(Joint::HandL).min(high(Joint::HandR));
                assert!(
                    hands > 0.08,
                    "{hz} Hz at {since:.1} s: hands at {hands:.2} m"
                );
                let (low, mid) = (
                    at(Joint::Spine) - at(Joint::Pelvis),
                    at(Joint::Neck) - at(Joint::Chest),
                );
                let bent = low.angle_between(mid).to_degrees();
                assert!(
                    bent < 25.,
                    "{hz} Hz at {since:.1} s: back bent by {bent:.0}°"
                );
                if scene.bike().lean()[0].abs() < 0.12 {
                    up = Some(time - from);
                }
            }
            let up = up.expect("it comes up");
            eprintln!("{hz} Hz, {lean}: up after {up:.1} s, hips down to {lowest:.2} m");
            assert!((2.8..5.).contains(&up), "{hz} Hz: {up:.1} s");
            assert!(lowest < 0.62, "{hz} Hz: they stoop from {lowest:.2} m");
        }
    }
}

/// Two centimetres of rolled gravel were enough to make the stand useless. The shoe sinks
/// in until the ground bears it, and there the bike stays.
fn soil(soil: [f64; 4], compaction: f64, moisture: f64) -> Column {
    Column {
        soil,
        compaction,
        moisture,
        hardness: 0.95,
        ..Column::default()
    }
}
fn stays_parked(name: &str, land: Land, may_hold: bool) {
    let mut faults = vec![];
    {
        for hz in [30, 60, 144] {
            for lean in [-1.3, 1.3] {
                let mut scene = Scene::new(hz, land, 0.4, lean, [1.7 * lean, 0.], 0.);
                scene.wait(1.5);
                let done = scene.lifts(18.);
                let from = scene.bike_at();
                scene.wait(12.);
                let lean = scene.bike().lean()[0].to_degrees();
                let went = (scene.bike_at() - from).length();
                let held = scene.who().hands.iter().all(Option::is_some) && lean.abs() < 8.;
                let stands = done.is_ok() && (2. ..28.).contains(&lean) && went < 0.08;
                let stands = stands || may_hold && done.is_err() && held;
                let text = format!("{name}, {hz} Hz, {lean:.0}°, {went:.2} m after {done:.1?}");
                eprintln!("{text}");
                if !stands {
                    faults.push(text);
                }
            }
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
}
#[test]
fn a_parked_motorcycle_stays_on_rolled_gravel() {
    stays_parked("rolled gravel", |_| rolled(0.), false);
}
#[test]
fn a_parked_motorcycle_stays_on_a_slight_slope() {
    stays_parked("slope", |[x, z]| rolled(0.06 * x + 0.05 * z), false);
}
#[test]
fn a_parked_motorcycle_stays_on_loose_gravel() {
    stays_parked(
        "loose gravel",
        |_| soil([0.4, 0., 0., 0.], 0.3, 0.05),
        false,
    );
}
#[test]
fn a_parked_motorcycle_stays_on_dirt() {
    stays_parked("dirt", |_| soil([0., 0.05, 0.35, 0.], 0.5, 0.2), false);
}
#[test]
fn nobody_leaves_a_motorcycle_that_sinks_into_sand() {
    stays_parked("sand", |_| soil([0., 0.4, 0., 0.], 0.35, 0.1), true);
}

/// Nobody can lift it out of three metres of water, and nobody could get it back either.
#[test]
fn a_motorcycle_in_deep_water_comes_ashore() {
    let lake: Land = |[x, _]| Column {
        height: (-0.2 * x).clamp(-3., 0.5),
        water_level: Some(0.),
        ..rolled(0.)
    };
    let mut scene = Scene::new(60, lake, 0., 1.3, [-20., 0.], 0.);
    scene.crafts[BIKE]
        .1
        .place(&mut scene.world, Location::new(22., 0., 0.), 0.);
    scene.crafts[BIKE].1.lay([1.3, 0.], 0., 0.);
    scene.wait(3.);
    assert!(scene.bike().needs_lift());
    let at = scene.crafts[BIKE].1.show(&scene.world).at;
    assert!(scene.world.sample(at).water > 2.5, "it is not deep there");
    assert!(scene.crafts[BIKE].1.lost(&scene.world));
    scene.crafts[BIKE].1.recover(&mut scene.world, at, 0.);
    scene.wait(2.);
    let at = scene.crafts[BIKE].1.show(&scene.world).at;
    assert!(scene.world.sample(at).water < 0.35, "still in the water");
    assert!(!scene.bike().needs_lift() && scene.crafts[BIKE].1.can_mount());
    // Where somebody can lift it they have to, and are told so.
    scene.crafts[BIKE].1.lay([1.3, 0.], 0.1, 0.);
    scene.wait(2.);
    scene.crafts[BIKE].1.recover(&mut scene.world, at, 0.);
    assert!(scene.bike().needs_lift() && scene.crafts[BIKE].1.says().is_some());
}
