//! From the last solved level, 19 m, to single cells: channels, gullies,
//! rock, dunes, beaches, soil and water. All of it is a function of the place
//! and of the nodes close to it, so there is nothing to store and no order.
use crate::terrain::cover::{self, Bed, Lie};
use crate::terrain::globe::*;
use crate::terrain::law::{Ground, exp2};
use crate::terrain::noise::{self, floor, floor32, hash, ramp, unit};
use crate::terrain::rivers::{self, EDGE, Found, Net, Web, bank};
use crate::terrain::sphere::*;
use crate::terrain::store::Globe;
use crate::terrain::tile::{SIDE, World};
use crate::terrain::tuning::Covering;
use oxel_ground::Column;
use std::sync::Arc;

/// Level of the nodes.
pub const LAST: u8 = 19;
const WIDE: usize = SIDE + 2 * EDGE;
/// Lengths of small relief, m.
const ROUGH: [f32; 6] = [9.5, 4.8, 2.4, 1.2, 0.6, 0.3];
const OCTAVES: usize = ROUGH.len();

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
    /// Metres to the line of the water, see [`rivers::coast`].
    coast: Vec<f32>,
    /// Share of blown sand, the phases of its large and small dunes, and the
    /// size of the small ones.
    sand: Vec<f32>,
    phase: Vec<[f64; 3]>,
    web: Web,
}

/// Rain in m a year below which the wind can move sand.
const BLOWS: f32 = 0.21;
/// Share of ground that blown sand would cover, were it flat.
pub fn blown(seed: u64, p: V3, rain: f32) -> f64 {
    blown_over(seed, p, rain, 0.)[0]
}
/// The same on four equal parts of a square of `detail` metres. What is smaller than the
/// square becomes a spread between them, or squares would be sand or none by chance.
pub fn blown_over(seed: u64, p: V3, rain: f32, detail: f64) -> [f64; 4] {
    let dry = ramp(BLOWS.into(), 0.13, rain.into());
    if dry == 0. {
        return [0.; 4];
    }
    let size = f64::sqrt((0..4).map(|k| f64::powi(0.55, 2 * k)).sum());
    let large = (0..4).map(|k| {
        let wave = 9e4 * f64::powi(0.5, k);
        (hash(seed, 70) + k as u64, wave, f64::powi(0.55, k) / size)
    });
    let (mut much, mut spread) = (0., 0.);
    for (seed, wave, a) in large.chain([(hash(seed, 71), 1.4e3, 0.25)]) {
        let seen = ramp(1., 2.5, wave / detail);
        if seen > 0. {
            much += seen * a * noise::at(seed, p, wave);
        }
        spread += (1. - seen * seen) * (a * noise::USUAL).powi(2);
    }
    // The middles of four equal parts of a normal spread, as wide as the whole.
    [-1.36, 0.38, -0.38, 1.36].map(|n| ramp(0.05, 0.4, much + n * spread.sqrt()) * dry)
}

/// Share of blown sand that stays on a slope, both near and far.
pub(crate) fn retained(slope: f32) -> f32 {
    1. - smooth(0.03, 0.09, slope)
}

/// Mean depth of the dunes there, m, see `Patch::spot`.
pub fn dunes(much: f64) -> f64 {
    much * (0.95 + 5.5 * much)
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
pub(crate) fn smooth(a: f32, b: f32, x: f32) -> f32 {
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
    ) -> impl Iterator<Item = crate::terrain::tile::Key> {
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
        let mut last: Option<((u8, i32, i32), Arc<crate::terrain::tile::Tile>)> = None;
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
        self.behind_corners(face, from, &mut mean);
        let h = pitch(LAST) as f32;
        let mid = |k: usize| key[k].map(|id| s.centre(id));

        // Waves reach a place with water some metres deep within a kilometre.
        let (mut open, mut coast) = (vec![0f32; n], vec![0f32; n]);
        if mean.iter().any(|&z| z.abs() < 60.) {
            let cells: Vec<f32> = self.wide(face, from);
            let pool = |k: usize| flow[k].pool;
            let land = rivers::inland(&mean, pool, WIDE, h);
            let strand = rivers::strand(&land, h);
            coast = rivers::coast(&mean, pool, &land, WIDE, h);
            (open.iter_mut().zip(cells).zip(strand)).for_each(|((o, wide), near)| *o = wide * near);
        }
        let (mut sand, mut phase) = (vec![0f32; n], vec![[0f64; 3]; n]);
        if ground.iter().any(|g| g.rain < BLOWS && g.rain > 0.) {
            for k in 0..n {
                let gr = &ground[k];
                let Some(p) = mid(k) else { continue };
                if gr.rain >= BLOWS || mean[k] < 0. {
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
                sand[k] *= retained(slope) * (1. - smooth(4e5, 3e6, flow[k].area));
            }
            for (by, _) in [(1, 0), (WIDE, 0), (1, 1), (WIDE, 1)] {
                let old = sand.clone();
                for k in 3 * by..n - 3 * by {
                    sand[k] = (0..7).map(|c| old[k + c * by - 3 * by]).sum::<f32>() / 7.;
                }
            }
        }

        let net = Net {
            world: self,
            level: LAST,
            edge: EDGE,
            wide: WIDE,
            alone: false,
            flow,
            mean,
            key,
            turns,
        };
        let web = net.web(&sand, 0.);
        let Net { flow, mean, .. } = net;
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
            coast,
            sand,
            phase,
            web,
        }
    }

    /// Three faces meet at a corner of the cube, and nothing lies behind it. The mean of
    /// the cells around it stands there, or the ground would go up to the sea from any
    /// depth.
    fn behind_corners(&self, face: u8, from: [i32; 2], mean: &mut [f32]) {
        let last = (1i32 << LAST) - 1;
        let place = |k: usize| [from[0] + (k % WIDE) as i32, from[1] + (k / WIDE) as i32];
        let out = |[i, j]: [i32; 2]| !(0..=last).contains(&i) && !(0..=last).contains(&j);
        // A window sees one corner at most.
        let Some(at) = (0..mean.len()).map(place).find(|&c| out(c)) else {
            return;
        };
        let [i, j] = at.map(|v| v.clamp(0, last));
        let [a, b] = at.map(|v| if v < 0 { -1 } else { last + 1 });
        let side = SIDE as i32;
        let around = [[i, j], [a, j], [i, b]].map(|[i, j]| {
            let (id, _) = self
                .globe
                .sphere
                .resolve(Id {
                    level: LAST,
                    face,
                    i,
                    j,
                })
                .expect("beside a corner lie cells");
            self.tile(LAST, id.face, id.i / side, id.j / side).mean
                [(id.j % side * side + id.i % side) as usize]
        });
        let middle = around.iter().sum::<f32>() / 3.;
        (0..mean.len())
            .filter(|&k| out(place(k)))
            .for_each(|k| mean[k] = middle);
    }

    /// Openness to waves at a place, as [`Self::wide`] has it for a whole window. From
    /// far away the cells of a coarser `level` say it.
    pub(crate) fn open(&self, p: V3, level: u8) -> f32 {
        let level = level.min(LAST - UP);
        let s = &self.globe.sphere;
        let (face, x, y) = s.locate(p, level);
        let q = [x, y].map(|v| v as f32 - 0.5);
        let (i, j) = (floor32(q[0]), floor32(q[1]));
        let (a, b) = (spline(q[0] - i).0, spline(q[1] - j).0);
        let side = SIDE as i32;
        let mut z = 0.;
        let mut last = None;
        for k in 0..16 {
            let id = Id {
                level,
                face,
                i: i as i32 + k % 4 - 1,
                j: j as i32 + k / 4 - 1,
            };
            if let Some((id, _)) = s.resolve(id) {
                // The globe itself has no tiles.
                let mean = if level == self.globe.level {
                    self.globe.mean(index(id))
                } else {
                    let key = (id.face, id.i / side, id.j / side);
                    if last.as_ref().is_none_or(|(k, _)| *k != key) {
                        last = Some((key, self.tile(level, key.0, key.1, key.2)));
                    }
                    let (_, t) = last.as_ref().expect("it was just put there");
                    t.mean[(id.j % side * side + id.i % side) as usize]
                };
                z += a[k as usize % 4] * b[k as usize / 4] * smooth(0., -4., mean);
            }
        }
        smooth(0.08, 0.4, z)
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

/// One node's cell with the random numbers around it. They are drawn when a
/// place first asks for them: near a wheel all are used, far away a few.
pub struct Patch {
    sheet: Arc<Sheet>,
    /// Of the node, in the sheet and on its face.
    at: [usize; 2],
    node: [i32; 2],
    metric: [f32; 3],
    finest: f32,
    /// What covers the land.
    pub rule: Covering,
    ground: Ground,
    /// Not a number where nobody asked yet.
    lattice: Vec<f32>,
    drawn: Vec<u16>,
    /// Anchors of the gullies: direction across them in nodes, phase, size.
    /// Not a number where nobody asked yet.
    comb: [[[f32; 4]; 25]; 2],
    /// What all random numbers of a lattice on this face begin with.
    seeds: [u64; OCTAVES + 2],
    /// Mouths of rivers that shape this cell.
    mouths: Vec<usize>,
    /// Where the place lies in each reach near by.
    found: Vec<Found>,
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
            rule: Covering::default(),
            ground: Ground::default(),
            lattice: vec![f32::NAN; START[OCTAVES]],
            drawn: Vec::new(),
            comb: [[[0.; 4]; 25]; 2],
            mouths: Vec::new(),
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
        f64::from(self.ground.warm) - f64::from(cover::LAPSE) * z.max(0.)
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
        self.mouths.clear();
        let near = (0..s.web.mouths.len()).filter(|&m| s.web.mouths[m].near(at.map(|v| v as f32)));
        self.mouths.extend(near);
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
    /// Rise over run without gullies and small relief.
    pub slope: f32,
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
        let close = s.web.close(self.at[0] - EDGE, self.at[1] - EDGE);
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

        let bare = cover::bare(g, slope, rib, [n[0], n[1]], (g.bed(base) - 1.).max(0.));
        let mut z = base + comb * (0.4 + 0.6 * bare);

        // Waves cut a beach and leave a cliff behind it.
        let open = if base.abs() < 60. && pool == 0. {
            s.blend(&s.open, q[0], q[1]) * (1. - smooth(45., 60., base.abs()))
        } else {
            0.
        };
        let mut strand = Strand {
            beach: BEACH[0],
            ..Strand::default()
        };
        if open > 0. {
            let far = s.blend(&s.coast, q[0], q[1]);
            strand = shore(z, slope, far, open, g, [n[0], n[1], n[3]]);
            z = strand.z;
        }
        // Rivers bring sand to their mouths.
        let (mut silt, mut washed) = (0f32, open);
        for &mouth in &self.mouths {
            let mouth = &s.web.mouths[mouth];
            let part;
            (z, part) = mouth.raise(z, q, m);
            silt = silt.max(part);
            washed = washed.max(part * mouth.waves);
        }
        // Wind heaps dry sand of a beach or a spit around the first grass.
        let (mut hill, mut loose) = (0., 0.);
        let sandy = strand.dunes.max(silt.min(washed));
        if sandy > 0. && z > 0. {
            let line = comes(strand.beach, washed)[1];
            loose = sandy * smooth(line, line + 0.2, z) * (1. - smooth(3.5, 5., z));
            hill = heap([n[0], n[1], n[2]]) * loose;
            z += HEAPS * hill;
        }

        // Dunes of blown sand on flat dry land.
        let mut sand = 0.;
        if g.rain < 0.22 && base > 0. {
            let much = s.blend(&s.sand, q[0], q[1]) * smooth(0., 2., base);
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
        let moved =
            smooth(0.15, 0.45, sand).max(smooth(0.15, 0.45, washed) * (1. - smooth(3., 5., z)));
        let quiet = 1. - 0.85 * moved;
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
        let plain = bare == 0. && open == 0. && sand == 0. && silt == 0.;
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
            .extend(close.iter().map(|&r| s.web.reaches[r as usize].from(q, m)));
        let first = self
            .found
            .iter()
            .map(|f| f.off.abs() - f.half)
            .fold(f32::MAX, f32::min);
        let mut level: Option<f32> = None;
        let mut bed = [0f32; 4];
        let mut near = 0f32;
        let (mut sum, mut total, mut wets, mut wet_total) = (0f32, 0f32, 0f32, 0f32);
        for (&r, f) in close.iter().zip(&self.found) {
            let r = &s.web.reaches[r as usize];
            let out = f.off.abs() - f.half;
            let width = bank(r);
            // Dry gullies follow the ground, rivers keep their own fall.
            let along = |v: [f32; 2]| v[0] + f.along * (v[1] - v[0]);
            let (full, deep) = (r.top(f.along), along(r.deep));
            // Channels fade out below their sea or lake, deep ones in deeper water.
            let fade = smooth(pool - (2. * deep).clamp(0.3, 7.), pool, full);
            if out >= width || fade == 0. {
                continue;
            }
            // Water stands in a channel, not on a dam across lower ground.
            let wet = r.wet && full >= pool && full < z + DAM;
            let (top, deep) = (full.min(if r.wet { z + DAM } else { z }), deep * fade);
            let e = smooth(0., width, out);
            let here = if out < 0. {
                top - deep * r.bed(f, [n[0], n[1], n[2], n[3]])
            } else {
                // Floods leave a low rise of sand along the banks.
                let rim = 0.2 * deep * smooth(0., 0.6 + deep, out);
                (top + rim) * (1. - e) + z * e
            };
            let here = z + fade * (here - z);
            // The next piece of the same brook ends a metre or two away, higher or lower
            // where it falls, and must not count as much.
            let narrow = (6. / f.half.max(0.1)).clamp(3., 20.);
            let beside = (out.max(0.) - first.max(0.)) * 2. * r.steep;
            let closer = (first.min(0.) - out.min(0.)) * narrow - beside;
            let w = (1. - e).powi(8) * exp2(closer.max(-60.));
            sum += w * (here - z);
            total += w;
            near = near.max(1. - e);
            if wet {
                wets += w * (full - along(r.low));
                wet_total += w;
            }
            if out < 0. {
                let bar = r.bar(f).max(0.);
                bed = [
                    bed[0] + w,
                    bed[1] + w * r.gravel,
                    bed[2] + w * deep,
                    bed[3] + w * bar,
                ];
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
        // A sea that has gone long ago leaves land like any other.
        let rule = self.rule;
        let dry = pool == 0. && rule.has_dried(z);
        if dry {
            (level, washed) = (None, 0.);
        }
        let under = level.map_or(0., |l| (l - z).max(0.));
        let waves = if washed > 0. && pool == 0. && bed[0] == 0. {
            // Every wave comes up a little farther in one place than in the next.
            reached(z + 0.05 * (n[0] + n[1]), strand.beach, washed)
        } else {
            0.
        };
        let bed = (bed[0] > 0.).then(|| {
            let [gravel, deep, bar] = [1, 2, 3].map(|k| bed[k] / bed[0]);
            Bed {
                gravel,
                deep,
                bar,
                over: level.map_or(deep, |l| z - l),
            }
        });
        let steeper = rule.steeper(z);
        let bare = if steeper == 1. {
            bare
        } else {
            cover::bare(
                g,
                slope * steeper,
                rib,
                [n[0], n[1]],
                (g.bed(base) - 1.).max(0.),
            )
        };
        let (mut column, rock) = cover::lay(
            g,
            &Lie {
                z,
                slope: slope * steeper,
                bare,
                rib,
                sand,
                open: washed,
                strand: waves,
                stones: strand.stones.max(shells(waves, n[1])),
                loose,
                dune: hill,
                silt,
                bed,
                near,
                level,
                under,
                pool,
                n: [n[0], n[1], n[2]],
                rule,
            },
        );
        if near == 0. {
            column.steepest = f64::from(steepest * steeper.max(rule.steeper(0.)));
        }
        rule.shift(&mut column);
        Spot {
            column,
            rock,
            slope: slope * steeper,
        }
    }
}

/// Ground that waves have worked on.
#[derive(Clone, Copy, Default)]
struct Strand {
    z: f32,
    /// Share of pebbles and cobbles, else sand.
    stones: f32,
    /// Rise over run of the beach.
    beach: f32,
    /// How far this is land where the wind heaps up sand of the beach, 0 to 1.
    dunes: f32,
}
/// Slope of a beach of fine sand, and of one of pebbles (Bascom 1951).
const BEACH: [f32; 2] = [0.02, 0.143];
/// Height of the berm where the highest swash ends, on sand and on pebbles, m. Water runs
/// up a steep beach farther.
const BERM: [f32; 2] = [1.5, 2.6];

/// Height and length of the usual swell in deep water, m, which is 8 s from one wave to the
/// next, and how much higher the last high water stood.
const SWELL: [f32; 3] = [1., 100., 0.4];

/// The first dunes behind a beach are half a metre to two metres high (Hesp 2002), m.
const HEAPS: f32 = 1.1;
/// Height of one of them over [`HEAPS`]. Each lies some 5 to 10 m from the next, with flat
/// sand between them. `n` are the noises of 9.5, 4.8 and 2.4 m.
fn heap(n: [f32; 3]) -> f32 {
    smooth(0.05, 1.1, 0.8 * n[0] + 0.5 * n[1] + 0.2 * n[2])
}
/// Share of shells and pebbles on sand where the waves that came farthest have left them,
/// by [`Column::strand`]. They lie in heaps that `n` tells apart.
fn shells(strand: f32, n: f32) -> f32 {
    0.4 * smooth(0.4, 1., strand) * smooth(1.35, 1.05, strand) * smooth(-0.3, 0.6, n)
}

/// Heights over the sea that waves reach now, and that they reached at the last high water,
/// m. One wave in fifty runs higher than this (Stockdon and others 2006).
fn comes(beach: f32, open: f32) -> [f32; 2] {
    let [high, long, tide] = SWELL;
    let steep = 0.35 * beach * (high * long).sqrt();
    let swash = 0.5 * (high * long * (0.563 * beach * beach + 0.004)).sqrt();
    let now = open * 1.1 * (steep + swash);
    [now, now + open * tide]
}
/// How far waves come up a beach at a height over the sea, see [`Column::strand`].
fn reached(z: f32, beach: f32, open: f32) -> f32 {
    let [now, last] = comes(beach, open);
    let up = if z > last {
        (1. - (z - last) / beach).max(0.)
    } else {
        1. + ((last - z) / (last - now).max(1e-6)).min(1.)
    };
    // Where no waves come there is no line.
    up * smooth(0., 0.1, open)
}

/// So far a river may stand above low ground beside it, between banks of its own sand, m.
const DAM: f32 = 2.5;

/// Metres from the water within which nodes of 19 m do not say how far it is.
const LINE: f32 = 14.;

/// A beach up to its berm, cut into a steeper coast, with a cliff above it and a platform
/// below. Waves take the sand from a steep coast and leave the stones that fall from it, and
/// a flat one is all sand. The water is `far` metres away: height over slope does not say
/// it on a crest, nor on a ledge of the bed. `n` are the noises of 9.5, 4.8 and 1.2 m.
fn shore(z: f32, slope: f32, far: f32, open: f32, g: &Ground, n: [f32; 3]) -> Strand {
    let x = far.max(LINE);
    let mean = z.abs() / x;
    let s = slope.max(mean).max(0.004);
    let stones = smooth(0.12, 0.7, s * g.rock.clamp(0.5, 1.5)) * open;
    let of = |[sand, pebbles]: [f32; 2]| sand + stones * (pebbles - sand);
    let (beach, berm) = (of(BEACH), of(BERM));
    let cut = smooth(1., 1.5, mean / beach) * open;
    if z < 0. {
        let platform = (-beach * x).max(z);
        return Strand {
            z: z + cut * (1. - smooth(40., 100., x)) * (platform - z),
            stones,
            beach,
            dunes: 0.,
        };
    }
    let crest = berm / beach;
    let end = crest + 14.;
    // The berm is highest at its edge and sinks a little towards the land.
    let flat = if x < crest {
        beach * x
    } else {
        berm - 0.25 * smooth(0., 10., x - crest)
    };
    // What fell from the cliff lies at its foot.
    let foot = smooth(0., 0.5, z)
        * smooth(0.35, 0.8, s)
        * smooth(0.55 * end, end, x)
        * (1. - smooth(end, 1.5 * end, x));
    let fallen = foot * open * 1.3 * (0.5 * n[0] + 0.6 * n[1] + 0.5 * n[2]).clamp(0., 1.2);
    // A ridge of blown sand behind a flat beach.
    let ridge = open
        * 2.2
        * (1. - smooth(0.05, 0.12, s))
        * smooth(1.2, 2.4, z)
        * (1. - smooth(2.4, 4.5, z));
    // Farther in no new sand arrives.
    let dunes = open * (1. - smooth(0.1, 0.4, stones)) * (1. - smooth(3. * crest, 4. * crest, x));
    Strand {
        z: z + cut * (1. - smooth(end, 1.6 * end, x)) * (flat - z) + fallen + ridge,
        stones: stones.max(foot * open),
        beach,
        dunes,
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
    ground = mix(ground, [142., 132., 122.], s.rock as f64);
    let [green, dry, moss, litter] = c.turf;
    ground = mix(ground, [96., 118., 62.], green + moss);
    ground = mix(ground, [170., 152., 104.], dry + 0.5 * litter);
    ground = mix(ground, [62., 84., 48.], c.crowns);
    ground = ground.map(|v| v * (1.08 - 0.35 * c.moisture));
    ground = mix(ground, [244., 246., 250.], c.snow_depth / 0.8);
    let deep = c.water_level.map_or(0., |l| (l - c.height).max(0.));
    if deep > 0. {
        ground = mix(ground, [92., 142., 146.], 0.35 + 0.65 * (deep / 2.));
        ground = mix(ground, [34., 78., 104.], deep / 14.);
    }
    ground
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_high_water_leaves_one_line_on_a_beach() {
        for (beach, open) in [(BEACH[0], 1.), (BEACH[1], 1.), (0.05, 0.3)] {
            // From the water up, 1 cm of height at a time.
            let all: Vec<f32> = (0..300)
                .map(|k| reached(0.01 * k as f32, beach, open))
                .collect();
            assert_eq!((all[0], all[299]), (2., 0.));
            assert!(all.windows(2).all(|w| w[1] <= w[0]), "{all:?}");
            let line = all.iter().position(|&s| s <= 1.).unwrap() as f32 * 0.01;
            assert!((0.1..1.8).contains(&line), "the line lies at {line} m");
            // It ends a metre up the beach.
            assert_eq!(reached(line + 1.05 * beach, beach, open), 0.);
        }
        // It fades with the waves.
        assert!(reached(0., 0.05, 1e-3) < 0.01 && reached(0., 0.05, 1e-40) == 0.);
        // Pebbles are steep, and waves run up farther.
        assert!(reached(1., BEACH[1], 1.) > reached(1., BEACH[0], 1.));
    }

    /// Low hills with flat sand between them, and none where waves come.
    #[test]
    fn the_first_dunes_lie_behind_the_berm() {
        let part = |x: f32| shore(3., 0.02, x, 1., &Ground::default(), [0.; 3]).dunes;
        assert!(part(120.) > 0.9 && part(400.) == 0.);
        // Noise is as often below zero as above.
        let all: Vec<f32> = (0..1000)
            .map(|k| [0, 1, 2].map(|c| 2. * unit(hash(k, c)) as f32 - 1.))
            .map(heap)
            .collect();
        let flat = all.iter().filter(|h| **h < 0.05).count();
        let high = all.iter().filter(|h| **h > 0.5).count();
        assert!((400..700).contains(&flat) && high > 80, "{flat} and {high}");
        // Shells lie along one line.
        assert!(shells(1., 1.) > 0.3 && shells(0.2, 1.) == 0. && shells(1.6, 1.) == 0.);
    }

    /// Deserts looked like salt and pepper from orbit: each square was all sand or none.
    #[test]
    fn a_square_from_afar_has_as_much_sand_as_lies_in_it() {
        let (detail, side) = (1e4, 24);
        let (mut miss, mut plain, mut all) = (0., 0., 0.);
        for k in 0..60 {
            let t = k as f64 * 0.1;
            let p = crate::terrain::sphere::unit([t.cos(), t.sin(), 0.3]);
            let real = (0..side * side)
                .map(|n| {
                    let [x, y] = [n % side, n / side]
                        .map(|v| ((v as f64 + 0.5) / side as f64 - 0.5) * detail / RADIUS);
                    // A flat square is near enough at this size.
                    let q = [p[0] - y * p[1], p[1] + y * p[0], p[2] + x];
                    blown(5, crate::terrain::sphere::unit(q), 0.05)
                })
                .sum::<f64>()
                / (side * side) as f64;
            let over = blown_over(5, p, 0.05, detail);
            miss += (over.iter().sum::<f64>() / 4. - real).abs();
            plain += (blown(5, p, 0.05) - real).abs();
            all += real;
        }
        assert!(all > 5., "no sand at all");
        assert!(miss < 0.6 * plain, "off by {miss}, one point by {plain}");
    }
    use crate::terrain::store;

    /// Two sheets know the same nodes along their border, and say the same about the sand
    /// there, also when only one of them reaches into the desert proper.
    #[test]
    fn dunes_do_not_end_at_the_border_of_a_sheet() {
        let globe = Arc::new(Globe::open(7, 8, &store::folder()).expect("a globe"));
        let world = World::new(globe.clone());
        let s = &globe.sphere;
        let side = SIDE as i32;
        // The driest node of a sheet. Rain changes over tens of km.
        let driest = |face: u8, x: i32, y: i32| {
            let far = |at: i32, k: i32| f64::from(at * side + 64 + (k - 2) * 57);
            (0..25)
                .map(|k| s.at(LAST, face, far(x, k % 5), far(y, k / 5)))
                .map(|p| globe.sample(s.locate(p, globe.level)).rain)
                .fold(f32::MAX, f32::min)
        };
        let flat = |k: usize| {
            let id = id_of(globe.level, k);
            let near = (0..8).filter_map(|d| s.neighbour(id, d));
            near.map(|m| (globe.mean(index(m)) - globe.mean(k)).abs())
                .fold(0., f32::max)
                < 120.
        };
        let mut seen = 0;
        for k in (0..globe.len()).map(|k| (hash(5, k as u64) % globe.len() as u64) as usize) {
            if globe.mean(k) < 100. || !(0.17..0.2).contains(&globe.cause(k).rain) || !flat(k) {
                continue;
            }
            // Along a row of sheets until the first that knows no rain below 0.2.
            let at = s.cell(s.centre(id_of(globe.level, k)), LAST);
            let y = at.j / side;
            let Some(x) = (at.i / side + 1..((at.i / side) + 16).min((1 << LAST) / side))
                .find(|&x| driest(at.face, x, y) > 0.2002)
                .filter(|&x| driest(at.face, x - 1, y) < 0.1998)
            else {
                continue;
            };
            let p = s.at(LAST, at.face, f64::from(x * side), f64::from(y * side + 64));
            if blown(globe.seed, p, 0.13) < 0.8 {
                continue;
            }
            for part in PARTS {
                let tiles = [x - 1, x].map(|x| world.parts(part, at.face, x, y));
                world.ready(tiles.into_iter().flatten(), 6);
            }
            let [a, b] = [x - 1, x].map(|x| world.sheet(at.face, x, y));
            // The outermost nodes lack a part of their mean.
            for (i, j) in (20..WIDE - SIDE - 20).flat_map(|i| (20..WIDE - 20).map(move |j| (i, j)))
            {
                let (p, q) = (a.sand[j * WIDE + i + SIDE], b.sand[j * WIDE + i]);
                assert!((p - q).abs() < 1e-4, "{p} and {q} of sand at one node");
                seen += usize::from(p > 0.01);
            }
            if seen > 0 {
                return;
            }
        }
        panic!("no desert with a border");
    }

    /// A crest of 12 m close to the water is as flat as a plain and yet no plain, and a ledge
    /// of the bed is as steep as a coast and yet no coast.
    #[test]
    fn waves_leave_no_needle_on_a_beach_and_no_reef_on_a_ledge() {
        // A tongue of land three nodes wide between two seas.
        const WIDE: usize = 40;
        let mean: Vec<f32> = (0..WIDE * WIDE)
            .map(|k| match (k % WIDE).abs_diff(20) {
                0 => 12.,
                1 => 6.,
                _ => -5.5,
            })
            .collect();
        let land = rivers::inland(&mean, |_| 0., WIDE, 19.);
        let far = rivers::coast(&mean, |_| 0., &land, WIDE, 19.);
        let at = |x: usize| far[20 * WIDE + x];
        let worked = |z, slope, x| shore(z, slope, at(x), 1., &Ground::default(), [0.; 3]).z;
        let crest = worked(12., 0., 20);
        assert!((0.0..3.).contains(&crest), "{crest} m on the beach");
        let ledge = worked(-5.5, 0.2, 28);
        assert!((ledge + 5.5).abs() < 0.01, "{ledge} m on the bed");
    }
}
