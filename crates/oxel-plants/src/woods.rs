//! Trees of a world: what grows on a map, what frames know of it, flying bits and the winch.
pub use crate::winch::Line;
use crate::winch::{self, Winch};

use crate::{
    Tree,
    bits::{Bit, Bits, Flies, Under},
    floor::Site,
    forest::{BlastWave, Drawn, Exhaust, Forest, Found, Hold, Meet, Which},
    grove::{Cover, Grove, Lush, Name, Stem, Tile},
    math::DVec3,
    shape::EndGrain,
};
use oxel_ground::{
    CELL, Column, Domain, Location,
    systems::{
        Air, Field as Everywhere, Slot, Time,
        params::{Params, Tuned, Walk},
    },
};
use std::{collections::BTreeMap, sync::Arc};

/// What flies off trees at one tick.
#[derive(Clone, Debug, Default)]
pub struct Flown {
    pub origin: Location,
    pub all: Vec<Bit>,
    pub lasts: f64,
}

/// Light that dry gravel, sand, dirt and mud send back, and over that when they are wet.
const SOILS: [[f64; 3]; 4] = [
    [0.183, 0.166, 0.144],
    [0.364, 0.238, 0.123],
    [0.157, 0.086, 0.045],
    [0.088, 0.050, 0.029],
];
const WET: [f64; 3] = [0.41, 0.37, 0.34];
/// Grass, dry grass, moss and litter.
const TURFS: [[f64; 3]; 4] = [
    [0.060, 0.088, 0.027],
    [0.215, 0.165, 0.085],
    [0.050, 0.066, 0.018],
    [0.095, 0.060, 0.034],
];
fn mixed(of: [[f64; 3]; 4], by: [f64; 4]) -> [f64; 3] {
    std::array::from_fn(|k| (0..4).map(|j| of[j][k] * by[j]).sum())
}

/// The ground where a plate came out, as it was before.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    soil: [f64; 3],
    floor: [f64; 3],
    stones: f64,
}
impl Place {
    /// Light that its soil sends back.
    pub fn soil(&self) -> [f64; 3] {
        self.soil
    }
    /// Light that its forest floor sends back.
    pub fn floor(&self) -> [f64; 3] {
        self.floor
    }
    /// Share of stones in its soil.
    pub fn stones(&self) -> f64 {
        self.stones
    }
    /// Of a plate that has just begun to rise.
    pub fn of(world: &Domain, piece: &Drawn) -> Option<Self> {
        let [radius, ..] = piece.plate?;
        // At its edge, for the middle may be gone already.
        let edge = |k: usize| {
            let (s, c) = (k as f64 * std::f64::consts::FRAC_PI_2).sin_cos();
            let at = piece.home.unwrap_or_default().to_array();
            let at = piece.origin.translated(at);
            world.sample(at.translated([1.15 * radius * c, 0., 1.15 * radius * s]))
        };
        let around: [_; 4] = std::array::from_fn(edge);
        let mean = |of: &dyn Fn(usize) -> [f64; 4]| -> [f64; 4] {
            std::array::from_fn(|j| (0..4).map(|k| 0.25 * of(k)[j]).sum())
        };
        let minerals = mean(&|k| around[k].material);
        let turf = mean(&|k| around[k].turf);
        let moist = around.iter().map(|s| 0.25 * s.moisture).sum::<f64>();
        // Below the first hand it is never quite dry.
        let wet = (0.12 + moist).clamp(0., 1.);
        let own = mixed(SOILS, minerals);
        let damp = |wet: f64| std::array::from_fn(|k| own[k] * (1. + wet * (WET[k] - 1.)));
        let covered = turf.iter().sum::<f64>().clamp(0., 1.);
        let bare: [f64; 3] = damp((1.1 * moist).min(1.));
        let turf = mixed(TURFS, turf);
        Some(Self {
            soil: damp(wet),
            floor: std::array::from_fn(|k| turf[k] + (1. - covered) * bare[k]),
            stones: minerals[0],
        })
    }
}

/// Function returning individually placed trees with their positions and yaws in radians.
pub type SingleTrees = fn() -> Vec<(Tree, Location, f64)>;

/// What grows on a map.
#[derive(Clone, Copy)]
pub struct Plan {
    /// By itself, the same in every game.
    pub cover: Option<fn(Location) -> Option<Cover>>,
    /// Whether a tree finds a hold right there, where `cover` only knows the land around.
    pub holds: Option<fn(Location) -> bool>,
    /// One by one, with the way each is turned.
    pub single: Option<SingleTrees>,
    /// Elevation of the soil before anybody touched it.
    pub ground: fn(Location) -> f64,
    /// The same within a hand's breadth, for eyes that are far away.
    pub far: Option<fn(Location) -> f64>,
    /// What the ground is like for plants that grow on it.
    pub site: fn(Location) -> Site,
}
impl Plan {
    /// Whether this plan grows any trees, either as groves or placed singles.
    pub fn grows_trees(&self) -> bool {
        self.cover.is_some() || self.single.is_some()
    }
    /// Placed single trees, if any.
    pub fn single_trees(&self) -> Vec<(Tree, Location, f64)> {
        self.single.map_or_else(Vec::new, |f| f())
    }
    pub fn grove(&self, lush: Lush) -> Grove {
        let cover = self.cover.unwrap_or(|_| None);
        let grove = Grove::new(SEED, cover).turned(lush);
        match self.holds {
            Some(holds) => grove.where_it_holds(holds),
            None => grove,
        }
    }
}
pub const SEED: u64 = 11;
/// No tree grows on less loose soil than this, m.
const SHALLOW: f64 = 0.1;
/// Whether there is enough soil for a tree.
pub fn feeds(land: &Column) -> bool {
    land.soil.iter().sum::<f64>() >= SHALLOW
}
/// A height as the world samples it, between the middles of four cells.
pub fn between_cells(at: Location, height: impl Fn([f64; 2]) -> f64) -> f64 {
    let from = at.translated([-0.5 * CELL, 0., -0.5 * CELL]);
    let [x, _, z] = from.local.map(|v| v / CELL);
    let high = |i: i128, k: i128| {
        height([from.cell[0] + i, from.cell[1] + k].map(|c| (c as f64 + 0.5) * CELL))
    };
    let row = |k| high(0, k) * (1. - x) + high(1, k) * x;
    row(0) * (1. - z) + row(1) * z
}

/// Standing stems on tiles that have changed, tagged with their revision count.
pub type Known = Arc<BTreeMap<Tile, (u64, Arc<[Stem]>)>>;

pub type Places = Arc<BTreeMap<Name, Place>>;

/// The trees of a world, on its thread.
pub struct Woods {
    plan: &'static Plan,
    pub forest: Forest,
    /// Tiles whose trees are not all as they grew, at which count of changes.
    known: Known,
    /// The ground where plates came out.
    places: Places,
    winch: Option<Winch>,
    /// What the winch of whoever ties a cable can do.
    tuning: Tuned<winch::Tuning>,
    /// What somebody wants to grow, what does, and since when they want it.
    lush: Tuned<Lush>,
    grows: Lush,
    turned: (Lush, Time),
    /// Chips, leaves and crumbs, and what frames may still show of them.
    bits: Bits,
    flies: Tuned<Flies>,
    grain: Tuned<EndGrain>,
    meet: Tuned<Meet>,
    exhaust: Tuned<Exhaust>,
    hold: Tuned<Hold>,
    applied: (Meet, Exhaust, Hold),
    flown: [Arc<Flown>; 3],
    time: Option<Time>,
}
/// What frames see of them at a tick.
#[derive(Clone)]
pub struct Seen {
    pub plan: &'static Plan,
    pub lush: Lush,
    /// How the wood exposed by a saw looks.
    pub grain: EndGrain,
    /// Who stands on the tiles that somebody planted or changed.
    pub known: Known,
    /// Whatever moved, one by one.
    pub pieces: Arc<[Drawn]>,
    /// Where a chain worked this tick, and the fraction of full power it took.
    pub chains: Vec<(Location, f64)>,
    pub places: Places,
    pub flown: Arc<Flown>,
    /// How far this moment is after the one of `flown`, s.
    pub ahead: f64,
    /// The cable, while it is tied to one.
    pub line: Option<Line>,
    /// Active engine exhaust waves on the ground for swaying, floor cover and debris.
    pub blasts: Arc<[BlastWave]>,
    pub air: Everywhere<Air>,
    /// How strongly the place pulls down, m/s².
    pub gravity: f64,
    pub time: Time,
}

/// How strongly a place pulls down now, m/s².
fn pulls(world: &Domain, at: Location) -> f64 {
    let now = world.graph().now();
    world.graph().look(&world.ports().gravity).down(at, now)
}
impl Seen {
    /// The moment at `t` from the tick `self` to the tick `next`.
    pub fn towards(&self, next: &Self, t: f64) -> Self {
        let mut pieces = next.pieces.to_vec();
        let mut before = self.pieces.iter().peekable();
        for piece in &mut pieces {
            // Both go by their slots.
            while before.next_if(|b| b.slot < piece.slot).is_some() {}
            let Some(was) = before.next_if(|b| b.slot == piece.slot) else {
                continue;
            };
            // One that sleeps lies as it lay, and one that broke has other links.
            if (piece.asleep && was.asleep)
                || was.links.len() != piece.links.len()
                || was.links[0].span != piece.links[0].span
            {
                continue;
            }
            let shift = DVec3::from_array(was.origin.relative_to(piece.origin));
            for (now, old) in piece.links.iter_mut().zip(&was.links) {
                now.at = (old.at + shift).lerp(now.at, t);
                now.turn = old.turn.slerp(now.turn, t);
                now.leaves = old.leaves + t * (now.leaves - old.leaves);
            }
            for (now, old) in piece.fronds.iter_mut().zip(&was.fronds) {
                *now = old.towards(*now, t);
            }
            piece.sways = was.sways + t * (piece.sways - was.sways);
        }
        let mut line = next.line.clone();
        if let (Some(now), Some(was)) = (&mut line, &self.line) {
            for (end, old) in now.ends.iter_mut().zip(was.ends) {
                *end = end.translated(old.relative_to(*end).map(|v| v * (1. - t)));
            }
        }
        let tick = Time(next.time.0 - self.time.0).seconds();
        Self {
            pieces: pieces.into(),
            line,
            ahead: (t - 1.) * tick,
            time: self.time.after(t * tick),
            ..next.clone()
        }
    }
}
impl Params for Woods {
    fn params(&mut self, to: &mut Walk<'_>) {
        to.group("woods", |to| self.lush.params(to));
        to.group("winch", |to| self.tuning.params(to));
        to.group("broken trees", |to| self.flies.params(to));
        to.group("sawn ends", |to| self.grain.params(to));
        to.group("falling trees", |to| self.meet.params(to));
        to.group("rocket exhaust", |to| self.exhaust.params(to));
        to.group("tree strength", |to| self.hold.params(to));
    }
}
/// Horizontal reach within which a person walks up to saw a tree, m.
const SAW_ARMS: f64 = 2.6;
/// Vertical window for finding a stem to saw, m.
const SAW_HIGH: f64 = 2.2;

/// A tree stem found near the person for sawing.
#[derive(Clone, Copy, Debug)]
pub struct SawTarget {
    pub at: Location,
    pub which: Which,
    pub radius: f64,
    pub dbh: f64,
}
/// Where the bits come down: on the ground or on water.
struct Land<'a>(&'a Domain);
impl Under for Land<'_> {
    fn height(&self, at: Location) -> f64 {
        let [height, water] = self.0.surface(at);
        height + water.max(0.)
    }
    fn normal(&self, at: Location) -> DVec3 {
        let s = self.0.sample(at);
        let wet = s.water > 0.02;
        if wet {
            DVec3::Y
        } else {
            DVec3::from_array(s.normal)
        }
    }
}

impl Woods {
    pub fn new(world: &mut Domain, plan: &'static Plan) -> Self {
        let forest = Forest::join(world);
        forest.settle(world, plan.grove(Lush::default()));
        for (tree, at, yaw) in plan.single_trees() {
            forest.plant(world, tree, at, yaw);
        }
        Self::with_forest(forest, plan)
    }
    /// Follow a forest already owned by a rig.
    pub fn with_forest(forest: Forest, plan: &'static Plan) -> Self {
        Self {
            plan,
            forest,
            known: Default::default(),
            places: Default::default(),
            winch: None,
            tuning: Tuned::default(),
            lush: Tuned::default(),
            grows: Lush::default(),
            turned: Default::default(),
            bits: Bits::default(),
            flies: Tuned::default(),
            grain: Tuned::default(),
            meet: Tuned::default(),
            exhaust: Tuned::default(),
            hold: Tuned::default(),
            applied: Default::default(),
            flown: Default::default(),
            time: None,
        }
    }
    /// Before a tick. A wood takes a while to draw, so it grows anew once its numbers have rested.
    pub fn grow(&mut self, world: &mut Domain) {
        const RESTS: f64 = 0.4;
        let (want, now) = (*self.lush, world.graph().now());
        if self.turned.0 != want {
            self.turned = (want, now);
        }
        let rested = Time(now.0 - self.turned.1.0).seconds() > RESTS;
        if want != self.grows && (rested || now.seconds() < RESTS) {
            self.forest.turn(world, want);
            self.grows = want;
        }
        let laws = (*self.meet, *self.exhaust, *self.hold);
        // One that stays leaves alone what somebody else set in the forest.
        if laws.0 != self.applied.0 {
            self.forest.set_meet(world, laws.0);
        }
        if laws.1 != self.applied.1 {
            self.forest.set_exhaust(world, laws.1);
        }
        if laws.2 != self.applied.2 {
            self.forest.set_hold(world, laws.2);
        }
        self.applied = laws;
    }
    /// The craft on the line, even while it is slack.
    pub fn tied(&self) -> Option<Slot> {
        self.winch.as_ref().map(|w| w.body)
    }
    /// Tie a cable from one of these hooks of a body, or let go of the one that is tied.
    pub fn cable(
        &mut self,
        world: &mut Domain,
        body: Slot,
        hooks: &[[f64; 3]],
        aim: Option<(Location, [f64; 3])>,
    ) {
        match self.winch.take() {
            Some(winch) => winch.untie(world, &self.forest),
            None => {
                self.winch = Winch::tie(world, &self.forest, (body, hooks), aim, self.tuning.reach);
            }
        }
    }
    /// Find the nearest stem within walk-up reach to saw.
    pub fn find_saw(
        &self,
        world: &Domain,
        from: Location,
        aim: Option<(Location, [f64; 3])>,
    ) -> Option<SawTarget> {
        let near = |(at, _): &(Location, Found)| {
            let [x, y, z] = at.relative_to(from);
            x.hypot(z) < SAW_ARMS && (-0.5..SAW_HIGH).contains(&y)
        };
        let seen = aim.and_then(|(eye, way)| winch::pointed(world, &self.forest, eye, way, 0.));
        const MIN_CUT: f64 = 0.15;
        let (hint, found) = if let Some(seen) = seen.filter(near) {
            seen
        } else {
            let mut knee = from;
            knee.local[1] = world.sample(from).height + 0.6;
            (from, self.forest.find(world, knee, SAW_ARMS)?)
        };
        let high = found.height.max(MIN_CUT);
        let at = match found.which {
            Which::Stem(name) => {
                let stem = self.forest.stem(world, name);
                let mut at = stem.map_or(hint, |s| s.at);
                at.local[1] = world.sample(at).height + high;
                at
            }
            Which::Piece(slot) => self.forest.piece(world, slot).map_or(hint, |d| {
                let on = d
                    .links
                    .iter()
                    .find(|l| high >= l.span[0] && high <= l.span[1]);
                let link = on.unwrap_or(&d.links[0]);
                let (at, turn) = link.body;
                let off = at + turn * DVec3::Y * (high - link.span[0]);
                d.origin.translated(off.to_array())
            }),
        };
        Some(SawTarget {
            at,
            which: found.which,
            radius: 0.5 * found.tree.diameter(high),
            dbh: found.tree.dbh,
        })
    }
    /// Finish a chainsaw cut on a previously found stem.
    pub fn cut(&self, world: &mut Domain, which: Which, height: f64, heading: f64) {
        let away = [heading.sin(), 0., heading.cos()];
        self.forest.saw(world, which, height, away);
    }
    /// Wind the cable in or let it out, before a tick. It goes when the craft is elsewhere.
    pub fn wind(&mut self, world: &mut Domain, way: f64) {
        let far = |w: &mut Winch| w.is_too_far(world, &self.forest, self.tuning.reach);
        if let Some(winch) = self.winch.take_if(far) {
            winch.untie(world, &self.forest);
        }
        if let Some(winch) = &self.winch {
            winch.wind(world, &self.forest, way, &self.tuning);
        }
    }
    /// Lets whatever trees lose go on to the moment of the world.
    fn fly(
        &mut self,
        world: &Domain,
        pieces: &[Drawn],
        blasts: &[BlastWave],
        cold: bool,
    ) -> Arc<Flown> {
        let now = world.graph().now();
        let then = self.time.replace(now).unwrap_or(now);
        // Nothing flew through a time that was skipped.
        let dt = Time(now.0 - then.0).seconds().clamp(0., 0.25);
        let (bits, law) = (&mut self.bits, &self.flies);
        bits.watch(pieces, dt, cold, law, blasts);
        let air = world
            .graph()
            .look(&world.ports().air)
            .at(bits.origin, 2., now);
        let wind = DVec3::from_array(air.wind);
        let gravity = pulls(world, bits.origin);
        bits.step(dt, wind, blasts, gravity, law, &Land(world));
        // One that no frame shows any more.
        let mut free = self.flown.iter_mut().filter(|f| Arc::strong_count(f) == 1);
        let mut other = Arc::default();
        let flown = free.next().unwrap_or(&mut other);
        let to = Arc::make_mut(flown);
        (to.origin, to.lasts) = (self.bits.origin, self.flies.lasts);
        to.all.clone_from(&self.bits.all);
        flown.clone()
    }
    /// After each tick. Trees are bare on a `cold` map.
    pub fn see(&mut self, world: &Domain, cold: bool) -> Seen {
        for (tile, count) in self.forest.touched(world) {
            if self.known.get(&tile).is_none_or(|k| k.0 != count) {
                let stems = self.forest.standing(world, tile).into();
                Arc::make_mut(&mut self.known).insert(tile, (count, stems));
            }
        }
        let pieces = self.forest.moved(world);
        for piece in &pieces {
            if piece.plate.is_some()
                && !self.places.contains_key(&piece.name)
                && let Some(place) = Place::of(world, piece)
            {
                Arc::make_mut(&mut self.places).insert(piece.name, place);
            }
        }
        let winch = self.winch.as_ref();
        let line = winch.and_then(|w| w.see(world, &self.forest, &pieces));
        self.winch = self.winch.take().filter(|_| line.is_some());
        let blasts: Arc<[BlastWave]> = self.forest.blasts(world).into();
        let mut chains = vec![];
        if self.time != Some(world.graph().now()) {
            for cut in self.forest.cutting(world) {
                if let Some(piece) = pieces.iter().find(|p| p.slot == cut.slot) {
                    let at = self.bits.chips(&cut, piece, &self.flies);
                    chains.push((at, cut.load));
                }
            }
        }
        let flown = self.fly(world, &pieces, &blasts, cold);
        Seen {
            plan: self.plan,
            lush: self.grows,
            grain: *self.grain,
            flown,
            ahead: 0.,
            known: self.known.clone(),
            pieces: pieces.into(),
            chains,
            places: self.places.clone(),
            line,
            blasts,
            air: world.graph().look(&world.ports().air).clone(),
            gravity: pulls(world, self.bits.origin),
            time: world.graph().now(),
        }
    }
}
