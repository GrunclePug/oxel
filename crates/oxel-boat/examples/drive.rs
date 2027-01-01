//! The boat drives over a lake and stirs it, without a picture of the world.
//!
//! `cargo run --release -p oxel-boat --example drive -- depth=2 time=6 log=0.25 out=target/captures/race`
//!
//! `heading=1.5708 slope=0.1 way=7 stop=6 astern=12 back=1` runs it ashore at 7 m/s, lets go
//! of the lever after 6 s and backs off after 12.
//!
//! Anything that can be tuned goes by its path, in SI: `"engine/total power=1e6" engine/number=4`.
//! `wet=1` tells how deep the hull is, what the water bears of it and what it throws aside.
use oxel_boat::{Boat, Controls, race::Racing};
use oxel_ground::{
    Column, Controls as Pedals, Domain, Location,
    systems::params::{Order, Value},
};
use oxel_boat::whitewater::{AROUND, PARTS, churn::ACROSS};
use std::time::Instant;

const TICK: f64 = 1. / 60.;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let word = |k: &str| args.iter().find_map(|a| a.strip_prefix(&format!("{k}=")));
    let num = |k: &str, d: f64| word(k).map_or(d, |v| v.parse().expect("a number"));
    let (depth, slope) = (num("depth", 4.), num("slope", 0.));
    let mut world = Domain::new_empty(move |[x, _]: [f64; 2]| Column {
        height: slope * x - depth,
        soil: [0., 0.6, 0., 0.],
        moisture: 0.3,
        water_level: Some(0.),
        ..Column::default()
    });
    // The land rises along X, so `heading=1.57 slope=0.05` runs it ashore.
    let mut boat = Racing::new(Boat::landing_craft(Location::ZERO, num("heading", 0.)));
    for (path, value) in args.iter().filter_map(|a| a.split_once('=')) {
        if path.contains('/') {
            let order = Order::Set(path.into(), Value::Number(value.parse().expect("a number")));
            let faults = order.obey(&mut boat.boat);
            assert!(faults.is_empty(), "{faults:?}");
        }
    }
    let (mut spent, mut logged) = (0., 0.);
    let mut next = 0.;
    for tick in 0..(num("time", 6.) / TICK) as usize {
        let t = tick as f64 * TICK;
        let on = t > 0.5 && t < num("stop", 1e9);
        boat.boat.controls = Controls {
            off: false,
            throttle: if t > num("astern", 1e9) {
                -num("back", 0.7)
            } else if let (true, Some(_)) = (on, word("way")) {
                (num("way", 0.) - boat.boat.gauges().speed).clamp(0., 1.)
            } else if on {
                num("throttle", 1.)
            } else {
                0.
            },
            wheel: if t > num("turn", 1e9) {
                num("wheel", 1.)
            } else {
                0.
            },
            tilt: num("tilt", 0.),
        };
        let at = boat.boat.pose().at;
        let begin = Instant::now();
        world.step_among(TICK, Pedals::default(), Some(at), &mut [&mut boat]);
        spent += begin.elapsed().as_secs_f64();
        if t >= next {
            next += num("log", 1.);
            let g = boat.boat.gauges();
            let b = &boat.boat.blades()[0];
            let sample = world.sample(b.hub);
            let deep = sample.height + sample.water + boat.boat.wave(b.hub) - b.hub.local[1];
            print!(
                "{t:5.2} s {:5.2} m/s trim {:4.1} heel {:5.1} up {:5.2} {:4.0} rpm, hub {deep:.2} m down, air {:.2}, {:.0} N",
                g.speed,
                g.trim,
                g.heel,
                at.local[1],
                g.rpm,
                b.air,
                boat.boat
                    .vessel
                    .drives
                    .iter()
                    .map(|d| d.thrust)
                    .sum::<f64>()
            );
            if slope != 0. {
                let v = &boat.boat.vessel;
                let d = &v.drives[0];
                print!(
                    " | {:6.2} m along, ground bears {:.2}, gear {}, leg {:4.1} up, holds it {:5.0} {:5.0} N, brakes {:4.0} N m",
                    at.relative_to(Location::ZERO)[0],
                    v.aground,
                    d.gear,
                    d.kick[0].to_degrees(),
                    d.struck[0].x,
                    d.struck[0].y,
                    d.ploughs
                );
            }
            if word("wet").is_some() {
                let v = &boat.boat.vessel;
                let sum = |k: usize| v.wet.loads.iter().map(|(_, _, n)| n[k]).sum::<f64>();
                let [all, floats] = [0, 1].map(|k| sum(k) / (v.mass() * 9.81));
                let of = |side: f64| {
                    let jets = || v.wet.spray.iter().filter(move |s| s.side == side);
                    let flow = jets().map(|s| s.flow).sum::<f64>();
                    let thick = jets().map(|s| s.thick).fold(0., f64::max);
                    (jets().count(), flow, 1e3 * thick)
                };
                let (port, starboard) = (of(1.), of(-1.));
                print!(
                    " | {:.3} m deep over {:.1} m, water bears {all:.2} and {floats:.2} by floating, jets (number, m³/s, mm) {port:.3?} {starboard:.3?}",
                    v.wet.draught, v.wet.length
                );
            }
            let d = world.diagnostics();
            print!(
                " | {} of {} tiles move, {} cells, {} in the air, {:.1} ms",
                d.dynamic_tiles,
                d.active_tiles,
                d.water_cells,
                d.particles,
                (spent - logged) * 1e3 / num("log", 1.) * TICK
            );
            logged = spent;
            let hub = b.hub.relative_to(boat.water.origin());
            let b = &boat.water.race().water;
            let high = b
                .map
                .live
                .iter()
                .flat_map(|&p| &b.height[oxel_boat::whitewater::cells::first(p)..][..64])
                .fold(0f32, |a, h| a.max(h.abs()));
            let away = |t: [i32; 2]| {
                ((f64::from(t[0]) + 0.5) * b.width() - hub[0])
                    .hypot((f64::from(t[1]) + 0.5) * b.width() - hub[2])
            };
            let far = b
                .map
                .live
                .iter()
                .map(|&p| away(b.map.at[p as usize]))
                .fold(0., f64::max);
            println!(
                " | {:3} tiles to {far:.0} m {:4} steps {:5.2} m/s {high:5.2} m leak {:4.1}",
                b.map.live.len(),
                b.steps,
                b.fastest(),
                b.leak()
            );
            if t > num("dig", 1e9) {
                use oxel_boat::whitewater::cells::*;
                let by_speed = num("fast", 1.) > 0.;
                let of = |c: usize| {
                    if by_speed {
                        b.q[..3]
                            .iter()
                            .flat_map(|q| q[c].0)
                            .fold(0f32, |a, v| a.max(v.abs()))
                    } else {
                        b.height[c].abs()
                    }
                };
                let (h, p, i) = b
                    .map
                    .live
                    .iter()
                    .flat_map(|&p| (0..AREA).map(move |i| (p, i)))
                    .map(|(p, i)| (of(first(p) + i), p, i))
                    .fold((0., 0, 0), |a, h| if h.0 > a.0 { h } else { a });
                let near = b.map.near[p as usize];
                let own = first(p) + i;
                let c = beside(&near, p, i);
                println!(
                    "   first hub in column {:.1?}; {h:.3} m high {:.2} in {:?} column {} {}, floor {}, beside {:.2?} floors {:?}, near {:?}",
                    hub.map(|v| v / b.cell),
                    b.height[own],
                    b.map.at[p as usize],
                    i % 8,
                    i / 8,
                    b.floor(own),
                    c.map(|c| b.height[c]),
                    c.map(|c| b.floor(c)),
                    near.map(|n| u8::from(n != STILL))
                );
                for (k, q) in b.q.iter().enumerate() {
                    println!("      q{k} {:6.2?}", &q[own][20..]);
                }
                println!(
                    "      e  {:6.2?}\n      s  {:6.2?}",
                    &b.q[0][c[1]][20..],
                    &b.q[2][c[3]][20..]
                );
            }
        }
    }
    let ticks = num("time", 6.) / TICK;
    let race = boat.water.race();
    let each = |parts: &[&str], spent: &[f64]| {
        parts
            .iter()
            .zip(spent)
            .map(|(p, s)| format!("{p} {:.2}", s / ticks * 1e3))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let b = &race.water;
    println!(
        "{} faults, {:.2} ms a tick. Beside it {:.0} steps: {}, {}",
        b.books.faults,
        spent / ticks * 1e3,
        b.steps,
        each(&PARTS, &b.spent),
        each(&AROUND, &race.spent)
    );
    // Two builds that print the same have moved the same water.
    let mut mark = 0xcbf2_9ce4_8422_2325u64;
    for &p in &b.map.live {
        let own = oxel_boat::whitewater::cells::first(p)
            ..oxel_boat::whitewater::cells::first(p) + oxel_boat::whitewater::cells::AREA;
        let water =
            b.q.iter()
                .flat_map(|q| &q[own.clone()])
                .flat_map(|c| c.0)
                .chain(b.height[own.clone()].iter().copied());
        for v in water.chain(b.foam[p as usize].iter().flatten().copied()) {
            mark = (mark ^ u64::from((v + 0.).to_bits())).wrapping_mul(0x100_0000_01b3);
        }
    }
    println!("water {mark:016x}");
    if let Some(folder) = word("out") {
        std::fs::create_dir_all(folder).expect("a folder");
        if let Some(shown) = boat.water.shown() {
            let mut bytes = format!("P6 {ACROSS} {ACROSS} 255\n").into_bytes();
            for t in &shown.water.top {
                let [h, foam] = [(0.5 + t[0]).clamp(0., 1.), t[1]];
                bytes.extend([foam, h, h].map(|v| (v * 255.) as u8));
            }
            std::fs::write(format!("{folder}/top.ppm"), bytes).expect("written");
        }
    }
}
