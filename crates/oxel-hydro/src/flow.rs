//! Water that runs over a bed, on its own: nothing here knows a ground, a
//! vehicle or a map. A tank, a flooded deck, a river and a sea are the same
//! [`Flow`] with other beds.
//!
//! The water lies in chunks of 16 x 16 cells. A chunk of level `n` has cells
//! 2^n times as wide as the finest ones, and it holds those of them that
//! nobody else holds. Each has a step of its own, and one in which nothing
//! moves costs nothing. What crosses between two chunks is worked out once, on
//! the finer cells and at the shorter step, and booked on both sides at once.
//! So water is never lost, at any mix of cells and steps.
mod chunk;
mod kernel;
mod lift;
pub mod snapshot;
#[cfg(test)]
mod speed;
mod ties;
mod turn;
use crate::{Standing, relief::Relief};
pub use chunk::Chunk;
pub use kernel::{CELLS, SIDE};
use kernel::{FACES, Kernel, ROOM, own};
use lift::Swell;
use oxel_systems::{Agenda, Due, Ladder, Slot, Step, Time};
use std::collections::HashMap;
use std::sync::Arc;
use ties::Ties;
use turn::{Out, Shares, Turn, World};

/// Address on a lattice of any level: along X, then along Z.
pub type Key = [i128; 2];
/// Share of a cell that a wave may cross in one step.
const REACH: f64 = 0.5;
/// Longest step, s. Water that waits longer would be seen to jump.
const LONGEST: f64 = 1. / 15.;
/// Shortest one. Only films that run far too fast ask for less.
const SHORTEST: f64 = 1. / 3840.;
/// Share of its water that a cell may lose in one step.
const DRAIN: f64 = 0.9;
/// Fastest that water runs, m/s. The largest breaker on a shore, 7 m high in 9 m
/// of water, runs 13 m/s, and water that fell 11 m has 15 m/s.
const FASTEST: f64 = 15.;

/// Where a chunk is.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
)]
pub struct Place {
    /// Its cells are 2^level times as wide as the finest ones.
    pub level: u8,
    /// In chunks of this level.
    pub key: Key,
}

/// Cells of a chunk, one bit each, in rows along X.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Cells(pub [u16; SIDE]);
impl Cells {
    pub const ALL: Self = Self([u16::MAX; SIDE]);
    pub fn has(&self, i: usize) -> bool {
        self.0[i / SIDE] >> (i % SIDE) & 1 != 0
    }
    pub fn set(&mut self, i: usize) {
        self.0[i / SIDE] |= 1 << (i % SIDE);
    }
    pub fn any(&self) -> bool {
        self.0 != [0; SIDE]
    }
    pub fn join(&mut self, other: &Self) {
        self.0.iter_mut().zip(other.0).for_each(|(a, b)| *a |= b);
    }
}
/// Height of a body over the area of its cell, m, and the level of the water that
/// was read there.
pub type Body = (f64, Option<f64>);
/// Push of the water on what stands in it, over one face in one step.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Press {
    /// The cell behind the face, counted in cells of the finer side.
    pub level: u8,
    pub cell: Key,
    /// The face lies across X (0) or Z (1).
    pub axis: usize,
    /// Impulse over the density of water, m³ m/s, towards the cell behind, and its
    /// moment about the datum of the beds.
    pub push: [f64; 2],
    /// Height of the bodies in front of the face and behind it.
    pub bodies: [f64; 2],
}
/// What drifts in the water over one square metre, m, as in [`crate::Cell`].
pub type Cargo = [f64; 16];

/// The water over one square metre of a cell.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Water {
    /// Elevation of the bed, m.
    pub bed: f64,
    pub depth: f64,
    pub speed: [f64; 2],
    /// Height above the bed where the speed ends, as in [`crate::bed_drag`], and
    /// the share of the bed that lies in dunes, see [`crate::Column::bumps`].
    pub rough: f64,
    pub dunes: f64,
}

/// Runs many alike pieces of work, on as many threads as it likes.
pub trait Crew: Sync {
    fn each<T: Send>(&self, items: &mut [T], work: impl Fn(&mut T) + Sync);
}
/// All of it in this thread.
pub struct Alone;
impl Crew for Alone {
    fn each<T: Send>(&self, items: &mut [T], work: impl Fn(&mut T) + Sync) {
        items.iter_mut().for_each(work);
    }
}

pub struct Flow {
    /// Width of the finest cells, m.
    cell: f64,
    chunks: Vec<Option<Box<Chunk>>>,
    ties: Vec<Ties>,
    places: HashMap<Place, u32>,
    agenda: Agenda<Place>,
    now: Time,
    /// Everyone who gets something in this step, and first those who work out faces.
    turns: Pool<Turn>,
    /// What each of them has for others.
    outs: Vec<Out>,
    list: Lists,
    /// Where chunks came, went or changed their shape since the last step, and
    /// which ones got other water or ground.
    changed: Vec<Place>,
    touched: Vec<u32>,
    endless: Option<i128>,
    kernel: Kernel,
    presses: Vec<Press>,
    /// Bodies stand in the water somewhere.
    crowded: bool,
    /// Whether bed friction slows the currents. Shallow channels also
    /// mix momentum laterally. Dispersive waves lose energy by breaking.
    pub brakes: bool,
    /// Whether each wave has the speed of its length and breaks where it is too
    /// steep. Without it every wave runs as a long one does. Bodies do not feel this
    /// pressure yet.
    pub waves: bool,
    /// All chunks take the step of the fastest one. Compare with this.
    pub together: bool,
    /// What it did since the beginning.
    pub done: Done,
}
/// Things that are filled anew in each step and keep their memory. The first ones
/// are in use.
struct Pool<T> {
    all: Vec<T>,
    used: usize,
}
impl<T> Default for Pool<T> {
    fn default() -> Self {
        Self {
            all: vec![],
            used: 0,
        }
    }
}
impl<T: Default> Pool<T> {
    fn next(&mut self) -> &mut T {
        if self.all.len() == self.used {
            self.all.push(T::default());
        }
        self.used += 1;
        &mut self.all[self.used - 1]
    }
}
impl<T> std::ops::Deref for Pool<T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        &self.all[..self.used]
    }
}
impl<T> std::ops::DerefMut for Pool<T> {
    fn deref_mut(&mut self) -> &mut [T] {
        &mut self.all[..self.used]
    }
}

enum PressureSlots {
    /// The caller needs each part in its own right.
    Separate,
    /// Index of each face in the pressure integral for this advance.
    Integral(Option<Box<[[usize; FACES]; 2]>>),
}

/// For each chunk, what a step wants of it.
#[derive(Default)]
struct Lists {
    due: Vec<Option<Due>>,
    /// Which turn it has.
    turn: Vec<Option<u32>>,
    /// How many turns work out faces.
    works: usize,
    pressure: Vec<PressureSlots>,
}
/// What the water did, to see what it costs.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Done {
    /// Cells solved, once for each step.
    pub cells: u64,
    /// Moments at which any water moved.
    pub steps: u64,
    /// Volume that crossed faces, m³.
    pub crossed: f64,
}

impl Flow {
    /// Water on cells of `cell` metres and wider ones, from a moment on.
    pub fn new(cell: f64, now: Time) -> Self {
        Self {
            cell,
            chunks: vec![],
            ties: vec![],
            places: HashMap::new(),
            agenda: Agenda::new(Step::within(SHORTEST)),
            now,
            turns: Pool::default(),
            outs: vec![],
            list: Lists::default(),
            changed: vec![],
            touched: vec![],
            endless: None,
            kernel: kernel::kernel(),
            presses: vec![],
            crowded: false,
            brakes: true,
            waves: false,
            together: false,
            done: Done::default(),
        }
    }
    /// Fill cells of a chunk, or take them away with `None`. That wakes it, but
    /// does not end a step that it is in.
    pub fn set(&mut self, place: Place, cells: impl IntoIterator<Item = (usize, Option<Water>)>) {
        let Self {
            chunks,
            places,
            agenda,
            now,
            changed,
            ..
        } = self;
        let slot = *places.entry(place).or_insert_with(|| {
            let slot = chunks
                .iter()
                .position(Option::is_none)
                .unwrap_or(chunks.len());
            if slot == chunks.len() {
                chunks.push(None);
            }
            chunks[slot] = Some(Box::new(Chunk::new(place)));
            agenda.enter(Slot::fixed(slot as u32), place, Step::new(0), *now);
            slot as u32
        });
        let chunk = chunks[slot as usize].as_mut().expect("it has a place");
        let before = chunk.mine;
        for (i, water) in cells {
            // What changes a little goes on with its waves.
            let new = chunk.depth(i) <= 0. || !chunk.holds(i);
            chunk.put(i, water);
            if new {
                chunk.calm(i);
            }
        }
        if chunk.mine != before {
            changed.push(place);
        }
        if chunk.mine.any() {
            self.stir(slot);
        } else {
            agenda.leave(Slot::fixed(slot));
            places.remove(&place);
            chunks[slot as usize] = None;
        }
    }
    fn stir(&mut self, slot: u32) {
        if self.agenda.sleeps(Slot::fixed(slot)) {
            self.agenda.wake(Slot::fixed(slot), self.now);
        }
        self.touch(slot);
    }
    /// Look for its longest step anew before the water runs on.
    fn touch(&mut self, slot: u32) {
        if self.touched.last() != Some(&slot) {
            self.touched.push(slot);
        }
    }
    fn with(&mut self, place: Place, change: impl FnOnce(&mut Chunk)) {
        if let Some(&slot) = self.places.get(&place) {
            change(
                self.chunks[slot as usize]
                    .as_deref_mut()
                    .expect("it has a place"),
            );
            self.stir(slot);
        }
    }
    /// Change the water of the cells that a chunk has, where it lies. Whoever does
    /// so books what comes and goes.
    pub fn change(&mut self, place: Place, mut to: impl FnMut(usize, &mut Water)) {
        self.with(place, |c| {
            for i in (0..CELLS).filter(|&i| c.holds(i)).collect::<Vec<_>>() {
                let before = c.water(i);
                let mut water = before;
                to(i, &mut water);
                if water != before {
                    c.put(i, Some(water));
                    c.moved.set(i);
                }
            }
        });
    }
    /// Put something into the water of a cell.
    pub fn load(&mut self, place: Place, cells: impl IntoIterator<Item = (usize, Cargo)>) {
        self.with(place, |c| {
            c.load(cells);
        });
    }
    /// Say what stands in the water of a cell. The bed of [`Water`] there is the top
    /// of the body, which has the shape of a block on the ground.
    pub fn stand(&mut self, place: Place, cells: impl IntoIterator<Item = (usize, Body)>) {
        self.with(place, |c| {
            cells.into_iter().for_each(|(i, body)| c.stand(i, body));
            c.bodies = c.bodies.take().filter(|b| b.iter().any(|b| b.0 != 0.));
        });
        let crowded = self.chunks().any(|c| c.bodies.is_some());
        self.crowded = crowded;
    }
    /// What pushed on those bodies since the last call, integrated once
    /// per face in each advance unless asked for individual steps.
    /// Bodies may change between advances.
    pub fn presses(&mut self) -> std::vec::Drain<'_, Press> {
        self.presses.drain(..)
    }
    /// Say what the ground is like under wide cells, for one square of 16 x 16
    /// finest cells. Squares count row by row over the chunk.
    pub fn lay(&mut self, place: Place, square: usize, relief: Option<Arc<Relief>>) {
        self.with(place, |c| c.lay(square, relief));
    }
    /// Let a chunk wait no longer than so many seconds, for others that need its
    /// water.
    pub fn hurry(&mut self, place: Place, longest: f64) {
        let Some(&slot) = self.places.get(&place) else {
            return;
        };
        let chunk = self.chunks[slot as usize]
            .as_deref_mut()
            .expect("it has a place");
        let most = longest.min(LONGEST);
        if std::mem::replace(&mut chunk.most, most) != most {
            self.touch(slot);
        }
    }
    pub fn chunk(&self, place: Place) -> Option<&Chunk> {
        self.chunks[*self.places.get(&place)? as usize].as_deref()
    }
    /// How white the water of a cell is, from 0 to 1, where it breaks right now.
    pub fn white(&self, place: Place, i: usize) -> f32 {
        self.chunk(place).map_or(0., |c| c.white(i))
    }
    /// Along Z the water goes on at the other end after so many of the finest
    /// cells, as along a beach without ends.
    pub fn endless(&mut self, cells: i128) {
        self.endless = Some(cells);
    }
    pub fn get(&self, place: Place, i: usize) -> Option<Water> {
        self.chunk(place).filter(|c| c.holds(i)).map(|c| c.water(i))
    }
    pub fn chunks(&self) -> impl Iterator<Item = &Chunk> {
        self.chunks.iter().flatten().map(|c| &**c)
    }
    /// Forget which cells moved.
    pub fn seen(&mut self) {
        self.chunks
            .iter_mut()
            .flatten()
            .for_each(|c| c.moved = Cells::default());
    }
    /// Volume of all of it, m³.
    pub fn volume(&self) -> f64 {
        let depth = |c: &Chunk| {
            (0..CELLS)
                .filter(|&i| c.mine.has(i))
                .map(|i| c.water(i).depth)
                .sum::<f64>()
        };
        self.chunks
            .iter()
            .flatten()
            .map(|c| depth(c) * c.width(self.cell).powi(2))
            .sum()
    }
    /// How many chunks have moving water.
    pub fn awake(&self) -> usize {
        self.agenda.awake()
    }

    /// Take steps of this ladder from now on, see [`Agenda::follow`].
    pub fn follow(&mut self, ladder: Ladder) {
        self.agenda.follow(ladder);
    }
    pub fn now(&self) -> Time {
        self.now
    }
    /// Run up to a moment.
    pub fn advance(&mut self, end: Time, crew: &impl Crew) {
        self.advance_with_pressure(end, crew, |_| false);
    }
    /// As [`Self::advance`], keeping the pressure impulses of individual
    /// steps on faces owned by the requested chunks.
    pub fn advance_with_pressure(
        &mut self,
        end: Time,
        crew: &impl Crew,
        separate: impl Fn(Place) -> bool,
    ) {
        if !self.changed.is_empty() {
            let changed = std::mem::take(&mut self.changed);
            ties::renew(
                &mut self.ties,
                &self.chunks,
                &self.places,
                &changed,
                self.endless,
                crew,
            );
        }
        for slot in self.touched.drain(..) {
            if let Some(chunk) = &self.chunks[slot as usize] {
                let step = chunk.pace(self.cell, self.kernel);
                self.agenda.pace(Slot::fixed(slot), step);
            }
        }
        // The owners of faces and the bodies on them stay fixed until
        // this advance ends. Keep earlier advances separate, even when
        // nobody has collected their impulses yet.
        self.list.pressure.clear();
        if self.crowded {
            self.list.pressure.extend(self.chunks.iter().map(|c| {
                if c.as_ref().is_some_and(|c| separate(c.place)) {
                    PressureSlots::Separate
                } else {
                    PressureSlots::Integral(None)
                }
            }));
        }
        while let Some(next) = self.agenda.soonest().filter(|t| *t <= end) {
            self.now = next.max(self.now);
            let due = self.agenda.turn(self.now);
            if due.iter().all(|d| d.over.from == d.over.to) {
                continue;
            }
            self.assign(&due);
            if self.waves {
                self.rise(crew);
            }
            self.solve(crew);
            self.book(crew);
            if self.together {
                self.keep_step();
            }
        }
        self.now = end;
    }

    /// Give everyone the shortest step of all.
    fn keep_step(&mut self) {
        let steps = self.chunks().map(|c| c.pace(self.cell, self.kernel));
        let Some(step) = steps.reduce(|a, b| if b < a { b } else { a }) else {
            return;
        };
        for slot in (0..self.chunks.len()).filter(|&i| self.chunks[i].is_some()) {
            self.agenda.pace(Slot::fixed(slot as u32), step);
        }
    }

    /// Who works out which faces for how long, and who gets something.
    fn assign(&mut self, due: &[Due]) {
        let Self {
            chunks,
            ties,
            agenda,
            turns,
            list,
            ..
        } = self;
        let over = &mut list.due;
        over.clear();
        over.resize(chunks.len(), None);
        due.iter()
            .for_each(|d| over[d.slot.index() as usize] = Some(*d));
        list.turn.clear();
        list.turn.resize(chunks.len(), None);
        turns.used = 0;
        let mut enter = |turns: &mut Pool<Turn>, slot: u32, works: bool| {
            let k = turns.used as u32;
            let turn = &mut list.turn[slot as usize];
            if turn.is_none() {
                *turn = Some(k);
                turns.next().begin(slot, works, over[slot as usize]);
            }
        };
        for d in due {
            enter(turns, d.slot.index(), true);
        }
        // And whoever shares a border with one of them that it works out.
        for d in due {
            for &(owner, _) in &ties[d.slot.index() as usize].inbound {
                enter(turns, owner, true);
            }
        }
        list.works = turns.used;
        for k in 0..list.works {
            let work = &mut turns[k];
            let slot = work.slot;
            let ties = &ties[slot as usize];
            work.out.links.extend(ties.links.iter().map(|link| {
                let open = match (&work.due, &over[link.slot as usize]) {
                    (Some(me), _) => agenda.border(me, Slot::fixed(link.slot)),
                    (None, Some(other)) => agenda.border(other, Slot::fixed(slot)),
                    (None, None) => return 0.,
                };
                open.over.dt()
            }));
            let longest = work.out.links.iter().copied().fold(0., f64::max);
            work.dt = work.due.as_ref().map_or(longest, |d| d.over.dt());
            for (l, link) in ties.links.iter().enumerate() {
                if turns[k].out.links[l] > 0. {
                    enter(turns, link.slot, false);
                }
            }
        }
    }

    /// Work out all faces whose time is over, and what they bring everyone.
    fn solve(&mut self, crew: &impl Crew) {
        let turns = &mut self.turns;
        let world = &World {
            cell: self.cell,
            chunks: &self.chunks,
            ties: &self.ties,
            kernel: self.kernel,
            waves: self.waves,
            // The straight-channel exchange law needs a mean current.
            // With dispersion the instantaneous speed includes orbital
            // motion. Applying that law to it damps the surf and drift.
            shear: self.brakes && !self.waves,
        };
        crew.each(turns, |turn| turn.work(world, None));
        if self.crowded {
            press(
                world,
                &turns[..self.list.works],
                &mut self.list.pressure,
                &mut self.presses,
            );
        }
        let (outs, at) = (&mut self.outs, &self.list.turn);
        outs.resize_with(outs.len().max(turns.len()), Out::default);
        let mut collect = |turns: &mut [Turn]| {
            turns
                .iter_mut()
                .zip(&mut *outs)
                .for_each(|(t, out)| std::mem::swap(&mut t.out, out));
            let out = |slot: u32| at[slot as usize].map(|k| &outs[k as usize]);
            crew.each(turns, |turn| {
                if turn.again {
                    turn.collect(world, out);
                }
            });
            turns
                .iter_mut()
                .zip(&mut *outs)
                .for_each(|(t, out)| std::mem::swap(&mut t.out, out));
        };
        collect(turns);
        if turns.iter().all(|t| t.share.is_none()) {
            return;
        }
        // The water of a cell that would run dry runs for a part of the step.
        let mut shares: Box<Shares> = self.chunks.iter().map(|_| None).collect();
        for turn in turns.iter_mut() {
            shares[turn.slot as usize] = turn.share.take();
        }
        let short = |slot: u32| shares[slot as usize].is_some();
        let held = |slot: u32| {
            short(slot)
                || world.ties[slot as usize]
                    .links
                    .iter()
                    .any(|l| short(l.slot))
        };
        for turn in turns.iter_mut() {
            let mut inbound = world.ties[turn.slot as usize].inbound.iter();
            turn.again = held(turn.slot) || inbound.any(|&(owner, _)| held(owner));
        }
        crew.each(turns, |turn| {
            if turn.again {
                turn.work(world, Some(&shares));
            }
        });
        collect(turns);
    }

    /// Work out the pressure from vertical motion. Every chunk solves for its
    /// own, and neighbours tell each other what they found a few times over.
    fn rise(&mut self, crew: &impl Crew) {
        let Self {
            cell,
            now,
            chunks,
            ties,
            turns,
            list,
            kernel,
            ..
        } = self;
        let works = &mut turns[..list.works];
        crew.each(works, |work| {
            let me = chunks[work.slot as usize].as_deref().expect("it is due");
            // The water is as it was when the step began.
            let at = now.after(-work.dt);
            let width = me.width(*cell);
            let w = &mut **work.waves.get_or_insert_default();
            me.ask(
                &ties[work.slot as usize],
                chunks,
                &mut w.field,
                &mut work.slits,
            );
            (w.lift, w.white) = ([0.; ROOM], [0.; ROOM]);
            let (rounds, trust) = lift::talks(&me.rows.depth, width);
            w.rounds = rounds;
            let fresh;
            let old = match &me.swell {
                Some(s) => &**s,
                None => {
                    fresh = Swell::new(&me.rows.depth, at);
                    &fresh
                }
            };
            let guess = old.guess(at, trust);
            for (i, white) in old.white.iter().enumerate() {
                (w.lift[own(i)], w.white[own(i)]) = (guess(i), *white);
            }
            me.listen(&ties[work.slot as usize], chunks, w, |slot| {
                let s = chunks[slot as usize].as_ref()?.swell.as_deref()?;
                let guess = s.guess(at, trust);
                Some(move |i: usize| [guess(i), s.white[i]])
            });
            let since = Time(at.0 - old.at.0);
            (w.new.at, w.new.span) = (at, since);
            (kernel.begin)(w, old, since.seconds(), work.due.is_some(), width);
        });
        let mut found: Vec<Option<[[f32; CELLS]; 2]>> = vec![None; chunks.len()];
        let rounds = |w: &Turn| w.waves.as_ref().map_or(0, |w| w.rounds);
        let most = works.iter().map(rounds).max().unwrap_or(0).max(1);
        for round in 1..=most {
            for work in works
                .iter()
                .filter(|w| w.due.is_some() && (round == 1 || rounds(w) >= round))
            {
                found[work.slot as usize] = work.waves.as_ref().map(|w| [w.new.lift, w.new.white]);
            }
            let found = &found;
            crew.each(works, |work| {
                let me = chunks[work.slot as usize].as_deref().expect("it is due");
                let w = &mut **work.waves.as_mut().expect("it has begun");
                if round < most && w.rounds <= round {
                    return;
                }
                me.listen(&ties[work.slot as usize], chunks, w, |slot| {
                    let [lift, white] = found[slot as usize].as_ref()?;
                    Some(move |i: usize| [lift[i], white[i]])
                });
                if w.rounds > round {
                    (kernel.again)(w);
                }
            });
        }
    }

    /// Change the water of everyone who got something, all at the same moment.
    fn book(&mut self, crew: &impl Crew) {
        let Self {
            cell,
            chunks,
            agenda,
            turns,
            now,
            done,
            kernel,
            brakes,
            waves,
            ..
        } = self;
        // Each chunk goes to its turn and back, and does not move in memory.
        for turn in turns.iter_mut() {
            turn.slept = agenda.sleeps(Slot::fixed(turn.slot));
            turn.chunk = chunks[turn.slot as usize].take();
        }
        crew.each(turns, |turn| turn.book(*cell, *kernel, *waves, *brakes));
        let mut moves = false;
        for turn in turns.iter_mut() {
            let chunk = turn.chunk.take().expect("it is on its way back");
            let slot = Slot::fixed(turn.slot);
            if turn.due.is_some() {
                done.cells += CELLS as u64;
            }
            moves |= turn.moved.any();
            done.crossed += turn.crossed;
            if turn.moved.any() {
                if turn.slept {
                    agenda.wake(slot, *now);
                }
                agenda.pace(slot, turn.step);
            } else if turn.due.is_some() && chunk.bodies.is_none() {
                agenda.sleep(slot);
            }
            chunks[turn.slot as usize] = Some(chunk);
        }
        done.steps += u64::from(moves);
    }
}

/// Work out how the water presses on bodies, for as long as the faces run.
fn press(world: &World, turns: &[Turn], slots: &mut [PressureSlots], presses: &mut Vec<Press>) {
    for work in turns {
        let (me, ties) = (world.chunk(work.slot), &world.ties[work.slot as usize]);
        let width = me.width(world.cell);
        let corner = me.place.key.map(|k| k * SIDE as i128);
        let mut face = |axis: usize, f: usize, front: Standing, back: Standing, time: f64| {
            let (push, moment) = crate::standing_pressure(&front, &back);
            if push == 0. && moment == 0. {
                return;
            }
            let push = [push, moment].map(|p| p * width * time);
            if let PressureSlots::Integral(slot) = &mut slots[work.slot as usize] {
                let at =
                    &mut slot.get_or_insert_with(|| Box::new([[usize::MAX; FACES]; 2]))[axis][f];
                if *at != usize::MAX {
                    let earlier = &mut presses[*at];
                    debug_assert_eq!(earlier.bodies, [front.body, back.body]);
                    earlier.push[0] += push[0];
                    earlier.push[1] += push[1];
                    return;
                }
                *at = presses.len();
            }
            let long = SIDE + 1 - axis;
            presses.push(Press {
                level: me.place.level,
                cell: [
                    corner[0] + (f % long) as i128,
                    corner[1] + (f / long) as i128,
                ],
                axis,
                push,
                bodies: [front.body, back.body],
            });
        };
        for axis in 0..2 {
            if let Some(bodies) = me.bodies.as_ref().filter(|_| work.due.is_some()) {
                for f in 0..FACES {
                    let [Some(front), Some(back)] = ties::beside(axis, f) else {
                        continue;
                    };
                    let stands = bodies[front].0 != 0. || bodies[back].0 != 0.;
                    if stands && me.mine.has(front) && me.mine.has(back) {
                        face(axis, f, me.standing(front), me.standing(back), work.dt);
                    }
                }
            }
            for (link, open) in ties
                .links
                .iter()
                .zip(&work.out.links)
                .filter(|(_, open)| **open > 0.)
            {
                let other = world.chunk(link.slot);
                if me.bodies.is_none() && other.bodies.is_none() {
                    continue;
                }
                for tie in &link.faces[axis] {
                    let f = usize::from(tie.face);
                    let own = ties::beside(axis, f)[usize::from(!tie.behind)].expect("it is mine");
                    let (own, it) = (me.standing(own), other.standing(usize::from(tie.cell)));
                    let (front, back) = if tie.behind { (own, it) } else { (it, own) };
                    face(axis, f, front, back, *open);
                }
            }
        }
    }
}
