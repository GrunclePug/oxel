//! Which ground gives way, and as what each column takes part in a slide.
//!
//! Loose grains answer for themselves in the solver, from their friction alone.
//! Soil that sticks is one with the ground until a slab of it or a wedge breaks
//! off. From then on that much of the top of its column is rubble, which runs
//! over the rest until it has come to lie. Then it sticks again.
use super::{Alert, Network, within};
use crate::{
    atlas::{Atlas, CellMask, Key, Patch, SIDE, add, leaf::Spot, rubble::Stand},
    ground::GroundCell,
};
use oxel_soil::{self as soil, Grip, Layer, STARTS, Slice, Strata};

oxel_systems::params! {
    /// Stability thresholds for cohesive banks, ridges and isolated soil peaks.
    #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct BankParams {
        /// A column with a lower safety than this has failed. The rest is for rounding.
        pub fails: f64 = 0.999, "wedge failure safety" [0.5..=1.0, "", 0.001];
        /// How high a one-cell ridge may stand over both sides, in cell widths.
        pub lump: f64 = 1.25, "ridge crumble aspect" [0.5..=2.5, "", 0.05];
        /// How high an isolated four-sided peak may stand before crumbling, in cell widths.
        pub peak: f64 = 0.85, "peak crumble aspect" [0.4..=1.5, "", 0.05];
        /// Minimum loosened thickness of a sliding heap, in cell widths.
        pub least: f64 = 0.5, "min loosened widths" [0.1..=1.5, "", 0.05];
        /// Slope below which broken soil is too gentle to check for sliding.
        pub gentle: f64 = 0.17, "gentle slope cutoff" [0.05..=0.5, "", 0.01];
        /// Speed [m/s] above which a thin top layer is treated as tyre-dragged, not free fall.
        pub runs_away: f64 = 30., "runaway speed cap" [5.0..=100.0, "m/s", 1.0];
    }
}

/// Columns that a wedge can reach in from its foot, and how far away a foot is
/// looked for from a column that something happened to.
const REACH: usize = 24;
const SEARCH: i128 = 16;

/// Most of the weight of soaked soil that water carries: in mud as loose as it gets,
/// 1280 kg/m³ and half pores. Friction holds the rest.
const LIFTS: f64 = 0.558;
/// Slope up to which soaked soil stands whatever it is made of: what [`stands`] says
/// for mud, whose friction of 0.40 is the least.
const SOAKED: f64 = 0.17;

/// How a column takes part in the slides of a step.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Kind {
    /// All of it is loose.
    Loose,
    /// Its top runs over the rest.
    Rubble,
    /// It is one with the ground, but a tyre dragged it along.
    Dragged,
    /// It is one with the ground.
    Firm,
}
#[derive(Clone, Copy)]
pub(super) struct Mover {
    pub kind: Kind,
    pub layer: Layer,
    pub grip: Grip,
}
impl Mover {
    pub fn of(c: &GroundCell, rubble: f64, runs_away: f64, soil: &soil::SoilParams) -> Self {
        let layer = c.layer;
        // Dry grains, the most common case by far where much is moving.
        let dry = layer.soil[2] == 0.
            && layer.soil[3] == 0.
            && c.env.pore_water == 0.
            && (layer.soil[1] == 0. || layer.moisture == 0. && c.env.damp == 0.);
        if dry || layer.loose_depth() <= 0. {
            let grip = Grip {
                rest: c.friction_with(&soil.pores),
                ..Grip::dry(&layer)
            };
            return Self {
                kind: Kind::Loose,
                layer,
                grip,
            };
        }
        let ground = c.profile();
        if !ground.sticks_with(soil) {
            return Self {
                kind: Kind::Loose,
                layer,
                grip: ground.strata_with(soil).grip(&layer, layer.depth()),
            };
        }
        let top = layer.top(rubble);
        // Nothing here falls as fast as this. A thin top that seems to has not got that
        // momentum by itself: a tyre gave it to the whole column, which it drags along.
        if rubble > 0. && top.velocity[0].hypot(top.velocity[1]) < runs_away {
            return Self {
                kind: Kind::Rubble,
                layer: top,
                grip: ground.strata_with(soil).grip(&layer, top.depth()),
            };
        }
        let kind = if layer.velocity == [0.; 2] {
            Kind::Firm
        } else {
            Kind::Dragged
        };
        Self {
            kind,
            layer,
            grip: Grip {
                stands: true,
                ..Grip::dry(&layer)
            },
        }
    }
    /// What its neighbour sees. Firm ground is like rock to whatever runs over it
    /// or against it. Under a tyre two columns move into each other.
    #[inline]
    pub fn facing(&self, other: &Self) -> Layer {
        if self.kind == Kind::Firm && other.kind != Kind::Dragged {
            self.rock()
        } else {
            self.layer
        }
    }
    pub fn rock(&self) -> Layer {
        Layer {
            bed: self.layer.height(),
            soil: [0.; 4],
            velocity: [0.; 2],
            confinement: 0.,
            ..self.layer
        }
    }
}
impl GroundCell {
    /// Friction angle of its grains as a slope.
    fn friction_with(&self, pores: &soil::pores::PoreParams) -> f64 {
        let (f, mu) = (
            self.layer.fractions(),
            self.layer.grain_friction_with(pores),
        );
        (0..4).map(|k| f[k] * mu[k]).sum()
    }
}

/// Finds columns by their place in the world.
struct Walk<'a> {
    map: &'a Atlas,
    walls: Option<[Key; 2]>,
    last: Option<(Key, usize)>,
}
impl<'a> Walk<'a> {
    fn new(map: &'a Atlas) -> Self {
        Self {
            map,
            walls: map.site.walls(),
            last: None,
        }
    }
    /// Whether a cell lies beyond the wall of a box.
    fn beyond(&self, c: Key) -> bool {
        beyond(self.walls, c)
    }
    /// The tile and the index of a cell, if it is computed at this level.
    fn at(&mut self, c: Key, level: usize) -> Option<(usize, usize)> {
        if self.beyond(c) {
            return None;
        }
        let key = c.map(|v| v.div_euclid(SIDE as i128));
        let k = match self.last {
            Some((last, k)) if last == key => k,
            _ => {
                let k = *self.map.ids.get(&key)?;
                self.last = Some((key, k));
                k
            }
        };
        let t = &self.map.patches[k];
        (t.active && t.level == level).then(|| (k, t.index(c)))
    }
}
fn beyond(walls: Option<[Key; 2]>, c: Key) -> bool {
    walls.is_some_and(|[low, high]| (0..2).any(|k| c[k] < low[k] || c[k] >= high[k]))
}
fn place(t: &Patch, i: usize) -> Key {
    add(
        t.key.map(|k| k * SIDE as i128),
        ((i % t.n()) << t.level) as i128,
        ((i / t.n()) << t.level) as i128,
    )
}
const WAYS: [[i128; 2]; 8] = [
    [1, 0],
    [1, 1],
    [0, 1],
    [-1, 1],
    [-1, 0],
    [-1, -1],
    [0, -1],
    [1, -1],
];

/// What a bank has to know of a tile at full resolution, as plain rows. It stays with
/// the tile, because most ground does not change from one tick to the next.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct Lay {
    /// Height of each column, NaN beyond the wall of a box, and how deep its soil is.
    /// That is negative where there is none.
    #[serde(with = "oxel_hydro::flow::snapshot::array")]
    heights: [f64; SIDE * SIDE],
    #[serde(with = "oxel_hydro::flow::snapshot::array")]
    deep: [f64; SIDE * SIDE],
    /// By way the cells from which the next one is so much lower that a wedge could
    /// break off, and those with such a step within reach.
    drops: [[u16; SIDE]; 8],
    near: [[u16; SIDE]; 8],
    /// The friction of each column, infinite where there is no soil, but for those that
    /// changed since a wet tile asked. And how much the ground leans there at most for a
    /// slab of any thickness.
    #[serde(with = "oxel_hydro::flow::snapshot::array")]
    rubs: [f64; SIDE * SIDE],
    stale: CellMask,
    packing_deg: f64,
    #[serde(with = "oxel_hydro::flow::snapshot::array")]
    leans: [f64; SIDE * SIDE],
    /// The least friction that the soil of any column here had at its loosest. Steps are
    /// preselected by that, and whoever follows one compares it with the real friction.
    least: f64,
    /// The tiles beside it by their places in a block of 3 by 3, and since when.
    around: [u32; 9],
    geometry: u64,
    /// The turns in which it was last looked at, in which a height last changed and in
    /// which the rest was found, and the last one that has all of it but the leans.
    looked: u64,
    changed: u64,
    dropped: u64,
    neared: u64,
    leaned: u64,
    known: u64,
}
const NOWHERE: u32 = u32::MAX;

/// Asks about columns. It goes in rounds: whoever stands beside a column that fails is
/// asked in the next one. Within a round nothing changes, so the threads share it.
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Bank {
    pub(crate) params: BankParams,
    pub(crate) soil: soil::SoilParams,
    /// Columns that came to lie in another place and want to know, by their tile.
    pub asked: Vec<(Key, usize)>,
    /// Tiles whose ground got wetter.
    pub soaked: Vec<Key>,
    /// The columns of this round, and whether each asked for itself.
    #[serde(skip)]
    round: Vec<(usize, usize, bool)>,
    #[serde(skip)]
    seen: Vec<bool>,
    #[serde(skip)]
    looks: Vec<Look>,
    #[serde(skip)]
    failed: Vec<(usize, usize, f64)>,
    /// The tiles of a round, and what is found out about them.
    #[serde(skip)]
    tiles: Vec<usize>,
    #[serde(skip)]
    rows: Vec<(usize, [[u16; SIDE]; 8])>,
    #[serde(skip)]
    leans: Vec<(usize, [f64; SIDE * SIDE])>,
    /// By leaf the cells above that have something that runs, and something that woke.
    #[serde(skip)]
    above: Vec<(usize, [CellMask; 2])>,
    /// By sheet the cells that took part in a step of this tick, and what stands free
    /// there, see [`Bank::crumble`].
    #[serde(skip)]
    pub woken: Vec<CellMask>,
    #[serde(skip)]
    lumps: Vec<(usize, Vec<Lump>)>,
    /// Counts how often it was asked.
    turn: u64,
}
/// A column that stands too steeply, and how.
struct Lump {
    cell: usize,
    stands: Stand,
}
/// Columns of a round that one thread takes at least.
const SHARE: usize = 16;
/// Parts of a round at most.
const PARTS: usize = 16;
impl Bank {
    /// Ask every column that something happened to, or next to, whether it still
    /// stands, and let go of what does not. Returns whether anything did not.
    pub fn judge(&mut self, map: &mut Atlas, network: &Network, alert: &Alert) -> bool {
        if self.asked.is_empty() && self.soaked.is_empty() && alert.busy.is_empty() {
            return false;
        }
        let Self {
            params,
            soil,
            asked,
            soaked,
            round,
            seen,
            looks,
            failed,
            tiles,
            rows,
            leans,
            above,
            turn,
            woken,
            ..
        } = self;
        let (fails, soil) = (params.fails, *soil);
        *turn += 1;
        let turn = *turn;
        seen.clear();
        seen.resize(network.nodes, false);
        // Where finer cells lie, the bank stands or falls by their mean, so that how
        // fine they are says nothing about it. What broke off already runs.
        above.clear();
        above.extend(network.live.iter().map(|&l| (l, Default::default())));
        let land = &*map;
        crate::workers::each(above, 8, |_, (l, [runs, wakes])| {
            let woken = alert.cells[land.patches.len() + *l];
            *runs = land.cells_above(*l, full_rubble);
            if woken.any() {
                *wakes = land.cells_above(*l, |_, i| woken.contains(i));
            }
        });
        let hosts = |map: &Atlas, l: usize| map.ids[&map.split.host(map.leaves[l].key)];
        for (l, [runs, _]) in &*above {
            let first = map.patches[hosts(map, *l)].first;
            runs.iter().for_each(|i| seen[first + i] = true);
        }
        // A tile that got wetter keeps its shape, so none of its columns has to ask for another.
        let wet: Vec<_> = soaked
            .drain(..)
            .filter_map(|key| map.ids.get(&key).copied())
            .filter(|&k| map.patches[k].active)
            .collect();
        tiles.clear();
        tiles.extend(wet.iter().copied().filter(|&k| map.patches[k].level == 0));
        survey(map, tiles, rows, turn);
        lean_all(map, &wet, leans, turn, &soil.pores);
        share(looks, turn, soil, &wet, 1, |look, &k| {
            look.soaks(map, seen, k, fails)
        });
        round.clear();
        let mut ask = |map: &Atlas,
                       round: &mut Vec<(usize, usize, bool)>,
                       (k, i): (usize, usize),
                       own: bool| {
            if !std::mem::replace(&mut seen[map.patches[k].first + i], true) {
                round.push((k, i, own));
            }
        };
        if !asked.is_empty() && woken.len() < map.patches.len() {
            woken.resize(map.patches.len(), CellMask::default());
        }
        for (key, fine) in asked.drain(..) {
            let Some(&k) = map.ids.get(&key) else {
                continue;
            };
            let t = &map.patches[k];
            if t.active && fine < SIDE * SIDE {
                let i = ((fine / SIDE) >> t.level) * t.n() + ((fine % SIDE) >> t.level);
                ask(map, round, (k, i), true);
                woken[k].mark(i);
            }
        }
        for &k in &network.tiles {
            alert.cells[k]
                .iter()
                .for_each(|i| ask(map, round, (k, i), false));
        }
        for (l, [_, wakes]) in &*above {
            let k = hosts(map, *l);
            wakes.iter().for_each(|i| ask(map, round, (k, i), false));
        }
        for look in &mut *looks {
            for &(k, i, _) in &look.failed {
                beside_slab(map, (k, i), &mut look.next);
            }
            look.next
                .drain(..)
                .for_each(|at| ask(map, round, at, false));
        }
        while !round.is_empty() {
            tiles.clear();
            for &(k, ..) in &*round {
                if map.patches[k].level == 0 && tiles.last() != Some(&k) {
                    tiles.push(k);
                }
            }
            survey(map, tiles, rows, turn);
            let land = &*map;
            share(looks, turn, soil, round, SHARE, |look, &(k, i, own)| {
                look.column(land, (k, i), own, fails)
            });
            round.clear();
            for look in &mut *looks {
                look.next
                    .drain(..)
                    .for_each(|at| ask(map, round, at, false));
            }
        }
        for look in &mut *looks {
            failed.append(&mut look.failed);
        }
        // The deepest break of a column is the one that counts, whoever found it first.
        failed.sort_unstable_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)).then(b.2.total_cmp(&a.2)));
        failed.dedup_by_key(|f| (f.0, f.1));
        let any = !failed.is_empty();
        for (k, i, depth) in failed.drain(..) {
            map.replan |= !map.patches[k].soil_active;
            map.loosen(k, i, depth);
        }
        any
    }
}

impl Bank {
    /// These cells, and by sheet those that came to lie, take part in a step of this tick.
    pub fn woke(&mut self, cells: &[CellMask], lies: impl Fn(usize) -> CellMask) {
        self.woken.resize(cells.len(), CellMask::default());
        for (k, (sum, cells)) in self.woken.iter_mut().zip(cells).enumerate() {
            sum.extend(cells.or(lies(k)));
        }
    }
    /// Where something was moved, let go of what stands free as a needle or as a blade. The
    /// wedges above know banks that go on far to both sides, and the mean of finer cells.
    /// After the steps of a tick, so that whatever came to lie in one of them has been asked
    /// before it sleeps.
    pub fn crumble(&mut self, map: &mut Atlas, network: &Network) {
        let first = map.patches.len();
        let woken = &self.woken;
        let sheets = (network.tiles.iter().copied())
            .chain(network.live.iter().map(|&l| first + l))
            .filter(|&k| woken.get(k).is_some_and(|cells| cells.any()));
        let mut count = 0;
        for k in sheets {
            if count == self.lumps.len() {
                self.lumps.push(Default::default());
            }
            let (sheet, found) = &mut self.lumps[count];
            *sheet = k;
            found.clear();
            count += 1;
        }
        let land = &*map;
        let (params, soil) = (self.params, self.soil);
        crate::workers::each(&mut self.lumps[..count], 4, |_, (k, found)| {
            lumps(land, *k, woken[*k], params, soil, found)
        });
        for (k, found) in &self.lumps[..count] {
            map.replan |= !found.is_empty();
            let t = map.sheet_mut(*k);
            for lump in found {
                t.rubble.tries(lump.cell, lump.stands);
                t.loosen(lump.cell, lump.stands.loose.into());
            }
        }
    }
}
/// The cells of a sheet among some whose soil sticks and stands free, and how high.
fn lumps(
    map: &Atlas,
    k: usize,
    among: CellMask,
    params: BankParams,
    soil: soil::SoilParams,
    found: &mut Vec<Lump>,
) {
    let t = map.sheet(k);
    let (n, wide) = (t.n(), t.spacing());
    let walls = map.site.corners();
    // The address of the first of its cells in the grid that they belong to.
    let corner = t.key.map(|v| v * SIDE as i128);
    // Unscaled vertical drop to the neighbour (m) and slope (drop / centre distance).
    // Keeping drop unscaled prevents peaks at leaf-to-patch borders from hiding behind
    // the coarser neighbour spacing.
    let falls = |i: usize, axis: usize, way: i128| -> Option<(f64, f64)> {
        let high = t.data[i].layer.height();
        let at = [i % n, i / n];
        let to = at[axis] as i128 + way;
        if (0..n as i128).contains(&to) {
            let [x, z] = if axis == 0 {
                [to as usize, at[1]]
            } else {
                [at[0], to as usize]
            };
            let drop = high - t.data[x + n * z].layer.height();
            return Some((drop, drop / wide));
        }
        if t.level > 0 {
            return None;
        }
        let mut c = add(corner, at[0] as i128, at[1] as i128);
        c[axis] += way;
        let wall_key = t.split.map_or(c, |split| split.cell(c));
        if beyond(map.site.walls(), wall_key) {
            return None;
        }
        let spot = if t.split.is_some() {
            map.spot(c)
        } else {
            map.index(c).map(|(sheet, cell)| Spot { sheet, cell })
        }?;
        let other = map.sheet(spot.sheet);
        let apart = 0.5 * (wide + other.spacing());
        (other.active || other.split.is_some()).then(|| {
            let drop = high - other.data[spot.cell].layer.height();
            (drop, drop / apart)
        })
    };
    // Finer cells speak for themselves.
    for i in among.without(t.covered).iter() {
        let c = &t.data[i];
        let deep = c.layer.depth();
        let runs = t.rubble.runs(i);
        // What a tyre drags along as a whole keeps its momentum until it lies.
        if deep <= 0. || runs == 0. && c.layer.velocity != [0.; 2] {
            continue;
        }
        if walls.is_some_and(|walls| !within(walls, t, i)) {
            continue;
        }
        let sides = [0, 1].map(|axis| [-1, 1].map(|way| falls(i, axis, way)));
        let most_drop = |falls: &[Option<(f64, f64)>; 2]| {
            falls.iter().flatten().fold(0., |a: f64, b| a.max(b.0))
        };
        let most_slope = |falls: &[Option<(f64, f64)>; 2]| {
            falls.iter().flatten().fold(0., |a: f64, b| a.max(b.1))
        };
        let [x_drop, z_drop] = [most_drop(&sides[0]), most_drop(&sides[1])];
        let [x_slope, z_slope] = [most_slope(&sides[0]), most_slope(&sides[1])];
        // Broken soil lies at the slope of a heap, whatever is beside it.
        let slides = t
            .rubble
            .broken(i, c.layer.height())
            .min(x_drop.max(z_drop))
            .min(deep);
        let steep = x_slope.hypot(z_slope);
        // Over the higher of the two sides of a ridge, or above all four neighbours of an
        // isolated peak. All of it comes loose, down to the ground beside it.
        let ridge = sides
            .map(|[a, b]| a.zip(b).map_or(0., |(a, b)| a.0.min(b.0)))
            .into_iter()
            .fold(0., f64::max);
        let peak = sides
            .iter()
            .flatten()
            .try_fold(f64::INFINITY, |a, s| Some(a.min((*s)?.0)))
            .unwrap_or(0.);
        let over = if ridge > params.lump * wide {
            ridge.min(deep)
        } else if peak > params.peak * wide {
            peak.min(deep)
        } else {
            0.
        };
        let slope = slides > 0.1 * wide && steep > params.gentle;
        if !slope && over <= 0. {
            continue;
        }
        let ground = c.profile().strata_with(&soil);
        if !ground.sticks() {
            continue;
        }
        let rest = ground.grip(&c.layer, slides.max(over)).repose();
        // What lies above the slope of the heap runs off.
        let slides = if slope && steep > STARTS * rest {
            slides.min(((steep - rest) * wide).max(params.least * wide))
        } else {
            0.
        };
        let loose = slides.max(over);
        // What runs takes more along as long as the soil below it stands too steeply. Else it
        // runs off and leaves a trench where it was, and the rest comes down in jerks.
        let deepens = loose > runs + 0.01 * wide;
        let [steep, rest, deep, loose] = [steep, rest, deep, loose].map(|v| v as f32);
        let stands = Stand {
            steep,
            rest,
            deep,
            loose,
        };
        let news = if runs > 0. {
            deepens
        } else {
            loose > 0. && !t.rubble.stayed(i, stands)
        };
        if news {
            found.push(Lump { cell: i, stands });
        }
    }
}

/// Divide some questions among the threads. A part has at least so many of them.
fn share<Q: Sync>(
    looks: &mut Vec<Look>,
    turn: u64,
    soil: soil::SoilParams,
    all: &[Q],
    least: usize,
    ask: impl Fn(&mut Look, &Q) + Sync,
) {
    let share = all.len().div_ceil(PARTS).max(least);
    let parts = all.len().div_ceil(share);
    looks.resize_with(parts.max(looks.len()), Look::default);
    crate::workers::each(&mut looks[..parts], 1, |n, look| {
        look.turn = turn;
        look.soil = soil;
        for question in all.iter().skip(n * share).take(share) {
            ask(look, question);
        }
    });
}

/// What one thread finds out about its columns of a round.
struct Look {
    turn: u64,
    soil: soil::SoilParams,
    /// The ground of the columns that it asked for last, by the turn and their place.
    known: Vec<(u64, usize, Strata)>,
    /// The ways towards which a column was tried as a foot, in the same way.
    feet: Vec<(u64, usize, u8)>,
    failed: Vec<(usize, usize, f64)>,
    /// Who has to be asked next.
    next: Vec<(usize, usize)>,
}
/// Columns that a thread remembers. Those of a tile and the one below it have their own places.
const KNOWN: usize = 512;
impl Default for Look {
    fn default() -> Self {
        let soil = soil::SoilParams::default();
        let ground = GroundCell::default().profile().strata_with(&soil);
        Self {
            turn: 0,
            soil,
            known: vec![(0, 0, ground); KNOWN],
            feet: vec![(0, 0, 0); KNOWN],
            failed: vec![],
            next: vec![],
        }
    }
}
impl Look {
    fn ground(&mut self, map: &Atlas, (k, i): (usize, usize)) -> Strata {
        let node = map.patches[k].first + i;
        let known = &mut self.known[node % KNOWN];
        if (known.0, known.1) != (self.turn, node) {
            *known = (
                self.turn,
                node,
                map.patches[k].data[i].profile().strata_with(&self.soil),
            );
        }
        known.2
    }
    /// Ask one column whether it stands. If it asked for itself, so do those around it.
    fn column(&mut self, map: &Atlas, (k, i): (usize, usize), own: bool, fails: f64) {
        let t = &map.patches[k];
        if full_rubble(t, i) {
            return;
        }
        if map.site.corners().is_some_and(|walls| !within(walls, t, i)) {
            return;
        }
        // Most ground is gentle and has no face close by, so that nothing can fail.
        let flat = t.level == 0;
        let (ways, stands) = if flat {
            let lay = lay(map, k);
            if lay.deep[i] < 0. {
                return;
            }
            (lay.steps(i), gentle(map, k, i, &self.soil.pores))
        } else {
            if t.data[i].layer.loose_depth() <= 0. {
                return;
            }
            (u8::MAX, false)
        };
        let before = self.failed.len();
        if ways != 0 || !stands {
            let ground = self.ground(map, (k, i));
            // Loose grains that something touched answer for themselves.
            let sticks = ground.sticks();
            if !sticks && !own {
                return;
            }
            if let Some(depth) = (!stands)
                .then(|| ground.slab(|depth| lean(map, (k, i), flat, &ground, depth)))
                .flatten()
                && deepens_rubble(t, i, depth)
            {
                self.failed.push((k, i, depth));
            }
            if sticks {
                self.faces(map, (k, i), ground.friction, flat, ways, fails);
            }
        }
        // Two columns may only hold because each stands in the way of the other,
        // and a slab looks as far around as it is thick.
        for &(k, i, _) in &self.failed[before..] {
            beside_slab(map, (k, i), &mut self.next);
        }
        if own {
            beside_slab(map, (k, i), &mut self.next);
        }
    }
    /// Ask the columns of a tile that got wetter, where that can bring them down. Their
    /// shape is as it was, so none has to ask for another one.
    fn soaks(&mut self, map: &Atlas, runs: &[bool], k: usize, fails: f64) {
        let t = &map.patches[k];
        if t.level == 0 {
            let lay = lay(map, k);
            for i in 0..SIDE * SIDE {
                let stands = lay.deep[i] < 0.
                    || lay.leans[i] < SOAKED
                    || lay.leans[i] < stands(&t.data[i], lay.rubs[i]);
                let out = leaves(i, SIDE);
                self.soaked_column(
                    map,
                    runs,
                    (k, i),
                    stands,
                    ways(&lay.drops, i) & !out | ways(&lay.near, i) & out,
                    fails,
                );
            }
            return;
        }
        let mut walk = Walk::new(map);
        let pores = self.soil.pores;
        let least = t
            .data
            .iter()
            .filter(|c| c.layer.loose_depth() > 0.)
            .map(|c| c.friction_with(&pores))
            .fold(f64::INFINITY, f64::min);
        for (i, c) in t.data.iter().enumerate() {
            let (here, h, dx) = (place(t, i), c.layer.height(), t.spacing());
            let mut top = |to: [i128; 2]| {
                walk.at(
                    std::array::from_fn(|a| here[a] + (to[a] << t.level)),
                    t.level,
                )
                .map(|(k, i)| map.patches[k].data[i].layer.height())
            };
            let steps = (0..8).fold(0, |ways, d| {
                ways | u8::from(
                    top(WAYS[d])
                        .is_some_and(|low| h - low > (1. - 1e-9) * least * width(dx, WAYS[d])),
                ) << d
            });
            let stands = c.layer.loose_depth() <= 0.
                || steepest(h, dx, c.layer.depth(), &mut top) < stands(c, c.friction_with(&pores));
            self.soaked_column(map, runs, (k, i), stands, steps | leaves(i, t.n()), fails);
        }
    }
    /// Ask one of them for a slab, unless it `stands`, and for the wedges that end at a step
    /// along some ways. Whoever stands right at a step finds it, and at the edge of the tile
    /// one looks for those further out.
    fn soaked_column(
        &mut self,
        map: &Atlas,
        runs: &[bool],
        at: (usize, usize),
        stands: bool,
        ways: u8,
        fails: f64,
    ) {
        if stands && ways == 0 {
            return;
        }
        let (t, able) = (&map.patches[at.0], may_ask(map, runs, at));
        let flat = t.level == 0;
        if able && !stands {
            let ground = self.ground(map, at);
            if let Some(depth) = ground.slab(|depth| lean(map, at, flat, &ground, depth))
                && deepens_rubble(t, at.1, depth)
            {
                self.failed.push((at.0, at.1, depth));
            }
        }
        if ways == 0 {
            return;
        }
        let (here, mut walk) = (place(t, at.1), Walk::new(map));
        for (d, way) in WAYS
            .into_iter()
            .enumerate()
            .filter(|w| ways & (1 << w.0) != 0)
        {
            // The loosest of the columns behind a step decides how steep it has to be.
            let back = |n: i128| way.map(|w| -w * n);
            let rubs = (0..SEARCH)
                .map_while(|n| {
                    if flat {
                        row(map, at.0, at.1, back(n), |l| &l.rubs)
                    } else {
                        let to = back(n);
                        walk.at(
                            std::array::from_fn(|a| here[a] + (to[a] << t.level)),
                            t.level,
                        )
                        .map(|(k, i)| map.patches[k].data[i])
                        .map(|c| {
                            if c.layer.loose_depth() > 0. {
                                c.friction_with(&self.soil.pores)
                            } else {
                                f64::INFINITY
                            }
                        })
                    }
                })
                .fold(f64::INFINITY, f64::min);
            let rubs = (1. - 1e-9) * rubs;
            // Right at it, where nearly all are asked, one look tells whether it is one.
            if flat && leaves(at.1, SIDE) & (1 << d) == 0 {
                let low = top(map, at.0, at.1, way);
                if low.is_none_or(|low| {
                    lay(map, at.0).heights[at.1] - low <= rubs * width(crate::CELL, way)
                }) {
                    continue;
                }
            }
            // Rock and what runs already do not ask, and one behind them may stand on the
            // same step.
            for n in 0..SEARCH {
                let to = back(n);
                let Some(to) = walk.at(
                    std::array::from_fn(|a| here[a] + (to[a] << t.level)),
                    t.level,
                ) else {
                    break;
                };
                if may_ask(map, runs, to) && self.ground(map, to).sticks() {
                    self.faces(map, to, rubs, flat && n == 0, 1 << d, fails);
                    break;
                }
            }
        }
    }
    /// Look for faces steeper than some friction along some ways around a column, whose
    /// wedge may reach it.
    fn faces(
        &mut self,
        map: &Atlas,
        (k, i): (usize, usize),
        friction: f64,
        flat: bool,
        ways: u8,
        fails: f64,
    ) {
        let t = &map.patches[k];
        let (here, level) = (place(t, i), t.level);
        let mut walk = Walk::new(map);
        for (d, way) in WAYS.into_iter().enumerate() {
            if ways & (1 << d) == 0 {
                continue;
            }
            let width = width(t.spacing(), way);
            let mut high = t.data[i].layer.height();
            let mut last = 0.;
            let mut foot = 0;
            let place = |n: i128| std::array::from_fn(|a| here[a] + way[a] * (n << level));
            for n in 1..=SEARCH {
                let low = if flat {
                    top(map, k, i, way.map(|w| w * n))
                } else {
                    walk.at(place(n), level)
                        .map(|(k, i)| map.patches[k].data[i].layer.height())
                };
                let Some(low) = low else { break };
                let drop = (high - low) / width;
                // The foot of a face is where it stops being steep.
                if last > friction
                    && drop < 0.8 * last
                    && let Some(foot) = walk.at(place(foot), level)
                {
                    self.cut(map, foot, d, width, fails);
                }
                (high, last, foot) = (low, drop, n);
            }
            if last > friction
                && let Some(foot) = walk.at(place(foot), level)
            {
                self.cut(map, foot, d, width, fails);
            }
        }
    }
    /// Try the planes that rise from a foot against a way.
    fn cut(&mut self, map: &Atlas, (k, i): (usize, usize), d: usize, width: f64, fails: f64) {
        let t = &map.patches[k];
        let node = t.first + i;
        let foot = &mut self.feet[node % KNOWN];
        if (foot.0, foot.1) != (self.turn, node) {
            *foot = (self.turn, node, 0);
        }
        let tried = foot.2;
        foot.2 |= 1 << d;
        if tried & 1 << d != 0 {
            return;
        }
        let (here, level, foot) = (place(t, i), t.level, &t.data[i]);
        let (low, water) = (foot.layer.height(), &foot.env.water);
        let pond = if water.depth > 0. {
            water.bed + water.depth
        } else {
            f64::NEG_INFINITY
        };
        let mut walk = Walk::new(map);
        let mut columns = [(0, 0); REACH];
        // Behind the last column is air, if the bank ends there.
        let mut slices = [Slice {
            top: low,
            ..Default::default()
        }; REACH + 1];
        let (mut count, mut ends) = (0, false);
        while count < REACH {
            let n = (count as i128 + 1) << level;
            let c = std::array::from_fn(|a| here[a] - WAYS[d][a] * n);
            // A wall holds nothing back that slides away from it.
            ends = walk.beyond(c);
            let Some(at) = walk.at(c, level) else { break };
            // The ground falls again on the other side.
            let cell = &map.patches[at.0].data[at.1];
            let (layer, top) = (&cell.layer, cell.layer.height());
            ends = top <= low;
            if ends {
                break;
            }
            slices[count] = Slice {
                top,
                depth: layer.depth(),
                load: layer.confinement,
                stands: stands(cell, cell.layer.least_friction()),
            };
            columns[count] = at;
            count += 1;
        }
        if count == 0 {
            return;
        }
        let slices = &slices[..count + usize::from(ends)];
        let own = |k: usize| self.ground(map, columns[k]);
        let Some(wedge) = soil::wedge(slices, own, low, pond, width).filter(|w| w.safety < fails)
        else {
            return;
        };
        for (n, &(k, i)) in columns.iter().enumerate().take(wedge.count.min(count)) {
            let depth = slices[n].top - wedge.under(slices, low, width, n);
            if depth > 0. && deepens_rubble(&map.patches[k], i, depth) {
                self.failed.push((k, i, depth));
            }
        }
    }
}
/// Whether the entire soil column is already running as rubble.
#[inline]
fn full_rubble(t: &Patch, i: usize) -> bool {
    let deep = t.data[i].layer.depth();
    deep > 0. && t.rubble.runs(i) >= deep * (1. - 1e-6)
}
/// Whether a newly found slip surface reaches below what is already running on a column.
/// A thin sliding skin must not mask a deeper slab or wedge failure underneath it.
#[inline]
fn deepens_rubble(t: &Patch, i: usize, depth: f64) -> bool {
    let runs = t.rubble.runs(i);
    runs <= 0.
        || depth > runs + 0.01 * t.spacing()
        || depth >= t.data[i].layer.depth() * (1. - 1e-6)
}
/// Whether a column has firm soil left below what runs, nor fully running in the finer
/// cells below it, and lies between the walls.
fn may_ask(map: &Atlas, runs: &[bool], (k, i): (usize, usize)) -> bool {
    let t = &map.patches[k];
    !runs[t.first + i]
        && !full_rubble(t, i)
        && t.data[i].layer.loose_depth() > 0.
        && map.site.corners().is_none_or(|walls| within(walls, t, i))
}
/// The columns around one that broke. A slab of them looks as far as it is thick.
fn beside_slab(map: &Atlas, (k, i): (usize, usize), asked: &mut Vec<(usize, usize)>) {
    let (t, mut walk) = (&map.patches[k], Walk::new(map));
    let (here, far) = (place(t, i), stretch(t.data[i].layer.depth(), t.spacing()));
    asked.extend(
        WAYS.into_iter()
            .flat_map(|w| {
                (1..=if w[0] * w[1] == 0 { far } else { 1 }).map(move |n| w.map(|v| v * n))
            })
            .filter_map(|w| {
                walk.at(
                    std::array::from_fn(|a| here[a] + (w[a] << t.level)),
                    t.level,
                )
            }),
    );
}
fn lay(map: &Atlas, k: usize) -> &Lay {
    map.patches[k].lay.as_ref().expect("somebody looked at it")
}
/// Take over the heights of a tile that changed since the last look.
fn look(map: &mut Atlas, k: usize, turn: u64) {
    let walls = map.site.walls();
    let t = &mut map.patches[k];
    let lay = t.lay.get_or_insert_with(|| {
        t.fresh.heights = CellMask::ALL;
        let none = [[0; SIDE]; 8];
        Box::new(Lay {
            heights: [0.; SIDE * SIDE],
            deep: [0.; SIDE * SIDE],
            drops: none,
            near: none,
            rubs: [f64::INFINITY; SIDE * SIDE],
            stale: CellMask::ALL,
            packing_deg: f64::NAN,
            least: f64::INFINITY,
            leans: [0.; SIDE * SIDE],
            around: [NOWHERE; 9],
            geometry: u64::MAX,
            looked: 0,
            changed: 0,
            dropped: 0,
            neared: 0,
            leaned: 0,
            known: 0,
        })
    });
    if std::mem::replace(&mut lay.looked, turn) == turn {
        return;
    }
    let key = t.key;
    let measure = |i: usize| {
        let c = &t.data[i].layer;
        let beyond = walls.is_some_and(|[low, high]| {
            let at = add(
                key.map(|k| k * SIDE as i128),
                (i % SIDE) as i128,
                (i / SIDE) as i128,
            );
            (0..2).any(|k| at[k] < low[k] || at[k] >= high[k])
        });
        (
            if beyond { f64::NAN } else { c.height() },
            if c.loose_depth() <= 0. {
                -1.
            } else {
                c.depth()
            },
        )
    };
    lay.stale.extend(t.fresh.heights);
    for i in std::mem::take(&mut t.fresh.heights).iter() {
        let (height, deep) = measure(i);
        if lay.heights[i].to_bits() != height.to_bits() {
            (lay.heights[i], lay.changed) = (height, turn);
        }
        if std::mem::replace(&mut lay.deep[i], deep).to_bits() != deep.to_bits() {
            lay.changed = turn;
        }
        let least = t.data[i].layer.least_friction();
        if deep >= 0. && least < lay.least {
            (lay.least, lay.changed) = (least, turn);
        }
    }
    debug_assert!(
        (0..SIDE * SIDE).all(|i| {
            let (height, deep) = measure(i);
            lay.heights[i].to_bits() == height.to_bits()
                && lay.deep[i] == deep
                && (deep < 0. || lay.least <= t.data[i].layer.least_friction())
        }),
        "nobody told of a new height in {key:?}"
    );
}
/// Those of the tiles around one that are there.
fn some(around: [u32; 9]) -> impl Iterator<Item = usize> {
    around
        .into_iter()
        .filter(|&n| n != NOWHERE)
        .map(|n| n as usize)
}
fn own(map: &mut Atlas, k: usize) -> &mut Lay {
    map.patches[k].lay.as_mut().expect("somebody looked at it")
}
/// Get to know these tiles and all that lies around them.
fn survey(
    map: &mut Atlas,
    tiles: &mut Vec<usize>,
    rows: &mut Vec<(usize, [[u16; SIDE]; 8])>,
    turn: u64,
) {
    tiles.sort_unstable();
    tiles.dedup();
    tiles.retain(|&k| map.patches[k].lay.as_ref().is_none_or(|l| l.known != turn));
    rows.clear();
    for &k in &*tiles {
        for k in some(beside(map, k, turn)) {
            let changed = some(beside(map, k, turn))
                .map(|n| lay(map, n).changed)
                .max()
                .unwrap_or(0);
            let lay = own(map, k);
            if lay.dropped <= changed {
                lay.dropped = turn + 1;
                rows.push((k, Default::default()));
            }
        }
    }
    let land = &*map;
    crate::workers::each(rows, 4, |_, (k, rows)| {
        *rows = drops(land, &lay(land, *k).around)
    });
    for (k, rows) in rows.drain(..) {
        own(map, k).drops = rows;
    }
    for &k in &*tiles {
        let last = some(lay(map, k).around)
            .map(|n| lay(map, n).dropped)
            .max()
            .unwrap_or(0);
        let lay = own(map, k);
        if lay.neared <= last {
            lay.neared = turn + 2;
            rows.push((k, Default::default()));
        }
        lay.known = turn;
    }
    let land = &*map;
    crate::workers::each(rows, 4, |_, (k, rows)| {
        *rows = near(land, &lay(land, *k).around)
    });
    for (k, rows) in rows.drain(..) {
        own(map, k).near = rows;
    }
}
/// The tiles around one, all of them looked at.
fn beside(map: &mut Atlas, k: usize, turn: u64) -> [u32; 9] {
    look(map, k, turn);
    let geometry = map.geometry;
    if lay(map, k).geometry != geometry {
        let key = map.patches[k].key;
        let around = std::array::from_fn(|n| {
            match map.ids.get(&add(key, n as i128 % 3 - 1, n as i128 / 3 - 1)) {
                Some(&k) if map.patches[k].active && map.patches[k].level == 0 => k as u32,
                _ => NOWHERE,
            }
        });
        let lay = map.patches[k].lay.as_mut().expect("somebody looked at it");
        (
            lay.around,
            lay.geometry,
            lay.dropped,
            lay.neared,
            lay.leaned,
        ) = (around, geometry, 0, 0, 0);
    }
    let around = lay(map, k).around;
    for n in around.into_iter().filter(|&n| n != NOWHERE) {
        look(map, n as usize, turn);
    }
    around
}
/// How much the ground leans in those of some tiles that were surveyed, and the friction
/// there and all around.
fn lean_all(
    map: &mut Atlas,
    tiles: &[usize],
    leans: &mut Vec<(usize, [f64; SIDE * SIDE])>,
    turn: u64,
    pores: &soil::pores::PoreParams,
) {
    leans.clear();
    for &k in tiles {
        if map.patches[k].level != 0 {
            continue;
        }
        let around = lay(map, k).around;
        for n in some(around) {
            let t = &mut map.patches[n];
            let lay = t.lay.as_mut().expect("somebody looked at it");
            if lay.packing_deg != pores.packing_deg {
                lay.stale = CellMask::ALL;
                lay.packing_deg = pores.packing_deg;
            }
            for i in std::mem::take(&mut lay.stale).iter() {
                lay.rubs[i] = if lay.deep[i] < 0. {
                    f64::INFINITY
                } else {
                    t.data[i].friction_with(pores)
                };
            }
        }
        let last = some(around).map(|n| lay(map, n).changed).max().unwrap_or(0);
        if lay(map, k).leaned <= last {
            leans.push((k, [0.; SIDE * SIDE]));
        }
    }
    let land = &*map;
    crate::workers::each(leans, 1, |_, (k, out)| {
        let own = lay(land, *k);
        *out = std::array::from_fn(|i| {
            if own.deep[i] < 0. {
                0.
            } else {
                self::leans(land, *k, i)
            }
        });
    });
    for (k, leans) in leans.drain(..) {
        let lay = own(map, k);
        (lay.leans, lay.leaned) = (leans, turn + 1);
    }
}
/// Where the ground in the middle of a block of tiles falls by more than the least friction of its soil.
fn drops(map: &Atlas, around: &[u32; 9]) -> [[u16; SIDE]; 8] {
    // One more cell on each side.
    const WIDE: usize = SIDE + 2;
    let mut h = [f64::NAN; WIDE * WIDE];
    let span = |v: usize| [0..1, 1..SIDE + 1, SIDE + 1..WIDE][v].clone();
    for (n, &k) in around.iter().enumerate().filter(|n| *n.1 != NOWHERE) {
        let from = &lay(map, k as usize).heights;
        for j in span(n / 3) {
            for i in span(n % 3) {
                h[j * WIDE + i] = from[(j + SIDE - 1) % SIDE * SIDE + (i + SIDE - 1) % SIDE];
            }
        }
    }
    let rubs = around
        .iter()
        .filter(|&&k| k != NOWHERE)
        .map(|&k| lay(map, k as usize).least)
        .fold(f64::INFINITY, f64::min);
    WAYS.map(|way| {
        let least = (1. - 1e-9) * rubs * width(crate::CELL, way);
        let next = way[0] + way[1] * WIDE as i128;
        std::array::from_fn(|z| {
            let at = (z + 1) * WIDE + 1;
            let (here, there) = (&h[at..][..SIDE], &h[(at as i128 + next) as usize..][..SIDE]);
            here.iter()
                .zip(there)
                .rev()
                .fold(0, |row, (a, b)| row << 1 | u16::from(a - b > least))
        })
    })
}
/// Which cells in the middle of a block of tiles have a drop within reach along each way.
fn near(map: &Atlas, around: &[u32; 9]) -> [[u16; SIDE]; 8] {
    const WIDE: usize = 2 * SIDE;
    std::array::from_fn(|d| {
        // Four tiles are all that a line from the middle gets into.
        let way = WAYS[d];
        let ahead = way.map(|w| if w < 0 { 0 } else { 1 });
        let part = |x: usize, n: usize| match around[3 * (n / SIDE + ahead[1]) + ahead[0] + x] {
            NOWHERE => 0,
            k => u32::from(lay(map, k as usize).drops[d][n % SIDE]),
        };
        let mut rows: [u32; WIDE] = std::array::from_fn(|n| part(0, n) | part(1, n) << SIDE);
        // Twice as far with each turn.
        for far in [1, 2, 4, 8] {
            let slid = |v: u32| match way[0] {
                1 => v >> far,
                -1 => v << far,
                _ => v,
            };
            for n in 0..WIDE {
                let n = if way[1] < 0 { WIDE - 1 - n } else { n };
                if let Some(&next) = rows.get((n as i128 + way[1] * far as i128) as usize) {
                    rows[n] |= slid(next);
                }
            }
        }
        std::array::from_fn(|z| (rows[z + SIDE * (1 - ahead[1])] >> (SIDE * (1 - ahead[0]))) as u16)
    })
}
impl Lay {
    /// The ways along which a face may lie close to a cell.
    #[inline]
    fn steps(&self, i: usize) -> u8 {
        ways(&self.near, i)
    }
}
/// The ways along which the next cell lies in another tile of `n` by `n` cells.
fn leaves(i: usize, n: usize) -> u8 {
    let out = |v: usize, w: i128| w < 0 && v == 0 || w > 0 && v + 1 == n;
    (0..8).fold(0, |ways, d| {
        ways | u8::from(out(i % n, WAYS[d][0]) || out(i / n, WAYS[d][1])) << d
    })
}
#[inline]
fn ways(rows: &[[u16; SIDE]; 8], i: usize) -> u8 {
    (0..8).fold(0, |ways, d| {
        ways | ((rows[d][i / SIDE] >> (i % SIDE) & 1) as u8) << d
    })
}
/// The height so many cells from one of a tile that was surveyed, up to 16 along each axis.
#[inline]
fn top(map: &Atlas, k: usize, i: usize, to: [i128; 2]) -> Option<f64> {
    row(map, k, i, to, |l| &l.heights).filter(|h| !h.is_nan())
}
/// What the row of a tile says there.
#[inline]
fn row(
    map: &Atlas,
    k: usize,
    i: usize,
    [x, z]: [i128; 2],
    of: impl Fn(&Lay) -> &[f64; SIDE * SIDE],
) -> Option<f64> {
    let [x, z] = [(i % SIDE) as i64 + x as i64, (i / SIDE) as i64 + z as i64]
        .map(|v| (v + SIDE as i64) as usize);
    let own = lay(map, k);
    let from = match z / SIDE * 3 + x / SIDE {
        4 => own,
        n => match own.around[n] {
            NOWHERE => return None,
            k => lay(map, k as usize),
        },
    };
    Some(of(from)[z % SIDE * SIDE + x % SIDE])
}
/// Whether a slab of a column stands whatever the soil is, because the ground leans
/// too little.
fn gentle(map: &Atlas, k: usize, i: usize, pores: &soil::pores::PoreParams) -> bool {
    let steepest = leans(map, k, i);
    let c = &map.patches[k].data[i];
    steepest < SOAKED
        || steepest < stands(c, c.layer.least_friction())
        || steepest < stands(c, c.friction_with(pores))
}
fn leans(map: &Atlas, k: usize, i: usize) -> f64 {
    let own = lay(map, k);
    steepest(own.heights[i], crate::CELL, own.deep[i], |to| {
        top(map, k, i, to)
    })
}
/// How much the ground around a column leans at most, for a slab of any thickness.
fn steepest(h: f64, dx: f64, depth: f64, mut height: impl FnMut([i128; 2]) -> Option<f64>) -> f64 {
    (1..=stretch(depth, dx))
        .map(|far| {
            let [x, z] = slopes(h, dx, far, &mut height).map(|s| s.0);
            x * x + z * z
        })
        .fold(0., f64::max)
        .sqrt()
}
/// The slope up to which nothing in a column slides, by the friction of its grains alone.
fn stands(c: &GroundCell, rubs: f64) -> f64 {
    let rubs = (1. - 1e-9) * rubs;
    if c.env.ground_water() <= 0. {
        return rubs;
    }
    // Over the plane of a wedge the weight counts by its cosine and the pressure in full:
    // tan = rubs (1 - LIFTS (1 + tan²)). On a long slope it stands a little steeper.
    if rubs > 0. {
        ((1. + 4. * LIFTS * (1. - LIFTS) * rubs * rubs).sqrt() - 1.) / (2. * LIFTS * rubs)
    } else {
        0.
    }
}
/// Slope of the ground around a column and of the water in it, over a stretch as long as
/// a slab is thick.
fn lean(map: &Atlas, (k, i): (usize, usize), flat: bool, ground: &Strata, depth: f64) -> [f64; 2] {
    let t = &map.patches[k];
    let (here, dx) = (place(t, i), t.spacing());
    let mut walk = Walk::new(map);
    let mut at = |[x, z]: [i128; 2]| {
        walk.at(add(here, x << t.level, z << t.level), t.level)
            .map(|(k, i)| &map.patches[k].data[i])
    };
    let far = stretch(depth, dx);
    let h = t.data[i].layer.height();
    let found = if flat {
        slopes(h, dx, far, |to| top(map, k, i, to))
    } else {
        slopes(h, dx, far, |to| at(to).map(|c| c.layer.height()))
    };
    let steep = found[0].0.hypot(found[1].0);
    // Without water in the slab nobody asks how that leans.
    if ground.water(depth) * ground.yields() == 0. {
        return [steep, 0.];
    }
    let w0 = t.data[i].water_height();
    [
        steep,
        along(found.map(|(slope, sides)| {
            let mut falls = sides.into_iter().flatten().map(|to| {
                (at(to).expect("its height was there").water_height() - w0)
                    / ((to[0] + to[1]) as f64 * dx)
            });
            [
                slope,
                match [falls.next(), falls.next()] {
                    [Some(a), Some(b)] => 0.5 * (a + b),
                    [Some(a), None] => a,
                    _ => 0.,
                },
            ]
        })),
    ]
}
/// How far it is from the middle of a cell to that of the next one along a way.
fn width(cell: f64, way: [i128; 2]) -> f64 {
    let width = cell * (way[0].abs() + way[1].abs()) as f64;
    if way[0] != 0 && way[1] != 0 {
        width / 2. * std::f64::consts::SQRT_2
    } else {
        width
    }
}
/// Slope of the ground along each axis over up to `far` cells of a width to both sides
/// of a height, and on which cell each side was measured.
fn slopes(
    h0: f64,
    dx: f64,
    far: i128,
    mut height: impl FnMut([i128; 2]) -> Option<f64>,
) -> [(f64, [Option<[i128; 2]>; 2]); 2] {
    [0, 1].map(|axis| {
        // As far as there is ground at this level of detail.
        let sides = [1, -1].map(|sign| {
            (1..=far).rev().find_map(|n| {
                let mut to = [0; 2];
                to[axis] = sign * n;
                Some((to, (height(to)? - h0) / (sign as f64 * n as f64 * dx)))
            })
        });
        let slope = match sides {
            [Some((_, a)), Some((_, b))] => {
                if a * b > 0. {
                    a.abs().min(b.abs()).copysign(a)
                } else {
                    0.
                }
            }
            [Some((_, a)), None] | [None, Some((_, a))] => a,
            _ => 0.,
        };
        (slope, sides.map(|s| s.map(|s| s.0)))
    })
}
/// Columns over which the slope counts for a slab of a thickness.
fn stretch(depth: f64, dx: f64) -> i128 {
    ((depth / dx).ceil() as i128).clamp(1, 8)
}
/// Heights of the ground and of the water in it.
pub(super) fn heights(c: &GroundCell) -> [f64; 2] {
    [c.layer.height(), c.water_height()]
}
/// How steeply water falls the way that the ground falls, from the slopes of both
/// along each axis. Water that runs into a heap does not push it apart.
pub(super) fn along(slopes: [[f64; 2]; 2]) -> f64 {
    let [[a, u], [b, v]] = slopes;
    let steep = a.hypot(b);
    if steep > 0. {
        ((a * u + b * v) / steep).max(0.)
    } else {
        0.
    }
}

#[cfg(test)]
mod tests {
    use super::{BankParams, SIDE, add};
    use crate::*;
    const LOAM: [f64; 4] = [0., 0., 1., 0.];
    const SAND: [f64; 4] = [0., 1., 0., 0.];
    fn wait(w: &mut Domain, seconds: f64) {
        for _ in 0..(60. * seconds) as usize {
            w.step_empty(1. / 60., Location::ZERO);
        }
    }
    fn at(x: f64) -> Location {
        Location::new(x, 0., 0.1)
    }
    /// A vertical cut, high to the left of 0 and with a floor to its right.
    fn cut(soil: [f64; 4], high: f64, moisture: f64) -> Domain {
        let ground = move |[x, _]: [f64; 2]| {
            let height = if x < 0. { 1. + high } else { 1. };
            Column {
                height,
                soil: soil.map(|s| s * height),
                moisture,
                ..Default::default()
            }
        };
        let mut w = Domain::new_box(ground, [[-4., -0.5], [4., 0.5]]);
        // Somebody walks along the edge.
        for t in &mut w.bed.map.patches {
            for i in 0..t.data.len() {
                t.disturb(i);
            }
        }
        w
    }
    fn stock(w: &Domain) -> [f64; 5] {
        let i = w.inventory();
        let m = i.minerals_m3;
        [i.water_equivalent_m3(), m[0], m[1], m[2], m[3]]
    }

    /// Damp soil that is poured onto one spot, bit by bit as with the tool, ends as a cone
    /// and not as a tower, and all of it is there.
    #[test]
    fn poured_soil_lies_as_a_heap_and_not_as_a_tower() {
        for (rate, material, most) in [
            (60., Material::Dirt, 50.),
            (60., Material::Sand, 46.),
            (60., Material::Mud, 45.),
            (15., Material::Dirt, 50.),
            (240., Material::Dirt, 50.),
        ] {
            let ground = |_: [f64; 2]| Column {
                soil: [0.03, 0.05, 0.42, 0.],
                moisture: 0.12,
                compaction: 0.4,
                ..Default::default()
            };
            let mut w = Domain::new_box(ground, [[-3., -3.], [3., 3.]]);
            let brush = Brush {
                tool: Tool::PourSoil,
                material,
                radius: 0.7,
                strength: 1.,
                moisture: 0.12,
            };
            let before = w.sample(at(2.8)).height;
            for _ in 0..(1.5 * rate) as usize {
                w.brush(at(0.), brush, 1. / rate);
                w.step_empty(1. / rate, Location::ZERO);
            }
            let poured = stock(&w);
            for _ in 0..(8. * rate) as usize {
                w.step_empty(1. / rate, Location::ZERO);
            }
            for (a, b) in poured.iter().zip(stock(&w)) {
                assert!((a - b).abs() < 1e-9, "{material:?}: {poured:?} and {b}");
            }
            let height = |x: f64| w.sample(at(x)).height - before;
            let mut steepest: f64 = 0.;
            for k in 0..17 {
                let x = 0.05 + 0.14 * f64::from(k);
                let drop = height(x) - height(x + 0.28);
                steepest = steepest.max((drop / 0.28).atan().to_degrees());
            }
            // Outwards it only goes down, without a trench around the top. What ran down
            // first left one of 3 to 8 cm when nothing more came loose behind it.
            for way in 0..8 {
                let (sin, cos) = (f64::from(way) * std::f64::consts::FRAC_PI_4).sin_cos();
                let mut lowest = f64::INFINITY;
                for k in 2..26 {
                    let r = 0.07 * f64::from(k);
                    let high = w.sample(Location::new(r * cos, 0., r * sin)).height - before;
                    assert!(
                        high < lowest + 0.02,
                        "{material:?}, {rate} a second: from {lowest} up to {high} m at {r} m, way {way}"
                    );
                    lowest = lowest.min(high);
                }
            }
            assert!(height(0.) > 0.3, "{material:?}: {} m high", height(0.));
            assert!(
                steepest < most,
                "{material:?} at {steepest} degrees, {} m high, {rate} a second",
                height(0.)
            );
        }
    }

    /// Needles and blades of soil that sticks, one cell wide and up to 30 cm high, in
    /// ground that somebody stirred: they end as lumps, at any rate, and nothing is lost.
    #[test]
    fn needles_and_blades_in_broken_ground_crumble_into_lumps() {
        for rate in [15., 60., 240.] {
            for (soil, moisture) in [(LOAM, 0.3), ([0.05, 0.05, 0.3, 0.6], 0.8)] {
                let ground = move |_: [f64; 2]| Column {
                    height: 1.,
                    soil,
                    moisture,
                    ..Default::default()
                };
                let mut w = Domain::new_box(ground, [[-2., -2.], [2., 2.]]);
                let map = &mut w.bed.map;
                map.refine([map.split.leaf(Location::new(0.1, 0., 0.1).cell)]);
                let n = map.leaves[0].n();
                let mut spikes = vec![];
                for (k, high) in [(5 + 5 * n, 0.3), (10 + 4 * n, 0.15)] {
                    spikes.push((k, high));
                }
                spikes.extend((3..12).map(|x| (x + 10 * n, 0.2)));
                for &(i, high) in &spikes {
                    let t = &mut map.leaves[0];
                    let deep = t.data[i].layer.loose_depth();
                    let share = 1. + high / t.data[i].layer.depth();
                    let layer = &mut t.data[i].layer;
                    layer.soil = layer.soil.map(|v| v * share);
                    assert!(layer.loose_depth() > deep);
                    t.data[i].sync();
                    t.disturb(i);
                    t.touch_cell(map.serial, i);
                }
                map.close(map.patches.len());
                let before = stock(&w);
                for _ in 0..(4. * rate) as usize {
                    w.step_empty(1. / rate, Location::ZERO);
                }
                let t = &w.bed.map.leaves[0];
                let h = |i: usize| t.data[i].layer.height();
                for i in (1..n - 1).flat_map(|z| (1..n - 1).map(move |x| x + n * z)) {
                    let [x, z] = [1, n].map(|to| h(i) - h(i - to).max(h(i + to)));
                    assert!(
                        x.max(z) < 1.1 * BankParams::default().lump * t.spacing(),
                        "{} m high at {i} and {rate} a second",
                        x.max(z)
                    );
                }
                for (a, b) in before.iter().zip(stock(&w)) {
                    assert!((a - b).abs() < 1e-9, "{before:?} and {b}");
                }
            }
        }
    }

    #[test]
    fn a_cut_stands_until_it_is_too_high_and_then_breaks_in_a_slab() {
        for (soil, moisture, low, high) in [(LOAM, 0.3, 2., 5.), (SAND, 0.3, 0.2, 0.6)] {
            let mut w = cut(soil, low, moisture);
            wait(&mut w, 2.);
            assert!(
                (w.sample(at(-0.1)).height - 1. - low).abs() < 1e-9,
                "{low} m of {soil:?} fell"
            );
            let mut w = cut(soil, high, moisture);
            let before = stock(&w);
            wait(&mut w, 15.);
            // The edge went down and lies on the floor, and far behind it nothing moved.
            let edge = w.sample(at(-0.1)).height - 1.;
            assert!(
                edge < 0.8 * high,
                "{high} m of {soil:?} still {edge} m high at the edge"
            );
            assert!(w.sample(at(0.3)).height > 1.02);
            assert!((w.sample(at(-3.9)).height - 1. - high).abs() < 1e-9);
            // A bank as high as a house crumbles on for half a minute.
            for _ in 0..45 {
                if w.bed.map.patches.iter().any(|t| t.soil_active) {
                    wait(&mut w, 1.);
                }
            }
            assert!(
                !w.bed.map.patches.iter().any(|t| t.soil_active),
                "{soil:?} never came to rest"
            );
            for (a, b) in before.into_iter().zip(stock(&w)) {
                assert!((a - b).abs() < 1e-9, "{a} became {b}");
            }
        }
    }

    /// Sand 60 cm deep on rock at 27 degrees, held at its foot by a wall of rock,
    /// with ground water up to a share of its depth.
    fn hill(share: f64) -> Domain {
        const FALL: f64 = 0.5;
        let ground = move |[x, _]: [f64; 2]| {
            let bed = -FALL * x;
            let soil = if x < 5. { 0.6 } else { 0. };
            let height = if (5. ..5.3).contains(&x) {
                bed + 0.6
            } else if x >= 5.3 {
                bed - 1.
            } else {
                bed + soil
            };
            Column {
                height,
                soil: [0., soil, 0., 0.],
                moisture: 0.3,
                water_level: (x < 5.).then_some(bed + share * soil),
                ..Default::default()
            }
        };
        Domain::new_box(ground, [[-3., -0.14], [7., 0.14]])
    }
    /// How far the middle of the slope went, m.
    fn way(w: &Domain) -> f64 {
        w.sample(at(1.)).transport[0]
    }

    #[test]
    fn a_soaked_bank_slides_by_itself_as_far_as_one_that_somebody_woke() {
        // The infinite slope with these numbers lets it go at 0.46 of its depth.
        let ends = [false, true].map(|woken| {
            let mut w = hill(0.6);
            if woken {
                for t in &mut w.bed.map.patches {
                    for i in 0..t.data.len() {
                        t.disturb(i);
                    }
                }
            }
            let before = stock(&w);
            wait(&mut w, 12.);
            for (a, b) in before.into_iter().zip(stock(&w)) {
                assert!((a - b).abs() < 1e-9, "{a} became {b}");
            }
            way(&w)
        });
        assert!(ends[1] > 0.5, "woken by hand it went {} m", ends[1]);
        assert!((ends[0] / ends[1] - 1.).abs() < 0.1, "{ends:?}");
        let mut w = hill(0.3);
        for t in &mut w.bed.map.patches {
            for i in 0..t.data.len() {
                t.disturb(i);
            }
        }
        wait(&mut w, 12.);
        assert!(way(&w) < 0.01, "the drier one went {} m", way(&w));
    }

    /// Soaked ground with steps of 15 cm to 1.4 m that run askew over the borders of the tiles,
    /// some of them bare rock at the edge. No face is longer than somebody looks.
    #[test]
    fn a_wet_tile_finds_all_that_each_of_its_columns_would() {
        use super::{Look, Network, lean, lean_all, may_ask, survey};
        let ground = |[x, z]: [f64; 2]| {
            let (a, b) = ((0.6 * x + 0.25 * z) / 2.3, (0.2 * x - 0.7 * z) / 1.7);
            let height = 2.
                + (0.5 + 0.2 * (0.7 * x).sin()) * a.floor().rem_euclid(3.)
                + 0.15 * b.floor().rem_euclid(2.)
                + 0.02 * (3. * x).sin();
            let rock = (x - 1.3).hypot(z + 0.7) < 1.5;
            let soil = if rock {
                0.
            } else {
                1.2 + 0.3 * (1.1 * z).cos()
            };
            let clay = 0.5 + 0.5 * (0.9 * x + 0.4 * z).sin();
            Column {
                height,
                soil: [0., 0., soil * (1. - clay), soil * clay],
                moisture: 0.9,
                water_level: Some(height - 0.1),
                ..Default::default()
            }
        };
        let mut w = Domain::new_empty(ground);
        w.step_empty(1. / 60., Location::ZERO);
        let map = &mut w.bed.map;
        let mut network = Network::default();
        network.build(map);
        let runs = vec![false; network.nodes];
        let (mut all, mut steps) = (0, 0);
        for k in 0..map.patches.len() {
            if !map.patches[k].active {
                continue;
            }
            let turn = k as u64 + 1;
            let mut found = [true, false].map(|short| {
                let mut look = Look {
                    turn,
                    ..Default::default()
                };
                if short {
                    let flat = map.patches[k].level == 0;
                    survey(
                        map,
                        &mut flat.then_some(k).into_iter().collect(),
                        &mut vec![],
                        turn,
                    );
                    lean_all(
                        map,
                        &[k],
                        &mut vec![],
                        turn,
                        &oxel_soil::pores::PoreParams::default(),
                    );
                    look.soaks(map, &runs, k, BankParams::default().fails);
                } else {
                    for i in 0..map.patches[k].data.len() {
                        if !may_ask(map, &runs, (k, i)) {
                            continue;
                        }
                        let ground = look.ground(map, (k, i));
                        if let Some(depth) =
                            ground.slab(|depth| lean(map, (k, i), false, &ground, depth))
                        {
                            look.failed.push((k, i, depth));
                        }
                        let slabs = look.failed.len();
                        if ground.sticks() {
                            look.faces(
                                map,
                                (k, i),
                                ground.friction,
                                false,
                                u8::MAX,
                                BankParams::default().fails,
                            );
                        }
                        steps += look.failed.len() - slabs;
                    }
                }
                look.failed
                    .drain(..)
                    .map(|(k, i, _)| (k, i))
                    .collect::<std::collections::BTreeSet<_>>()
            });
            all += found[1].len();
            let [short, full] = &mut found;
            // What only stands beside it got no wetter, and has its own turn.
            full.retain(|at| at.0 == k && !short.contains(at));
            assert!(
                full.is_empty(),
                "tile {:?} at level {} overlooks {full:?}",
                map.patches[k].key,
                map.patches[k].level
            );
        }
        assert!(
            all > 200 && steps > 200,
            "{all} columns and {steps} at steps are too few to tell"
        );
    }

    #[test]
    fn dry_sand_does_not_stand_at_all() {
        let mut w = cut(SAND, 0.3, 0.);
        wait(&mut w, 3.);
        let slope = (w.sample(at(-0.35)).height - w.sample(at(0.35)).height) / 0.7;
        assert!(slope < 0.66, "{slope}");
    }

    /// Digging a trench or cutting beside a poured pile leaves steep cut faces intact
    /// without isolated one-cell spikes higher than all four neighbours.
    #[test]
    fn digging_leaves_no_isolated_peaks_beside_the_cut() {
        for (label, soil, moisture, material) in [
            ("damp dirt", [0.03, 0.05, 0.42, 0.], 0.25, Material::Dirt),
            ("dry dirt", [0.03, 0.05, 0.42, 0.], 0.05, Material::Dirt),
            ("wet sand", [0., 0.5, 0., 0.], 0.35, Material::Sand),
            ("mud", [0., 0.05, 0.15, 0.3], 0.75, Material::Mud),
        ] {
            let ground = move |_: [f64; 2]| Column {
                height: 0.5,
                soil,
                moisture,
                compaction: 0.3,
                ..Default::default()
            };
            let mut w = Domain::new_box(ground, [[-2.5, -2.5], [2.5, 2.5]]);
            let pour = Brush {
                tool: Tool::PourSoil,
                material,
                radius: 0.6,
                strength: 0.8,
                moisture,
            };
            let dig = Brush {
                tool: Tool::Excavate,
                material,
                radius: 0.5,
                strength: 0.9,
                moisture: 0.,
            };
            for _ in 0..45 {
                w.brush(Location::new(-0.3, 0., 0.), pour, 1. / 60.);
                w.step_empty(1. / 60., Location::ZERO);
            }
            for _ in 0..45 {
                w.brush(Location::new(0.35, 0., 0.), dig, 1. / 60.);
                w.step_empty(1. / 60., Location::ZERO);
            }
            wait(&mut w, 6.);
            // Check every refined leaf cell (including borders) for isolated 4-sided peaks.
            let map = &w.bed.map;
            let mut max_peak = 0_f64;
            for leaf in &map.leaves {
                let n = leaf.n();
                let corner = leaf.key.map(|v| v * SIDE as i128);
                for i in 0..leaf.data.len() {
                    let h = leaf.data[i].layer.height();
                    let at = [i % n, i / n];
                    let mut min_drop = f64::INFINITY;
                    let mut all = true;
                    for (axis, way) in [(0, -1_i128), (0, 1), (1, -1), (1, 1)] {
                        let to = at[axis] as i128 + way;
                        let other_h = if (0..n as i128).contains(&to) {
                            let [x, z] = if axis == 0 {
                                [to as usize, at[1]]
                            } else {
                                [at[0], to as usize]
                            };
                            Some(leaf.data[x + n * z].layer.height())
                        } else {
                            let mut c = add(corner, at[0] as i128, at[1] as i128);
                            c[axis] += way;
                            map.spot(c)
                                .map(|s| map.sheet(s.sheet).data[s.cell].layer.height())
                        };
                        match other_h {
                            Some(oh) => min_drop = min_drop.min(h - oh),
                            None => all = false,
                        }
                    }
                    if all && min_drop > 0. {
                        max_peak = max_peak.max(min_drop);
                    }
                }
            }
            assert!(
                max_peak < 0.04,
                "{label}: isolated peak {max_peak:.4} m above all four neighbours"
            );
        }
    }

    /// Changing `BankParams::peak` through a `Board` order changes whether an isolated
    /// four-sided peak on the border of a refined leaf in the outer half of a box crumbles.
    #[test]
    fn bank_params_order_changes_peak_crumbling_in_outer_leaf() {
        use oxel_systems::params::{Board, Order, Tuned, Value};
        let run = |peak_aspect: f64| {
            let ground = |_: [f64; 2]| Column {
                soil: [0., 0.5, 0.1, 0.],
                moisture: 0.25,
                compaction: 0.,
                ..Default::default()
            };
            let mut w = Domain::new_box(ground, [[-2.5, -2.5], [2.5, 2.5]]);
            let mut tuned = Tuned::new(w.bank_params());
            let mut board = Board::default();
            board.read(&mut tuned);
            let order = Order::Set("peak crumble aspect".into(), Value::Number(peak_aspect));
            assert_eq!(order.obey(&mut tuned), []);
            w.set_bank_params(*tuned);
            // Refine leaf [1, 1] in the outer half of the box (leaf keys 16..32, coarse 8..16).
            // Cell (15, 8) sits on the leaf's +X border so its +X neighbour leaf key is [32, 24],
            // outside the coarse [-18, 18) bounds unless converted through split.cell.
            let leaf_key = w.bed.map.split.leaf(Location::new(1.6, 0., 1.6).cell);
            w.bed.map.refine([leaf_key]);
            let leaf_idx = w.bed.map.leaf_ids[&leaf_key];
            let sheet = w.bed.map.patches.len() + leaf_idx;
            let n = w.bed.map.leaves[leaf_idx].n();
            let cell = (n - 1) + (n / 2) * n;
            let wide = w.bed.map.leaves[leaf_idx].spacing();
            let serial = w.bed.map.serial;
            let leaf = &mut w.bed.map.leaves[leaf_idx];
            // Raise by 1.15 * wide: below ridge (1.25) and between peak = 0.5 and peak = 1.45.
            let add_h = 1.15 * wide;
            let share = 1. + add_h / leaf.data[cell].layer.depth();
            leaf.data[cell].layer.soil = leaf.data[cell].layer.soil.map(|v| v * share);
            leaf.data[cell].sync();
            leaf.disturb(cell);
            leaf.touch_cell(serial, cell);
            w.bed.map.close(sheet);
            wait(&mut w, 3.);
            let leaf = &w.bed.map.leaves[leaf_idx];
            leaf.data[cell].layer.height() - leaf.data[cell - 1].layer.height()
        };
        let crumbled = run(0.5);
        let standing = run(1.45);
        assert!(
            standing > crumbled + 0.01,
            "Order::Set on BankParams::peak had no observable effect: crumbled={crumbled:.4} m, standing={standing:.4} m"
        );
    }

    /// A thin skin of rubble sliding over a column must not prevent a deeper saturated
    /// slab underneath from failing and running full-depth.
    #[test]
    fn thin_sliding_skin_does_not_mask_full_depth_slab_failure() {
        const FALL: f64 = 0.600860619;
        let ground = |[x, _]: [f64; 2]| {
            let bed = -x * FALL;
            let soil = if (0. ..4.6).contains(&x) { 0.65 } else { 0. };
            Column {
                height: if (4.6..4.9).contains(&x) {
                    bed + 0.65
                } else if x > 4.9 {
                    bed - 2.
                } else {
                    bed + soil
                },
                soil: [0., 0.89, 0.06, 0.05].map(|s| s * soil),
                compaction: 0.,
                moisture: 1.,
                water_level: (soil > 0.).then_some(bed + 0.55),
                ..Column::default()
            }
        };
        let mut w = Domain::new_box(ground, [[0., -0.14], [6., 0.14]]);
        let middle = Location::new(2.3, 0., 0.);
        // Seed a 1 cm sliding rubble skin across the slope before stepping so Bank::judge
        // sees partial running rubble on every saturated column.
        for t in &mut w.bed.map.patches {
            for i in 0..t.data.len() {
                if t.data[i].layer.depth() > 0.1 {
                    t.loosen(i, 0.01);
                }
            }
        }
        w.step_empty(1. / 60., Location::ZERO);
        let (k, i) = w.bed.map.index(middle.cell).expect("middle cell");
        let runs = w.bed.map.patches[k].rubble.runs(i);
        let deep = w.bed.map.patches[k].data[i].layer.depth();
        assert!(
            runs > 0.5 * deep,
            "full-depth slab stayed masked under 1 cm skin: runs={runs:.4} m, depth={deep:.4} m"
        );
    }

    /// Changing `BankParams::gentle` through a `Board` order changes whether a gentle
    /// broken wet-mud slope continues to crumble and slide.
    #[test]
    fn bank_params_order_changes_gentle_slope_cutoff() {
        use oxel_systems::params::{Order, Tuned, Value};
        let run = |gentle: f64| {
            // Wet mud just below pore-lift saturation (moisture 0.84, repose ~0.31) on a 0.40
            // slope: steep (0.40) > STARTS * repose (~0.34). At gentle = 0.10 it slides; at
            // gentle = 0.45 the gentle-slope cutoff skips it so the broken band stays put.
            let ground = |[x, _]: [f64; 2]| {
                let h = (0.45 + 0.40 * x).clamp(0.15, 0.95);
                Column {
                    height: h,
                    soil: [0., 0., 0., h],
                    moisture: 0.84,
                    compaction: 0.,
                    ..Default::default()
                }
            };
            let mut w =
                Domain::new_box_of(crate::Cells::Halved(0), ground, [[-1.5, -0.5], [1.5, 0.5]]);
            let mut tuned = Tuned::new(w.bank_params());
            let order = Order::Set("gentle slope cutoff".into(), Value::Number(gentle));
            assert_eq!(order.obey(&mut tuned), []);
            w.set_bank_params(*tuned);
            let at = Location::new(0.28, 0., 0.);
            let spot = w.bed.map.open(at).unwrap();
            let wide = w.bed.map.sheet(spot.sheet).spacing();
            let before = w.bed.map.sheet(spot.sheet).data[spot.cell].layer.height();
            for step in -4..=4 {
                let p = Location::new(step as f64 * wide, 0., 0.);
                if let Some(s) = w.bed.map.open(p) {
                    let h = w.bed.map.sheet(s.sheet).data[s.cell].layer.height();
                    let sheet = w.bed.map.sheet_mut(s.sheet);
                    sheet.rubble.breaks(s.cell, h, 0.5 * wide);
                    sheet.disturb(s.cell);
                }
            }
            wait(&mut w, 1.5);
            before - w.bed.map.sheet(spot.sheet).data[spot.cell].layer.height()
        };
        let slid = run(0.10);
        let held = run(0.45);
        assert!(
            slid > held + 1e-3,
            "Order::Set on BankParams::gentle had no observable effect: slid={slid:.5} m, held={held:.5} m"
        );
    }
}
