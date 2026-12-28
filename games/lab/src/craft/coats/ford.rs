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
    let cuts = oxel_vehicle_render::coats::pickup();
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
        .insert(0, oxel_vehicle_render::coats::pickup());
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
