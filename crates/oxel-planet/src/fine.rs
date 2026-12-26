//! From the last solved level, 19 m, to single cells: channels, gullies,
//! rock, dunes, beaches, soil and water. All of it is a function of the place
//! and of the nodes close to it, so there is nothing to store and no order.
use crate::globe::*;
use crate::law::{Ground, exp2, log2};
use crate::noise::{self, floor, floor32, hash, ramp, unit};
use crate::sphere::*;
use crate::store::Globe;
use crate::tile::{SIDE, World, step};
use oxel_ground::Column;
use std::sync::Arc;

/// Level of the nodes.
pub const LAST: u8 = 19;
const YEAR: f32 = 3.156e7;
/// Nodes over which the line of the widest river is smoothed, each way.
const BEND: usize = 18;
/// Nodes around a tile: the widest river with its banks, and its smoothing.
const EDGE: usize = BEND + 30;
const WIDE: usize = SIDE + 2 * EDGE;
/// Pieces of channels that can shape one node's cell.
const MOST: usize = 160;
/// Lengths of small relief, m.
const ROUGH: [f32; 6] = [9.5, 4.8, 2.4, 1.2, 0.6, 0.3];
const OCTAVES: usize = ROUGH.len();

/// A short piece of a channel, in nodes and metres.
#[derive(Clone, Copy)]
struct Reach {
    a: [f32; 2],
    b: [f32; 2],
    z: [f32; 2],
    half: [f32; 2],
    /// Depth of the bed, and of the water of a mean day, below the banks.
    deep: [f32; 2],
    low: [f32; 2],
    wet: bool,
    /// Share of gravel on the bed, else sand.
    gravel: f32,
}

/// All that the fine step needs around one tile of nodes.
pub struct Sheet {
    face: u8,
    from: [i32; 2],
    mean: Vec<f32>,
    pool: Vec<f32>,
    /// Of the tile alone.
    ground: Vec<Ground>,
    /// Open to the waves of the sea, 0 to 1.
    open: Vec<f32>,
    /// Share of blown sand, the phases of its large and small dunes, and the
    /// size of the small ones.
    sand: Vec<f32>,
    phase: Vec<[f64; 3]>,
    reaches: Vec<Reach>,
    /// Reaches close to each node of the tile.
    first: Vec<u32>,
    close: Vec<u32>,
}

/// Width and depth of a channel full to its banks, and the mean day's share.
fn channel(f: &Flow) -> (f32, f32, f32) {
    let mean = f.water / YEAR;
    let flood = 3. * mean
        + 0.7 * exp2(0.7 * log2(f.area * 1e-6 + 1e-9)) * (0.3 + (f.water / f.area).min(0.7));
    let q = flood.max(1e-3);
    let start = ramp(2e4, 1.5e5, f.area as f64) as f32;
    let wet = if mean > 0.01 {
        exp2(0.4 * log2(mean / q)).clamp(0.25, 0.7)
    } else {
        0.
    };
    (
        (7.2 * q.sqrt() * start).min(480.),
        0.27 * exp2(0.3 * log2(q)) * start,
        wet,
    )
}

/// Share of ground that blown sand would cover, were it flat.
pub fn blown(seed: u64, p: V3, rain: f32) -> f64 {
    let much =
        noise::fbm(hash(seed, 70), p, 9e4, 4, 0.55) + noise::at(hash(seed, 71), p, 1.4e3) * 0.25;
    ramp(0.05, 0.4, much) * ramp(0.21, 0.13, rain as f64)
}

/// Sum over four rows of four numbers, less `zero`, with weights along and
/// across, and its slopes from the slopes of the weights.
#[inline]
fn taps(
    of: &[f32],
    first: usize,
    row: usize,
    zero: f32,
    (a, da): ([f32; 4], [f32; 4]),
    (b, db): ([f32; 4], [f32; 4]),
) -> [f32; 3] {
    let (mut s, mut d) = ([0f32; 4], [0f32; 4]);
    for r in 0..4 {
        let z: &[f32; 4] = of[first + r * row..][..4]
            .try_into()
            .expect("a slice of four");
        for c in 0..4 {
            let v = z[c] - zero;
            s[c] += b[r] * v;
            d[c] += db[r] * v;
        }
    }
    let sum =
        |a: &[f32; 4], z: &[f32; 4]| (a[0] * z[0] + a[1] * z[1]) + (a[2] * z[2] + a[3] * z[3]);
    [sum(&a, &s), sum(&da, &s), sum(&a, &d)]
}
/// Weights of a cubic B-spline and of its slope.
fn spline(t: f32) -> ([f32; 4], [f32; 4]) {
    let (s, u) = (1. - t, t * t);
    let k = 1. / 6.;
    (
        [
            s * s * s * k,
            (3. * u * t - 6. * u + 4.) * k,
            (-3. * u * t + 3. * u + 3. * t + 1.) * k,
            u * t * k,
        ],
        [-0.5 * s * s, 1.5 * u - 2. * t, -1.5 * u + t + 0.5, 0.5 * u],
    )
}
fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// Levels of the tiles that a sheet reads: its nodes, and how open the sea is
/// around it.
pub const PARTS: [u8; 2] = [LAST - UP, LAST];
const UP: u8 = 5;

impl World {
    /// The tiles of one of `PARTS` that a sheet needs.
    pub fn parts(
        &self,
        level: u8,
        face: u8,
        x: i32,
        y: i32,
    ) -> impl Iterator<Item = crate::tile::Key> {
        let from = [x, y].map(|t| t * SIDE as i32 - EDGE as i32);
        let (from, side) = if level == LAST {
            (from, WIDE)
        } else {
            (
                from.map(|v| v.div_euclid(1 << UP) - 2),
                WIDE / (1 << UP) + 7,
            )
        };
        // A window wider than a tile in halves.
        let half = side.div_ceil(2);
        (0..4).flat_map(move |k| {
            self.under(
                level,
                face,
                [
                    from[0] + (k & 1) * (side - half) as i32,
                    from[1] + (k >> 1) * (side - half) as i32,
                ],
                half,
            )
        })
    }

    pub fn sheet(&self, face: u8, x: i32, y: i32) -> Sheet {
        let g = &self.globe;
        let s = &g.sphere;
        let from = [x, y].map(|t| t * SIDE as i32 - EDGE as i32);
        let n = WIDE * WIDE;
        let mut last: Option<((u8, i32, i32), Arc<crate::tile::Tile>)> = None;
        let mut flow = vec![
            Flow {
                to: DEEP,
                ..Flow::default()
            };
            n
        ];
        let mut mean = vec![0f32; n];
        let mut ground = vec![Ground::default(); n];
        let mut key = vec![None; n];
        let mut turns = vec![Turn(0); n];
        for k in 0..n {
            let id = Id {
                level: LAST,
                face,
                i: from[0] + (k % WIDE) as i32,
                j: from[1] + (k / WIDE) as i32,
            };
            let Some((id, turn)) = s.resolve(id) else {
                continue;
            };
            let side = SIDE as i32;
            let at = (id.face, id.i / side, id.j / side);
            if last.as_ref().is_none_or(|l| l.0 != at) {
                last = Some((at, self.tile(LAST, at.0, at.1, at.2)));
            }
            let t = &last.as_ref().expect("set just above").1;
            let m = (id.j % side * side + id.i % side) as usize;
            (flow[k], mean[k], ground[k]) = (t.flow[m], t.mean[m], t.ground[m]);
            flow[k].to = turn_dir(flow[k].to, turn.back());
            key[k] = Some(id);
            turns[k] = turn;
        }
        let near = step(WIDE);
        let h = pitch(LAST) as f32;
        let mid = |k: usize| key[k].map(|id| s.centre(id));

        // Waves reach a place with water some metres deep within a kilometre.
        let mut open = vec![0f32; n];
        if mean.iter().any(|&z| z.abs() < 60.) {
            let cells: Vec<f32> = self.wide(face, from);
            open.iter_mut().enumerate().for_each(|(k, o)| *o = cells[k]);
        }
        let (mut sand, mut phase) = (vec![0f32; n], vec![[0f64; 3]; n]);
        if ground.iter().any(|g| g.rain < 0.2 && g.rain > 0.) {
            for k in 0..n {
                let gr = &ground[k];
                let Some(p) = mid(k) else { continue };
                if gr.rain > 0.22 || mean[k] < 0. {
                    continue;
                }
                sand[k] = blown(g.seed, p, gr.rain) as f32;
                let bend = 1.1 * noise::at(hash(g.seed, 72), p, 700.)
                    + 0.35 * noise::at(hash(g.seed, 73), p, 260.);
                // Small dunes answer to the last wind, across the large ones.
                let small = 1.6 * noise::at(hash(g.seed, 74), p, 230.)
                    + 0.7 * noise::at(hash(g.seed, 75), p, 90.);
                phase[k] = [
                    dot(p, [0.28, 0.17, 0.94]) * RADIUS / 180. + bend,
                    dot(p, [0.62, -0.55, 0.56]) * RADIUS / 47. + small,
                    0.5 + 0.8 * noise::at(hash(g.seed, 76), p, 310.),
                ];
            }
        }

        if sand.iter().any(|&s| s > 0.) {
            // Sand lies on flat ground, away from beds that a flood sweeps,
            // and thins out towards both.
            for k in 0..n {
                let (x, y) = (k % WIDE, k / WIDE);
                let c = (x.clamp(1, WIDE - 2), y.clamp(1, WIDE - 2));
                let c = c.1 * WIDE + c.0;
                let slope = ((mean[c + 1] - mean[c - 1]).powi(2)
                    + (mean[c + WIDE] - mean[c - WIDE]).powi(2))
                .sqrt()
                    / (2. * h);
                sand[k] *= (1. - smooth(0.03, 0.09, slope)) * (1. - smooth(4e5, 3e6, flow[k].area));
            }
            for (by, _) in [(1, 0), (WIDE, 0), (1, 1), (WIDE, 1)] {
                let old = sand.clone();
                for k in 3 * by..n - 3 * by {
                    sand[k] = (0..7).map(|c| old[k + c * by - 3 * by]).sum::<f32>() / 7.;
                }
            }
        }

        // Rivers as smooth lines through the nodes. Small ones drown in sand.
        let size: Vec<(f32, f32, f32)> = (0..n)
            .map(|k| {
                let f = &flow[k];
                let (w, d, wet) = channel(f);
                let k = 1. - smooth(0.1, 0.4, sand[k]);
                if f.to == DEEP || f.area < 2e4 {
                    (0., 0., 0.)
                } else {
                    (w * k, d * k, wet)
                }
            })
            .collect();
        let inside =
            |k: usize| !k.is_multiple_of(WIDE) && k % WIDE < WIDE - 1 && k >= WIDE && k < n - WIDE;
        let down = |k: usize| {
            (flow[k].to < 8 && inside(k)).then(|| (k as isize + near[flow[k].to as usize]) as usize)
        };
        let mut stem = vec![usize::MAX; n];
        for k in 0..n {
            if size[k].0 > 0.
                && let Some(m) = down(k)
            {
                let old = stem[m];
                if old == usize::MAX || (flow[old].area, key[old]) < (flow[k].area, key[k]) {
                    stem[m] = k;
                }
            }
        }
        // Wide rivers do not follow each bend of the nodes.
        let place: Vec<[f32; 2]> = (0..n)
            .map(|k| {
                let own = [(k % WIDE) as f32, (k / WIDE) as f32];
                let fall = down(k).map_or(0., |m| (mean[k] - mean[m]).max(0.) / h);
                let reach = (1.3 * size[k].0 / h).max(2.2 + 2.5 * (1. - smooth(0.005, 0.03, fall)));
                let (mut sum, mut w) = (own, 1f32);
                for up in [false, true] {
                    let mut at = k;
                    for d in 1..=(reach.ceil() as usize).min(BEND) {
                        let next = if up {
                            Some(stem[at]).filter(|&m| m != usize::MAX)
                        } else {
                            down(at)
                        };
                        let Some(m) = next else { break };
                        at = m;
                        let e = (1. - d as f32 / (reach + 1.)).max(0.);
                        sum = [
                            sum[0] + e * (at % WIDE) as f32,
                            sum[1] + e * (at / WIDE) as f32,
                        ];
                        w += e;
                    }
                }
                sum.map(|v| v / w)
            })
            .collect();
        let sway = |at: [f32; 2], w: f32, flat: f32| -> [f32; 2] {
            if w > 30. || w * flat < 0.3 {
                return at;
            }
            // The place in its true face, so that both sides of an edge of
            // the cube see the same bends.
            let c = at.map(|v| v.round());
            let k = c[1] as usize * WIDE + c[0] as usize;
            let Some(id) = key[k] else { return at };
            let off = turns[k].spin([at[0] - c[0], at[1] - c[1]]);
            let (p, e) = s.frame(
                LAST,
                id.face,
                id.i as f64 + 0.5 + off[0] as f64,
                id.j as f64 + 0.5 + off[1] as f64,
            );
            // Bends eleven widths long, from the two octaves around that.
            let o = log2((11. * w / 38.).max(1.));
            let (lo, t) = (o.floor(), o - o.floor());
            let mut d = [0f64; 3];
            for (o, e) in [(lo, 1. - t), (lo + 1., t)] {
                for (a, d) in d.iter_mut().enumerate() {
                    *d += e as f64
                        * noise::at(hash(g.seed, 80 + a as u64), p, (38. * exp2(o)) as f64);
                }
            }
            let far = 3.2 * w * flat * (1. - smooth(20., 30., w));
            let (a, b, c) = (dot(e[0], e[0]), dot(e[0], e[1]), dot(e[1], e[1]));
            let (x, y) = (dot(d, e[0]), dot(d, e[1]));
            let det = a * c - b * b;
            let d = turns[k].back().spin([
                ((c * x - b * y) / det) as f32,
                ((a * y - b * x) / det) as f32,
            ]);
            [at[0] + far * d[0], at[1] + far * d[1]]
        };
        let mut reaches = Vec::new();
        for k in (0..n).filter(|&k| size[k].0 > 0. && inside(k)) {
            let Some(t) = down(k) else { continue };
            if !inside(t) || size[t].0 == 0. && flow[t].to != SINK {
                continue;
            }
            let on = down(t).unwrap_or(t);
            let main = stem[t] == k;
            let mid = |a: [f32; 2], b: [f32; 2]| [0.5 * (a[0] + b[0]), 0.5 * (a[1] + b[1])];
            let (p0, p1, p2) = (mid(place[k], place[t]), place[t], mid(place[t], place[on]));
            let (z0, z1, z2) = (
                0.5 * (mean[k] + mean[t]),
                mean[t],
                0.5 * (mean[t] + mean[on]),
            );
            // Pieces meet where one node's cell meets the next, and agree there
            // on width, depth and winding. Halves of a joint: half width, the
            // width that decides how the line winds, bed, water.
            let own = [
                0.5 * size[k].0,
                size[k].0,
                size[k].1,
                size[k].1 * (1. - size[k].2),
            ];
            let joint = |a: usize, b: usize| {
                if stem[b] != a {
                    return [
                        0.5 * size[a].0,
                        size[a].0,
                        size[a].1,
                        size[a].1 * (1. - size[a].2),
                    ];
                }
                let m = |f: &dyn Fn(usize) -> f32| 0.5 * (f(a) + f(b));
                [
                    m(&|k| 0.5 * size[k].0),
                    m(&|k| size[k].0),
                    m(&|k| size[k].1),
                    m(&|k| size[k].1 * (1. - size[k].2)),
                ]
            };
            let flat = |a: usize, b: usize| {
                1. - smooth(0.012, 0.06, ((mean[a] - mean[b]) / (1.2 * h)).max(0.))
            };
            let (start, river) = (joint(k, t), joint(t, on));
            let to = if main { river } else { own };
            let (f0, f2) = (flat(k, t), flat(t, on));
            let fall = ((mean[k] - mean[on]) / (2.4 * h)).max(0.);
            let q = (2. * start[0] / 7.2).powi(2);
            let gravel = smooth(3e-4, 2e-3, fall * size[k].1).max(1. - smooth(0.02, 0.1, q));
            let parts = if start[0] < 10. {
                6
            } else if start[0] < 40. {
                3
            } else {
                1
            };
            type End = ([f32; 2], f32, [f32; 4]);
            let at = |u: f32| -> End {
                let v = 1. - u;
                let b = [v * v, 2. * u * v, u * u];
                let p = [0, 1].map(|a| b[0] * p0[a] + b[1] * p1[a] + b[2] * p2[a]);
                let c = std::array::from_fn(|i| start[i] + u * (to[i] - start[i]));
                (
                    sway(p, start[1] + u * (river[1] - start[1]), f0 + u * (f2 - f0)),
                    b[0] * z0 + b[1] * z1 + b[2] * z2,
                    c,
                )
            };
            let mut push = |a: End, b: End| {
                let two = |i: usize| [a.2[i], b.2[i]];
                reaches.push(Reach {
                    a: a.0,
                    b: b.0,
                    z: [a.1, b.1],
                    half: two(0),
                    deep: two(2),
                    low: two(3),
                    wet: size[k].2 > 0.,
                    gravel,
                });
            };
            if stem[k] == usize::MAX {
                push((place[k], mean[k], [0.1 * start[0], 0., 0., 0.]), at(0.));
            }
            let mut last = at(0.);
            for i in 1..=parts {
                let next = at(i as f32 / parts as f32);
                push(last, next);
                last = next;
            }
        }

        // For each node of the tile, the reaches that can matter to its cell.
        let mut pairs: Vec<(u32, u32, f32)> = Vec::new();
        for (r, c) in reaches.iter().enumerate() {
            let far = (c.half[0].max(c.half[1]) + bank(c) + 0.75 * h) / h * 1.2 + 1.;
            let lo = [0, 1].map(|a| ((c.a[a].min(c.b[a]) - far).floor().max(EDGE as f32)) as usize);
            let hi = [0, 1].map(|a| {
                (c.a[a].max(c.b[a]) + far)
                    .ceil()
                    .min((EDGE + SIDE - 1) as f32)
                    .max(0.) as usize
            });
            for y in lo[1]..=hi[1] {
                for x in lo[0]..=hi[0] {
                    let (d, _, half) = c.from([x as f32, y as f32], [h * h, 0., h * h]);
                    if 0.8 * d - half < bank(c) + 0.95 * h {
                        pairs.push(((y * WIDE + x) as u32, r as u32, d - half - bank(c)));
                    }
                }
            }
        }
        // The closest come first, should there ever be more than a cell takes.
        pairs.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.2.total_cmp(&b.2)).then(a.1.cmp(&b.1)));
        let mut first = vec![0u32; n + 1];
        let mut close = Vec::new();
        let mut i = 0;
        for k in 0..n {
            first[k] = close.len() as u32;
            let start = i;
            while i < pairs.len() && pairs[i].0 as usize == k {
                i += 1;
            }
            close.extend(pairs[start..i].iter().take(MOST).map(|p| p.1));
        }
        first[n] = close.len() as u32;
        let pool = flow.iter().map(|f| f.pool).collect();
        let ground = (0..SIDE * SIDE)
            .map(|k| ground[(k / SIDE + EDGE) * WIDE + k % SIDE + EDGE])
            .collect();
        Sheet {
            face,
            from,
            mean,
            pool,
            ground,
            open,
            sand,
            phase,
            reaches,
            first,
            close,
        }
    }

    /// Share of deeper sea over some 2 km, turned into openness to waves.
    fn wide(&self, face: u8, from: [i32; 2]) -> Vec<f32> {
        let level = LAST - UP;
        let by = 1 << UP;
        let lo = from.map(|v| v.div_euclid(by) - 2);
        let side = WIDE / by as usize + 7;
        let data: Vec<f32> = (0..side * side)
            .map(|k| {
                let id = Id {
                    level,
                    face,
                    i: lo[0] + (k % side) as i32,
                    j: lo[1] + (k / side) as i32,
                };
                self.globe.sphere.resolve(id).map_or(0., |(id, _)| {
                    let s = SIDE as i32;
                    let z = self.tile(level, id.face, id.i / s, id.j / s).mean
                        [(id.j % s * s + id.i % s) as usize];
                    smooth(0., -4., z)
                })
            })
            .collect();
        (0..WIDE * WIDE)
            .map(|k| {
                let c = [(k % WIDE) as i32 + from[0], (k / WIDE) as i32 + from[1]];
                let q = [0, 1].map(|a| (c[a] as f32 + 0.5) / by as f32 - 0.5 - lo[a] as f32);
                let (i, j) = (q[0].floor(), q[1].floor());
                let (a, b) = (spline(q[0] - i).0, spline(q[1] - j).0);
                let mut z = 0.;
                for y in 0..4 {
                    for x in 0..4 {
                        z += a[x] * b[y] * data[(j as usize + y - 1) * side + i as usize + x - 1];
                    }
                }
                smooth(0.08, 0.4, z)
            })
            .collect()
    }
}

/// Width of the strip beside a channel where the river shapes the ground.
fn bank(r: &Reach) -> f32 {
    3. + 0.8 * r.half[0].max(r.half[1])
}
impl Reach {
    /// Distance in m from its line, share along it, half width there.
    fn from(&self, q: [f32; 2], m: [f32; 3]) -> (f32, f32, f32) {
        let mul = |a: [f32; 2], b: [f32; 2]| {
            m[0] * a[0] * b[0] + m[1] * (a[0] * b[1] + a[1] * b[0]) + m[2] * a[1] * b[1]
        };
        let v = [self.b[0] - self.a[0], self.b[1] - self.a[1]];
        let p = [q[0] - self.a[0], q[1] - self.a[1]];
        let t = (mul(p, v) / mul(v, v).max(1e-9)).clamp(0., 1.);
        let e = [p[0] - t * v[0], p[1] - t * v[1]];
        (
            mul(e, e).max(0.).sqrt(),
            t,
            self.half[0] + t * (self.half[1] - self.half[0]),
        )
    }
}

/// One node's cell with the random numbers around it. They are drawn when a
/// place first asks for them: near a wheel all are used, far away a few.
pub struct Patch {
    sheet: Arc<Sheet>,
    /// Of the node, in the sheet and on its face.
    at: [usize; 2],
    node: [i32; 2],
    metric: [f32; 3],
    finest: f32,
    ground: Ground,
    /// Not a number where nobody asked yet.
    lattice: Vec<f32>,
    drawn: Vec<u16>,
    /// Anchors of the gullies: direction across them in nodes, phase, size.
    /// Not a number where nobody asked yet.
    comb: [[[f32; 4]; 25]; 2],
    /// What all random numbers of a lattice on this face begin with.
    seeds: [u64; OCTAVES + 2],
    /// Distance to each reach near by, share along it, half its width there.
    found: Vec<(f32, f32, f32)>,
}
/// Where the lattice of each octave starts, and where the last one ends.
const START: [usize; OCTAVES + 1] = {
    let mut s = [0; OCTAVES + 1];
    let mut o = 0;
    while o < OCTAVES {
        s[o + 1] = s[o] + span(o) * span(o);
        o += 1;
    }
    s
};
const _: () = assert!(START[OCTAVES] < 1 << 16);
const fn span(o: usize) -> usize {
    (2 << o) + 4
}

impl Sheet {
    fn knot(&self, x: f32, y: f32) -> (usize, ([f32; 4], [f32; 4]), ([f32; 4], [f32; 4])) {
        let (i, j) = (floor32(x), floor32(y));
        (
            (j as usize - 1) * WIDE + i as usize - 1,
            spline(x - i),
            spline(y - j),
        )
    }
    /// Smooth height at a place in nodes, and its slope per node.
    fn base(&self, x: f32, y: f32) -> [f32; 3] {
        let (k, a, b) = self.knot(x, y);
        // Sums run over differences: weights in f32 do not add up to one, and
        // a height of 3 km would show it as a fine mesh.
        let zero = self.mean[k + WIDE + 1];
        let [z, dx, dy] = taps(&self.mean, k, WIDE, zero, a, b);
        [zero + z, dx, dy]
    }
    fn blend(&self, of: &[f32], x: f32, y: f32) -> f32 {
        let (k, a, b) = self.knot(x, y);
        taps(of, k, WIDE, 0., a, b)[0]
    }
}

impl Patch {
    /// The cell of node `(i, j)` of the tile, without relief that is finer
    /// than `finest` metres.
    pub fn new(g: &Globe, sheet: Arc<Sheet>, i: usize, j: usize, finest: f32) -> Self {
        let seeds = LATTICES
            .map(|(salt, up)| hash(g.seed ^ salt, ((LAST + up) as u64) << 8 | sheet.face as u64));
        let mut p = Self {
            sheet,
            at: [0; 2],
            node: [0; 2],
            metric: [0.; 3],
            finest,
            ground: Ground::default(),
            lattice: vec![f32::NAN; START[OCTAVES]],
            drawn: Vec::new(),
            comb: [[[0.; 4]; 25]; 2],
            found: Vec::new(),
            seeds,
        };
        p.go(i, j);
        p
    }
    /// The same for another node of the sheet.
    pub fn turn(&mut self, i: usize, j: usize) {
        for k in self.drawn.drain(..) {
            self.lattice[k as usize] = f32::NAN;
        }
        self.go(i, j);
    }
    /// Mean air temperature of the year at the ground in °C.
    pub fn air(&mut self, g: &Globe, u: f32, v: f32) -> f64 {
        let z = self.spot(g, u, v).column.height;
        f64::from(self.ground.warm) - 0.0065 * z.max(0.)
    }
    fn go(&mut self, i: usize, j: usize) {
        let s = &*self.sheet;
        let at = [i + EDGE, j + EDGE];
        let node = [0, 1].map(|a| s.from[a] + at[a] as i32);
        let h = pitch(LAST) as f32;
        let t = [0, 1].map(|a| Metric::new(LAST, node[a], 1));
        let metric = Metric::at(&t[0], 0, &t[1], 0).map(|v| v as f32 * h * h);
        // Two faces of the cube meet at a slant that each sees mirrored. The
        // slant fades towards the edge, so that both measure alike there.
        let side = 1i32 << LAST;
        let off = node
            .map(|v| v.min(side - 1 - v))
            .into_iter()
            .min()
            .expect("a node has two coordinates");
        let metric = [
            metric[0],
            0.5 * metric[2] * smooth(0., 32., off as f32),
            metric[1],
        ];
        self.comb = [[[f32::NAN; 4]; 25]; 2];
        (self.ground, self.at, self.node, self.metric) = (s.ground[j * SIDE + i], at, node, metric);
    }
    /// The random number of a cell. Lattice `o` has 1, 2, 4... cells along a
    /// node, and the first two serve gullies, the others grain.
    fn random(&self, g: &Globe, o: usize, at: [i32; 2]) -> u64 {
        let (salt, up) = LATTICES[o];
        let level = LAST + up;
        if at.iter().all(|v| (0..1 << level).contains(v)) {
            return hash(
                self.seeds[o],
                (at[0] as u32 as u64) << 32 | at[1] as u32 as u64,
            );
        }
        g.sphere
            .resolve(Id {
                level,
                face: self.sheet.face,
                i: at[0],
                j: at[1],
            })
            .map_or(0, |c| noise::of(g.seed ^ salt, c.0))
    }
    /// Gullies run down the slope: a few straight waves that fade into each
    /// other from anchor to anchor.
    fn anchor(&mut self, g: &Globe, o: usize, x: usize, y: usize) -> [f32; 4] {
        let by = 1 + o as i32;
        let k = y * (by as usize + 3) + x;
        if !self.comb[o][k][0].is_nan() {
            return self.comb[o][k];
        }
        let [x, y] = [x, y].map(|v| v as i32 - 1);
        let c = [x, y].map(|v| (v as f32 + 0.5) / by as f32 - 0.5);
        let h = pitch(LAST) as f32;
        let b = self
            .sheet
            .base(self.at[0] as f32 + c[0], self.at[1] as f32 + c[1]);
        let l = (b[1] * b[1] + b[2] * b[2]).sqrt().max(1e-6);
        let r = self.random(g, o, [by * self.node[0] + x, by * self.node[1] + y]);
        let wave = (0.62 + 0.3 * unit(hash(r, 1)) as f32) / by as f32;
        // Some slopes are full of gullies, others have none.
        let size =
            0.09 * wave * h * smooth(0.12, 0.6, l / h) * smooth(0.15, 1., unit(hash(r, 2)) as f32);
        self.comb[o][k] = [-b[2] / l / wave, b[1] / l / wave, unit(r) as f32, size];
        self.comb[o][k]
    }
}
/// Salt of the random numbers and levels below the nodes, for each lattice.
const LATTICES: [(u64, u8); OCTAVES + 2] = [
    (91, 0),
    (92, 1),
    (90, 1),
    (90, 2),
    (90, 3),
    (90, 4),
    (90, 5),
    (90, 6),
];

/// A place on fine ground with what a picture wants to know besides.
#[derive(Clone, Copy, Debug, Default)]
pub struct Spot {
    pub column: Column,
    pub rock: f32,
    pub green: f32,
}

impl Patch {
    /// Noise of an octave, and its slope per node.
    fn grain(&mut self, g: &Globe, o: usize, u: f32, v: f32) -> [f32; 3] {
        let by = (2 << o) as f32;
        let n = span(o);
        let (x, y) = (u * by + 1.5, v * by + 1.5);
        let (i, j) = (floor32(x), floor32(y));
        let (a, b) = (spline(x - i), spline(y - j));
        let (i, j) = (i as usize - 1, j as usize - 1);
        let first = START[o] + j * n + i;
        let slopes = |[z, dx, dy]: [f32; 3]| [z, by * dx, by * dy];
        let sum = taps(&self.lattice, first, n, 0., a, b);
        if !sum[0].is_nan() {
            return slopes(sum);
        }
        for (r, c) in (0..16).map(|k| (k / 4, k % 4)) {
            let k = first + r * n + c;
            if self.lattice[k].is_nan() {
                let at = [
                    self.node[0] * by as i32 + (i + c) as i32 - 2,
                    self.node[1] * by as i32 + (j + r) as i32 - 2,
                ];
                self.lattice[k] = 5. * unit(self.random(g, o + 2, at)) as f32 - 2.5;
                self.drawn.push(k as u16);
            }
        }
        slopes(taps(&self.lattice, first, n, 0., a, b))
    }

    /// Ground at `u, v` in 0..1 across this cell.
    pub fn spot(&mut self, of: &Globe, u: f32, v: f32) -> Spot {
        let grain: [[f32; 3]; OCTAVES] = std::array::from_fn(|o| {
            if ROUGH[o] >= self.finest {
                self.grain(of, o, u, v)
            } else {
                [0.; 3]
            }
        });
        let n = grain.map(|g| g[0]);
        // The four anchors around, of both sizes.
        let corner = [0, 1].map(|o| [u, v].map(|t| floor32(t * (1 + o) as f32 + 0.5)));
        let comb: [[[f32; 4]; 4]; 2] = std::array::from_fn(|o| {
            std::array::from_fn(|k| {
                self.anchor(
                    of,
                    o,
                    corner[o][0] as usize + (k & 1),
                    corner[o][1] as usize + (k >> 1),
                )
            })
        });
        let s = &*self.sheet;
        let g = &self.ground;
        let close = &s.close[s.first[self.at[1] * WIDE + self.at[0]] as usize
            ..s.first[self.at[1] * WIDE + self.at[0] + 1] as usize];
        let q = [self.at[0] as f32 + u - 0.5, self.at[1] as f32 + v - 0.5];
        let [base, dx, dy] = s.base(q[0], q[1]);
        // Length of the slope in a metric that is not square.
        let m = self.metric;
        let det = m[0] * m[2] - m[1] * m[1];
        let steep = |dx: f32, dy: f32| {
            ((m[2] * dx * dx - 2. * m[1] * dx * dy + m[0] * dy * dy) / det)
                .max(0.)
                .sqrt()
        };
        let slope = steep(dx, dy);
        let pool = s.pool[self.at[1] * WIDE + self.at[0]];

        // Gullies. Sharp in the bed, round on the ribs.
        let anchors = comb;
        let (mut comb, mut rib, mut lean) = (0., 0., [0f32; 2]);
        for (o, anchors) in anchors.iter().enumerate() {
            let by = (1 + o) as f32;
            let [x, y] = [u * by + 0.5 - corner[o][0], v * by + 0.5 - corner[o][1]];
            let (a, b) = (smooth(0., 1., x), smooth(0., 1., y));
            for (k, c) in anchors.iter().enumerate().filter(|(_, c)| c[3] > 0.) {
                let (t, r) = ((k & 1) as f32, (k >> 1) as f32);
                let w =
                    (if k & 1 == 1 { a } else { 1. - a }) * (if k >> 1 == 1 { b } else { 1. - b });
                let p = (c[0] * (x - t) + c[1] * (y - r)) / by + c[2];
                let z = 2. * (p - floor32(p) - 0.5); // a saw tooth, -1..1
                let up = 1. - 1.5 * (1. - z * z) * (1. - z * z);
                comb += w * c[3] * up;
                rib += w * up * (c[3] * 2.).min(1.);
                let turn = w * c[3] * 12. * z * (1. - z * z);
                lean = [lean[0] + turn * c[0], lean[1] + turn * c[1]];
            }
        }

        // Bare rock shows in patches from 30 degrees on, sooner on hard beds
        // and where the crust rises faster than soil forms.
        let p0 = if g.rain < 0.25 {
            0.03
        } else {
            0.1 + 0.5 * g.runoff.min(1.)
        };
        let wear = g.lift.max(0.002);
        let bare = smooth(
            0.58,
            1.05,
            slope
                + 0.12 * rib
                + 0.07 * n[0]
                + 0.05 * n[1]
                + 0.12 * (log2(wear / p0) * 0.3).clamp(-1., 1.)
                + 0.10 * (g.bed(base) - 1.).max(0.),
        );
        let mut z = base + comb * (0.4 + 0.6 * bare);

        // Waves cut a beach and leave a cliff behind it.
        let open = if base.abs() < 60. && pool == 0. {
            s.blend(&s.open, q[0], q[1])
        } else {
            0.
        };
        if open > 0. {
            z = shore(z, slope, open);
        }

        // Dunes of blown sand on flat dry land.
        let mut sand = 0.;
        if g.rain < 0.22 && base > 0. {
            let much = s.blend(&s.sand, q[0], q[1]);
            if much > 0. {
                let (k, (a, _), (b, _)) = s.knot(q[0], q[1]);
                let phase = |i: usize| -> f64 {
                    let zero = s.phase[k][i];
                    zero + (0..4)
                        .map(|r| {
                            b[r] as f64
                                * (0..4)
                                    .map(|c| a[c] as f64 * (s.phase[k + r * WIDE + c][i] - zero))
                                    .sum::<f64>()
                        })
                        .sum::<f64>()
                };
                let p = phase(0);
                let wave = |p: f64| {
                    let t = (p - floor(p)) as f32;
                    if t < 0.86 {
                        smooth(-0.15, 1.05, t / 0.86)
                    } else {
                        let e = (1. - t) / 0.14;
                        e * smooth(-0.15, 1.05, 1.) + (1. - e) * smooth(-0.15, 1.05, 0.)
                    }
                };
                let small = wave(phase(1) + 0.05 * n[0] as f64);
                sand = much
                    * (0.4
                        + 11. * wave(p) * much
                        + 1.1 * small * smooth(0.1, 0.9, phase(2) as f32));
                z += sand;
            }
        }

        // Small relief. Soil creeps smooth, rock breaks into steps.
        let quiet = if sand > 0.3 || open > 0.3 && z < 4. {
            0.15
        } else {
            1.
        };
        let soft = (0.004 + 0.018 * smooth(0.02, 0.35, slope)) * quiet;
        let hard = 0.075 * bare;
        let mut lean = [dx + 0.4 * lean[0], dy + 0.4 * lean[1]];
        for o in 0..OCTAVES {
            let k = (soft + hard) * ROUGH[o] * if o == 0 { 0.5 } else { 1. };
            z += k * n[o];
            lean = [lean[0] + k * grain[o][1], lean[1] + k * grain[o][2]];
        }
        // Soil on a hillside without rock, waves or rivers. The rest is what
        // the slope may change by within a cell.
        let plain = bare == 0. && open == 0. && sand == 0.;
        let steepest = if plain {
            steep(lean[0], lean[1]) + 8. * soft + 0.06 * smooth(0.05, 0.6, slope)
        } else {
            f32::INFINITY
        };
        if bare > 0. {
            // Crags: ribs that break off in blocks, sharp above and hollow
            // below. Flat beds make ledges of uneven height instead.
            let crag = 0.9 - n[1].abs() + 0.45 * (0.9 - n[2].abs()) + 0.2 * (0.9 - n[3].abs());
            z += 0.55 * bare * crag * (1. - 0.6 * g.beds);
            if g.beds > 0.05 && self.finest < 3. {
                let x = (z - g.datum) / 7. + 0.35 * n[0];
                let x = x - floor32(x);
                z += bare * g.beds * 3.2 * x * (1. - x) * (1. - 2. * x) * (1. + 0.5 * n[1]);
            }
        }

        // Rivers. In a channel its nearest piece decides, beside channels
        // each counts by how far one is into its bank.
        self.found.clear();
        self.found
            .extend(close.iter().map(|&r| s.reaches[r as usize].from(q, m)));
        let first = self
            .found
            .iter()
            .map(|f| f.0 - f.2)
            .fold(f32::MAX, f32::min);
        let mut level: Option<f32> = None;
        let mut bed = [0f32; 3];
        let mut near = 0f32;
        let (mut sum, mut total, mut wets, mut wet_total) = (0f32, 0f32, 0f32, 0f32);
        for (&r, &(d, t, half)) in close.iter().zip(&self.found) {
            let r = &s.reaches[r as usize];
            let out = d - half;
            let width = bank(r);
            // Dry gullies follow the ground, rivers keep their own fall.
            let along = |v: [f32; 2]| v[0] + t * (v[1] - v[0]);
            let (top, deep) = (along(r.z), along(r.deep));
            // Channels fade out below their sea or lake.
            let fade = smooth(pool - 7., pool, top);
            if out >= width || fade == 0. {
                continue;
            }
            // Water stands in a channel, not on a dam across lower ground.
            let wet = r.wet && top >= pool && top < z + 2.5;
            let (top, deep) = (top.min(if r.wet { z + 1.5 } else { z }), deep * fade);
            let e = smooth(0., width, out);
            let here = if out < 0. {
                let e = d / half;
                // Bars of the bed itself.
                let bar =
                    (0.22 * n[0] + 0.18 * n[1]) * smooth(6., 25., half) + 0.10 * n[2] + 0.06 * n[3];
                top - deep * (1. - e * e * e * e) * (1. - bar.clamp(-0.4, 0.75))
            } else {
                let rim = 0.55 * deep * smooth(0., 0.6 + deep, out);
                (top + rim) * (1. - e) + z * e
            };
            let here = z + fade * (here - z);
            let w = (1. - e).powi(8) * exp2(((first.min(0.) - out.min(0.)) * 3.).max(-60.));
            sum += w * (here - z);
            total += w;
            near = near.max(1. - e);
            if wet {
                wets += w * (along(r.z) - along(r.low));
                wet_total += w;
            }
            if out < 0. {
                bed = [bed[0] + w, bed[1] + w * r.gravel, bed[2] + w * deep];
            }
        }
        if total > 0. {
            z += sum / total;
        }
        if wet_total > 0. {
            // Ground water beside a river never stands above the ground.
            let wet = wets / wet_total;
            level = Some(if first < 0. { wet } else { wet.min(z - 0.05) });
        }
        // Open water shares the level of its sea or lake.
        if z < pool + 2. && g.top > -1e4 {
            level = Some(pool.max(level.unwrap_or(f32::MIN)));
        }
        let under = level.map_or(0., |l| (l - z).max(0.));
        let bed = (bed[0] > 0.).then(|| (bed[1] / bed[0], bed[2] / bed[0]));
        let mut spot = self.cover(
            z, slope, bare, rib, sand, open, bed, near, level, under, pool, &n,
        );
        if near == 0. {
            spot.column.steepest = f64::from(steepest);
        }
        spot
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "each one is a different part of the world, and they are lent apart"
    )]
    fn cover(
        &self,
        z: f32,
        slope: f32,
        bare: f32,
        rib: f32,
        sand: f32,
        open: f32,
        bed: Option<(f32, f32)>,
        near: f32,
        level: Option<f32>,
        under: f32,
        pool: f32,
        n: &[f32; OCTAVES],
    ) -> Spot {
        let g = &self.ground;
        let warm = g.warm - 0.0065 * z.max(0.);
        let dry = 1. - smooth(0.15, 0.5, g.rain);
        // Soil forms at p0 e^(-h/0.5) and leaves at the rate of uplift.
        let p0 = 0.02
            + 0.08 * smooth(0.1, 0.4, g.rain)
            + 0.6 * g.runoff.min(1.2) * smooth(-2., 15., warm);
        let wear = g.lift.max(0.002) * (1. + 6. * slope);
        let plain = 1. - smooth(0.02, 0.09, slope);
        let thick =
            (0.5 * (log2(p0 / wear) * 0.693)).clamp(0.2, 3.) * (1. + 0.25 * n[1]) + 4. * plain;
        let thick = (thick * (1. - smooth(0.25, 0.8, bare + 0.12 * n[2]))).max(0.);
        // What rock turns into: by hardness, and by water and warmth.
        let ripe = (g.runoff * 1.5).min(1.) * smooth(0., 22., warm);
        let hard = (0.55 + 0.4 * (g.rock - 1.)).clamp(0.2, 0.95);
        let mut mix = [
            0.25 + 0.25 * hard + 0.25 * dry - 0.2 * ripe,
            0.35 - 0.1 * ripe,
            0.25 + 0.2 * ripe,
            0.08 + 0.12 * ripe - 0.05 * dry,
        ];
        let steep = smooth(0.35, 0.65, slope);
        mix[0] += 0.5 * steep;
        // Plains get finer away from their rivers.
        mix[0] *= 1. - 0.75 * plain * (1. - near);
        mix[2] += 0.25 * plain;
        let sum: f32 = mix.iter().map(|v| v.max(0.)).sum();
        let mut soil = mix.map(|v| v.max(0.) / sum * thick);
        let mut rock = 1. - smooth(0., 0.18, thick);
        if sand > 0. {
            soil[1] += sand;
            rock *= 1. - smooth(0.05, 0.3, sand);
        }
        if let Some((gravel, deep)) = bed {
            let t = 0.4 + 1.5 * deep;
            soil = [
                0.75 * t * gravel,
                t * (1. - 0.75 * gravel),
                0.,
                0.15 * t * near * (1. - gravel),
            ];
            rock = 0.;
        }
        let shore = z - pool;
        if shore < 5. && z > -200. && level.is_some() {
            let sandy = open * (1. - smooth(3., 5., shore)) * (1. - smooth(0.35, 0.6, slope));
            let calm = (1. - open) * (1. - smooth(0.4, 1.4, shore + 0.3 * n[1]));
            let deep = smooth(-15., -60., shore);
            let t = 1.5 + 2. * open;
            let add = [
                0.,
                t * sandy * (1. - 0.6 * deep),
                0.,
                t * (calm + 0.6 * deep * open),
            ];
            let k = (sandy + calm).min(1.);
            for i in 0..4 {
                soil[i] = soil[i] * (1. - k) + add[i];
            }
            rock *= 1. - k;
        }
        // Ground water draws up into the soil. That of a river ends where its bed does not
        // reach the land any more, and not with a step in the middle of a plain.
        let draws = |l: f32| 1. - smooth(0., 1.5, z - l);
        let sea = if z < pool + 2. && g.top > -1e4 {
            draws(pool)
        } else {
            0.
        };
        let damp = level
            .map_or(0., |l| draws(l) * smooth(0., 0.4, near))
            .max(sea);
        let moisture = (0.04 + 0.45 * (g.runoff / 0.6).min(1.) + 0.12 * smooth(0.1, 0.6, g.rain))
            .max(damp)
            .min(1.);
        // Snow that lasts most of the year, longest in gullies, thinner on
        // steep ground.
        let snow = smooth(0., -9., warm + 0.3 * n[0] + 0.8 * rib)
            * 2.5
            * (1. - smooth(0.7, 1.1, slope))
            * smooth(0.02, 0.4, g.rain)
            * (1. - smooth(0., 0.05, under));
        let green = smooth(0.12, 0.7, g.rain)
            * smooth(-4., 6., warm)
            * (1. - rock)
            * (1. - smooth(0.05, 0.4, sand))
            * (1. - smooth(0.1, 0.4, open) * (1. - smooth(0.8, 1.8, shore + 0.2 * n[0])))
            * if bed.is_some() || under > 0. { 0. } else { 1. };
        Spot {
            column: Column {
                height: z as f64,
                soil: soil.map(|v| v as f64),
                compaction: (0.25 + 0.35 * dry * plain) as f64,
                moisture: moisture as f64,
                water_level: level.map(|l| l as f64),
                snow_depth: snow as f64,
                snow_density: 330.,
                // It settled and set for months.
                snow_bond: 0.7,
                snow_grain_mm: 0.7,
                snow_water: 0.,
                asphalt: 0.,
                steepest: f64::INFINITY,
                hardness: hard as f64,
                joints: (0.2 + 0.3 * smooth(0.02, 0.5, g.lift)) as f64,
            },
            rock,
            green,
        }
    }
}

/// Ground that waves have worked on: a beach of 40 m at 1 in 16, cut into a
/// steeper coast, with a cliff above it and a platform below.
fn shore(z: f32, slope: f32, open: f32) -> f32 {
    const BEACH: f32 = 0.062;
    let s = slope.max(0.004);
    let cut = (1. - BEACH / s).max(0.) * open;
    let top = s * 40.;
    if z >= 0. {
        let low = cut
            * z.min(top)
            * if z > top {
                1. - smooth(top, 1.7 * top, z)
            } else {
                1.
            };
        // A ridge of blown sand behind a flat beach.
        let ridge = open
            * 2.2
            * (1. - smooth(0.05, 0.12, s))
            * smooth(1.2, 2.4, z)
            * (1. - smooth(2.4, 4.5, z));
        z - low + ridge
    } else {
        let low = cut
            * z.max(-top)
            * if z < -top {
                1. - smooth(-top, -2.5 * top, z)
            } else {
                1.
            };
        z - low
    }
}

/// A square picture of fine ground: `pixel` metres per pixel around a place.
pub fn look(w: &World, at: V3, pixel: f64, size: usize) -> Vec<Spot> {
    use rayon::prelude::*;
    let (face, x, y) = w.globe.sphere.locate(at, LAST);
    let by = pixel / pitch(LAST);
    let lo = [x, y].map(|v| v - 0.5 * size as f64 * by);
    let place = |k: usize| {
        let (c, r) = (k % size, size - 1 - k / size);
        [lo[0] + (c as f64 + 0.5) * by, lo[1] + (r as f64 + 0.5) * by]
    };
    let mut jobs: std::collections::BTreeMap<
        (i32, i32),
        std::collections::BTreeMap<(i32, i32), Vec<usize>>,
    > = Default::default();
    for k in 0..size * size {
        let [x, y] = place(k).map(|v| v.floor() as i32);
        let s = SIDE as i32;
        jobs.entry((x.div_euclid(s), y.div_euclid(s)))
            .or_default()
            .entry((x.rem_euclid(s), y.rem_euclid(s)))
            .or_default()
            .push(k);
    }
    let parts: Vec<Vec<(usize, Spot)>> = jobs
        .into_iter()
        .collect::<Vec<_>>()
        .into_par_iter()
        .map(|((x, y), cells)| {
            let sheet = Arc::new(w.sheet(face, x, y));
            cells
                .into_iter()
                .collect::<Vec<_>>()
                .into_par_iter()
                .flat_map_iter(|((i, j), all)| {
                    let mut patch = Patch::new(
                        &w.globe,
                        sheet.clone(),
                        i as usize,
                        j as usize,
                        1.2 * pixel as f32,
                    );
                    all.into_iter()
                        .map(|k| {
                            (k, {
                                let [x, y] = place(k);
                                patch.spot(&w.globe, (x - x.floor()) as f32, (y - y.floor()) as f32)
                            })
                        })
                        .collect::<Vec<_>>()
                })
                .collect()
        })
        .collect();
    let mut out = vec![Spot::default(); size * size];
    for (k, s) in parts.into_iter().flatten() {
        out[k] = s;
    }
    out
}

/// Colours of the ground as it is: soil, plants, rock, water and snow.
pub fn colour(s: &Spot) -> [f64; 3] {
    let c = &s.column;
    let mix = |a: [f64; 3], b: [f64; 3], t: f64| -> [f64; 3] {
        std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t.clamp(0., 1.))
    };
    let sum: f64 = c.soil.iter().sum::<f64>().max(1e-6);
    let kinds = [
        [150., 143., 132.],
        [214., 190., 146.],
        [138., 112., 82.],
        [112., 100., 86.],
    ];
    let mut ground: [f64; 3] =
        std::array::from_fn(|k| (0..4).map(|m| kinds[m][k] * c.soil[m] / sum).sum());
    ground = mix(ground, [96., 118., 62.], 0.85 * s.green as f64);
    ground = mix(ground, [142., 132., 122.], s.rock as f64);
    ground = ground.map(|v| v * (1.08 - 0.35 * c.moisture));
    ground = mix(ground, [244., 246., 250.], c.snow_depth / 0.8);
    let deep = c.water_level.map_or(0., |l| (l - c.height).max(0.));
    if deep > 0. {
        ground = mix(ground, [92., 142., 146.], 0.35 + 0.65 * (deep / 2.));
        ground = mix(ground, [34., 78., 104.], deep / 14.);
    }
    ground
}
