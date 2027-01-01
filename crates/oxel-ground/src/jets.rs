//! What jets of gas do to the ground of a [`Domain`]: engines, blowers, a pipe
//! that bursts. They press and drag, warm the snow, and carry away what the gas
//! can lift. That flies on as dust, sand, stones, snow and spray, in the wind of
//! the jet itself.
//!
//! A jet that carries much throws more in each cloud, not more clouds, so the
//! work of a second has a bound. Each stretch of ground gets its turn when enough
//! has come together, at the latest after half a second, whatever the step of the
//! world is.
use crate::{
    CELL, Domain, Location,
    atlas::{Atlas, Patch, SIDE},
    debris::{Debris, LOOSE, Launch, fines},
    ground::GroundCell,
    workers,
};
use oxel_vehicle::burn::{
    blast::{Blast, Load, Reach},
    plume::{drop_size, spray_onset, torn},
    scour::{Soil, TAKES, damp, dirt_onset, escapes, follows},
};
use oxel_hydro::Spray;
use oxel_soil::{grading, snow::Press};
use oxel_systems::math::{Vec3, add, norm, scale};
use oxel_systems::{Air, GRAVITY, Io, Linear, Look, Next, Port, Slot, Span, Step, amounts};
use oxel_vehicle::Cargo;
use std::{
    collections::{BTreeMap, btree_map::Entry},
    f64::consts::PI,
};

amounts!(
    /// All that the jets of one source ever did to the ground.
    pub struct Blown {
        /// N s into the ground, and along it whichever way.
        pressed,
        dragged,
        /// kg of soil and of the dust in it, and of snow, that left their cells.
        soil,
        dust,
        snow,
        /// m³ of water torn off, and of snow that melted.
        spray,
        melt,
        /// J that snow took up, and J that came to everything else. Ground and
        /// water have no temperature here, so those are gone.
        heat,
        lost,
    }
);

/// s that it takes in one go. It splits what is longer.
const LONGEST: f64 = 1. / 30.;
/// Clouds of soil, snow or drops that leave in a second, about.
const CLOUDS: f64 = 2000.;
/// The same where only dust leaves. Each stays in the air for a minute or two.
const PUFFS: f64 = 400.;
/// m between the places where the clouds of dust of one moment are put together,
/// once there are more than that. The gas gives them their speed only
/// after they left, so little is lost.
const JOINS: [f64; 4] = [0.5, 1., 2., 4.];
/// A cloud waits until it has this much, kg.
const HANDFUL: f64 = 0.002;
/// s that a stretch of ground waits at most, a power of two as all its waits.
const WAITS: f64 = 0.5;
/// kg/m² that a stretch loses at most before it gets another turn, 6 mm of sand.
const BITE: f64 = 10.;
/// m from a jet within which each half metre of ground has turns of its own.
const NEAR: f64 = 3.;
/// Pa along the ground below which nothing here moves.
const LEAST: f64 = 0.08;
/// The same for strong engines that only raise dust. From high up they blow
/// weakly over square kilometres.
const LEAST_DUST: f64 = 1.;
/// Pa into the water below which its surface stays as good as flat, 0.5 mm.
const FLAT: f64 = 5.;
/// s between two looks at ground further away than that. It has longer waits.
const LOOKS: f64 = 0.125;
/// m of water over the ground that keeps the gas off it.
const FILM: f64 = 5e-4;
/// m of snow that do the same.
const COVER: f64 = 0.004;
/// Neighbours this close together, as a share of their way to the ground, are
/// one jet there.
const APART: f64 = 0.25;
/// How rough ground is for the gas, m.
const ROUGH: f64 = 5e-4;
/// kg/m³ of the air for which `Snow::drifts_at` gives a friction speed.
const DRIFTS_IN: f64 = 1.3;
/// Share of clay by mass in each of the four soils, as in `debris/roost.rs` for
/// dirt. The others are by assumption.
const CLAY: [f64; 4] = [0., 0.01, 0.1, 0.3];

impl Domain {
    /// Lets jets blow on the ground, the snow and the water of this world. Hand
    /// over the port in which their owner shows them, such as
    /// [`oxel_vehicle::burn::system::Rocket::blasts`]. What they did is in the port
    /// that you get. Jets that are off cost nothing.
    ///
    /// They work within 20 m of where the first of them meets the ground.
    ///
    /// ```
    /// use oxel_ground::{burn::{blast::Blast, plume::Plume}, systems::{Air, Look}, Column, Domain, Location};
    ///
    /// let sand = |_: [f64; 2]| Column { soil: [0., 0.5, 0., 0.], ..Column::default() };
    /// let mut world = Domain::new_box(sand, [[-5., -5.], [5., 5.]]);
    /// let top = world.sample(Location::ZERO).height;
    /// let jet = Blast {
    ///     from: Location::new(0.07, top + 1., 0.07),
    ///     way: [0., -1., 0.],
    ///     plume: Plume::pipe(0.05, 200., 1.4, &Air::default()),
    /// };
    /// let mut jets = Look::default();
    /// let slot = jets.enter(vec![jet]);
    /// let jets = world.graph_mut().port("blower", "N", jets);
    /// let blown = world.blow("blower", &jets, slot);
    /// for _ in 0..60 {
    ///     world.step_empty(1. / 60., Location::ZERO);
    /// }
    /// assert!(world.graph().look(&blown).soil > 1.);
    ///
    /// // The gas stands still under the middle of the jet, so the crater is deepest
    /// // in a ring around it.
    /// let deep = |cells| top - world.sample(Location::new(0.07 * f64::from(cells), 0., 0.07)).height;
    /// assert!((1..10).map(deep).fold(0., f64::max) > 0.02);
    /// ```
    pub fn blow(&mut self, name: &str, jets: &Port<Look<Blast>>, slot: Slot) -> Port<Blown> {
        self.blow_away(name, jets, slot, false)
    }
    /// The same for engines of a hundred kN and more, whose craters and showers of
    /// sand no world carries in time: only the dust leaves dry ground, and nothing
    /// else moves. That is far too little, but what leaves is counted.
    pub fn raise_dust(&mut self, name: &str, jets: &Port<Look<Blast>>, slot: Slot) -> Port<Blown> {
        self.blow_away(name, jets, slot, true)
    }
    fn blow_away(
        &mut self,
        name: &str,
        jets: &Port<Look<Blast>>,
        slot: Slot,
        dust: bool,
    ) -> Port<Blown> {
        let (ports, ground) = (self.ports(), self.ground());
        let orders = self.tick.orders.clone();
        let blown =
            self.graph_mut()
                .port(format!("{name} blown"), "N s, kg, m³, J", Blown::default());
        let sum = blown.clone();
        self.graph_mut()
            .add(format!("{name} on the ground"), Step::new(0), |w| {
                w.rank(Self::MEET);
                let on = move |l: &Look<Blast>| {
                    l.last(slot)
                        .is_some_and(|jets| jets.iter().any(|j| j.plume.force > 0.))
                };
                let jets = w.senses(jets, on, |was, is| was != is);
                let air = w.senses(&ports.air, |_| 0u32, |_, _| false);
                let orders = w.senses(&orders, |_| 0u32, |_, _| false);
                let (ground, blown) = (w.writes(&ground), w.writes(&sum));
                move |io: &Io, over: Span| {
                    let jets = io.read(&jets);
                    if !on(&jets) {
                        return Next::Sleep;
                    }
                    let jets = jets.last(slot).unwrap_or_default();
                    let air = io.read(&air).at(jets[0].from, 0., over.from);
                    let dt = io.read(&orders).dt;
                    let bed = &mut io.write(&ground).0;
                    let parts = (dt / LONGEST - 1e-6).ceil().max(1.);
                    let mut work = Work {
                        dt: dt / parts,
                        begin: bed.trace.time,
                        gone: 0.,
                        dust,
                        wide: 0.,
                        soil: bed.soil,
                        jets: Vec::new(),
                        done: Blown::default(),
                    };
                    for _ in 0..parts as usize {
                        work.aim(jets, &air, &mut bed.map);
                        work.blow(&mut bed.map, &mut bed.debris);
                        work.gone += work.dt;
                    }
                    let gusts = work.jets.drain(..).map(|j| j.reach);
                    bed.debris.gusts.extend(gusts);
                    let mut sum = io.write(&blown);
                    *sum = sum.plus(work.done);
                    Next::Again
                }
            });
        blown
    }
}

/// One jet, or some that have become one, over the ground that it meets.
struct Jet {
    reach: Reach,
    /// Where it meets the ground. None if it only stirs the air.
    at: Option<Location>,
    /// kg/s of water that it tears off, over the square of its shear summed up
    /// over all that it reaches.
    tears: f64,
}
impl Jet {
    fn new(
        blast: &Blast,
        away: f64,
        at: Option<(Location, Vec3, f64)>,
        air: &Air,
        least: f64,
    ) -> Self {
        let reach = Reach::new(blast, away, air, ROUGH, least);
        // From high up it moves nothing there.
        let at = at.filter(|_| reach.touch(0.2 * away).shear > least);
        let reach = match at {
            Some((_, up, rises)) => reach.over(up, rises),
            None => reach,
        };
        let (top, step) = (reach.top(), reach.radius() / 64.);
        let mut tears = 0.;
        if at.is_some() && top > spray_onset(away.max(0.1)) {
            let ring = |i: i32| {
                let r = (f64::from(i) + 0.5) * step;
                2. * PI * r * step * reach.touch(r).shear.powi(2)
            };
            tears = torn(&blast.plume, top) / (0..64).map(ring).sum::<f64>().max(1e-9);
        }
        Self {
            reach,
            at: at.map(|a| a.0),
            tears,
        }
    }
}
/// How far along a jet the ground, snow or water begins, out to `range` m.
fn meets(map: &Atlas, blast: &Blast, range: f64) -> Option<f64> {
    let from = blast.from;
    let gap = |s: f64| {
        let p = from.translated(scale(blast.way, s));
        let ground = map.sample(p);
        p.local[1] - ground.height - ground.water
    };
    // Steps that no slope below a quarter can hide in.
    let (mut before, mut s) = (0., 0.);
    for _ in 0..200 {
        let g = gap(s);
        if g < 0.01 {
            for _ in 0..8 {
                let half = 0.5 * (before + s);
                if gap(half) > 0. {
                    before = half;
                } else {
                    s = half;
                }
            }
            return Some(s);
        }
        before = s;
        s += (g / (0.25 - blast.way[1]).max(0.05)).max(0.05);
        if s > range {
            return None;
        }
    }
    None
}

/// The way up from the ground as a whole within so many metres, and by how much
/// it lies higher than this place.
fn lies(map: &Atlas, at: Location, around: f64) -> (Vec3, f64) {
    let height = |x: f64, z: f64| {
        let ground = map.sample(at.translated([x * around, 0., z * around]));
        ground.height + ground.water
    };
    let [a, b] = [height(-1., 0.), height(1., 0.)];
    let [c, d] = [height(0., -1.), height(0., 1.)];
    let way = scale([a - b, 2. * around, c - d], 0.5 / around);
    let up = scale(way, 1. / norm(way));
    let rises = 0.25 * (a + b + c + d) - at.local[1];
    (up, rises.max(0.) * up[1])
}

/// Numbers that differ from one stretch of ground to the next.
fn spread([x, z]: [i128; 2], place: usize) -> i64 {
    let mix = (x as i64).wrapping_mul(0x9e37_79b9)
        ^ (z as i64).wrapping_mul(0x85eb_ca6b)
        ^ (place as i64).wrapping_mul(0xc2b2_ae35);
    mix ^ (mix >> 15)
}

/// All of one tick, or of one of the parts that it falls into.
struct Work {
    dt: f64,
    /// s from the start of the world to that of the tick, and from there to that
    /// of this part.
    begin: f64,
    gone: f64,
    /// Nothing but dust leaves.
    dust: bool,
    /// m across the widest jet where it meets the ground.
    wide: f64,
    soil: oxel_soil::SoilParams,
    jets: Vec<Jet>,
    done: Blown,
}
/// A square of cells of one tile that has its turn at once.
struct Stretch {
    tile: usize,
    corner: [usize; 2],
    side: usize,
    /// kg/(m² s) that it loses, about.
    rate: f64,
    /// s of wind that it takes now.
    waited: f64,
    /// One for each cell, once its turn has come.
    spots: Vec<Spot>,
}
impl Stretch {
    /// The place of its cell `k` in a tile of `n` by `n`.
    fn cell(&self, n: usize, k: usize) -> usize {
        (self.corner[1] + k / self.side) * n + self.corner[0] + k % self.side
    }
}
/// A cell and what blows over it.
struct Spot {
    /// The mean over the cell.
    load: Load,
    /// Pa along the ground, whichever way.
    shear: f64,
    /// kg/(m² s) of gravel, sand, dirt, mud and snow, or of water, that leave.
    gone: [f64; 5],
    tears: f64,
    place: Location,
    up: Vec3,
}
impl Work {
    /// Finds where the jets meet the ground.
    fn aim(&mut self, jets: &[Blast], air: &Air, map: &mut Atlas) {
        let lit = jets.iter().filter(|j| j.plume.force > 0.);
        // As far as the least shear that moves anything reaches.
        let range = |b: &Blast| 2. * b.plume.force.sqrt();
        let first = lit
            .clone()
            .filter_map(|b| meets(map, b, range(b)))
            .fold(f64::INFINITY, f64::min);
        let apart = if first.is_finite() { APART * first } else { 0. };
        self.jets = Blast::join(jets, apart)
            .iter()
            .map(|b| {
                let away = meets(map, b, range(b));
                let at = away.map(|s| {
                    let p = b.from.translated(scale(b.way, s));
                    let (up, rises) = lies(map, p, (0.5 * s).clamp(0.5, 5.));
                    (p, up, rises)
                });
                let least = if self.dust { LEAST_DUST } else { LEAST };
                Jet::new(b, away.unwrap_or(range(b)), at, air, least)
            })
            .collect();
        let met = self.jets.iter().filter(|j| j.at.is_some());
        self.wide = met.map(|j| j.reach.width()).fold(0., f64::max);
        // Wake the ground only where something can move.
        for jet in &self.jets {
            let Some(at) = jet.at else { continue };
            if map.site.walls().is_some() {
                continue;
            }
            let found = map.index(at.cell).map(|(t, _)| t);
            let runs = |t: usize| {
                let t = &map.patches[t];
                t.active && t.level == 0 && t.forcing_site
            };
            if let Some(t) = found.filter(|&t| runs(t)) {
                // It keeps the ground around it in detail for as long.
                if map.patches[t].awake > 0. {
                    map.patches[t].awake = map.patches[t].awake.max(1.);
                }
                continue;
            }
            let peak = 0.2 * at.relative_to(jet.reach.blast().from).map(f64::abs)[1];
            let moves = (0..9).any(|k| {
                let turn = 0.25 * PI * f64::from(k);
                let r = if k == 8 { 0. } else { peak.max(CELL) };
                let p = at.translated([r * turn.cos(), 0., r * turn.sin()]);
                let load = jet.reach.at(p, [0., 1., 0.]);
                let cell = map.full(p.cell);
                let gone = Bears::of(&cell, map.now, &self.soil).lets(load.drags());
                gone.iter().sum::<f64>() > 0.
                    || cell.env.snow_swe > 0. && load.heat(273.15) > 100.
                    || cell.env.water.depth > FILM
            });
            if moves {
                map.edit(at, CELL);
            }
        }
    }

    /// The load on a cell of a tile, from up to `most` places along each side.
    fn spot(&self, map: &Atlas, t: usize, i: usize, most: f64) -> Spot {
        let tile = &map.patches[t];
        let cell = &tile.data[i];
        let (n, spacing) = (tile.n(), tile.spacing());
        let level = |x: usize, z: usize| tile.data[z * n + x].env.head();
        let (x, z) = (i % n, i / n);
        let slope = |low: f64, high: f64, cells: usize| (high - low) / (cells as f64 * spacing);
        let [x0, x1, z0, z1] = [
            x.saturating_sub(1),
            (x + 1).min(n - 1),
            z.saturating_sub(1),
            (z + 1).min(n - 1),
        ];
        let way = [
            -slope(level(x0, z), level(x1, z), x1 - x0),
            1.,
            -slope(level(x, z0), level(x, z1), z1 - z0),
        ];
        let up = scale(way, 1. / norm(way));
        let place = tile.point(i).translated([0., tile.data[i].env.head(), 0.]);
        // Under a jet that is not much wider than the cell one point says little.
        let near = |jet: &Jet| {
            let Some(at) = jet.at else { return 1 };
            let [x, _, z] = place.relative_to(at);
            let r = x.hypot(z) + 0.5 * jet.reach.width();
            (2. * spacing / r).ceil().clamp(1., most) as usize
        };
        let parts = self.jets.iter().map(near).max().unwrap_or(1);
        let share = 1. / (parts * parts) as f64;
        let mut spot = Spot {
            load: Load::default(),
            shear: 0.,
            gone: [0.; 5],
            tears: 0.,
            place,
            up,
        };
        // What rises out of a hollow blows over the ground behind its rim.
        let middle = self
            .jets
            .iter()
            .fold(Load::default(), |sum, jet| sum.plus(jet.reach.on(place)));
        let drag = middle.drags();
        let solid = drag > 0. && cell.env.water.depth <= FILM;
        let [turn, rise] = if solid {
            Self::hollows(map, place, up, scale(middle.shear, 1. / drag))
        } else {
            [0.; 2]
        };
        let stays = follows(turn);
        let bears = Bears::of(cell, map.now + self.gone, &self.soil);
        let off = |k: usize| ((k as f64 + 0.5) / parts as f64 - 0.5) * spacing;
        for k in 0..parts * parts {
            let [x, z] = [off(k % parts), off(k / parts)];
            let at = place.translated([x, -(up[0] * x + up[2] * z) / up[1], z]);
            let mut load = Load::default();
            for jet in &self.jets {
                let one = jet.reach.on(at);
                spot.tears += share * jet.tears * one.drags().powi(2);
                load = load.plus(one);
            }
            load.shear = scale(load.shear, stays);
            let shear = load.drags();
            spot.shear += share * shear;
            let out = share * escapes(shear, load.dense, rise, GRAVITY);
            if out > 0. {
                for (sum, v) in spot.gone.iter_mut().zip(bears.lets(shear)) {
                    *sum += out * v;
                }
            }
            spot.load = spot.load.plus(load);
        }
        let load = &mut spot.load;
        load.p *= share;
        load.carries *= share;
        load.shear = scale(load.shear, share);
        spot
    }
    /// Radians by which the ground at a spot turns away from under the gas that
    /// comes from a hollow behind it, and how much higher the ground before it is,
    /// in m.
    fn hollows(map: &Atlas, place: Location, up: Vec3, along: Vec3) -> [f64; 2] {
        let way = scale([along[0], 0., along[2]], CELL);
        let height = |cells: f64| {
            let cell = place.translated(scale(way, cells)).cell;
            let (t, i) = map.index(cell).filter(|&(t, _)| map.patches[t].active)?;
            Some(map.patches[t].data[i].env.head() - place.local[1])
        };
        let behind = [-1., -2., -4., -8.]
            .into_iter()
            .filter_map(|s| Some(-height(s)? / (-s * CELL)))
            .fold(f64::NEG_INFINITY, f64::max);
        let here = -(up[0] * along[0] + up[2] * along[2]) / up[1];
        let before = [2., 4., 8.].into_iter().filter_map(height);
        [behind.atan() - here.atan(), before.fold(0., f64::max)]
    }

    /// m along the ground from a tile to the nearest jet.
    fn gap(&self, tile: &Patch) -> f64 {
        let half = 0.5 * SIDE as f64 * CELL;
        let middle = tile.point(0).translated([half, 0., half]);
        let gap = |jet: &Jet| {
            let [x, _, z] = middle
                .relative_to(jet.at?)
                .map(|v| (v.abs() - half).max(0.));
            Some(x.hypot(z))
        };
        let gaps = self.jets.iter().filter_map(gap);
        gaps.fold(f64::INFINITY, f64::min)
    }

    fn blow(&mut self, map: &mut Atlas, debris: &mut Debris) {
        // Order of the list depends on who came first, that of the keys does not.
        let across = SIDE as f64 * CELL;
        let near = |t: &Patch| {
            let middle = t.point(0).translated([0.5 * across, 0., 0.5 * across]);
            self.jets.iter().any(|jet| {
                jet.at.is_some_and(|at| {
                    let [x, _, z] = middle.relative_to(at);
                    x.hypot(z) < jet.reach.radius() + across
                })
            })
        };
        let mut tiles: Vec<usize> = (0..map.patches.len())
            .filter(|&t| map.patches[t].active && near(&map.patches[t]))
            .collect();
        tiles.sort_unstable_by_key(|&t| map.patches[t].key);

        if !self.dust {
            for &t in &tiles {
                self.hollow(map, t);
            }
        }
        // Ground further away is looked at in turns, for as long as it waited.
        let looks = |t: &usize| {
            let tile = &map.patches[*t];
            !self.dust || self.gap(tile) < NEAR || self.waited(LOOKS, spread(tile.key, 0)) > 0.
        };
        let mut found: Vec<_> = tiles
            .iter()
            .filter(|t| looks(t))
            .map(|&t| (t, Vec::new()))
            .collect();
        let seen: &Atlas = map;
        workers::each(&mut found, 4, |_, (t, out)| *out = self.stretches(seen, *t));
        let stretches = found.into_iter().flat_map(|f| f.1);
        let mut turns: Vec<_> = stretches.collect();
        let area = |s: &Stretch| map.patches[s.tile].area() * (s.side * s.side) as f64;
        let all: f64 = turns.iter().map(|s| s.rate * area(s)).sum();
        let cloud = (all / CLOUDS).max(HANDFUL);
        turns.retain_mut(|s| {
            let waits = cloud / (s.rate * area(s)).max(1e-12);
            let waits = waits.min(BITE / s.rate.max(1e-12)).min(WAITS);
            let every = waits.max(1e-6).log2().floor().exp2();
            let tile = &map.patches[s.tile];
            let far = self.dust && self.gap(tile) >= NEAR;
            let place = s.corner[1] * SIDE + s.corner[0];
            let mix = spread(tile.key, if far { 0 } else { place });
            let every = if far { every.max(LOOKS) } else { every };
            s.waited = self.waited(every, mix);
            s.waited > 0.
        });
        // All of them see the ground as it was before the first.
        workers::each(&mut turns, 1, |_, s| {
            let n = seen.patches[s.tile].n();
            let cell = |k: usize| self.spot(seen, s.tile, s.cell(n, k), 5.);
            s.spots = (0..s.side * s.side).map(cell).collect();
        });
        let mut torn = Vec::with_capacity(turns.len());
        for turn in turns {
            torn.push(self.visit(map, turn));
        }
        debris.emission_offset = self.gone + 0.5 * self.dt;
        let most = if self.dust {
            PUFFS * self.dt
        } else {
            f64::INFINITY
        };
        for cloud in together(torn, most) {
            cloud.leave(debris);
        }
        debris.emission_offset = 0.;
    }
    /// The parts of a tile that have turns of their own: four by four cells where
    /// the wind can change much from one to the next, else up to all of it.
    fn stretches(&self, map: &Atlas, t: usize) -> Vec<Stretch> {
        let tile = &map.patches[t];
        let (n, across) = (tile.n(), SIDE as f64 * CELL);
        // kg/(m² s) that a cell loses, good enough to say when its turn comes.
        let rate = |[x, z]: [usize; 2]| {
            let i = z * n + x;
            let spot = self.spot(map, t, i, 2.);
            let cell = &tile.data[i];
            if self.dust {
                let fine = fines(water_of(cell));
                return spot.gone.iter().zip(fine).map(|(v, f)| v * f).sum();
            }
            if cell.env.water.depth > FILM {
                spot.tears
            } else {
                spot.gone.iter().sum()
            }
        };
        let stretch = |corner, side, rate| Stretch {
            tile: t,
            corner,
            side,
            rate,
            waited: 0.,
            spots: Vec::new(),
        };
        if n == SIDE && self.gap(tile) < NEAR {
            let part = |k: usize| {
                let corner = [k % 4 * 4, k / 4 * 4];
                stretch(corner, 4, rate(corner.map(|c| c + 2)))
            };
            return (0..16).map(part).collect();
        }
        let (low, high) = (n / 4, n - 1 - n / 4);
        let at = [[n / 2; 2], [low; 2], [high; 2], [low, high], [high, low]];
        let rate = at.map(rate).iter().sum::<f64>() / 5.;
        let parts = match n {
            SIDE if rate * 0.25 * across * across * WAITS > HANDFUL => 2,
            _ => 1,
        };
        let side = n / parts;
        (0..parts * parts)
            .map(|k| stretch([k % parts * side, k / parts * side], side, rate))
            .collect()
    }
    /// Seconds for which a stretch takes its turn now, 0 if it has none. Its turns
    /// come at the same times in every step that the world may take, and those of
    /// a long wait are also turns of the shorter ones.
    fn waited(&self, every: f64, mix: i64) -> f64 {
        if every <= self.dt {
            return self.dt;
        }
        let now = self.begin + self.gone + (mix & 63) as f64 / 64. * WAITS;
        let turns = |t: f64| (t / every + 1e-9).floor();
        (turns(now + self.dt) - turns(now)) * every
    }

    /// The pressure drives water out from under the jet. Its hollow follows.
    fn hollow(&self, map: &mut Atlas, t: usize) {
        let tile = &map.patches[t];
        let (n, spacing) = (tile.n(), tile.spacing());
        if !tile.data.iter().any(|c| c.env.water.depth > FILM) {
            return;
        }
        let middle = tile
            .point(0)
            .translated(scale([(n / 2) as f64, 0., (n / 2) as f64], spacing));
        let felt = self.jets.iter().any(|jet| {
            jet.at.is_some_and(|at| {
                let [x, _, z] = middle.relative_to(at);
                let near = (x.hypot(z) - 0.75 * n as f64 * spacing).max(0.);
                jet.reach.touch(near).p > FLAT
            })
        });
        if !felt {
            return;
        }
        // At the corners of the cells.
        let across = n + 1;
        let p: Vec<f64> = (0..across * across)
            .map(|k| {
                let (x, z) = (k % across, k / across);
                let head = tile.data[z.min(n - 1) * n + x.min(n - 1)].env.head();
                let at = tile.point(0).translated([
                    (x as f64 - 0.5) * spacing,
                    head,
                    (z as f64 - 0.5) * spacing,
                ]);
                let push = |jet: &Jet| jet.reach.dents(at);
                self.jets.iter().map(push).sum()
            })
            .collect();
        let tile = &mut map.patches[t];
        let area = tile.area();
        for i in 0..n * n {
            let k = i / n * across + i % n;
            let depth = tile.data[i].env.water.depth;
            let [a, b, c, d] = [p[k], p[k + 1], p[k + across], p[k + across + 1]];
            if depth <= 0. || a + b + c + d < 4. * FLAT {
                continue;
            }
            let push = -depth * area * self.dt * 0.5 / spacing;
            let along = [(b + d - a - c) * push, (c + d - a - b) * push];
            tile.data[i].env.add_impulse(area, along);
        }
        tile.wet = true;
        tile.touch(map.serial);
        map.replan |= tile.wake_water();
    }

    /// Lets the gas work on a square of `side` cells of a tile for as long as it
    /// has waited.
    fn visit(&mut self, map: &mut Atlas, turn: Stretch) -> Torn {
        let serial = map.serial;
        let (t, dt) = (turn.tile, turn.waited);
        let tile = &map.patches[t];
        let (n, area) = (tile.n(), tile.area());
        let anchor = tile.point(turn.cell(n, 0));
        let sides = [turn.side as f64 * tile.spacing(); 2];
        let mut out = Torn {
            anchor,
            sides,
            ..Torn::default()
        };
        for (k, spot) in turn.spots.iter().enumerate() {
            let i = turn.cell(n, k);
            let gone = spot.gone.map(|v| v * dt);
            let (load, shear) = (&spot.load, spot.shear);
            let tile = &mut map.patches[t];
            let cell = &mut tile.data[i];
            self.done.pressed += load.p * area * dt;
            self.done.dragged += shear * area * dt;
            if shear <= 0. {
                continue;
            }
            if self.dust && (cell.env.water.depth > FILM || cell.env.snow_swe > 0.) {
                continue;
            }
            let at = add(spot.place.relative_to(anchor), [0., 0.01, 0.]);
            let along = scale(load.shear, 1. / shear);
            let climb = |up: f64| add(scale(along, TAKES), scale(spot.up, up));
            // Grains rise as fast as the gas shakes (Owen 1964).
            let shakes = (shear / load.dense.max(1e-6)).sqrt();
            let mut woken = false;
            if cell.env.water.depth > FILM {
                self.done.lost += load.heat(283.) * area * dt;
                let push = [load.shear[0], load.shear[2]].map(|s| s * area * dt);
                cell.env.add_impulse(area, push);
                let blows = 0.5 * load.dense * load.speed * load.speed;
                let fast = (2. * blows / 1000.).sqrt().max(0.5);
                // Drops cannot take more speed from the gas than it gives.
                let kg = spot.tears.min(shear / fast) * area * dt;
                let most = 0.5 * cell.env.water.depth * area;
                let drops = cell.env.lift(area, (kg / 1000.).min(most));
                if drops.volume > 0. {
                    self.done.spray += drops.volume;
                    let way = add(scale(along, fast), scale(spot.up, fast));
                    let way = add(way, drops.velocity);
                    out.water.add(1000. * drops.volume, at, way);
                    out.drops.volume += drops.volume;
                    for (sum, c) in out.drops.cargo.iter_mut().zip(drops.cargo) {
                        *sum += c;
                    }
                    out.blows += blows * drops.volume;
                }
                tile.wet = true;
                map.replan |= tile.wake_water();
                tile.touch_cell(serial, i);
                continue;
            }
            if cell.env.snow_swe > 0. {
                let soil = map.soil;
                let (env, now) = (&mut cell.env, map.now + self.gone);
                let press = Press {
                    pascals: load.p,
                    covered: 1.,
                    width: self.wide,
                    passes: 0.,
                    dt,
                };
                let shorter = env.press_snow_with(
                    press,
                    now,
                    &soil.snow_press,
                    &soil.snow_bonds,
                    &soil.snow_age,
                );
                let took = env.warm_snow_with(
                    load.still - 273.15,
                    load.carries,
                    now,
                    dt,
                    &soil.snow_age,
                    &soil.snow_bonds,
                );
                self.done.heat += took.heat_j_m2 * area;
                self.done.melt += took.melt_m * area;
                let gone = gone[4] * area;
                if gone > 0. && cell.env.snow_swe > 0. {
                    let part = take_snow(cell, gone, area, now, &soil);
                    self.done.snow += part.snow_kg;
                    out.ice.add(part.snow_kg, at, climb(shakes));
                    let kg = part.snow_kg;
                    out.volume += kg / part.snow_density;
                    for (sum, v) in out.kind.iter_mut().zip([
                        part.snow_temperature,
                        part.snow_bond,
                        part.snow_grain,
                    ]) {
                        *sum += kg * v;
                    }
                }
                if gone > 0. || shorter > 1e-6 || took.melt_m > 0. {
                    cell.sync();
                    tile.touch_cell(serial, i);
                    tile.disturb_snow(i);
                    woken = true;
                    if took.melt_m > 0. {
                        tile.wet = true;
                        map.replan |= tile.wake_water();
                    }
                }
            } else {
                self.done.lost += load.heat(283.) * area * dt;
                let share = fines(water_of(cell));
                let gone = if self.dust {
                    std::array::from_fn(|k| if k < 4 { gone[k] * share[k] } else { 0. })
                } else {
                    gone
                };
                if gone[..4].iter().sum::<f64>() > 0. {
                    let l = &mut cell.layer;
                    let gone: [f64; 4] =
                        std::array::from_fn(|k| (gone[k] / LOOSE[k]).min(l.soil[k]));
                    let moisture = l.moisture;
                    l.lose(gone);
                    let kg = gone.iter().zip(LOOSE).map(|(v, d)| v * d).sum::<f64>() * area;
                    out.soil.add(kg, at, climb(shakes));
                    for k in 0..4 {
                        let dust = gone[k] * if self.dust { 1. } else { share[k] } * area;
                        out.dust[k] += dust;
                        out.grains[k] += gone[k] * area - dust;
                        self.done.dust += dust * LOOSE[k];
                    }
                    let from = add(cell.layer.travel, [at[0], 0., at[2]]);
                    out.travel = add(out.travel, scale(from, kg));
                    out.moisture += moisture * kg;
                    self.done.soil += kg;
                    cell.sync();
                    tile.touch_cell(serial, i);
                    // Without its dust the ground stays where it is.
                    if !self.dust {
                        tile.disturb(i);
                        woken = true;
                    }
                }
            }
            if woken {
                let solid = tile.soil_active || tile.snow_active;
                map.replan |= tile.awake <= 0. || !solid;
                tile.awake = tile.awake.max(1.);
            }
        }
        out
    }
}

/// What left many stretches of ground at once, in no more clouds than `most` if
/// they fit into squares of 4 m.
fn together(mut torn: Vec<Torn>, most: f64) -> Vec<Torn> {
    torn.retain(|t| t.soil.kg + t.ice.kg + t.water.kg > 0.);
    for wide in JOINS {
        if torn.len() as f64 <= most {
            break;
        }
        let cells = (wide / CELL).round() as i128;
        let mut sums: BTreeMap<[i128; 2], Torn> = BTreeMap::new();
        for t in torn {
            let square = t.anchor.cell.map(|c| c.div_euclid(cells));
            match sums.entry(square) {
                Entry::Vacant(e) => {
                    e.insert(t);
                }
                Entry::Occupied(mut e) => e.get_mut().join(t),
            }
        }
        torn = sums.into_values().collect();
    }
    torn
}

/// kg, and sums of place and speed times kg.
#[derive(Default)]
struct Mean {
    kg: f64,
    at: Vec3,
    way: Vec3,
}
impl Mean {
    /// `by` is the way to the place from which the other one counts.
    fn join(&mut self, o: Self, by: Vec3) {
        self.at = add(self.at, add(o.at, scale(by, o.kg)));
        self.way = add(self.way, o.way);
        self.kg += o.kg;
    }
    fn add(&mut self, kg: f64, at: Vec3, way: Vec3) {
        self.kg += kg;
        self.at = add(self.at, scale(at, kg));
        self.way = add(self.way, scale(way, kg));
    }
    fn launch(&self, anchor: Location, sides: [f64; 2]) -> Option<Launch> {
        let by = 1. / self.kg;
        (self.kg > 1e-9).then(|| Launch {
            anchor,
            at: scale(self.at, by),
            velocity: scale(self.way, by),
            sides,
        })
    }
}
/// What left one stretch of ground in one visit.
#[derive(Default)]
struct Torn {
    /// Its corner, and m of its sides.
    anchor: Location,
    sides: [f64; 2],
    soil: Mean,
    grains: [f64; 4],
    dust: [f64; 4],
    travel: Vec3,
    moisture: f64,
    ice: Mean,
    /// m³ of snow, and kg times °C, strength of the bonds, and m of the grains.
    volume: f64,
    kind: [f64; 3],
    water: Mean,
    drops: Spray,
    /// Pa of the gas times m³ of drops.
    blows: f64,
}
impl Torn {
    /// Together with what left another stretch. Both count from this corner.
    fn join(&mut self, o: Self) {
        let by = o.anchor.relative_to(self.anchor);
        let low = [by[0].min(0.), by[2].min(0.)];
        let high = [
            self.sides[0].max(by[0] + o.sides[0]),
            self.sides[1].max(by[2] + o.sides[1]),
        ];
        self.sides = [high[0] - low[0], high[1] - low[1]];
        // Where it was at first is counted from the corner too.
        self.travel = add(self.travel, scale([by[0], 0., by[2]], o.soil.kg));
        self.travel = add(self.travel, o.travel);
        self.soil.join(o.soil, by);
        self.ice.join(o.ice, by);
        self.moisture += o.moisture;
        for k in 0..4 {
            self.grains[k] += o.grains[k];
            self.dust[k] += o.dust[k];
        }
        self.volume += o.volume;
        for (sum, v) in self.kind.iter_mut().zip(o.kind) {
            *sum += v;
        }
        self.water.join(o.water, by);
        self.drops.volume += o.drops.volume;
        for (sum, c) in self.drops.cargo.iter_mut().zip(o.drops.cargo) {
            *sum += c;
        }
        self.blows += o.blows;
    }
    fn leave(self, debris: &mut Debris) {
        let (anchor, sides) = (self.anchor, self.sides);
        if let Some(from) = self.soil.launch(anchor, sides) {
            let by = 1. / self.soil.kg;
            // Where it was at first, seen from where it leaves.
            let [x, y, z] = scale(self.travel, by);
            let travel = [x - from.at[0], y, z - from.at[2]];
            debris.blow_soil(from, self.grains, travel, self.moisture * by);
            if self.dust.iter().sum::<f64>() > 0. {
                debris.blow_dust(from, self.dust);
            }
        }
        if let Some(from) = self.ice.launch(anchor, sides) {
            let kg = self.ice.kg;
            let snow = Cargo {
                snow_kg: kg,
                snow_density: kg / self.volume,
                snow_temperature: self.kind[0] / kg,
                snow_bond: self.kind[1] / kg,
                snow_grain: self.kind[2] / kg,
                ..Cargo::default()
            };
            debris.blow_snow(from, snow);
        }
        if let Some(from) = self.water.launch(anchor, sides) {
            let size = drop_size(self.blows / self.drops.volume);
            debris.blow_water(from, self.drops, size);
        }
    }
}

/// kg of water per kg of dry ground at the surface.
pub(crate) fn water_of(cell: &GroundCell) -> f64 {
    let l = &cell.layer;
    let bulk = l.mass_per_area() / l.depth().max(1e-9);
    l.moisture * 1000. * (1. / bulk.max(1.) - 1. / 2650.).max(0.)
}
/// What gravel, sand, dirt, mud and snow of a cell bear.
struct Bears {
    /// Pa along the ground from which each leaves, and its share of the surface.
    onset: [f64; 5],
    share: [f64; 5],
}
impl Bears {
    /// At a time in s, as snow gets firm.
    fn of(cell: &GroundCell, now: f64, soil: &oxel_soil::SoilParams) -> Self {
        let (env, l) = (&cell.env, &cell.layer);
        let mut all = Self {
            onset: [f64::INFINITY; 5],
            share: [0.; 5],
        };
        if env.water.depth > FILM {
            return all;
        }
        if env.snow_depth > COVER {
            all.onset[4] = DRIFTS_IN
                * env
                    .snow_with(now, &soil.snow_age, &soil.snow_bonds)
                    .drifts_at_with(&soil.snow_loft, &soil.snow_bonds)
                    .powi(2);
            all.share[4] = 1.;
            return all;
        }
        let mass: [f64; 4] = std::array::from_fn(|k| l.soil[k] * LOOSE[k]);
        let sum: f64 = mass.iter().sum();
        if sum <= 0. || cell.asphalt > 0.5 {
            return all;
        }
        let clay = mass.iter().zip(CLAY).map(|(m, c)| m * c).sum::<f64>() / sum;
        let holds = damp(water_of(cell), clay);
        let dirt = dirt_onset(l.compaction);
        let grains = |d: f64| Soil::sand(d, 2650., 1., GRAVITY).onset;
        let onset = [
            grains(grading::surface(l.soil).d50),
            grains(crate::debris::GRAIN_M) * holds,
            dirt * holds,
            dirt * holds,
        ];
        for k in 0..4 {
            (all.onset[k], all.share[k]) = (onset[k], mass[k] / sum);
        }
        all
    }
    /// kg/(m² s) of each that a shear in Pa carries away.
    fn lets(&self, shear: f64) -> [f64; 5] {
        if shear < LEAST {
            return [0.; 5];
        }
        std::array::from_fn(|k| self.share[k] * (shear - self.onset[k]).max(0.) / TAKES)
    }
}
/// Takes snow with the ice in it and leaves its water.
fn take_snow(
    cell: &mut GroundCell,
    kg: f64,
    area: f64,
    now: f64,
    soil: &oxel_soil::SoilParams,
) -> Cargo {
    let (density, kind) = (
        cell.density(),
        cell.env.snow_with(now, &soil.snow_age, &soil.snow_bonds),
    );
    let ice = cell.lift_snow(kg / (1000. * cell.env.snow_swe * area));
    Cargo {
        snow_kg: 1000. * ice * area,
        snow_density: density,
        snow_temperature: kind.temperature,
        snow_bond: kind.bond,
        snow_grain: kind.grain,
        ..Cargo::default()
    }
}
