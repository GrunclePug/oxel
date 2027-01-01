//! Water in cells around whatever stirs it.
use crate::whitewater::{
    carry::*,
    cells::*,
    foam::{MANY, Sheet},
    leap::Waiting,
    press::Press,
    race::Over,
    shares::{Handed, SQUARES, Shares},
    spinner::cross,
};
use rayon::prelude::*;

pub use oxel_ground::systems::GRAVITY as G;
/// Cells that the fastest water crosses in one step. A flux reaches two cells
/// far, and the water of one is mixed from its neighbours in each direction.
const REACH: f64 = 1.3;
/// Share of a cell's water that one direction may take out of it or press into
/// it in a step. The next direction brings it back, but with nothing left in
/// between there would be nobody to carry the momentum.
const STRETCH: f64 = 0.7;
/// Seconds for which a tile must be calm before it comes to rest.
pub(crate) const CALM: f32 = 0.5;
/// Nothing in the water is faster than the tips of blades, m/s. Where it gets
/// there, the solver has failed.
const FASTEST: f64 = 80.;
/// Water that moves faster than this at the rim of a tile, m/s, wakes the next
/// one, and a tile where nothing is faster than the second is calm. That
/// limit grows by itself every four seconds after something stirred the water
/// last: the current of the pool can carry what is left by then.
const WAKES: f32 = 0.2;
const RESTS: f32 = 0.15;
const AGES: f32 = 4.;

/// What [`Block::spent`] counts apart: how long a step may be, the grids of the
/// pressure, moving, what stirs the water, bubbles, pressure, foam,
/// and looking for what is calm.
pub const PARTS: [&str; 8] = [
    "length", "grids", "move", "stir", "air", "press", "foam", "calm",
];

/// Depth of the bed under the surface at a place, m.
pub type Bed<'a> = dyn Fn(f64, f64) -> f64 + 'a;

/// What went into the water and out of it since the start: impulse over
/// density in m⁴/s and air in m³.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Books {
    pub pushed: [f64; 3],
    pub blown: f64,
    /// Air that came out at the surface.
    pub surfaced: f64,
    /// Air that rough water took in at its surface.
    pub torn: f64,
    /// Impulse along x and z that the bed took, where it stands in the way.
    pub bed: [f64; 2],
    /// Impulse that bodies took which stand in the water.
    pub body: [f64; 3],
    /// Impulse along x and z of the water that flew off.
    pub thrown: [f64; 3],
    /// Times that the solver failed and all water was let go.
    pub faults: u32,
}

/// A block of water from its surface down, made of tiles that come and go. The
/// place of a cell is fixed in the world. Lengths are in metres from an origin
/// that the caller chooses, y up from the surface at rest.
pub struct Block {
    pub cell: f64,
    /// The lowest cell in use.
    pub low: usize,
    pub map: Map,
    pub q: [Vec<Col>; FIELDS],
    out: [Vec<Col>; FIELDS],
    mass: Vec<Col>,
    rest: Vec<Col>,
    flux: [Vec<Col>; 3],
    /// Speed of the surface and its height over rest, of each column.
    pub(crate) lid: Vec<f32>,
    pub height: Vec<f32>,
    /// See [`Sweep::brings`].
    brings: Vec<f32>,
    /// Cells of each column that are bed.
    pub(crate) floor: Vec<u8>,
    /// The lowest cell of each column that a body fills which reaches down from
    /// the surface, [`TALL`] where there is none.
    pub(crate) roof: Vec<u8>,
    /// Air that came up through each column since the foam last took it, m, of
    /// each size, and the power that eddies took from its highest cell, W/kg.
    pub(crate) surfaced: Vec<[f32; 2]>,
    pub rough: Vec<f32>,
    pub foam: Vec<Sheet>,
    pub(crate) foam_out: Vec<Sheet>,
    /// What each tile still keeps of its foam, its air and its height. The rest has
    /// gone to whoever keeps the water outside.
    pub(crate) shares: Vec<Shares>,
    /// The least of [`Shares::stays`] so far, by which its swirl has gone over.
    pub(crate) least: Vec<[f32; 9]>,
    /// Foam that has gone over since the last hand-over.
    pub(crate) handed: Vec<Handed>,
    /// Water with momentum and air that left through the rims, in cells.
    pub spill: Vec<Col>,
    /// What the pressure gave to the faces at the far rims of each tile, those
    /// across x first. That water lies outside.
    pub(crate) leans: Vec<Col>,
    /// See [`Sweep::above`].
    pub(crate) above: Vec<[f32; 2]>,
    /// Momentum along x and z that the bed took from each tile, in cells.
    pub(crate) bed: Vec<[f32; 2]>,
    /// The same for bodies, along all three axes.
    pub(crate) body: Vec<[f32; 3]>,
    /// Water of each tile that is about to fly off.
    pub(crate) leaps: Vec<Waiting>,
    /// Seconds for which each tile has been calm.
    pub(crate) calm: Vec<f32>,
    /// Seconds since something stirred it last.
    pub(crate) since: Vec<f32>,
    pub(crate) press: Press,
    /// What tiles gave up and nobody has taken yet.
    pub(crate) over: Vec<Over>,
    /// Set when tiles came or went.
    changed: bool,
    /// Tiles that the pressure does not know yet, and those whose bed nobody has
    /// read.
    fresh: Vec<u32>,
    raw: Vec<u32>,
    /// Tiles in which a body has moved since the pressure last heard of it.
    moved: Vec<u32>,
    /// Those that have not taken over the speeds at the rims of their neighbours.
    bare: Vec<u32>,
    turn: bool,
    /// Throws that may still leave, see [`crate::whitewater::leap::Leaping`].
    pub(crate) allowed: f64,
    /// Gas that came in this step: cell and share.
    gas: Vec<(u32, u8, f32)>,
    pub books: Books,
    pub steps: u64,
    /// Seconds spent on each of [`PARTS`].
    pub spent: [f64; PARTS.len()],
}

/// Finds the column in the arrays of one counted in cells from the origin. It asks
/// the map only when the tile is another than the last time.
fn finder(map: &Map) -> impl FnMut(i64, i64) -> Option<usize> {
    let side = SIDE as i64;
    let mut last = ([i32::MIN; 2], None);
    move |x, z| {
        let tile = [x.div_euclid(side) as i32, z.div_euclid(side) as i32];
        if tile != last.0 {
            last = (tile, map.find(tile));
        }
        Some(first(last.1?) + (z.rem_euclid(side) * side + x.rem_euclid(side)) as usize)
    }
}

/// Three cells along each axis around a point, with their shares of it, for
/// a field that stands on the lower faces of axis `off`, or in the middle.
#[inline]
fn spread(cell: f64, at: [f64; 3], off: usize) -> ([i64; 3], [[f32; 3]; 3]) {
    let mut base = [0; 3];
    let mut share = [[0.; 3]; 3];
    for k in 0..3 {
        let up = if k == 1 { TALL as f64 } else { 0. };
        let g = at[k] / cell + up - if k == off { 0. } else { 0.5 };
        let n = g.round();
        let t = (g - n) as f32;
        base[k] = n as i64 - 1;
        share[k] = [
            0.5 * (0.5 - t).powi(2),
            0.75 - t * t,
            0.5 * (0.5 + t).powi(2),
        ];
    }
    (base, share)
}

impl Block {
    /// Columns of `tall` cells, 32 or 16.
    pub fn new(cell: f64, tall: usize) -> Self {
        assert!([32, 16].contains(&tall), "a column has 32 or 16 cells");
        let low = TALL - tall;
        let mut block = Self {
            cell,
            low,
            map: Map::new(),
            q: Default::default(),
            out: Default::default(),
            mass: vec![],
            rest: vec![],
            flux: Default::default(),
            lid: vec![],
            height: vec![],
            brings: vec![],
            floor: vec![],
            roof: vec![],
            surfaced: vec![],
            rough: vec![],
            foam: vec![],
            foam_out: vec![],
            shares: vec![],
            least: vec![],
            handed: vec![],
            spill: vec![],
            leans: vec![],
            above: vec![],
            bed: vec![],
            body: vec![],
            leaps: vec![],
            calm: vec![],
            since: vec![],
            press: Press::new(low),
            over: vec![],
            changed: false,
            fresh: vec![],
            raw: vec![],
            moved: vec![],
            bare: vec![],
            turn: false,
            allowed: 0.,
            gas: vec![],
            books: Books::default(),
            steps: 0,
            spent: [0.; PARTS.len()],
        };
        block.fit();
        block
    }
    /// Rounds of the pressure solver in each step.
    pub fn rounds(mut self, rounds: usize) -> Self {
        self.press.rounds = rounds;
        self
    }
    fn fit(&mut self) {
        let n = self.map.len() * ROOM;
        for a in self.q.iter_mut().chain(&mut self.out).chain(&mut self.flux) {
            a.resize(n, Col::ZERO);
        }
        self.mass.resize(n, Col::ONE);
        self.rest.resize(n, Col::ONE);
        self.lid.resize(n, 0.);
        self.height.resize(n, 0.);
        self.brings.resize(n, 1.);
        self.floor.resize(n, 0);
        self.roof.resize(n, TALL as u8);
        self.surfaced.resize(n, [0.; 2]);
        self.rough.resize(n, 0.);
        for f in [&mut self.foam, &mut self.foam_out] {
            f.resize(self.map.len(), [[0.; 4]; MANY]);
        }
        self.shares.resize(self.map.len(), Shares::ALL);
        self.least.resize(self.map.len(), [1.; 9]);
        self.handed
            .resize(self.map.len(), [[0.; 3]; SQUARES * SQUARES]);
        self.calm.resize(self.map.len(), 0.);
        self.since.resize(self.map.len(), 0.);
        self.spill.resize(self.map.len() * SPILL, Col::ZERO);
        self.leans.resize(self.map.len() * RIMS, Col::ZERO);
        self.above.resize(self.map.len(), [0.; 2]);
        self.bed.resize(self.map.len(), [0.; 2]);
        self.body.resize(self.map.len(), [0.; 3]);
        self.leaps.resize(self.map.len(), Waiting::default());
    }
    /// Width of a tile and depth of a column.
    pub fn width(&self) -> f64 {
        self.cell * SIDE as f64
    }
    pub fn depth(&self) -> f64 {
        self.cell * (TALL - self.low) as f64
    }
    pub fn cells(&self) -> usize {
        self.map.live.len() * AREA * (TALL - self.low)
    }
    /// Wakes all tiles that come within `reach` of a place.
    pub fn wake(&mut self, x: f64, z: f64, reach: f64) {
        let tile = |v: f64| (v / self.width()).floor() as i32;
        let (x, z) = (
            [tile(x - reach), tile(x + reach)],
            [tile(z - reach), tile(z + reach)],
        );
        for z in z[0]..=z[1] {
            for x in x[0]..=x[1] {
                self.join([x, z], 0.);
            }
        }
    }
    /// The tile at a place, which comes if there is none. Something stirred it
    /// `since` seconds ago.
    pub(crate) fn join(&mut self, tile: [i32; 2], since: f32) -> u32 {
        if let Some(place) = self.map.find(tile) {
            let own = &mut self.since[place as usize];
            *own = own.min(since);
            if since <= 0. {
                self.least[place as usize] = [1.; 9];
            }
            return place;
        }
        let place = self.add(tile);
        self.since[place as usize] = since;
        place
    }
    pub fn add(&mut self, tile: [i32; 2]) -> u32 {
        if let Some(place) = self.map.find(tile) {
            return place;
        }
        let place = self.map.add(tile);
        self.fit();
        let from = first(place);
        for q in &mut self.q {
            q[from..from + ROOM].fill(Col::ZERO);
        }
        self.lid[from..from + AREA].fill(0.);
        self.height[from..from + AREA].fill(0.);
        self.surfaced[from..from + AREA].fill([0.; 2]);
        self.rough[from..from + AREA].fill(0.);
        self.foam[place as usize] = [[0.; 4]; MANY];
        self.shares[place as usize] = Shares::ALL;
        self.least[place as usize] = [1.; 9];
        self.handed[place as usize] = [[0.; 3]; SQUARES * SQUARES];
        self.calm[place as usize] = 0.;
        self.since[place as usize] = 0.;
        self.spill[place as usize * SPILL..][..SPILL].fill(Col::ZERO);
        self.leans[place as usize * RIMS..][..RIMS].fill(Col::ZERO);
        self.above[place as usize] = [0.; 2];
        self.bed[place as usize] = [0.; 2];
        self.body[place as usize] = [0.; 3];
        self.leaps[place as usize] = Waiting::default();
        self.floor[from..from + AREA].fill(self.low as u8);
        self.roof[from..from + AREA].fill(TALL as u8);
        self.raw.push(place);
        self.bare.push(place);
        self.changed = true;
        place
    }
    /// Water already flows through the faces that new tiles have with others. Until
    /// now it counted as water outside.
    fn take_rims(&mut self) {
        for place in std::mem::take(&mut self.bare) {
            let (from, near) = (first(place), self.map.near[place as usize]);
            let mut over = Over {
                at: self.middle(place),
                ..Over::default()
            };
            for i in 0..SIDE {
                for (k, before, own) in
                    [(0, near[WEST], from + i * SIDE), (2, near[NORTH], from + i)]
                {
                    if before == STILL {
                        continue;
                    }
                    let rim = first(before) + AREA + if k == 0 { i } else { SIDE + i };
                    let speed = std::mem::replace(&mut self.q[k][rim], Col::ZERO);
                    self.q[k][own]
                        .iter_mut()
                        .zip(speed.iter())
                        .for_each(|(q, v)| *q += v);
                    over.impulse[k] -=
                        speed.iter().map(|v| f64::from(*v)).sum::<f64>() * self.cell.powi(3);
                }
            }
            if over.impulse != [0.; 3] {
                self.over.push(over);
            }
        }
    }
    /// The lowest cell of a column whose field `c` can hold anything.
    fn lowest(&self, place: u32, i: usize, c: usize) -> usize {
        let [west, _, north, _] = beside(&self.map.near[place as usize], place, i);
        let own = self.floor[first(place) + i];
        usize::from(match c {
            0 => own.max(self.floor[west]),
            2 => own.max(self.floor[north]),
            _ => own,
        })
    }
    /// Adds to a field at a height or, where that lies in the bed, over it. Where no
    /// water stands the bed takes momentum, and air is out at once.
    fn give(&mut self, c: usize, own: usize, y: usize, lowest: usize, v: f32) {
        if lowest < TALL {
            self.q[c][own][y.max(lowest)] += v;
        } else if c >= AIR {
            self.surfaced[own][c - AIR] += v * self.cell as f32;
        } else if c != 1 {
            self.bed[own / ROOM][c / 2] += v;
        }
    }
    /// Reads the bed under the tiles that came since the last time. Until then the
    /// water there is deep. What has come into them goes on over the bed.
    pub fn dig(&mut self, bed: &Bed<'_>) {
        self.take_rims();
        let raw = std::mem::take(&mut self.raw);
        self.fresh.extend_from_slice(&raw);
        self.changed |= !raw.is_empty();
        for &place in &raw {
            let tile = self.map.at[place as usize];
            for i in 0..AREA {
                let at =
                    |t: i32, i: usize| (f64::from(t) * SIDE as f64 + i as f64 + 0.5) * self.cell;
                let deep = bed(at(tile[0], i % SIDE), at(tile[1], i / SIDE)) / self.cell;
                self.floor[first(place) + i] =
                    (TALL as f64 - deep.round()).clamp(self.low as f64, TALL as f64) as u8;
            }
        }
        for (place, i, c) in raw
            .iter()
            .flat_map(|&p| (0..AREA).flat_map(move |i| [0, 2, AIR, AIR + 1].map(|c| (p, i, c))))
        {
            let (own, lowest) = (first(place) + i, self.lowest(place, i, c));
            let q = &mut self.q[c][own][self.low..lowest];
            let sum = q.iter().sum::<f32>();
            q.fill(0.);
            if sum != 0. {
                self.give(c, own, 0, lowest, sum);
            }
        }
    }
    /// Takes over which columns bodies fill from the surface down. `deep` gets the
    /// corner of a tile and gives the depth of the body in each of its columns, m,
    /// or nothing for a tile without one.
    ///
    /// A body is at rest here even while it moves: the water that it pushes aside
    /// belongs to the waves of whoever moves it, and here is only what something
    /// stirred on top of that, which cannot pass its skin either.
    pub fn cover(&mut self, mut deep: impl FnMut([f64; 2]) -> Option<[f64; AREA]>) {
        /// Cells that a body has to move before a column changes, so that one which
        /// bobs does not open and close cells in every tick.
        const SLACK: f64 = 0.75;
        for &place in &self.map.live {
            let from = first(place);
            let deep = deep(self.map.at[place as usize].map(|v| f64::from(v) * self.width()));
            let mut moved = false;
            for i in 0..AREA {
                let roof = &mut self.roof[from + i];
                if usize::from(*roof) < TALL {
                    (self.lid[from + i], self.height[from + i]) = (0., 0.);
                }
                let cells = deep.map_or(0., |d| d[i].max(0.) / self.cell);
                let was = (TALL - usize::from(*roof)) as f64;
                if deep.is_some() && (cells - was).abs() < SLACK {
                    continue;
                }
                let now = (TALL as f64 - cells.round()).max(self.low as f64) as u8;
                moved |= now != *roof;
                *roof = now;
                if usize::from(now) < TALL {
                    (self.lid[from + i], self.height[from + i]) = (0., 0.);
                }
            }
            if moved {
                self.moved.push(place);
                self.changed = true;
            }
        }
    }
    /// The lowest cell of a column that a body fills, or [`TALL`].
    pub fn roof(&self, column: usize) -> u8 {
        self.roof[column]
    }
    /// The lowest cell of a column that is water.
    pub fn floor(&self, column: usize) -> u8 {
        self.floor[column]
    }
    /// Lets go of tiles, whatever they still hold.
    pub fn drop_tiles(&mut self, places: &[u32]) {
        for &place in places {
            let from = first(place);
            let near = self.map.near[place as usize];
            for i in 0..SIDE {
                for (k, before, own) in
                    [(0, near[WEST], from + i * SIDE), (2, near[NORTH], from + i)]
                {
                    if before != STILL {
                        let rim = first(before) + AREA + if k == 0 { i } else { SIDE + i };
                        self.q[k][rim] = self.q[k][own];
                    }
                }
            }
            self.map.remove(place);
            self.raw.retain(|p| *p != place);
            self.bare.retain(|p| *p != place);
            self.moved.retain(|p| *p != place);
            self.changed = true;
        }
    }
    /// Tells the pressure of tiles that came and went, of their bed, and of bodies.
    fn shape(&mut self) {
        if !std::mem::take(&mut self.changed) {
            return;
        }
        let (map, floor, roof) = (&self.map, &self.floor, &self.roof);
        let mut fresh = std::mem::take(&mut self.fresh);
        fresh.extend_from_slice(&self.raw);
        let moved = std::mem::take(&mut self.moved);
        let shape = |place: u32, [ax, ay, az]: [&mut [f32]; 3], lid: &mut [f32]| {
            let near = &map.near[place as usize];
            for i in 0..AREA {
                // Outside, bed and bodies lie as deep as here.
                let own = [floor[first(place) + i], roof[first(place) + i]];
                let with = |there: usize, tile: u32| {
                    if tile == STILL {
                        own
                    } else {
                        [own[0].max(floor[there]), own[1].min(roof[there])]
                    }
                };
                let [w, e, n, s] = beside(near, place, i);
                let (x, z) = (i % SIDE, i / SIDE);
                let west = with(w, if x > 0 { place } else { near[WEST] });
                let north = with(n, if z > 0 { place } else { near[NORTH] });
                let fill = |face: &mut [f32], column: usize, [from, to]: [u8; 2]| {
                    for (y, open) in face[column * TALL..][..TALL].iter_mut().enumerate() {
                        *open = f32::from(u8::from((from.into()..to.into()).contains(&y)));
                    }
                };
                fill(ax, i, west);
                fill(az, i, north);
                fill(ay, i, [own[0].saturating_add(1), own[1]]);
                if x + 1 == SIDE && near[EAST] == STILL {
                    fill(ax, e - first(place), own);
                }
                if z + 1 == SIDE && near[SOUTH] == STILL {
                    fill(az, s - first(place), own);
                }
                lid[i] = f32::from(u8::from(usize::from(own[1]) == TALL));
            }
        };
        self.press.reshape(map, &fresh, &moved, shape);
    }
    /// Gives impulses to the water, N s over density, each at a point. Its tiles
    /// must be awake. Above the surface and in the bed nothing takes them, and
    /// what was taken in all comes back.
    pub fn push(&mut self, all: &[([f64; 3], [f64; 3])]) -> [f64; 3] {
        const NONE: u32 = u32::MAX;
        let (side, cell) = (SIDE as i64, self.cell);
        // Each reaches two columns far, so into one tile, two or four.
        let reach =
            |v: f64| [-2, 2].map(|by| ((v / cell).floor() as i64 + by).div_euclid(side) as i32);
        let mut ends = [[i32::MAX, i32::MIN]; 2];
        for (at, _) in all {
            for (ends, v) in ends.iter_mut().zip([at[0], at[2]]) {
                let [low, high] = reach(v);
                *ends = [ends[0].min(low), ends[1].max(high)];
            }
        }
        let [[west, east], [north, south]] = ends;
        if west > east {
            return [0.; 3];
        }
        let mut tiles: Vec<(u32, Vec<u32>)> = vec![];
        let mut known = vec![];
        for z in north..=south {
            for x in west..=east {
                known.push(self.map.find([x, z]).map_or(NONE, |place| {
                    tiles.push((place, vec![]));
                    tiles.len() as u32 - 1
                }));
            }
        }
        let wide = (east - west + 1) as usize;
        for (n, (at, _)) in all.iter().enumerate() {
            let ([x0, x1], [z0, z1]) = (reach(at[0]), reach(at[2]));
            for z in z0..=z1 {
                for x in x0..=x1 {
                    if let Some(tile) = tiles
                        .get_mut(known[(z - north) as usize * wide + (x - west) as usize] as usize)
                    {
                        tile.1.push(n as u32);
                    }
                }
            }
        }
        // Each tile takes its shares in the order in which they came, so no thread
        // can change the sum.
        let volume = cell.powi(3);
        let [u, v, w, ..] = &mut self.q;
        let (speeds, map) = (&[u, v, w].map(|q| Shared::new(q)), &self.map);
        let (floor, roof) = (&self.floor, &self.roof);
        let taken: Vec<[f64; 3]> = tiles
            .par_iter()
            .with_max_len(1)
            .map(|(place, list)| {
                let from = first(*place);
                let corner = map.at[*place as usize].map(|v| i64::from(v) * side);
                // SAFETY: `tiles` holds distinct live `place < map.at.len()` values from unique `(x, z)` coordinates, so `[from..from + AREA]` is disjoint across threads and in bounds.
                let speeds = unsafe { speeds.each_ref().map(|q| q.part(from, AREA)) };
                let mut taken = [0.; 3];
                for &n in list {
                    let (at, impulse) = all[n as usize];
                    for k in (0..3).filter(|&k| impulse[k] != 0.) {
                        let (base, share) = spread(cell, at, k);
                        let amount = (impulse[k] / volume) as f32;
                        for (z, wz) in (base[2] - corner[1]..)
                            .zip(share[2])
                            .filter(|(z, _)| (0..side).contains(z))
                        {
                            for (x, wx) in (base[0] - corner[0]..)
                                .zip(share[0])
                                .filter(|(x, _)| (0..side).contains(x))
                            {
                                let i = (z * side + x) as usize;
                                let water = floor[from + i].into()..roof[from + i].into();
                                for (y, wy) in
                                    (base[1]..).zip(share[1]).filter(|(y, _)| water.contains(y))
                                {
                                    let v = amount * wx * wy * wz;
                                    speeds[k][i][y as usize] += v;
                                    taken[k] += f64::from(v) * volume;
                                }
                            }
                        }
                    }
                }
                taken
            })
            .collect();
        let taken: [f64; 3] = std::array::from_fn(|k| taken.iter().map(|t| t[k]).sum());
        self.books.pushed = std::array::from_fn(|k| self.books.pushed[k] + taken[k]);
        taken
    }
    /// Lets gas into the water at a point, m³, as bubbles of one of two sizes.
    pub fn blow(&mut self, at: [f64; 3], size: usize, volume: f64) {
        let (base, share) = spread(self.cell, at, 3);
        let amount = (volume / self.cell.powi(3)) as f32;
        let mut find = finder(&self.map);
        let mut taken = 0.;
        for (dz, wz) in share[2].into_iter().enumerate() {
            for (dx, wx) in share[0].into_iter().enumerate() {
                let Some(i) = find(base[0] + dx as i64, base[2] + dz as i64)
                    .filter(|i| self.floor[*i] < self.roof[*i])
                else {
                    continue;
                };
                taken += f64::from(wx * wz);
                for (dy, wy) in share[1].into_iter().enumerate() {
                    let y = (base[1] + dy as i64)
                        .clamp(self.floor[i].into(), i64::from(self.roof[i]) - 1)
                        as usize;
                    let v = amount * wx * wy * wz;
                    self.q[AIR + size][i][y] += v;
                    self.gas.push((i as u32, y as u8, v));
                }
            }
        }
        self.books.blown += taken * volume;
    }
    /// The same along a way, out of an opening of this radius that looks along
    /// it. Gas that is much for the cells there takes more of them.
    pub fn vent(&mut self, from: [f64; 3], to: [f64; 3], radius: f64, size: usize, volume: f64) {
        let way: [f64; 3] = std::array::from_fn(|k| to[k] - from[k]);
        let long = way.iter().map(|v| v * v).sum::<f64>().sqrt();
        // Half gas and half water at most.
        let cell = self.cell;
        let radius = radius.max((2. * volume / (std::f64::consts::PI * long.max(cell))).sqrt());
        let along = (long / (0.5 * cell)).ceil().max(1.) as usize;
        let ring = (radius / (0.5 * cell)).ceil().max(1.) as usize;
        for reach in [from, to] {
            self.wake(reach[0], reach[2], radius + 2. * cell);
        }
        // Two directions across the way.
        let ahead = if long > 1e-9 {
            way.map(|v| v / long)
        } else {
            [0., 0., 1.]
        };
        let across = if ahead[1].abs() < 0.9 {
            cross(ahead, [0., 1., 0.])
        } else {
            cross(ahead, [1., 0., 0.])
        };
        let norm = across.iter().map(|v| v * v).sum::<f64>().sqrt();
        let across = across.map(|v| v / norm);
        let up = cross(across, ahead);
        let points = ring * ring;
        let each = volume / (along * points) as f64;
        for a in 0..along {
            let t = (a as f64 + 0.5) / along as f64;
            for n in 0..points {
                // Evenly over the disc, like the seeds of a sunflower.
                let r = radius * ((n as f64 + 0.5) / points as f64).sqrt();
                let (sin, cos) = (n as f64 * 2.399_963 + a as f64).sin_cos();
                let at = std::array::from_fn(|k| {
                    from[k] + way[k] * t + r * (cos * across[k] + sin * up[k])
                });
                self.blow(at, size, each);
            }
        }
    }
    /// Velocity of the water at a point.
    pub fn velocity(&self, at: [f64; 3]) -> [f64; 3] {
        let mut find = finder(&self.map);
        std::array::from_fn(|k| {
            let g: [f64; 3] = std::array::from_fn(|j| {
                at[j] / self.cell + if j == 1 { TALL as f64 } else { 0. }
                    - if j == k { 0. } else { 0.5 }
            });
            let base = g.map(f64::floor);
            let t: [f64; 3] = std::array::from_fn(|j| g[j] - base[j]);
            let mut sum = 0.;
            for (dz, wz) in [(0, 1. - t[2]), (1, t[2])] {
                for (dx, wx) in [(0, 1. - t[0]), (1, t[0])] {
                    let Some(i) = find(base[0] as i64 + dx, base[2] as i64 + dz) else {
                        continue;
                    };
                    for (dy, wy) in [(0, 1. - t[1]), (1, t[1])] {
                        let y = (base[1] as i64 + dy).clamp(0, TALL as i64 - 1) as usize;
                        sum += wx * wy * wz * f64::from(self.q[k][i][y]);
                    }
                }
            }
            sum
        })
    }
    /// The fastest water along any axis, m/s.
    pub fn fastest(&self) -> f64 {
        let of = |place: &u32| {
            let from = first(*place);
            let most = |q: &Vec<Col>| {
                q[from..from + AREA]
                    .iter()
                    .flat_map(|c| c.0)
                    .fold(0f32, |a, b| a.max(b.abs()))
            };
            most(&self.q[0]).max(most(&self.q[1])).max(most(&self.q[2]))
        };
        f64::from(self.map.live.par_iter().map(of).reduce(|| 0., f32::max))
    }
    /// The longest step that the flow allows, s, and 0 where a speed is no
    /// number any more.
    fn longest(&self) -> f64 {
        let of = |&place: &u32| {
            let from = first(place);
            let near = &self.map.near[place as usize];
            let (mut fast, mut pull, mut all) = (0f32, 0f32, 0f32);
            for i in 0..AREA {
                let own = from + i;
                let (u, v, w) = (&self.q[0][own], &self.q[1][own], &self.q[2][own]);
                let east = &self.q[0][beside(near, place, i)[1]];
                let mut most = [[0f32; 4]; 2];
                let mut sum = [0f32; 4];
                for y in (self.low..TALL).step_by(4) {
                    for k in 0..4 {
                        sum[k] += u[y + k] + v[y + k] + w[y + k];
                        most[0][k] = most[0][k]
                            .max(u[y + k].abs())
                            .max(v[y + k].abs())
                            .max(w[y + k].abs());
                        most[1][k] = most[1][k].max((east[y + k] - u[y + k]).abs());
                    }
                }
                // The highest cell has no water above that would flow after.
                let (lid, high) = (self.lid[own], v[TALL - 1]);
                let top = (lid - high).abs().max(lid.abs()).max(high.abs());
                let up = (self.low + 1..TALL)
                    .map(|y| (v[y] - v[y - 1]).abs())
                    .fold(top, f32::max);
                fast = most[0].into_iter().fold(fast, f32::max);
                pull = most[1].into_iter().fold(pull.max(up), f32::max);
                all += sum.iter().sum::<f32>();
            }
            if all.is_finite() {
                [fast, pull]
            } else {
                [f32::INFINITY; 2]
            }
        };
        let [fast, pull] = self
            .map
            .live
            .par_iter()
            .with_min_len(least(2_000))
            .map(of)
            .reduce(|| [0.; 2], |a, b| [a[0].max(b[0]), a[1].max(b[1])]);
        self.cell * (REACH / f64::from(fast).max(1e-3)).min(STRETCH / f64::from(pull).max(1e-3))
    }
    /// Moves on by `dt` seconds, in as many steps as the water needs. `stir`
    /// gives what pushes and blows between two shares of that time. Whatever
    /// changes speeds has to go through it: right after it the pressure makes
    /// the flow whole again, and water that moves with a flow that is not whole
    /// piles up in cells.
    pub fn advance(&mut self, dt: f64, mut stir: impl FnMut(&mut Self, f64, f64)) {
        self.take_rims();
        if self.changed {
            // Nothing moves into a body or a bed that has come since the last step.
            self.timed(1, Self::shape);
            self.timed(4, |b| b.lift_air(0.));
        }
        let mut done = 0.;
        while done < 1. - 1e-9 {
            let left = (1. - done) * dt;
            let longest = self.timed(0, |b| b.longest());
            if longest < self.cell / FASTEST {
                self.give_way();
                return;
            }
            let count = (left / longest).ceil().max(1.);
            let share = (1. - done) / count;
            self.step(share * dt, |b| stir(b, done, done + share));
            done += share;
        }
        // The last step may have broken it as well, and foam would carry that on.
        if !self.timed(0, |b| b.sound()) {
            self.give_way();
            return;
        }
        self.timed(6, |b| b.drift(dt));
    }
    /// Counts the time that a part takes.
    fn timed<T>(&mut self, part: usize, job: impl FnOnce(&mut Self) -> T) -> T {
        let begin = std::time::Instant::now();
        let out = job(self);
        self.spent[part] += begin.elapsed().as_secs_f64();
        out
    }
    /// Whether all that foam and thrown water take from it are numbers.
    fn sound(&self) -> bool {
        let speeds = &self.q;
        self.map.live.par_iter().with_min_len(least(500)).all(|&p| {
            let all = first(p)..first(p) + ROOM;
            let own = first(p)..first(p) + AREA;
            let sum = speeds[..3].iter().flat_map(|q| &q[all.clone()]);
            let sum = sum.map(|c| c[TALL - 1]).sum::<f32>()
                + self.height[own.clone()].iter().sum::<f32>()
                + self.surfaced[own].iter().flatten().sum::<f32>();
            sum.is_finite()
        })
    }
    /// Lets go of all water. Its fault stays in the books, and the pool goes on
    /// without it.
    fn give_way(&mut self) {
        self.books.faults += 1;
        let all = self.map.live.clone();
        for &place in &all {
            let from = first(place);
            self.q
                .iter_mut()
                .for_each(|q| q[from..from + ROOM].fill(Col::ZERO));
        }
        self.drop_tiles(&all);
    }
    /// Counts for how long each tile has been calm, and wakes the neighbours of
    /// those that move at their rim. `free` says whether a tile may come, by its
    /// place and the time since the water beside it was stirred.
    pub fn tend(&mut self, dt: f64, free: &dyn Fn([i32; 2], f32) -> bool) {
        self.timed(7, |b| b.look(dt, free));
    }
    fn look(&mut self, dt: f64, free: &dyn Fn([i32; 2], f32) -> bool) {
        let (map, since) = (&self.map, &self.since);
        let look = |&place: &u32| {
            let from = first(place);
            let near = &map.near[place as usize];
            // The strongest motion at each side, and in all.
            let mut most = [0f32; 5];
            for i in 0..AREA {
                let (x, z) = (i % SIDE, i / SIDE);
                let mut moves = self.height[from + i].abs() * 10.;
                for q in &self.q[..3] {
                    moves = q[from + i][self.low..]
                        .iter()
                        .fold(moves, |a, b| a.max(b.abs()));
                }
                // Coarse bubbles stir the water as they rise. Fine ones only drift.
                moves = self.q[AIR][from + i][self.low..]
                    .iter()
                    .fold(moves, |a, b| a.max(b * 40.));
                let at = |k: usize, there: bool| if there { k } else { 4 };
                for k in [
                    at(0, x < 2),
                    at(1, x >= SIDE - 2),
                    at(2, z < 2),
                    at(3, z >= SIDE - 2),
                    4,
                ] {
                    most[k] = most[k].max(moves);
                }
            }
            let mut wake = [false; 4];
            for (k, side) in [WEST, EAST, NORTH, SOUTH].into_iter().enumerate() {
                wake[k] = most[k] > WAKES && near[side] == STILL;
            }
            (most[4] < RESTS * (1. + since[place as usize] / AGES), wake)
        };
        let found: Vec<_> = self
            .map
            .live
            .par_iter()
            .with_min_len(least(4_000))
            .map(look)
            .collect();
        let mut woken = vec![];
        for (&place, (calm, wake)) in self.map.live.iter().zip(found) {
            self.since[place as usize] += dt as f32;
            let still = &mut self.calm[place as usize];
            *still = if calm { *still + dt as f32 } else { 0. };
            let [x, z] = self.map.at[place as usize];
            for (wake, to) in wake
                .into_iter()
                .zip([[x - 1, z], [x + 1, z], [x, z - 1], [x, z + 1]])
            {
                if wake {
                    woken.push((to, self.since[place as usize]));
                }
            }
        }
        for (tile, since) in woken {
            if free(tile, since) && self.map.find(tile).is_none() {
                self.join(tile, since);
            }
        }
    }
    /// One step, whatever its length.
    pub fn step(&mut self, dt: f64, stir: impl FnOnce(&mut Self)) {
        self.timed(2, |b| {
            b.carry(dt);
            b.rims(dt);
        });
        self.timed(3, |b| {
            stir(b);
            b.leap(dt);
            b.take_rims();
        });
        self.timed(1, Self::shape);
        self.timed(4, |b| b.lift_air(dt));
        self.timed(5, |b| b.hold(dt));
        // What tears moves on in every step, so this has to happen in each.
        self.timed(4, |b| b.tear(dt));
        self.steps += 1;
    }
    fn carry(&mut self, dt: f64) {
        let live = &self.map.live;
        let k = (dt / self.cell) as f32;
        let flux = self.flux.each_mut().map(|f| Shared::new(f));
        let (brings, mass) = (&Shared::new(&mut self.brings), &Shared::new(&mut self.mass));
        let (height, q, h, low) = (&self.height, &self.q, self.cell as f32, self.low);
        each(live, 6_000, |place| {
            let from = first(place);
            for (f, v) in flux.iter().zip(q) {
                // SAFETY: each live tile has a distinct `place < map.at.len()`, giving disjoint in-bounds `[from..from + ROOM]` slices of `flux`.
                let f = unsafe { f.part(from, ROOM) };
                for (f, v) in f.iter_mut().zip(&v[from..from + ROOM]) {
                    for y in low..TALL {
                        f[y] = v[y] * k;
                    }
                }
            }
            // Water that comes in from above is no faster than a fall from its own
            // height makes it, or a stream that goes down would feed itself. Where
            // the surface lies below the level at rest, none stands there at all, but
            // up to two cells that is the trough of a wave.
            // SAFETY: distinct `place < map.at.len()` gives disjoint in-bounds `[from..from + AREA]` slices of `brings`.
            for (i, b) in unsafe { brings.part(from, AREA) }.iter_mut().enumerate() {
                let high = height[from + i];
                let trough = (1. + 0.5 * high / h).clamp(0., 1.);
                let fall = (2. * G as f32 * (high.abs() * trough + 0.5 * h)).sqrt();
                let speed = q[..3]
                    .iter()
                    .fold(1e-6, |a: f32, q| a.max(q[from + i][TALL - 1].abs()));
                *b = trough * (fall / speed).min(1.);
            }
            // SAFETY: distinct `place < map.at.len()` gives disjoint in-bounds `[from..from + ROOM]` slices of `mass`.
            unsafe { mass.part(from, ROOM) }.fill(Col::ONE);
        });
        let order = if self.turn {
            [Axis::X, Axis::Z, Axis::Y]
        } else {
            [Axis::Y, Axis::Z, Axis::X]
        };
        self.turn = !self.turn;
        for (i, axis) in order.into_iter().enumerate() {
            let out = self.out.each_mut().map(|o| Shared::new(o));
            let rest = Shared::new(&mut self.rest);
            let spill = Shared::new(&mut self.spill);
            let above = Shared::new(&mut self.above);
            let sweep = Sweep {
                axis,
                last: i == 2,
                low: self.low,
                near: &self.map.near,
                q: &self.q,
                mass: &self.mass,
                flux: &self.flux[axis as usize],
                lid: &self.lid,
                brings: &self.brings,
                out: &out,
                rest: &rest,
                spill: &spill,
                above: &above,
            };
            each(live, 500 * (TALL - self.low), |place| tile(&sweep, place));
            std::mem::swap(&mut self.q, &mut self.out);
            std::mem::swap(&mut self.mass, &mut self.rest);
        }
    }
    /// The faces at the eastern and southern rims belong to no cell, so nothing
    /// has moved them yet. Water that comes in through them was at rest outside.
    /// If it brought the speed of the face instead, a stream would feed itself.
    fn rims(&mut self, dt: f64) {
        let k = (dt / self.cell) as f32;
        for &place in &self.map.live {
            let from = first(place);
            let near = &self.map.near[place as usize];
            for (side, c, rim) in [(EAST, 0, AREA), (SOUTH, 2, AREA + SIDE)] {
                if near[side] != STILL {
                    continue;
                }
                for i in 0..SIDE {
                    let last = if side == EAST {
                        i * SIDE + SIDE - 1
                    } else {
                        AREA - SIDE + i
                    };
                    let inside = self.q[c][from + last];
                    for (own, inside) in self.q[c][from + rim + i].iter_mut().zip(inside.0) {
                        let share = own.abs() * k;
                        let before = if *own > 0. { inside } else { 0. };
                        *own = (*own + share * before) / (1. + share);
                    }
                }
            }
        }
    }
    /// Makes room for the gas, holds the water together and moves the surface.
    /// Nothing may still pass a closed face, see [`Self::lift_air`].
    fn hold(&mut self, dt: f64) {
        let give = (G * dt * dt / self.cell) as f32;
        let pull = 2. / (1. + 2. * give);
        let (map, cell, low) = (&self.map, self.cell as f32, self.low);
        let level = &mut self.press.levels[0];
        {
            // The surface keeps its height.
            let lid = &Shared::new(&mut self.lid);
            let height = &self.height;
            let (r, q) = (&Shared::new(&mut level.r), &self.q);
            each(&map.live, 4_000, |place| {
                let from = first(place);
                let near = &map.near[place as usize];
                // SAFETY: distinct `place < map.at.len()` gives disjoint in-bounds `[from..from + AREA]` slices of `lid`.
                let lid = unsafe { lid.part(from, AREA) };
                for (i, lid) in lid.iter_mut().enumerate() {
                    let own = from + i;
                    *lid -= 2. * give * (height[own] / dt as f32 + *lid) / (1. + 2. * give);
                    let [_, east, _, south] = beside(near, place, i);
                    let (u, v, w, u1, w1) = (
                        &q[0][own],
                        &q[1][own],
                        &q[2][own],
                        &q[0][east],
                        &q[2][south],
                    );
                    // SAFETY: distinct `place` and sequential `i < AREA` give disjoint in-bounds `[own * TALL..(own + 1) * TALL]` slices of `level.r` (sized by `shape`).
                    let r = unsafe { r.part(own * TALL, TALL) };
                    for y in low..TALL {
                        r[y] = u1[y] - u[y] + w1[y] - w[y] - v[y];
                    }
                    for y in low..TALL - 1 {
                        r[y] += v[y + 1];
                    }
                    r[TALL - 1] += *lid;
                }
            });
        }
        for (i, y, share) in self.gas.drain(..) {
            level.r[i as usize * TALL + usize::from(y)] -= share * cell / dt as f32;
        }
        self.press.solve(give);
        let level = &self.press.levels[0];
        let (p, plain) = (&level.p, &level.plain);
        let (lid, height) = (&Shared::new(&mut self.lid), &Shared::new(&mut self.height));
        let [u, v, w, ..] = &mut self.q;
        let (u, v, w) = (&Shared::new(u), &Shared::new(v), &Shared::new(w));
        let (leans, bed) = (&Shared::new(&mut self.leans), &Shared::new(&mut self.bed));
        let (roof, body) = (&self.roof, &Shared::new(&mut self.body));
        each(&map.live, 6_000, |place| {
            let from = first(place);
            let near = &map.near[place as usize];
            // SAFETY: distinct `place < map.at.len()` gives disjoint in-bounds `[from..from + AREA]` slices of `lid` and `height`.
            let (lid, height) = unsafe { (lid.part(from, AREA), height.part(from, AREA)) };
            // SAFETY: distinct `place < map.at.len()` gives disjoint in-bounds slices of `u`, `v`, and `w`.
            let (u, v, w) = unsafe { (u.part(from, ROOM), v.part(from, AREA), w.part(from, ROOM)) };
            // SAFETY: distinct `place < map.at.len()` gives disjoint in-bounds slices of `leans` (`RIMS` per tile), `bed` and `body` (`1` per tile).
            let (leans, bed, body) = unsafe {
                (
                    leans.part(place as usize * RIMS, RIMS),
                    &mut bed.part(place as usize, 1)[0],
                    &mut body.part(place as usize, 1)[0],
                )
            };
            for i in 0..AREA {
                let own = from + i;
                let [west, east, north, south] = beside(near, place, i);
                let at = |c: usize| -> &[f32] { &p[c * TALL..][..TALL] };
                let open = |k: usize| -> &[f32] { &level.open[k][own * TALL..][..TALL] };
                let (c, b, k) = (at(own), at(west), at(north));
                let (ox, oy, oz) = (open(0), open(1), open(2));
                // What a closed face holds back presses on a body from its lowest cell
                // on, and on the bed below that.
                let mut stands = |k: usize, body_from: u8, by: &dyn Fn(usize) -> f32| {
                    let split = usize::from(body_from).max(low);
                    bed[k / 2] += (low..split).map(by).sum::<f32>();
                    body[k] += (split..TALL).map(by).sum::<f32>();
                };
                // Outside the pressure is 0.
                if i % SIDE + 1 == SIDE && near[EAST] == STILL {
                    let open = &level.open[0][east * TALL..][..TALL];
                    for (y, (u, lean)) in u[east - from]
                        .iter_mut()
                        .zip(leans[i / SIDE].iter_mut())
                        .enumerate()
                    {
                        *u += open[y] * c[y];
                        *lean += open[y] * c[y];
                    }
                    stands(0, roof[own], &|y| (1. - open[y]) * c[y]);
                }
                if i / SIDE + 1 == SIDE && near[SOUTH] == STILL {
                    let open = &level.open[2][south * TALL..][..TALL];
                    for (y, (w, lean)) in w[south - from]
                        .iter_mut()
                        .zip(leans[SIDE + i % SIDE].iter_mut())
                        .enumerate()
                    {
                        *w += open[y] * c[y];
                        *lean += open[y] * c[y];
                    }
                    stands(2, roof[own], &|y| (1. - open[y]) * c[y]);
                }
                let (u, v, w) = (&mut u[i], &mut v[i], &mut w[i]);
                if plain[place as usize] {
                    for y in low..TALL {
                        u[y] -= c[y] - b[y];
                        w[y] -= c[y] - k[y];
                    }
                    for y in low + 1..TALL {
                        v[y] -= c[y] - c[y - 1];
                    }
                } else {
                    for y in low..TALL {
                        u[y] -= ox[y] * (c[y] - b[y]);
                        w[y] -= oz[y] * (c[y] - k[y]);
                    }
                    for y in low + 1..TALL {
                        v[y] -= oy[y] * (c[y] - c[y - 1]);
                    }
                    // Bed and bodies stand against the rest.
                    stands(0, roof[own].min(roof[west]), &|y| {
                        (ox[y] - 1.) * (c[y] - b[y])
                    });
                    stands(2, roof[own].min(roof[north]), &|y| {
                        (oz[y] - 1.) * (c[y] - k[y])
                    });
                    body[1] += (usize::from(roof[own]).max(low + 1)..TALL)
                        .map(|y| (oy[y] - 1.) * (c[y] - c[y - 1]))
                        .sum::<f32>();
                }
                lid[i] += pull * c[TALL - 1];
                height[i] += lid[i] * dt as f32;
            }
        });
    }
    /// Impulse over density that all water here holds.
    pub fn impulse(&self) -> [f64; 3] {
        let volume = self.cell.powi(3);
        std::array::from_fn(|k| {
            let of = |&p: &u32| {
                let from = first(p);
                self.q[k][from..from + AREA]
                    .iter()
                    .flat_map(|c| c.0)
                    .map(f64::from)
                    .sum::<f64>()
            };
            self.map.live.iter().map(of).sum::<f64>() * volume
        })
    }
    /// Largest sum of flows out of a cell, in 1/s.
    pub fn leak(&self) -> f64 {
        let worst = |&place: &u32| {
            let near = &self.map.near[place as usize];
            let mut worst = 0f32;
            for i in 0..AREA {
                let own = first(place) + i;
                let [_, east, _, south] = beside(near, place, i);
                for y in 0..TALL {
                    let up = if y + 1 < TALL {
                        self.q[1][own][y + 1]
                    } else {
                        self.lid[own]
                    };
                    let q = &self.q;
                    let sum = q[0][east][y] - q[0][own][y] + q[2][south][y] - q[2][own][y] + up
                        - q[1][own][y];
                    worst = worst.max(sum.abs());
                }
            }
            worst
        };
        f64::from(self.map.live.par_iter().map(worst).reduce(|| 0., f32::max)) / self.cell
    }
}
