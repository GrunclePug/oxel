//! Ground that nothing touches any more, stored as its difference from the
//! generated ground. Untouched cells are restored from the signed procedural
//! key. This is an in-process backing store, never a dump of Rust struct bytes.
//!
//! Every lane counts whole steps of its own size, small enough that nobody can
//! see or feel one. Stocks keep their exact total in the tile: what rounding
//! leaves over lies as an even film on the cells that hold the stock. So a tile
//! under a veil of dust is its few films and nothing else. The ground is rounded
//! at the moment it is put away and only then, so that whoever still looks at it
//! sees the same as whoever comes back. Snow is brought up to that moment first,
//! and one time says for the whole tile how long it has rested.
//!
//! Only cells that are not as generated belong to the record. All others stay
//! generated to the last bit and share neither the films nor that time, so that
//! the weather can go on from the start in them.
use crate::{
    CELL, Inventory,
    atlas::{CellMask, Kept, Patch},
    ground::GroundCell,
    site::Site,
};
use oxel_hydro::{Cell, Column};
use oxel_soil::Layer;
use std::sync::Arc;

const CELLS: usize = crate::atlas::SIDE * crate::atlas::SIDE;
const STOCKS: usize = 20;
const LABELS: usize = 30;
const REST: usize = 17;

/// Steps of the stocks as depths in m, in the order of [`lanes`]. A restored
/// cell is off by less than one step and the tile by nothing.
const STOCK: [f64; STOCKS] = {
    // Soil: 1/130 of a grain of 4 mm, 0.7 % of its optical cover.
    const S: f64 = 1. / 32768.;
    // Water in pores, ice, liquid in snow, free water: 15 um. Less than what
    // a sheet of water needs to flow, and 2 % of the cover of thin snow.
    const W: f64 = 1. / 65536.;
    // Suspended grains: 1 um, which is 7 mg/l in 0.2 m of water.
    const L: f64 = 1. / 1048576.;
    [S, S, S, S, W, W, W, W, L, L, L, L, L, L, L, L, L, L, L, L]
};
const PORES: usize = 4;
const SWE: usize = 5;
const PACKING: usize = 2;
const PRESSED: usize = 5;
const SNOW_DEPTH: usize = 6;
const BOND: usize = 8;
const GRAIN: usize = 9;
const TRAVEL: usize = 10;
const DRIFT: usize = 13;
const PAVING: usize = 15;
const SOAK: usize = 21;
#[cfg(test)]
const FRONT: usize = 22;
const FIRMNESS: usize = 29;
/// Step, least and greatest value of everything that is no stock, in the order
/// of [`lanes`]. A restored cell is off by half a step at most.
const LABEL: [(f64, f64, f64); LABELS] = {
    const INF: f64 = f64::INFINITY;
    // Material labels only place the grain of a surface: 2 mm, half a grain,
    // and 0.4 degrees in the direction of a label face.
    const T: (f64, f64, f64) = (1. / 512., -INF, INF);
    // Grains that dim the water, as fine as the grains themselves.
    const C: (f64, f64, f64) = (1. / 1048576., 0., INF);
    [
        // Rock, as fine as soil, because heights add them up.
        (1. / 32768., -INF, INF),
        // Share of saturation: 0.1 % moves no strength and no colour.
        (1. / 512., 0., 1.),
        // Packing: 0.1 %, which is 0.1 mm of height on 0.5 m of soil.
        (1. / 512., 0., 1.),
        // Wheel passes: one more adds 5.5 % of strength at most, so this is 0.7 %.
        (1. / 8., 0., INF),
        // Sinkage: a quarter of a millimetre under a tyre.
        (1. / 2048., -INF, INF),
        // What loads took from the snow, and the depth it has beyond what that
        // leaves of generated snow: an eighth of a millimetre. Bonds hold with
        // the fifth power of density, so this is 0.6 % of 10 cm of snow.
        (1. / 8192., 0., INF),
        (1. / 8192., 0., INF),
        // Snow in deg C: a ten millionth of the heat that melts it. Most snow is
        // as cold as the air, so this costs next to nothing.
        (1. / 65536., -INF, 0.),
        // Bonds, as a share of full ones. Broken ones hold a tenth of that, so
        // this is 2 % of their strength and less of any other.
        (1. / 512., 0., 1.),
        // Snow grains: 8 um, which is 1 % of the strength of new ones.
        (1. / 131072., 0., INF),
        T,
        T,
        T,
        T,
        T,
        // Paving and rock under the soil: one step of an 8 bit colour.
        (1. / 256., 0., 1.),
        (1. / 256., 0., INF),
        (1. / 256., 0., INF),
        C,
        C,
        C,
        // The part of the water in the pores that still sinks, as fine as all
        // of it, and how deep it is: half a millimetre.
        (1. / 65536., 0., INF),
        (1. / 2048., 0., INF),
        // Share of the pores that was wet before, like moisture.
        (1. / 512., 0., 1.),
        // Grass, dry grass, moss, litter and crowns: one step of an 8 bit colour.
        (1. / 256., 0., 1.),
        (1. / 256., 0., 1.),
        (1. / 256., 0., 1.),
        (1. / 256., 0., 1.),
        (1. / 256., 0., 1.),
        // Added structural/root/stone cone index: 1 kPa step (~0.1 % of forest till).
        (1024., 0., INF),
    ]
};
#[cfg(test)]
const NAME: [&str; STOCKS + LABELS] = [
    "gravel",
    "sand",
    "dirt",
    "mud",
    "pores",
    "ice",
    "snow liquid",
    "water",
    "load 0",
    "load 1",
    "load 2",
    "load 3",
    "load 4",
    "load 5",
    "load 6",
    "load 7",
    "load 8",
    "load 9",
    "load 10",
    "load 11",
    "rock",
    "moisture",
    "packing",
    "passes",
    "rut",
    "pressed",
    "snow depth",
    "snow temp",
    "bond",
    "grain",
    "travel x",
    "travel y",
    "travel z",
    "drift x",
    "drift z",
    "paving",
    "hardness",
    "joints",
    "murk 0",
    "murk 1",
    "murk 2",
    "soak",
    "front",
    "damp",
    "grass",
    "dry grass",
    "moss",
    "litter",
    "crowns",
    "firmness",
];
/// Fresh snow on ground that had none, as a share of the density of water.
const FRESH: f64 = 0.15;
/// No snow is denser than ice.
const ICE: f64 = 0.917;

struct Lanes<'a> {
    stocks: [&'a mut f64; STOCKS],
    labels: [&'a mut f64; LABELS],
    /// Not stored. Speeds and loads are over where nothing moves any more, and
    /// the rest follows from what is stored.
    rest: [&'a mut f64; REST],
}
// Exhaustive destructuring forces an explicit choice if a solver adds a
// physical lane. Occupancy belongs to the current hull contact, never to a
// persistent liquid reservoir.
fn lanes(c: &mut GroundCell) -> Lanes<'_> {
    let GroundCell {
        layer,
        env,
        asphalt,
        turf: [green, dry, moss, litter],
        crowns,
        snow_drift: [dx, dz],
        substrate: [rock, joint],
    } = c;
    let Layer {
        bed,
        soil: [s0, s1, s2, s3],
        velocity: [ux, uz],
        travel: [tx, ty, tz],
        moisture,
        compaction,
        passes,
        rut,
        confinement,
        firmness,
    } = layer;
    let Column {
        water,
        displacement: _,
        displacement_level_m: _,
        previous_displacement: _,
        soil: [i0, i1, i2, i3],
        pore_water,
        soak,
        front,
        damp,
        snow_depth,
        snow_swe,
        snow_liquid,
        snow_temp_c,
        snow_bond,
        snow_rested_s,
        snow_velocity: [vx, vz],
        snow_pressed_m,
        snow_grain_m,
        stress_pa,
        compaction: packing,
        bare_rough,
    } = env;
    let Cell {
        bed: surface,
        depth,
        vx: wx,
        vz: wz,
        cargo:
            [
                air,
                c1,
                c2,
                c3,
                l0,
                l1,
                l2,
                l3,
                l4,
                l5,
                l6,
                l7,
                l8,
                l9,
                l10,
                l11,
            ],
    } = water;
    Lanes {
        stocks: [
            s0,
            s1,
            s2,
            s3,
            pore_water,
            snow_swe,
            snow_liquid,
            depth,
            l0,
            l1,
            l2,
            l3,
            l4,
            l5,
            l6,
            l7,
            l8,
            l9,
            l10,
            l11,
        ],
        labels: [
            bed,
            moisture,
            compaction,
            passes,
            rut,
            snow_pressed_m,
            snow_depth,
            snow_temp_c,
            snow_bond,
            snow_grain_m,
            tx,
            ty,
            tz,
            dx,
            dz,
            asphalt,
            rock,
            joint,
            c1,
            c2,
            c3,
            soak,
            front,
            damp,
            green,
            dry,
            moss,
            litter,
            crowns,
            firmness,
        ],
        // One time holds for all snow of a tile. Bubbles have risen after half
        // a second.
        rest: [
            ux,
            uz,
            wx,
            wz,
            vx,
            vz,
            stress_pa,
            confinement,
            snow_rested_s,
            i0,
            i1,
            i2,
            i3,
            packing,
            surface,
            bare_rough,
            air,
        ],
    }
}

/// Every stored lane of a tile, one after the other.
fn columns(cells: &[GroundCell]) -> Vec<[f64; CELLS]> {
    let mut out = vec![[0.; CELLS]; STOCKS + LABELS];
    for (i, &(mut c)) in cells.iter().enumerate() {
        let l = lanes(&mut c);
        for (to, from) in out.iter_mut().zip(l.stocks.into_iter().chain(l.labels)) {
            to[i] = *from;
        }
    }
    out
}
/// The numbers of a balance that ground can change.
fn books(inv: &mut Inventory) -> [&mut f64; 12] {
    let Inventory {
        water_m3,
        snow_swe_m3,
        pore_m3,
        snow_liquid_m3,
        minerals_m3: [a, b, c, d],
        sediment_m3: [e, f, g, h],
        spray_m3: _,
        airborne_snow_m3: _,
        vapour_m3: _,
        sky_m3: _,
    } = inv;
    [
        water_m3,
        snow_swe_m3,
        pore_m3,
        snow_liquid_m3,
        a,
        b,
        c,
        d,
        e,
        f,
        g,
        h,
    ]
}
/// Whether two cells hold the same bits, except for a departed hull.
fn same(&(mut a): &GroundCell, &(mut b): &GroundCell) -> bool {
    let same =
        |a: &[&mut f64], b: &[&mut f64]| a.iter().zip(b).all(|(a, b)| a.to_bits() == b.to_bits());
    let (a, b) = (lanes(&mut a), lanes(&mut b));
    same(&a.stocks, &b.stocks) && same(&a.labels, &b.labels) && same(&a.rest, &b.rest)
}
fn alike(a: &[GroundCell], b: &[GroundCell]) -> bool {
    a.iter().zip(b).all(|(a, b)| same(a, b))
}

/// What most of the snow in a tile has in common.
#[derive(Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
struct Snowpack {
    /// Time in s up to which it has aged.
    now: f64,
    bond: f32,
    grain: f32,
    /// Depth without any load, over that of the same ice as it was generated.
    settled: f32,
}
impl Snowpack {
    /// For snow that is as old as `now` says.
    fn of(base: &[GroundCell], real: &[GroundCell], cells: CellMask, now: f64) -> Self {
        let iced: Vec<_> = real
            .iter()
            .zip(base)
            .enumerate()
            .filter(|(i, (c, _))| cells.contains(*i) && c.env.snow_swe > 0.)
            .map(|(_, c)| c)
            .collect();
        if iced.is_empty() {
            return Self::default();
        }
        let middle = |f: &dyn Fn(&GroundCell, &GroundCell) -> f64| {
            let mut all: Vec<_> = iced.iter().map(|(c, b)| f(c, b)).collect();
            let k = all.len() / 2;
            *all.select_nth_unstable_by(k, f64::total_cmp).1 as f32
        };
        Self {
            now,
            bond: middle(&|c, _| c.env.snow_bond),
            grain: middle(&|c, _| c.env.snow_grain_m),
            settled: middle(&|c, b| {
                (c.env.snow_depth + c.env.snow_pressed_m) / natural(c.env.snow_swe, &b.env)
            }),
        }
    }
    /// Depth to expect of so much ice once loads have taken their part.
    fn depth(&self, ice: f64, pressed: f64, base: &Column) -> f64 {
        (natural(ice, base) * f64::from(self.settled) - pressed).max(ice / ICE)
    }
}
/// The same cell with its snow brought up to a time.
fn aged(c: &GroundCell, now: f64, soil: &oxel_soil::SoilParams) -> GroundCell {
    let mut c = *c;
    if c.env.snow_swe > 0. {
        let since = c.env.snow_rested_s;
        let mut s = c.env.snow_with(since, &soil.snow_age, &soil.snow_bonds);
        s.rest_with(now - since, &soil.snow_age, &soil.snow_bonds);
        let e = &mut c.env;
        (
            e.snow_depth,
            e.snow_pressed_m,
            e.snow_bond,
            e.snow_grain_m,
            e.snow_rested_s,
        ) = (s.depth, s.pressed, s.bond, s.grain, now);
        c.sync();
    }
    c
}
/// The snow depth that so much ice makes in a cell as it was generated.
fn natural(ice: f64, base: &Column) -> f64 {
    if ice == base.snow_swe {
        base.snow_depth
    } else if base.snow_swe > 0. {
        ice * (base.snow_depth / base.snow_swe)
    } else {
        ice / FRESH
    }
}
/// Water that sinks if all that is new in the pores does.
fn sinking(pores: f64, base: &Column) -> f64 {
    (pores - (base.pore_water - base.soak)).clamp(0., pores)
}
/// The value `n` steps from where it began.
fn stock(base: f64, step: f64, n: i32) -> f64 {
    (base + step * n as f64).max(0.)
}
/// The same with the film that lies on it.
fn filmed(coarse: f64, film: f64, holds: bool) -> f64 {
    if holds {
        (coarse + film).max(0.)
    } else {
        coarse
    }
}
fn label(base: f64, (step, low, high): (f64, f64, f64), n: i32) -> f64 {
    if n == 0 {
        base
    } else {
        (base + step * n as f64).clamp(low, high)
    }
}

/// A stock in whole steps, and what they leave over.
struct Settled {
    steps: [i32; CELLS],
    /// Depth in m on every cell that holds the stock.
    film: f64,
    /// Which cells those are, where the steps alone do not tell.
    spots: Option<[u8; CELLS / 8]>,
    /// What comes back.
    cells: [f64; CELLS],
}
impl Settled {
    fn new(base: &[f64; CELLS], real: &[f64; CELLS], cells: CellMask, step: f64) -> Self {
        let holds = |i: usize| cells.contains(i) && real[i] > 0.;
        let mut steps: [i32; CELLS] = std::array::from_fn(|i| {
            let n = (real[i] - base[i]) / step;
            // An empty cell stays empty.
            if real[i] > 0. {
                n.round() as i32
            } else {
                n.floor() as i32
            }
        });
        let mut coarse: [f64; CELLS] = std::array::from_fn(|i| stock(base[i], step, steps[i]));
        let mut left = real.iter().zip(&coarse).map(|(r, c)| r - c).sum::<f64>();
        let holders = (0..CELLS).filter(|&i| holds(i)).count() as f64;
        // The film may take from a cell, but never all it has. Where it would,
        // the cells that gained most by rounding go one step down instead.
        let least = (0..CELLS)
            .filter(|&i| holds(i))
            .map(|i| coarse[i])
            .fold(f64::INFINITY, f64::min);
        if left < 0. && least + left / holders <= 0. {
            let mut gained: Vec<usize> = (0..CELLS).filter(|&i| coarse[i] > real[i]).collect();
            gained.sort_by(|&a, &b| {
                (coarse[b] - real[b])
                    .total_cmp(&(coarse[a] - real[a]))
                    .then(a.cmp(&b))
            });
            for i in gained {
                if left > 0. {
                    break;
                }
                steps[i] -= 1;
                let lower = stock(base[i], step, steps[i]);
                left += coarse[i] - lower;
                coarse[i] = lower;
            }
        }
        let film = if holders > 0. { left / holders } else { 0. };
        let hidden = (0..CELLS).any(|i| holds(i) && coarse[i] == 0.);
        let spots = (film != 0. && hidden).then(|| {
            let mut spots = [0; CELLS / 8];
            for i in (0..CELLS).filter(|&i| holds(i)) {
                spots[i / 8] |= 1 << (i % 8);
            }
            spots
        });
        let cells = std::array::from_fn(|i| filmed(coarse[i], film, holds(i)));
        Self {
            steps,
            film,
            spots,
            cells,
        }
    }
}

/// Bits that a block of 4 by 4 cells may spend on each, so that a block fills
/// whole bytes and 4 bits name its width.
const WIDTH: [u32; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 14, 18, 32];
/// Which block a cell is in, and its place there.
fn block(i: usize) -> (usize, usize) {
    (i / 64 * 4 + i % 16 / 4, i / 16 % 4 * 4 + i % 4)
}

/// The steps of one lane by block and place, ready to be packed.
struct Packed {
    signed: bool,
    /// Index into [`WIDTH`] of each block.
    class: [u8; 16],
    blocks: [[u32; 16]; 16],
}
impl Packed {
    fn new(steps: &[i32; CELLS]) -> Self {
        let signed = steps.iter().any(|&n| n < 0);
        let mut blocks = [[0_u32; 16]; 16];
        for (i, &n) in steps.iter().enumerate() {
            let (b, k) = block(i);
            blocks[b][k] = if signed {
                (n << 1 ^ n >> 31) as u32
            } else {
                n as u32
            };
        }
        let class = blocks.map(|b| {
            let bits = u32::BITS - b.iter().fold(0, |a, n| a | n).leading_zeros();
            WIDTH
                .iter()
                .position(|&w| w >= bits)
                .expect("32 bits hold any step") as u8
        });
        Self {
            signed,
            class,
            blocks,
        }
    }
    fn write(&self, b: usize, out: &mut Vec<u8>) {
        let (mut word, mut held) = (0_u64, 0);
        for &n in &self.blocks[b] {
            word |= u64::from(n) << held;
            held += WIDTH[usize::from(self.class[b])];
            while held >= 8 {
                out.push(word as u8);
                word >>= 8;
                held -= 8;
            }
        }
    }
}
/// Number `k` of a block that starts at `at`.
#[inline]
fn read(bytes: &[u8], at: usize, k: usize, width: usize) -> u32 {
    let bit = k * width;
    let from = &bytes[at + bit / 8..];
    let word = from.first_chunk::<8>().copied().unwrap_or_else(|| {
        let mut word = [0; 8];
        word[..from.len()].copy_from_slice(from);
        word
    });
    (u64::from_le_bytes(word) >> (bit % 8) & ((1 << width) - 1)) as u32
}

/// A footprint narrower than a coarse cell has both shoulders in it.
/// Its soil and ice stocks stay put. Only the packing and load history change.
#[derive(Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Track {
    pub packing: f64,
    #[serde(default)]
    pub firmness_drop: f64,
    pub rut: f64,
    pub passes: f64,
    pub snow: f64,
    pub time: f64,
}
impl Track {
    /// The 4 by 4 cells at level two, 56 cm each.
    pub const LEVEL: usize = 2;
    pub fn index(i: usize) -> usize {
        let side = crate::atlas::SIDE;
        ((i / side) >> Self::LEVEL) * (side >> Self::LEVEL) + ((i % side) >> Self::LEVEL)
    }
    pub fn apply(&self, c: &mut GroundCell) {
        if self.snow > 0. && c.env.snow_swe > 0. {
            c.env.sink_in_snow(self.snow, 1., self.time);
        }
        if (self.passes > 0. || self.rut > 0.) && c.asphalt <= 0.5 && c.layer.loose_depth() > 0. {
            let l = &mut c.layer;
            let depth = l.depth();
            l.compaction = (l.compaction + self.packing).min(1.);
            l.firmness = (l.firmness - self.firmness_drop).max(0.);
            l.travel[1] += l.depth() - depth;
            l.rut += self.rut;
            l.passes += self.passes;
            c.sync();
        }
    }
}

type Tracks = Box<[Track; CELLS >> (2 * Track::LEVEL)]>;

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Archive {
    pub(crate) exact: Option<Box<Exact>>,
    /// Traffic since this tile was put away. No fine tile is generated to
    /// write these. They enter the ordinary archive lanes on the next visit.
    tracks: Option<Tracks>,
    /// Lanes with steps, and which of them go below the generated ground.
    /// Labels follow after the stocks.
    coded: u64,
    signed: u64,
    /// Stocks with a film, and those whose film lies on some cells only.
    films: u32,
    spots: u32,
    /// Which numbers of the inventory differ, the last ones in `bytes`.
    books: u16,
    /// Actual retained stock. A net difference of zero can still include
    /// ice in a redistributed or partly excavated natural snowfield.
    pub has_snow: bool,
    pub stamp: u64,
    #[serde(skip)]
    pub(crate) track_edits: u64,
    /// Which cells it stores. All others are as generated.
    cells: CellMask,
    snow: Snowpack,
    /// Until when it knows the weather, if there is any.
    pub sky: Option<Box<Kept>>,
    /// In this order: the films, 8 bytes each. Where a film lies, a bit per
    /// cell. If there are steps, the width of every block, 4 bits each, lane by
    /// lane, and where each of the 16 blocks starts, 2 bytes each. The blocks,
    /// in each of them lane by lane. The balance, 8 bytes per number.
    bytes: Box<[u8]>,
}

#[cfg(feature = "store")]
impl Archive {
    /// The columns that a store keeps of every sheet.
    pub(crate) fn sheet(&self) -> &Exact {
        self.exact.as_ref().expect("exact ground")
    }
    pub(crate) fn memory_bytes(&self) -> usize {
        let exact = self.exact.as_ref().map_or(0, |e| {
            std::mem::size_of::<Exact>()
                + e.data.len() * std::mem::size_of::<GroundCell>()
                + e.rubble.memory_bytes()
        });
        let tracks = self
            .tracks
            .as_ref()
            .map_or(0, |t| std::mem::size_of_val(&**t));
        let sky = self.sky.as_ref().map_or(0, |s| std::mem::size_of_val(&**s));
        std::mem::size_of::<Self>() + exact + tracks + sky + self.bytes.len()
    }
}

/// A store-backed patch keeps every bit until its columns have reached disk.
/// A sleeping patch in the ordinary in-memory archive uses the rounded form.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct Exact {
    pub data: crate::shared::Shared<Vec<GroundCell>>,
    pub rubble: crate::atlas::rubble::Rubble,
    pub difference: Inventory,
}

impl Archive {
    pub(crate) fn exact(t: &mut Patch) -> Arc<Self> {
        t.adapt(0);
        Self::of(t.data.clone(), t.rubble.clone(), t)
    }

    /// The columns of a patch at full resolution, with their balance.
    pub(crate) fn of(
        data: crate::shared::Shared<Vec<GroundCell>>,
        rubble: crate::atlas::rubble::Rubble,
        t: &Patch,
    ) -> Arc<Self> {
        let mut difference = Inventory::from_cells(&data, CELL * CELL);
        difference.offset_bed(&t.baseline, -1.);
        let snowy = |c: &GroundCell| c.env.snow_swe > 0. || c.env.snow_liquid > 0.;
        let has_snow = data.iter().any(snowy);
        let sky = t.sky.as_ref().and_then(|s| s.keep()).map(Box::new);
        let exact = Exact {
            data,
            rubble,
            difference,
        };
        Self::from_columns(exact, has_snow, t.stamp, sky)
    }

    pub(crate) fn from_columns(
        exact: Exact,
        has_snow: bool,
        stamp: u64,
        sky: Option<Box<Kept>>,
    ) -> Arc<Self> {
        Arc::new(Self {
            exact: Some(Box::new(exact)),
            tracks: None,
            coded: 0,
            signed: 0,
            films: 0,
            spots: 0,
            books: 0,
            has_snow,
            stamp,
            track_edits: 0,
            cells: CellMask::ALL,
            snow: Snowpack::default(),
            sky,
            bytes: Default::default(),
        })
    }

    /// Weather can have brought the snow that a distant wheel packed.
    /// Rejoin it before applying that load.
    pub fn take_tracks(archive: &mut Arc<Self>) -> Option<Tracks> {
        archive.tracks.as_ref()?;
        Arc::make_mut(archive).tracks.take()
    }
    pub fn track(&mut self, i: usize, change: Track, serial: u64) {
        let old = &mut self.tracks.get_or_insert_with(Default::default)[Track::index(i)];
        old.packing += change.packing;
        old.firmness_drop += change.firmness_drop;
        old.rut += change.rut;
        old.passes += change.passes;
        old.snow += change.snow;
        old.time = change.time;
        self.has_snow |= change.snow > 0.;
        self.stamp = serial;
        self.track_edits = self.track_edits.wrapping_add(1);
    }
    /// Puts a tile away at the time `now` in s and leaves in it what will come
    /// back. `next` is the revision of ground that had to be rounded for it.
    /// Nothing remains of a tile that is as generated.
    #[cfg(test)]
    pub fn encode(t: &mut Patch, site: &Site, next: u64, now: f64) -> Option<Arc<Self>> {
        Self::encode_with(t, site, next, now, &oxel_soil::SoilParams::default())
    }

    /// Put a tile away using caller-supplied snow ageing and bond parameters.
    pub fn encode_with(
        t: &mut Patch,
        site: &Site,
        next: u64,
        now: f64,
        soil: &oxel_soil::SoilParams,
    ) -> Option<Arc<Self>> {
        if !t.altered {
            return None;
        }
        debug_assert!(!t.soil_active && !t.snow_active);
        t.adapt(0);
        t.forget_loads();
        // Fine cells keep speeds of their own when a coarse one stops.
        if t.rests() {
            t.stop();
        }
        let base: crate::shared::Shared<Vec<GroundCell>> = t
            .untouched
            .clone()
            .unwrap_or_else(|| site.tile(t.key).into());
        if let Some(sky) = &mut t.sky {
            sky.forget(&mut t.data, &base);
        }
        let sky = t.sky.as_ref().and_then(|s| s.keep()).map(Box::new);
        // Rounding what is rounded already could move its last bits.
        if let Some(a) = &t.saved {
            let mut cells = base.to_vec();
            a.apply(&mut cells);
            if alike(&cells, &t.data) {
                t.data = cells.into();
                // The weather can have given what the ground has passed on.
                return Some(if t.sky.is_none() {
                    a.clone()
                } else {
                    Self {
                        sky,
                        ..(**a).clone()
                    }
                    .into()
                });
            }
        }
        let mut held = CellMask::default();
        let real: Vec<_> = t
            .data
            .iter()
            .zip(base.iter())
            .enumerate()
            .map(|(i, (c, b))| {
                if same(c, b) {
                    return *b;
                }
                held.mark(i);
                aged(c, now, soil)
            })
            .collect();
        let mut a = Self::rounded(&base, &real, held, now);
        // Snow that nobody touched ages by itself, generated or stored.
        let ages = 1 << (STOCKS + SNOW_DEPTH) | 1 << (STOCKS + BOND) | 1 << (STOCKS + GRAIN);
        let still = a.coded & !ages == 0 && t.data.iter().all(|c| c.env.snow_rested_s == 0.);
        let kept = a.films != 0 || a.coded != 0 && !still;
        if !kept {
            if !alike(&base, &t.data) {
                t.stamp = next;
            }
            t.data = base;
            return None;
        }
        let mut cells = base.to_vec();
        a.apply(&mut cells);
        if !alike(&cells, &t.data) {
            t.stamp = next;
        }
        t.data = cells.into();
        let mut difference = Inventory::from_cells(&t.data, CELL * CELL);
        difference.offset_bed(&t.baseline, -1.);
        let mut bytes = std::mem::take(&mut a.bytes).into_vec();
        for (i, n) in books(&mut difference)
            .into_iter()
            .enumerate()
            .filter(|(_, n)| **n != 0.)
        {
            a.books |= 1 << i;
            bytes.extend(n.to_le_bytes());
        }
        a.bytes = bytes.into();
        a.has_snow = t
            .data
            .iter()
            .any(|c| c.env.snow_swe > 0. || c.env.snow_liquid > 0.);
        a.stamp = t.stamp;
        a.sky = sky;
        Some(a.into())
    }

    /// The steps from generated to `real` ground.
    fn rounded(base: &[GroundCell], real: &[GroundCell], cells: CellMask, now: f64) -> Self {
        let snow = Snowpack::of(base, real, cells, now);
        let mut a = Self {
            exact: None,
            tracks: None,
            coded: 0,
            signed: 0,
            films: 0,
            spots: 0,
            books: 0,
            has_snow: false,
            stamp: 0,
            track_edits: 0,
            cells,
            snow,
            sky: None,
            bytes: Default::default(),
        };
        let (mut films, mut spots, mut packed) = (Vec::new(), Vec::new(), Vec::new());
        let (old, new) = (columns(base), columns(real));
        let mut lay = |a: &mut Self, lane: usize, steps: &[i32; CELLS]| {
            if *steps == [0; CELLS] {
                return;
            }
            let p = Packed::new(steps);
            a.coded |= 1 << lane;
            a.signed |= u64::from(p.signed) << lane;
            packed.push(p);
        };
        // Some labels start from the ice and the water that come back.
        let (mut ice, mut pores) = (old[SWE], old[PORES]);
        for (k, step) in STOCK.into_iter().enumerate() {
            if old[k] == new[k] {
                continue;
            }
            let s = Settled::new(&old[k], &new[k], cells, step);
            if s.film != 0. {
                a.films |= 1 << k;
                films.extend(s.film.to_le_bytes());
            }
            if let Some(cells) = s.spots {
                a.spots |= 1 << k;
                spots.extend(cells);
            }
            lay(&mut a, k, &s.steps);
            if k == SWE {
                ice = s.cells;
            }
            if k == PORES {
                pores = s.cells;
            }
        }
        let mut pressed = [0.; CELLS];
        for (k, rule) in LABEL.into_iter().enumerate() {
            let (was, is) = (&old[STOCKS + k], &new[STOCKS + k]);
            let steps = std::array::from_fn(|i| {
                if !cells.contains(i) {
                    return 0;
                }
                // Dust that is thinner than a step has neither a grain that
                // shows nor a height that packing could change.
                let stock = match k {
                    PACKING | FIRMNESS | TRAVEL..DRIFT => new[..4].iter().map(|s| s[i]).sum(),
                    DRIFT..PAVING | BOND | GRAIN => ice[i],
                    _ => f64::INFINITY,
                };
                if stock < STOCK[0] {
                    return 0;
                }
                let base = &base[i].env;
                let from = match k {
                    PRESSED..=SNOW_DEPTH if ice[i] <= 0. => return 0,
                    SNOW_DEPTH => snow.depth(ice[i], pressed[i], base),
                    BOND => snow.bond.into(),
                    GRAIN => snow.grain.into(),
                    SOAK => sinking(pores[i], base),
                    _ => was[i],
                };
                ((is[i] - from) / rule.0).round() as i32
            });
            if k == PRESSED {
                pressed = std::array::from_fn(|i| label(was[i], rule, steps[i]));
            }
            lay(&mut a, STOCKS + k, &steps);
        }
        let mut out = [films, spots].concat();
        if !packed.is_empty() {
            for p in &packed {
                out.extend(p.class.as_chunks::<2>().0.iter().map(|c| c[0] | c[1] << 4));
            }
            let (starts, mut blocks) = (out.len(), Vec::new());
            out.extend([0; 32]);
            for b in 0..16 {
                out[starts + 2 * b..][..2].copy_from_slice(&(blocks.len() as u16).to_le_bytes());
                for p in &packed {
                    p.write(b, &mut blocks);
                }
            }
            out.extend(blocks);
        }
        a.bytes = out.into();
        a
    }

    pub fn difference(&self) -> Inventory {
        if let Some(e) = &self.exact {
            return e.difference;
        }
        let mut inv = Inventory::default();
        let mut from = self.bytes[self.bytes.len() - 8 * self.books.count_ones() as usize..]
            .as_chunks::<8>()
            .0
            .iter();
        for (i, n) in books(&mut inv).into_iter().enumerate() {
            if self.books >> i & 1 == 1 {
                *n = f64::from_le_bytes(*from.next().expect("a number for each book that changed"));
            }
        }
        inv
    }
    /// Lays what is stored of cell `i` over the generated one.
    #[inline]
    fn lay(&self, c: &mut GroundCell, i: usize) {
        self.restore_cell(c, i);
        self.apply_track(c, i);
    }
    pub fn apply_track(&self, c: &mut GroundCell, i: usize) {
        if let Some(tracks) = &self.tracks {
            tracks[Track::index(i)].apply(c);
        }
    }
    pub fn restore_cell(&self, c: &mut GroundCell, i: usize) {
        if let Some(e) = &self.exact {
            #[cfg(feature = "store")]
            let i = if e.data.len() == 4 {
                crate::atlas::store::quarter(i)
            } else {
                i
            };
            *c = e.data[i];
            return;
        }
        if !self.cells.contains(i) {
            return;
        }
        let (b, k) = block(i);
        let spots = 8 * self.films.count_ones() as usize;
        let classes = spots + CELLS / 8 * self.spots.count_ones() as usize;
        let starts = classes + 8 * self.coded.count_ones() as usize;
        let mut at = if self.coded == 0 {
            0
        } else {
            starts
                + 32
                + usize::from(u16::from_le_bytes(
                    self.bytes[starts + 2 * b..][..2]
                        .try_into()
                        .expect("two bytes"),
                ))
        };
        let mut classes = self.bytes[classes..starts].iter().skip(b / 2).step_by(8);
        let mut spots = self.bytes[spots..].iter().skip(i / 8).step_by(CELLS / 8);
        let mut films = self.bytes.as_chunks::<8>().0.iter();

        let base = c.env;
        let to = lanes(c);
        // Steps of the labels that start from what else is there.
        let mut late = [0; LABELS];
        let mut left = self.coded | u64::from(self.films);
        while left != 0 {
            let lane = left.trailing_zeros() as usize;
            left &= left - 1;
            let has = |lanes: u64| lanes >> lane & 1 == 1;
            let mut n = 0;
            if has(self.coded) {
                let width = WIDTH[usize::from(
                    classes.next().expect("a class for each coded lane") >> (b % 2 * 4) & 15,
                )] as usize;
                if width > 0 {
                    let v = read(&self.bytes, at, k, width);
                    n = if has(self.signed) {
                        (v >> 1) as i32 ^ -((v & 1) as i32)
                    } else {
                        v as i32
                    };
                    at += 2 * width;
                }
            }
            if lane < STOCKS {
                let to = &mut *to.stocks[lane];
                let coarse = stock(*to, STOCK[lane], n);
                let (mut film, mut holds) = (0., false);
                if has(self.films.into()) {
                    film = f64::from_le_bytes(
                        *films.next().expect("a film for each lane that has one"),
                    );
                    holds = if has(self.spots.into()) {
                        spots.next().expect("a mask for each lane with spots") >> (i % 8) & 1 == 1
                    } else {
                        coarse > 0.
                    };
                }
                if n == 0 && !holds {
                    continue;
                }
                *to = filmed(coarse, film, holds);
            } else if n == 0 {
                continue;
            } else if matches!(lane - STOCKS, SNOW_DEPTH | BOND | GRAIN | SOAK) {
                late[lane - STOCKS] = n;
            } else {
                let to = &mut *to.labels[lane - STOCKS];
                *to = label(*to, LABEL[lane - STOCKS], n);
            }
        }
        let e = &mut c.env;
        let from = |k: usize, v: f64| label(v, LABEL[k], late[k]);
        if e.snow_swe > 0. {
            let ice = e.snow_swe;
            e.snow_depth =
                from(SNOW_DEPTH, self.snow.depth(ice, e.snow_pressed_m, &base)).max(ice / ICE);
            e.snow_bond = from(BOND, self.snow.bond.into());
            e.snow_grain_m = from(GRAIN, self.snow.grain.into());
            e.snow_rested_s = self.snow.now;
        } else {
            (
                e.snow_depth,
                e.snow_pressed_m,
                e.snow_bond,
                e.snow_grain_m,
                e.snow_rested_s,
            ) = (0., 0., 0., 0., 0.);
        }
        if e.pore_water != base.pore_water || late[SOAK] != 0 {
            e.soak = from(SOAK, sinking(e.pore_water, &base)).min(e.pore_water);
            // A film is not on its way anywhere.
            if e.soak < 0.5 * LABEL[SOAK].0 {
                e.soak = 0.;
            }
        }
        if e.soak <= 0. {
            e.front = 0.;
        }
        c.sync();
    }
    pub fn holds(&self, i: usize) -> bool {
        self.cells.contains(i)
    }
    pub fn cells(&self) -> CellMask {
        self.cells
    }
    /// A complete sheet supplies its own bed. A four-column preview
    /// still needs the local height of the generated terrain.
    pub(crate) fn exact_point(&self, i: usize) -> Option<GroundCell> {
        let exact = self.exact.as_ref().filter(|e| e.data.len() == CELLS)?;
        let mut cell = exact.data[i];
        self.apply_track(&mut cell, i);
        Some(cell)
    }
    /// The cell `i` of this tile, from the generated one.
    pub fn point(&self, mut c: GroundCell, i: usize) -> GroundCell {
        self.lay(&mut c, i);
        c
    }
    fn apply(&self, cells: &mut [GroundCell]) {
        for (i, c) in cells.iter_mut().enumerate() {
            self.lay(c, i);
        }
    }
    /// The way back into a patch of generated ground.
    pub fn restore(self: Arc<Self>, t: &mut Patch) {
        debug_assert_eq!(t.level, 0);
        if let Some(e) = &self.exact {
            #[cfg(feature = "store")]
            if e.data.len() == 4 {
                for (i, cell) in t.data.iter_mut().enumerate() {
                    *cell = e.data[crate::atlas::store::quarter(i)];
                }
            } else {
                t.data = e.data.clone();
                t.rubble = e.rubble.clone();
            }
            #[cfg(not(feature = "store"))]
            {
                t.data = e.data.clone();
                t.rubble = e.rubble.clone();
            }
            if self.tracks.is_some() {
                for (i, c) in t.data.iter_mut().enumerate() {
                    self.apply_track(c, i);
                }
            }
        } else {
            self.apply(&mut t.data);
        }
        t.wet = t.data.iter().any(|c| c.env.water.depth > 0.);
        t.since(self.stamp);
        t.altered = true;
        t.saved = self.exact.is_none().then_some(self);
    }
    /// How many cells it stores.
    #[cfg(test)]
    pub fn rows(&self) -> usize {
        (0..CELLS).filter(|&i| self.holds(i)).count()
    }
    /// Bytes of steps in each lane.
    #[cfg(test)]
    pub fn sizes(&self) -> impl Iterator<Item = (&'static str, usize)> + '_ {
        let from =
            8 * self.films.count_ones() as usize + CELLS / 8 * self.spots.count_ones() as usize;
        let lanes = (0..STOCKS + LABELS).filter(|k| self.coded >> k & 1 == 1);
        lanes
            .zip(self.bytes[from..].as_chunks::<8>().0.iter())
            .map(|(k, classes)| {
                (
                    NAME[k],
                    8 + classes
                        .iter()
                        .map(|c| {
                            2 * (WIDTH[usize::from(c & 15)] + WIDTH[usize::from(c >> 4)]) as usize
                        })
                        .sum::<usize>(),
                )
            })
    }
    pub fn bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.bytes.len()
            + self.tracks.as_deref().map_or(0, std::mem::size_of_val)
            + self.sky.as_deref().map_or(0, std::mem::size_of_val)
    }
}

#[cfg(test)]
fn cell_key(k: crate::atlas::Key, i: usize) -> crate::atlas::Key {
    use crate::atlas::SIDE;
    [
        k[0] * SIDE as i128 + (i % SIDE) as i128,
        k[1] * SIDE as i128 + (i / SIDE) as i128,
    ]
}

/// Whether `is` is what may come back of `was`.
#[cfg(test)]
pub(crate) fn assert_near(was: &GroundCell, is: &GroundCell, place: impl std::fmt::Debug) {
    // Its snow has rested since.
    let soil = oxel_soil::SoilParams::default();
    let (mut a, mut b) = (aged(was, is.env.snow_rested_s, &soil), *is);
    // Under a tyre a trace of snow can get denser than ice. It comes back as ice.
    if a.env.snow_swe > 0. {
        a.env.snow_depth = a.env.snow_depth.max(b.env.snow_swe / ICE);
    }
    // No more water sinks than there is, and that comes back within its own step.
    a.env.soak = a.env.soak.min(b.env.pore_water);
    let (a, b) = (lanes(&mut a), lanes(&mut b));
    let tolerance = STOCK.into_iter().chain(LABEL.map(|l| l.0 * 0.5));
    let sinks = was.env.soak > LABEL[SOAK].0;
    let pairs = a
        .stocks
        .into_iter()
        .chain(a.labels)
        .zip(b.stocks.into_iter().chain(b.labels));
    let thin = [was.layer.loose_depth(), was.env.snow_swe].map(|h| h < 2. * STOCK[0]);
    for ((name, step), (a, b)) in NAME.iter().zip(tolerance).zip(pairs) {
        if thin[0] && (name.starts_with("travel") || matches!(*name, "packing" | "firmness"))
            || thin[1] && ["drift x", "drift z", "bond", "grain"].contains(name)
            || was.env.snow_swe <= 0. && ["pressed", "snow depth"].contains(name)
            || !sinks && ["soak", "front"].contains(name)
        {
            continue;
        }
        assert!(
            (*a - *b).abs() <= step * (1. + 1e-9),
            "{name} at {place:?} was {a:e} and came back as {b:e}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::divide::Scenario;

    fn put_away(t: &mut Patch, site: &Site) -> Arc<Archive> {
        Archive::encode(t, site, 1000, 3600.).unwrap()
    }
    fn fetch(a: &Arc<Archive>, t: &Patch, site: &Site) -> Patch {
        let mut after = Patch::new(t.key, site, 0);
        a.clone().restore(&mut after);
        after
    }
    /// Numbers that repeat, without a generator of their own.
    fn noise(i: usize) -> f64 {
        ((i as f64 + 1.) * 0.754877666).fract()
    }

    #[test]
    fn retained_ice_includes_pore_liquid_but_no_speed() {
        let site = Site::divide(Scenario::ProvingGround, 42);
        let mut t = Patch::new([2, 0], &site, 0);
        t.touch(2);
        let c = &mut t.data[26];
        c.env.snow_swe = 0.02;
        c.env.snow_liquid = 0.0001;
        c.env.snow_depth = 0.12;
        c.env.snow_velocity = [-2.125, 0.038];
        c.sync();
        let was = t.data.clone();
        let after = fetch(&put_away(&mut t, &site), &t, &site);
        assert_eq!(t.data, after.data, "the tile keeps what will come back");
        for (i, (a, b)) in was.iter().zip(&after.data).enumerate() {
            assert_near(a, b, i);
        }
        assert_eq!(after.data[26].env.snow_velocity, [0.; 2]);
        assert_eq!(after.data[26].env.snow_rested_s, 3600.);
        assert_eq!(after.stamp, 1000, "whoever drew it looks again");
    }
    #[test]
    fn a_revisited_tile_cannot_reapply_a_departed_hull() {
        let site = Site::divide(Scenario::Rollover, 42);
        let mut t = Patch::new([0, 0], &site, 0);
        t.touch(2);
        let e = &mut t.data[0].env;
        e.water.depth = 0.02;
        e.displacement = 0.015;
        e.displacement_level_m = Some(1.74);
        e.previous_displacement = 0.012;
        let total = t.data.iter().map(|c| c.env.water.depth).sum::<f64>();
        let restored = fetch(&put_away(&mut t, &site), &t, &site);
        let q = restored.data[0].env;
        assert!((q.water.depth - 0.02).abs() < STOCK[7]);
        assert!(
            (restored.data.iter().map(|c| c.env.water.depth).sum::<f64>() - total).abs() < 1e-15
        );
        assert_eq!((q.displacement, q.previous_displacement), (0., 0.));
        assert_eq!(q.displacement_level_m, None);
    }
    #[test]
    fn a_change_that_nobody_can_tell_leaves_nothing_behind() {
        let site = Site::divide(Scenario::ProvingGround, 42);
        let mut t = Patch::new([1, 3], &site, 0);
        t.touch(234);
        t.data[0].env.water.vz = -0.;
        t.data[7].layer.travel[1] = 1e-5;
        t.data[9].layer.velocity = [1e-9, 0.];
        assert!(Archive::encode(&mut t, &site, 1000, 3600.).is_none());
        assert_eq!(t.data, Patch::new(t.key, &site, 0).data);
    }
    /// Every lane alone and all together, on ground at the end of the world.
    #[test]
    fn all_lanes_come_back_within_their_steps() {
        let site = Site::divide(Scenario::Rollover, 42);
        let key = [-((1_i128 << 96) + 3), 1_i128 << 111];
        assert!(
            Archive::encode(
                &mut {
                    let mut t = Patch::new(key, &site, 0);
                    t.touch(12);
                    t
                },
                &site,
                1,
                3600.
            )
            .is_none()
        );
        for only in (0..STOCKS + LABELS).map(Some).chain([None]) {
            let mut t = Patch::new(key, &site, 0);
            t.touch(12);
            for (i, c) in t.data.iter_mut().enumerate() {
                if i % 3 == 0 {
                    continue;
                }
                let to = lanes(c);
                for (k, v) in to.stocks.into_iter().chain(to.labels).enumerate() {
                    // Labels need something to lie on.
                    if only.is_some_and(|o| o != k)
                        && ![0, PORES, SWE, STOCKS + SNOW_DEPTH, STOCKS + SOAK].contains(&k)
                    {
                        continue;
                    }
                    let r = noise(40 * i + k);
                    *v = match k {
                        SWE => 0.02 * r,
                        0..STOCKS => 0.2 * r * r,
                        _ => match k - STOCKS {
                            1 | 2 | PAVING..18 | 23..=28 => r,
                            3 => 9. * r,
                            PRESSED => 0.1 * r,
                            SNOW_DEPTH => 0.03 + 0.2 * r,
                            7 => -20. * r,
                            BOND => 0.11 + 0.89 * r,
                            GRAIN => 0.3e-3 + 2e-3 * r,
                            18..=20 => 0.01 * r,
                            SOAK => r,
                            FRONT => 0.3 * r,
                            _ => 40. * (r - 0.5),
                        },
                    };
                }
                // In some all water in the pores is on its way down.
                c.env.soak = if i % 5 == 0 {
                    c.env.pore_water
                } else {
                    c.env.soak * c.env.pore_water
                };
                c.sync();
            }
            let was = t.data.clone();
            let a = put_away(&mut t, &site);
            let after = fetch(&a, &t, &site);
            assert_eq!(after.data, t.data);
            for (i, (x, y)) in was.iter().zip(&after.data).enumerate() {
                assert_near(x, y, (only.map(|k| NAME[k]), i));
                assert_eq!(a.point(site.initial(cell_key(key, i)), i), *y);
            }
            let [x, y] = [&was, &after.data].map(|cells| columns(cells));
            for (k, (x, y)) in x.iter().zip(&y).enumerate().take(STOCKS) {
                let (x, y) = (x.iter().sum::<f64>(), y.iter().sum::<f64>());
                assert!(
                    (x - y).abs() <= 1e-14 * x,
                    "{} went from {x} to {y}",
                    NAME[k]
                );
            }
        }
    }
    /// The hard cases of rounding a stock: thin on bare ground, taken from
    /// everywhere, thick beside thin, one drop, and less than any number.
    #[test]
    fn a_film_keeps_its_mass_and_its_place() {
        let step = STOCK[0];
        type Case = (&'static str, fn(usize) -> f64, fn(usize) -> f64);
        let cases: [Case; 7] = [
            ("dust on rock", |_| 0., |i| 0.3 * STOCK[0] * noise(i)),
            (
                "dust on soil",
                |i| 0.1 + 0.1 * noise(i),
                |i| 0.1 + 0.1 * noise(i) + 0.3 * STOCK[0],
            ),
            (
                "blown off",
                |i| 0.1 + 0.1 * noise(i),
                |i| 0.1 + 0.1 * noise(i) - 0.3 * STOCK[0],
            ),
            (
                "a heap in a veil",
                |_| 0.,
                |i| if i == 77 { 0.3 } else { 0.6 * STOCK[0] },
            ),
            (
                "a hole",
                |i| 0.4 * STOCK[0] * noise(i),
                |i| {
                    if i < 100 {
                        0.
                    } else {
                        0.4 * STOCK[0] * noise(i) * 0.7
                    }
                },
            ),
            ("one drop", |_| 0., |i| if i == 3 { 3.4e-6 } else { 0. }),
            (
                "the least there is",
                |_| 0.,
                |i| if i == 3 { f64::from_bits(1) } else { 0. },
            ),
        ];
        for (name, base, real) in cases {
            let (base, real) = (std::array::from_fn(base), std::array::from_fn(real));
            let mut cells = CellMask::default();
            for (i, _) in base
                .iter()
                .zip(&real)
                .enumerate()
                .filter(|(_, (b, r))| b != r)
            {
                cells.mark(i);
            }
            let s = Settled::new(&base, &real, cells, step);
            for (i, (&was, &is)) in real.iter().zip(&s.cells).enumerate() {
                assert!(
                    (was - is).abs() <= step,
                    "{name}: {was:e} became {is:e} at {i}"
                );
                assert_eq!(was > 0., is > 0., "{name}: {was:e} became {is:e} at {i}");
            }
            let (was, is) = (real.iter().sum::<f64>(), s.cells.iter().sum::<f64>());
            let off = real
                .iter()
                .zip(&s.cells)
                .map(|(was, is)| is - was)
                .sum::<f64>();
            assert!(off.abs() <= 1e-15 * was, "{name}: {was:e} became {is:e}");
            if name.contains("drop") || name.contains("least") {
                assert_eq!(real[3], s.cells[3]);
            }
        }
    }
    /// What the weather gave to cells that nobody touched is given back, and
    /// what rounding leaves of the others stays among them.
    #[test]
    fn untouched_cells_under_a_sky_keep_nothing() {
        use crate::{
            Column, Domain, Location,
            sky::{Planet, Sky, Spell},
        };
        let snows = Spell {
            pressure: 101_325.,
            t: 266.,
            humidity: 0.7,
            wind: [4., 0.],
            firm: 0.0035,
            cloud: 1.,
            rain: 6. / 3600.,
            showers: 0.,
            dust: 0.,
        };
        let mut w = Domain::new_empty(|_: [f64; 2]| Column {
            soil: [0., 0.1, 0.4, 0.1],
            moisture: 0.4,
            ..Column::default()
        });
        w.set_sky(
            Sky::new(
                Planet::earth(),
                crate::sky::Site::default(),
                15.4 * 86400.,
                snows,
            ),
            60.,
        );
        for _ in 0..1200 {
            w.step_empty(1. / 60., Location::ZERO);
        }
        let (site, now) = (w.bed.map.site.clone(), w.bed.map.now);
        let one = w
            .bed
            .map
            .patches
            .iter()
            .position(|t| t.level == 0 && t.active && t.data.iter().all(|c| c.env.snow_swe > 1e-4))
            .unwrap();
        let mut t = w.bed.map.patches.swap_remove(one);
        let base = site.tile(t.key);
        t.touch(2);
        for (i, c) in t.data.iter_mut().enumerate().take(200).step_by(3) {
            c.layer.deposit(
                [1e-6 * noise(i), 4e-6, 0., 0.],
                CELL * CELL,
                [0.; 2],
                [0.2, 0., 1.],
            );
            c.sync();
        }
        let (old, gave) = (t.data.to_vec(), t.sky.as_ref().unwrap().gave);
        let a = Archive::encode(&mut t, &site, 1000, now).unwrap();
        assert_eq!(a.rows(), 67);
        assert!(a.films != 0);
        for (i, c) in t.data.iter().enumerate() {
            assert_eq!(a.holds(i), i < 200 && i % 3 == 0);
            if !a.holds(i) {
                assert!(same(c, &base[i]), "cell {i}");
            }
        }
        // The water that is gone is what the sky took back.
        let water = |c: &[GroundCell]| {
            c.iter().map(|c| c.env.water_equivalent()).sum::<f64>() * CELL * CELL
        };
        let (gone, back) = (
            water(&old) - water(&t.data),
            gave - a.sky.as_ref().unwrap().gave,
        );
        assert!(
            back > 0. && (gone - back).abs() < 1e-13,
            "{gone} m3 went, {back} m3 came back"
        );
    }
    #[test]
    fn a_veil_of_dust_is_a_few_numbers() {
        let loam = |_: [f64; 2]| crate::Column {
            soil: [0.05, 0.2, 0.2, 0.05],
            ..Default::default()
        };
        let site = Site::new(Arc::new(loam));
        let mut t = Patch::new([0, -31], &site, 0);
        t.touch(2);
        for (i, c) in t.data.iter_mut().enumerate() {
            c.layer.deposit(
                [1e-8 * noise(i), 4e-8, 3e-8 * noise(i + 9), 0.],
                CELL * CELL,
                [0.; 2],
                [0.2, 0., 1.],
            );
            c.sync();
        }
        let was = Inventory::from_cells(&t.data, CELL * CELL);
        let a = put_away(&mut t, &site);
        assert!(a.bytes() < 200, "{} bytes", a.bytes());
        let is = Inventory::from_cells(&t.data, CELL * CELL);
        for (a, b) in was.minerals_m3.iter().zip(is.minerals_m3) {
            assert!((a - b).abs() <= 1e-14 * a, "{a} became {b}");
        }
        let mut books = a.difference();
        books.offset_bed(&t.baseline, 1.);
        for (a, b) in books.minerals_m3.iter().zip(is.minerals_m3) {
            assert!((a - b).abs() <= 1e-15);
        }
        // On bare rock nobody sees where so little dust came from.
        for c in &mut t.data {
            c.layer.soil = [0., 1e-8, 0., 0.];
            c.layer.travel = [3., -1., 7.];
            c.sync();
        }
        assert!(
            put_away(&mut t, &site)
                .sizes()
                .all(|(lane, _)| !lane.starts_with("travel") && lane != "packing")
        );
    }
    #[test]
    fn a_second_round_trip_changes_nothing() {
        let site = Site::divide(Scenario::ProvingGround, 42);
        let mut t = Patch::new([7, -90], &site, 0);
        t.touch(2);
        for (i, c) in t.data.iter_mut().enumerate() {
            for d in &mut c.layer.soil {
                *d *= 1. + 0.2 * noise(i);
            }
            c.layer.passes = noise(i + 3);
            c.env.pore_water = 0.1 * noise(i + 5);
            (c.env.soak, c.env.front) = (c.env.pore_water * noise(i + 7), 0.2);
            c.env.snow_swe *= noise(2 * i);
            c.env.snow_depth = c.env.snow_swe * 4.;
            c.sync();
        }
        let first = put_away(&mut t, &site);
        let mut t = fetch(&first, &t, &site);
        for level in [0, 2, 3] {
            // Also when somebody looked at it from far away.
            t.adapt(level);
            let again = Archive::encode(&mut t, &site, 2000, 7200.).unwrap();
            assert!(Arc::ptr_eq(&first, &again));
            assert_eq!(t.stamp, 1000);
            t = fetch(&again, &t, &site);
        }
        // Work on one cell does not wear down the others.
        t.data[5].layer.soil[0] += 0.01;
        t.data[5].sync();
        let was = t.data.clone();
        let next = put_away(&mut t, &site);
        assert!(!Arc::ptr_eq(&first, &next));
        for (i, (a, b)) in was.iter().zip(&t.data).enumerate() {
            for (a, b) in a.layer.soil.iter().zip(b.layer.soil) {
                assert!(
                    (a - b).abs() <= STOCK[0] * if i == 5 { 1. } else { 1. / CELLS as f64 },
                    "cell {i}: {a} became {b}"
                );
            }
        }
    }
    /// Snow that is put away ages in two parts. Its bonds and grains cannot
    /// tell. Its depth can after days, because the step of that law sees how
    /// dense the snow was at its start: 4 % after ten days for new snow.
    #[test]
    fn snow_ages_in_two_parts_as_in_one() {
        for (hours, most) in [(1. / 60., 1e-9), (1., 1e-6), (24., 1e-3), (240., 0.05)] {
            for (density, bond, celsius, wet) in [
                (110., 0., -2., 0.),
                (150., 0., -10., 0.),
                (150., 0., 0., 0.02),
                (300., 0.105, -2., 0.),
                (450., 0.5, -10., 0.),
            ] {
                for part in [0.01, 0.5, 0.99] {
                    let end = hours * 3600.;
                    let mut c = GroundCell::default();
                    (
                        c.env.snow_swe,
                        c.env.snow_depth,
                        c.env.snow_bond,
                        c.env.snow_temp_c,
                    ) = (0.0002 * density, 0.2, bond, celsius);
                    (c.env.snow_liquid, c.env.snow_pressed_m) = (wet * c.env.snow_swe, 0.1);
                    let soil = oxel_soil::SoilParams::default();
                    let [a, b] = [
                        aged(&c, end, &soil),
                        aged(&aged(&c, end * part, &soil), end, &soil),
                    ]
                    .map(|c| c.env);
                    let apart = (a.snow_depth / b.snow_depth - 1.)
                        .abs()
                        .max((a.snow_pressed_m / b.snow_pressed_m - 1.).abs());
                    assert!(
                        apart < most,
                        "{density} kg/m3 at {celsius} C for {hours} h: {apart:e}"
                    );
                    assert!((a.snow_bond - b.snow_bond).abs() < 1e-14);
                    assert!((a.snow_grain_m - b.snow_grain_m).abs() < 1e-16);
                }
            }
        }
    }
    /// Follow every tile of a drive to where it is put away, then come back to
    /// it, look at it and leave it again.
    #[test]
    fn a_drive_comes_back_as_it_was() {
        use crate::{Controls, Domain, Location, atlas::distance};
        for air in [-2., 16.] {
            let mut w = crate::divide::open(Scenario::ProvingGround, 42);
            w.set_wind(crate::Wind {
                speed: 4.,
                towards: 1.9,
                roughness: 0.01,
            });
            w.set_weather(0., air, false);
            let mut known = std::collections::BTreeMap::new();
            for tick in 0..1200 {
                let m = &w.bed.map;
                let still: std::collections::BTreeSet<_> = m
                    .patches
                    .iter()
                    .filter(|t| t.altered && !t.seeping && distance(t.key, m.driver) > 7)
                    .map(|t| t.key)
                    .collect();
                let steer = [0., -0.12, 0.05, -0.05, 0.12][(tick / 120) % 5];
                w.step(
                    1. / 60.,
                    Controls {
                        throttle: 1.,
                        steer,
                        four_wheel_drive: true,
                        ..Default::default()
                    },
                );
                // Snow and dust land on a tile in its last tick too, before it goes.
                let given = std::mem::take(&mut w.bed.map.given);
                let m = &w.bed.map;
                for (k, was) in given {
                    let Some(a) = m.dormant.get(&k).filter(|_| still.contains(&k)) else {
                        continue;
                    };
                    let base = m.site.tile(k);
                    let is: Vec<_> = base
                        .iter()
                        .enumerate()
                        .map(|(i, c)| a.point(*c, i))
                        .collect();
                    for (i, (a, b)) in was.iter().zip(&is).enumerate() {
                        assert_near(a, b, (air, k, i));
                    }
                    // The balance of the tile as it was, but for the last bits
                    // of 256 additions of what lies in it.
                    let mut held = Inventory::from_cells(&was, CELL * CELL);
                    let mut moved = held;
                    moved.offset_bed(&Inventory::from_cells(&base, CELL * CELL), -1.);
                    let mut stored = a.difference();
                    for ((a, b), held) in books(&mut moved)
                        .into_iter()
                        .zip(books(&mut stored))
                        .zip(books(&mut held))
                    {
                        // The least step between two numbers is all that a trace near zero has.
                        let step = (f64::EPSILON / 2. * *held).max(f64::from_bits(1));
                        let bits = CELLS as f64 * step;
                        assert!(
                            (*b - *a).abs() <= bits,
                            "{air} °C {k:?}: {a:e} became {b:e} of {held:e} m3"
                        );
                    }
                    known.insert(k, a.clone());
                }
            }
            let deep = known.values().filter(|a| a.bytes() > 1000).count();
            eprintln!("{air} °C: {} tiles, {deep} with tracks", known.len());
            assert!(known.len() > 100 && deep > 10);

            let go = |w: &mut Domain, p| {
                w.bed.map.replan = true;
                w.bed.map.activate(p, p);
            };
            go(&mut w, Location::at_cell(1 << 60, -(1 << 61)));
            let look = |w: &Domain, k| {
                (0..CELLS)
                    .map(|i| w.bed.map.full(cell_key(k, i)))
                    .collect::<Vec<_>>()
            };
            let before = books(&mut w.inventory()).map(|n| *n);
            let mut visits = 0;
            // Some lie beside ground that still moves and had to come back.
            let rest: Vec<_> = known
                .keys()
                .filter(|k| w.bed.map.dormant.contains_key(k))
                .copied()
                .collect();
            assert!(
                rest.len() > 40,
                "{air} °C: only {} tiles are at rest",
                rest.len()
            );
            for k in rest.iter().step_by(rest.len().div_ceil(12)) {
                let was = look(&w, *k);
                // A visit to its neighbour may have woken it.
                let Some(a) = w.bed.map.dormant.get(k).cloned() else {
                    continue;
                };
                go(&mut w, Location::at_cell(k[0] * 16, k[1] * 16));
                assert!(w.bed.map.ids.contains_key(k));
                assert_eq!(look(&w, *k), was);
                // What a tile gained or lost is only as exact as the last digit of all that lies in it.
                let mut held = Inventory::default();
                for t in w.bed.map.patches.iter().filter(|t| t.altered) {
                    held.offset_bed(&Inventory::from_cells(&t.data, t.area()), 1.);
                }
                let held = books(&mut held).map(|n| *n);
                go(&mut w, Location::at_cell(1 << 60, -(1 << 61)));
                // Or this visit has.
                let Some(again) = w.bed.map.dormant.get(k) else {
                    continue;
                };
                visits += 1;
                let same = a.stamp == again.stamp;
                // Only snow that has cooled meanwhile is another ground.
                assert_eq!(
                    same,
                    (0..CELLS)
                        .all(|i| a.point(w.bed.map.site.initial(cell_key(*k, i)), i) == was[i])
                );
                if same {
                    // Snow that melts by itself lies here unrounded. At the same moment it is the
                    // same, in a copy of its own.
                    assert!(again.exact.is_some() || Arc::ptr_eq(&a, again));
                    assert_eq!(look(&w, *k), was);
                }
                let after = books(&mut w.inventory()).map(|n| *n);
                for ((a, b), held) in before.into_iter().zip(after).zip(held) {
                    assert!(
                        (a - b).abs() <= 1e-12 * a.abs().max(1e-3) + f64::EPSILON * held,
                        "{a:e} m3 became {b:e} of {held:e}"
                    );
                }
            }
            eprintln!("{air} °C: {} at rest, {visits} visited", rest.len());
            assert!(
                visits >= 8,
                "{air} °C: only {visits} of them stayed at rest"
            );
        }
    }

    /// Nanoseconds that this thread has computed for each of `n` calls.
    fn cost(n: usize, mut f: impl FnMut(usize)) -> f64 {
        let begin = crate::census::cpu_ms();
        for i in 0..n {
            f(i);
        }
        (crate::census::cpu_ms() - begin) * 1e6 / n as f64
    }
    #[test]
    #[ignore = "What it costs to put a tile away and to look at it"]
    fn costs() {
        let mut w = crate::divide::open(Scenario::ProvingGround, 42);
        for tick in 0..1200 {
            w.step(
                1. / 60.,
                crate::Controls {
                    throttle: 1.,
                    steer: [0., -0.12, 0.05, -0.05, 0.12][(tick / 240) % 5],
                    ..Default::default()
                },
            );
        }
        let m = &w.bed.map;
        let all: Vec<_> = m.dormant.iter().map(|(k, a)| (k, a.clone())).collect();
        // The tracks, which hold most of the bytes, are the dear ones.
        let mean = all.iter().map(|a| a.1.bytes()).sum::<usize>() / all.len();
        let all: Vec<_> = all.into_iter().filter(|a| a.1.bytes() > mean).collect();
        let virgin: Vec<_> = all.iter().map(|(k, _)| m.site.tile(*k)).collect();
        let n = all.len();
        let mut sum = 0.;
        let point = cost(n * 256 * 20, |i| {
            let (j, i) = (i / 256 % n, i * 37 % 256);
            sum += all[j].1.point(virgin[j][i], i).env.water.bed;
        });
        let copy = cost(n * 256 * 20, |i| {
            let (j, i) = (i / 256 % n, i * 37 % 256);
            sum += std::hint::black_box(virgin[j][i]).env.water.bed;
        });
        let initial = cost(n * 256, |i| {
            sum += m
                .site
                .initial(cell_key(all[i / 256].0, i % 256))
                .env
                .water
                .bed
        });
        let tile = cost(n * 4, |i| sum += m.site.tile(all[i % n].0)[0].env.water.bed);
        let fresh = cost(n * 4, |i| {
            sum += Patch::new(all[i % n].0, &m.site, 0).data[0].env.water.bed
        });
        let mut patches: Vec<_> = all
            .iter()
            .map(|(k, _)| Patch::new(*k, &m.site, 0))
            .collect();
        let restore = cost(n, |i| all[i].1.clone().restore(&mut patches[i]));
        let encode = cost(n, |i| {
            sum += Archive::encode(&mut patches[i], &m.site, 9, m.now)
                .unwrap()
                .bytes() as f64
        });
        eprintln!(
            "{n} tiles of tracks, {} bytes each: point {:.0} ns, generated cell {initial:.0} ns, \
            restore {:.1} us, encode {:.1} us, generated tile {:.1} us, a patch {:.1} us ({sum:.0})",
            all.iter().map(|a| a.1.bytes()).sum::<usize>() / n,
            point - copy,
            restore / 1e3,
            encode / 1e3,
            tile / 1e3,
            fresh / 1e3
        );
    }

    #[test]
    fn encode_reuses_untouched_base_without_regenerating_site() {
        use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

        struct Counted(Arc<AtomicUsize>);
        impl crate::Geology for Counted {
            fn column(&self, cell: [i128; 2]) -> crate::Column {
                let [x, z] = cell.map(|c| (c as f64 + 0.5) * CELL);
                crate::Column {
                    height: 0.03 * x - 0.02 * z,
                    soil: [0., 0.5, 0., 0.],
                    ..Default::default()
                }
            }
            fn ground(&self, cell: [i128; 2], air_c: f64) -> (GroundCell, f64) {
                self.0.fetch_add(1, Relaxed);
                let col = self.column(cell);
                (col.cell(air_c), 0.05)
            }
        }

        let calls = Arc::new(AtomicUsize::new(0));
        let site = Site::new(Arc::new(Counted(calls.clone())));
        let mut t = Patch::new([3, -4], &site, 0);
        site.forget();
        let after_new = calls.load(Relaxed);
        t.data[17].layer.soil[1] += 0.05;
        t.data[17].sync();
        t.touch(2);
        let mut reference = t.clone();
        reference.untouched = None;
        let cached = Archive::encode(&mut t, &site, 3, 120.).expect("encoded");
        assert_eq!(
            calls.load(Relaxed),
            after_new,
            "Archive::encode must reuse Patch::untouched instead of regenerating site.tile"
        );
        let fresh = Archive::encode(&mut reference, &site, 3, 120.).expect("reference");
        assert!(calls.load(Relaxed) > after_new, "nothing counts here");
        assert_eq!(cached.bytes, fresh.bytes);
        assert_eq!(t.data, reference.data);
    }

    #[test]
    fn untouched_copy_is_zero_for_unaltered_and_reused_for_driven_tiles() {
        use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

        struct Counted(Arc<AtomicUsize>);
        impl crate::Geology for Counted {
            fn column(&self, cell: [i128; 2]) -> crate::Column {
                let [x, z] = cell.map(|c| (c as f64 + 0.5) * CELL);
                crate::Column {
                    height: 0.03 * x - 0.02 * z,
                    soil: [0., 0.5, 0., 0.],
                    ..Default::default()
                }
            }
            fn ground(&self, cell: [i128; 2], air_c: f64) -> (GroundCell, f64) {
                self.0.fetch_add(1, Relaxed);
                let col = self.column(cell);
                (col.cell(air_c), 0.05)
            }
        }

        let calls = Arc::new(AtomicUsize::new(0));
        let site = Site::new(Arc::new(Counted(calls.clone())));

        // Coarse unaltered tile drops untouched immediately (0 handles, 0 extra copies).
        let mut coarse = Patch::new([1, 2], &site, 2);
        assert!(coarse.untouched.is_none());
        assert!(!coarse.untouched_copy());

        // Fine unaltered tile shares data with 0 extra copies; coarsening drops it.
        let mut fine = Patch::new([2, 2], &site, 0);
        assert!(!fine.untouched_copy());
        fine.adapt(2);
        assert!(fine.untouched.is_none());
        assert!(!fine.untouched_copy());

        // Refining an unaltered coarse tile back to level 0 re-attaches a zero-copy handle;
        // once driven over (altered), coarsening preserves it so retirement skips site.tile.
        coarse.adapt(0);
        assert!(!coarse.untouched_copy());
        coarse.data[17].layer.soil[1] += 0.05;
        coarse.data[17].sync();
        coarse.touch(2);
        assert!(coarse.untouched_copy());
        coarse.adapt(2);
        assert!(coarse.untouched_copy());
        site.forget();
        let before_retire = calls.load(Relaxed);
        let mut reference = coarse.clone();
        reference.untouched = None;
        let cached = Archive::encode(&mut coarse, &site, 3, 120.).expect("encoded");
        assert_eq!(
            calls.load(Relaxed),
            before_retire,
            "driven-over tile must still retire without regenerating site.tile"
        );
        let fresh = Archive::encode(&mut reference, &site, 3, 120.).expect("reference");
        assert!(calls.load(Relaxed) > before_retire, "nothing counts here");
        assert_eq!(cached.bytes, fresh.bytes);

        // A tile altered while still coarse holds no copy and falls back to site.tile on retire.
        let mut outer = Patch::new([4, 4], &site, 2);
        outer.transform(0, |c, _| {
            c.layer.soil[1] += 0.02;
            c.sync();
            true
        });
        outer.alter(2);
        assert!(outer.untouched.is_none());
        assert!(!outer.untouched_copy());
        site.forget();
        let before_outer = calls.load(Relaxed);
        assert!(Archive::encode(&mut outer, &site, 3, 120.).is_some());
        assert!(calls.load(Relaxed) > before_outer);

        // Live pickup drive: 0 untouched copies held by unaltered tiles.
        let mut world = crate::Domain::new_with_pickup(|_| crate::Column {
            soil: [0., 0.6, 0., 0.],
            ..Default::default()
        });
        let go = crate::Controls {
            throttle: 0.7,
            ..Default::default()
        };
        for _ in 0..90 {
            world.step(1. / 60., go);
        }
        let [_altered, unaltered] = world.bed.map.untouched_copies();
        assert_eq!(unaltered, 0, "unaltered resident tiles must hold 0 copies");
    }

    #[test]
    fn weathered_coarse_tile_refined_and_altered_encodes_against_raw_site() {
        use crate::{
            Column, Domain, Location,
            sky::{Planet, Sky, Spell},
        };
        let snows = Spell {
            pressure: 101_325.,
            t: 266.,
            humidity: 0.7,
            wind: [4., 0.],
            firm: 0.0035,
            cloud: 1.,
            rain: 6. / 3600.,
            showers: 0.,
            dust: 0.,
        };
        let mut w = Domain::new_empty(|_: [f64; 2]| Column {
            soil: [0., 0.1, 0.4, 0.1],
            moisture: 0.4,
            ..Column::default()
        });
        w.set_sky(
            Sky::new(
                Planet::earth(),
                crate::sky::Site::default(),
                15.4 * 86400.,
                snows,
            ),
            60.,
        );
        for _ in 0..1200 {
            w.step_empty(1. / 60., Location::ZERO);
        }
        // Step onto fresh terrain so newly loaded coarse/fine tiles catch up via Weathering::join
        // with `!t.altered` and `snow_swe > 0`.
        w.step_empty(1. / 60., Location::new(80., 0., 0.));
        // Zero extra untouched copies held on unaltered tiles even under active snowfall.
        let [_altered, unaltered] = w.bed.map.untouched_copies();
        assert_eq!(
            unaltered, 0,
            "unaltered weathered tiles must hold 0 untouched copies"
        );
        let (site, now) = (w.bed.map.site.clone(), w.bed.map.now);
        let idx = w
            .bed
            .map
            .patches
            .iter()
            .position(|t| !t.altered && t.data.iter().any(|c| c.env.snow_swe > 1e-4))
            .expect("an unaltered weathered tile");
        let mut t = w.bed.map.patches.swap_remove(idx);
        t.adapt(2);
        assert!(t.untouched.is_none());
        t.adapt(0);
        assert!(
            t.untouched.is_none(),
            "refining a weathered coarse tile must not cache weathered cells as untouched"
        );
        t.data[17].layer.soil[1] += 0.05;
        t.data[17].sync();
        t.touch(2);
        let mut reference = t.clone();
        reference.untouched = None;
        let encoded = Archive::encode(&mut t, &site, 3, now).expect("encoded");
        let fresh = Archive::encode(&mut reference, &site, 3, now).expect("reference");
        assert_eq!(encoded.bytes, fresh.bytes);
        assert_eq!(t.data, reference.data);
    }
}
