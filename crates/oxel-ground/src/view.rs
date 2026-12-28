//! The ground as a picture sees it: numbers read where they lie.
//!
//! A tile that nobody drives over holds large cells, and what it kept of the
//! fine ones when it grew coarse. A [`Reader`] walks from the large cell down to
//! one fine cell. It works out only what shows there unless a moving bed
//! needs the solver's centre of mass. What it remembers goes with it before
//! the next tick, so there is nothing to throw away when a wave passes.
//!
//! - **Solid ground:** a fine cell keeps its own soil and snow and takes its
//!   part in what its parent has gained or lost since. A solver refines a tile
//!   by the same rule ([`crate::ground`]).
//! - **Free water** is drawn as the solver has it: one level, one speed and one
//!   load for each large cell, over the fine beds under it. What the fine cells
//!   kept are waves that have long gone. Only a cell that is partly dry and has
//!   not changed shows them, because it may hold puddles at several levels.
//! - **Between the middles of cells** a picture shows the mean of the four around
//!   the place, by how near they are. Where there are finer cells, see
//!   [`crate::atlas::leaf`], those are the ones around it.
use crate::{
    CELL, Location, TerrainSample,
    atlas::{Atlas, Key, Known, Lying, Patch, SIDE, Weathering, add, leaf::Relief, local, tile},
    ground::{GroundCell, distribute, packed, saturate},
    projection::{Cover, Optics},
    surface::{Corner, falls, level_between},
};
use oxel_soil::Layer;
type Water = oxel_hydro::Cell<16>;
use oxel_systems::math::{cross, unit_or};

/// Index in a tile at `level` of the cell over fine cell `i`.
#[inline]
fn over(i: usize, level: usize) -> usize {
    ((i / SIDE) >> level) * (SIDE >> level) + ((i % SIDE) >> level)
}

/// A share of 0 to 1 that follows its parent.
#[inline]
fn share(kept: f64, mean: f64, now: f64) -> f64 {
    if now == mean {
        kept
    } else {
        saturate(kept, mean, now)
    }
}
/// How packed a cell is with so much soil. Its parent was as packed as its four cells
/// were together, and what came or went since counts among them first.
#[inline]
fn packs(kept: &Layer, mean: &Layer, four: Option<[&GroundCell; 4]>, now: ([f64; 4], f64)) -> f64 {
    let was = match four {
        Some(four) if now.0 != mean.soil => packed(four.into_iter().map(|c| {
            let soil = std::array::from_fn(|k| distribute(c.layer.soil[k], mean.soil[k], now.0[k]));
            Layer { soil, ..c.layer }
        })),
        _ => mean.compaction,
    };
    share(kept.compaction, was, now.1)
}

/// What a parent was, one of the four cells below it, and all of them.
type Family<'a> = (&'a GroundCell, &'a GroundCell, [&'a GroundCell; 4]);

impl Patch {
    /// The large cell over fine cell `i`, and below it for each level the mean
    /// and the cells that were kept.
    #[inline]
    fn walk(&self, i: usize) -> (&GroundCell, impl Iterator<Item = Family<'_>>) {
        let kept = self.kept();
        // Nobody has changed it, so it is what it was.
        let level = if self.altered { self.level } else { 0 };
        let top = match self.level {
            0 => &self.data[i],
            _ if level == 0 => &kept[0].pixels[i],
            l => &self.data[over(i, l)],
        };
        let family = move |l: usize| {
            let (cells, c, n) = (&kept[l].pixels, over(i, l), SIDE >> l);
            let first = c - c % 2 - (c / n % 2) * n;
            (
                &kept[l].mean[over(i, l + 1)],
                &cells[c],
                [0, 1, n, n + 1].map(|k| &cells[first + k]),
            )
        };
        (top, (0..level).rev().map(family))
    }

    #[inline]
    pub(crate) fn cover(&self, i: usize) -> Cover {
        let (top, walk) = self.walk(i);
        let (mut soil, mut ice, mut rock) = (top.layer.soil, top.env.snow_swe, top.substrate);
        let (mut wet, mut snow, mut bed, mut compaction) = (
            top.layer.moisture,
            top.env.snow_depth,
            top.layer.bed,
            top.layer.compaction,
        );
        for (mean, kept, four) in walk {
            compaction = packs(&kept.layer, &mean.layer, Some(four), (soil, compaction));
            soil = std::array::from_fn(|k| {
                distribute(kept.layer.soil[k], mean.layer.soil[k], soil[k])
            });
            ice = distribute(kept.env.snow_swe, mean.env.snow_swe, ice);
            wet = share(kept.layer.moisture, mean.layer.moisture, wet);
            snow = distribute(kept.env.snow_depth, mean.env.snow_depth, snow);
            (rock, bed) = (kept.substrate, kept.layer.bed);
        }
        Cover {
            soil,
            rock,
            ice,
            wet,
            bed: Layer {
                bed,
                soil,
                compaction,
                ..Layer::default()
            }
            .height()
                + snow,
        }
    }

    /// The largest cell over fine cell `i` whose water stands at one level, the
    /// level of the tile where that is a cell, and how far its bed has risen since
    /// then. A cell that is partly dry and holds the water it had when it was
    /// joined counts as its parts.
    #[inline]
    fn pool(&self, i: usize) -> (&GroundCell, usize, f64) {
        let kept = self.kept();
        let mut l = self.level;
        if l > 0 && !self.altered {
            return (&kept[0].pixels[i], 0, 0.);
        }
        let mut cell = &self.data[over(i, l)];
        let mut rise = 0.;
        while l > 0 {
            let (c, now) = (over(i, l), &cell.env.water);
            if !self.shapes[l - 1].partially_wet(c, now.depth) {
                break;
            }
            let was = &kept[l - 1].mean[c].env.water;
            if now.depth != was.depth {
                break;
            }
            rise += now.bed - was.bed;
            l -= 1;
            cell = &kept[l].pixels[over(i, l)];
        }
        (cell, l, rise)
    }
    /// The free water over fine cell `i`.
    #[inline]
    fn level(&self, i: usize) -> Level {
        let (cell, l, rise) = self.pool(i);
        let (water, bed) = (&cell.env.water, cell.env.water.bed + rise);
        let mut level = match l {
            0 => Level {
                head: bed + water.depth,
                depth: water.depth,
                held: 0.,
                side: 1,
            },
            _ => {
                let shape = &self.shapes[l - 1];
                let floor = shape.floor(i);
                let top = if water.depth > 0. {
                    shape.level(over(i, l), water.depth).max(floor)
                } else {
                    floor
                };
                Level {
                    head: bed + top,
                    depth: top - floor,
                    held: 0.,
                    side: 1 << l,
                }
            }
        };
        // Hardly ever: only wheels and what floats dip into water.
        if self.contacted {
            level.held = self.data[over(i, self.level)].env.displacement;
            level.head += level.held;
        }
        level
    }
    /// How the free water over fine cell `i` runs.
    #[inline]
    fn current(&self, i: usize) -> Current {
        Current::of(self.pool(i).0)
    }
}

/// Free water in one fine cell.
#[derive(Clone, Copy, Default)]
struct Level {
    /// Height of its surface, or of the bed where it is dry [m].
    head: f64,
    depth: f64,
    /// By how much something that dips into it lifts it [m].
    held: f64,
    /// Fine cells along a side of the cell that has this level.
    side: usize,
}
impl Level {
    #[inline]
    fn of(c: &GroundCell) -> Self {
        let w = &c.env.water;
        Self {
            head: w.bed + w.depth,
            depth: w.depth,
            held: 0.,
            side: 1,
        }
    }
    #[inline]
    fn water(&self) -> f64 {
        self.depth + self.held
    }
    /// Whether the water stands higher than the bed, as far as numbers go.
    #[inline]
    fn covers(&self) -> bool {
        self.head - self.water() < self.head
    }
    #[inline]
    fn corner(&self) -> Corner {
        Corner {
            bed: self.head - self.water(),
            level: self.head,
            depth: if self.covers() { self.water() } else { 0. },
        }
    }
}

/// How far the water of a cell so many metres wide has moved, in the least steps
/// that show. One of them turns what the surface mirrors by half a milliradian,
/// which is less than a pixel. `bed` is its lowest and its highest part where not
/// all of it is wet. The level then moves by more than the mean depth.
pub(crate) fn steps(
    was: &Water,
    now: &oxel_hydro::flow::Water,
    cargo: Option<&oxel_hydro::flow::Cargo>,
    width: f64,
    bed: Option<[f64; 2]>,
) -> f64 {
    /// Change of the slope of the surface.
    const LEAN: f64 = 2.5e-4;
    /// Change of its speed [m/s].
    const SPEED: f64 = 2e-3;
    /// Change of what is in it, as a share of that and as a depth [m]. So much
    /// clay swallows a hundredth of the light.
    const LOAD: [f64; 2] = [0.01, 5e-9];
    // A film shows how thick it is, and whether it is there.
    let deep = was.depth.max(now.depth);
    let wet = bed.map_or(1., |[low, high]| (deep / (high - low)).min(1.));
    let least = (LEAN * width * wet).min(0.1 * deep);
    let level = if was.depth == now.depth {
        0.
    } else {
        (now.depth - was.depth).abs() / least
    };
    let speed = (now.speed[0] - was.vx).hypot(now.speed[1] - was.vz) / SPEED;
    let Some(cargo) = cargo else {
        return level.max(speed);
    };
    let load = was.cargo[..4]
        .iter()
        .zip(cargo)
        .map(|(a, b)| (a - b).abs() / (LOAD[0] * a + LOAD[1]));
    load.fold(level.max(speed), f64::max)
}

/// Speed of the free water, and what a cubic metre of it carries.
#[derive(Clone, Copy, Default)]
struct Current {
    flow: [f64; 2],
    load: [f64; 4],
}
impl Current {
    #[inline]
    fn of(c: &GroundCell) -> Self {
        let w = &c.env.water;
        if w.depth <= 0. {
            return Self::default();
        }
        Self {
            flow: [w.vx, w.vz],
            load: std::array::from_fn(|k| w.cargo[k] / w.depth),
        }
    }
}

/// Soil and snow of one fine cell.
#[derive(Clone, Copy)]
struct Solid {
    layer: Layer,
    snow: f64,
    ice: f64,
    drift: [f64; 2],
}
impl Solid {
    #[inline]
    fn of(c: &GroundCell) -> Self {
        let l = &c.layer;
        let layer = Layer {
            bed: l.bed,
            soil: l.soil,
            travel: l.travel,
            moisture: l.moisture,
            compaction: l.compaction,
            rut: l.rut,
            ..Default::default()
        };
        Self {
            layer,
            snow: c.env.snow_depth,
            ice: c.env.snow_swe,
            drift: c.snow_drift,
        }
    }
    #[inline]
    fn under(self, mean: &GroundCell, kept: &GroundCell, four: Option<[&GroundCell; 4]>) -> Self {
        let (now, was, own) = (&self.layer, &mean.layer, &kept.layer);
        let soil: [f64; 4] =
            std::array::from_fn(|k| distribute(own.soil[k], was.soil[k], now.soil[k]));
        let ice = distribute(kept.env.snow_swe, mean.env.snow_swe, self.ice);
        let loose = soil.iter().sum::<f64>() > 0.;
        Self {
            layer: Layer {
                bed: own.bed,
                soil,
                travel: std::array::from_fn(|k| {
                    if loose {
                        own.travel[k] + (now.travel[k] - was.travel[k])
                    } else {
                        0.
                    }
                }),
                moisture: share(own.moisture, was.moisture, now.moisture),
                compaction: packs(own, was, four, (now.soil, now.compaction)),
                rut: distribute(own.rut, was.rut, now.rut),
                ..Default::default()
            },
            snow: distribute(kept.env.snow_depth, mean.env.snow_depth, self.snow),
            ice,
            drift: std::array::from_fn(|k| {
                if ice > 0. {
                    kept.snow_drift[k] + (self.drift[k] - mean.snow_drift[k])
                } else {
                    0.
                }
            }),
        }
    }
}

/// What moves in a picture while only water moves.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Wet {
    /// Depth with whatever dips into the water, and without [m].
    pub water: f64,
    pub liquid: f64,
    pub normal: [f64; 3],
    pub flow: [f64; 2],
    pub sediment: [f64; 4],
}
impl Wet {
    pub fn of(s: &TerrainSample) -> Self {
        Self {
            water: s.water,
            liquid: s.liquid,
            normal: s.water_normal,
            flow: s.flow,
            sediment: s.sediment,
        }
    }
    /// Show it over ground of which you know the rest.
    pub fn show(self, s: &mut TerrainSample) {
        (s.water, s.liquid, s.water_normal, s.flow, s.sediment) = (
            self.water,
            self.liquid,
            self.normal,
            self.flow,
            self.sediment,
        );
    }
}

/// Where the numbers of one fine cell lie.
#[derive(Clone, Copy)]
enum Place<'a> {
    Tile(&'a Patch, usize),
    /// Land as it was made or as it was put away.
    Stored(&'a GroundCell),
    /// One of the finer cells of a leaf, with the cell above it as it was when both
    /// last agreed, and as it is. The leaf takes over in the next tick what has
    /// happened to that one since.
    Finer(&'a GroundCell, [&'a GroundCell; 2]),
}
impl Place<'_> {
    #[inline]
    fn solid(self) -> Solid {
        match self {
            Place::Tile(t, i) => {
                let (top, walk) = t.walk(i);
                let mut now = Solid::of(top);
                for (mean, kept, four) in walk {
                    // When moving soil also gains or loses mass, its old centre
                    // no longer locates the material label. Use the solver's
                    // centre after sharing the new soil among all four cells.
                    if now.layer.travel != mean.layer.travel
                        && (now.layer.soil != mean.layer.soil
                            || now.layer.compaction != mean.layer.compaction)
                    {
                        return Solid::of(&t.fine(i));
                    }
                    now = now.under(mean, kept, Some(four));
                }
                now
            }
            Place::Stored(c) => Solid::of(c),
            Place::Finer(c, [was, now]) => Solid::of(now).under(was, c, None),
        }
    }
    #[inline]
    fn level(self) -> Level {
        match self {
            Place::Tile(t, i) => t.level(i),
            Place::Stored(c) => Level::of(c),
            Place::Finer(c, [was, now]) => {
                let (own, held) = (c.env.water.depth, c.env.displacement);
                let rise = if own > 0. {
                    now.env.water.depth - was.env.water.depth
                } else {
                    0.
                };
                let depth = if now.env.water.depth > 0. {
                    (own + rise).max(0.)
                } else {
                    0.
                };
                let bed = c.env.water.bed + (now.env.water.bed - was.env.water.bed);
                Level {
                    head: bed + depth + held,
                    depth,
                    held,
                    side: 1,
                }
            }
        }
    }
    #[inline]
    fn current(self) -> Current {
        match self {
            Place::Tile(t, i) => t.current(i),
            Place::Stored(c) => Current::of(c),
            Place::Finer(c, above) => {
                let (own, [was, now]) = (Current::of(c), above.map(Current::of));
                Current {
                    flow: std::array::from_fn(|k| own.flow[k] + (now.flow[k] - was.flow[k])),
                    load: std::array::from_fn(|k| {
                        (own.load[k] + (now.load[k] - was.load[k])).max(0.)
                    }),
                }
            }
        }
    }
    /// Asphalt, rock and joints, and plants. They never move.
    #[inline]
    fn fixed(self) -> (f64, [f64; 2], [f64; 5]) {
        let c = match self {
            Place::Tile(t, i) if t.level == 0 => &t.data[i],
            Place::Tile(t, i) => &t.kept()[0].pixels[i],
            Place::Stored(c) | Place::Finer(c, _) => c,
        };
        let [a, b, d, e] = c.turf;
        (c.asphalt, c.substrate, [a, b, d, e, c.crowns])
    }
}

/// The four cells around a place, x first.
struct Around {
    /// The cells themselves, and the coarse ones that they are or lie in.
    near: [Key; 4],
    above: [Key; 4],
    /// Whether they are finer than those.
    finer: [bool; 4],
    /// By how much the surface there stands above them [m].
    rise: [f64; 4],
    /// How far the place lies from the first cell to the last, from 0 to 1.
    along: [f64; 2],
    /// Metres between two cells.
    pitch: f64,
}
impl Around {
    fn shares(&self) -> [f64; 4] {
        let [x, z] = self.along;
        [(1. - x) * (1. - z), x * (1. - z), (1. - x) * z, x * z]
    }
    /// What a quantity changes by from cell to cell along X and along Z.
    fn slope(&self, h: [f64; 4]) -> [f64; 2] {
        let [x, z] = self.along;
        [
            (1. - z) * (h[1] - h[0]) + z * (h[3] - h[2]),
            (1. - x) * (h[2] - h[0]) + x * (h[3] - h[1]),
        ]
    }
    /// The cells before the first two along X and along Z, where the place lies on a line
    /// through the middles of cells. There the ground has a slope to each side.
    fn behind(&self) -> [Option<[Key; 2]>; 2] {
        let coarse = !self.finer.contains(&true);
        let on = |axis: usize| coarse && self.along[axis] == 0.;
        let [a, b, c, _] = self.near;
        [
            on(0).then(|| [a, c].map(|k| add(k, -1, 0))),
            on(1).then(|| [a, b].map(|k| add(k, 0, -1))),
        ]
    }
    /// The same as [`Self::slope`], and the mean of both sides on such a line. So a place
    /// between two cells leans as the middles of both do.
    fn slope_of(&self, h: [f64; 4], behind: [Option<[f64; 2]>; 2]) -> [f64; 2] {
        let ahead = self.slope(h);
        std::array::from_fn(|axis| {
            let Some(low) = behind[axis] else {
                return ahead[axis];
            };
            let share = self.along[1 - axis];
            let first = [h[0], h[2 - axis]];
            let back = (1. - share) * (first[0] - low[0]) + share * (first[1] - low[1]);
            0.5 * (ahead[axis] + back)
        })
    }
    fn normal(&self, h: [f64; 4]) -> [f64; 3] {
        let [x, z] = self.slope(h);
        unit_or([-x, self.pitch, -z], [0., 1., 0.])
    }
    fn wet(&self, cells: [Waters; 4]) -> Wet {
        if cells.iter().all(|c| c.level.water() <= 0.) {
            return Wet {
                normal: [0., 1., 0.],
                ..Wet::default()
            };
        }
        // Beside a leaf the bed of a large cell goes on where it is, and its water stays level.
        let corners = std::array::from_fn(|k| {
            let l = &cells[k].level;
            let own = l.corner();
            Corner {
                bed: own.bed + self.rise[k],
                ..own
            }
        });
        let shares = self.shares();
        let (water, tops) = level_between(&corners, shares, self.pitch);
        let mut wet = Wet {
            water,
            normal: self.normal(tops),
            ..Wet::default()
        };
        for (Waters { level, now }, share) in cells.iter().zip(shares) {
            let depth = share * level.depth;
            if depth > 0. {
                wet.liquid += depth;
                (0..2).for_each(|k| wet.flow[k] += depth * now.flow[k]);
                (0..4).for_each(|k| wet.sediment[k] += depth * now.load[k]);
            }
        }
        if wet.liquid > 0. {
            wet.flow = wet.flow.map(|v| v / wet.liquid);
            wet.sediment = wet.sediment.map(|v| v / wet.liquid);
        }
        wet
    }
    fn ground(
        &self,
        cells: [Grounds; 4],
        behind: [Option<[Grounds; 2]>; 2],
        phase: [f64; 2],
        weather: f64,
    ) -> TerrainSample {
        // All in one loop over plain numbers, which the processor takes several at once.
        let mut mean = [0.; LANES];
        let (mut height, mut bedrock) = (0., 0.);
        for ((Grounds { top, lanes, .. }, rise), share) in
            cells.iter().zip(self.rise).zip(self.shares())
        {
            height += share * (top + rise);
            bedrock += share * (lanes[0] + rise);
            for (sum, own) in mean.iter_mut().zip(lanes) {
                *sum += share * own;
            }
        }
        let mut s = TerrainSample {
            phase,
            weather,
            height,
            bedrock,
            ..shown(&mean)
        };
        s.material = crate::projection::mineral(s.soil);
        s.snow_density = if s.snow > 0. {
            1000. * s.snow_swe / s.snow
        } else {
            150.
        };
        let [x, z] = self.slope_of(
            std::array::from_fn(|k| cells[k].top + self.rise[k]),
            behind.map(|two| two.map(|two| two.map(|c| c.top))),
        );
        s.normal = unit_or([-x, self.pitch, -z], [0., 1., 0.]);
        let labels: [_; 4] = std::array::from_fn(|k| {
            let [x, y, z] = cells[k].label();
            [x, y + self.rise[k], z]
        });
        let before = behind.map(|two| two.map(|two| two.map(|c| c.label())));
        let slopes: [_; 3] = std::array::from_fn(|i| {
            let before = before.map(|two| two.map(|two| two.map(|l| l[i])));
            self.slope_of(labels.map(|l| l[i]), before)
        });
        let [mut dx, mut dz] = [0, 1].map(|k| slopes.map(|s| s[k]));
        dx[0] += self.pitch;
        dz[2] += self.pitch;
        s.label_normal = unit_or(cross(dz, dx), s.normal);
        s
    }
}

/// Reads the ground for a picture.
#[derive(Clone, Copy)]
pub(crate) struct Look<'a> {
    pub originals: Option<&'a crate::site::Originals>,
    pub map: &'a Atlas,
    /// The weather that pictures show, where nobody works on the ground.
    pub weather: Option<&'a Weathering>,
}

impl<'a> Look<'a> {
    /// The tile that holds the land there now. Without one it lies as it was made
    /// or as it was put away.
    #[inline]
    fn tile(self, key: Key) -> Option<&'a Patch> {
        let t = self.map.ids.get(&key).map(|&i| &self.map.patches[i])?;
        // Prefetching for a camera restores the resting columns only.
        // An archived current still needs the drag applied by full_in.
        (t.active || self.weather.is_none() && self.map.drifts.get(&key).is_none()).then_some(t)
    }
    /// One cell of all the other land.
    pub fn full(self, c: Key) -> GroundCell {
        self.map.full_from(self.weather, c, self.originals)
    }
    /// Until when the land of a tile knows the weather, if there is any. `found` is
    /// what [`Self::tile`] has of it.
    pub fn known(self, key: Key, found: Option<&'a Patch>) -> Option<Known<'a>> {
        let (map, weather) = (self.map, self.weather?);
        let tile = found.or_else(|| map.ids.get(&key).map(|&i| &map.patches[i]));
        let stored = if tile.is_none() {
            map.archived(key)
        } else {
            None
        };
        Some(weather.known(tile, stored.as_deref()))
    }
}

/// The free water of a cell, and its solid ground.
#[derive(Clone, Copy)]
struct Waters {
    level: Level,
    now: Current,
}
/// The solid ground of a cell: the height of its surface and of its soil, and all that
/// a place between cells shows the mean of, see [`shown`].
#[derive(Clone, Copy)]
struct Grounds {
    top: f64,
    soil: f64,
    lanes: [f64; LANES],
}
const LANES: usize = 24;
/// Bedrock, asphalt, depth of the soil, snow and the water in it, moisture, compaction and
/// rut. Then the soil by kind, its travel, rock and joints, the way of the
/// snow, and the plants.
fn shown(lanes: &[f64; LANES]) -> TerrainSample {
    let &[
        bedrock,
        asphalt,
        overburden,
        snow,
        snow_swe,
        moisture,
        compaction,
        rut,
        a,
        b,
        c,
        d,
        x,
        y,
        z,
        rock,
        joints,
        u,
        w,
        green,
        dry,
        moss,
        litter,
        crowns,
    ] = lanes;
    TerrainSample {
        bedrock,
        asphalt,
        overburden,
        snow,
        snow_swe,
        moisture,
        compaction,
        rut,
        soil: [a, b, c, d],
        transport: [x, y, z],
        substrate: [rock, joints],
        snow_transport: [u, w],
        turf: [green, dry, moss, litter],
        crowns,
        ..TerrainSample::default()
    }
}
impl Waters {
    fn of(place: Place) -> Self {
        let level = place.level();
        let now = if level.depth > 0. {
            place.current()
        } else {
            Current::default()
        };
        Self { level, now }
    }
}
impl Grounds {
    fn of(place: Place) -> Self {
        let (asphalt, [rock, joints], [green, dry, moss, litter, crowns]) = place.fixed();
        let Solid {
            layer: l,
            snow,
            ice,
            drift: [u, w],
        } = place.solid();
        let ([a, b, c, d], [x, y, z]) = (l.soil, l.travel);
        let soil = l.height();
        let lanes = [
            l.bed,
            asphalt,
            l.depth(),
            snow,
            ice,
            l.moisture,
            l.compaction,
            l.rut,
            a,
            b,
            c,
            d,
            x,
            y,
            z,
            rock,
            joints,
            u,
            w,
            green,
            dry,
            moss,
            litter,
            crowns,
        ];
        Self {
            top: soil + snow,
            soil,
            lanes,
        }
    }
    /// Beside land that knows the weather until another moment it lies as it would
    /// then, or a step in the snow would show where two tiles meet.
    fn meets(&mut self, own: &Known, beside: &Known) {
        if let Some(goes) = own.to(beside) {
            let l = &mut self.lanes;
            let is = goes(Lying {
                ice: l[4],
                depth: l[3],
                wet: l[5],
                soil: [l[8], l[9], l[10], l[11]],
            });
            (l[4], l[3], l[5]) = (is.ice, is.depth, is.wet);
            self.top = self.soil + l[3];
        }
    }
    /// Where the mark that lies on top of the soil came from.
    fn label(&self) -> [f64; 3] {
        let [x, y, z] = [self.lanes[12], self.lanes[13], self.lanes[14]];
        [-x, self.soil - y, -z]
    }
}

/// What was found last at keys that lie close together. Eight rows of 128 never
/// push each other out.
struct Kept<T> {
    slots: Vec<u16>,
    found: Vec<(Key, T)>,
}
impl<T> Default for Kept<T> {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            found: Vec::new(),
        }
    }
}
impl<T: Clone> Kept<T> {
    const NONE: u16 = u16::MAX;
    #[inline]
    fn slot([x, z]: Key) -> usize {
        (x & 127 | (z & 7) << 7) as usize
    }
    #[inline]
    fn get(&self, key: Key) -> Option<&T> {
        let at = *self.slots.get(Self::slot(key))?;
        self.found
            .get(at as usize)
            .filter(|f| f.0 == key)
            .map(|f| &f.1)
    }
    /// Forget everything, and keep the room for as much again.
    fn clear(&mut self) {
        if !self.found.is_empty() {
            self.found.clear();
            self.slots.fill(Self::NONE);
        }
    }
    fn put(&mut self, key: Key, value: T) {
        if self.slots.is_empty() {
            self.slots = vec![Self::NONE; 1024];
        }
        let slot = &mut self.slots[Self::slot(key)];
        if *slot == Self::NONE {
            *slot = self.found.len() as u16;
            self.found.push((key, value));
        } else {
            self.found[*slot as usize] = (key, value);
        }
    }
}

/// Who knows the finer cells of a place.
#[derive(Clone, Copy)]
enum Shape<'a> {
    Leaf(&'a Patch),
    /// What is left of a leaf that was put away.
    Record(&'a Relief),
    Coarse,
}

/// What a [`Reader`] has found, by the key of a tile, of a leaf or of a cell.
#[derive(Default)]
struct Rooms<'a> {
    tiles: Kept<(Option<&'a Patch>, Option<Known<'a>>)>,
    shapes: Kept<Shape<'a>>,
    waters: Kept<Waters>,
    grounds: Kept<Grounds>,
    /// The same for finer cells.
    fine_waters: Kept<Waters>,
    fine_grounds: Kept<Grounds>,
    covers: Kept<Cover>,
    /// Whether the print of a shape lies in a cell and holds against finer ones.
    shaped: Kept<bool>,
}
impl Rooms<'_> {
    /// Empty rooms for another moment of the land. The memory stays, also where
    /// references into the land were: a list that turns into one of the same size
    /// takes no new memory.
    fn emptied<'b>(mut self) -> Rooms<'b> {
        self.tiles.clear();
        self.shapes.clear();
        self.waters.clear();
        self.grounds.clear();
        self.fine_waters.clear();
        self.fine_grounds.clear();
        self.covers.clear();
        self.shaped.clear();
        let Self {
            tiles,
            shapes,
            waters,
            grounds,
            fine_waters,
            fine_grounds,
            covers,
            shaped,
        } = self;
        Rooms {
            tiles: Kept {
                slots: tiles.slots,
                found: tiles.found.into_iter().map(|_| unreachable!()).collect(),
            },
            shapes: Kept {
                slots: shapes.slots,
                found: shapes.found.into_iter().map(|_| unreachable!()).collect(),
            },
            waters,
            grounds,
            fine_waters,
            fine_grounds,
            covers,
            shaped,
        }
    }
}
thread_local! {
    /// Those of the last reader of a thread, for its next one.
    static ROOMS: std::cell::Cell<Option<Rooms<'static>>> = const { std::cell::Cell::new(None) };
}

/// Reads places one after the other. It finds each tile and each cell once for all
/// places close together that show it. The land stands still meanwhile.
pub(crate) struct Reader<'a> {
    #[cfg(feature = "store")]
    pub(crate) active: Option<&'a crate::atlas::store::Active>,
    look: Look<'a>,
    /// Whether there is any finer cell.
    finer: bool,
    rooms: Rooms<'a>,
}
impl Drop for Reader<'_> {
    fn drop(&mut self) {
        ROOMS.set(Some(std::mem::take(&mut self.rooms).emptied()));
    }
}
impl<'a> Reader<'a> {
    #[cfg(feature = "store")]
    pub(crate) fn distant_height(&self, at: Location, level: usize, height: &mut f64) {
        if let Some(active) = self.active {
            self.look.map.distant_height(active, at.cell, level, height);
        }
    }

    pub fn new(look: Look<'a>) -> Self {
        let finer = !(look.map.leaves.is_empty() && look.map.reliefs.is_empty());
        Self {
            look,
            finer,
            #[cfg(feature = "store")]
            active: None,
            rooms: ROOMS.take().unwrap_or_default(),
        }
    }
    #[inline]
    fn tile(&mut self, key: Key) -> (Option<&'a Patch>, Option<Known<'a>>) {
        if let Some(found) = self.rooms.tiles.get(key) {
            return *found;
        }
        let tile = self.look.tile(key);
        let found = (tile, self.look.known(key, tile));
        self.rooms.tiles.put(key, found);
        found
    }
    /// Land without a tile. To make a cell of it takes long, so all of it is read.
    #[cold]
    fn bare(&mut self, c: Key) -> (Waters, Grounds) {
        let cell = self.look.full(c);
        let found = (
            Waters::of(Place::Stored(&cell)),
            Grounds::of(Place::Stored(&cell)),
        );
        self.rooms.waters.put(c, found.0);
        self.rooms.grounds.put(c, found.1);
        found
    }
    #[inline]
    fn water(&mut self, c: Key) -> Waters {
        if let Some(found) = self.rooms.waters.get(c) {
            return *found;
        }
        let Some(t) = self.tile(tile(c)).0 else {
            return self.bare(c).0;
        };
        let found = Waters::of(Place::Tile(t, local(c)));
        self.rooms.waters.put(c, found);
        found
    }
    #[inline]
    fn solid(&mut self, c: Key) -> Grounds {
        if let Some(found) = self.rooms.grounds.get(c) {
            return *found;
        }
        let Some(t) = self.tile(tile(c)).0 else {
            return self.bare(c).1;
        };
        let found = Grounds::of(Place::Tile(t, local(c)));
        self.rooms.grounds.put(c, found);
        found
    }
    fn shape(&mut self, leaf: Key) -> Shape<'a> {
        if let Some(found) = self.rooms.shapes.get(leaf) {
            return *found;
        }
        let map = self.look.map;
        let found = match map.leaf_ids.get(&leaf) {
            Some(&i) => Shape::Leaf(&map.leaves[i]),
            None => map
                .reliefs
                .get(&leaf)
                .map_or(Shape::Coarse, |r| Shape::Record(r)),
        };
        self.rooms.shapes.put(leaf, found);
        found
    }
    fn is_shaped(&mut self, c: Key) -> bool {
        if let Some(found) = self.rooms.shaped.get(c) {
            return *found;
        }
        let found = self.look.map.imprints.is_shaped(c);
        self.rooms.shaped.put(c, found);
        found
    }
    /// A finer cell of a leaf, with the cell above it. None where it was put away.
    fn leaf_place(&mut self, c: Key) -> Option<Place<'a>> {
        let (split, i) = (self.look.map.split, local(c));
        let Shape::Leaf(l) = self.shape(tile(c)) else {
            return None;
        };
        let k = split.over(i);
        let above = self
            .tile(split.host(l.key))
            .0
            .expect("a leaf lies on a tile");
        Some(Place::Finer(
            &l.data[i],
            [&l.above[k], &above.data[split.above(l.key, k)]],
        ))
    }
    /// Unfold the finer cells beside this one that lie in the same cell, too, because
    /// the places around read them as well.
    fn unfold(&mut self, c: Key) {
        let Shape::Record(shape) = self.shape(tile(c)) else {
            unreachable!("somebody has seen a finer cell")
        };
        let (split, leaf) = (self.look.map.split, tile(c));
        let above = split.cell(c);
        let [cell, w, e, n, s] = [[0, 0], [-1, 0], [1, 0], [0, -1], [0, 1]]
            .map(|[x, z]| self.look.full(add(above, x, z)));
        for (i, cell) in split.unfold(Some(shape), split.over(local(c)), &cell, [&w, &e, &n, &s]) {
            let key = add(
                leaf.map(|k| k * SIDE as i128),
                (i % SIDE) as i128,
                (i / SIDE) as i128,
            );
            self.rooms
                .fine_waters
                .put(key, Waters::of(Place::Stored(&cell)));
            self.rooms
                .fine_grounds
                .put(key, Grounds::of(Place::Stored(&cell)));
        }
    }
    fn fine_water(&mut self, c: Key) -> Waters {
        if let Some(found) = self.rooms.fine_waters.get(c) {
            return *found;
        }
        match self.leaf_place(c) {
            Some(place) => self.rooms.fine_waters.put(c, Waters::of(place)),
            None => self.unfold(c),
        }
        *self.rooms.fine_waters.get(c).expect("just put there")
    }
    fn fine_solid(&mut self, c: Key) -> Grounds {
        if let Some(found) = self.rooms.fine_grounds.get(c) {
            return *found;
        }
        match self.leaf_place(c) {
            Some(place) => self.rooms.fine_grounds.put(c, Grounds::of(place)),
            None => self.unfold(c),
        }
        *self.rooms.fine_grounds.get(c).expect("just put there")
    }
    /// Whether such a print lies in one of the cells that touch a place.
    fn print_around(&mut self, p: Location) -> bool {
        let from = |v: f64| if v == 0. { -1 } else { 0 };
        !self.look.map.imprints.is_empty()
            && (from(p.local[2])..=0)
                .any(|z| (from(p.local[0])..=0).any(|x| self.is_shaped(add(p.cell, x, z))))
    }
    /// The four cells around a place. None in the middle of a cell without a finer
    /// one near it.
    fn around(&mut self, p: Location) -> Option<Around> {
        let (map, split) = (self.look.map, self.look.map.split);
        // The first of the four. The others follow along X and Z.
        let square = |k: Key| [k, add(k, 1, 0), add(k, 0, 1), add(k, 1, 1)];
        if self.finer {
            let pitch = split.pitch();
            let near = square(split.at(p.translated([-0.5 * pitch, 0., -0.5 * pitch])));
            let leaves = near.map(tile);
            let mut finer = [false; 4];
            finer[0] = !matches!(self.shape(leaves[0]), Shape::Coarse);
            for k in 1..4 {
                finer[k] = if leaves[k] == leaves[0] {
                    finer[0]
                } else {
                    !matches!(self.shape(leaves[k]), Shape::Coarse)
                };
            }
            if finer.contains(&true) && !self.print_around(p) {
                let above = near.map(|k| split.cell(k));
                // Just beside a leaf the coarse surface goes on where it is.
                let mut rise = [0.; 4];
                for k in (0..4).filter(|&k| !finer[k]) {
                    rise[k] = map.bilinear_in(self.look.weather, split.centre(near[k]), |c| {
                        c.env.water.bed
                    }) - self.solid(above[k]).top;
                }
                let [x, _, z] = p.relative_to(split.centre(near[0]));
                return Some(Around {
                    near,
                    above,
                    finer,
                    rise,
                    along: [x / pitch, z / pitch],
                    pitch,
                });
            }
        }
        if p.local[0] == 0.5 * CELL && p.local[2] == 0.5 * CELL {
            return None;
        }
        let near = square(p.translated([-0.5 * CELL, 0., -0.5 * CELL]).cell);
        let [x, _, z] = p.relative_to(Location {
            chart: 0,
            cell: near[0],
            local: [0.5 * CELL, 0., 0.5 * CELL],
        });
        Some(Around {
            near,
            above: near,
            finer: [false; 4],
            rise: [0.; 4],
            along: [x / CELL, z / CELL],
            pitch: CELL,
        })
    }
    fn wet_around(&mut self, a: &Around) -> Wet {
        let cells = std::array::from_fn(|k| {
            if a.finer[k] {
                self.fine_water(a.near[k])
            } else {
                self.water(a.above[k])
            }
        });
        a.wet(cells)
    }
    fn ground_around(&mut self, a: &Around, p: Location) -> TerrainSample {
        let mut cells: [Grounds; 4] = std::array::from_fn(|k| {
            if a.finer[k] {
                self.fine_solid(a.near[k])
            } else {
                self.solid(a.above[k])
            }
        });
        let mut behind = a
            .behind()
            .map(|two| two.map(|two| two.map(|c| (c, self.solid(c)))));
        let mut weather = 0.;
        if self.look.weather.is_some() {
            let tiles = a.above.map(tile);
            let first = self.tile(tiles[0]).1;
            if let Some(first) = &first {
                for k in (1..4).filter(|&k| tiles[k] != tiles[0]) {
                    self.tile(tiles[k])
                        .1
                        .inspect(|own| cells[k].meets(own, first));
                }
                for (c, ground) in behind.iter_mut().flatten().flatten() {
                    if tile(*c) != tiles[0] {
                        self.tile(tile(*c))
                            .1
                            .inspect(|own| ground.meets(own, first));
                    }
                }
            }
            weather = first.map_or(0., |k| k.at(local(a.above[0])));
        }
        let behind = behind.map(|two| two.map(|two| two.map(|(_, ground)| ground)));
        a.ground(cells, behind, p.phase(), weather)
    }

    /// How a square around a place looks, see [`Look::project_by`].
    pub fn project(&mut self, p: Location, level: usize, own: [f64; 2], centre: Optics) -> Optics {
        self.look.project_by(p, level, own, centre, |c| {
            // Squares that read all of their cells share them with those beside them.
            let near = level <= 2;
            if let Some(found) = self.rooms.covers.get(c).filter(|_| near) {
                return *found;
            }
            let found = match self.tile(tile(c)).0 {
                Some(t) => t.cover(local(c)),
                None => self.look.cover(c),
            };
            if near {
                self.rooms.covers.put(c, found);
            }
            found
        })
    }

    /// The free water that shows in a place. In the middle of a cell that is the water
    /// of this cell, because water runs in the cells of 0.14 m.
    pub fn wet(&mut self, p: Location) -> Wet {
        if p.local[0] == 0.5 * CELL && p.local[2] == 0.5 * CELL {
            return self.wet_at(p.cell);
        }
        let around = self.around(p).expect("a place between all cells");
        self.wet_around(&around)
    }
    /// Everything else that shows there.
    pub fn ground(&mut self, p: Location) -> TerrainSample {
        match self.around(p) {
            Some(around) => self.ground_around(&around, p),
            None => self.ground_at(p),
        }
    }
    /// Both of them.
    pub fn sample(&mut self, p: Location) -> TerrainSample {
        let around = self.around(p);
        let mut s = match &around {
            Some(around) => self.ground_around(around, p),
            None => self.ground_at(p),
        };
        let wet = match &around {
            Some(around) if p.local[0] != 0.5 * CELL || p.local[2] != 0.5 * CELL => {
                self.wet_around(around)
            }
            _ => self.wet_at(p.cell),
        };
        wet.show(&mut s);
        s
    }

    /// The free water at the centre of a cell.
    fn wet_at(&mut self, c: Key) -> Wet {
        let Waters {
            level: here,
            now: Current { flow, load },
        } = self.water(c);
        if here.water() <= 0. {
            return Wet {
                normal: [0., 1., 0.],
                ..Wet::default()
            };
        }
        // Fall of the surface between the middle of this cell and of those beside it.
        let mut fall = |x: i128, z: i128| {
            let side = here.side as i128;
            let beside = |c: i128, d: i128| match d {
                -1 => (c & -side) - 1,
                1 => (c & -side) + side,
                _ => c,
            };
            let far = |other: &Level| 0.5 * (here.side + other.side) as f64;
            let low = self.water([beside(c[0], -x), beside(c[1], -z)]).level;
            let high = self.water([beside(c[0], x), beside(c[1], z)]).level;
            let side = |of: &Level| (of.corner(), CELL * far(of));
            falls(&here.corner(), [side(&low), side(&high)])
        };
        let normal = unit_or([fall(1, 0), 1., fall(0, 1)], [0., 1., 0.]);
        Wet {
            water: here.water(),
            liquid: here.depth,
            normal,
            flow,
            sediment: load,
        }
    }
    /// The solid ground at the centre of a cell.
    fn ground_at(&mut self, p: Location) -> TerrainSample {
        debug_assert_eq!((p.local[0], p.local[2]), (0.5 * CELL, 0.5 * CELL));
        let c = p.cell;
        let cells = [c, add(c, -1, 0), add(c, 1, 0), add(c, 0, -1), add(c, 0, 1)];
        let mut near = cells.map(|c| self.solid(c));
        let middle = self.tile(tile(c)).1;
        if let Some(middle) = &middle {
            for k in (1..5).filter(|&k| tile(cells[k]) != tile(c)) {
                self.tile(tile(cells[k]))
                    .1
                    .inspect(|own| near[k].meets(own, middle));
            }
        }
        let bed = near.map(|s| s.top);
        let [_, w, e, n, s] = near.map(|s| s.label());
        // There are two one-sided slopes at the centre of a cell. This is
        // their mean.
        let normal = unit_or([bed[1] - bed[2], 2. * CELL, bed[3] - bed[4]], [0., 1., 0.]);
        let dx = [2. * CELL + e[0] - w[0], e[1] - w[1], e[2] - w[2]];
        let dz = [s[0] - n[0], s[1] - n[1], 2. * CELL + s[2] - n[2]];
        let own = shown(&near[0].lanes);
        TerrainSample {
            height: bed[0],
            normal,
            material: crate::projection::mineral(own.soil),
            snow_density: if own.snow > 0. {
                1000. * own.snow_swe / own.snow
            } else {
                150.
            },
            phase: p.phase(),
            weather: middle.map_or(0., |k| k.at(local(c))),
            label_normal: unit_or(cross(dz, dx), normal),
            ..own
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::divide::Scenario;
    use crate::{Brush, Controls, Tool};

    #[test]
    fn a_moving_bed_keeps_its_label_when_soil_is_deposited() {
        let site = crate::site::Site::new(std::sync::Arc::new(crate::TestBed::default()));
        let mut t = Patch::new([0, 0], &site, 0);
        t.data[0].layer.soil[1] = 0.25;
        t.data[0].sync();
        t.adapt(1);
        t.altered = true;
        // The incoming grains move the centre of mass towards the middle.
        // The bed itself has also moved, vertically.
        t.data[0].layer.soil[1] += 0.0625;
        t.data[0].layer.travel[1] += 0.01;
        t.data[0].sync();
        let total: f64 = [0, 1, SIDE, SIDE + 1]
            .map(|i| t.fine(i).layer.soil[1])
            .iter()
            .sum();
        assert_eq!(total, 4. * t.data[0].layer.soil[1]);
        for i in [0, 1, SIDE, SIDE + 1] {
            let solver = t.fine(i).layer.travel;
            let picture = Place::Tile(&t, i).solid().layer.travel;
            assert_eq!(picture, solver);
        }
    }

    /// A picture shows the solid ground that a solver finds when it refines the
    /// tile. Its water stands as the solver has it: one level in each large cell
    /// with the water of that cell under it.
    #[test]
    fn a_picture_shows_what_a_solver_has() {
        for (scenario, at) in [
            (Scenario::SandcastleCoast, [72., 63.]),
            (Scenario::MudBog, [0., 30.]),
            (Scenario::ProvingGround, [0., 16.]),
        ] {
            let mut w = crate::divide::open(scenario, 42);
            let at = Location::new(at[0], 0., at[1]);
            w.relocate(at, 0.);
            let bucket = Brush {
                tool: Tool::PourWater,
                radius: 1.5,
                strength: 4.,
                ..Brush::default()
            };
            let (mut seen, mut wet) = ([0; 4], 0);
            for tick in 0..420 {
                if tick % 60 < 10 {
                    w.brush(at.translated([6., 0., 9.]), bucket, 1. / 60.);
                }
                w.step(
                    1. / 60.,
                    Controls {
                        throttle: 0.4,
                        steer: 0.5,
                        ..Controls::default()
                    },
                );
                if tick % 60 != 59 {
                    continue;
                }
                let map = &w.bed.map;
                // It looks at the cells of the tiles alone.
                let mut reader = Reader::new(Look {
                    map,
                    weather: None,
                    originals: None,
                });
                reader.finer = false;
                for t in map.patches.iter().filter(|t| t.altered && t.active) {
                    seen[t.level] += 1;
                    for i in (0..SIDE * SIDE).step_by(3) {
                        let p = Location::at_cell(
                            t.key[0] * 16 + (i % 16) as i128,
                            t.key[1] * 16 + (i / 16) as i128,
                        );
                        let p = p.translated([0.5 * CELL, 0., 0.5 * CELL]);
                        let (a, b) = (reader.sample(p), map.sample(p));
                        // One field at a time, so that whoever reads it red knows which.
                        let near = |what: &str, a: &[f64], b: &[f64]| {
                            const OFF: f64 = 1e-8;
                            let same = a.iter().zip(b).all(|(a, b)| (a - b).abs() < OFF);
                            assert!(
                                same,
                                "{what} at {p:?}, level {}: the picture has {a:?} and the solver {b:?}, at most {OFF} apart",
                                t.level
                            );
                        };
                        near("height", &[a.height], &[b.height]);
                        near("snow", &[a.snow], &[b.snow]);
                        near("moisture", &[a.moisture], &[b.moisture]);
                        near("compaction", &[a.compaction], &[b.compaction]);
                        near("rut", &[a.rut], &[b.rut]);
                        near("soil", &a.soil, &b.soil);
                        near("transport", &a.transport, &b.transport);
                        near("normal", &a.normal, &b.normal);
                        near("label_normal", &a.label_normal, &b.label_normal);
                        if t.level == 0 {
                            assert_eq!(
                                (a.water, a.liquid, a.flow, a.sediment),
                                (b.water, b.liquid, b.flow, b.sediment)
                            );
                        }
                    }
                    let side = 1 << t.level;
                    for (k, large) in t.data.iter().enumerate() {
                        assert!(large.is_sound(), "invalid stocks in {:?} cell {k}", t.key);
                        let n = SIDE / side;
                        let under = (0..side * side)
                            .map(|j| (k / n * side + j / side) * SIDE + k % n * side + j % side);
                        let depths: Vec<_> = under.map(|i| t.level(i).depth).collect();
                        let (has, shows) = (
                            large.env.water.depth,
                            depths.iter().sum::<f64>() / depths.len() as f64,
                        );
                        assert!(
                            (has - shows).abs() <= 1e-12 + 1e-9 * has,
                            "level {}: {has} m of water show as {shows} m",
                            t.level
                        );
                        wet += usize::from(t.level > 0 && has > 1e-3);
                    }
                }
            }
            println!("{scenario:?}: {seen:?} tiles, {wet} large cells with water");
            assert!(seen[1] > 0 && wet > 0);
        }
    }

    /// Whoever asks the world on a line through the middles of cells gets the slope to one
    /// side. A picture shows the mean of both.
    fn lean_both_ways(map: &Atlas, around: &Around, p: Location, s: &mut TerrainSample) {
        let lines = around.behind().map(|two| two.is_some());
        if lines == [false; 2] {
            return;
        }
        // A cell to each side on such a line, and half of one across, where it is linear.
        let across = |axis: usize| {
            let off = if lines[axis] { CELL } else { 0.5 * CELL };
            let at = |side: f64| {
                let mut way = [0.; 3];
                way[2 * axis] = side * off;
                map.sample(p.translated(way))
            };
            (at(1.), at(-1.), 2. * off)
        };
        let [x, z] = [across(0), across(1)];
        let fall =
            |(a, b, wide): &(TerrainSample, TerrainSample, f64)| (b.height - a.height) / wide;
        s.normal = unit_or([fall(&x), 1., fall(&z)], [0., 1., 0.]);
        let label = |s: &TerrainSample| {
            let [x, y, z] = s.transport;
            [-x, s.height - s.snow - y, -z]
        };
        let [mut dx, mut dz] = [&x, &z].map(|(a, b, wide)| {
            let (a, b) = (label(a), label(b));
            std::array::from_fn::<_, 3, _>(|k| (a[k] - b[k]) / wide)
        });
        dx[0] += 1.;
        dz[2] += 1.;
        s.label_normal = unit_or(cross(dz, dx), s.normal);
    }

    /// Vertices stand 7 cm apart where some cell near by is finer, and so also between the
    /// cells of a wall. Those along its edge all lean the same way, whichever way it faces.
    #[test]
    fn a_straight_wall_leans_the_same_way_all_along() {
        const ROW: i128 = 40;
        for side in [[1., 0.], [-1., 0.], [0., 1.], [0., -1.]] {
            let wall = move |[x, z]: [f64; 2]| crate::Column {
                height: f64::from(u8::from(x * side[0] + z * side[1] > 0.)),
                asphalt: 1.,
                ..Default::default()
            };
            let w = crate::Domain::new_empty(wall);
            let map = &w.bed.map;
            let mut look = Reader::new(Look {
                map,
                weather: None,
                originals: None,
            });
            let along = usize::from(side[0] != 0.);
            // Half cells along the wall, in one of the rows on both sides of it.
            let place = |row: i128, half: i128| {
                let mut at = [row; 2];
                at[along] = ROW + (half >> 1);
                let mut way = [0.5 * CELL, 0., 0.5 * CELL];
                way[2 * along] += 0.5 * CELL * (half & 1) as f64;
                Location::at_cell(at[0], at[1]).translated(way)
            };
            let uneven = |lean: &mut dyn FnMut(Location) -> [[f64; 3]; 2]| {
                let mut most = 0_f64;
                for row in -3..3 {
                    let first = lean(place(row, 0));
                    for next in (1..8).map(|half| lean(place(row, half))) {
                        let pairs = first.as_flattened().iter().zip(next.as_flattened());
                        most = pairs.map(|(a, b)| (a - b).abs()).fold(most, f64::max);
                    }
                }
                most
            };
            let leans = |s: TerrainSample| [s.normal, s.label_normal];
            let shown = uneven(&mut |p| leans(look.ground(p)));
            let one_sided = uneven(&mut |p| leans(map.look(p)));
            println!("towards {side:?}: {shown} apart, and {one_sided} with the slope to one side");
            assert!(one_sided > 0.3, "the wall is too low to tell: {one_sided}");
            assert!(shown < 1e-9, "a wall towards {side:?}: {shown} apart");
        }
    }

    /// Between the middles of cells a picture shows what somebody finds there who
    /// asks the world: among finer cells, beside them, where they were put away
    /// and where there are none.
    #[test]
    fn a_picture_shows_what_lies_between_the_cells() {
        let mut kinds = [0; 3];
        // At the edge of a film of water, and where soil has folded over, the last digit
        // says whether something is there and which way it once faced.
        let mut odd = 0;
        // One pours water over its tracks. The other leaves them dry, so that their
        // finer cells are put away.
        for (scenario, start, wet) in [
            (Scenario::MudBog, [0., 30.], true),
            (Scenario::ProvingGround, [0., 0.], false),
        ] {
            let mut w = crate::divide::open(scenario, 42);
            let start = Location::new(start[0], 0., start[1]);
            w.relocate(start, 0.);
            let bucket = Brush {
                tool: Tool::PourWater,
                radius: 1.5,
                strength: 4.,
                ..Brush::default()
            };
            let mut round = vec![start];
            for tick in 0..480 {
                let near = tick < 240;
                if near && wet && tick % 60 < 10 {
                    w.brush(w.pose().position, bucket, 1. / 60.);
                }
                if tick == 240 {
                    w.relocate(start.translated([200., 0., 0.]), 0.);
                }
                w.step(
                    1. / 60.,
                    Controls {
                        throttle: if near { 0.6 } else { 0. },
                        steer: 0.2,
                        brake: !near,
                        ..Controls::default()
                    },
                );
                if tick % 120 != 119 {
                    continue;
                }
                round.push(w.pose().position);
                let map = &w.bed.map;
                let mut look = Reader::new(Look {
                    map,
                    weather: None,
                    originals: None,
                });
                let halves = |c: Location| {
                    (-50..50).flat_map(move |x| (-50..50).map(move |z| (c.cell, [x, z])))
                };
                for (cell, [x, z]) in round.iter().flat_map(|&c| halves(c)) {
                    let half = |v: i128| 0.5 * CELL * (v & 1) as f64;
                    let p = Location {
                        chart: 0,
                        cell: add(cell, x >> 1, z >> 1),
                        local: [half(x), 0., half(z)],
                    };
                    let Some(around) = look.around(p) else {
                        continue;
                    };
                    let mut a = look.ground_around(&around, p);
                    look.wet_around(&around).show(&mut a);
                    let mut b = map.look(p);
                    lean_both_ways(map, &around, p, &mut b);
                    let leaf = map.split.leaf(p.cell);
                    kinds[if map.leaf_ids.contains_key(&leaf) {
                        0
                    } else if map.reliefs.contains_key(&leaf) {
                        1
                    } else {
                        2
                    }] += 1;
                    // A solver that refines a tile stirs its old waves back in and weighs
                    // its soil anew. A picture does not.
                    let whole = |c: Key| {
                        map.ids
                            .get(&tile(c))
                            .is_some_and(|&t| map.patches[t].level == 0)
                    };
                    let fine = (0..4).all(|k| whole(add(p.cell, 2 * (k % 2) - 1, k / 2 * 2 - 1)));
                    // A leaf that has yet to take over the last tick of the cells above it
                    // misses a few nm, too little to show.
                    let late = (0..4).any(|k| {
                        let c = add(p.cell, k % 2 - 1, k / 2 - 1);
                        let leaf = map
                            .leaf_ids
                            .get(&map.split.leaf(c))
                            .map(|&i| &map.leaves[i]);
                        leaf.is_some_and(|l| l.heard != map.patches[map.ids[&tile(c)]].edits)
                    });
                    let most = if !fine {
                        1e-5
                    } else if late {
                        1e-7
                    } else {
                        3e-9
                    };
                    // The way that soil has gone only shifts its grain in the picture, and nobody sees half a mm of that.
                    let label = if fine && !late { most } else { 5e-4 };
                    // A slope is what two heights differ over the width of a cell, and each may miss.
                    let steep = if fine { 2. * most / CELL } else { most };
                    let within = |a: &[f64], b: &[f64], most: f64| {
                        a.iter().zip(b).all(|(a, b)| (a - b).abs() < most)
                    };
                    let near = |a: &[f64], b: &[f64]| within(a, b, most);
                    assert!(
                        near(
                            &[
                                a.height,
                                a.bedrock,
                                a.snow,
                                a.snow_swe,
                                a.moisture,
                                a.rut,
                                a.overburden,
                                a.asphalt
                            ],
                            &[
                                b.height,
                                b.bedrock,
                                b.snow,
                                b.snow_swe,
                                b.moisture,
                                b.rut,
                                b.overburden,
                                b.asphalt
                            ]
                        ) && near(&a.soil, &b.soil)
                            && near(&a.substrate, &b.substrate)
                            && near(&a.turf, &b.turf)
                            && near(&[a.crowns], &[b.crowns])
                            && within(&a.normal, &b.normal, steep),
                        "{p:?}: {a:?} and {b:?}"
                    );
                    let alike = within(&a.transport, &b.transport, label)
                        && within(&a.label_normal, &b.label_normal, 2. * label / CELL)
                        && (!fine || (a.water - b.water).abs() < 3e-4)
                        && (!fine
                            || late
                            || near(
                                &[a.compaction, a.water, a.liquid],
                                &[b.compaction, b.water, b.liquid],
                            ) && near(&a.flow, &b.flow)
                                && near(&a.sediment, &b.sediment)
                                && (b.water <= 0. || near(&a.water_normal, &b.water_normal)));
                    odd += usize::from(!alike);
                }
            }
        }
        println!(
            "{kinds:?} places in leaves, where one was put away, and elsewhere, {odd} at such an edge"
        );
        assert!(kinds.iter().all(|&n| n > 200) && 4_000 * odd <= kinds.iter().sum());
    }
}
