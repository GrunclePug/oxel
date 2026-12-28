//! Foam on the water of a world and the air below it, whoever made it.
//!
//! It lies still in the world, in tiles of cells as wide as those of the ground,
//! and only where there is some. Anybody may add to it, without a limit: a hull, a
//! propeller, a wheel or a breaking wave. From then on it belongs to the water. The
//! current and the eddies that came with it carry it, so it is torn apart where
//! water comes up and gathers in streaks where it goes down. Bubbles on the surface
//! burst within seconds. What one sees a minute later is fine air that still comes up
//! from below.
//!
//! Every step takes the exact decay over its own time, and a tile that hardly moves
//! takes long ones, so an old trail costs next to nothing. Without foam nothing is
//! done.
use oxel_hydro::bubble;
use oxel_systems::{CELL, Froth, GRAVITY, Location};
use rayon::prelude::*;
use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::ops::Range;
use std::sync::Arc;

/// Cells along the side of a tile, and in it.
pub const SIDE: usize = 64;
pub const AREA: usize = SIDE * SIDE;
/// Seconds until bubbles that float on fresh water have lost 1 - 1/e of their area.
/// On salt water it takes half as long again (Monahan and Zietlow 1969, second hand).
pub const LASTS: f64 = 2.54;
/// Air in one closed layer of bubbles over their diameter, packed like balls on a
/// table.
pub const LAYER: f64 = 0.605;
/// The shortest step, s. All others are this times a power of two.
const BEAT: f64 = 1. / 15.;
const LONGEST: u64 = 16;
/// Loss of speed in a turbulence: du/dt = -FADES u²/size. Its energy goes at half
/// its speed cubed over the size of its eddies (Sreenivasan 1998), and three
/// directions share it. What the race of a small propeller moves on the surface is
/// assumed to be half a metre wide.
const FADES: f64 = 0.5 / 3.;
const EDDY: f64 = 0.5;
/// Smaller eddies are this wide at that speed, m and m/s, about as in the race of such
/// a propeller. The largest live longest, so eddies grow while they slow down, with
/// the root of their speed. Then a trail widens with the cube root of its age. That is
/// the wake of a towed body, and one that drives itself widens with the fifth root
/// (Tennekes and Lumley 1972).
const SMALL: [f64; 2] = [0.15, 1.5];
/// Eddies of two sizes carry the foam in the place of all others: cells from one to
/// the next, and how fast they turn at most, 1/s. Others would have to be so many
/// metres wide to carry it as far at the same speed.
const APART: [usize; 2] = [8, 4];
const TURNS: [f64; 2] = [0.8, 2.];
const LIKE: f64 = 0.35;
/// Eddies as slow as these, m/s, take a minute to widen a trail by as much as one sees.
/// They are left out below the first, and all count from the second on.
const COUNT: [f32; 2] = [0.05, 0.1];
/// Speed squared of the eddies below a closed layer of new foam, m²/s²: half of the
/// energy that made it, [`COVERS`], in half a metre of water.
const STIRS: f64 = 0.5 * COVERS * 2. / 3. / (oxel_hydro::WATER_DENSITY * 0.5);
/// What eddies too small for the cells mix, over speed times the width of a cell. By
/// assumption.
const MIXES: f32 = 0.1;
/// A tile with less than this in every cell is gone: layers of foam, and cross
/// section of bubbles over area.
const FAINT: [f32; 2] = [2e-3, 1e-2];
/// Less air than this in a cell, or foam made of it, stays where it is, m.
const DUST: f32 = 1e-8;

/// What a tile holds for each cell, one lane after the other.
/// Layers of bubbles on the surface.
pub const FOAM: usize = 0;
/// Those times how far they have come since they were born, along x and z in m.
pub const CAME: usize = 1;
/// Air below, m, by [`Froth::SIZES`].
pub const AIR: usize = 3;
/// The sum of that times its depth in m² comes next. Then the layers of [`FOAM`] that
/// still lie as they were churned, with single bubbles all over the water between them.
pub const FRESH: usize = 8;
/// Velocity of the surface over that of the current along x and z, m/s.
const SWIRL: usize = 9;
/// What eddies too small for that have of it, along each axis, times itself, m²/s².
const EDDIES: usize = 11;
/// So many lanes go with the water. Those that follow tell a picture how the foam goes on
/// until its next step: how far the water carries it along x and z in a beat, in m, and
/// by how much its layers change in one.
const LANES: usize = 12;
pub const GOES_ON: usize = LANES;
pub const CHANGE: usize = LANES + 2;
const KEPT: usize = LANES + 3;
/// Seconds until all but 1/e of that has drawn together into a net. By assumption.
const SETTLES: f64 = 3.;

/// How often a bubble meets another one of its size in rough water, 1/s, over their share
/// of the volume, the cube root of the power of the eddies and the diameter to the power
/// -2/3: 0.089 π (d + d)² ε^(1/3) (2 d^(2/3))^(1/2) n, with n = 6 φ / (π d³) (Prince and
/// Blanch 1990, as the documentation of OpenFOAM has it).
const MEETS: f64 = 3.02;
/// Share of the meetings after which both have become a part of the next size. In the sea
/// salt keeps bubbles apart. For a lake all of them do, by assumption: with that the white
/// of a wash is gone within some 10 s, and its thin milk within a minute.
const MERGES: f64 = 1.;
/// How often fine bubbles merge into larger ones, 1/s, over their share of the volume
/// and the cube root of the power of the eddies in W/kg.
pub fn merges(diameter: f64) -> f64 {
    MEETS * MERGES * diameter.powf(-2. / 3.)
}

/// What time does to layers of bubbles on the water. One of them loses [`LASTS`] by
/// itself. Those that lie on others touch them on all sides, and on fresh water two that
/// touch soon are one: every layer above the first adds a third of that rate for all of
/// them, by assumption. So a pile of foam sinks to one layer within seconds, however
/// thick it was, and does not lie there like snow.
#[derive(Clone, Copy, Debug)]
pub struct Bursting {
    /// What stays of a single layer, and the root of 1 over that.
    keep: f32,
    grow: f32,
}
impl Bursting {
    pub fn new(dt: f64) -> Self {
        Self {
            keep: (-dt / LASTS).exp() as f32,
            grow: (2. / 3. * dt / LASTS).exp() as f32,
        }
    }
    /// Share of so many layers that is left. This is the exact answer, so it does not
    /// matter in how many steps the time passes.
    #[inline(always)]
    pub fn left(&self, layers: f32) -> f32 {
        let n = layers.max(1.);
        // With u = 1 / n the pile follows u' = (2 u + 1) / (3 LASTS), until u is 1.
        let piled = 1. / (self.grow + 0.5 * n * (self.grow - 1.));
        // The growth that takes. Its power of 3/2 is what a single layer would lose.
        let alone = 3. * n / (2. + n);
        let single = self.keep * alone * alone.sqrt() / n;
        if self.grow < alone { piled } else { single }
    }
}

/// Share of the surface that lies under so many layers of bubbles that fell on it
/// without any order.
pub fn cover(layers: f32) -> f32 {
    1. - (-layers).exp()
}
/// Cross section of all bubbles below over the area, from their air by size.
pub fn milk(air: [f32; 4]) -> f32 {
    air.iter()
        .zip(Froth::SIZES)
        .map(|(a, d)| 1.5 * a / d as f32)
        .sum()
}
/// Splits fine air, of which half a millimetre is the most common size, over the
/// sizes of a [`Froth`]. Breaking water makes many times more bubbles of a smaller
/// size, which hold little air and stay for minutes: the air below a size goes with
/// its power of 2.5 (Deane and Stokes 2002, counted down to 0.2 mm, held below).
pub fn sizes(air: f64) -> [f64; 4] {
    let [_, a, b, c] = Froth::SIZES;
    let below = |x: f64, y: f64| ((x * y).sqrt() / (2. * a)).powf(2.5);
    let (b, c) = (below(a, b), below(b, c));
    [0., air * (1. - b), air * (b - c), air * c]
}

/// Energy that covers a square metre of water with foam, J/m²: breaking waves that
/// lose 1 W/m² cover 0.014 of the sea with foam that lasts 3.85 s (Hwang and Sletten
/// 2008, Monahan and Zietlow 1969).
const COVERS: f64 = 275.;
/// Share of the energy of breaking water that carries air under. It was at least
/// 0.04 to 0.09 (Blenkinsopp 2007).
const SINKS: f64 = 0.065;
/// What breaking water leaves that lost `energy` in J and threw its air this deep, m.
/// Large bubbles are up again at once and count as foam.
pub fn broken(energy: f64, deep: f64) -> Froth {
    broken_under(energy, deep, GRAVITY)
}

/// The same in water where the downward acceleration is `gravity` m/s².
pub fn broken_under(energy: f64, deep: f64, gravity: f64) -> Froth {
    let fine = SINKS * energy / (oxel_hydro::WATER_DENSITY * gravity * deep)
        * bubble::share_below(2. * Froth::SIZES[1]);
    Froth {
        foam: energy / COVERS,
        air: sizes(fine),
        depth: fine * deep,
        ..Froth::default()
    }
}

/// What so much air in m³ leaves on the water where it comes up in bubbles of this
/// diameter in m.
pub fn risen(air: f64, diameter: f64) -> Froth {
    Froth {
        foam: air / (LAYER * diameter),
        ..Froth::default()
    }
}

type Key = (u32, i128, i128);
type Sheet = Vec<f32>;

#[derive(serde::Serialize, serde::Deserialize)]
struct Tile {
    sheet: Arc<Sheet>,
    /// Changes with whatever is in it.
    stamp: u64,
    /// Beats between two steps, and the beat that it has reached.
    every: u64,
    beat: u64,
    /// The beat up to which currents and eddies have carried it, and the fastest of
    /// them in cells a second.
    carried: u64,
    pace: f32,
}
impl Tile {
    fn new(sheet: Arc<Sheet>, stamp: u64, every: u64, beat: u64) -> Self {
        Self {
            sheet,
            stamp,
            every,
            beat,
            carried: beat,
            pace: f32::MAX,
        }
    }
}

/// A tile to draw: the corner of its first cell, and lanes of [`AREA`] cells
/// each, along x first.
#[derive(Clone, Debug)]
pub struct Shown {
    pub corner: Location,
    /// Changes with whatever is in it.
    pub stamp: u64,
    /// The beat up to which the water has carried it, the one up to which it has aged,
    /// and the one it is now, with the part of the next one that is over.
    pub carried: u64,
    pub aged: u64,
    pub now: f64,
    lanes: Arc<Sheet>,
}
impl Shown {
    /// One of [`FOAM`], [`CAME`], [`AIR`], [`FRESH`], [`GOES_ON`] and [`CHANGE`], or of
    /// those that follow them.
    pub fn lane(&self, lane: usize) -> &[f32] {
        &self.lanes[lane * AREA..][..AREA]
    }
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct Foam {
    tiles: BTreeMap<Key, Tile>,
    /// Seconds since the last beat.
    time: f64,
    beat: u64,
    stamp: u64,
    /// Sheets that nobody uses any more.
    #[serde(skip)]
    spare: Vec<Arc<Sheet>>,
    /// Room for one disc after the other: the share of each cell around it, and those that
    /// get some by their tile.
    #[serde(skip)]
    disc: (Vec<f64>, Vec<(Key, usize, f32)>),
}

/// The current at a place along x and z in m/s, and the depth of the water in m.
pub type Water<'a> = dyn Fn(Location) -> [f64; 3] + Sync + 'a;

impl Foam {
    /// Release the working storage as well. A drawing may still have
    /// the last picture, so never reuse one of its stamps.
    pub fn release(&mut self) {
        *self = Self {
            stamp: self.stamp,
            ..Self::default()
        };
    }
    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }
    /// Tiles that hold some.
    pub fn len(&self) -> usize {
        self.tiles.len()
    }
    /// Forgets all of it.
    pub fn clear(&mut self) {
        let old = std::mem::take(&mut self.tiles);
        self.spare.extend(old.into_values().map(|t| t.sheet));
    }
    /// Every tile, for a picture. Nothing is copied: a tile that goes on while
    /// somebody holds its sheet writes into another one.
    pub fn shown(&self) -> impl Iterator<Item = Shown> + '_ {
        self.tiles.iter().map(|(&(chart, x, z), t)| Shown {
            corner: Location {
                chart,
                cell: [x, z].map(|v| v * SIDE as i128),
                local: [0.; 3],
            },
            stamp: t.stamp,
            carried: t.carried,
            aged: t.beat,
            now: self.beat as f64 + self.time / BEAT,
            lanes: t.sheet.clone(),
        })
    }
    /// All that is there: area of the layers of foam in m², and air below in m³.
    pub fn sums(&self) -> [f64; 2] {
        let sum = |from: usize, lanes: usize| {
            let part = |t: &Tile| {
                t.sheet[from * AREA..][..lanes * AREA]
                    .iter()
                    .map(|&v| f64::from(v))
                    .sum::<f64>()
            };
            self.tiles.values().map(part).sum::<f64>() * CELL * CELL
        };
        [sum(FOAM, 1), sum(AIR, 4)]
    }
    /// Layers of foam at a place, and the cross section of the bubbles below.
    pub fn at(&self, at: Location) -> [f32; 2] {
        let (key, i) = split(at.chart, at.cell);
        let look = |t: &Tile| {
            [
                t.sheet[FOAM * AREA + i],
                milk(std::array::from_fn(|k| t.sheet[(AIR + k) * AREA + i])),
            ]
        };
        self.tiles.get(&key).map_or([0.; 2], look)
    }

    /// Adds something evenly over a disc of this radius in m that went from one
    /// place to the other meanwhile. Without a radius the cell gets all in which
    /// `from` lies.
    pub fn add(&mut self, from: Location, to: Location, radius: f64, froth: Froth) {
        let ([cx, cz], a, [ux, uz]) = (froth.came, froth.air, froth.swirl);
        let all: [f32; LANES] = [
            froth.foam,
            cx,
            cz,
            a[0],
            a[1],
            a[2],
            a[3],
            froth.depth,
            froth.foam,
            ux,
            uz,
            STIRS * froth.foam,
        ]
        .map(|v| (v / (CELL * CELL)) as f32);
        if all.iter().any(|v| !v.is_finite()) || all.iter().all(|&v| v == 0.) {
            return;
        }
        if radius <= 0. {
            let (key, i) = split(from.chart, from.cell);
            return self.put(key, [(i, 1.)].into_iter(), &all);
        }
        // In cells from the one that it starts in.
        let r = (radius / CELL).max(0.75);
        let start = [from.local[0], from.local[2]].map(|v| v / CELL - 0.5);
        let way = to.relative_to(from);
        let way = [way[0], way[2]].map(|v| v / CELL);
        let parts = (way[0].hypot(way[1]) / (0.5 * r)).ceil().max(1.);
        let ends = |k: usize| {
            let (a, b) = (start[k], start[k] + way[k]);
            (
                (a.min(b) - r - 1.).floor() as i64,
                (a.max(b) + r + 1.).ceil() as i64,
            )
        };
        let ((x0, x1), (z0, z1)) = (ends(0), ends(1));
        let wide = (x1 - x0 + 1) as usize;
        let (mut shares, mut cells) = std::mem::take(&mut self.disc);
        shares.clear();
        shares.resize(wide * (z1 - z0 + 1) as usize, 0f64);
        for part in 0..parts as usize {
            let on = (part as f64 + 0.5) / parts;
            let [mx, mz] = [0, 1].map(|k| start[k] + way[k] * on);
            let reach = |m: f64| (m - r - 0.5).ceil() as i64..=(m + r + 0.5).floor() as i64;
            // The rim takes the share of the cell that it covers.
            let inside =
                |x: i64, z: i64| (r + 0.5 - (x as f64 - mx).hypot(z as f64 - mz)).clamp(0., 1.);
            let sum: f64 = reach(mz)
                .flat_map(|z| reach(mx).map(move |x| (x, z)))
                .map(|(x, z)| inside(x, z))
                .sum();
            for z in reach(mz) {
                for x in reach(mx) {
                    shares[(z - z0) as usize * wide + (x - x0) as usize] +=
                        inside(x, z) / (sum * parts);
                }
            }
        }
        cells.clear();
        for (n, &share) in shares.iter().enumerate().filter(|(_, s)| **s > 0.) {
            let (x, z) = (x0 + (n % wide) as i64, z0 + (n / wide) as i64);
            let (key, i) = split(
                from.chart,
                [from.cell[0] + i128::from(x), from.cell[1] + i128::from(z)],
            );
            cells.push((key, i, share as f32));
        }
        cells.sort_unstable_by_key(|c| (c.0, c.1));
        for of_one in cells.chunk_by(|a, b| a.0 == b.0) {
            self.put(of_one[0].0, of_one.iter().map(|c| (c.1, c.2)), &all);
        }
        self.disc = (shares, cells);
    }
    fn put(
        &mut self,
        key: Key,
        cells: impl Iterator<Item = (usize, f32)> + Clone,
        lanes: &[f32; LANES],
    ) {
        self.stamp += 1;
        let (stamp, beat) = (self.stamp, self.beat);
        let spare = &mut self.spare;
        let tile = self
            .tiles
            .entry(key)
            .or_insert_with(|| Tile::new(fresh(spare), stamp, 1, beat));
        let sheet = own(&mut tile.sheet, spare);
        // What was here already stands on an older beat.
        let late = (beat - tile.beat) as f64 * BEAT;
        if late > 0. {
            age(&mut sheet[..LANES * AREA], late);
        }
        (tile.stamp, tile.every, tile.beat, tile.pace) = (stamp, 1, beat, f32::MAX);
        for (lane, &v) in lanes.iter().enumerate().filter(|(_, v)| **v != 0.) {
            let lane = &mut sheet[lane * AREA..][..AREA];
            cells.clone().for_each(|(i, share)| lane[i] += share * v);
        }
    }

    /// Lets `dt` seconds pass.
    pub fn follow(&mut self, dt: f64, water: &Water<'_>) {
        if self.tiles.is_empty() {
            (self.time, self.spare) = (0., vec![]);
            return;
        }
        self.time += dt;
        let beats = (self.time / BEAT + 1e-6).floor();
        if beats < 1. {
            return;
        }
        // A beat may count as over a millionth too soon. A picture must not see that.
        self.time = (self.time - beats * BEAT).max(0.);
        self.beat += beats as u64;
        let beat = self.beat;
        let due: Vec<Key> = {
            // On one grid, so that neighbours with equal steps give what the other gets.
            let last = beat - beats as u64;
            self.tiles
                .iter()
                .filter(|(_, t)| beat / t.every > last / t.every)
                .map(|(k, _)| *k)
                .collect()
        };
        let blank: Vec<Arc<Sheet>> = due.iter().map(|_| used(&mut self.spare)).collect();
        let tiles = &self.tiles;
        let done: Vec<(Arc<Sheet>, Report)> = due
            .par_iter()
            .zip(blank)
            .map_init(Vec::new, |work, (key, mut out)| {
                let sheet = Arc::get_mut(&mut out).expect("nobody else has a spare sheet");
                let report = step(tiles, *key, beat, water, work, sheet);
                (out, report)
            })
            .collect();
        let mut woken = vec![];
        for (key, (sheet, report)) in due.into_iter().zip(done) {
            if report.faint {
                let old = self.tiles.remove(&key).expect("it was due");
                self.spare.extend([sheet, old.sheet]);
                continue;
            }
            self.stamp += 1;
            let tile = self.tiles.get_mut(&key).expect("it was due");
            tile.every = match report.haste {
                h if h > 1. => (tile.every / 2).max(1),
                h if h < 0.4 => (tile.every * 2).min(LONGEST),
                _ => tile.every,
            };
            (tile.stamp, tile.beat) = (self.stamp, beat);
            if let Some(pace) = report.pace {
                (tile.carried, tile.pace) = (beat, pace);
            }
            let old = std::mem::replace(&mut tile.sheet, sheet);
            self.spare.push(old);
            let every = tile.every;
            woken.extend(
                near(key)
                    .into_iter()
                    .zip(report.over)
                    .filter(|(_, over)| *over)
                    .map(|(k, _)| (k, every)),
            );
        }
        for (key, every) in woken {
            let (stamp, spare) = (self.stamp, &mut self.spare);
            self.tiles
                .entry(key)
                .or_insert_with(|| Tile::new(fresh(spare), stamp, every, beat));
        }
        self.spare.truncate(self.tiles.len() / 2 + 8);
    }
}

fn split(chart: u32, cell: [i128; 2]) -> (Key, usize) {
    let side = SIDE as i128;
    let [x, z] = cell.map(|c| c.rem_euclid(side) as usize);
    (
        (chart, cell[0].div_euclid(side), cell[1].div_euclid(side)),
        z * SIDE + x,
    )
}
/// A tile and those around it, row by row.
fn near((chart, x, z): Key) -> [Key; 9] {
    std::array::from_fn(|k| (chart, x + (k % 3) as i128 - 1, z + (k / 3) as i128 - 1))
}
/// A sheet that nobody uses, with anything in it.
fn used(spare: &mut Vec<Arc<Sheet>>) -> Arc<Sheet> {
    let free = spare.iter().position(|s| Arc::strong_count(s) == 1);
    free.map_or_else(|| Arc::new(vec![0.; KEPT * AREA]), |i| spare.swap_remove(i))
}
/// An empty sheet.
fn fresh(spare: &mut Vec<Arc<Sheet>>) -> Arc<Sheet> {
    let mut sheet = used(spare);
    Arc::get_mut(&mut sheet)
        .expect("nobody else has it")
        .fill(0.);
    sheet
}
/// The sheet to write to, which is another one while a picture holds this.
fn own<'a>(sheet: &'a mut Arc<Sheet>, spare: &mut Vec<Arc<Sheet>>) -> &'a mut Sheet {
    if Arc::get_mut(sheet).is_none() {
        let mut other = used(spare);
        Arc::get_mut(&mut other)
            .expect("nobody else has it")
            .copy_from_slice(sheet);
        spare.push(std::mem::replace(sheet, other));
    }
    Arc::get_mut(sheet).expect("nobody else has it")
}

/// exp(-x) within a thousandth up to 1, and never below zero.
fn left(x: f32) -> f32 {
    1. / (1. + x * (1. + x * (0.5 + x * (1. / 6. + x * (1. / 24.)))))
}
/// What time alone does to a sheet: fine bubbles meet and merge, air rises out of a layer
/// that the eddies keep mixed and turns into foam, foam bursts, and eddies calm down.
fn age(sheet: &mut [f32], dt: f64) {
    let rise = Froth::SIZES.map(|d| bubble::rise(d) as f32);
    let layers = Froth::SIZES.map(|d| (1. / (LAYER * d)) as f32);
    let (dt, bursts) = (dt as f32, (1. / LASTS) as f32);
    let slows = (FADES / EDDY) as f32 * dt;
    let ends = (FADES / (SMALL[0] * SMALL[1].sqrt())) as f32 * dt;
    let keep = left(dt * bursts);
    let bursting = Bursting::new(f64::from(dt));
    let settles = left(dt * (1. / SETTLES) as f32);
    let mut lanes = sheet.as_chunks_mut::<AREA>().0.iter_mut();
    let [foam, cx, cz, a, b, c, d, depth, fresh, ux, uz, eddies]: [&mut [f32; AREA]; LANES] =
        std::array::from_fn(|_| lanes.next().expect("all lanes"));
    // One short loop after the other, each over all cells, so that a processor can take
    // many at once.
    let (mut all, mut over, mut up) = ([0f32; AREA], [0f32; AREA], [0f32; AREA]);
    for i in 0..AREA {
        all[i] = a[i] + b[i] + c[i] + d[i];
        // The layer is twice as deep as its middle, and never thinner than 5 cm. Less
        // than a bubble in a square kilometre is none.
        let deep = (2. * depth[i]).max(0.05 * all[i]).max(1e-20);
        over[i] = if all[i] < 1e-12 { 0. } else { all[i] / deep };
    }
    // The smallest first, so that no air passes two sizes in one step.
    let meets = Froth::SIZES.map(|d| (merges(d) / EDDY.cbrt()) as f32 * dt);
    for i in 0..AREA {
        // By the share of the water that is air. What they do in water at rest is left out.
        let often = all[i] * over[i] * eddies[i].max(0.).sqrt();
        let [two, one, three] = [
            c[i] * (1. - left(meets[2] * often)),
            b[i] * (1. - left(meets[1] * often)),
            d[i] * (1. - left(meets[3] * often)),
        ];
        (a[i], b[i]) = (a[i] + one, b[i] - one + two);
        (c[i], d[i]) = (c[i] - two + three, d[i] - three);
    }
    for (k, air) in [&mut *a, &mut *b, &mut *c, &mut *d].into_iter().enumerate() {
        for i in 0..AREA {
            let rate = rise[k] * over[i];
            let stays = left(rate * dt);
            // Foam that came up at any moment since then and has not burst.
            let gap = bursts - rate;
            let close = (gap * dt).abs() < 1e-2;
            let part = if close {
                dt * keep
            } else {
                (stays - keep) / if close { 1. } else { gap }
            };
            up[i] += layers[k] * air[i] * rate * part;
            air[i] = if over[i] > 0. { air[i] * stays } else { 0. };
        }
    }
    for i in 0..AREA {
        depth[i] *= (a[i] + b[i] + c[i] + d[i]) / all[i].max(1e-20);
        // As if it were a single layer, and then what a pile loses beyond that. Half of
        // what comes up in a long step lies on the pile while it sinks.
        let single = foam[i] * keep + up[i];
        let sinks = bursting.left(foam[i].max(0.5 * single)) / bursting.keep;
        let stays = keep * sinks;
        foam[i] = single * sinks;
        fresh[i] *= stays * settles;
        (cx[i], cz[i]) = (cx[i] * stays, cz[i] * stays);
        let all = ux[i] * ux[i] + uz[i] * uz[i];
        let slow = 1. / (1. + slows * all.sqrt());
        (ux[i], uz[i]) = (ux[i] * slow, uz[i] * slow);
        // What large eddies lose the small ones get, along all three axes.
        let small = eddies[i] + (1. / 3.) * all * (1. - slow * slow);
        let speed = small.sqrt();
        let less = 1. / (1. + ends * speed * speed.sqrt());
        eddies[i] = small * less * less;
    }
}

/// How a step went.
struct Report {
    /// Which of the tiles around it get something.
    over: [bool; 9],
    /// The step over the longest that would do.
    haste: f32,
    faint: bool,
    /// The fastest current or eddy in cells a second, if they have carried it on.
    pace: Option<f32>,
}
/// Cells around a tile that a step looks at.
const RIM: usize = 2;
const WIDE: usize = SIDE + 2 * RIM;
const PLANE: usize = WIDE * WIDE;
/// Cells that foam may go in one step, and by how much the share of the surface under
/// it may change.
const GOES: f32 = 0.7;
const CHANGES: f32 = 0.05;

/// Moves one tile on by the time since its last step.
fn step(
    tiles: &BTreeMap<Key, Tile>,
    key: Key,
    beat: u64,
    water: &Water<'_>,
    work: &mut Vec<f32>,
    out: &mut [f32],
) -> Report {
    let tile = &tiles[&key];
    let mut report = Report {
        over: [false; 9],
        haste: 0.,
        faint: true,
        pace: None,
    };
    let since = beat - tile.carried;
    // Slow eddies carry it once in a while. Until then only time passes.
    if since >= LONGEST || tile.pace * (since + tile.every) as f32 * BEAT as f32 > GOES {
        let pace = carry(tiles, key, since as f64 * BEAT, beat, water, work, out);
        report.haste = pace * tile.every as f32 * BEAT as f32 / GOES;
        report.pace = Some(pace);
    } else {
        out.copy_from_slice(&tile.sheet);
    }
    let (lanes, change) = out.split_at_mut(CHANGE * AREA);
    change.copy_from_slice(&lanes[..AREA]);
    age(&mut lanes[..LANES * AREA], (beat - tile.beat) as f64 * BEAT);
    let per = 1. / (beat - tile.beat).max(1) as f32;
    for (by, now) in change.iter_mut().zip(&lanes[..AREA]) {
        *by = (now - *by) * per;
    }
    let mut changed = 0f32;
    for (now, before) in out[..AREA].iter().zip(&tile.sheet[..AREA]) {
        changed = changed.max((now - before).abs() * left(now.min(*before)));
    }
    report.haste = report.haste.max(changed / CHANGES);
    let shows = |i: usize| {
        out[i] > FAINT[0] || milk(std::array::from_fn(|k| out[(AIR + k) * AREA + i])) > FAINT[1]
    };
    report.faint = !(0..AREA).any(shows);
    if report.pace.is_some() && !report.faint {
        // Next to a border it may go on beyond it.
        let side = |v: usize| {
            if v < RIM {
                0
            } else {
                1 + usize::from(v >= SIDE - RIM)
            }
        };
        for i in 0..AREA {
            let (x, z) = (side(i % SIDE), side(i / SIDE));
            if z * 3 + x != 4 && shows(i) {
                [z * 3 + 1, 3 + x, z * 3 + x]
                    .into_iter()
                    .for_each(|near| report.over[near] = true);
            }
        }
        report.over[4] = false;
    }
    report
}

/// Carries one tile along for `dt` seconds, first along one axis and then along the
/// other. Gives the fastest speed in cells a second.
fn carry(
    tiles: &BTreeMap<Key, Tile>,
    key: Key,
    dt: f64,
    beat: u64,
    water: &Water<'_>,
    work: &mut Vec<f32>,
    out: &mut [f32],
) -> f32 {
    work.clear();
    work.resize((LANES + 4) * PLANE, 0.);
    let (field, speed) = work.split_at_mut(LANES * PLANE);
    // The tile and what lies around it.
    for (n, key) in near(key).into_iter().enumerate() {
        let Some(tile) = tiles.get(&key) else {
            continue;
        };
        let part = |k: usize| match k {
            0 => (SIDE - RIM..SIDE, 0),
            1 => (0..SIDE, RIM),
            _ => (0..RIM, RIM + SIDE),
        };
        let ((xs, x0), (zs, z0)) = (part(n % 3), part(n / 3));
        for lane in 0..LANES {
            for (row, z) in zs.clone().enumerate() {
                let from = &tile.sheet[lane * AREA + z * SIDE..][xs.clone()];
                field[lane * PLANE + (z0 + row) * WIDE + x0..][..from.len()].copy_from_slice(from);
            }
        }
    }
    // The current, from places a metre apart, and which cells are under water.
    const STEP: usize = 8;
    const NODES: usize = SIDE / STEP + 1;
    let corner = [key.1 * SIDE as i128, key.2 * SIDE as i128];
    let nodes: [[f64; 3]; NODES * NODES] = std::array::from_fn(|n| {
        let [x, z] = [n % NODES, n / NODES].map(|v| (v * STEP) as i128);
        water(Location {
            chart: key.0,
            cell: [corner[0] + x, corner[1] + z],
            local: [0.; 3],
        })
    });
    let between: [(usize, f32); WIDE] = std::array::from_fn(|v| {
        let p = ((v as f32 + 0.5 - RIM as f32) / STEP as f32).clamp(0., NODES as f32 - 1.001);
        (p as usize, p.fract())
    });
    let by = (dt / CELL) as f32;
    for (z, (b, t)) in between.into_iter().enumerate() {
        for k in 0..3 {
            let row: [f32; NODES] = std::array::from_fn(|a| {
                nodes[b * NODES + a][k] as f32 * (1. - t) + nodes[(b + 1) * NODES + a][k] as f32 * t
            });
            for (to, (a, s)) in speed[k * PLANE + z * WIDE..][..WIDE]
                .iter_mut()
                .zip(between)
            {
                *to = row[a] * (1. - s) + row[a + 1] * s;
            }
        }
    }
    let (speed, rest) = speed.split_at_mut(2 * PLANE);
    let (wet, turns) = rest.split_at_mut(PLANE);
    // A shallow sheet can still carry a raft. Only a dry cell stops
    // it here. The picture resolves how much of each bubble can stand
    // above the grains as the last film drains.
    wet.iter_mut()
        .for_each(|w| *w = if *w > 0. { 1. } else { 0. });
    stir(
        key,
        beat as f64 * BEAT,
        &field[EDDIES * PLANE..],
        turns,
        speed,
    );
    speed
        .iter_mut()
        .zip(&field[SWIRL * PLANE..])
        .for_each(|(v, swirl)| *v = (*v + swirl) * by);
    let place = occupied(field);
    let [xs, zs] = &place;
    let rows = |axis: usize| {
        zs.clone()
            .map(move |z| axis * PLANE + z * WIDE + xs.start..axis * PLANE + z * WIDE + xs.end)
    };
    let fast = rows(0)
        .chain(rows(1))
        .flat_map(|row| &speed[row])
        .fold(0f32, |m, v| m.max(v.abs()));
    if fast > 1e-4 {
        let first = (beat & 1) as usize;
        for axis in [first, 1 - first] {
            sweep(field, &speed[axis * PLANE..][..PLANE], wet, axis, &place);
        }
        // How far the foam has come since it was born.
        let (foam, came) = field.split_at_mut(CAME * PLANE);
        for (axis, came) in came
            .as_chunks_mut::<PLANE>()
            .0
            .iter_mut()
            .take(2)
            .enumerate()
        {
            for ((c, f), v) in came.iter_mut().zip(&*foam).zip(&speed[axis * PLANE..]) {
                *c += f * v * CELL as f32;
            }
        }
    }
    for z in 0..SIDE {
        let from = (z + RIM) * WIDE + RIM;
        for lane in 0..LANES {
            let to = &mut out[lane * AREA + z * SIDE..][..SIDE];
            // Foam that the water leaves behind on the shore dries.
            to.iter_mut()
                .zip(&field[lane * PLANE + from..])
                .zip(&wet[from..])
                .for_each(|((to, v), wet)| *to = v * wet);
        }
        // In cells for all of this time.
        let per = (CELL * BEAT / dt) as f32;
        for axis in 0..2 {
            let to = &mut out[(GOES_ON + axis) * AREA + z * SIDE..][..SIDE];
            to.iter_mut()
                .zip(&speed[axis * PLANE + from..])
                .for_each(|(to, v)| *to = v * per);
        }
    }
    fast / dt as f32
}

/// Adds the speed of eddies as far apart as [`APART`], as strong at each cell as those
/// that are there. They are curls of one field, so they gather nothing by themselves.
fn stir(key: Key, time: f64, eddies: &[f32], turns: &mut [f32], speed: &mut [f32]) {
    if eddies.iter().all(|e| *e < COUNT[0] * COUNT[0]) {
        return;
    }
    turns.fill(0.);
    turn::<{ APART[0] }, { SIDE / APART[0] + 5 }>(key, TURNS[0] * time, turns);
    turn::<{ APART[1] }, { SIDE / APART[1] + 5 }>(key, TURNS[1] * time, turns);
    // Slopes of both have a mean square of one, over the cells squared. This makes the
    // speed that of the eddies, over their size and [`LIKE`].
    let most = (SMALL[0] * SMALL[1].sqrt() / LIKE) as f32;
    for (turn, e) in turns.iter_mut().zip(eddies) {
        let fast = e.max(0.).sqrt();
        let counts = ((fast - COUNT[0]) / (COUNT[1] - COUNT[0])).clamp(0., 1.);
        *turn *= most * fast.sqrt() * counts;
    }
    let (along, across) = speed.split_at_mut(PLANE);
    for z in 1..WIDE - 1 {
        for i in z * WIDE + 1..(z + 1) * WIDE - 1 {
            along[i] += 0.5 * (turns[i + WIDE] - turns[i - WIDE]);
            across[i] -= 0.5 * (turns[i + 1] - turns[i - 1]);
        }
    }
}
/// Adds a smooth field around a tile that rises and falls from one node to the next,
/// `EVERY` cells further. Each node does so at its own pace, once in a `time` of TAU at
/// most.
fn turn<const EVERY: usize, const NODES: usize>(key: Key, time: f64, field: &mut [f32]) {
    // Weights of the four nodes around a place, of a cubic spline between all.
    let place: [(usize, [f32; 4]); WIDE] = std::array::from_fn(|v| {
        let p = (v as f32 + 0.5 - RIM as f32) / EVERY as f32 + 2.;
        let (t, u) = (p.fract(), 1. - p.fract());
        (
            p as usize - 1,
            [
                u * u * u,
                4. - 3. * t * t * (2. - t),
                4. - 3. * u * u * (2. - u),
                t * t * t,
            ]
            .map(|w| w / 6.),
        )
    });
    let first = [key.1, key.2].map(|k| k * (SIDE / EVERY) as i128 - 2);
    // Such a spline between numbers with a mean square of a half has slopes with one of
    // 0.16 over the way from node to node squared. Two fields make one together.
    let high = EVERY as f64 / (2. * 0.16f64).sqrt();
    let mut nodes = [[0f32; NODES]; NODES];
    for (b, row) in nodes.iter_mut().enumerate() {
        for (a, node) in row.iter_mut().enumerate() {
            let [x, z] = [first[0] + a as i128, first[1] + b as i128];
            let mut dice = (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
                ^ (z as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
                ^ (u64::from(key.0) << 8)
                ^ EVERY as u64;
            for _ in 0..2 {
                dice = (dice ^ (dice >> 32)).wrapping_mul(0xD6E8_FEB8_6659_FD93);
            }
            let [phase, pace] = [dice & 0xFFFF, dice >> 48].map(|v| v as f64 / 65536.);
            *node = (high * (2. * PI * phase + (2. * pace - 1.) * time).sin()) as f32;
        }
    }
    for (row, (b, down)) in field.as_chunks_mut::<WIDE>().0.iter_mut().zip(&place) {
        let line: [f32; NODES] =
            std::array::from_fn(|a| (0..4).map(|k| down[k] * nodes[b + k][a]).sum());
        for (to, (a, across)) in row.iter_mut().zip(&place) {
            *to += (0..4).map(|k| across[k] * line[a + k]).sum::<f32>();
        }
    }
}

/// The cells along x and z in which something lies, and as many around them as it may
/// reach in a step.
fn occupied(field: &[f32]) -> [Range<usize>; 2] {
    let lane = |k: usize| &field[k * PLANE..][..PLANE];
    // As layers of the smallest bubbles there are, about.
    let foam = lane(FOAM);
    let air: [&[f32]; 4] = std::array::from_fn(|k| lane(AIR + k));
    let (mut across, mut along) = ([0f32; WIDE], [0f32; WIDE]);
    for (z, along) in along.iter_mut().enumerate() {
        let row = z * WIDE..(z + 1) * WIDE;
        let [f, a, b, c, d] = [foam, air[0], air[1], air[2], air[3]].map(|l| &l[row.clone()]);
        for (x, most) in across.iter_mut().enumerate() {
            let some = f[x] * 5e-4 + a[x] + b[x] + c[x] + d[x];
            *most = most.max(some);
            *along = along.max(some);
        }
    }
    [across, along].map(|line| {
        let some = |v: &f32| *v > DUST;
        let ends = line.iter().position(some).zip(line.iter().rposition(some));
        ends.map_or(0..0, |(a, b)| {
            a.saturating_sub(RIM).max(RIM)..(b + 1 + RIM).min(WIDE - RIM)
        })
    })
}
/// Carries every lane along one axis with speeds in cells a step, as far as something
/// lies there. What leaves one cell enters the next.
fn sweep(field: &mut [f32], speed: &[f32], wet: &[f32], axis: usize, [xs, zs]: &[Range<usize>; 2]) {
    let on = [1, WIDE][axis];
    let (x, z) = ([1, 0][axis], [0, 1][axis]);
    // Rows of cells that give something to the next one along this axis or take it, and
    // of those whose slopes count for that.
    let rows = |z0: usize, z1: usize, x0: usize, x1: usize| {
        (z0..z1).map(move |z| z * WIDE + x0..z * WIDE + x1)
    };
    let gives = || rows(zs.start - z, zs.end, xs.start - x, xs.end);
    let mut faces = [0f32; PLANE];
    let mut shares = [[0f32; PLANE]; 4];
    for row in gives() {
        let next = row.start + on..row.end + on;
        let (s0, s1, w0, w1) = (
            &speed[row.clone()],
            &speed[next.clone()],
            &wet[row.clone()],
            &wet[next],
        );
        let [e, f, g, h] = shares.each_mut().map(|s| &mut s[row.clone()]);
        for (i, face) in faces[row].iter_mut().enumerate() {
            let v = (0.5 * (s0[i] + s1[i])).clamp(-0.9, 0.9) * w0[i] * w1[i];
            let (ahead, back, mixes) = (v.max(0.), v.min(0.), MIXES * v.abs());
            *face = v;
            (e[i], f[i]) = (ahead + mixes, back - mixes);
            (g[i], h[i]) = (0.5 * ahead * (1. - v), -0.5 * back * (1. + v));
        }
    }
    let less = |a: f32, b: f32| if a < b { a } else { b };
    let (mut slopes, mut flux) = ([0f32; PLANE], [0f32; PLANE]);
    for (lane, q) in field.as_chunks_mut::<PLANE>().0.iter_mut().enumerate() {
        if q.iter().all(|v| *v == 0.) {
            continue;
        }
        for row in rows(zs.start - z, zs.end + z, xs.start - x, xs.end + x) {
            let (a, b, c) = (
                &q[row.start - on..row.end - on],
                &q[row.clone()],
                &q[row.start + on..row.end + on],
            );
            for (i, slope) in slopes[row].iter_mut().enumerate() {
                let (x, y) = (b[i] - a[i], c[i] - b[i]);
                let least = less(0.5 * (x + y).abs(), 2. * less(x.abs(), y.abs()));
                *slope = if x * y > 0. { least.copysign(x) } else { 0. };
            }
        }
        for row in gives() {
            let next = row.start + on..row.end + on;
            let (b, c, sb, sc) = (
                &q[row.clone()],
                &q[next.clone()],
                &slopes[row.clone()],
                &slopes[next],
            );
            let [e, f, g, h] = shares.each_ref().map(|s| &s[row.clone()]);
            for (i, flux) in flux[row].iter_mut().enumerate() {
                *flux = b[i] * e[i] + c[i] * f[i] + sb[i] * g[i] + sc[i] * h[i];
            }
        }
        // Velocity is no amount: it does not gather where the water does.
        let gathers = if lane >= SWIRL { 1. } else { 0. };
        for row in rows(zs.start, zs.end, xs.start, xs.end) {
            let last = row.start - on..row.end - on;
            let (came, left, v0, v1) = (
                &flux[last.clone()],
                &flux[row.clone()],
                &faces[last],
                &faces[row.clone()],
            );
            for (i, q) in q[row].iter_mut().enumerate() {
                *q += came[i] - left[i] + gathers * *q * (v1[i] - v0[i]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lake(_: Location) -> [f64; 3] {
        [0., 0., 2.]
    }
    /// What a small boat leaves on a metre of its way and a width of 2 m.
    fn wash(dt: f64) -> Froth {
        let area = 2. * 10. * dt;
        let air = sizes(5e-3 * area);
        Froth {
            foam: area,
            air,
            depth: 0.4 * 5e-3 * area,
            ..Froth::default()
        }
    }
    /// Drives 40 m along x at 10 m/s and waits.
    fn trail(rates: &[f64], wait: f64) -> Foam {
        let mut foam = Foam::default();
        let mut time = 0.;
        while time < 4. + wait - 1e-6 {
            let rate = rates[(time * rates.len() as f64 / (4. + wait)) as usize % rates.len()];
            let dt = 1. / rate;
            if time < 4. - 1e-6 {
                let at = |t: f64| Location::default().translated([10. * t, 0., 3.]);
                // Eddies to either side.
                let turn = (5. * time).sin();
                foam.add(
                    at(time),
                    at(time + dt),
                    1.,
                    Froth {
                        swirl: [0., 0.3 * turn * 20. * dt],
                        ..wash(dt)
                    },
                );
            }
            foam.follow(dt, &lake);
            time += dt;
        }
        foam
    }
    #[test]
    fn splits_all_of_the_air() {
        let parts = sizes(1.);
        assert!((parts.iter().sum::<f64>() - 1.).abs() < 1e-12, "{parts:?}");
        assert!(
            parts[1] > 0.9 && parts[2] > 0.04 && parts[3] > 0.005,
            "{parts:?}"
        );
    }
    /// White water behind a boat on a lake is there for some seconds and does not stay.
    #[test]
    fn a_wash_clears_within_a_minute() {
        // Of 80 m² that the boat has washed, by eye: after five seconds it still shows as
        // patches with water between them, after twenty as threads.
        let after = |wait: f64| trail(&[60.], wait).sums()[0];
        let [young, old, last] = [5., 20., 30.].map(after);
        assert!(
            (25. ..60.).contains(&young),
            "{young} m² after five seconds"
        );
        assert!(old < 10., "{old} m² after twenty");
        assert!(last < 5., "{last} m² after half a minute");
    }
    /// Sixty layers, as an engine at work leaves them, and a thin film.
    #[test]
    fn a_pile_of_foam_does_not_outlast_a_layer_for_long() {
        let after = |layers: f32, time: f64, steps: usize| {
            let bursting = Bursting::new(time / steps as f64);
            (0..steps).fold(layers, |n, _| n * bursting.left(n))
        };
        assert!(after(60., 1., 1) > 3., "still closed after a second");
        assert!(cover(after(60., 5., 1)) < 0.5);
        for layers in [0.3, 1., 1.5, 60.] {
            for time in [0.1, 1., 5.] {
                let [one, many] = [1, 40].map(|steps| after(layers, time, steps));
                assert!(
                    (one / many - 1.).abs() < 1e-3,
                    "{layers} layers after {time} s: {one} in one step, {many} in forty"
                );
            }
        }
        let film = after(0.3, 2.54, 1) / 0.3;
        assert!((film - (-1f32).exp()).abs() < 1e-3, "{film}");
    }
    #[test]
    fn merging_keeps_all_of_the_air() {
        let mut sheet = vec![0f32; LANES * AREA];
        let fine = [0., 1e-3, 5e-4, 2e-4];
        for (k, v) in fine.into_iter().enumerate() {
            sheet[(AIR + k) * AREA..][..AREA].fill(v);
        }
        // So deep that next to nothing comes up.
        sheet[(AIR + 4) * AREA..][..AREA].fill(1e3 * fine.iter().sum::<f32>());
        // And so rough that much of it meets all the same.
        sheet[EDDIES * AREA..][..AREA].fill(1e12);
        age(&mut sheet, 1. / 15.);
        let now: f32 = (0..4).map(|k| sheet[(AIR + k) * AREA]).sum();
        assert!((now / fine.iter().sum::<f32>() - 1.).abs() < 1e-3, "{now}");
        assert!(sheet[(AIR + 3) * AREA] < 0.8 * fine[3] && sheet[AIR * AREA] > 0.);
    }
    #[test]
    fn a_trail_is_the_same_at_every_rate() {
        let laid = trail(&[60.], 0.).sums();
        for wait in [0., 5., 10., 40.] {
            let real = trail(&[60.], wait).sums();
            for rates in [&[15.][..], &[30.], &[240.], &[240., 15., 144.]] {
                let other = trail(rates, wait).sums();
                for k in 0..2 {
                    // Bubbles meet more often where there are more of them, so the last
                    // hundredth goes a little sooner or later.
                    let most = (0.03 * real[k]).max(0.01 * laid[k]);
                    assert!(
                        (other[k] - real[k]).abs() < most,
                        "after {wait} s at {rates:?} steps a second: {other:?}, not {real:?}"
                    );
                }
            }
        }
    }
    /// Two propellers a metre apart leave two ropes. They become one ragged strip that
    /// widens as wakes do, with between the fifth and the third root of its age, until its
    /// eddies are too slow to count.
    #[test]
    fn a_trail_widens_and_grows_together() {
        let mut foam = Foam::default();
        for i in 0..400 {
            for z in [-0.5, 0.5] {
                let at = |x: f64| Location::default().translated([0.1 * x, 0., z]);
                let air = sizes(2e-3 * 0.1);
                foam.add(
                    at(f64::from(i)),
                    at(f64::from(i + 1)),
                    0.2,
                    Froth {
                        foam: 0.1,
                        air,
                        depth: 0.8 * 2e-3 * 0.1,
                        ..Froth::default()
                    },
                );
            }
        }
        let look = |foam: &Foam| {
            let mut across = [0f64; 160];
            for (k, sum) in across.iter_mut().enumerate() {
                for x in 40..240 {
                    let at = Location {
                        cell: [x, k as i128 - 80],
                        ..Location::default()
                    };
                    *sum += f64::from(foam.at(at)[1]) / 200.;
                }
            }
            let all: f64 = across.iter().sum();
            let wide = across
                .iter()
                .enumerate()
                .map(|(k, a)| a * ((k as f64 - 79.5) * CELL).powi(2))
                .sum::<f64>()
                / all;
            let middle = across[78..82].iter().sum::<f64>() / 4.;
            (
                wide.sqrt(),
                middle / across.iter().copied().fold(0., f64::max),
            )
        };
        let mut got = vec![];
        for tick in 1..=20 * 60 {
            foam.follow(1. / 60., &lake);
            if [1, 3, 10, 20].contains(&(tick / 60)) && tick % 60 == 0 {
                let (wide, middle) = look(&foam);
                println!(
                    "after {:2} s {wide:.2} m wide, {middle:.2} of it in the middle",
                    tick / 60
                );
                got.push((wide, middle));
            }
        }
        assert!(got[2].1 > 0.7, "still two ropes after 10 s");
        let root = (got[2].0 / got[0].0).ln() / 10f64.ln();
        assert!(
            (0.2..0.34).contains(&root),
            "widens with its age to the power of {root:.2}"
        );
    }
    #[test]
    #[ignore = "a measurement"]
    fn cost() {
        for wait in [0., 2., 10., 30.] {
            let foam = trail(&[60.], wait);
            let mut every: BTreeMap<u64, usize> = BTreeMap::new();
            foam.tiles
                .values()
                .for_each(|t| *every.entry(t.every).or_default() += 1);
            let (mut work, mut out) = (vec![], vec![0.; KEPT * AREA]);
            let mut best = [f64::MAX; 2];
            for key in foam.tiles.keys() {
                for _ in 0..20 {
                    let from = std::time::Instant::now();
                    carry(
                        &foam.tiles,
                        *key,
                        BEAT,
                        foam.beat,
                        &lake,
                        &mut work,
                        &mut out,
                    );
                    best[0] = best[0].min(from.elapsed().as_secs_f64());
                    let from = std::time::Instant::now();
                    age(&mut out[..LANES * AREA], BEAT);
                    best[1] = best[1].min(from.elapsed().as_secs_f64());
                }
            }
            println!(
                "after {wait} s: {:.0} us to carry a tile, {:.0} us for its age, tiles by beats from step to step {every:?}",
                best[0] * 1e6,
                best[1] * 1e6
            );
        }
    }
    /// A picture between two steps carries the foam on by itself. Where the next step puts
    /// it nothing may leap, however long that one waits.
    #[test]
    fn a_picture_goes_on_as_the_next_step_will() {
        for speed in [0.1, 0.4, 1.5] {
            let mut foam = Foam::default();
            let at = Location::default().translated([4.5, 0., 4.5]);
            foam.add(at, at, 1.5, wash(0.1));
            // As the last step left it, and as a picture has it: middle and sum, by tick.
            let mut seen: [Vec<[f64; 2]>; 2] = Default::default();
            for _ in 0..240 {
                foam.follow(1. / 60., &|_| [speed, 0., 2.]);
                for (goes_on, seen) in [0., 1.].into_iter().zip(&mut seen) {
                    let (mut all, mut sum) = (0., 0.);
                    for tile in foam.shown() {
                        let corner = tile.corner.relative_to(at);
                        let [on, age] =
                            [tile.carried, tile.aged].map(|b| goes_on * (tile.now - b as f64));
                        for i in 0..AREA {
                            let [foam, change, goes] =
                                [FOAM, CHANGE, GOES_ON].map(|l| f64::from(tile.lane(l)[i]));
                            let foam = foam + age * change;
                            let x = corner[0] + ((i % SIDE) as f64 + 0.5) * CELL + on * goes;
                            (all, sum) = (all + foam, sum + foam * x);
                        }
                    }
                    seen.push([sum / all, all.ln()]);
                }
            }
            // How much faster or slower it goes from one tick to the next at most. The first
            // step has nothing to go on from.
            let leap = |seen: &[[f64; 2]], k: usize| {
                let by = |w: &[[f64; 2]]| (w[2][k] - 2. * w[1][k] + w[0][k]).abs();
                seen[12..].windows(3).map(by).fold(0., f64::max)
            };
            for (k, what) in ["way", "amount"].into_iter().enumerate() {
                let [stands, goes_on] = seen.each_ref().map(|s| leap(s, k));
                println!("{speed} m/s, {what}: leaps of {stands:.5}, going on {goes_on:.5}");
                assert!(
                    goes_on < 0.3 * stands,
                    "{what} at {speed} m/s leaps by {goes_on}, and by {stands} standing still"
                );
            }
        }
    }
    /// A centimetre is several bubbles deep. Crossing it cannot
    /// clear the whole cell on one side of a gently sloping beach.
    #[test]
    fn foam_floats_on_a_shallow_wash_until_it_drains() {
        let left = |hz: u32, depth: f64| {
            let mut foam = Foam::default();
            let at = Location::new(2., 0., 2.);
            foam.add(
                at,
                at,
                0.5,
                Froth {
                    foam: 0.5,
                    ..Default::default()
                },
            );
            for _ in 0..hz / 3 {
                foam.follow(1. / f64::from(hz), &|_| [0., 0., depth]);
            }
            foam.sums()[0]
        };
        let wide = left(60, 0.011);
        assert!(wide > 0.3);
        for hz in [30, 60, 144] {
            for depth in [0.009, 0.004] {
                let shallow = left(hz, depth);
                assert!(
                    (shallow - wide).abs() < 0.01 * wide,
                    "{hz} Hz at {depth} m, {shallow} m² of foam instead of {wide}"
                );
            }
            assert_eq!(left(hz, 0.), 0.);
        }
    }
    /// A second boat through the same water leaves twice the foam, and nobody the first.
    #[test]
    fn foam_adds_up_and_is_gone_in_the_end() {
        let at = Location::default().translated([1., 0., 1.]);
        let mut foam = Foam::default();
        foam.add(at, at, 1., wash(0.1));
        let [one, _] = foam.at(at);
        foam.add(at, at, 1., wash(0.1));
        assert!((foam.at(at)[0] / one - 2.).abs() < 1e-5);
        for _ in 0..15 * 1200 {
            foam.follow(BEAT, &lake);
        }
        assert!(foam.is_empty(), "{} tiles after 20 minutes", foam.len());
    }
    /// A current carries it over the borders of tiles and loses none of the air
    /// but what comes up.
    #[test]
    fn a_current_takes_it_along() {
        let run = |speed: f64| {
            let mut foam = Foam::default();
            let at = Location::default().translated([8.5, 0., 8.5]);
            // Only air, which brings no eddies.
            foam.add(
                at,
                at,
                1.,
                Froth {
                    foam: 0.,
                    ..wash(0.1)
                },
            );
            // 20 s, and all tiles on the same beat.
            for _ in 0..19 * LONGEST {
                foam.follow(BEAT, &|_| [speed, 0.5 * speed, 2.]);
            }
            let mut middle = [0.; 3];
            for tile in foam.shown() {
                let from = tile.corner.relative_to(at);
                for i in 0..AREA {
                    let m: f64 = (0..4).map(|k| f64::from(tile.lane(AIR + k)[i])).sum();
                    let [x, z] = [i % SIDE, i / SIDE].map(|v| (v as f64 + 0.5) * CELL);
                    middle = [
                        middle[0] + m,
                        middle[1] + m * (from[0] + x),
                        middle[2] + m * (from[2] + z),
                    ];
                }
            }
            (foam.sums(), [middle[1] / middle[0], middle[2] / middle[0]])
        };
        let ((still, _), (moved, [x, z])) = (run(0.), run(0.4));
        assert!(
            (moved[1] / still[1] - 1.).abs() < 0.02,
            "{moved:?} of {still:?}"
        );
        let way = 0.4 * 19. * LONGEST as f64 * BEAT;
        assert!(
            (x - way).abs() < 0.15 && (z - 0.5 * way).abs() < 0.15,
            "went {x:.2} and {z:.2} m, not {way:.2} and half of it"
        );
    }
}
