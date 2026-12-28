//! Water on its own, against solutions on paper.
use oxel_hydro::flow::{Alone, CELLS, Cargo, Flow, Place, SIDE, Water};
use oxel_hydro::{Cell, Relief, bed_drag, mixing_flux};
use oxel_systems::{Ladder, Time};
use std::sync::Arc;

/// A basin of so many chunks, with bed and level at each place.
fn basin(cell: f64, size: [i128; 2], shape: impl Fn([f64; 2]) -> Water) -> Flow {
    let mut flow = Flow::new(cell, Time(0));
    for z in 0..size[1] {
        for x in 0..size[0] {
            let at = |i: usize| {
                [(i % SIDE, x), (i / SIDE, z)]
                    .map(|(i, k)| (k as f64 * 16. + i as f64 + 0.5) * cell)
            };
            flow.set(
                Place {
                    level: 0,
                    key: [x, z],
                },
                (0..SIDE * SIDE).map(|i| (i, Some(shape(at(i))))),
            );
        }
    }
    flow
}
fn at(flow: &Flow, cell: f64, p: [f64; 2]) -> Water {
    let [x, z] = p.map(|v| (v / cell).floor() as i128);
    flow.get(
        Place {
            level: 0,
            key: [x >> 4, z >> 4],
        },
        ((z & 15) * 16 + (x & 15)) as usize,
    )
    .expect("the flow covers this place")
}
fn run(flow: &mut Flow, seconds: f64) {
    flow.advance(flow.now().after(seconds), &Alone);
}

#[test]
fn opposing_currents_mix_momentum_even_without_sediment() {
    let cell = 0.14;
    let mut flow = basin(cell, [2, 2], |[x, _]| Water {
        depth: 0.2,
        rough: 0.0002,
        speed: [0., if x < SIDE as f64 * cell { 0.2 } else { -0.2 }],
        ..Water::default()
    });
    flow.endless(32);
    let volume = flow.volume();
    run(&mut flow, 0.1);
    let speed = |i: usize| at(&flow, cell, [(i as f64 + 0.5) * cell, cell]).speed[1];
    // Equal drag in the two streams. Additional loss at the shear layer
    // can only be due to momentum crossing the chunk boundary.
    assert!(speed(15) > 0. && speed(15) < speed(5) - 0.0001);
    assert!((speed(15) + speed(16)).abs() < 1e-12);
    assert_eq!(flow.volume(), volume);
}

#[test]
fn a_lake_around_islands_rests_to_the_bit() {
    let bump = |[x, z]: [f64; 2]| {
        0.4 * (2.1 * x).sin() * (1.7 * z).cos() + 0.05 * (13. * x + 7. * z).sin()
    };
    let mut lake = basin(0.14, [4, 4], |p| Water {
        bed: 100. + bump(p),
        depth: (0.1 - bump(p)).max(0.),
        ..Water::default()
    });
    let before = lake.volume();
    run(&mut lake, 1.);
    assert_eq!(lake.volume().to_bits(), before.to_bits());
    assert_eq!(lake.awake(), 0);
    let solved = lake.done.cells;
    run(&mut lake, 100.);
    assert_eq!(lake.done.cells, solved, "still water costs nothing");
}

/// Ritter 1892 and Stoker 1957: a wall of water let go over a dry and over a wet bed.
#[test]
fn a_dam_breaks_as_on_paper() {
    let (cell, deep, wall) = (0.02, 0.4, 1.6);
    let g = 9.81_f64;
    for below in [0., 0.04] {
        let mut flow = basin(cell, [10, 1], |[x, _]| Water {
            depth: if x < wall { deep } else { below },
            ..Water::default()
        });
        let time = 0.3;
        run(&mut flow, time);
        let c0 = (g * deep).sqrt();
        // Depth between the two waves.
        let (mut lo, mut hi) = (below, deep);
        for _ in 0..80 {
            let h: f64 = 0.5 * (lo + hi);
            let left = 2. * (c0 - (g * h).sqrt());
            let right = (h - below) * (0.5 * g * (h + below) / (h * below).max(1e-300)).sqrt();
            if left > right { lo = h } else { hi = h }
        }
        let (star, u) = (lo, 2. * (c0 - (g * lo).sqrt()));
        let shock = if below > 0. {
            star * u / (star - below)
        } else {
            2. * c0
        };
        let exact = |x: f64| {
            let s = (x - wall) / time;
            if s < -c0 {
                deep
            } else if below > 0. && s > u - (g * star).sqrt() {
                if s < shock { star } else { below }
            } else if s < 2. * c0 {
                (2. * c0 - s).powi(2) / (9. * g)
            } else {
                below
            }
        };
        let points = || (0..160).map(|i| (f64::from(i) + 0.5) * cell);
        let off = points()
            .map(|x| (at(&flow, cell, [x, 0.1]).depth - exact(x)).abs())
            .sum::<f64>()
            / 160.;
        eprintln!(
            "over {below} m: {:.2} mm off on average, middle {star:.4} m",
            1000. * off
        );
        assert!(off < 0.02 * deep, "{off} m");
    }
}

/// A round hump on deep water sends out a ring. On cells of 14 cm it is as high
/// as on cells half as wide, along the cells and across them.
#[test]
fn a_ring_keeps_its_height() {
    let deep = 3.;
    let hump = |r: f64| 0.05 * (-(r / 0.8).powi(2)).exp();
    let tops = [(0.14, 10), (0.07, 20)].map(|(cell, chunks)| {
        let middle = chunks as f64 * 8. * cell;
        let water = |[x, z]: [f64; 2]| Water {
            bed: -deep,
            depth: deep + hump((x - middle).hypot(z - middle)),
            ..Water::default()
        };
        let mut sea = basin(cell, [chunks; 2], water);
        let before = sea.volume();
        run(&mut sea, 8. / (9.81_f64 * deep).sqrt());
        assert!((sea.volume() / before - 1.).abs() < 1e-12);
        [[1., 0.], [0.5_f64.sqrt(); 2]].map(|way| {
            let level = |r: f64| at(&sea, cell, way.map(|w| middle + r * w + 1e-6)).depth - deep;
            (0..200)
                .map(|i| level(f64::from(i) * 0.05))
                .fold(0., f64::max)
        })
    });
    let [coarse, fine] = tops;
    eprintln!("{coarse:?} m on 14 cm, {fine:?} m on 7 cm");
    assert!(
        coarse
            .iter()
            .chain(&fine)
            .all(|h| (h / fine[0] - 1.).abs() < 0.08)
    );
}

/// A long wave rocks in a basin without a rough bed. Little of it may get lost.
#[test]
fn a_swing_goes_on() {
    let (cell, long, deep) = (0.05, 4., 0.2);
    let wave = |x: f64| 0.0002 * (std::f64::consts::PI * x / long).cos();
    let mut flow = basin(cell, [5, 1], |[x, _]| Water {
        depth: deep + wave(x),
        ..Water::default()
    });
    flow.brakes = false;
    let period = 2. * long / (9.81_f64 * deep).sqrt();
    let height =
        |f: &Flow| 0.5 * (at(f, cell, [0.01, 0.1]).depth - at(f, cell, [long - 0.01, 0.1]).depth);
    let start = height(&flow);
    run(&mut flow, 10. * period);
    let left = height(&flow) / start;
    eprintln!("{left:.4} of it after ten swings");
    assert!((0.97..1.01).contains(&left));
}

/// Fine cells in the middle, twice as wide ones around them, and wider still.
fn nested(cell: f64, water: impl Fn([f64; 2]) -> Water) -> Flow {
    let mut flow = Flow::new(cell, Time(0));
    let holds = |level: u8, [x, z]: [i128; 2]| {
        // Corners in finest cells, from the middle.
        let far = |v: i128| {
            ((v << level) - 128)
                .abs()
                .max((((v + 1) << level) - 128).abs())
        };
        let r = far(x).max(far(z));
        match level {
            0 => r <= 32,
            1 => r > 32 && r <= 64,
            _ => r > 64 && r <= 128,
        }
    };
    for level in 0..3_u8 {
        let width = cell * f64::from(1 << level);
        for key in (0..256)
            .map(|i| [i % 16, i / 16])
            .filter(|k| k.iter().all(|k| *k << level < 16))
        {
            let cells: Vec<_> = (0..256_usize)
                .map(|i| {
                    (
                        i,
                        [
                            key[0] * 16 + (i % 16) as i128,
                            key[1] * 16 + (i / 16) as i128,
                        ],
                    )
                })
                .filter(|(_, c)| holds(level, *c))
                .map(|(i, c)| (i, Some(water(c.map(|v| (v as f64 + 0.5) * width)))))
                .collect();
            if !cells.is_empty() {
                flow.set(Place { level, key }, cells);
            }
        }
    }
    flow
}

#[test]
fn cells_of_three_sizes_hold_one_lake() {
    let bump = |[x, z]: [f64; 2]| 0.3 * (0.7 * x).sin() * (0.5 * z).cos();
    let mut lake = nested(0.14, |p| Water {
        bed: 40. + bump(p),
        depth: (0.1 - bump(p)).max(0.),
        ..Water::default()
    });
    let before = lake.volume();
    for waves in [false, true] {
        lake.waves = waves;
        run(&mut lake, 1.);
        assert_eq!(
            (lake.volume().to_bits(), lake.awake()),
            (before.to_bits(), 0)
        );
    }
}

#[test]
fn a_ring_leaves_for_wider_cells() {
    let (cell, deep) = (0.14, 1.);
    let hump = |r: f64| 0.05 * (-(r / 1.2).powi(2)).exp();
    let middle = 128. * cell;
    let water = |[x, z]: [f64; 2]| Water {
        bed: -deep,
        depth: deep + hump((x - middle).hypot(z - middle)),
        ..Water::default()
    };
    let (mut mixed, mut fine) = (nested(cell, water), basin(cell, [16, 16], water));
    let before = mixed.volume();
    for _ in 0..4 {
        run(&mut mixed, 0.7);
        run(&mut fine, 0.7);
        assert!(
            (mixed.volume() / before - 1.).abs() < 1e-12,
            "{}",
            mixed.volume() - before
        );
        let level = |f: &Flow, r: f64| {
            let c = ((middle + r) / cell) as i128;
            (0..3_u8)
                .find_map(|l| {
                    f.get(
                        Place {
                            level: l,
                            key: [c >> l >> 4, 128 >> l >> 4],
                        },
                        (((128 >> l) & 15) * 16 + ((c >> l) & 15)) as usize,
                    )
                })
                .unwrap()
                .depth
                - deep
        };
        let top = |f: &Flow| {
            (0..120)
                .map(|i| f64::from(i) * 0.14)
                .map(|r| (level(f, r), r))
                .fold((0., 0.), |a: (f64, f64), b| if b.0 > a.0 { b } else { a })
        };
        eprintln!(
            "mixed {:.2?}, fine {:.2?}, {} and {} cells solved",
            top(&mixed),
            top(&fine),
            mixed.done.cells,
            fine.done.cells
        );
    }
}

/// Join the fine beds of a square to cells of a level, with the ground under them.
fn join(level: u8, fine: &[f64]) -> (Vec<f64>, Option<Arc<Relief>>) {
    let (mut beds, mut relief) = (fine.to_vec(), None);
    for l in 1..=level {
        let n = SIDE >> l;
        let child = |i: usize, k: usize| beds[(i / n * 2 + k / 2) * 2 * n + i % n * 2 + k % 2];
        let next: Vec<f64> = (0..n * n)
            .map(|i| (0..4).map(|k| child(i, k)).sum::<f64>() / 4.)
            .collect();
        relief = Some(Relief::reduce(n, |k| beds[k], |i| next[i], relief.as_ref()));
        beds = next;
    }
    (beds, relief.map(Arc::new))
}
/// Squares of 16 x 16 finest cells side by side, each with cells of its own level.
fn squares(
    cell: f64,
    size: [i128; 2],
    level: impl Fn([i128; 2]) -> u8,
    water: impl Fn([f64; 2]) -> Water,
) -> Flow {
    let mut flow = Flow::new(cell, Time(0));
    for key in (0..size[0] * size[1]).map(|k| [k % size[0], k / size[0]]) {
        let l = level(key);
        let fine: Vec<Water> = (0..256)
            .map(|i| {
                water([0, 1].map(|d| ((key[d] * 16 + [i % 16, i / 16][d]) as f64 + 0.5) * cell))
            })
            .collect();
        let (beds, relief) = join(l, &fine.iter().map(|w| w.bed).collect::<Vec<_>>());
        let (n, side) = (SIDE >> l, 1_usize << l);
        let place = Place {
            level: l,
            key: key.map(|k| k >> l),
        };
        let [x, z] = key.map(|k| (k & ((1 << l) - 1)) as usize);
        let cells = (0..n * n).map(|i| {
            let under = (0..side * side)
                .map(|k| &fine[(i / n * side + k / side) * 16 + i % n * side + k % side]);
            let depth = under.clone().map(|w| w.depth).sum::<f64>() / (side * side) as f64;
            let runs = |k: usize| under.clone().map(|w| w.depth * w.speed[k]).sum::<f64>();
            let speed = [0, 1].map(|k| runs(k) / (depth * (side * side) as f64).max(1e-300));
            (
                (z * n + i / n) * 16 + x * n + i % n,
                Some(Water {
                    bed: beds[i],
                    depth,
                    speed,
                    ..Water::default()
                }),
            )
        });
        flow.set(place, cells);
        flow.lay(place, z << l | x, relief);
    }
    flow
}

#[test]
fn a_rough_shore_holds_still_on_cells_of_any_width() {
    let bed = |[x, z]: [f64; 2]| {
        60. + 0.5 * (0.9 * x).sin() * (0.8 * z).cos() + 0.2 * (17. * x + 5. * z).sin()
    };
    for mixed in [false, true] {
        let level = |k: [i128; 2]| {
            if mixed {
                [0, 1, 2, 3, 3, 1, 0, 2][((k[0] >> 3) + (k[1] >> 3) * 3) as usize % 8]
            } else {
                3
            }
        };
        let mut lake = squares(0.14, [24, 16], level, |p| Water {
            bed: bed(p),
            depth: (60. - bed(p)).max(0.),
            ..Water::default()
        });
        let before = lake.volume();
        run(&mut lake, 1.);
        assert_eq!(
            (lake.volume().to_bits(), lake.awake()),
            (before.to_bits(), 0),
            "mixed: {mixed}"
        );
    }
}

/// Two pools with a wall between them that is narrower than a cell. Nothing gets
/// through until one fine cell of it is taken away.
#[test]
fn a_thin_wall_and_a_gap_in_it_count_on_wide_cells() {
    for (a, b) in [(0, 0), (0, 1), (1, 0), (2, 2), (1, 3), (3, 1), (3, 3)] {
        for gap in [false, true] {
            let mut pools = squares(
                0.14,
                [16, 8],
                |k| if k[0] < 8 { a } else { b },
                |[x, z]| {
                    let wall = (x / 0.14 - 128.).abs() < 1. && !(gap && (z / 0.14) as i64 == 40);
                    let (bed, stage) = (
                        if wall { 0.8 } else { 0. },
                        if x < 128. * 0.14 { 0.45 } else { 0.19 },
                    );
                    Water {
                        bed,
                        depth: f64::max(stage - bed, 0.),
                        ..Water::default()
                    }
                },
            );
            let before = pools.volume();
            run(&mut pools, 2.);
            assert!((pools.volume() / before - 1.).abs() < 1e-12);
            let crossed = pools.done.crossed;
            eprintln!("cells {a} and {b}, gap {gap}: {crossed:.4} m³ over all faces");
            if gap {
                assert!(crossed > 0.1);
            } else {
                assert_eq!(crossed, 0.);
            }
        }
    }
}

/// A river over a rough bed runs as fast on wide cells as on fine ones.
#[test]
fn a_rough_river_runs_alike_on_wide_cells() {
    let bed = |[x, z]: [f64; 2]| {
        -0.01 * x + 0.08 * (3.1 * x).sin() * (2.7 * z).cos() + 0.25 * (z - 4.5).abs().powi(2) / 4.
    };
    let left = [0, 1, 2, 3].map(|l| {
        let mut river = squares(
            0.14,
            [16, 4],
            |_| l,
            |p| {
                let bed = bed(p);
                Water {
                    bed,
                    depth: (0.3 - 0.01 * p[0] - bed).max(0.),
                    ..Water::default()
                }
            },
        );
        run(&mut river, 6.);
        // How far its water has come on average.
        let mut sum = [0.; 2];
        for c in river.chunks() {
            for i in (0..256).filter(|&i| c.holds(i)) {
                let width = 0.14 * f64::from(1 << l);
                let x = (c.place.key[0] as f64 * 16. + (i % 16) as f64 + 0.5) * width;
                let v = c.water(i).depth * width * width;
                sum = [sum[0] + v, sum[1] + v * x];
            }
        }
        sum[1] / sum[0]
    });
    let start = {
        let (mut v, mut m) = (0., 0.);
        for i in 0..256 * 64 {
            let p = [(i % 256) as f64 + 0.5, (i / 256) as f64 + 0.5].map(|c| c * 0.14);
            let h = (0.3 - 0.01 * p[0] - bed(p)).max(0.);
            (v, m) = (v + h, m + h * p[0]);
        }
        m / v
    };
    let ways = left.map(|x| x - start);
    eprintln!("{ways:.4?} m on cells of 14, 28, 56 and 112 cm");
    assert!(ways.iter().all(|w| (w / ways[0] - 1.).abs() < 0.1));
}

/// What drifts in the water goes where the water goes, and none of it is lost.
#[test]
fn a_load_goes_along() {
    let level = |k: [i128; 2]| [0, 1, 2, 1][(k[0] >> 2) as usize & 3];
    let wall = 32. * 0.14;
    let mut flow = squares(0.14, [16, 4], level, |[x, z]| {
        let bed = 0.1 * (0.8 * x + 0.3 * z).sin();
        Water {
            bed,
            depth: f64::max(if x < wall { 0.8 } else { 0.05 } - bed, 0.),
            ..Water::default()
        }
    });
    // The water of the left part carries 3 parts of 1000 of one kind, all of it 1
    // part of another.
    let places: Vec<_> = flow.chunks().map(|c| c.place).collect();
    for place in places {
        let width = 0.14 * f64::from(1 << place.level);
        let chunk = flow.chunk(place).unwrap();
        let loads: Vec<_> = (0..256)
            .filter(|&i| chunk.holds(i))
            .map(|i| {
                let x = (place.key[0] as f64 * 16. + (i % 16) as f64 + 0.5) * width;
                let mut load = Cargo::default();
                load[4] = if x < wall {
                    3e-3 * chunk.water(i).depth
                } else {
                    0.
                };
                load[7] = 1e-3 * chunk.water(i).depth;
                (i, load)
            })
            .collect();
        flow.load(place, loads);
    }
    let sums = |flow: &Flow| {
        let mut sum = [0.; 3];
        for c in flow.chunks() {
            let area = (0.14 * f64::from(1 << c.place.level)).powi(2);
            for i in (0..256).filter(|&i| c.holds(i)) {
                let (w, load) = (c.water(i), c.cargo(i).unwrap());
                for (s, v) in sum.iter_mut().zip([w.depth, load[4], load[7]]) {
                    *s += v * area;
                }
                if w.depth > 1e-9 {
                    let part = [load[4] / w.depth, load[7] / w.depth];
                    assert!((-1e-15..3.0001e-3).contains(&part[0]), "{part:?}");
                    assert!(
                        (part[1] - 1e-3).abs() < 1e-9,
                        "water and load part: {part:?}"
                    );
                }
            }
        }
        sum
    };
    let before = sums(&flow);
    for _ in 0..10 {
        run(&mut flow, 0.3);
        let now = sums(&flow);
        assert!(
            before
                .iter()
                .zip(now)
                .all(|(a, b)| (b / a - 1.).abs() < 1e-11),
            "{before:?} {now:?}"
        );
    }
}

/// Two currents side by side trade what drifts in them, and no water, over the
/// opening that they share. A dry ridge between them keeps them apart.
#[test]
fn two_currents_trade_their_loads() {
    for (left, right) in [(0, 0), (0, 1), (1, 0), (1, 2), (2, 3)] {
        for ridge in [false, true] {
            let mut flow = squares(
                0.14,
                [16, 24],
                |k| if k[0] < 8 { left } else { right },
                |[x, _]| {
                    let bed = if ridge && (x / 0.14) as i64 == 128 {
                        1.
                    } else if x < 128. * 0.14 {
                        0.125
                    } else {
                        0.
                    };
                    let speed = [0., if x < 128. * 0.14 { 1.25 } else { -0.75 }];
                    let depth = f64::max(0.5 - bed, 0.);
                    Water {
                        bed,
                        depth,
                        speed,
                        ..Water::default()
                    }
                },
            );
            flow.brakes = false;
            let places: Vec<_> = flow.chunks().map(|c| c.place).collect();
            let side = |p: Place| usize::from(p.key[0] << p.level >= 8);
            for &place in &places {
                let chunk = flow.chunk(place).unwrap();
                let loads: Vec<_> = (0..256)
                    .filter(|&i| chunk.holds(i))
                    .map(|i| {
                        let mut load = Cargo::default();
                        load[side(place)] = chunk.water(i).depth / 64.;
                        (i, load)
                    })
                    .collect();
                flow.load(place, loads);
            }
            // Between the walls at both ends that waves come from.
            let span = [10. * 2.24, 14. * 2.24];
            let sums = |flow: &Flow| {
                let mut sum = [[0.; 2]; 2];
                for c in flow.chunks() {
                    let width = 0.14 * f64::from(1 << c.place.level);
                    for i in (0..256).filter(|&i| c.holds(i)) {
                        let z = (c.place.key[1] as f64 * 16. + (i / 16) as f64 + 0.5) * width;
                        if (span[0]..span[1]).contains(&z) {
                            for (sum, v) in sum[side(c.place)].iter_mut().zip(c.cargo(i).unwrap()) {
                                *sum += v * width * width;
                            }
                        }
                    }
                }
                sum
            };
            let before = sums(&flow);
            // A whole number of steps, so that nobody still waits at the end.
            let time = 1. / 15.;
            run(&mut flow, time);
            let after = sums(&flow);
            let cell = |depth, vz| Cell::<16> {
                depth,
                vz,
                ..Cell::default()
            };
            let wide = |l: i32| 0.14 * f64::from(1 << l);
            let between = 0.5 * (wide(left.into()) + wide(right.into()));
            let law = mixing_flux(&cell(0.375, 1.25), &cell(0.5, -0.75), 0, 0.375, between, 0.);
            let trade = law * time * (span[1] - span[0]) / 64.;
            for k in 0..2 {
                let came = after[1 - k][k] - before[1 - k][k];
                let went = before[k][k] - after[k][k];
                if ridge {
                    assert_eq!((came, went), (0., 0.));
                } else {
                    // The rows next to the face have a little of both by then.
                    assert!(
                        (came / trade - 1.).abs() < 0.02,
                        "{left} and {right}: {came:e} of {trade:e} m³"
                    );
                    assert!((went / came - 1.).abs() < 1e-9);
                }
            }
        }
    }
}

/// A long swing between two walls, in which every other pair of chunks may wait no
/// longer than a quarter of the step of the rest. No border may feed it.
#[test]
fn a_long_swing_never_grows() {
    let (cell, chunks, deep, g) = (0.14, 10, 0.45, 9.81_f64);
    let long = chunks as f64 * 16. * cell;
    let period = 2. * long / (g * deep).sqrt();
    for high in [0.02, 0.001] {
        let run = |mixed: bool, together: bool| {
            let mut flow = basin(cell, [chunks, 1], |[x, _]| Water {
                depth: deep + high * (std::f64::consts::PI * x / long).cos(),
                ..Water::default()
            });
            (flow.brakes, flow.together) = (false, together);
            if mixed {
                for x in (0..chunks).filter(|x| x % 4 < 2) {
                    flow.hurry(
                        Place {
                            level: 0,
                            key: [x, 0],
                        },
                        4e-3,
                    );
                }
            }
            let energy = |f: &Flow| {
                let water = f.chunks().flat_map(|c| (0..256).map(|i| c.water(i)));
                water
                    .map(|w| {
                        0.5 * (w.depth * (w.speed[0].powi(2) + w.speed[1].powi(2))
                            + g * (w.depth - deep).powi(2))
                    })
                    .sum::<f64>()
            };
            let start = energy(&flow);
            let left: Vec<_> = (0..8)
                .map(|_| {
                    flow.advance(flow.now().after(period), &Alone);
                    energy(&flow) / start
                })
                .collect();
            eprintln!(
                "mixed {mixed}, together {together}: {left:.3?}, {} cells",
                flow.done.cells
            );
            left
        };
        let (alike, own, mixed) = (run(true, true), run(false, false), run(true, false));
        assert!(
            mixed.windows(2).all(|w| w[1] < 1.001 * w[0]) && mixed[0] < 1.001,
            "it grows"
        );
        for k in 0..8 {
            assert!((mixed[k] / alike[k] - 1.).abs() < 0.1 && (own[k] / alike[k] - 1.).abs() < 0.1);
        }
    }
}

const G: f64 = 9.81;
/// How much faster than on paper (Airy) a low wave swings in a tank with walls
/// that holds a whole number of half waves, and what ten periods leave of it.
/// `kh` is depth times wave number.
fn swing(kh: f64, per_wave: f64, tick: f64) -> [f64; 2] {
    let (cells, deep, high) = (64, 1., 0.002);
    let cell = std::f64::consts::TAU / kh / per_wave;
    let mut flow = basin(cell, [cells / 16, 1], |[x, _]| Water {
        bed: -deep,
        depth: deep + high * (kh * x).cos(),
        ..Water::default()
    });
    (flow.brakes, flow.waves) = (false, true);
    flow.follow(Ladder::new(tick, Time(0)));
    let period = std::f64::consts::TAU / (G * kh * kh.tanh()).sqrt();
    // Part of the level that has the shape of the wave.
    let part = |f: &Flow| {
        let x = |i: i128| (i as f64 + 0.5) * cell;
        let level = |i| at(f, cell, [x(i), 0.5 * cell]).depth - deep;
        (0..cells)
            .map(|i| level(i) * (kh * x(i)).cos())
            .sum::<f64>()
            * 2.
            / cells as f64
            / high
    };
    let step = 1. / 240.;
    let (mut last, mut time, mut zeros, mut top) = (part(&flow), 0., vec![], 0_f64);
    // The top is the one between the last two of them.
    while zeros.len() < 22 {
        run(&mut flow, step);
        let now = part(&flow);
        if last * now < 0. {
            zeros.push(time + step * last / (last - now));
        }
        if zeros.len() == 21 {
            top = top.max(now.abs());
        }
        (last, time) = (now, time + step);
    }
    [10. * period / (zeros[20] - zeros[0]), top]
}
#[test]
fn each_wave_has_its_own_speed() {
    for (kh, per_wave, off) in [
        (0.5, 32., 0.002),
        (1., 16., 0.005),
        (1., 32., 0.002),
        (2., 16., 0.01),
        (3., 16., 0.025),
    ] {
        let [speed, left] = swing(kh, per_wave, 1. / 60.);
        eprintln!(
            "kh {kh}, {per_wave} cells a wave: {speed:.4} of the speed, {left:.4} of the height"
        );
        assert!((speed - 1.).abs() < off && (0.95..1.005).contains(&left));
    }
}
#[test]
fn a_wave_is_the_same_in_every_tick() {
    // Cells of 39 cm in 1 m of water, which may take steps of 1/16 s.
    let [paper, _] = swing(1., 16., 1. / 960.);
    for tick in [1. / 24., 1. / 60., 1. / 144.] {
        let [speed, left] = swing(1., 16., tick);
        eprintln!("ticks of {tick:.4} s: {speed:.4} of the speed, {left:.4} of the height");
        assert!((speed - paper).abs() < 0.003 && left > 0.95);
    }
}

/// Steep waves over a flat bed break, and pass their push on to the water.
#[test]
fn breaking_waves_keep_their_push() {
    let (cell, cells, deep) = (0.14, 64, 0.5);
    let long = 32. * cell;
    let mut flow = basin(cell, [1, cells / 16], |[_, z]| {
        let high = 0.2 * (std::f64::consts::TAU * z / long).cos();
        Water {
            depth: deep + high,
            speed: [0., high * (G / deep).sqrt()],
            ..Water::default()
        }
    });
    flow.endless(cells);
    (flow.brakes, flow.waves) = (false, true);
    // One step for all of it. Where neighbours have different ones the push of
    // still water is not worked out at the same moments.
    flow.follow(Ladder::new(0.0083, Time(0)));
    let sum = |f: &Flow| {
        let mut sum = [0.; 3];
        for key in (0..cells / 16).map(|z| [0, z]) {
            for i in 0..SIDE * SIDE {
                let w = f.get(Place { level: 0, key }, i).unwrap();
                let energy = w.depth * (w.speed[1].powi(2) + G * w.depth);
                for (sum, v) in sum.iter_mut().zip([w.depth, w.depth * w.speed[1], energy]) {
                    *sum += v;
                }
            }
        }
        sum
    };
    let before = sum(&flow);
    let mut white = 0.;
    for _ in 0..40 {
        run(&mut flow, 0.1);
        white += (0..256)
            .map(|i| {
                flow.white(
                    Place {
                        level: 0,
                        key: [0, 1],
                    },
                    i,
                )
            })
            .sum::<f32>();
    }
    let after = sum(&flow);
    eprintln!("before {before:.4?}, after {after:.4?}, white {white:.0}");
    assert!((after[0] / before[0] - 1.).abs() < 1e-12);
    // What two chunks guess of each other's second cell differs a little.
    assert!((after[1] / before[1] - 1.).abs() < 3e-4);
    assert!(white > 0. && after[2] < before[2]);
}

/// Waves go from fine cells to wider ones as they would on fine ones.
#[test]
fn waves_leave_for_wider_cells() {
    let (cell, deep) = (0.14, 1.);
    let middle = 128. * cell;
    let shape = |[x, z]: [f64; 2]| {
        let r = (x - middle).hypot(z - middle);
        Water {
            bed: -deep,
            depth: deep + 0.03 * (-(r / 1.6).powi(2)).exp(),
            ..Water::default()
        }
    };
    let (mut mixed, mut fine) = (nested(cell, shape), basin(cell, [16, 16], shape));
    (mixed.waves, fine.waves) = (true, true);
    let before = mixed.volume();
    // The first crest is then 6 m from the middle, on cells of 28 cm.
    run(&mut mixed, 2.);
    run(&mut fine, 2.);
    assert!((mixed.volume() / before - 1.).abs() < 1e-12);
    let (mut off, mut all) = (0_f64, 0.);
    for z in (4..124).map(|z| 2 * z) {
        for x in (4..124).map(|x| 2 * x) {
            let r = (x as f64 * cell - middle)
                .abs()
                .max((z as f64 * cell - middle).abs());
            if !(33. * cell..62. * cell).contains(&r) {
                continue;
            }
            // A wide cell against the four that lie in it.
            let four = [[0, 0], [1, 0], [0, 1], [1, 1]].map(|[a, b]| {
                at(&fine, cell, [x + a, z + b].map(|v| (v as f64 + 0.5) * cell)).depth
            });
            let four = four.iter().sum::<f64>() / 4. - deep;
            let [cx, cz] = [x / 2, z / 2].map(i128::from);
            let place = Place {
                level: 1,
                key: [cx >> 4, cz >> 4],
            };
            let wide = mixed
                .get(place, ((cz & 15) * 16 + (cx & 15)) as usize)
                .unwrap()
                .depth
                - deep;
            off += (wide - four).powi(2);
            all += four.powi(2);
        }
    }
    let off = (off / all).sqrt();
    eprintln!("wider cells differ by {off:.3} of the waves");
    assert!(off < 0.1);
}

/// A steady current goes round and round in a tank without ends, whatever its
/// length is, and nothing in it changes.
#[test]
fn a_tank_without_ends_has_no_seam() {
    let (cell, cells) = (0.14, 41);
    let mut flow = Flow::new(cell, Time(0));
    let water = Water {
        depth: 0.5,
        speed: [0., 1.],
        ..Water::default()
    };
    for z in 0..3 {
        let own = (0..SIDE * SIDE).filter(|i| z * 16 + ((i / SIDE) as i128) < cells);
        flow.set(
            Place {
                level: 0,
                key: [0, z],
            },
            own.map(|i| (i, Some(water))),
        );
    }
    flow.endless(cells);
    flow.brakes = false;
    for waves in [false, true] {
        flow.waves = waves;
        run(&mut flow, 5.);
        for z in (0..cells).step_by(5) {
            let w = at(&flow, cell, [0.5, (z as f64 + 0.5) * cell]);
            assert!(
                (w.depth - 0.5).abs() < 1e-12 && (w.speed[1] - 1.).abs() < 1e-12,
                "{w:?} at {z}"
            );
        }
    }
}

/// A sheet that is thinner than the step from cell to cell gets faster down a slope like
/// anything that slides, and runs on as fast as the bed lets it.
#[test]
fn a_thin_sheet_runs_down_a_slope() {
    let (cell, thin, rough) = (0.14, 0.004, 2.3e-4);
    for axis in 0..2 {
        // Include a drop between half and all of the depth.
        for slope in [0.02, 0.05, 0.3] {
            let size = [[8, 1], [1, 8]][axis];
            let run_down = |brakes: bool, seconds: f64| {
                let mut flow = basin(cell, size, |p| Water {
                    bed: -slope * p[axis],
                    depth: if (1.4..16.).contains(&p[axis]) {
                        thin
                    } else {
                        0.
                    },
                    rough: if brakes { rough } else { 0. },
                    ..Water::default()
                });
                flow.brakes = brakes;
                run(&mut flow, seconds);
                // In the middle of the sheet, where its ends do not count yet.
                let mut p = [1.1; 2];
                p[axis] = 10.;
                at(&flow, cell, p)
            };
            let free = run_down(false, 0.4);
            let on_paper = G * slope * 0.4;
            let w = run_down(true, 2.);
            let speed = w.speed[axis];
            // Manning's n for this depth and roughness, plus viscous film stress.
            let n = (bed_drag(thin, rough) / G).sqrt() * thin.powf(1. / 6.);
            let holds = ((n * speed).powi(2) / thin.powf(4. / 3.)
                + 3. * oxel_hydro::VISCOSITY * speed / (G * thin * thin))
                / slope;
            eprintln!(
                "slope {slope}: {:.3} m/s, {on_paper:.3} on paper; steady {speed:.5} m/s, the bed holds {holds:.5} of it",
                free.speed[axis]
            );
            assert!((free.speed[axis] / on_paper - 1.).abs() < 1e-3);
            assert!((0.99..1.01).contains(&holds), "{w:?}");
        }
    }
}

/// A bed brakes an even current, and waves across it make that hardly stronger.
#[test]
fn a_current_goes_on_across_the_waves() {
    let (cell, deep) = (0.14, 0.2);
    let long = 32. * cell;
    let left = |high: f64| {
        let mut flow = basin(cell, [2, 1], |[x, _]| Water {
            depth: deep + high * (std::f64::consts::PI * x / long).cos(),
            speed: [0., 0.3],
            rough: 2.3e-4,
            ..Water::default()
        });
        flow.endless(16);
        run(&mut flow, 6.);
        let along = |i: usize| {
            let w = at(&flow, cell, [(i as f64 + 0.5) * cell, 0.1]);
            w.depth * w.speed[1]
        };
        (0..32).map(along).sum::<f64>() / (32. * deep * 0.3)
    };
    let (still, waves) = (left(0.), left(0.03));
    eprintln!("{still:.3} of a current is left in still water, {waves:.3} under waves");
    assert!(still < 0.97 && waves < still && waves > 0.97 * still);
}

/// A ground that hands its water over in every tick, with a little more or less in
/// it, does not take the waves out of it.
#[test]
fn whoever_touches_the_water_leaves_its_waves() {
    let (cell, cells) = (0.14, 64);
    let long = 32. * cell;
    let high = |touched: bool| {
        let mut flow = basin(cell, [1, cells / 16], |[_, z]| {
            let high = 0.2 * (std::f64::consts::TAU * z / long).cos();
            Water {
                depth: 0.5 + high,
                speed: [0., high * (G / 0.5).sqrt()],
                ..Water::default()
            }
        });
        flow.endless(cells);
        (flow.brakes, flow.waves) = (false, true);
        for tick in 0..120 {
            run(&mut flow, 1. / 60.);
            for place in (0..cells / 16).filter(|_| touched).map(|z| Place {
                level: 0,
                key: [0, z],
            }) {
                let more = if tick % 2 == 0 { 1e-9 } else { -1e-9 };
                let water: Vec<_> = (0..CELLS)
                    .filter_map(|i| Some((i, flow.get(place, i)?)))
                    .collect();
                flow.set(
                    place,
                    water.into_iter().map(|(i, w)| {
                        (
                            i,
                            Some(Water {
                                depth: w.depth + more,
                                ..w
                            }),
                        )
                    }),
                );
            }
        }
        let depths = (0..cells).map(|z| at(&flow, cell, [0.5, (z as f64 + 0.5) * cell]).depth);
        let [low, top] = depths.fold([f64::MAX, f64::MIN], |[low, top], h| {
            [low.min(h), top.max(h)]
        });
        top - low
    };
    let (alone, touched) = (high(false), high(true));
    eprintln!("a wave is {alone:.4} m high, and {touched:.4} m where somebody touches it");
    assert!((touched / alone - 1.).abs() < 1e-3);
}

/// A lake at rest runs into a ditch that somebody dug from its shore, as deep as the
/// lake and with steep walls. It may slosh, but never has more energy than before, and
/// stands nowhere higher than what runs there can climb.
#[test]
fn a_ditch_fills_from_a_lake_without_help() {
    let cell = 9. / 64.;
    let shape = |[x, z]: [f64; 2]| {
        // The shore lies at z = 10 m, the ditch along x = 4.5 m from there inland.
        let land = -0.085 * (z - 10.);
        let land = if z < 2.4 { 0.277 } else { land };
        let near = (x - 4.5).hypot((z - z.clamp(4.2, 10.5)).abs());
        let ditch = -0.83 + 1.2 * (near - 1.4).max(0.);
        land.min(if z < 2.4 { land } else { ditch })
    };
    let mut flow = basin(cell, [4, 14], |p| {
        let bed = shape(p);
        Water {
            bed,
            depth: if p[1] > 10.5 { (-bed).max(0.) } else { 0. },
            rough: 0.002,
            ..Water::default()
        }
    });
    let state = |f: &Flow| {
        let (mut energy, mut top, mut place) = (0., f64::NEG_INFINITY, [0; 2]);
        for c in f.chunks() {
            for i in 0..CELLS {
                let w = c.water(i);
                if w.depth <= 0. {
                    continue;
                }
                let run = w.speed[0].powi(2) + w.speed[1].powi(2);
                energy += w.depth * (0.5 * run + 9.81 * (w.bed + 0.5 * w.depth));
                if w.depth > 0.01 && w.bed + w.depth > top {
                    top = w.bed + w.depth;
                    place =
                        [0, 1].map(|k| c.place.key[k] as i32 * 16 + [i % SIDE, i / SIDE][k] as i32);
                }
            }
        }
        [energy * cell * cell, top, place[0].into(), place[1].into()]
    };
    let mut before = state(&flow)[0];
    let (start, mut highest) = (before, 0_f64);
    for tick in 0..600 {
        run(&mut flow, 1. / 60.);
        let [energy, top, x, z] = state(&flow);
        if tick % 30 == 29 {
            println!(
                "{:.1} s: {:.3} of the energy, {top:.3} m high at {:.2} {:.2}",
                f64::from(tick + 1) / 60.,
                energy - start,
                x * cell,
                z * cell
            );
        }
        assert!(
            energy <= before + 1e-6 * start.abs(),
            "tick {tick}: the water gained {} of energy",
            energy - before
        );
        (before, highest) = (energy, highest.max(top));
    }
    assert!(highest < 0.45, "it stands {highest} m over the lake");
}

#[test]
fn a_current_only_loads_chunks_the_sediment_reaches() {
    let mut flow = basin(0.14, [2, 1], |_| Water {
        depth: 1.,
        speed: [-0.3, 0.],
        ..Water::default()
    });
    let [left, right] = [0, 1].map(|x| Place {
        level: 0,
        key: [x, 0],
    });
    let mut load = Cargo::default();
    load[4] = 0.01;
    flow.load(right, [(CELLS - 1, load)]);
    let before = flow.volume();
    run(&mut flow, 0.025);
    assert!(flow.done.crossed > 0.);
    assert!(flow.chunk(left).unwrap().cargo(0).is_none());
    flow.load(right, [(0, load)]);
    run(&mut flow, 0.025);
    assert!(flow.chunk(left).unwrap().cargo(SIDE - 1).unwrap()[4] > 0.);
    let total = flow
        .chunks()
        .flat_map(|c| (0..CELLS).map(move |i| c.cargo(i).unwrap()[4]))
        .sum::<f64>();
    assert!((total - 0.02).abs() < 1e-12);
    assert!((flow.volume() - before).abs() < 1e-12);
}

#[test]
fn pressure_on_a_seam_is_integrated_once_per_face() {
    let impulse = |parts: i64, separate: bool| {
        let mut flow = basin(0.125, [2, 1], |_| Water {
            depth: 1.,
            ..Water::default()
        });
        let place = Place::default();
        let i = 2 * SIDE - 1;
        flow.set(
            place,
            [(
                i,
                Some(Water {
                    bed: 0.5,
                    depth: 0.5,
                    ..Water::default()
                }),
            )],
        );
        flow.stand(place, [(i, (0.5, Some(1.)))]);
        let start = flow.now();
        for k in 1..=parts {
            let end = start.after(0.125 * k as f64 / parts as f64);
            if separate {
                flow.advance_with_pressure(end, &Alone, |_| true);
            } else {
                flow.advance(end, &Alone);
            }
        }
        flow.presses().collect::<Vec<_>>()
    };
    let together = impulse(1, false);
    let apart = impulse(4, false);
    let steps = impulse(1, true);
    assert!(steps.len() > apart.len());
    assert_eq!(together.len(), 4);
    assert_eq!(apart.len(), 16);
    assert!(together.iter().any(|p| p.cell == [SIDE as i128, 1]));
    for p in together {
        assert_ne!(p.push[0], 0.);
        for k in 0..2 {
            for pieces in [&apart, &steps] {
                let sum: f64 = pieces
                    .iter()
                    .filter(|q| p.cell == q.cell && p.axis == q.axis)
                    .map(|q| q.push[k])
                    .sum();
                assert!((sum - p.push[k]).abs() < 1e-12, "{p:?} against {sum}");
            }
        }
    }
}
