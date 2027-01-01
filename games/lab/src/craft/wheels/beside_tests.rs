//! Somebody beside a dropped motorcycle, with everything that is solid there. They press the
//! key once, wherever they stand.
use super::*;
use crate::craft::{Keys, bumps::Bumps, person};
use glam::{DQuat, DVec3};
use oxel_bodies::{Bodies, Pose, Shape, Solid};
use oxel_ground::Column;
use oxel_walker::skeleton::Joint;
use std::f64::consts::{FRAC_PI_4, PI, TAU};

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
    /// When the bike came up last.
    rose: Option<f64>,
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
            rose: None,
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
        self.tick(&helm, WHO);
    }
    /// One step with the player in that craft.
    fn tick(&mut self, helm: &Helm, at_helm: usize) {
        let dt = 1. / f64::from(self.hz);
        for (i, (_, craft)) in self.crafts.iter_mut().enumerate() {
            craft.steer((i == at_helm).then_some(helm), dt);
        }
        for (_, craft) in &mut self.crafts {
            craft.act(&mut self.world, dt);
        }
        if let Ok([(_, bike), (_, who)]) = self.crafts.get_disjoint_mut([BIKE, WHO]) {
            let who = if at_helm == WHO { who.walker() } else { None };
            bike.guide(who, helm, dt);
        }
        self.bumps.meet(&mut self.world, &mut self.crafts);
        let mut met = self.bumps.guests(&mut self.crafts);
        let focus = met[WHO].at();
        let mut guests: Vec<&mut (dyn Guest + Send)> = met.iter_mut().map(|m| m as _).collect();
        self.world
            .step_among(dt, Controls::default(), Some(focus), &mut guests);
        self.time += dt;
        let time = self.time;
        if at_helm == BIKE {
            return;
        }
        if self.bike().needs_lift() || self.bike().lean()[0].abs() > 0.4 {
            self.rose = None;
        } else {
            self.rose.get_or_insert(time);
        }
    }
    /// Somebody gets on, rides a little with the bar turned and wants to get off while it still
    /// rolls. How long they sit there from then on, s.
    fn gets_off(&mut self, gas: f64, steer: f64, most: f64) -> Option<f64> {
        let mut helm = Helm::default();
        for (seconds, throttle, steer) in [(1.5, 0., 0.), (gas, 1., 0.), (0.3, 0., steer)] {
            (helm.controls.throttle, helm.controls.steer) = (throttle, steer);
            helm.controls.brake = throttle == 0. && steer == 0.;
            for _ in 0..(seconds * f64::from(self.hz)).round() as i32 {
                self.tick(&helm, BIKE);
            }
        }
        let from = self.time;
        let bike = &mut self.crafts[BIKE].1;
        let mut off = bike.leave_for(&person::CARD);
        while !off {
            if self.time - from > most {
                return None;
            }
            self.tick(&helm, BIKE);
            let bike = &mut self.crafts[BIKE].1;
            off = bike.dismount().is_some() && bike.leave_for(&person::CARD);
        }
        let shown = self.crafts[BIKE].1.show(&self.world);
        let (at, heading) = (shown.at, shown.heading());
        let side = self.crafts[BIKE].1.off();
        if let Some(side) = side {
            self.crafts[BIKE].1.steps_off(side);
        }
        let side = side.unwrap_or(1.);
        let (s, c) = heading.sin_cos();
        let mut at = at.translated([0.75 * side * c, 0., -0.75 * side * s]);
        at.local[1] = self.world.sample(at).height;
        self.who().relocate(at, heading - side * 0.5 * PI);
        Some(self.time - from)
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
            let parked = self.bike().rests_on_stand() && !self.bike().needs_lift();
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

/// Any heading, side, place, look and angle of the bar.
#[test]
fn one_press_picks_the_motorcycle_up_from_thirty_random_starts() {
    let mut dice = Dice(2612);
    let mut faults = vec![];
    for k in 0..30 {
        let hz = [30, 60, 144][k % 3];
        let lean = dice.within(1., 1.4) * if dice.next() < 0.5 { -1. } else { 1. };
        let (heading, bars) = (dice.within(0., TAU), dice.within(-0.6, 0.6));
        let (s, c) = dice.within(0., TAU).sin_cos();
        let far = dice.within(1.2, 3.);
        let faces = dice.within(0., TAU);
        let mut scene = Scene::new(hz, |_| rolled(0.), heading, lean, [far * s, far * c], faces);
        let bike = &mut scene.crafts[BIKE].1;
        bike.place(&mut scene.world, Location::ZERO, heading);
        bike.lay([lean, 0.], 0.1, bars);
        scene.wait(1.5);
        let done = scene.lifts(18.);
        let text = format!(
            "RANDOM {k}: {hz} Hz, {heading:.1}, {lean:.1}, bar {bars:.1}, from {:.1?}: {done:.1?}",
            [far * s, far * c]
        );
        let text = format!("{text}, up {}", scene.rose.is_some());
        eprintln!("{text}");
        if done.is_err() {
            faults.push(text);
        }
    }
    assert!(faults.is_empty(), "{} of 30: {faults:#?}", faults.len());
}

/// Close to it there is hardly room to turn. They went back and forth behind its wheel.
#[test]
fn one_press_picks_it_up_from_right_beside_it() {
    let mut faults = vec![];
    for k in 0..24 {
        let hz = [30, 60, 144][k % 3];
        let lean = if k % 2 == 0 { -1.3 } else { 1.3 };
        let turn = TAU * (k as f64 + 0.4) / 24.;
        let far = [0.9, 1.1][k / 2 % 2];
        let who = [far * turn.sin(), far * turn.cos()];
        let mut scene = Scene::new(hz, |_| rolled(0.), 0.9, lean, [3., 3.], 0.);
        scene.wait(1.);
        // Beside what lies there, or on the edge of it.
        let (s, c) = 0.9_f64.sin_cos();
        let mid = scene.bike_at() + 0.3 * lean * DVec3::new(c, 0., -s);
        let [left, ahead] = who;
        let at = Location::new(
            mid.x + left * c + ahead * s,
            0.,
            mid.z + ahead * c - left * s,
        );
        scene.who().relocate(at, 2. * turn);
        scene.wait(0.5);
        let done = scene.lifts(18.);
        let text = format!("CLOSE {k}: {hz} Hz, {lean} from {who:.1?}: {done:.1?}");
        eprintln!("{text}");
        if !matches!(done, Ok(took) if took < 14.) {
            faults.push(text);
        }
    }
    assert!(faults.is_empty(), "{} of 24: {faults:#?}", faults.len());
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
                let done = scene.lifts(24.);
                // Long enough for one that would fall once nobody holds it.
                if done.is_ok() {
                    // Boots slide in the dirt that they dug up. Nobody leans on it from here on.
                    let mut at = scene.who().at().translated([5., 0., 0.]);
                    at.local[1] = scene.world.sample(at).height;
                    scene.who().relocate(at, 0.);
                }
                scene.wait(6.);
                let stands = done.is_ok();
                let up = scene.bike().up()[1] > 0.85;
                let held = scene.who().hands.iter().all(Option::is_some);
                let went = (scene.bike_at() - from).length();
                let text = format!("{deg}°, heading {heading:.1}, {lean}: {done:.1?}, {went:.1} m");
                eprintln!("{text}");
                // To turn it round on a slope takes some metres.
                if !(up && (stands || held)) || went > 5. {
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
#[test]
fn it_comes_up_on_slopes_of_22_degrees() {
    comes_up_on_a_slope(22., |[x, _]| hill(0.404 * x));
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

/// The tyres push against the side of a stop behind them while the bike comes up. That ended
/// the game, and nothing may come of it but a lift.
#[test]
fn a_kerb_behind_its_tyres_does_no_harm() {
    let mut faults = vec![];
    for (k, far) in [0.35, 0.5, 0.65, 0.8, 0.95, 1.1].into_iter().enumerate() {
        for lean in [-1.3, 1.3] {
            let hz = [30, 60, 144][k % 3];
            let side = f64::signum(lean);
            let flat: Land = |_| rolled(0.);
            let mut scene = Scene::new(hz, flat, 0., lean, [1.6 * side, 0.4], 0.);
            let kerb = Solid::new(Shape::cuboid([0.1, 0.08, 1.2]), 2400.);
            let place = Pose::at(Location::new(-far * side, 0.08, 0.));
            scene.bodies.lay(&mut scene.world, kerb, place, true);
            scene.wait(1.5);
            let done = scene.lifts(18.);
            let text = format!("BEHIND {hz} Hz, {lean}, {far} m: {done:.1?}");
            eprintln!("{text}");
            // With the foot of the stand on the stop they may keep hold of it.
            let held = scene.who().hands.iter().all(Option::is_some);
            if done.is_err() && !(held && scene.bike().up()[1] > 0.95) {
                faults.push(text);
            }
        }
    }
    assert!(faults.is_empty(), "{} of 12: {faults:#?}", faults.len());
}

/// On its bars and its saddle. They push it over onto its side first.
#[test]
fn a_motorcycle_on_its_back_comes_up_too() {
    let mut faults = vec![];
    for hz in [30, 60, 144] {
        for (heading, who) in [(0., [1.8, 0.2]), (2., [-1.7, -0.6])] {
            let mut scene = Scene::new(hz, |_| rolled(0.), heading, 1.3, who, 0.);
            let bike = &mut scene.crafts[BIKE].1;
            bike.place(&mut scene.world, Location::ZERO, heading);
            bike.lay([2.95, 0.], 0.5, 0.);
            scene.wait(2.);
            let over = scene.bike().up()[1];
            let done = scene.lifts(24.);
            let text = format!("BACK {hz} Hz, {heading}, {who:?}: up {over:.2}, {done:.1?}");
            eprintln!("{text}");
            if done.is_err() {
                faults.push(text);
            }
        }
    }
    assert!(faults.is_empty(), "{} of 6: {faults:#?}", faults.len());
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

/// Numbers from 0 to 1 that look random and are the same each time.
struct Dice(u64);
impl Dice {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) as f64 / u64::MAX as f64
    }
    fn within(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * self.next()
    }
}

impl Scene {
    /// Somebody lies on the ground, so far from the middle of what comes down on them.
    fn lies(&mut self, at: [f64; 2], faces: f64, nose: f64) {
        let place = Location::new(at[0], 0., at[1]);
        let aside = Location::new(-30., 0., 0.);
        self.crafts[BIKE].1.place(&mut self.world, aside, 0.);
        self.crafts[WHO].1.place(&mut self.world, place, faces);
        self.crafts[WHO].1.lay([0., nose], -0.65, 0.);
        self.wait(0.7);
    }
    /// How long until they stand on their feet for good, s.
    fn gets_up(&mut self, most: f64) -> Option<f64> {
        let (from, mut since) = (self.time, None);
        while self.time - from < most {
            self.step(false, 0.);
            let time = self.time;
            if self.who().lies() {
                since = None;
            } else if time - *since.get_or_insert(time) > 0.5 {
                return Some(since? - from);
            }
        }
        None
    }
}

/// Most are free within 7 s. Who has both legs under it takes longer, s. Two of ten may take
/// twice that, when it slips back onto them. Of all 60 it is two.
const SOON: f64 = 13.;

/// They lay under it for good and did not move a hand. Arms push it up and away, elbows pull
/// them out, and then they get up beside it.
fn gets_free(seed: u64, land: Land) {
    let mut dice = Dice(seed);
    let (mut late, mut faults) = (vec![], vec![]);
    for k in 0..10 {
        let hz = [30, 60, 144][k % 3];
        let side = if dice.next() < 0.5 { -1. } else { 1. };
        let lean = side * dice.within(1., 1.35);
        let at = [side * dice.within(0.15, 1.), dice.within(-0.6, 0.6)];
        let faces = dice.within(0., TAU);
        let nose = dice.within(1.2, 1.6) * if dice.next() < 0.5 { -1. } else { 1. };
        let above = dice.within(0.3, 0.5);
        let mut scene = Scene::new(hz, land, 0., 0., [6., 0.], 0.);
        scene.lies(at, faces, nose);
        scene.crafts[BIKE]
            .1
            .place(&mut scene.world, Location::ZERO, 0.);
        scene.crafts[BIKE].1.lay([lean, 0.], above, 0.);
        scene.wait(0.5);
        let took = scene.gets_up(2. * SOON);
        let text =
            format!("{k}: {hz} Hz, {lean:.1} onto {at:.1?}, {faces:.1}, {nose:.1}: {took:.1?} s");
        eprintln!("{text}");
        match took {
            None => faults.push(text),
            Some(s) if s > SOON => late.push(text),
            _ => {}
        }
    }
    assert!(faults.is_empty(), "{} of 10: {faults:#?}", faults.len());
    assert!(late.len() <= 2, "{} of 10 took long: {late:#?}", late.len());
}
#[test]
fn who_lies_under_the_motorcycle_gets_free() {
    gets_free(82, |_| rolled(0.));
}
#[test]
fn who_lies_under_the_motorcycle_gets_free_again() {
    gets_free(83, |_| rolled(0.));
}
#[test]
fn who_lies_under_the_motorcycle_gets_free_once_more() {
    gets_free(84, |_| rolled(0.));
}

/// It presses them into loose ground. At 30 steps a second each of them stunned them anew, and
/// they never began to push.
#[test]
fn who_lies_under_the_motorcycle_on_dirt_gets_free() {
    gets_free(85, |_| hill(0.));
}
#[test]
fn who_lies_under_the_motorcycle_on_dirt_gets_free_again() {
    gets_free(86, |_| hill(0.));
}
#[test]
fn who_lies_under_the_motorcycle_on_sand_gets_free() {
    gets_free(87, |_| soil([0., 0.4, 0., 0.], 0.35, 0.1));
}

/// The same arms and legs, whatever it is.
#[test]
fn who_lies_under_a_crate_or_a_log_gets_free() {
    let mut faults = vec![];
    for (name, half, density) in [
        ("crate", [0.4, 0.25, 0.4], 200.),
        ("log", [0.12, 0.12, 1.2], 600.),
    ] {
        for hz in [30, 60, 144] {
            for along in [-0.6, 0., 0.3] {
                let flat: Land = |_| rolled(0.);
                let mut scene = Scene::new(hz, flat, 0., 0., [6., 0.], 0.);
                scene.lies([4., 0.], 0., -1.5);
                let solid = Solid::new(Shape::cuboid(half), density);
                let turn = DQuat::from_rotation_y(0.5 * PI).to_array();
                let place = Pose {
                    turn,
                    ..Pose::at(Location::new(4., 0.7, along))
                };
                scene.bodies.add(&mut scene.world, solid, place);
                scene.wait(0.6);
                let took = scene.gets_up(13.);
                eprintln!("{name}, {hz} Hz, {along}: {took:.1?} s");
                if took.is_none_or(|s| s > SOON) {
                    faults.push(format!("{name}, {hz} Hz, {along}: {took:.1?} s"));
                }
            }
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
}

/// Whatever holds them, there is always this way out.
#[test]
fn r_puts_whoever_lies_under_something_on_their_feet_beside_it() {
    let mut faults = vec![];
    for hz in [30, 60, 144] {
        for bike in [false, true] {
            for along in [-0.3, 0.3] {
                let mut scene = Scene::new(hz, |_| rolled(0.), 0., 0., [6., 0.], 0.);
                scene.lies([4., 0.], 0., -1.5);
                if bike {
                    let at = Location::new(3.4, 0., along);
                    scene.crafts[BIKE].1.place(&mut scene.world, at, 0.);
                    scene.crafts[BIKE].1.lay([1.2, 0.], 0.4, 0.);
                } else {
                    let log = Solid::new(Shape::cuboid([0.12, 0.12, 1.2]), 600.);
                    let turn = DQuat::from_rotation_y(0.5 * PI).to_array();
                    let place = Pose {
                        turn,
                        ..Pose::at(Location::new(4., 0.7, along))
                    };
                    scene.bodies.add(&mut scene.world, log, place);
                }
                scene.wait(1.);
                let at = scene.crafts[WHO].1.show(&scene.world).at;
                scene.crafts[WHO].1.recover(&mut scene.world, at, 0.);
                let mut fell = false;
                for _ in 0..2 * hz {
                    scene.step(false, 0.);
                    fell |= scene.who().lies();
                }
                let text = format!("OUT {hz} Hz, bike {bike}, {along}: fell again {fell}");
                eprintln!("{text}");
                if fell {
                    faults.push(text);
                }
            }
        }
    }
    assert!(faults.is_empty(), "{} of 12: {faults:#?}", faults.len());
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
                let done = scene.lifts(24.);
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

/// A stand that comes out into a bank was thrown out of it at 7 m/s, and the bike with it.
#[test]
fn a_bank_under_the_stand_does_not_throw_a_motorcycle() {
    fn bank(x: f64, rises: f64, compaction: f64) -> Column {
        Column {
            height: if x > 0.1 { rises } else { 0. },
            compaction,
            ..hill(0.)
        }
    }
    let banks: [(&str, Land); 6] = [
        ("2 cm, loose", |[x, _]| bank(x, 0.02, 0.6)),
        ("4 cm, loose", |[x, _]| bank(x, 0.04, 0.6)),
        ("6 cm, loose", |[x, _]| bank(x, 0.06, 0.6)),
        ("2 cm, hard", |[x, _]| bank(x, 0.02, 1.)),
        ("4 cm, hard", |[x, _]| bank(x, 0.04, 1.)),
        ("6 cm, hard", |[x, _]| bank(x, 0.06, 1.)),
    ];
    let mut faults = vec![];
    for (name, land) in banks {
        for hz in [30, 60, 144] {
            let mut scene = Scene::new(hz, land, 0., 0., [6., 0.], 0.);
            scene.crafts[BIKE]
                .1
                .place(&mut scene.world, Location::ZERO, 0.);
            let mut most = 0_f64;
            for _ in 0..hz {
                scene.step(false, 0.);
                most = most.max(scene.bike().velocity[1]);
            }
            let text = format!("BANK {name}, {hz} Hz: up at {most:.2} m/s");
            eprintln!("{text}");
            if most > 0.8 {
                faults.push(text);
            }
        }
    }
    assert!(faults.is_empty(), "{} of 18: {faults:#?}", faults.len());
}

impl Scene {
    /// A bike on its stand, and somebody `who` m to its left and ahead of it.
    fn parked(hz: i32, land: Land, who: [f64; 2]) -> Self {
        let mut scene = Self::new(hz, land, 0.4, 0., who, 2.3);
        scene.crafts[BIKE]
            .1
            .place(&mut scene.world, Location::ZERO, 0.4);
        scene.wait(2.);
        scene
    }
    /// Press the key once and see when both hands are on it, s.
    fn takes_hold(&mut self, most: f64) -> Option<f64> {
        let from = self.time;
        self.step(true, 0.);
        while self.time - from < most {
            self.step(false, 0.);
            if self.who().hands.iter().all(Option::is_some) {
                return Some(self.time - from);
            }
        }
        None
    }
}

/// Without a lift before it, so that nothing but the stand decides. They take the parked bike
/// by the bars, put it back onto its stand and let go.
#[test]
fn whoever_parks_a_motorcycle_finds_it_standing() {
    let grounds: [(&str, Land); 4] = [
        ("rolled gravel", |_| rolled(0.)),
        ("slight slope", |[x, z]| rolled(0.06 * x + 0.05 * z)),
        ("loose gravel", |_| soil([0.4, 0., 0., 0.], 0.3, 0.05)),
        ("dirt", |_| soil([0., 0.05, 0.35, 0.], 0.5, 0.2)),
    ];
    let mut faults = vec![];
    for (name, land) in grounds {
        for hz in [30, 60, 144] {
            for side in [-1., 1.] {
                let mut scene = Scene::parked(hz, land, [0.9 * side, 0.]);
                let took = scene.takes_hold(8.);
                scene.wait(1.);
                scene.step(true, 0.);
                scene.wait(9.);
                let from = scene.bike_at();
                scene.wait(9.);
                let lean = scene.bike().lean()[0].to_degrees();
                let went = (scene.bike_at() - from).length();
                let held = scene.who().hands.iter().any(Option::is_some);
                let stands = took.is_some() && (2. ..28.).contains(&lean) && went < 0.08;
                let text = format!(
                    "PARK {name}, {hz} Hz, {side}: hold after {took:.1?}, {lean:.0}°, {went:.2} m, held {held}"
                );
                eprintln!("{text}");
                if !stands || held {
                    faults.push(text);
                }
            }
        }
    }
    assert!(faults.is_empty(), "{} of 24: {faults:#?}", faults.len());
}

/// Nine ways on each ground, at 30, 60 and 144 Hz, with the bar turned and still rolling. Then
/// they walk away from it, and 14 s after they wanted to get off somebody looks at it. Two of
/// 45 may still have it in their hands then, and get 6 s more. So many may be laid down, as long
/// as the game says why.
fn gets_off_everywhere(grounds: &[(&str, f64, Land)], lie_down: usize) {
    let rides: Vec<Parked> = std::thread::scope(|all| {
        let each = |(seed, ground)| all.spawn(move || gets_off_on(seed, ground));
        let all: Vec<_> = (7..).zip(grounds).map(each).collect();
        let rides = all.into_iter().map(|t| t.join().expect("nine rides"));
        rides.flatten().collect()
    });
    let all = rides.len();
    assert_eq!(all, 9 * grounds.len());
    let late = rides.iter().filter(|r| r.late).count();
    let laid: Vec<_> = rides.iter().filter_map(|r| r.laid.as_ref()).collect();
    assert!(laid.len() <= lie_down, "{} of {all}: {laid:#?}", laid.len());
    let faults: Vec<_> = rides.iter().filter_map(|r| r.fault.as_ref()).collect();
    assert!(faults.is_empty(), "{} of {all}: {faults:#?}", faults.len());
    assert!(late <= 2, "{late} of {all} still hold it after 14 s");
}
/// How it went each time.
#[derive(Default)]
struct Parked {
    fault: Option<String>,
    /// They laid it down and said why.
    laid: Option<String>,
    /// They still held it after 14 s.
    late: bool,
}
fn gets_off_on(seed: u64, ground: &(&str, f64, Land)) -> Vec<Parked> {
    let &(name, steep, land) = ground;
    let mut dice = Dice(seed);
    let mut rides = vec![];
    for k in 0..9 {
        let hz = [30, 60, 144][k % 3];
        let heading = 2. * PI * (k as f64 + dice.next()) / 9.;
        let (gas, steer) = (dice.within(0.3, 0.7), dice.within(-1., 1.));
        let text = format!("OFF {name} {steep}°, {hz} Hz, heading {heading:.1}, bar {steer:.1}");
        let mut scene = Scene::new(hz, land, heading, 0., [6., 0.], 0.);
        let off = scene.gets_off(gas, steer, 8.);
        // One that fell with them in the saddle is theirs to pick up.
        let fell = off.is_some() && scene.bike().needs_lift();
        let Some(off) = off else {
            eprintln!("{text}: still in the saddle");
            rides.push(Parked {
                fault: Some(format!("{text}: still in the saddle")),
                ..Default::default()
            });
            continue;
        };
        let (mut says, mut knocked) = (None, 0.);
        // Some want to walk away from it at once.
        let mut helm = Helm::default();
        let [x, _, z] = scene.who().at().relative_to(Location::ZERO);
        let gap = DVec3::new(x, 0., z) - scene.bike_at();
        helm.look = [gap.x.atan2(gap.z), 0.];
        helm.controls.throttle = f64::from(k as u32 % 2);
        let mut late = false;
        for tick in 0..20 * hz {
            if tick == 14 * hz {
                late = scene.who().hands.iter().any(Option::is_some);
                if !late {
                    break;
                }
            }
            scene.tick(&helm, WHO);
            if scene.who().lies() {
                knocked += 1. / f64::from(hz);
            }
            let line = scene.crafts[BIKE].1.says();
            says = line.filter(|l| l.contains("goes down")).or(says);
            if tick == 7 * hz && scene.who().hands == [None; 2] {
                // Nothing leans on them from here on.
                let mut at = scene.who().at().translated([5., 0., 0.]);
                at.local[1] = scene.world.sample(at).height;
                scene.who().relocate(at, 0.);
            }
        }
        let held = scene.who().hands.iter().any(Option::is_some);
        let bike = scene.bike();
        let spare = bike.stand_spare();
        let (lean, lies) = (bike.lean()[0].to_degrees(), bike.needs_lift());
        let bears = bike.stand_load() > 60. && bike.speed() < 0.05;
        let stands = bears && !lies && !held;
        let text = format!(
            "{text}: off after {off:.1} s, fell {fell}, {lean:.0}°, held {held}, spare {spare:.2?} m, {says:?}, lay there for {knocked:.1} s, late {late}"
        );
        eprintln!(
            "{text}, {}",
            if stands { "stands" } else { "does not stand" }
        );
        let laid = !stands && lies && (fell || says.is_some());
        let fault = off > 6. || knocked > 0. || !(stands || laid);
        rides.push(Parked {
            fault: fault.then(|| text.clone()),
            laid: laid.then_some(text),
            late,
        });
    }
    rides
}

/// Where the stand did not hold they sat in the saddle for good and nothing said why, and with
/// the stand downhill the bike went over it once they were off. Of 270 such stops, more than
/// these, they lay 4 down.
#[test]
fn whoever_gets_off_leaves_it_standing_on_up_to_8_degrees() {
    let grounds: [(&str, f64, Land); 5] = [
        ("apron", 0., |_| rolled(0.)),
        ("hill", 0., |_| hill(0.)),
        ("hill", 3., |[x, _]| hill(0.0524 * x)),
        ("hill", 5.5, |[x, _]| hill(0.0963 * x)),
        ("hill", 8., |[x, _]| hill(0.1405 * x)),
    ];
    gets_off_everywhere(&grounds, 1);
}

/// Where no stand holds they lay it down, and the game says why.
#[test]
fn whoever_gets_off_on_a_steep_slope_lays_it_down_at_worst() {
    let grounds: [(&str, f64, Land); 2] = [
        ("hill", 13., |[x, _]| hill(0.231 * x)),
        ("hill", 19., |[x, _]| hill(0.344 * x)),
    ];
    gets_off_everywhere(&grounds, 18);
}

/// Pushing it begins as easily as lifting it: from the front, the rear and either side.
#[test]
fn a_parked_motorcycle_is_pushed_from_any_spot() {
    let mut faults = vec![];
    for hz in [30, 60, 144] {
        for who in [[0.3, 2.2], [-0.3, -2.2], [2.4, 0.6], [-2.4, -0.6]] {
            let mut scene = Scene::parked(hz, |_| rolled(0.), who);
            let took = scene.takes_hold(10.);
            scene.wait(1.);
            let from = scene.bike_at();
            for _ in 0..4 * hz {
                scene.step(false, 1.);
            }
            let went = (scene.bike_at() - from).length();
            let up = scene.bike().up()[1];
            let text =
                format!("PUSH {hz} Hz, {who:?}: hold after {took:.1?}, {went:.1} m, up {up:.2}");
            eprintln!("{text}");
            if took.is_none() || went < 1.5 || up < 0.95 {
                faults.push(text);
            }
        }
    }
    assert!(faults.is_empty(), "{} of 12: {faults:#?}", faults.len());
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
