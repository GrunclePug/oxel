//! Trees in the lab: what grows on a map, what a frame has to know of it, and
//! how it is drawn. Roots, wood and wind are in `oxel-plants`.
mod bits;
mod class;
mod floor;
mod show;
mod torn;
mod winch;

use bits::Flown;
pub use floor::Carpet;
pub use show::{Ahead, Grown, Moment, Nursery};
pub use winch::Line;
use winch::Winch;

use oxel_ground::{
    CELL, Column, Domain, Location,
    systems::{
        Air, Field as Everywhere, Slot, Time,
        params::{Params, Tuned, Walk},
    },
};
use oxel_plants::{
    Tree,
    bits::{Bits, Flies, Under},
    floor::Site,
    forest::{Drawn, Forest, Found},
    grove::{Cover, Grove, Lush, Name, Stem, Tile},
    math::DVec3,
};
use std::{collections::BTreeMap, sync::Arc};

/// What grows on a map.
#[derive(Clone, Copy)]
pub struct Plan {
    /// By itself, the same in every game.
    pub cover: fn(Location) -> Option<Cover>,
    /// Whether a tree finds a hold right there, where `cover` only knows the land around.
    pub holds: Option<fn(Location) -> bool>,
    /// One by one, with the way each is turned.
    pub single: fn() -> Vec<(Tree, Location, f64)>,
    /// Elevation of the soil before anybody touched it.
    pub ground: fn(Location) -> f64,
    /// The same within a hand's breadth, for eyes that are far away.
    pub far: Option<fn(Location) -> f64>,
    /// What the ground is like for plants that grow on it.
    pub site: fn(Location) -> Site,
}
impl Plan {
    fn grove(&self, lush: Lush) -> Grove {
        let grove = Grove::new(SEED, self.cover).turned(lush);
        match self.holds {
            Some(holds) => grove.where_it_holds(holds),
            None => grove,
        }
    }
}
const SEED: u64 = 11;
/// Trees on bare rock would have nothing that holds them, so none grows on less loose soil
/// than this, m.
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

type Places = Arc<BTreeMap<Name, torn::Place>>;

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
    flown: [Arc<Flown>; 3],
    time: Option<Time>,
}
/// What frames see of them at a tick.
#[derive(Clone)]
pub struct Seen {
    pub plan: &'static Plan,
    pub lush: Lush,
    /// Who stands on the tiles that somebody planted or changed.
    pub known: Known,
    /// Whatever moved, one by one.
    pub pieces: Arc<[Drawn]>,
    places: Places,
    flown: Arc<Flown>,
    /// How far this moment is after the one of `flown`, s.
    ahead: f64,
    /// The cable, while it is tied to one.
    pub line: Option<Line>,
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
    }
}
const SAW_ARMS: f64 = 1.55;
const SAW_HIGH: f64 = 2.2;

impl Woods {
    pub fn new(world: &mut Domain, plan: &'static Plan) -> Self {
        let forest = Forest::join(world);
        forest.settle(world, plan.grove(Lush::default()));
        for (tree, at, yaw) in (plan.single)() {
            forest.plant(world, tree, at, yaw);
        }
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
            flown: Default::default(),
            time: None,
        }
    }
    /// Before a tick. A wood takes a while to draw, so it grows anew once nobody has turned its
    /// numbers for a moment, and at once in a new world.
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
    }
    /// The craft on the line, even while it is slack.
    pub fn tied(&self) -> Option<Slot> {
        self.winch.as_ref().map(|w| w.body)
    }
    /// Tie a cable from one of these hooks of a body, or let go of the one that
    /// is tied.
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
    /// Find the nearest tree stem within arm's reach to saw, returning the cut spot in world
    /// coordinates along with the stem handle, cut height, and stem diameter (dbh).
    pub fn find_saw(
        &self,
        world: &Domain,
        from: Location,
        aim: Option<(Location, [f64; 3])>,
    ) -> Option<(Location, oxel_plants::forest::Which, f64, f64)> {
        let near = |at: Location| {
            let [x, y, z] = at.relative_to(from);
            (x.hypot(z) < SAW_ARMS && (-0.5..SAW_HIGH).contains(&y)).then_some(())
        };
        let seen = aim
            .and_then(|(eye, way)| winch::pointed(world, &self.forest, eye, way, 0.))
            .filter(|(at, _)| near(*at).is_some());
        const MIN_CUT: f64 = 0.15;
        if let Some((
            at,
            Found {
                which,
                height,
                tree,
                ..
            },
        )) = seen
        {
            return Some((at, which, height.max(MIN_CUT), tree.dbh));
        }
        let mut knee = from;
        knee.local[1] = world.sample(from).height + 0.6;
        let found = self.forest.find(world, knee, SAW_ARMS)?;
        let cut_h = found.height.max(MIN_CUT);
        let at = match found.which {
            oxel_plants::forest::Which::Stem(name) => {
                let mut p = self
                    .forest
                    .standing(world, name.tile)
                    .into_iter()
                    .find(|s| s.name == name)
                    .map_or(from, |s| s.at);
                p.local[1] = world.sample(p).height + cut_h;
                p
            }
            oxel_plants::forest::Which::Piece(slot) => world
                .graph()
                .look(&world.ports().bodies)
                .last(slot)
                .map_or(knee, |b| b[0].at),
        };
        Some((at, found.which, cut_h, found.tree.dbh))
    }
    /// Whether `at` is still within chainsaw reach of `from`.
    pub fn in_reach(&self, from: Location, at: Location) -> bool {
        let [x, y, z] = at.relative_to(from);
        x.hypot(z) < SAW_ARMS && y.abs() < SAW_HIGH
    }
    /// Finish a chainsaw cut on a previously found stem.
    pub fn cut(
        &self,
        world: &mut Domain,
        which: oxel_plants::forest::Which,
        height: f64,
        heading: f64,
    ) {
        let away = [heading.sin(), 0., heading.cos()];
        self.forest.saw(world, which, height, away);
    }
    /// Wind the cable in or let it out, before a tick. It is gone when somebody
    /// has put the craft elsewhere.
    pub fn wind(&mut self, world: &mut Domain, way: f64) {
        if let Some(winch) = self
            .winch
            .take_if(|w| w.is_too_far(world, &self.forest, self.tuning.reach))
        {
            winch.untie(world, &self.forest);
        }
        if let Some(winch) = &self.winch {
            winch.wind(world, &self.forest, way, &self.tuning);
        }
    }
    /// Lets whatever trees lose go on to the moment of the world.
    fn fly(&mut self, world: &Domain, pieces: &[Drawn], cold: bool) -> Arc<Flown> {
        let now = world.graph().now();
        let dt = self
            .time
            .replace(now)
            .map(|then| Time(now.0 - then.0).seconds());
        // Nothing flew through a time that was skipped.
        let dt = dt.unwrap_or(0.).clamp(0., 0.25);
        self.bits.watch(pieces, dt, cold, &self.flies);
        let air = world.ports().air.clone();
        let air = world.graph().look(&air);
        let wind = DVec3::from_array(air.at(self.bits.origin, 2., now).wind);
        let gravity = pulls(world, self.bits.origin);
        self.bits.step(dt, wind, gravity, &self.flies, |at| {
            let s = world.sample(at);
            Under {
                height: s.height + s.water.max(0.),
                normal: if s.water > 0.02 {
                    DVec3::Y
                } else {
                    DVec3::from_array(s.normal)
                },
            }
        });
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
                && let Some(place) = torn::Place::of(world, piece)
            {
                Arc::make_mut(&mut self.places).insert(piece.name, place);
            }
        }
        let line = self
            .winch
            .as_ref()
            .and_then(|w| w.see(world, &self.forest, &pieces));
        if line.is_none() {
            self.winch = None;
        }
        let flown = self.fly(world, &pieces, cold);
        Seen {
            plan: self.plan,
            lush: self.grows,
            flown,
            ahead: 0.,
            known: self.known.clone(),
            pieces: pieces.into(),
            places: self.places.clone(),
            line,
            air: world.graph().look(&world.ports().air).clone(),
            gravity: pulls(world, self.bits.origin),
            time: world.graph().now(),
        }
    }
}
