//! Rivers as lines with a width, from the nodes of any level. The ground under the boots
//! and the picture of the planet from afar take them from here, so that a river goes on
//! where the one ends and the other begins.
use crate::terrain::fine::smooth;
use crate::terrain::globe::*;
use crate::terrain::law::{exp2, log2};
use crate::terrain::noise::{self, hash, ramp, unit};
use crate::terrain::sphere::*;
use crate::terrain::tile::{self, SIDE, World, step};
use std::sync::Arc;

const YEAR: f32 = 3.156e7;
/// Nodes over which the line of the widest river is smoothed, each way.
const BEND: usize = 18;
/// Nodes around a tile that shape its rivers: the widest one with its smoothing, and a mouth
/// with all that decides where it is.
pub(crate) const EDGE: usize = BEND + 34;
/// Nodes each way over which the fall of a river is measured.
const FALL: usize = 4;
/// Nodes that a river may go below its sea and still come out again, on a coast that the
/// nodes cut into steps.
const DIPS: usize = 16;
/// The farthest that a mouth changes the coast, m. A sheet knows the nodes so far around.
const MOUTH: f32 = 420.;
/// Narrower rivers end without a delta or a spit, and those of wider ones would not fit
/// into a sheet, m.
const MOUTHS: std::ops::Range<f32> = 8.0..150.;
/// Pieces of channels that can shape one node's cell.
const MOST: usize = 160;
/// Share of a square from which on a river is seen in it.
const SEEN: f32 = 0.03;
/// Exponent of the bed's cross-section, flat in the middle and steep at the banks.
const FLAT: i32 = 6;

/// A short piece of a channel, in nodes and metres.
#[derive(Clone, Copy)]
pub(crate) struct Reach {
    pub a: [f32; 2],
    pub b: [f32; 2],
    pub z: [f32; 2],
    pub half: [f32; 2],
    /// Depth of the bed, and of the water of a mean day, below the banks.
    pub deep: [f32; 2],
    pub low: [f32; 2],
    /// How much it bends, -1 to 1, above zero to the left.
    pub bend: [f32; 2],
    pub wet: bool,
    /// Share of gravel on the bed, else sand.
    pub gravel: f32,
    /// 1 where it falls over steps and boulders, 0 on a plain.
    pub steep: f32,
    /// How much of its fall is one step, 0 to 1, and where on the way that begins.
    pub step: [f32; 2],
}

/// Where a place lies in a channel.
#[derive(Clone, Copy)]
pub(crate) struct Found {
    /// Distance from its line, m, below zero to the right.
    pub off: f32,
    /// Share of the way along it, and half the width there, m.
    pub along: f32,
    pub half: f32,
}

/// Size of a channel full to its banks.
#[derive(Clone, Copy, Default)]
struct Size {
    wide: f32,
    deep: f32,
    /// Depth of a mean day over that of a full one.
    wet: f32,
    gravel: f32,
    steep: f32,
}

/// Width of the largest channel, m.
const WIDEST: f32 = 480.;
/// Width and depth at bankfull flow after Parker et al. (2007), from 72 gravel rivers:
/// B = 4.63 g^-1/5 Q^2/5 (Q / √(gD) D²)^0.0667 and H = 0.382 g^-1/5 Q^2/5. The stones are as
/// large as that flow can just move, with the mean Shields number of those rivers, 0.049.
/// So a steep reach has large stones and is narrow, and a plain has sand.
fn channel(f: &Flow, fall: f32) -> Size {
    if f.area < 2e4 {
        return Size::default();
    }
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
    // Their flows begin at 2.7 m³/s. Brooks have the depth that Moody and Troutman (2002)
    // found over rivers of all sizes, which is the same there.
    let deep = (0.242 * exp2(0.4 * log2(q))).max(0.27 * exp2(0.3 * log2(q)));
    let stones = deep * fall / (1.65 * 0.049);
    let wide = 2.72 * exp2(0.4667 * log2(q) - 0.1667 * log2(stones.clamp(0.02, 0.3)));
    Size {
        wide: (wide * start).min(WIDEST),
        // The mean over the cross-section is H.
        deep: deep * start * (1. + 1. / FLAT as f32),
        wet,
        gravel: smooth(0.004, 0.025, stones).max(1. - smooth(0.02, 0.1, q)),
        steep: smooth(0.015, 0.05, fall),
    }
}

/// Width of the strip beside a channel where the river shapes the ground.
pub(crate) fn bank(r: &Reach) -> f32 {
    3. + 0.8 * r.half[0].max(r.half[1])
}
impl Reach {
    pub fn from(&self, q: [f32; 2], m: [f32; 3]) -> Found {
        let mul = |a: [f32; 2], b: [f32; 2]| {
            m[0] * a[0] * b[0] + m[1] * (a[0] * b[1] + a[1] * b[0]) + m[2] * a[1] * b[1]
        };
        let v = [self.b[0] - self.a[0], self.b[1] - self.a[1]];
        let p = [q[0] - self.a[0], q[1] - self.a[1]];
        let t = (mul(p, v) / mul(v, v).max(1e-9)).clamp(0., 1.);
        let e = [p[0] - t * v[0], p[1] - t * v[1]];
        Found {
            off: mul(e, e).max(0.).sqrt().copysign(v[0] * p[1] - v[1] * p[0]),
            along: t,
            half: self.half[0] + t * (self.half[1] - self.half[0]),
        }
    }
    /// 1 on a bar inside a bend, and below zero where the water digs outside it. A sharp
    /// bend has a wide bar. It always rises through the water with a slope, and does not
    /// lie just at its level.
    pub fn bar(&self, f: &Found) -> f32 {
        let bend = self.bend[0] + f.along * (self.bend[1] - self.bend[0]);
        let x = (f.off / f.half.max(1e-3))
            .clamp(-1., 1.)
            .copysign(f.off * bend);
        let from = 1. - 0.95 * bend.abs();
        smooth(from, from + 0.5, x) - bend.abs() * smooth(0., 0.8, -x)
    }
    /// Depth of the bed in parts of that of the channel. Bars grow inside the bends, the
    /// water digs outside them, and boulders lie where it falls. `n` are the noises of
    /// 9.5, 4.8, 2.4 and 1.2 m.
    pub fn bed(&self, f: &Found, n: [f32; 4]) -> f32 {
        let x = (f.off / f.half.max(1e-3)).abs().min(1.);
        let bar = self.bar(f);
        let bar = 1. - 0.9 * bar.max(0.) - 0.3 * bar.min(0.);
        // As high in a large river as in a small one.
        let deep = self.deep[0] + f.along * (self.deep[1] - self.deep[0]);
        let rough = (3. / deep.max(3.))
            * (0.03 * n[0] * smooth(6., 25., f.half) + 0.02 * n[1] + 0.02 * n[2]);
        // None is wider than the river that runs around it.
        let boulders =
            0.55 * self.steep * smooth(1.5, 6., f.half) * (n[2] + 0.6 * n[3] - 0.35).clamp(0., 1.);
        ((1. - x.powi(FLAT)) * (bar - rough - boulders)).max(0.)
    }
    /// Height of its banks along the way. Steep ones go down in steps with pools between.
    pub fn top(&self, along: f32) -> f32 {
        let [much, from] = self.step;
        let t = along + much * (smooth(from, from + 0.3, along) - along);
        self.z[0] + t * (self.z[1] - self.z[0])
    }
    /// Depth of a mean day in the middle, m.
    fn low_water(&self, along: f32) -> f32 {
        let at = |v: [f32; 2]| v[0] + along * (v[1] - v[0]);
        (at(self.deep) - at(self.low)).max(0.)
    }
    /// Half the width of the water on a mean day.
    fn wet_half(&self, along: f32) -> f32 {
        let at = |v: [f32; 2]| v[0] + along * (v[1] - v[0]);
        let full = 1. - at(self.low) / at(self.deep).max(1e-3);
        if self.wet && full > 0. {
            at(self.half) * exp2(log2(full) / FLAT as f32)
        } else {
            0.
        }
    }
}

/// Where a river meets its sea or lake. In calm water it builds a delta: arms between low
/// banks, each with a lobe of sand before it. On an open coast the waves push a spit along
/// before it, and it runs out behind that.
#[derive(Clone, Copy)]
pub(crate) struct Mouth {
    pool: f32,
    /// Its middle, and how far from there it changes the ground, in nodes.
    at: [f32; 2],
    reach: f32,
    /// 1 where waves built it and keep it bare.
    pub waves: f32,
    ridges: [Ridge; 3],
}
/// A ridge of sand under a mouth's water or over it.
#[derive(Clone, Copy)]
struct Ridge {
    from: [f32; 2],
    to: [f32; 2],
    /// Half its width at both ends, and its height over the water, m.
    half: [f32; 2],
    top: f32,
    /// It goes under water towards its end.
    sinks: bool,
}
impl Mouth {
    /// Whether it can change the ground within a node of a place.
    pub fn near(&self, q: [f32; 2]) -> bool {
        (q[0] - self.at[0]).hypot(q[1] - self.at[1]) < self.reach + 1.
    }
    /// The ground with its sand, and the share of that. `m` is the metric in m² per node².
    pub fn raise(&self, z: f32, q: [f32; 2], m: [f32; 3]) -> (f32, f32) {
        let mut high = f32::MIN;
        for &Ridge {
            from: a,
            to: b,
            half,
            top,
            sinks,
        } in &self.ridges
        {
            let v = [b[0] - a[0], b[1] - a[1]];
            let p = [q[0] - a[0], q[1] - a[1]];
            let mul = |a: [f32; 2], b: [f32; 2]| {
                m[0] * a[0] * b[0] + m[1] * (a[0] * b[1] + a[1] * b[0]) + m[2] * a[1] * b[1]
            };
            let t = (mul(p, v) / mul(v, v).max(1e-9)).clamp(0., 1.);
            let e = [p[0] - t * v[0], p[1] - t * v[1]];
            let half = (half[0] + t * (half[1] - half[0])).max(1.);
            let d = mul(e, e).max(0.).sqrt() / half;
            // Sinks below the water towards its end, then the steep front of a delta.
            let end = if sinks { smooth(0.7, 1., t) } else { 0. };
            let top = top - (top + 0.5) * end;
            let side = (top + 0.9) * smooth(0.25, 1.2, d);
            // The front is steep, and so ends before `reach` in the deepest sea.
            let front = 0.09 * half * (d - 1.2).max(0.) + 80. * smooth(1.8, 2.4, d);
            high = high.max(self.pool + top - side - front);
        }
        if high <= z - 1. {
            return (z, 0.);
        }
        // Goes over into the bed without an edge.
        let k = (0.5 + 0.5 * (high - z)).clamp(0., 1.);
        (z + k * (high - z) + 0.5 * k * (1. - k), k)
    }
}

/// The nodes of a level in a square window, directions turned to it.
pub(crate) struct Net<'a> {
    pub world: &'a World,
    pub level: u8,
    /// Nodes around the tile, and along a side of all.
    pub edge: usize,
    pub wide: usize,
    /// The tile knows little of its neighbours. Lines of rivers go through the middle of
    /// the nodes along its border then, and so meet those of the next tile.
    pub alone: bool,
    pub flow: Vec<Flow>,
    pub mean: Vec<f32>,
    /// None behind a corner of the cube.
    pub key: Vec<Option<Id>>,
    pub turns: Vec<Turn>,
}

/// Channels and mouths around a tile, and those that can matter to each of its nodes.
#[derive(Default)]
pub(crate) struct Web {
    pub reaches: Vec<Reach>,
    pub mouths: Vec<Mouth>,
    first: Vec<u32>,
    close: Vec<u32>,
}
impl Web {
    /// The reaches close to a node of the tile.
    pub fn close(&self, i: usize, j: usize) -> &[u32] {
        let k = j * SIDE + i;
        match self.first.get(k + 1) {
            Some(&end) => &self.close[self.first[k] as usize..end as usize],
            None => &[],
        }
    }
}

type End = ([f32; 2], f32, [f32; 4], f32);
fn mid(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [0.5 * (a[0] + b[0]), 0.5 * (a[1] + b[1])]
}

impl Net<'_> {
    /// Nodes between this one and the border of the tile that it belongs to.
    fn border(&self, k: usize) -> usize {
        [k % self.wide, k / self.wide]
            .map(|v| {
                let v = (v + SIDE - self.edge % SIDE) % SIDE;
                v.min(SIDE - 1 - v)
            })
            .into_iter()
            .min()
            .expect("a node has two coordinates")
    }
    fn inside(&self, k: usize) -> bool {
        let (x, y) = (k % self.wide, k / self.wide);
        (1..self.wide - 1).contains(&x) && (1..self.wide - 1).contains(&y)
    }

    /// The rivers that are at least `least` metres wide. Small ones drown in `sand`.
    pub fn web(&self, sand: &[f32], least: f32) -> Web {
        let (n, wide, edge) = (self.flow.len(), self.wide, self.edge);
        let (flow, mean) = (&self.flow, &self.mean);
        let near = step(wide);
        let h = pitch(self.level) as f32;
        let runs = |k: usize| flow[k].area >= 2e4 && flow[k].to != DEEP;
        if !(0..n).any(runs) {
            return Web::default();
        }
        let down = |k: usize| {
            (flow[k].to < 8 && self.inside(k))
                .then(|| (k as isize + near[flow[k].to as usize]) as usize)
        };
        // The largest river that comes in.
        let mut stem = vec![usize::MAX; n];
        for k in (0..n).filter(|&k| runs(k)) {
            if let Some(m) = down(k) {
                let old = stem[m];
                if old == usize::MAX
                    || (flow[old].area, self.key[old]) < (flow[k].area, self.key[k])
                {
                    stem[m] = k;
                }
            }
        }
        let up = |k: usize| Some(stem[k]).filter(|&m| m != usize::MAX);
        let walk = |k: usize, back: bool, most: usize| {
            std::iter::successors(Some(k), move |&k| if back { up(k) } else { down(k) })
                .skip(1)
                .take(most)
        };
        // The bed is the same in all levels, and so on both sides of a border.
        let height = |k: usize| if self.alone { flow[k].z } else { mean[k] };
        let size: Vec<Size> = (0..n)
            .map(|k| {
                // No river is wider than one without any fall.
                if !runs(k) || channel(&flow[k], 0.).wide < least {
                    return Size::default();
                }
                let (a, over) = walk(k, true, FALL).fold((k, 0), |t, m| (m, t.1 + 1));
                let (b, under) = walk(k, false, FALL).fold((k, 0), |t, m| (m, t.1 + 1));
                let far = 1.2 * h * (over + under).max(1) as f32;
                // The bed of the sea is no steep reach of a river.
                let fall = (height(a) - height(b).max(flow[k].pool)) / far;
                let mut s = channel(&flow[k], fall.max(0.));
                let dry = 1. - smooth(0.1, 0.4, sand.get(k).copied().unwrap_or(0.));
                (s.wide, s.deep) = (s.wide * dry, s.deep * dry);
                if s.wide < least { Size::default() } else { s }
            })
            .collect();
        if size.iter().all(|s| s.wide == 0.) {
            return Web::default();
        }
        // Wide rivers do not follow each bend of the nodes.
        let place: Vec<[f32; 2]> = (0..n)
            .map(|k| {
                let own = [(k % wide) as f32, (k / wide) as f32];
                if size[k].wide == 0. && up(k).is_none_or(|m| size[m].wide == 0.) {
                    return own;
                }
                let fall = down(k).map_or(0., |m| (mean[k] - mean[m]).max(0.) / h);
                let reach =
                    (1.3 * size[k].wide / h).max(2.2 + 2.5 * (1. - smooth(0.005, 0.03, fall)));
                let reach = if self.alone {
                    reach.min(self.border(k) as f32)
                } else {
                    reach
                };
                let (mut sum, mut w) = (own, 1f32);
                for back in [false, true] {
                    let most = (reach.ceil() as usize).min(BEND);
                    for (d, at) in walk(k, back, most).enumerate() {
                        let e = (1. - (d + 1) as f32 / (reach + 1.)).max(0.);
                        sum = [
                            sum[0] + e * (at % wide) as f32,
                            sum[1] + e * (at / wide) as f32,
                        ];
                        w += e;
                    }
                }
                sum.map(|v| v / w)
            })
            .collect();
        // Turn of the line at a node over one width of the river, and the mean of that over
        // the nodes around it, so that a bar begins and ends slowly.
        let sharp = |k: usize| -> f32 {
            let (Some(a), Some(b)) = (up(k), down(k)) else {
                return 0.;
            };
            curl(place[a], place[k], place[b], size[k].wide / h)
        };
        let turn = |k: usize| -> f32 {
            let most = ((size[k].wide / h) as usize).min(FALL);
            let (mut sum, mut count) = (sharp(k), 1.);
            for m in [false, true]
                .into_iter()
                .flat_map(|back| walk(k, back, most))
            {
                (sum, count) = (sum + sharp(m), count + 1.);
            }
            sum / count
        };

        let (mouths, ends, arms) = self.mouths(&size, &place, &stem, h);
        let mut reaches = Vec::new();
        for k in (0..n).filter(|&k| size[k].wide > 0. && self.inside(k) && !ends[k]) {
            let Some(t) = down(k) else { continue };
            if !self.inside(t) || size[t].wide == 0. && flow[t].to != SINK {
                continue;
            }
            let on = down(t).unwrap_or(t);
            let (p0, p1, p2) = (mid(place[k], place[t]), place[t], mid(place[t], place[on]));
            let (z0, z1, z2) = (
                0.5 * (mean[k] + mean[t]),
                mean[t],
                0.5 * (mean[t] + mean[on]),
            );
            // Pieces meet where one node's cell meets the next, and agree there on width,
            // depth and winding: half width, the width that decides how the line winds, bed,
            // water.
            let of = |k: usize| {
                let s = &size[k];
                [0.5 * s.wide, s.wide, s.deep, s.deep * (1. - s.wet)]
            };
            let joint = |a: usize, b: usize| {
                let (p, q) = (of(a), of(b));
                if stem[b] == a {
                    std::array::from_fn(|i| 0.5 * (p[i] + q[i]))
                } else {
                    p
                }
            };
            let flat = |a: usize, b: usize| {
                1. - smooth(0.012, 0.06, ((mean[a] - mean[b]) / (1.2 * h)).max(0.))
            };
            let (start, river) = (joint(k, t), joint(t, on));
            let to = if stem[t] == k { river } else { of(k) };
            let (f0, f2) = (flat(k, t), flat(t, on));
            let bends = [0.5 * (turn(k) + turn(t)), 0.5 * (turn(t) + turn(on))];
            let parts = if self.level < crate::terrain::fine::LAST {
                1
            } else if start[0] < 10. {
                6
            } else if start[0] < 40. {
                3
            } else {
                1
            };
            let at = |u: f32| -> End {
                let v = 1. - u;
                let b = [v * v, 2. * u * v, u * u];
                let p = [0, 1].map(|a| b[0] * p0[a] + b[1] * p1[a] + b[2] * p2[a]);
                let c: [f32; 4] = std::array::from_fn(|i| start[i] + u * (to[i] - start[i]));
                let w = start[1] + u * (river[1] - start[1]);
                let f = f0 + u * (f2 - f0);
                let own = self.sway(p, w, f, h);
                let mut bend = bends[0] + u * (bends[1] - bends[0]);
                if own != p && w > 5. {
                    // Along the line, from both sides of this place.
                    let e = [0, 1].map(|a| v * (p1[a] - p0[a]) + u * (p2[a] - p1[a]));
                    let l = 1.5 * w / h / e[0].hypot(e[1]).max(1e-6);
                    let side = |s: f32| self.sway([p[0] + s * e[0], p[1] + s * e[1]], w, f, h);
                    bend += curl(side(-l), own, side(l), w / h);
                }
                let bend = smooth(0.04, 0.3, bend.abs()).copysign(bend);
                (own, b[0] * z0 + b[1] * z1 + b[2] * z2, c, bend)
            };
            // No two steps are alike. The steepest streams run over boulders all the way.
            let luck = self.key[k].map_or(0, |id| noise::of(self.world.globe.seed ^ 97, id));
            let fall = ((mean[k] - mean[t]) / (1.2 * h)).max(0.);
            let steps = size[k].steep * (1. - 0.7 * smooth(0.08, 0.25, fall));
            let mut count = 0;
            let mut push = |a: End, b: End| {
                count += 1;
                let own = |salt: u64| unit(hash(luck, 2 * count + salt)) as f32;
                let two = |i: usize| [a.2[i], b.2[i]];
                reaches.push(Reach {
                    a: a.0,
                    b: b.0,
                    z: [a.1, b.1],
                    half: two(0),
                    deep: two(2),
                    low: two(3),
                    bend: [a.3, b.3],
                    wet: size[k].wet > 0.,
                    gravel: size[k].gravel,
                    steep: size[k].steep,
                    step: [steps * smooth(0.3, 0.9, own(0)), 0.7 * own(1)],
                });
            };
            let mut last = at(0.);
            if stem[k] == usize::MAX {
                push((place[k], mean[k], [0.1 * start[0], 0., 0., 0.], 0.), last);
            }
            for i in 1..=parts {
                let next = at(i as f32 / parts as f32);
                push(last, next);
                last = next;
            }
        }
        reaches.extend(arms);

        // For each node of the tile, the reaches that can matter to its cell.
        let mut pairs: Vec<(u32, u32, f32)> = Vec::new();
        for (r, c) in reaches.iter().enumerate() {
            // Cells beside the edges of the cube are 0.71 times as wide, in its corners 0.67.
            let far = (c.half[0].max(c.half[1]) + bank(c) + 0.75 * h) / h * 1.5 + 1.;
            let lo = [0, 1].map(|a| ((c.a[a].min(c.b[a]) - far).floor().max(edge as f32)) as usize);
            let hi = [0, 1].map(|a| {
                (c.a[a].max(c.b[a]) + far)
                    .ceil()
                    .min((edge + SIDE - 1) as f32)
                    .max(0.) as usize
            });
            for y in lo[1]..=hi[1] {
                for x in lo[0]..=hi[0] {
                    let f = c.from([x as f32, y as f32], [h * h, 0., h * h]);
                    let (d, half) = (f.off.abs(), f.half);
                    if 0.65 * d - half < bank(c) + 0.95 * h {
                        let k = (y - edge) * SIDE + x - edge;
                        pairs.push((k as u32, r as u32, d - half - bank(c)));
                    }
                }
            }
        }
        // The closest come first, should there ever be more than a cell takes.
        pairs.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.2.total_cmp(&b.2)).then(a.1.cmp(&b.1)));
        let mut first = vec![0u32; SIDE * SIDE + 1];
        let mut close = Vec::new();
        for (k, all) in pairs
            .chunk_by(|a, b| a.0 == b.0)
            .map(|all| (all[0].0 as usize, all))
        {
            close.extend(all.iter().take(MOST).map(|p| p.1));
            first[k + 1] = close.len() as u32;
        }
        for k in 1..first.len() {
            first[k] = first[k].max(first[k - 1]);
        }
        Web {
            reaches,
            mouths,
            first,
            close,
        }
    }

    /// Small rivers wind in bends eleven widths long.
    fn sway(&self, at: [f32; 2], w: f32, flat: f32, h: f32) -> [f32; 2] {
        // Of bends shorter than two nodes nothing is left.
        if w > 30. || w * flat < 0.3 || 11. * w < 2. * h && self.level < crate::terrain::fine::LAST
        {
            return at;
        }
        // The place in its true face, so that both sides of an edge of the cube see the
        // same bends.
        let c = at.map(|v| v.round().clamp(0., (self.wide - 1) as f32));
        let k = c[1] as usize * self.wide + c[0] as usize;
        let Some(id) = self.key[k] else { return at };
        let g = &self.world.globe;
        let off = self.turns[k].spin([at[0] - c[0], at[1] - c[1]]);
        let (p, e) = g.sphere.frame(
            self.level,
            id.face,
            id.i as f64 + 0.5 + off[0] as f64,
            id.j as f64 + 0.5 + off[1] as f64,
        );
        // From the two octaves around that length.
        let o = log2((11. * w / 38.).max(1.));
        let (lo, t) = (o.floor(), o - o.floor());
        let mut d = [0f64; 3];
        for (o, e) in [(lo, 1. - t), (lo + 1., t)] {
            for (a, d) in d.iter_mut().enumerate() {
                *d += e as f64 * noise::at(hash(g.seed, 80 + a as u64), p, (38. * exp2(o)) as f64);
            }
        }
        let far = 3.2 * w * flat * (1. - smooth(20., 30., w));
        let (a, b, c) = (dot(e[0], e[0]), dot(e[0], e[1]), dot(e[1], e[1]));
        let (x, y) = (dot(d, e[0]), dot(d, e[1]));
        let det = a * c - b * b;
        let d = self.turns[k].back().spin([
            ((c * x - b * y) / det) as f32,
            ((a * y - b * x) / det) as f32,
        ]);
        [at[0] + far * d[0], at[1] + far * d[1]]
    }

    /// The mouths of large rivers, the nodes after them where no channel is left, and the
    /// arms that take its place.
    fn mouths(
        &self,
        size: &[Size],
        place: &[[f32; 2]],
        stem: &[usize],
        h: f32,
    ) -> (Vec<Mouth>, Vec<bool>, Vec<Reach>) {
        let n = self.flow.len();
        let near = step(self.wide);
        let (mut all, mut ends, mut arms) = (Vec::new(), vec![false; n], Vec::new());
        let down = |k: usize| {
            (self.flow[k].to < 8 && self.inside(k))
                .then(|| (k as isize + near[self.flow[k].to as usize]) as usize)
        };
        let dry = |k: usize| self.mean[k] > self.flow[k].pool;
        let dips = (DIPS >> (crate::terrain::fine::LAST - self.level)).max(2);
        let after = |k: usize| std::iter::successors(down(k), |&m| down(m)).take(dips);
        // On the bed of the sea no channel is left.
        for k in (0..n).filter(|&k| (0.1..MOUTHS.end).contains(&size[k].wide)) {
            ends[k] = !dry(k) && !after(k).any(dry);
        }
        // From farther away a delta is too small to see.
        if self.edge < Course::edge(crate::terrain::fine::LAST - 1) {
            return (all, ends, arms);
        }
        for k in (0..n).filter(|&k| MOUTHS.contains(&size[k].wide) && dry(k)) {
            let after: Vec<usize> = after(k).collect();
            let Some(&t) = after.first() else { continue };
            if !ends[t] || stem[t] != k {
                continue;
            }
            let Some(id) = self.key[k] else { continue };
            let s = &size[k];
            let pool = self.flow[k].pool;
            let share = ((self.mean[k] - pool) / (self.mean[k] - self.mean[t])).clamp(0., 1.);
            let at = [0, 1].map(|a| place[k][a] + share * (place[t][a] - place[k][a]));
            // Out to sea, over some nodes each way.
            let back =
                std::iter::successors(Some(k), |&m| Some(stem[m]).filter(|&m| m != usize::MAX))
                    .take(4)
                    .last()
                    .unwrap_or(k);
            let far = after[after.len().min(5) - 1];
            let v = [0, 1].map(|a| place[far][a] - place[back][a]);
            let l = v[0].hypot(v[1]).max(1e-3);
            let out = v.map(|v| v / l);
            let left = [-out[1], out[0]];
            // Metres along the river and to its left.
            let there = |x: f32, y: f32| [0, 1].map(|a| at[a] + (x * out[a] + y * left[a]) / h);
            let g = &self.world.globe;
            let luck = |k: u64| unit(hash(noise::of(g.seed ^ 95, id), k)) as f32;
            let reach = (5. * s.wide).min(MOUTH);
            // How high the water comes in, and from there it only goes down to the sea.
            let comes = (0.5 - s.deep * (1. - s.wet)).max(0.);
            let mut arm = |line: &[[f32; 2]], half: f32, deep: f32| {
                let last = (line.len() - 1) as f32;
                for (i, two) in line.windows(2).enumerate() {
                    let u = [i as f32 / last, (i + 1) as f32 / last];
                    // Not so shallow that its bed lies above the sea.
                    let deep = u.map(|u| (deep * (1. - 0.7 * u)).max(0.9));
                    let z = u.map(|u| 0.5 - 1.6 * smooth(0.6, 1., u));
                    let low = [0, 1].map(|k| {
                        let level = comes * (1. - u[k] / 0.6).max(0.);
                        (z[k] - level).max(deep[k] * (1. - s.wet))
                    });
                    arms.push(Reach {
                        a: two[0],
                        b: two[1],
                        z: z.map(|z| pool + z),
                        half: u.map(|u| half * (1. + 0.25 * u)),
                        deep,
                        low,
                        bend: [0.; 2],
                        wet: true,
                        gravel: 0.,
                        steep: 0.,
                        step: [0.; 2],
                    });
                }
            };
            let half = 0.5 * s.wide;
            let open = self.world.exposed(g.sphere.centre(id));
            let ridges = if open {
                // The sand goes the same way along a whole coast.
                let coast = g.sphere.cell(g.sphere.centre(id), g.level);
                let way = if hash(noise::of(g.seed ^ 96, coast), 0) & 1 == 0 {
                    1.
                } else {
                    -1.
                };
                let long = reach * (0.55 + 0.25 * luck(1));
                // It turns behind the spit, runs along it and breaks out at its end.
                let line = [
                    (-2.4, 0.),
                    (-1.1, 0.03),
                    (-0.2, 0.12),
                    (0.4, 0.27),
                    (0.7, 0.45),
                    (0.9, 0.65),
                    (1.3, 0.85),
                    (2.4, 1.05),
                    (4.5, 1.2),
                ]
                .map(|(x, y)| there(x * half, y * way * long));
                arm(&line, half, s.deep);
                let wide = (0.9 * half).clamp(9., 40.);
                let off = 2. * half + 0.8 * wide;
                // From the shore on the side where the sand comes from. The tip hooks back.
                let bows = [
                    (0.1 * off, -0.75),
                    (off, -0.05),
                    (1.1 * off, 0.5),
                    (0.85 * off, 0.9),
                ]
                .map(|(x, y)| there(x, y * way * long));
                let ridge = |k: usize, half: [f32; 2]| Ridge {
                    from: bows[k],
                    to: bows[k + 1],
                    half: half.map(|v| v * wide),
                    top: 1.8,
                    sinks: k == 2,
                };
                [
                    ridge(0, [1.6, 1.1]),
                    ridge(1, [1.1, 0.9]),
                    ridge(2, [0.9, 0.7]),
                ]
            } else {
                let two = s.wide > 1.5 * MOUTHS.start;
                let lean = 0.35 + 0.3 * luck(1);
                let other = -(0.35 + 0.3 * luck(2));
                let long = [0.85 + 0.15 * luck(3), 0.65 + 0.2 * luck(4)].map(|v| v * reach);
                let line = |lean: f32, long: f32| {
                    [0f32, 0.25, 0.5, 0.75, 1.]
                        .map(|u| there(long * u - 0.5 * half * (1. - u), long * lean * u * u))
                };
                let a = line(if two { lean } else { 0.3 * lean }, long[0]);
                arm(&a, if two { 0.72 * half } else { half }, s.deep);
                let sand = 0.3 * reach;
                let lobe = |from, to, size: f32, top| Ridge {
                    from,
                    to,
                    half: [size * sand; 2],
                    top,
                    sinks: true,
                };
                let first = lobe(there(-half, 0.), a[4], 1., 0.9);
                if two {
                    let b = line(other, long[1]);
                    arm(&b, 0.6 * half, 0.85 * s.deep);
                    // Shallow between the arms, where the river first dropped its sand.
                    let bar = there(0.55 * reach, 0.1 * reach * (lean + other));
                    [
                        first,
                        lobe(there(-half, 0.), b[4], 0.85, 0.8),
                        lobe(there(0.3 * reach, 0.), bar, 0.7, 0.6),
                    ]
                } else {
                    [first; 3]
                }
            };
            // The front of its sand is as high as the sea is deep there, 60 m at most, and a
            // node may be 1.42 times shorter than the pitch.
            let far = ridges
                .iter()
                .flat_map(|r| [(r.from, r.half[0]), (r.to, r.half[1])])
                .map(|(p, half)| (p[0] - at[0]).hypot(p[1] - at[1]) + 2.5 * half / h)
                .fold(0., f32::max);
            all.push(Mouth {
                pool,
                waves: if open { 1. } else { 0. },
                at,
                reach: (1.42 * far).min(self.edge as f32),
                ridges,
            });
        }
        (all, ends, arms)
    }
}
/// Turn between two pieces of a line over a length of it, in nodes, above zero to the left.
fn curl(a: [f32; 2], b: [f32; 2], c: [f32; 2], over: f32) -> f32 {
    let (u, v) = ([b[0] - a[0], b[1] - a[1]], [c[0] - b[0], c[1] - b[1]]);
    let (l, m) = (u[0].hypot(u[1]), v[0].hypot(v[1]));
    if l * m < 1e-9 {
        return 0.;
    }
    (u[0] * v[1] - u[1] * v[0]) / (l * m) * over / (0.5 * (l + m))
}

/// The rivers of a tile as they are seen from afar.
pub(crate) struct Course {
    edge: usize,
    web: Web,
    /// What waves reach of the land at each node around it, see [`strand`]. Empty where no
    /// low land lies at a sea.
    strand: Vec<f32>,
}
/// Water of rivers in a square.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Water {
    /// Share of the square that a river narrower than it covers.
    pub share: f32,
    /// Metres to the bank of a wider one, above zero in the water.
    pub within: f32,
    /// Depth of a mean day in the middle, m.
    pub deep: f32,
}
impl Water {
    pub const NONE: Self = Self {
        share: 0.,
        within: -1e4,
        deep: 0.,
    };
    /// Between two levels, whose lines of one river differ a little.
    pub fn mix(self, o: Self, t: f32) -> Self {
        let of = |a: f32, b: f32| a + t * (b - a);
        // Where only one level has it, its depth holds.
        let deep = match (self.deep > 0., o.deep > 0.) {
            (true, true) => of(self.deep, o.deep),
            _ => self.deep.max(o.deep),
        };
        Self {
            share: of(self.share, o.share),
            within: of(self.within, o.within),
            deep,
        }
    }
}
impl Course {
    /// Nodes around a tile that shape what is seen of its rivers. Mouths need the most, and
    /// are left out where they would be a few nodes wide.
    const fn edge(level: u8) -> usize {
        match crate::terrain::fine::LAST - level {
            0 => EDGE,
            1 => 30,
            _ => 10,
        }
    }

    pub fn new(world: &World, (level, face, x, y): tile::Key) -> Self {
        let s = &world.globe.sphere;
        let side = SIDE as i32;
        let edge = Self::edge(level);
        let wide = SIDE + 2 * edge;
        let from = [x, y].map(|t| t * side - edge as i32);
        let n = wide * wide;
        let mut net = Net {
            world,
            level,
            edge,
            wide,
            alone: true,
            flow: vec![
                Flow {
                    to: DEEP,
                    ..Flow::default()
                };
                n
            ],
            mean: vec![0.; n],
            key: vec![None; n],
            turns: vec![Turn(0); n],
        };
        let own = |v: usize| (edge..edge + SIDE).contains(&v);
        let id = |k: usize| Id {
            level,
            face,
            i: from[0] + (k % wide) as i32,
            j: from[1] + (k / wide) as i32,
        };
        // The level above, which every tile was made from, knows what lies around this one.
        let mut last: Option<(tile::Key, Arc<tile::Tile>)> = None;
        let mut above = |id: Id| -> (Id, Flow, f32) {
            let up = Id {
                level: level - 1,
                i: id.i / 2,
                j: id.j / 2,
                ..id
            };
            if up.level == world.globe.level {
                let k = index(up);
                return (up, world.globe.flow(k), world.globe.mean(k));
            }
            let key = (up.level, up.face, up.i / side, up.j / side);
            if last.as_ref().is_none_or(|a| a.0 != key) {
                last = Some((key, world.tile(key.0, key.1, key.2, key.3)));
            }
            let t = &last.as_ref().expect("set just above").1;
            let k = (up.j % side * side + up.i % side) as usize;
            (up, t.flow[k], t.mean[k])
        };
        let mut low = false;
        let mut take = |net: &mut Net, part: [usize; 2]| {
            let span = part.map(|p| [0..edge, edge..edge + SIDE, edge + SIDE..wide][p].clone());
            let mut last: Option<(tile::Key, Arc<tile::Tile>)> = None;
            for k in span[1]
                .clone()
                .flat_map(|y| span[0].clone().map(move |x| y * wide + x))
            {
                let Some((id, turn)) = s.resolve(id(k)) else {
                    continue;
                };
                let key = (level, id.face, id.i / side, id.j / side);
                if last.as_ref().is_none_or(|l| l.0 != key) {
                    last = Some((key, world.tile(key.0, key.1, key.2, key.3)));
                }
                let t = &last.as_ref().expect("set just above").1;
                let m = (id.j % side * side + id.i % side) as usize;
                (net.flow[k], net.mean[k]) = (t.flow[m], t.mean[m]);
                net.flow[k].to = turn_dir(net.flow[k].to, turn.back());
                (net.key[k], net.turns[k]) = (Some(id), turn);
                low |= (0. ..LOW).contains(&(net.mean[k] - net.flow[k].pool));
            }
        };
        take(&mut net, [1, 1]);
        let mouths = level + 1 >= crate::terrain::fine::LAST;
        let pitch_m = pitch(level) as f32;
        let least = SEEN * pitch_m;
        let outside = |v: usize| v.abs_diff(v.clamp(edge, edge + SIDE - 1));
        // Two nodes per parent, plus the channel and the smoothing of
        // its centre line, which is limited by distance from the edge.
        let span_of = |width: f32| 2. + 2. * width / pitch_m;
        for part in (0..9).filter(|&k| k != 4).map(|k| [k % 3, k / 3]) {
            let span = part.map(|p| [0..edge, edge..edge + SIDE, edge + SIDE..wide][p].clone());
            let nodes = || {
                span[1]
                    .clone()
                    .flat_map(|y| span[0].clone().map(move |x| y * wide + x))
            };
            // Only a mouth needs all of its surroundings, see `Net::mouths`.
            let whole = mouths
                && nodes().step_by(2).any(|k| {
                    s.resolve(id(k)).is_some_and(|(c, _)| {
                        let (_, f, z) = above(c);
                        f.to < 8 && z < f.pool + LOW && channel(&f, 0.).wide >= MOUTHS.start
                    })
                });
            if whole {
                take(&mut net, part);
                continue;
            }
            for k in nodes() {
                if let Some((c, turn)) = s.resolve(id(k)) {
                    let (_, f, z) = above(c);
                    // A channel can graze an edge or a corner without
                    // flowing across it. Include its real bends and banks.
                    let away = outside(k % wide).max(outside(k / wide)) as f32;
                    if f.to < 8 && away <= span_of(WIDEST) {
                        let width = channel(&f, 0.).wide;
                        if width >= least && away <= span_of(width) {
                            take(&mut net, part);
                            break;
                        }
                    }
                    (net.mean[k], net.flow[k].pool) = (z, f.pool);
                    (net.key[k], net.turns[k]) = (Some(c), turn);
                }
            }
        }

        // The first piece of each river beyond the border.
        let near = step(wide);
        let ring = (0..n).filter(|&k| own(k % wide) && own(k / wide) && net.border(k) == 0);
        for k in ring.collect::<Vec<_>>() {
            let f = net.flow[k];
            if f.to > SINK || channel(&f, 0.).wide < least {
                continue;
            }
            let beside = |d: usize| (k as isize + near[d]) as usize;
            let unknown = |net: &Net, m: usize| net.flow[m].to == DEEP && net.key[m].is_some();
            let outside = |m: usize| !(own(m % wide) && own(m / wide));
            if f.to < 8 {
                let t = beside(f.to.into());
                if outside(t) && unknown(&net, t) {
                    let z = net.key[t].map_or(f.z, |id| above(id).1.z).min(f.z);
                    net.flow[t] = Flow { z, to: SINK, ..f };
                }
            }
            let fed = (0..8).any(|d| {
                let g = &net.flow[beside(d)];
                usize::from(g.to) == (d + 4) & 7 && g.area > 0.4 * f.area
            });
            let me = net.key[k].map(|id| above(id).0);
            // It comes from the cell above that leads here and has the most water.
            let from = (0..8)
                .filter(|&d| d != usize::from(f.to) && outside(beside(d)))
                .filter(|&d| !fed && unknown(&net, beside(d)))
                .filter_map(|d| {
                    let (up, g, _) = above(net.key[beside(d)]?);
                    // Most of them cross the border the way that the level above has it.
                    let turn = net.turns[beside(d)].back();
                    let same = usize::from(turn_dir(g.to, turn)) == (d + 4) & 7;
                    let leads = g.to < 8 && s.neighbour(up, g.to.into()) == me;
                    (leads && g.area > 0.4 * f.area).then_some((same, g.area, g.z, d))
                })
                .max_by(|a, b| {
                    let area = a.1.total_cmp(&b.1);
                    a.0.cmp(&b.0).then(area).then(b.3.cmp(&a.3))
                });
            if let Some((.., z, d)) = from {
                net.flow[beside(d)] = Flow {
                    z: z.max(f.z),
                    to: (d as u8 + 4) & 7,
                    ..f
                };
            }
        }

        let sea = low && net.mean.iter().zip(&net.flow).any(|(z, f)| *z < f.pool);
        let strand = if sea {
            let h = pitch(level) as f32;
            strand(&inland(&net.mean, |k| net.flow[k].pool, wide, h), h)
        } else {
            Vec::new()
        };
        Self {
            edge,
            web: net.web(&[], least),
            strand,
        }
    }
    fn metric(level: u8, cell: [i32; 2]) -> [f32; 3] {
        let h = pitch(level);
        let [a, b, c] = Metric::cell(level, cell[0], cell[1]);
        [a, 0.5 * c, b].map(|v| (v * h * h) as f32)
    }
    /// The water in a square `wide` metres across, around a place in cells of the level.
    pub fn water(&self, level: u8, [x, y]: [f64; 2], wide: f32) -> Water {
        let (mut all, mut most) = (Water::NONE, 0.);
        let side = SIDE as i32;
        let cell = [x, y].map(|v| (v as i32).clamp(0, (1 << level) - 1));
        let [i, j] = cell.map(|v| (v % side) as usize);
        let close = self.web.close(i, j);
        if close.is_empty() {
            return all;
        }
        let m = Self::metric(level, cell);
        let q = self.at(cell, [x, y]);
        for r in close.iter().map(|&r| &self.web.reaches[r as usize]) {
            let f = r.from(q, m);
            let (d, half) = (f.off.abs(), r.wet_half(f.along));
            if half <= 0. {
                continue;
            }
            let share = ((d + 0.5 * wide).min(half) - (d - 0.5 * wide).max(-half)) / wide;
            // The narrowest that a level has come out of nothing.
            let share = share * smooth(SEEN, 2. * SEEN, 2. * f.half / pitch(level) as f32);
            // From a square's half on it is drawn as water with banks of its own.
            let own = smooth(0.4, 0.6, half / wide);
            // The river that has most of the square gives it its colour.
            if share > most {
                (most, all.deep) = (share, r.low_water(f.along));
            }
            all.share = all.share.max(share.min(1.) * (1. - own));
            // No corner of the picture lies in a narrower one by chance.
            all.within = all.within.max(half - d - (0.5 * wide - half).max(0.) * 2.);
        }
        all
    }
    /// What waves reach of the land there, 0 to 1.
    pub fn strand(&self, level: u8, [x, y]: [f64; 2]) -> f32 {
        if self.strand.is_empty() {
            return 0.;
        }
        let cell = [x, y].map(|v| (v as i32).clamp(0, (1 << level) - 1));
        let q = self.at(cell, [x, y]);
        let (i, j) = (q[0] as usize, q[1] as usize);
        let (u, v) = (q[0] - i as f32, q[1] - j as f32);
        let wide = SIDE + 2 * self.edge;
        let row = |j: usize| {
            let k = j * wide + i;
            self.strand[k] + u * (self.strand[k + 1] - self.strand[k])
        };
        row(j) + v * (row(j + 1) - row(j))
    }
    fn at(&self, cell: [i32; 2], at: [f64; 2]) -> [f32; 2] {
        [0, 1].map(|a| {
            let first = cell[a] / SIDE as i32 * SIDE as i32;
            (at[a] - 0.5 - f64::from(first)) as f32 + self.edge as f32
        })
    }
    /// Height of the bed of the sea with the sand that rivers have brought.
    pub fn raise(&self, level: u8, [x, y]: [f64; 2], z: f32) -> f32 {
        if self.web.mouths.is_empty() {
            return z;
        }
        let cell = [x, y].map(|v| (v as i32).clamp(0, (1 << level) - 1));
        let (m, q) = (Self::metric(level, cell), self.at(cell, [x, y]));
        self.web
            .mouths
            .iter()
            .filter(|mouth| mouth.near(q))
            .fold(z, |z, mouth| mouth.raise(z, q, m).0)
    }
}

/// Height over the sea below which land may be a beach, m.
pub(crate) const LOW: f32 = 5.;
/// Beach that waves build and keep free of plants, m inland from the water.
const STRAND: [f32; 2] = [70., 190.];
/// Metres from each node to the closest that `is` one of a kind. Nodes lie `h` apart in rows
/// of `wide`. Two sweeps with the eight neighbours, exact to 8 %.
fn distance(n: usize, is: impl Fn(usize) -> bool, wide: usize, h: f32) -> Vec<f32> {
    let mut far: Vec<f32> = (0..n).map(|k| if is(k) { 0. } else { f32::MAX }).collect();
    // How many nodes back, how that changes the place in the row, and how far it is.
    let step = [
        (1, -1, h),
        (wide - 1, 1, 1.41 * h),
        (wide, 0, h),
        (wide + 1, -1, 1.41 * h),
    ];
    let inside = |k: usize, by: i32| (0..wide as i32).contains(&((k % wide) as i32 + by));
    for k in 0..n {
        for (by, x, l) in step {
            if k >= by && inside(k, x) {
                far[k] = far[k].min(far[k - by] + l);
            }
        }
    }
    for k in (0..n).rev() {
        for (by, x, l) in step {
            if k + by < n && inside(k, -x) {
                far[k] = far[k].min(far[k + by] + l);
            }
        }
    }
    far
}

/// Metres from each node to the first one under water. `mean` are heights of nodes `h`
/// apart, in rows of `wide`.
pub(crate) fn inland(mean: &[f32], pool: impl Fn(usize) -> f32, wide: usize, h: f32) -> Vec<f32> {
    distance(mean.len(), |k| mean[k] < pool(k), wide, h)
}

/// Metres to the line of the water, from the land and from the water alike, and no more
/// than waves can matter. `land` comes from [`inland`] for the same nodes.
pub(crate) fn coast(
    mean: &[f32],
    pool: impl Fn(usize) -> f32,
    land: &[f32],
    wide: usize,
    h: f32,
) -> Vec<f32> {
    let sea = distance(mean.len(), |k| mean[k] >= pool(k), wide, h);
    // The line lies half a node before the first of the other kind.
    let line = |(a, b): (f32, f32)| (a.max(b) - 0.5 * h).min(STRAND[1]);
    land.iter().copied().zip(sea).map(line).collect()
}

/// What the sea leaves of its `open`ness on land: all of it at the water, and nothing
/// beyond the dunes, however low the land is. `land` comes from [`inland`] for nodes `h`
/// apart.
pub(crate) fn strand(land: &[f32], h: f32) -> Vec<f32> {
    // The line of the water lies half a node before the first dry one. A node wider than
    // the beach has a part of it.
    let part = (0.5 * (STRAND[0] + STRAND[1]) / h).min(1.);
    land.iter()
        .map(|&d| match d {
            0. => 1.,
            d if h < STRAND[0] => 1. - smooth(STRAND[0], STRAND[1], d - 0.5 * h),
            d if d < 1.2 * h => part,
            _ => 0.,
        })
        .collect()
}

impl World {
    /// Whether the waves of a wide sea come to a place, by the share of water within some
    /// 5 km. A straight coast has half of it, open mouths have 0.35 to 0.45 and those in
    /// bays less than 0.2.
    fn exposed(&self, p: V3) -> bool {
        const LEVEL: u8 = 13;
        let s = &self.globe.sphere;
        let c = s.cell(p, LEVEL.max(self.globe.level + 1));
        let side = SIDE as i32;
        let (mut wet, mut all) = (0, 0);
        for k in 0..81 {
            let Some((id, _)) = s.resolve(Id {
                i: c.i + k % 9 - 4,
                j: c.j + k / 9 - 4,
                ..c
            }) else {
                continue;
            };
            let t = self.tile(id.level, id.face, id.i / side, id.j / side);
            let m = (id.j % side * side + id.i % side) as usize;
            all += 1;
            wet += i32::from(t.mean[m] < t.flow[m].pool);
        }
        wet as f32 > 0.3 * all as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A river with this much water in a mean year, m³/s, from land with 0.7 m of runoff.
    fn river(water: f32, fall: f32) -> Size {
        let f = Flow {
            area: water * YEAR / 0.7,
            water: water * YEAR,
            ..Flow::default()
        };
        channel(&f, fall)
    }

    /// Parker et al. (2007) found 72 gravel rivers within a factor of two of their laws, and
    /// their data end at a slope of 0.031.
    #[test]
    fn channels_have_the_width_and_depth_of_real_ones() {
        // The bankfull flow of a river with a mean of 60 m³/s is some 330 m³/s here. With
        // stones of 3 to 10 cm such a river is 55 to 75 m wide and 2.4 m deep in the mean.
        let s = river(60., 0.002);
        assert!((55. ..80.).contains(&s.wide), "{} m", s.wide);
        let mean = s.deep * FLAT as f32 / (FLAT + 1) as f32;
        assert!((2. ..3.).contains(&mean), "{mean} m");
        // Where it falls it is narrower, has stones and steps, and none on a plain.
        let steep = river(60., 0.04);
        assert!(steep.wide < 0.85 * s.wide && steep.steep > 0.5 && steep.gravel == 1.);
        let plain = river(60., 1e-4);
        assert!(plain.gravel < 0.05 && plain.steep == 0.);
    }

    /// Water at the end of a row was beside the start of the next one.
    #[test]
    fn no_way_leads_from_one_side_of_a_window_to_the_other() {
        let (wide, h) = (9, 10.);
        for corner in [wide - 1, wide * wide - wide] {
            let far = distance(wide * wide, |k| k == corner, wide, h);
            for (k, d) in far.iter().enumerate() {
                let off = |v: usize, w: usize| v.abs_diff(w) as f32;
                let way = [off(k % wide, corner % wide), off(k / wide, corner / wide)];
                let real = h * way[0].hypot(way[1]);
                assert!((d - real).abs() <= 0.09 * real, "{d} m instead of {real}");
            }
        }
    }

    fn reach(bend: f32, steep: f32) -> Reach {
        Reach {
            a: [0., 0.],
            b: [1., 0.],
            z: [10., 9.],
            half: [30.; 2],
            deep: [3.; 2],
            low: [1.5; 2],
            bend: [bend; 2],
            wet: true,
            gravel: 1.,
            steep,
            step: [steep, 0.7],
        }
    }
    fn bed(r: &Reach, off: f32, n: [f32; 4]) -> f32 {
        let f = Found {
            off,
            along: 0.5,
            half: 30.,
        };
        r.bed(&f, n)
    }

    /// The bed once came out of the water in spots everywhere.
    #[test]
    fn only_bars_and_boulders_stand_out_of_the_water() {
        let noises = |k: u64| std::array::from_fn(|i| 2.4 * unit(hash(k, i as u64)) as f32 - 1.2);
        let water = 0.5;
        let dry =
            |r: &Reach, off: f32| (0..500).filter(|&k| bed(r, off, noises(k)) < water).count();
        for off in [-20., -10., 0., 10., 20.] {
            assert_eq!(dry(&reach(0., 0.), off), 0, "{off} m from the middle");
        }
        // It bends to the left: a bar there, and deep water on the right.
        let bend = reach(1., 0.);
        assert_eq!((dry(&bend, 20.), dry(&bend, -20.)), (500, 0));
        assert!(bed(&bend, -15., [0.; 4]) > 1.1);
        assert!((5..250).contains(&dry(&reach(0., 1.), 0.)));
    }

    #[test]
    fn steep_rivers_go_down_in_steps_and_meet_the_next_piece() {
        let (flat, steep) = (reach(0., 0.), reach(0., 1.));
        for r in [&flat, &steep] {
            assert_eq!([r.top(0.), r.top(1.)], r.z);
        }
        assert_eq!(steep.top(0.6), steep.z[0]);
        assert!((flat.top(0.6) - 9.4).abs() < 1e-5);
    }

    /// One bar of sand in a sheltered place, with a sea 9 m deep.
    #[test]
    fn sand_before_a_mouth_is_land_then_shoal_then_sea() {
        let h = pitch(crate::terrain::fine::LAST) as f32;
        let m = [h * h, 0., h * h];
        let at = [60.; 2];
        let mouth = Mouth {
            pool: 0.,
            at,
            reach: 30.,
            waves: 0.,
            ridges: [Ridge {
                from: at,
                to: [72., 60.],
                half: [90.; 2],
                top: 0.9,
                sinks: true,
            }; 3],
        };
        let z = |x: f32, y: f32| mouth.raise(-9., [60. + x, 60. + y], m);
        assert!(z(4., 0.).0 > 0.5 && z(4., 0.).1 == 1.);
        assert!((-3. ..0.).contains(&z(12., 0.).0), "{:?}", z(12., 0.));
        assert!((-9. ..-1.).contains(&z(4., 6.).0), "{:?}", z(4., 6.));
        assert_eq!(z(4., 12.), (-9., 0.));
        // Nothing sinks, and beyond its reach nothing changes in the deepest sea.
        assert_eq!(mouth.raise(5., [64., 60.], m), (5., 0.));
        assert_eq!(mouth.raise(-70., [60., 60. + 2.5 * 90. / h], m).1, 0.);
        assert!(mouth.near([88., 60.]) && !mouth.near([92., 60.]));
    }

    /// Each tile draws its own rivers from afar. A river still goes on where one ends.
    #[test]
    fn rivers_from_afar_go_on_beyond_their_tile() {
        let folder = crate::terrain::store::folder();
        let globe = Arc::new(crate::terrain::store::Globe::open(7, 8, &folder).expect("a globe"));
        let world = World::new(globe.clone());
        let level = 12;
        let h = pitch(level) as f32;
        let side = SIDE as i32;
        let mut seen = 0;
        // Wet land away from the edges of a face.
        let tile = |id| {
            let c = globe.sphere.cell(globe.sphere.centre(id), level);
            (c.face, c.i / side, c.j / side)
        };
        let wet = (0..globe.len())
            .map(|k| (hash(9, k as u64) % globe.len() as u64) as usize)
            .filter(|&k| globe.mean(k) > 100. && globe.flow(k).water > 3e9)
            .map(|k| (id_of(globe.level, k), globe.flow(k).to))
            .filter(|&(id, _)| (1..30).contains(&tile(id).1));
        let mut land: Vec<_> = wet.clone().take(4).map(|(id, _)| tile(id)).collect();
        // A wet tile need not have a river at its eastern edge. Also
        // sample where the global drainage actually crosses that edge.
        let crossings = wet.filter_map(|(id, to)| {
            if to >= 8 {
                return None;
            }
            let down = globe.sphere.neighbour(id, usize::from(to))?;
            let (f, x, y) = tile(id);
            (tile(down) == (f, x + 1, y)).then_some((f, x, y))
        });
        land.extend(crossings.take(4));
        // The river just east of this corner touches both tiles.
        let corner = (4, 19, 26);
        if !land.contains(&corner) {
            land.push(corner);
        }
        let tiles = land
            .iter()
            .flat_map(|&(f, x, y)| [(level, f, x, y), (level, f, x + 1, y)]);
        world.ready(tiles, 6);
        for (face, x, y) in land {
            let [a, b] = [x, x + 1].map(|x| Course::new(&world, (level, face, x, y)));
            let border = f64::from((x + 1) * side);
            let along = |c: &Course, x: f64| -> Vec<f32> {
                (0..side * 8)
                    .map(|k| f64::from(y * side) + f64::from(k) / 8. + 0.06)
                    .map(|y| c.water(level, [x, y], h).share)
                    .collect()
            };
            let (p, q) = (along(&a, border - 1e-6), along(&b, border + 1e-6));
            for (p, q) in [(&p, &q), (&q, &p)] {
                for (k, &here) in p.iter().enumerate().filter(|p| *p.1 > 0.06) {
                    // Within a node, and about as wide.
                    let near = &q[k.saturating_sub(8)..(k + 9).min(q.len())];
                    let there = near.iter().fold(0f32, |a, &b| a.max(b));
                    assert!(there > 0.5 * here, "{here} and {there} at {k}");
                    seen += 1;
                }
            }
        }
        assert!(seen > 20, "{seen}");
    }

    /// A line as wide as the river, however large the squares are that show it.
    #[test]
    fn a_river_from_afar_keeps_its_width() {
        let level = crate::terrain::fine::LAST;
        let h = pitch(level);
        // In the middle of a face, where a node is a square of the pitch.
        let first = (1 << (level - 1)) / SIDE as i32 * SIDE as i32;
        let at = EDGE as f32 + 64.;
        let line = Reach {
            a: [EDGE as f32, at],
            b: [EDGE as f32 + 60., at],
            ..reach(0., 0.)
        };
        let half = line.wet_half(0.5);
        let mut first_of = vec![0];
        first_of.extend((1..=SIDE * SIDE).map(|k| k as u32));
        let course = Course {
            edge: EDGE,
            web: Web {
                reaches: vec![line],
                mouths: Vec::new(),
                first: first_of,
                close: vec![0; SIDE * SIDE],
            },
            strand: Vec::new(),
        };
        for wide in [150f32, 300., 600.] {
            // Metres of water on a way across it.
            let sum: f32 = (-900..900)
                .map(|k| {
                    let y = f64::from(first) + 64.5 + f64::from(k) / h;
                    let x = f64::from(first) + 30.;
                    course.water(level, [x, y], wide).share
                })
                .sum();
            assert!((sum / (2. * half) - 1.).abs() < 0.02, "{sum} m of {half}");
        }
        let wide = |y: f64| {
            let at = [f64::from(first) + 30., f64::from(first) + 64.5 + y / h];
            course.water(level, at, 20.).within
        };
        assert!((wide(0.) - half).abs() < 0.1 && wide(f64::from(half) + 1.) < 0.);
    }
}
