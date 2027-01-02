//! Pictures of a race from above and from the side, without a renderer.
//!
//! `cargo run --release -p oxel-boat --example whitewater_look -- speed=14 time=0.6 out=target/captures/race`
use oxel_boat::whitewater::{carry::AIR, *};
use oxel_boat::{prop::*, race::settled};
use std::{f64::consts::TAU, time::Instant};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let word = |k: &str| args.iter().find_map(|a| a.strip_prefix(&format!("{k}=")));
    let num = |k: &str, d: f64| word(k).map_or(d, |v| v.parse().expect("a number after the ="));
    let (speed, rate, time, gas) = (
        num("speed", 14.),
        num("rate", 44.),
        num("time", 0.6),
        num("gas", 0.12),
    );
    let folder = word("out").unwrap_or("target/captures/race").to_string();
    std::fs::create_dir_all(&folder).expect("make the folder");
    let cell = num("cell", 0.07);
    let depth = num("depth", 0.4);
    let mut b = Race::new(cell);
    let d = 0.387;
    let prop = wageningen(d, 3, 0.65, 0.432 / d);
    let (one, load) = settled(
        &prop,
        rate * TAU,
        &Inflow {
            along: speed,
            depth: 50.,
            ..Default::default()
        },
    );
    println!(
        "thrust {:.0} N, torque {:.0} N m each, {:.0} kW",
        load.thrust,
        load.torque,
        load.torque * rate * TAU / 1e3
    );
    let mut two: Vec<Spinner> = [1., -1.]
        .iter()
        .map(|side| {
            let mut s = one.clone();
            (s.hub, s.axis, s.velocity) =
                ([0.55 * side, -depth, 0.], [0., 0., 1.], [0., 0., speed]);
            s.spin *= -side;
            s
        })
        .collect();
    let dt = num("dt", 1. / 60.);
    let eddies = num("eddies", 1.);
    for s in two.iter_mut().flat_map(|s| &mut s.sections) {
        s.lost *= eddies;
    }
    let begin = Instant::now();
    let mut t = 0.;
    while t < time {
        let around: Vec<[f64; 2]> = two.iter().map(|s| [s.hub[0], s.hub[2] - 1.5]).collect();
        b.advance(dt, &around, |b, from, to| {
            for s in two.iter().filter(|_| t < num("stop", 1e9)) {
                s.lay(b, from * dt, to * dt);
                let at = |t: f64| [s.hub[0], s.hub[1], s.hub[2] + speed * dt * t - 0.1];
                b.vent(at(from), at(to), 0.05, 0, gas * (to - from) * dt);
            }
        });
        if t < num("stop", 1e9) {
            for s in &mut two {
                s.hub[2] += speed * dt;
                s.turn += s.spin * dt;
            }
        }
        t += dt;
        if num("log", 0.) > 0. {
            let b = &b.water;
            print!(
                "{t:.3} s: {} tiles, {} steps, fastest {:.1}, high {:.2}, leak {:.0}, air {:.3?}",
                b.map.live.len(),
                b.steps,
                b.fastest(),
                b.height.iter().fold(0f32, |a, h| a.max(h.abs())),
                b.leak(),
                b.air()
            );
            println!();
            if t > num("dig", 1e9) {
                let mut most = (0f32, 0, 0, 0, 0);
                for &p in &b.map.live {
                    for i in 0..64 {
                        for y in 0..32 {
                            for (k, q) in b.q.iter().enumerate().take(3) {
                                let v = q[cells::first(p) + i][y].abs();
                                if v > most.0 {
                                    most = (v, p, i, y, k);
                                }
                            }
                        }
                    }
                }
                let (v, p, i, y, k) = most;
                let own = cells::first(p) + i;
                let near = b.map.near[p as usize];
                let c = cells::beside(&near, p, i);
                println!(
                    "   {v:.2} along {k} in {:?} column {} {} y {y}, height {:.3} beside {:.3?}, near {:?}",
                    b.map.at[p as usize],
                    i % 8,
                    i / 8,
                    b.height[own],
                    c.map(|c| b.height[c]),
                    near.map(|n| u8::from(n != cells::STILL))
                );
                for (k, q) in b.q.iter().enumerate() {
                    println!(
                        "      q{k} {:6.2?} | w {:6.2?} e {:6.2?} n {:6.2?} s {:6.2?}",
                        &q[own][y.saturating_sub(3)..(y + 3).min(32)],
                        q[c[0]][y],
                        q[c[1]][y],
                        q[c[2]][y],
                        q[c[3]][y]
                    );
                }
            }
        }
    }
    let ticks = time / dt;
    let threads = rayon::current_num_threads() as f64;
    println!(
        "{:.1} ms of all threads a tick",
        begin.elapsed().as_secs_f64() * threads / ticks * 1e3
    );
    println!(
        "{} tiles, {:.1} steps a tick, {PARTS:?} {:.2?} ms, {:.3?}",
        b.water.map.live.len(),
        b.water.steps as f64 / ticks,
        b.water.spent.map(|s| s / ticks * 1e3),
        b.water.books
    );
    {
        let half = 0.125 * cell * 512.;
        let mut c = churn::Churn::default();
        b.draw([0.; 2], &mut c);
        let begin = Instant::now();
        b.draw([0., two[0].hub[2] + 0.8 - half], &mut c);
        println!("square in {:.2} ms", begin.elapsed().as_secs_f64() * 1e3);
        let mut out = image::RgbImage::new(512, 512);
        let at = |x: i64, z: i64| c.top[(z.clamp(0, 511) * 512 + x.clamp(0, 511)) as usize];
        for (px, py, out) in out.enumerate_pixels_mut() {
            // The boat runs to the right.
            let (x, z) = (511 - i64::from(py), i64::from(px));
            let t = at(x, z);
            let slope = [
                (at(x + 1, z)[0] - at(x - 1, z)[0]) / (2. * c.cell as f32),
                (at(x, z + 1)[0] - at(x, z - 1)[0]) / (2. * c.cell as f32),
            ];
            let milk = 1. - 1. / (1. + 0.3 * c.flow[(z * 512 + x) as usize][3]);
            let light = (1. + 1.5 * (slope[0] + slope[1])).clamp(0.3, 2.);
            let water = [0.03 + 0.35 * milk, 0.13 + 0.55 * milk, 0.17 + 0.55 * milk];
            *out = image::Rgb(water.map(|w| {
                (((w * light) * (1. - t[1]) + 0.95 * light.min(1.1) * t[1])
                    .clamp(0., 1.)
                    .powf(0.45)
                    * 255.) as u8
            }));
        }
        out.save(format!("{folder}/top.png"))
            .expect("write top.png");
    }
    // Cut through one shaft: air, and speed along the way.
    let b = &b.water;
    let (long, tall) = (512, 128);
    let mut side = image::RgbImage::new(long, 2 * tall);
    for (px, py, out) in side.enumerate_pixels_mut() {
        let z = two[0].hub[2] + 0.8 - f64::from(long - px) * b.cell / 2.;
        let (part, y) = (py / tall, 31 - (py % tall) / 4);
        let c = [0.55, z].map(|v: f64| (v / b.cell).floor() as i64);
        if let Some(p) = b.map.find(c.map(|v| v.div_euclid(8) as i32)) {
            let i = cells::first(p) + (c[1].rem_euclid(8) * 8 + c[0].rem_euclid(8)) as usize;
            let y = y as usize;
            let v = if part == 0 {
                [b.q[AIR][i][y] * 5., b.q[AIR + 1][i][y] * 5., 0.1]
            } else {
                let w = b.q[2][i][y] / 6.;
                [w.max(0.), 0.5 * w.abs(), (-w).max(0.)]
            };
            *out = image::Rgb(v.map(|v| (v.clamp(0., 1.).sqrt() * 255.) as u8));
        }
    }
    side.save(format!("{folder}/side.png"))
        .expect("write side.png");
}
