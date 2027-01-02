//! What a cell costs, and the water behind a propeller, for a quick look.
//!
//! `cargo run --release -p oxel-boat --example whitewater_water_bench -- speed`
use oxel_boat::whitewater::*;
use oxel_boat::{prop::*, race::settled};
use std::{f64::consts::TAU, time::Instant};

/// A propeller in steady water whose shaft lies along x.
fn screw(prop: &Propeller, rate: f64, along: f64) -> (Spinner, Load) {
    let (blades, load) = settled(
        prop,
        rate * TAU,
        &Inflow {
            along,
            depth: 50.,
            ..Default::default()
        },
    );
    (
        Spinner {
            axis: [1., 0., 0.],
            ..blades
        },
        load,
    )
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let num = |k: &str, d: f64| {
        args.iter()
            .find_map(|a| {
                a.strip_prefix(&format!("{k}="))
                    .map(|v| v.parse().expect("a number after the ="))
            })
            .unwrap_or(d)
    };
    let rounds = num("rounds", 2.) as usize;
    match args.first().map(String::as_str) {
        Some("speed") => {
            let mut b = Block::new(0.035, num("tall", 32.) as usize).rounds(rounds);
            let n = num("tiles", 10.) as i32;
            b.wake(0., 0., 0.28 * (f64::from(n) / 2. - 0.1));
            for q in &mut b.q[..3] {
                for (i, c) in q.iter_mut().enumerate().skip(2 * cells::ROOM) {
                    for (y, v) in c.iter_mut().enumerate() {
                        *v = ((i * 7 + y * 13) % 29) as f32 / 29. - 0.5;
                    }
                }
            }
            for _ in 0..5 {
                b.step(0.01, |_| ());
            }
            b.spent = Default::default();
            let t = Instant::now();
            let steps = num("steps", 40.);
            for _ in 0..steps as usize {
                b.step(0.01, |_| ());
            }
            let one = t.elapsed().as_secs_f64() / steps;
            let threads = rayon::current_num_threads();
            println!(
                "{} cells, {threads} threads: {:.2} ms a step, {:.1} ns of one thread per cell, leak {:.1e}/s, fastest {:.2}, {PARTS:?} {:.1?}",
                b.cells(),
                one * 1e3,
                one * threads as f64 / b.cells() as f64 * 1e9,
                b.leak(),
                b.fastest(),
                b.spent
                    .map(|s| s / steps * threads as f64 / b.cells() as f64 * 1e9)
            );
        }
        Some("open") => {
            let (j, d, rate) = (num("j", 0.71), 0.227, 25.);
            let still = j == 0.;
            let (mut s, load) = if still {
                screw(&wageningen(0.076, 3, 0.47, 1.), 1000. / 60., 0.)
            } else {
                screw(&wageningen(d, 4, 0.689, 1.1), rate, j * rate * d)
            };
            let (d, rate) = if still {
                (0.076, 1000. / 60.)
            } else {
                (d, rate)
            };
            let along = j * rate * d;
            let unit = if still {
                1.59 * rate * d * (load.thrust / (1000. * rate * rate * d.powi(4))).sqrt()
            } else {
                along
            };
            let cell = d / num("cells", 11.);
            let mut b = Block::new(cell, 32).rounds(rounds);
            s.hub = [0., -1.45 * d, 0.];
            s.velocity = [along, 0., 0.];
            let dt = num("dt", 1. / 120.) * if still { 1. } else { 0.5 };
            let end = num("turns", 14.) / rate;
            let mut t = 0.;
            let begin = Instant::now();
            // Tiles behind it wake as far as the race can have come.
            while t < end {
                for k in 0..=(t * unit * 1.3 / b.width()) as usize {
                    b.wake(s.hub[0] - k as f64 * b.width(), 0., 1.6 * d);
                }
                b.advance(dt, |b, from, to| s.lay(b, from * dt, to * dt));
                b.tend(dt, &|_, _| true);
                s.turn += s.spin * dt;
                s.hub[0] += along * dt;
                t += dt;
            }
            println!(
                "{} cells, {} steps, {:.1} s; leak {:.1e}/s",
                b.cells(),
                b.steps,
                begin.elapsed().as_secs_f64(),
                b.leak()
            );
            println!(
                "aft {:.5} m4/s of {:.5} pushed",
                b.impulse()[0],
                b.books.pushed[0]
            );
            for x in [0.25, 0.5, 1., 2., 3., 4., 6.] {
                print!("x/D {x:4.2}");
                for k in 0..14 {
                    let r = (k as f64 + 0.5) / 8. * 0.5 * d;
                    let mean: f64 = (0..48)
                        .map(|a| {
                            let (sin, cos) = (TAU * f64::from(a) / 48.).sin_cos();
                            -b.velocity([s.hub[0] - x * d, s.hub[1] + r * cos, r * sin])[0]
                        })
                        .sum::<f64>()
                        / 48.;
                    print!(" {:5.2}", mean / unit);
                }
                println!();
            }
        }
        // Water left alone: its energy may only fall.
        Some("calm") => {
            let mut b = Block::new(0.07, num("tall", 32.) as usize).rounds(rounds);
            let n = num("tiles", 4.) as i32;
            b.wake(0., 0., b.width() * (f64::from(n) / 2. - 0.1));
            let push = num("push", 3.);
            let air = num("air", 0.);
            let start = |b: &mut Block| {
                for i in 0..400 {
                    let a = f64::from(i);
                    b.push(&[(
                        [
                            (a * 0.37).sin() * 0.5,
                            -0.3 + 0.2 * (a * 0.73).sin(),
                            (a * 1.1).cos() * 0.5,
                        ],
                        [(a * 1.7).sin(), (a * 2.3).cos(), (a * 0.9).sin()]
                            .map(|v| 0.0025 * push * v),
                    )]);
                }
                if air > 0. {
                    for i in 0..50 {
                        b.blow(
                            [
                                (f64::from(i) * 0.3).sin() * 0.4,
                                -0.4,
                                (f64::from(i) * 0.7).sin() * 0.4,
                            ],
                            0,
                            0.002,
                        );
                    }
                }
            };
            let grow = num("grow", 1.) > 0.;
            for tick in 0..(num("time", 10.) * 60.) as usize {
                if tick % num("every", 30.) as usize == 0 {
                    let mut energy = 0.;
                    let mut most = (0f32, [0.; 3], 0, false);
                    for &p in &b.map.live {
                        for i in 0..cells::AREA {
                            for y in 0..cells::TALL {
                                for k in 0..3 {
                                    let v = b.q[k][cells::first(p) + i][y];
                                    energy += 0.5 * f64::from(v * v);
                                    if v.abs() > most.0 {
                                        let (x, z) = (i % 8, i / 8);
                                        let near = b.map.near[p as usize];
                                        let at = |n: usize| near[n] == cells::STILL;
                                        most = (
                                            v.abs(),
                                            [
                                                f64::from(b.map.at[p as usize][0]) * 8. + x as f64,
                                                y as f64,
                                                f64::from(b.map.at[p as usize][1]) * 8. + z as f64,
                                            ],
                                            k,
                                            x < 2 && at(3)
                                                || x > 5 && at(5)
                                                || z < 2 && at(1)
                                                || z > 5 && at(7),
                                        );
                                    }
                                }
                            }
                        }
                    }
                    println!(
                        "{:5.2} s {} tiles, {} steps, energy {:.4e}, fastest {:.2} along {} at {:?}{}, high {:.3}, air {:.3?}",
                        tick as f64 / 60.,
                        b.map.live.len(),
                        b.steps,
                        energy * b.cell.powi(3),
                        most.0,
                        most.2,
                        most.1,
                        if most.3 { " RIM" } else { "" },
                        b.height.iter().fold(0f32, |a, h| a.max(h.abs())),
                        b.air()
                    );
                    let ends = |c: usize| {
                        b.map
                            .live
                            .iter()
                            .flat_map(|&p| &b.q[c][cells::first(p)..][..64])
                            .flat_map(|c| c.0)
                            .fold([0f32; 2], |a, v| [a[0].min(v), a[1].max(v)])
                    };
                    println!(
                        "        shares {:?} {:?} leak {:.3}",
                        ends(3),
                        ends(4),
                        b.leak()
                    );
                }
                b.advance(1. / 60., |b, _, _| {
                    if tick == 0 {
                        start(b)
                    }
                });
                b.tend(1. / 60., &|_, _| grow);
            }
        }
        _ => eprintln!("speed, open or calm"),
    }
}
