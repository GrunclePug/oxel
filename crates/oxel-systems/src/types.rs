//! What a system sees: time, ports, one handle for each way to open a port,
//! and the trait that it implements.
use crate::graph::{AnyPort, Sense, Sensed};
use crate::{Inbox, Keep, Ladder, Linear, Slot, Tape};
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};

/// A moment on a clock that all places share. Exact for 7000 years.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Serialize,
    serde::Deserialize,
)]
pub struct Time(pub i64);
impl Time {
    /// Units in a second. Every usual rate, from 24 to 480 in a second, has a tick
    /// of whole units, and so has each step below it.
    pub const SECOND: i64 = 40_550_400;
    pub fn seconds(self) -> f64 {
        self.0 as f64 / Self::SECOND as f64
    }
    /// So many seconds later, to the nearest unit.
    pub fn after(self, seconds: f64) -> Self {
        Self(self.0 + (seconds * Self::SECOND as f64).round() as i64)
    }
    /// So many sixtieths of a second later. That is the usual tick, but a graph can
    /// have another one, see [`Ladder::after`](crate::Ladder::after).
    pub const fn ticks(self, n: i64) -> Self {
        Self(self.0 + Self::SECOND / 60 * n)
    }
}

/// The time that one step covers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub from: Time,
    pub to: Time,
}
impl Span {
    pub fn dt(self) -> f64 {
        Time(self.to.0 - self.from.0).seconds()
    }
    /// How much of it has passed at `t`, from 0 to 1.
    pub fn share(self, t: Time) -> f64 {
        if t >= self.to {
            1.
        } else {
            ((t.0 - self.from.0) as f64 / (self.to.0 - self.from.0) as f64).max(0.)
        }
    }
}

/// A value that systems share, from [`Graph::port`](crate::Graph::port). Only
/// the graph can look into it, and only between ticks.
pub struct Port<T>(pub(crate) Arc<Shared<T>>);
impl<T> Clone for Port<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
pub(crate) struct Shared<T> {
    pub name: String,
    pub unit: &'static str,
    pub graph: u64,
    pub revision: AtomicU64,
    pub value: RwLock<T>,
}

/// Handles, for one system each. A giver has no way to take.
pub struct Read<T>(pub(crate) Arc<Shared<T>>, u64);
pub struct Write<T>(pub(crate) Arc<Shared<T>>, u64);
pub struct Give<A>(pub(crate) Arc<Shared<Inbox<A>>>, u64);
pub struct Take<A>(pub(crate) Arc<Shared<Inbox<A>>>, u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Reads,
    Writes,
    Gives,
    Takes,
}

/// Declares what a system opens and hands out the handles for it. Systems
/// with nothing in common run side by side.
pub struct Wires {
    pub(crate) graph: u64,
    pub(crate) system: u64,
    pub(crate) rank: i32,
    pub(crate) list: Vec<(Access, Arc<dyn AnyPort>)>,
    pub(crate) senses: Vec<Sensed>,
}
impl Wires {
    /// Another value wakes a sleeper. It keeps a copy while it sleeps, so for a
    /// large value use [`senses`](Self::senses).
    pub fn reads<T: Keep + Clone + PartialEq>(&mut self, port: &Port<T>) -> Read<T> {
        self.senses(port, T::clone, |was, is| was != is)
    }
    /// The reader says what it looks at and how large a change must be to wake it.
    pub fn senses<T: Keep, K: Keep>(
        &mut self,
        port: &Port<T>,
        pick: impl Fn(&T) -> K + Send + 'static,
        enough: impl Fn(&K, &K) -> bool + Send + 'static,
    ) -> Read<T> {
        self.wire(
            Access::Reads,
            &port.0,
            Some(Box::new((port.0.clone(), pick, enough, None))),
        );
        Read(port.0.clone(), self.system)
    }
    pub fn writes<T: Keep>(&mut self, port: &Port<T>) -> Write<T> {
        self.wire(Access::Writes, &port.0, None);
        Write(port.0.clone(), self.system)
    }
    pub fn gives<A: Linear>(&mut self, port: &Port<Inbox<A>>) -> Give<A> {
        self.wire(Access::Gives, &port.0, None);
        Give(port.0.clone(), self.system)
    }
    pub fn takes<A: Linear>(&mut self, port: &Port<Inbox<A>>) -> Take<A> {
        self.wire(Access::Takes, &port.0, None);
        Take(port.0.clone(), self.system)
    }
    /// Among systems of one step the lower rank goes first, then the name.
    pub fn rank(&mut self, rank: i32) {
        self.rank = rank;
    }
    fn wire<T: Keep>(
        &mut self,
        access: Access,
        port: &Arc<Shared<T>>,
        sense: Option<Box<dyn Sense>>,
    ) {
        assert!(
            port.graph == self.graph,
            "`{}` belongs to another graph. Places share nothing",
            port.name
        );
        self.list.push((access, port.clone()));
        if access != Access::Gives {
            self.senses.push(Sensed {
                port: port.clone(),
                seen: 0,
                sense,
            });
        }
    }
}

/// What a system wants after a step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Next {
    Again,
    /// Nothing moves. Wake me when something I read has changed. While an
    /// amount waits for this system it goes on without sleeping.
    Sleep,
    /// The same, but at this time at the latest, on the grid of its step. What
    /// already waits for it does not keep it up, so it must know about that.
    At(Time),
    /// Go on with a step of at most this many seconds. It holds for the next step
    /// only, so ask as long as something needs it.
    Within(f64),
    /// Only a part of the work is done. Call again next tick with the same span,
    /// at most [`Io::parts`] times in all. Must not change any result.
    More,
}

/// One law, or several that must be solved in one go.
pub trait System: Send {
    fn step(&mut self, io: &Io, over: Span) -> Next;
    /// Save or load what must survive and is in no port. Ports save themselves.
    fn keep(&mut self, tape: &mut Tape);
}
/// A closure has nothing to save. What must survive belongs in a port.
impl<F: FnMut(&Io, Span) -> Next + Send> System for F {
    fn step(&mut self, io: &Io, over: Span) -> Next {
        self(io, over)
    }
    fn keep(&mut self, _: &mut Tape) {}
}

/// Opens ports during a step. It cannot leave its thread: open ports first,
/// then start a parallel loop.
pub struct Io {
    pub(crate) system: u64,
    /// Seconds slept before this step.
    pub slept: f64,
    /// Which call for this span it is, from 0, and how many there can be.
    pub part: usize,
    pub parts: usize,
    /// The steps that this graph has now. An [`Agenda`](crate::Agenda) follows them.
    pub ladder: Ladder,
    pub(crate) here: std::marker::PhantomData<*const ()>,
}
impl Io {
    pub fn read<'p, T>(&self, port: &'p Read<T>) -> RwLockReadGuard<'p, T> {
        self.own(port.1, &port.0);
        free(port.0.value.try_read(), &port.0.name)
    }
    pub fn write<'p, T>(&self, port: &'p Write<T>) -> Writing<'p, T> {
        self.own(port.1, &port.0);
        Writing(
            free(port.0.value.try_write(), &port.0.name),
            &port.0.revision,
        )
    }
    pub fn give<'p, A>(&self, port: &'p Give<A>) -> Giving<'p, A> {
        self.own(port.1, &port.0);
        Giving(Writing(
            free(port.0.value.try_write(), &port.0.name),
            &port.0.revision,
        ))
    }
    pub fn take<'p, A>(&self, port: &'p Take<A>) -> Taking<'p, A> {
        self.own(port.1, &port.0);
        Taking(Writing(
            free(port.0.value.try_write(), &port.0.name),
            &port.0.revision,
        ))
    }
    fn own<T>(&self, system: u64, port: &Shared<T>) {
        assert!(
            system == self.system,
            "`{}` was not declared by this system: the handle is another one's",
            port.name
        );
    }
}
fn free<G>(lock: std::sync::TryLockResult<G>, name: &str) -> G {
    match lock {
        Ok(guard) => guard,
        Err(std::sync::TryLockError::Poisoned(broken)) => broken.into_inner(),
        Err(_) => {
            panic!("`{name}` is already open in this step: close it before you open it again")
        }
    }
}

/// An open port. Only a change through it counts as a write.
pub struct Writing<'p, T>(pub(crate) RwLockWriteGuard<'p, T>, pub(crate) &'p AtomicU64);
impl<T> Deref for Writing<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}
impl<T> DerefMut for Writing<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        self.1.store(self.1.load(Relaxed) + 1, Relaxed);
        &mut self.0
    }
}
/// The giver's side of an inbox.
pub struct Giving<'p, A>(Writing<'p, Inbox<A>>);
impl<A: Linear> Giving<'_, A> {
    /// Spread evenly over the giver's own step, whatever others give. Zero wakes nobody.
    pub fn give(&mut self, slot: Slot, place: usize, amount: A, over: Span) {
        if amount != A::default() {
            self.0.give(slot, place, amount, over);
        }
    }
    /// What the taker does not know yet and will have got by `t`, from all
    /// givers. Add it to the taker's level before you settle with it.
    pub fn due(&self, slot: Slot, place: usize, t: Time) -> A {
        self.0.due(slot, place, t)
    }
    /// Something that came at one moment of `over`, or bit by bit, for a taker whose
    /// turn comes after the giver's and who goes on from the start of `over` with what
    /// it finds. `mean` is what it had got on average over that time. With this it ends
    /// where it does, however long the step. The rest of `all` waits for its next one,
    /// so that it then goes as fast as it does.
    pub fn blow(&mut self, slot: Slot, place: usize, mean: A, all: A, over: Span) {
        self.give(slot, place, mean, over);
        self.give(
            slot,
            place,
            all.plus(mean.times(-1.)),
            Span {
                from: over.to,
                to: Time(over.to.0 + 1),
            },
        );
    }
}
/// The taker's side of an inbox.
pub struct Taking<'p, A>(Writing<'p, Inbox<A>>);
impl<A: Linear> Taking<'_, A> {
    /// Whether anything is on its way to anybody.
    pub fn waits(&self) -> bool {
        self.0.0.waits()
    }
    /// Each thing that got something since the last call, once and in no order
    /// to rely on. It tells an [`Agenda`](crate::Agenda) whom to wake.
    pub fn news(&mut self) -> Vec<Slot> {
        if self.0.0.has_news() {
            self.0.news()
        } else {
            vec![]
        }
    }
    /// What waits for a thing and will have arrived by `t`.
    pub fn due(&self, slot: Slot, place: usize, t: Time) -> A {
        self.0.due(slot, place, t)
    }
    /// Collect what is due by the end of `over`, for one thing.
    pub fn take(&mut self, slot: Slot, over: Span, each: impl FnMut(usize, A)) {
        if self.0.waits_for(slot) {
            self.0.0.take(slot, over.to, each)
        }
    }
}
