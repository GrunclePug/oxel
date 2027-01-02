//! Isolate the cost of dressing the actual pickup. Advance along the same
//! prescribed trajectory on every run so the tyres cannot change the course.
use super::*;
use oxel_coat::Stuff;
use oxel_ground::{Column, Controls};
use std::time::Instant;

#[test]
#[ignore = "run on an idle machine with the play profile"]
fn time_the_soaked_pickup() {
    let settings = Settings::default();
    let cuts = oxel_scene_render::vehicle::coats::pickup();
    for wet in [false, true] {
        let mut world = Domain::new_with_pickup(move |_: [f64; 2]| Column {
            water_level: wet.then_some(0.76),
            ..Column::default()
        });
        let mut wardrobe = Wardrobe::default();
        wardrobe.ready.insert(0, cuts.clone());
        let dt = 1. / 60.;
        world.step(dt, Controls::default());
        let mut pickup = crate::craft::pickup::show(&world.pose(), 0., true, 0);
        let update = |wardrobe: &mut Wardrobe, world: &mut Domain, craft: &mut Shown, dt| {
            wardrobe.dress(world, std::slice::from_mut(craft), &settings, dt, true);
        };
        update(&mut wardrobe, &mut world, &mut pickup, None);
        wardrobe.mark(&mut pickup, |parts| {
            for coat in parts.iter_mut().flatten() {
                coat.spread(Stuff::Dirt, 0.09, 0.5, |_| true);
                coat.spread(Stuff::Water, 0.16, 1., |_| true);
            }
        });
        let mut costs = Vec::new();
        let mut trades = Vec::new();
        let mut dipped = 0;
        let mut kg = 0.;
        let mut rounds = 0;
        let start = pickup.clone();
        for i in 0..210 {
            let t = i as f64 * dt;
            let shift = [0., 0.88 - start.at.local[1], 3. * t - 5.];
            pickup.at = start.at.translated(shift);
            pickup.turn = DQuat::from_rotation_x(0.03 * (3. * t).sin()).to_array();
            for (hub, &(at, turn)) in pickup.hubs.iter_mut().zip(&start.hubs) {
                hub.0 = at.translated(shift);
                hub.1 = (DQuat::from_rotation_x(7. * t) * DQuat::from_array(turn)).to_array();
            }
            let before = Instant::now();
            update(&mut wardrobe, &mut world, &mut pickup, Some(dt));
            let ms = before.elapsed().as_secs_f64() * 1e3;
            if i < 30 {
                continue;
            }
            costs.push(ms);
            let dress = &wardrobe.dresses[0];
            kg += pickup.runoff.map_or(0., |r| r.kg);
            if dress.waits == 0. {
                trades.push(ms);
                for part in dress.worn.iter().flatten() {
                    dipped += part.coat.stats().dipped_texels;
                    rounds += part.coat.stats().rounds;
                }
            }
        }
        let n = costs.len();
        let steps = trades.len();
        let mean = costs.iter().sum::<f64>() / n as f64;
        trades.sort_by(f64::total_cmp);
        let median = trades[steps / 2];
        let p95 = trades[steps * 95 / 100];
        let on: f64 = wardrobe.dresses[0]
            .worn
            .iter()
            .flatten()
            .map(|w| w.coat.kg())
            .sum();
        println!(
            "ford={wet} steps={n} trades={steps} average_ms={mean:.3} trade_median_ms={median:.3} trade_p95_ms={p95:.3} dipped={} rounds={} on_kg={on:.4} shed_kg={kg:.4}",
            dipped / steps,
            rounds / steps
        );
        assert!(on > 0.5);
        if wet {
            assert!(dipped > 0);
        }
    }
}

#[test]
fn the_wheel_arch_keeps_vertical_rain_off_the_tread() {
    let settings = Settings::default();
    let mut world = Domain::new_with_pickup(|_: [f64; 2]| Column::default());
    let mut wardrobe = Wardrobe::default();
    wardrobe
        .ready
        .insert(0, oxel_scene_render::vehicle::coats::pickup());
    world.step(1. / 60., Controls::default());
    world.set_weather(40. / 3_600_000., 20., false);
    let mut pickup = crate::craft::pickup::show(&world.pose(), 0., true, 0);
    // Lift the stationary pickup clear of any ground or splash.
    let lift = [0., 3., 0.];
    pickup.at = pickup.at.translated(lift);
    for hub in &mut pickup.hubs {
        hub.0 = hub.0.translated(lift);
    }
    for _ in 0..120 {
        wardrobe.dress(
            &mut world,
            std::slice::from_mut(&mut pickup),
            &settings,
            Some(1. / 60.),
            true,
        );
    }
    let parts = &wardrobe.dresses[0].worn;
    let rain = |part: &Option<Worn>| part.as_ref().unwrap().coat.by_stuff()[Stuff::Water as usize];
    let body = rain(&parts[0]);
    let tyres = parts[1..].iter().map(rain).sum::<f64>();
    println!("rain on body {body:.6} kg and on tyres {tyres:.6} kg");
    assert!(body > 0.05 && parts.len() == 5);
    // The outer shoulder can extend beyond the arch.
    assert!(tyres < 0.01 * body, "rain passed through the arches");
}

/// Soil in the tread and traces of dust too fine to see are both part of
/// the load. The stream should get both before the wheel goes quiet.
#[test]
fn the_stream_washes_the_pickup_tread_and_all_its_dust() {
    use oxel_coat::{Puff, STUFFS, settle};
    let cuts = oxel_scene_render::vehicle::coats::pickup();
    let wheel = cuts[1].as_ref().unwrap();
    let mut coat = Coat::new(wheel.surface.clone(), wheel.base);
    let mud = Stuff::Mud as usize;
    let dirt = Stuff::Dirt as usize;
    for (i, s) in wheel.surface.spots.iter().enumerate() {
        if wheel.surface.open[i] != 0 {
            let grains = f64::from(s.area) / wheel.surface.unit();
            coat.put(i as u32, Stuff::Mud, grains.round() as u32, 0.5);
        }
    }
    let mut kg = [0.; STUFFS];
    kg[dirt] = 1e-3;
    let dust = Puff {
        kg,
        sigma: 1.,
        ..Puff::default()
    };
    settle(&mut coat, &Motion::default(), &dust, [0.01, 0., 0.]);
    let start = coat.by_stuff();
    assert!(start[mud] > 0.5 && start[dirt] > 0.);
    let mut world = Domain::new_empty(|_: [f64; 2]| Column {
        water_level: Some(2.),
        ..Column::default()
    });
    let dt = 1. / 60.;
    world.step_empty(dt, Location::ZERO);
    let mut motion = Motion {
        at: [0., 1., -6.],
        velocity: [0., 0., 6.],
        spin: [2. * TAU, 0., 0.],
        ..Motion::default()
    };
    for _ in 0..120 {
        world.act_on(&mut coat, &motion, Location::ZERO, dt);
        motion = motion.after(dt);
    }
    let bed = world.inventory().minerals_m3;
    for (k, density) in [(dirt, 1410.), (mud, 1280.)] {
        let left = coat.by_stuff()[k];
        println!(
            "mineral {k}, {:.8} kg at the start, {left:.8} kg after four turns",
            start[k]
        );
        assert!((bed[k] * density + left - start[k]).abs() < 1e-6);
        assert_eq!(left, 0.);
    }
    assert_eq!(coat.stats().dipped_tiles, 0);
    assert_eq!(coat.stats().rounds, 0);
}

/// Dry minerals and the water held in their pores, excluding surface film.
/// The centre section underneath the chassis and the four wheel housings
/// are in pickup axes, as used by the collision hull.
fn carried(dress: &Dress, world: &Domain) -> [f64; 4] {
    let body = &dress.worn[0].as_ref().unwrap().coat;
    let (mut underside, mut wet, mut wheels) = (0., 0., 0.);
    let mut balance = world.inventory().minerals_m3;
    let pose = world.pose();
    let inverse = DQuat::from_array(pose.orientation).conjugate();
    let wells = pose.wheels.map(|hub| {
        let off = inverse * DVec3::from_array(hub.position.relative_to(pose.position));
        (
            off.as_vec3().to_array(),
            hub.radius as f32,
            hub.width as f32,
        )
    });
    let mut dry = 0.;
    for (part, worn) in dress.worn.iter().enumerate() {
        let coat = &worn.as_ref().unwrap().coat;
        let all = coat.by_stuff();
        let mineral: f64 = all[..4].iter().sum();
        dry += mineral;
        // The ground counts loose volumes.
        for (i, density) in [1680., 1590., 1410., 1280.].into_iter().enumerate() {
            balance[i] += all[i] / density;
        }
        if part > 0 {
            wheels += coat.kg();
            continue;
        }
        for (i, s) in body.surface().spots.iter().enumerate() {
            if s.area <= 0. {
                continue;
            }
            let stock = body.stock(i as u32);
            let soil: f32 = stock.kg[..4].iter().sum();
            if soil <= 0. {
                continue;
            }
            let free = body.state_surface(i as u32).map_or_else(
                || stock.state(body.base(), body.habits(), 15.).free,
                |(_, free)| free,
            );
            let mass =
                f64::from((soil + (stock.kg[Stuff::Water as usize] - free).max(0.)) * s.area);
            let [x, y, z] = s.at;
            let under = y < 0. && s.out[1] < -0.4;
            let arch = wells.iter().any(|&([a, b, c], r, w)| {
                (x - a).abs() < 0.5 * w + 0.15 && (y - b).hypot(z - c) < r + 0.20
            });
            wet += mass;
            if under || arch {
                underside += mass;
            }
        }
    }
    println!(
        "body wet {wet:.4} kg, below+arches {underside:.4}, wheels {wheels:.4}, all dry {dry:.4}, balance {balance:.8?}"
    );
    assert!(balance.iter().all(|v| v.abs() < 1e-6), "{balance:?}");
    [wet, underside, wheels, dry]
}

/// A hundred metres of the Grounds mud strip, then a sealed road.
/// Weigh the deposits on the actual pickup and feed each load back to
/// the suspension. Measure loss by distance and dry weight, so a truck
/// parked in the sun cannot pass by evaporation.
#[test]
fn the_pickup_sheds_its_load_on_firm_ground() {
    const END: f64 = 100.;
    let mud = oxel_server::grounds::column([-22.5, 20.]);
    let mut world = Domain::new_with_pickup(move |[_, z]: [f64; 2]| {
        if z < END {
            mud
        } else {
            Column {
                asphalt: 1.,
                ..Column::default()
            }
        }
    });
    let mut wardrobe = Wardrobe::default();
    wardrobe
        .ready
        .insert(0, oxel_scene_render::vehicle::coats::pickup());
    let settings = Settings::default();
    let hz = 60;
    let dt = 1. / f64::from(hz);
    let mut start = None;
    let mut at_150 = None;
    let mut marks = [-80., -40., 0., 10., 30., 75., 150., 200.]
        .into_iter()
        .peekable();
    for _ in 0..(hz * 55) {
        let speed = DVec3::from_array(world.pose().velocity).length();
        world.step(
            dt,
            Controls {
                throttle: ((12. - speed) * 0.5).clamp(0., 1.),
                ..Controls::default()
            },
        );
        let mut pickup = crate::craft::pickup::show(&world.pose(), 0., true, 0);
        wardrobe.dress(
            &mut world,
            std::slice::from_mut(&mut pickup),
            &settings,
            Some(dt),
            true,
        );
        let coats = pickup.coats.as_ref().unwrap();
        crate::truck::wears(&mut world, |i| coats[i].as_ref().map(|c| c.weigh()));
        let metres = pickup.at.relative_to(Location::ZERO)[2] - END;
        if metres < *marks.peek().unwrap() {
            continue;
        }
        let mark = marks.next().unwrap();
        print!("{metres:.1} m at {speed:.2} m/s ");
        let now = carried(&wardrobe.dresses[0], &world);
        if mark == 0. {
            start = Some(now);
        }
        if mark == 150. {
            at_150 = Some(now);
        }
        if marks.peek().is_none() {
            let [body, below, wheels, dry] = start.unwrap();
            assert!((15.0..=50.).contains(&body), "{body} kg on the body");
            assert!(below > 0.5 * body, "{below} kg below of {body}");
            assert!(body + wheels <= 50., "whole pickup {} kg", body + wheels);
            for after in [at_150.unwrap(), now] {
                assert!(after[0] < 0.5 * body && after[3] < 0.5 * dry, "{after:?}");
            }
            return;
        }
    }
    panic!(
        "the pickup did not finish the road at {:?}",
        world.pose().position
    );
}
