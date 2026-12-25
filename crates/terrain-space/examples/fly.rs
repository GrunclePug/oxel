//! Flies the ship with the controls and the instruments that a player has, and
//! prints what these say. `launch` climbs from the Earth into an orbit. `land`
//! comes down from an orbit around the Moon, or around another planet.
//!
//! `cargo run --release -p terrain-space --example fly -- land Moon 60`
//!
//! The last number is how many steps a second it runs at.
use glam::DVec3;
use std::{sync::Arc, time::Instant};
use terrain_space::*;
use terrain_systems::Time;

fn show(f: &Flight, news: &[News]) {
    let i = f.instruments();
    let sea = f.sky.planet(i.about).shape().radius;
    println!(
        "{:7.1} s {:9.1} m up, climbs {:7.1}, over the ground {:6.1} m/s, {:5.1} t, {:4.2} g, air {:5.1} kPa, skin at {:3.0} %, orbit {:.0} to {:.0} km, time x{:.0} {:?} {}",
        f.time.seconds(),
        i.height,
        i.climb,
        i.over[0].hypot(i.over[1]),
        f.ship.weighed.mass / 1e3,
        i.load,
        i.press / 1e3,
        i.heat * 100.,
        (i.orbit.low - sea) / 1e3,
        (i.orbit.high - sea) / 1e3,
        i.warp,
        i.limit,
        news.iter()
            .map(|n| format!("{n:?}"))
            .collect::<Vec<_>>()
            .join(", ")
    );
}

fn main() {
    let mut words = std::env::args().skip(1);
    let what = words.next().unwrap_or("land".into());
    let name = words
        .next()
        .unwrap_or(if what == "launch" { "Earth" } else { "Moon" }.into());
    let span = 1.
        / words
            .next()
            .map_or(60., |w| w.parse::<f64>().expect("steps a second"));
    let sky = Sky::solar()
        .with_relief("Moon", Rough::moon())
        .with_relief("Earth", Rough::earth())
        .with_relief("Mars", Rough::mars());
    let sky = Arc::new(sky);
    let planet = sky.find(&name).expect("no such planet");
    let shape = sky.planet(planet).shape();
    let (mut flight, mut auto) = if what == "launch" {
        // As far north as the pads in Florida.
        let up = terrain_space::direction(28.5, -80.6);
        let place = sky
            .planet(planet)
            .globe
            .owner_at(up)
            .place(shape.point(up, 0.));
        let f = Flight::standing(
            sky.clone(),
            Arc::new(Design::on_booster()),
            Time(0),
            place,
            0.,
        );
        (f, Auto::launch(90_f64.to_radians(), 180e3))
    } else {
        let r = shape.radius
            + sky
                .planet(planet)
                .air
                .as_ref()
                .map_or(60e3, |a| a.top + 20e3);
        let v = (sky.planet(planet).gm / r).sqrt();
        let at = Free {
            about: planet,
            p: DVec3::X * r,
            v: DVec3::new(0., 0.3, -0.954).normalize() * v,
        };
        let mut f = Flight::flying(sky.clone(), Arc::new(Design::lander()), Time(0), at);
        // What is left after the way to the Moon, or as filled up in an orbit.
        for k in &mut f.ship.stores[..2] {
            k.liquid *= if name == "Earth" { 1. } else { 0.32 };
        }
        (f, Auto::land())
    };
    let mut worlds = Worlds::new(sky);
    let (begin, mut said, mut slow, mut calm) = (Instant::now(), f64::NEG_INFINITY, 0_f64, 0.);
    for frame in 0.. {
        let hands = auto.fly(&mut flight);
        let frame_began = Instant::now();
        let news = flight.advance(&mut worlds, &hands, span);
        slow = slow.max(frame_began.elapsed().as_secs_f64() * 1e3);
        let now = flight.time.seconds();
        if flight.instruments().height > 0.1 {
            calm = now;
        }
        if !news.is_empty() || now - said > 15. * flight.instruments().warp.max(1.) {
            said = now;
            show(&flight, &news);
        }
        if auto.done() && (what == "launch" || flight.ship.asleep)
            || (flight.instruments().height < 0.1 && now - calm > 30.)
            || frame > 200_000
        {
            println!(
                "{frame} frames in {:.1} s, the slowest in {slow:.1} ms",
                begin.elapsed().as_secs_f64()
            );
            break;
        }
    }
    show(&flight, &[]);
    println!("{:?}", flight.mark());
}
