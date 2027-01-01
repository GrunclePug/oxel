//! Proofs that rivers and ground are the same whoever asks first, the cost of
//! each step, and the comparison with `data/expected.json`.
use crate::terrain::fine::{LAST, Patch, Spot};
use crate::terrain::globe::*;
use crate::terrain::noise::{hash, unit};
use crate::terrain::sphere::*;
use crate::terrain::store::Globe;
use crate::terrain::tile::{Key, SIDE, Tile, World};
use rayon::prelude::*;
use std::sync::Arc;
use std::time::Instant;

/// The tile of a level that holds a place.
pub fn tile_at(g: &Globe, p: V3, level: u8) -> Key {
    let c = g.sphere.cell(p, level);
    (level, c.face, c.i / SIDE as i32, c.j / SIDE as i32)
}

fn same(a: &Tile, b: &Tile) -> usize {
    let bits = |f: &Flow| {
        (
            f.z.to_bits(),
            f.area.to_bits(),
            f.water.to_bits(),
            f.load.to_bits(),
            f.pool.to_bits(),
            f.brim.to_bits(),
            f.to,
        )
    };
    a.flow
        .iter()
        .zip(&b.flow)
        .filter(|(a, b)| bits(a) != bits(b))
        .count()
        + a.mean
            .iter()
            .zip(&b.mean)
            .filter(|(a, b)| a.to_bits() != b.to_bits())
            .count()
}

fn spots(w: &World, (_, face, x, y): Key, cell: [usize; 2]) -> Vec<Spot> {
    let mut p = Patch::new(&w.globe, w.sheet(face, x, y).into(), cell[0], cell[1], 0.);
    (0..64)
        .map(|k| {
            p.spot(
                &w.globe,
                (k % 8) as f32 / 8. + 0.06,
                (k / 8) as f32 / 8. + 0.06,
            )
        })
        .collect()
}

/// Bits that differ when the tiles around some places are made in other
/// orders: from the west, from the east with an empty cache for each, at once
/// by many threads, and from the finest level down.
pub fn order(globe: &Arc<Globe>, places: &[V3]) -> usize {
    let keys: Vec<Key> = places
        .iter()
        .flat_map(|&p| {
            (globe.level + 1..=LAST).flat_map(move |l| {
                let (_, f, x, y) = tile_at(globe, p, l);
                let n = (1 << l) / SIDE as i32;
                [(0, 0), (1, 0), (0, 1)]
                    .into_iter()
                    .map(move |(a, b)| (l, f, (x + a).min(n - 1), (y + b).min(n - 1)))
            })
        })
        .collect();
    let get = |w: &World, k: &Key| w.tile(k.0, k.1, k.2, k.3);
    let first = World::new(globe.clone());
    let a: Vec<_> = keys.iter().map(|k| get(&first, k)).collect();
    let second = World::new(globe.clone());
    let b: Vec<_> = keys
        .par_iter()
        .rev()
        .map(|k| get(&second, k))
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let c: Vec<_> = keys
        .par_iter()
        .with_max_len(1)
        .map(|k| get(&World::new(globe.clone()), k))
        .collect();
    let mut wrong = (0..keys.len())
        .map(|i| same(&a[i], &b[i]) + same(&a[i], &c[i]))
        .sum();
    for (i, k) in keys.iter().enumerate().filter(|k| k.1.0 == LAST) {
        let cell = [
            hash(i as u64, 1) as usize % SIDE,
            hash(i as u64, 2) as usize % SIDE,
        ];
        let (p, q) = (spots(&first, *k, cell), spots(&second, *k, cell));
        wrong += p
            .iter()
            .zip(&q)
            .filter(|(a, b)| a.column != b.column)
            .count();
    }
    wrong
}

/// Cells that differ when a square is solved half a tile further on, and so
/// from other margins.
pub fn windows(w: &World, places: &[V3]) -> usize {
    let jobs: Vec<Key> = places
        .iter()
        .flat_map(|&p| (w.globe.level + 1..=LAST).map(move |l| tile_at(&w.globe, p, l)))
        .collect();
    jobs.into_par_iter()
        .map(|(l, f, x, y)| {
            let half = SIDE / 2;
            let a = w.tile(l, f, x, y);
            let b = w.solve(l, f, [x, y].map(|t| t * SIDE as i32 + half as i32));
            (0..half * half)
                .filter(|k| {
                    let (i, j) = (k % half, k / half);
                    let (p, q) = ((j + half) * SIDE + i + half, j * SIDE + i);
                    a.flow[p] != b.flow[q] || a.mean[p].to_bits() != b.mean[q].to_bits()
                })
                .count()
        })
        .sum()
}

/// Heights along the borders of a tile, seen from it and from its neighbour.
pub fn seams(w: &World, places: &[V3]) -> f64 {
    let s = &w.globe.sphere;
    places
        .par_iter()
        .map(|&p| {
            let (_, face, x, y) = tile_at(&w.globe, p, LAST);
            let side = SIDE as i32;
            let mut worst = 0f64;
            let here = Arc::new(w.sheet(face, x, y));
            for d in 0..4usize {
                let out = DIRS[2 * d];
                // The cells on both sides of the border, and the turn between.
                let cell = |k: i32| match d {
                    0 => [side - 1, k],
                    1 => [k, side - 1],
                    2 => [0, k],
                    _ => [k, 0],
                };
                let at = |k: i32| Id {
                    level: LAST,
                    face,
                    i: x * side + cell(k)[0] + out[0],
                    j: y * side + cell(k)[1] + out[1],
                };
                let (id, _) = s
                    .resolve(at(0))
                    .expect("only corners have nothing behind them");
                let there = Arc::new(w.sheet(id.face, id.i / side, id.j / side));
                for k in (0..side).step_by(3) {
                    let c = cell(k);
                    let mut mine =
                        Patch::new(&w.globe, here.clone(), c[0] as usize, c[1] as usize, 0.);
                    let (id, turn) = s
                        .resolve(at(k))
                        .expect("only corners have nothing behind them");
                    if (id.i / side, id.j / side)
                        != (
                            s.resolve(at(0))
                                .expect("only corners have nothing behind them")
                                .0
                                .i
                                / side,
                            s.resolve(at(0))
                                .expect("only corners have nothing behind them")
                                .0
                                .j
                                / side,
                        )
                    {
                        continue;
                    }
                    let mut next = Patch::new(
                        &w.globe,
                        there.clone(),
                        (id.i % side) as usize,
                        (id.j % side) as usize,
                        0.,
                    );
                    for t in 0..12 {
                        // A point on the border, from the middle of each cell.
                        let along = (t as f32 + 0.5) / 12. - 0.5;
                        let o = [out[0] as f32, out[1] as f32];
                        let a = [0.5 * o[0] - along * o[1], 0.5 * o[1] + along * o[0]];
                        let b = [a[0] - o[0], a[1] - o[1]];
                        let r = |v: [f32; 2]| match turn.0 & 3 {
                            0 => v,
                            1 => [-v[1], v[0]],
                            2 => [-v[0], -v[1]],
                            _ => [v[1], -v[0]],
                        };
                        let b = r(b);
                        let h = |p: &mut Patch, v: [f32; 2]| {
                            p.spot(&w.globe, v[0] + 0.5, v[1] + 0.5).column.height
                        };
                        worst = worst.max((h(&mut mine, a) - h(&mut next, b)).abs());
                    }
                }
            }
            worst
        })
        .reduce(|| 0., f64::max)
}

/// Links that rise, all links, and the highest rise in m, in the tiles around
/// some places.
pub fn uphill(w: &World, places: &[V3]) -> (usize, usize, f32) {
    let g = &w.globe;
    places
        .iter()
        .flat_map(|&p| (g.level + 1..=LAST).map(move |l| tile_at(g, p, l)))
        .collect::<Vec<_>>()
        .into_par_iter()
        .map(|(l, f, x, y)| {
            let t = w.tile(l, f, x, y);
            let side = SIDE as i32;
            let (mut bad, mut all, mut worst) = (0, 0, 0f32);
            for (k, a) in t.flow.iter().enumerate().filter(|(_, a)| a.to < 8) {
                let id = Id {
                    level: l,
                    face: f,
                    i: x * side + k as i32 % side,
                    j: y * side + k as i32 / side,
                };
                let m = g
                    .sphere
                    .neighbour(id, a.to as usize)
                    .expect("rivers do not end at corners");
                let b = w.tile(l, m.face, m.i / side, m.j / side).flow
                    [(m.j % side * side + m.i % side) as usize];
                all += 1;
                bad += (b.z > a.z) as usize;
                worst = worst.max(b.z - a.z);
            }
            (bad, all, worst)
        })
        .reduce(|| (0, 0, 0.), |a, b| (a.0 + b.0, a.1 + b.1, a.2.max(b.2)))
}

/// Rivers from random dry places that never reach a sea or a basin, and the
/// mean length of their ways in km.
pub fn ends(w: &World, level: u8, many: u64) -> (usize, f64) {
    let g = &w.globe;
    let starts: Vec<V3> = (0..many * 40)
        .map(|k| {
            let (z, a) = (
                2. * unit(hash(77, 2 * k)) - 1.,
                std::f64::consts::TAU * unit(hash(77, 2 * k + 1)),
            );
            let r = (1. - z * z).sqrt();
            [r * a.cos(), r * a.sin(), z]
        })
        .filter(|&p| g.flow(index(g.sphere.cell(p, g.level))).z > 5.)
        .take(many as usize)
        .collect();
    let side = SIDE as i32;
    let ways: Vec<(bool, f64)> = starts
        .into_par_iter()
        .map(|p| {
            let mut at = g.sphere.cell(p, level);
            for n in 0..40_000_000 / pitch(level) as usize {
                let f = w.tile(level, at.face, at.i / side, at.j / side).flow
                    [(at.j % side * side + at.i % side) as usize];
                match f.to {
                    SINK | DEEP => return (true, n as f64 * pitch(level) / 1e3),
                    d if d < 8 => {
                        at = g
                            .sphere
                            .neighbour(at, d as usize)
                            .expect("rivers do not end at corners")
                    }
                    _ => return (false, 0.),
                }
            }
            (false, 0.)
        })
        .collect();
    let good = ways.iter().filter(|w| w.0).count();
    (
        ways.len() - good,
        ways.iter().map(|w| w.1).sum::<f64>() / good.max(1) as f64,
    )
}

/// Change of a cell's mean height when its four children replace it, in parts
/// of its side: the median size, and the median with its sign.
pub fn zoom(w: &World, p: V3, level: u8) -> [f64; 2] {
    let (_, f, x, y) = tile_at(&w.globe, p, level);
    let up = w.tile(level, f, x, y);
    let side = SIDE;
    let mut v: Vec<f64> = (0..4)
        .flat_map(|q| {
            let (a, b) = (q & 1, q >> 1);
            let t = w.tile(level + 1, f, 2 * x + a as i32, 2 * y + b as i32);
            let up = &up;
            (0..side * side / 4)
                .map(move |k| {
                    let (i, j) = (k % (side / 2), k / (side / 2));
                    let sum: f32 = (0..4)
                        .map(|c| t.mean[(2 * j + c / 2) * side + 2 * i + c % 2])
                        .sum();
                    (sum / 4. - up.mean[(j + b * side / 2) * side + i + a * side / 2]) as f64
                        / pitch(level)
                })
                .collect::<Vec<_>>()
        })
        .collect();
    let bias = crate::terrain::measure::percentile(&mut v, 0.5);
    v.iter_mut().for_each(|x| *x = x.abs());
    [crate::terrain::measure::percentile(&mut v, 0.5), bias]
}

pub struct Cost {
    pub tile: f64,
    pub sheet: f64,
    pub patch: f64,
    pub column: f64,
    pub coarse: f64,
    pub cold: f64,
    pub cold_tiles: usize,
}
/// Seconds on one core.
pub fn cost(w: &World, p: V3) -> Cost {
    let (_, f, x, y) = tile_at(&w.globe, p, LAST);
    let one = rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .expect("the system refused a thread");
    one.install(|| {
        let fresh = World::new(w.globe.clone());
        let clock = Instant::now();
        std::hint::black_box(fresh.sheet(f, x, y));
        let (cold, cold_tiles) = (clock.elapsed().as_secs_f64(), fresh.held());
        let clock = Instant::now();
        for k in 0..8 {
            std::hint::black_box(fresh.make(LAST, f, x + k % 2, y));
        }
        let tile = clock.elapsed().as_secs_f64() / 8.;
        let clock = Instant::now();
        for _ in 0..8 {
            std::hint::black_box(fresh.sheet(f, x, y));
        }
        let sheet = clock.elapsed().as_secs_f64() / 8.;
        let s = Arc::new(fresh.sheet(f, x, y));
        let clock = Instant::now();
        let mut p = Patch::new(&w.globe, s.clone(), 1, 30, 0.);
        for k in 0..2000 {
            p.turn(k % 125 + 1, k / 125 + 30);
            std::hint::black_box(&p);
        }
        let patch = clock.elapsed().as_secs_f64() / 2000.;
        let mut ps: Vec<_> = (0..64)
            .map(|k| Patch::new(&w.globe, s.clone(), 2 * k + 1, (37 * k) % 128, 0.))
            .collect();
        let clock = Instant::now();
        let mut sum = 0.;
        for q in &mut ps {
            for k in 0..4096 {
                sum += q
                    .spot(&w.globe, (k % 64) as f32 / 64., (k / 64) as f32 / 64.)
                    .column
                    .height;
            }
        }
        std::hint::black_box(sum);
        let column = clock.elapsed().as_secs_f64() / (64. * 4096.);
        // Far ground: one column every 4.8 m, patches included.
        let clock = Instant::now();
        let mut sum = 0.;
        let mut p = Patch::new(&w.globe, s.clone(), 1, 30, 4.8);
        for k in 0..2000 {
            p.turn(k % 125 + 1, k / 125 + 60);
            sum += (0..16)
                .map(|c| {
                    p.spot(
                        &w.globe,
                        (c % 4) as f32 / 4. + 0.1,
                        (c / 4) as f32 / 4. + 0.1,
                    )
                    .column
                    .height
                })
                .sum::<f64>();
        }
        std::hint::black_box(sum);
        let coarse = clock.elapsed().as_secs_f64() / 32e3;
        Cost {
            tile,
            sheet,
            patch,
            column,
            coarse,
            cold,
            cold_tiles,
        }
    })
}
