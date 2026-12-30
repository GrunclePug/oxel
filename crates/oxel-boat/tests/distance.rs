//! Two ends of the same simulation crossing a detail boundary.
use glam::DVec3;
use oxel_boat::{Boat, race::Racing};
use oxel_ground::{
    Ground, Guest, Jet, Location,
    systems::{
        ground::Surface,
        params::{Configuration, Layer, Order, Scope, Value},
    },
};

#[derive(Default)]
struct Lake {
    jets: usize,
    bar: bool,
}
impl Ground for Lake {
    fn sample(&self, _: f64, z: f64) -> Surface {
        let depth = if self.bar && z > 5. { 1. } else { 8. };
        Surface {
            height: -depth,
            water_depth: depth,
            ..Default::default()
        }
    }
    fn peel(&mut self, _: &Jet) -> [f64; 3] {
        self.jets += 1;
        [0.; 3]
    }
}

fn launch() -> Boat {
    let mut boat = Boat::landing_craft(Location::ZERO, 0.);
    boat.controls.throttle = 1.;
    boat.observe(&[], false);
    boat
}
const DT: f64 = 1. / 60.;

#[test]
fn a_saved_boat_sails_on_from_afar_and_returns() -> std::io::Result<()> {
    use oxel_boat::state::{decode, encode, encode_vessel};
    let mut lake = Lake::default();
    let mut live = launch();
    live.vessel.body.velocity.z = 11.;
    let from = live.at();
    // Ten steps end between two readings of the table.
    for _ in 0..10 {
        live.observe(&[], false);
        live.meet(&mut lake, from, DT);
    }
    assert!(live.is_distant());
    let mut resumed = decode(&encode(&live)?)?;
    assert!(resumed.is_distant());
    for i in 0..40 {
        let near = [live.at()];
        let players = if i < 20 { &near[..0] } else { &near };
        for b in [&mut live, &mut resumed] {
            b.observe(players, false);
            b.meet(&mut lake, from, DT);
        }
        assert_eq!(live.is_distant(), i < 20);
        // Each names its new wake for itself, so ask the hulls.
        let [a, b] = [&live, &resumed].map(|b| encode_vessel(&b.vessel));
        assert!(a? == b?, "they part at step {i}");
    }
    Ok(())
}

#[test]
fn approach() {
    let mut lake = Lake::default();
    let mut boat = launch();
    boat.vessel.body.velocity.z = 11.;
    let from = boat.at();
    let observer = from.translated([0., 0., 226.]);
    let mut changed = false;
    println!("trace,time_s,distance_m,far,z_m,speed_m_s,trim_deg,draught_m,y_m,heel_deg");
    for i in 0..480 {
        let p = boat.pose();
        let old = boat.gauges();
        let far = boat.is_distant();
        let distance = observer.relative_to(p.at)[2];
        boat.observe(&[observer], false);
        boat.meet(&mut lake, from, DT);
        let g = boat.gauges();
        let [_, y, z] = boat.at().relative_to(from);
        println!(
            "trace,{:.6},{distance:.6},{},{z:.6},{:.6},{:.6},{:.6},{y:.6},{:.6}",
            (i + 1) as f64 * DT,
            u8::from(boat.is_distant()),
            g.speed,
            g.trim,
            g.draught,
            g.heel
        );
        if far && !boat.is_distant() {
            assert!(distance <= 162. && distance > 161.);
            assert!((DVec3::from(boat.at().relative_to(p.at)) - p.velocity * DT).length() < 0.01);
            assert!((g.speed - old.speed).abs() < 0.1);
            assert!((g.trim - old.trim).abs() < 0.1);
            assert!((g.clearance - old.clearance).abs() < 0.01);
            assert!(
                (g.draught - old.draught).abs() < 0.005,
                "{} {}",
                old.draught,
                g.draught
            );
            changed = true;
        }
        if !changed {
            assert!(boat.is_distant());
            assert!(boat.contact().strips.is_empty() && boat.wake().is_none());
            assert_eq!(lake.jets, 0);
        }
    }
    assert!(changed && boat.wake().is_some() && !boat.contact().strips.is_empty() && lake.jets > 0);
}

#[test]
fn same_helm_over_elapsed_time() {
    let run = |dt: f64| {
        let mut boat = launch();
        boat.controls.wheel = 0.3;
        for _ in 0..(6. / dt).round() as usize {
            boat.meet(&mut Lake::default(), Location::ZERO, dt);
            assert!(boat.is_distant());
        }
        let g = boat.gauges();
        assert!(
            g.fuel > 0.
                && g.speed > 7.
                && g.heel < -1.
                && boat.at().relative_to(Location::ZERO)[0] > 2.
        );
        let momentum = boat.vessel.momentum();
        for (p, j) in momentum.into_iter().zip(boat.vessel.books) {
            assert!((p + j).abs() < 1e-6);
        }
        boat
    };
    let fine = run(1. / 240.);
    for dt in [1. / 15., DT, 1. / 113.] {
        let coarse = run(dt);
        let gap = DVec3::from(coarse.at().relative_to(fine.at())).length();
        assert!(gap < 0.5, "dt {dt}, gap {gap}");
        assert!((coarse.gauges().speed - fine.gauges().speed).abs() < 0.1);
    }
}

#[test]
fn restore_between_samples_and_keep_what_is_aboard() {
    let mut boat = launch();
    let mut lake = Lake::default();
    boat.meet(&mut lake, Location::ZERO, 0.047);
    assert!(boat.is_distant());
    let saved = boat.checkpoint();
    let mut other = Boat::restore(&saved);
    for i in 0..40 {
        for b in [&mut boat, &mut other] {
            b.controls.wheel = -0.2;
            b.observe(&[], i >= 32);
            b.meet(&mut lake, Location::ZERO, DT);
        }
        assert_eq!(boat.at(), other.at());
        assert_eq!(boat.pose().turn, other.pose().turn);
        assert_eq!(boat.pose().velocity, other.pose().velocity);
        assert_eq!(boat.is_distant(), i < 32);
    }
    for case in 0..5 {
        let mut b = Boat::restore(&saved);
        match case {
            0 => b.vessel.body.mass += 100.,
            1 => b.vessel.wells[0].volume = 0.15,
            2 => b.shove(&[30., 0., 0., 0., 0., 0.]),
            3 => lake.bar = true,
            _ => {
                lake.bar = false;
                b.observe(&[Location::new(900., 0., 0.), b.at()], false);
            }
        }
        b.meet(&mut lake, Location::ZERO, DT);
        assert!(!b.is_distant(), "case {case}");
        assert!(b.vessel.patch.is_some());
        match case {
            0 => assert_eq!(b.body().mass, boat.body().mass + 100.),
            1 => assert!(b.gauges().aboard > 0.14),
            2 => assert!(b.body().velocity.x > 0.),
            _ => {}
        }
    }
}

#[test]
fn the_scene_can_override_the_world_and_game_without_a_refit() {
    let mut rules = Configuration::default();
    let scope = Scope {
        world: "lake",
        scene: "start",
    };
    for (layer, radius) in [
        (Layer::Game, 400.),
        (Layer::World, 200.),
        (Layer::Scene, 100.),
    ] {
        rules.edit(
            scope,
            layer,
            &Order::Set("distance/open water".into(), Value::Number(radius)),
        );
    }
    let mut boat = launch();
    let fit = boat.fit();
    for (world, scene, far) in [
        ("sea", "start", false),
        ("lake", "other", false),
        ("lake", "start", true),
        ("lake", "other", false),
    ] {
        let resolved = rules.resolved(Scope { world, scene });
        assert!(Order::Add(resolved).obey(&mut boat).is_empty());
        boat.observe(&[Location::new(150., 0., 0.)], false);
        boat.meet(&mut Lake::default(), Location::ZERO, DT);
        assert_eq!(boat.is_distant(), far);
        assert_eq!(boat.fit(), fit);
    }
}

#[test]
fn race_is_only_started_close_to_a_player() {
    let mut craft = Racing::new(launch());
    let mut lake = Lake::default();
    for _ in 0..60 {
        craft.meet(&mut lake, Location::ZERO, DT);
    }
    assert!(craft.boat.is_distant() && craft.water.race().rests());
    assert!(craft.water.shown().is_none() && lake.jets == 0);
    craft.boat.observe(&[Location::new(100., 0., 0.)], false);
    for _ in 0..6 {
        craft.meet(&mut lake, Location::ZERO, DT);
    }
    assert!(!craft.boat.is_distant() && craft.water.race().rests());
    craft.boat.observe(&[craft.at()], false);
    for _ in 0..6 {
        craft.meet(&mut lake, Location::ZERO, DT);
    }
    assert!(!craft.water.race().rests());
}

#[test]
fn outer_tiles_return_to_the_lake_unless_any_player_is_close() {
    let mut craft = Racing::new(launch());
    craft.boat.vessel.body.velocity.z = 13.;
    let mut lake = Lake::default();
    let mut counts = vec![];
    for near in [true, false, true] {
        for _ in 0..30 {
            let at = craft.at();
            let players = [at.translated([38., 0., 0.]), at];
            craft.boat.observe(&players[..1 + usize::from(near)], false);
            craft.meet(&mut lake, Location::ZERO, DT);
        }
        let water = &craft.water.race().water;
        assert_eq!(water.books.faults, 0);
        counts.push(water.map.live.len());
    }
    assert!(
        counts[0] > 32 && (1..=10).contains(&counts[1]) && counts[2] > 32,
        "{counts:?}"
    );
}

#[test]
fn distant_engines_in_gear_turn_with_their_shafts() {
    let mut boat = launch();
    boat.vessel.body.velocity.z = 16.;
    boat.controls.throttle = 0.25;
    for _ in 0..20 {
        boat.meet(&mut Lake::default(), Location::ZERO, DT);
        for d in &boat.vessel.drives {
            assert_eq!(d.dogs, 1.);
            assert!((d.crank - d.spin * d.ratio).abs() < 1e-9);
        }
    }
}

#[test]
fn a_player_and_craft_use_the_same_chart() {
    let at = Location::at_cell(1 << 56, -123).on(8);
    let mut boat = Boat::landing_craft(at, 0.);
    boat.observe(&[at.on(1)], false);
    boat.meet(&mut Lake::default(), at, DT);
    assert!(boat.is_distant());
    boat.observe(&[at], false);
    boat.meet(&mut Lake::default(), at, DT);
    assert!(!boat.is_distant());
}

#[test]
fn leaving_with_a_partial_sheet_and_live_wash() {
    let mut launch = Racing::new(launch());
    let mut lake = Lake::default();
    launch.boat.observe(&[Location::ZERO], false);
    launch.boat.vessel.body.velocity.z = 9.;
    for _ in 0..31 {
        launch.meet(&mut lake, Location::ZERO, DT / 2.);
    }
    assert!(lake.jets > 0 && !launch.water.race().rests());
    let jets = lake.jets;
    launch.boat.observe(&[], false);
    for _ in 0..5 {
        launch.meet(&mut lake, Location::ZERO, DT / 2.);
        assert!(launch.boat.is_distant());
        assert!(launch.water.race().rests() && launch.water.shown().is_none());
        assert!(launch.boat.contact().strips.is_empty());
        assert_eq!(lake.jets, jets);
    }
}

#[test]
fn distance_does_not_wake_an_idle_boat() {
    let mut boat = Boat::landing_craft(Location::ZERO, 0.);
    let mut lake = Lake::default();
    for _ in 0..60 {
        boat.meet(&mut lake, Location::ZERO, 1. / 15.);
    }
    assert!(boat.rests());
    let fuel = boat.gauges().fuel;
    for players in [&[][..], &[Location::ZERO][..]] {
        boat.observe(players, false);
        boat.meet(&mut lake, Location::ZERO, DT);
        assert!(boat.rests());
        assert_eq!(boat.gauges().fuel, fuel);
    }
}

#[test]
fn a_load_that_arrives_while_asleep_needs_the_full_hull() {
    let mut boat = launch();
    boat.controls.throttle = 0.;
    let mut lake = Lake::default();
    for _ in 0..240 {
        boat.meet(&mut lake, Location::ZERO, DT);
    }
    assert!(boat.is_distant() && boat.rests());
    boat.vessel.body.mass += 60.;
    boat.meet(&mut lake, Location::ZERO, DT);
    assert!(!boat.is_distant() && !boat.rests());
}
