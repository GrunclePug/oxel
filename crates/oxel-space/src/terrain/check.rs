//! Proofs that rivers and ground are the same whoever asks first, for the comparison with
//! `data/expected.json`.
use crate::terrain::fine::{LAST, Patch, Spot};
use crate::terrain::globe::*;
use crate::terrain::noise::{hash, unit};
use crate::terrain::sphere::*;
use crate::terrain::store::Globe;
use crate::terrain::tile::{Key, SIDE, Tile, World};
use rayon::prelude::*;
use std::sync::Arc;

fn same(a: &Tile, b: &Tile) -> usize {
    let bits = |f: &Flow| {
        let all = [f.z, f.area, f.water, f.load, f.pool, f.brim];
        (all.map(f32::to_bits), f.to)
    };
    let flows = a.flow.iter().zip(&b.flow);
    let means = a.mean.iter().zip(&b.mean);
    flows.filter(|(a, b)| bits(a) != bits(b)).count()
        + means.filter(|(a, b)| a.to_bits() != b.to_bits()).count()
}

fn spots(w: &World, (_, face, x, y): Key, cell: [usize; 2]) -> Vec<Spot> {
    let mut p = Patch::new(&w.globe, w.sheet(face, x, y).into(), cell[0], cell[1], 0.);
    let at = |k: u8| f32::from(k) / 8. + 0.06;
    (0..64)
        .map(|k| p.spot(&w.globe, at(k % 8), at(k / 8)))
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
                let (_, f, x, y) = globe.sphere.cell(p, l).tile();
                let n = (1 << l) / SIDE as i32;
                [(0, 0), (1, 0), (0, 1)]
                    .map(|(a, b)| (l, f, (x + a).min(n - 1), (y + b).min(n - 1)))
            })
        })
        .collect();
    let first = World::new(globe.clone());
    let a: Vec<_> = keys.iter().map(|&k| first.tile(k)).collect();
    let second = World::new(globe.clone());
    let mut b: Vec<_> = keys.par_iter().rev().map(|&k| second.tile(k)).collect();
    b.reverse();
    let c: Vec<_> = keys
        .par_iter()
        .with_max_len(1)
        .map(|&k| World::new(globe.clone()).tile(k))
        .collect();
    let mut wrong = (0..keys.len())
        .map(|i| same(&a[i], &b[i]) + same(&a[i], &c[i]))
        .sum();
    for (i, k) in keys.iter().enumerate().filter(|k| k.1.0 == LAST) {
        let cell = [1, 2].map(|c| hash(i as u64, c) as usize % SIDE);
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
        .flat_map(|&p| (w.globe.level + 1..=LAST).map(move |l| w.globe.sphere.cell(p, l).tile()))
        .collect();
    jobs.into_par_iter()
        .map(|key @ (l, f, x, y)| {
            let half = SIDE / 2;
            let a = w.tile(key);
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
    let side = SIDE as i32;
    let sheet = |id: Id| Arc::new(w.sheet(id.face, id.i / side, id.j / side));
    let patch = |sheet: &Arc<_>, id: Id| {
        let [i, j] = [id.i, id.j].map(|v| (v % side) as usize);
        Patch::new(&w.globe, Arc::clone(sheet), i, j, 0.)
    };
    places
        .par_iter()
        .map(|&p| {
            let (_, face, x, y) = s.cell(p, LAST).tile();
            let first = Id::new(LAST, face, x * side, y * side);
            let here = sheet(first);
            let mut worst = 0f64;
            for d in 0..4usize {
                let out = DIRS[2 * d];
                // The cells on both sides of the border, and the turn between.
                let cell = |k: i32| match d {
                    0 => first.off(side - 1, k),
                    1 => first.off(k, side - 1),
                    2 => first.off(0, k),
                    _ => first.off(k, 0),
                };
                let beyond = |k: i32| {
                    s.resolve(cell(k).off(out[0], out[1]))
                        .expect("only corners have nothing behind them")
                };
                let (start, _) = beyond(0);
                let there = sheet(start);
                for k in (0..side).step_by(3) {
                    let (id, turn) = beyond(k);
                    if id.tile() != start.tile() {
                        continue;
                    }
                    let (mut mine, mut next) = (patch(&here, cell(k)), patch(&there, id));
                    for t in 0..12 {
                        // A point on the border, from the middle of each cell.
                        let along = (t as f32 + 0.5) / 12. - 0.5;
                        let o = out.map(|v| v as f32);
                        let a = [0.5 * o[0] - along * o[1], 0.5 * o[1] + along * o[0]];
                        let b = turn.apply([a[0] - o[0], a[1] - o[1]]);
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
        .flat_map(|&p| (g.level + 1..=LAST).map(move |l| g.sphere.cell(p, l).tile()))
        .collect::<Vec<_>>()
        .into_par_iter()
        .map(|key @ (l, f, x, y)| {
            let t = w.tile(key);
            let side = SIDE as i32;
            let (mut bad, mut all, mut worst) = (0, 0, 0f32);
            for (k, a) in t.flow.iter().enumerate().filter(|(_, a)| a.to < 8) {
                let id = Id::new(l, f, x * side + k as i32 % side, y * side + k as i32 / side);
                let m = g
                    .sphere
                    .neighbour(id, a.to as usize)
                    .expect("rivers do not end at corners");
                let b = w.tile(m.tile()).flow[m.in_tile()];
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
    let ways: Vec<(bool, f64)> = starts
        .into_par_iter()
        .map(|p| {
            let mut at = g.sphere.cell(p, level);
            for n in 0..40_000_000 / pitch(level) as usize {
                match w.tile(at.tile()).flow[at.in_tile()].to {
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
    let (_, f, x, y) = w.globe.sphere.cell(p, level).tile();
    let up = w.tile((level, f, x, y));
    let half = SIDE / 2;
    let mut v = Vec::new();
    for q in 0..4 {
        let (a, b) = (q & 1, q >> 1);
        let t = w.tile((level + 1, f, 2 * x + a as i32, 2 * y + b as i32));
        v.extend((0..half * half).map(|k| {
            let (i, j) = (k % half, k / half);
            let sum: f32 = (0..4)
                .map(|c| t.mean[(2 * j + c / 2) * SIDE + 2 * i + c % 2])
                .sum();
            (sum / 4. - up.mean[(j + b * half) * SIDE + i + a * half]) as f64 / pitch(level)
        }));
    }
    let bias = crate::terrain::measure::percentile(&mut v, 0.5);
    v.iter_mut().for_each(|x| *x = x.abs());
    [crate::terrain::measure::percentile(&mut v, 0.5), bias]
}
