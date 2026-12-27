//! Things that come and go. A [`Store`] gives each a [`Slot`]. Its [`Look`]
//! and its [`Inbox`] use the same slot, and notice when the thing has gone.
use crate::{Keep, Span, Tape, Time, Turn};
use std::fmt::Debug;

/// An amount: it can be added, shared out and turned. [`amounts!`](crate::amounts)
/// writes it for plain numbers.
pub trait Linear: Copy + Default + PartialEq + Debug + Keep {
    fn plus(self, other: Self) -> Self;
    fn times(self, factor: f64) -> Self;
    /// Into other axes. Numbers without a direction stay.
    fn turned(self, _: &Turn) -> Self {
        self
    }
}
/// A state that can be followed between two moments.
pub trait Blend: Clone + PartialEq + Keep {
    fn blend(&self, to: &Self, share: f64) -> Self;
}
impl<A: Linear> Blend for A {
    fn blend(&self, to: &Self, share: f64) -> Self {
        self.times(1. - share).plus(to.times(share))
    }
}

/// Names a tile, a body, a rope. Once it has left, its slot fits nothing.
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
pub struct Slot {
    pub(crate) index: u32,
    pub(crate) born: u32,
}
impl Slot {
    /// A place that is always there, for a look or an inbox without a store.
    pub const fn fixed(index: u32) -> Self {
        Self { index, born: 0 }
    }
    /// Its row in tables of your own. Later things get it again.
    pub const fn index(self) -> u32 {
        self.index
    }
}

/// The things themselves.
#[derive(Clone, Debug, PartialEq)]
pub struct Store<T> {
    items: Vec<(u32, Option<T>)>,
    free: Vec<u32>,
}
impl<T> Default for Store<T> {
    fn default() -> Self {
        Self {
            items: vec![],
            free: vec![],
        }
    }
}
impl<T> Store<T> {
    pub fn add(&mut self, thing: T) -> Slot {
        let index = self.free.pop().unwrap_or(self.items.len() as u32);
        if index as usize == self.items.len() {
            self.items.push((0, None))
        }
        let item = &mut self.items[index as usize];
        item.1 = Some(thing);
        Slot {
            index,
            born: item.0,
        }
    }
    pub fn remove(&mut self, slot: Slot) -> Option<T> {
        let item = self
            .items
            .get_mut(slot.index as usize)
            .filter(|i| i.0 == slot.born)?;
        let thing = item.1.take()?;
        item.0 += 1;
        self.free.push(slot.index);
        Some(thing)
    }
    pub fn get(&self, slot: Slot) -> Option<&T> {
        self.items
            .get(slot.index as usize)
            .filter(|i| i.0 == slot.born)?
            .1
            .as_ref()
    }
    pub fn get_mut(&mut self, slot: Slot) -> Option<&mut T> {
        self.items
            .get_mut(slot.index as usize)
            .filter(|i| i.0 == slot.born)?
            .1
            .as_mut()
    }
    pub fn iter(&self) -> impl Iterator<Item = (Slot, &T)> {
        let name = |(i, (born, thing)): (usize, &'_ (u32, Option<T>))| {
            (
                Slot {
                    index: i as u32,
                    born: *born,
                },
                thing.is_some(),
            )
        };
        self.items
            .iter()
            .enumerate()
            .filter(move |i| name(*i).1)
            .map(move |i| {
                (
                    name(i).0,
                    i.1.1
                        .as_ref()
                        .expect("the filter leaves only things that are there"),
                )
            })
    }
}

/// The state of things at both ends of their owner's step, some places each.
/// Fast readers follow it smoothly, so nothing jumps when a slow owner steps.
#[derive(Clone, Debug)]
pub struct Look<A> {
    seen: Vec<Seen<A>>,
}
#[derive(Clone, Debug)]
struct Seen<A> {
    born: u32,
    over: Span,
    before: Vec<A>,
    after: Vec<A>,
}
impl<A> Default for Look<A> {
    fn default() -> Self {
        Self { seen: vec![] }
    }
}
impl<A> Default for Seen<A> {
    fn default() -> Self {
        Self {
            born: 0,
            over: Span::default(),
            before: vec![],
            after: vec![],
        }
    }
}
impl<A: Blend> Look<A> {
    /// Show a thing that rests in this state.
    pub fn set(&mut self, slot: Slot, state: Vec<A>) {
        let index = slot.index as usize;
        if self.seen.len() <= index {
            self.seen.resize_with(index + 1, Seen::default)
        }
        self.seen[index] = Seen {
            born: slot.born,
            over: Span::default(),
            before: state.clone(),
            after: state,
        };
    }
    /// Show a new thing, in a slot that nobody else has.
    pub fn enter(&mut self, state: Vec<A>) -> Slot {
        let index = self
            .seen
            .iter()
            .position(|s| s.after.is_empty())
            .unwrap_or(self.seen.len());
        let slot = Slot {
            index: index as u32,
            born: self.seen.get(index).map_or(0, |s| s.born),
        };
        self.set(slot, state);
        slot
    }
    /// A step begins. Edit the state first, amounts from the inbox included.
    pub fn begin(&mut self, slot: Slot) -> Option<&mut [A]> {
        self.seen
            .get_mut(slot.index as usize)
            .filter(|s| s.born == slot.born && !s.after.is_empty())
            .map(|s| &mut s.after[..])
    }
    /// Freeze that state and write the one at the end of the step.
    pub fn step(&mut self, slot: Slot, over: Span) -> Option<(&[A], &mut [A])> {
        let seen = self
            .seen
            .get_mut(slot.index as usize)
            .filter(|s| s.born == slot.born)?;
        seen.over = over;
        seen.before.clone_from(&seen.after);
        Some((&seen.before, &mut seen.after))
    }
    pub fn at(&self, slot: Slot, place: usize, t: Time) -> Option<A> {
        let seen = self
            .seen
            .get(slot.index as usize)
            .filter(|s| s.born == slot.born)?;
        Some(
            seen.before
                .get(place)?
                .blend(&seen.after[place], seen.over.share(t)),
        )
    }
    /// How far its owner has moved it. None if somebody only set it where it is.
    pub fn until(&self, slot: Slot) -> Option<Time> {
        self.seen
            .get(slot.index as usize)
            .filter(|s| s.born == slot.born && s.over != Span::default())
            .map(|s| s.over.to)
    }
    /// The newest state, all places. This is the level to settle with.
    pub fn last(&self, slot: Slot) -> Option<&[A]> {
        self.seen
            .get(slot.index as usize)
            .filter(|s| s.born == slot.born && !s.after.is_empty())
            .map(|s| &s.after[..])
    }
    pub fn leave(&mut self, slot: Slot) {
        if self.last(slot).is_some() {
            self.seen[slot.index as usize] = Seen {
                born: slot.born + 1,
                ..Seen::default()
            }
        }
    }
}
/// Equal if every reader sees the same at any time, so a thing at rest does
/// not change when its owner steps.
impl<A: PartialEq> PartialEq for Look<A> {
    fn eq(&self, other: &Self) -> bool {
        let same = |a: &Seen<A>, b: &Seen<A>| {
            a.born == b.born
                && a.before == b.before
                && a.after == b.after
                && (a.over == b.over || a.before == a.after)
        };
        self.seen.len() == other.seen.len()
            && self.seen.iter().zip(&other.seen).all(|(a, b)| same(a, b))
    }
}

/// Everything on its way to the things of one system, from all givers: kg,
/// N s, J. Never rates. Each amount keeps the time over which it arrives.
#[derive(Clone, Debug, PartialEq)]
pub struct Inbox<A> {
    boxes: Vec<(u32, Vec<Lane<A>>)>,
    /// Who got something since the taker last asked, and the same as a flag.
    news: Vec<Slot>,
    told: Vec<bool>,
    lanes: usize,
    /// Nobody takes, so it swallows and counts.
    sink: bool,
    /// What no thing got: swallowed, or given to something that had left.
    pub lost: A,
}
/// Amounts that arrive by the same moment. What is due by `since` has gone.
#[derive(Clone, Debug, PartialEq)]
struct Lane<A> {
    over: Span,
    amounts: Vec<A>,
}
impl<A: Default> Default for Inbox<A> {
    fn default() -> Self {
        Self {
            boxes: vec![],
            news: vec![],
            told: vec![],
            lanes: 0,
            sink: false,
            lost: A::default(),
        }
    }
}
impl<A: Linear> Inbox<A> {
    pub fn give(&mut self, slot: Slot, place: usize, amount: A, over: Span) {
        let index = slot.index as usize;
        self.enter(slot);
        let (born, lanes) = &mut self.boxes[index];
        if self.sink || slot.born < *born {
            self.lost = self.lost.plus(amount);
            return;
        }
        let at = lanes
            .iter()
            .rposition(|l| l.over.to == over.to)
            .unwrap_or_else(|| {
                // Whatever has ended is due in full, so one lane can hold it.
                let ended = lanes.iter().position(|l| l.over.to <= over.from);
                if let Some(a) = ended
                    && let Some(b) = lanes
                        .iter()
                        .rposition(|l| l.over.to <= over.from)
                        .filter(|b| *b != a)
                {
                    let more = lanes.remove(b);
                    add(&mut lanes[a].amounts, &more.amounts);
                    self.lanes -= 1;
                }
                lanes.push(Lane {
                    over,
                    amounts: vec![],
                });
                self.lanes += 1;
                lanes.len() - 1
            });
        let amounts = &mut lanes[at].amounts;
        if amounts.len() <= place {
            amounts.resize(place + 1, A::default())
        }
        amounts[place] = amounts[place].plus(amount);
        if self.told.len() <= index {
            self.told.resize(index + 1, false)
        }
        if !std::mem::replace(&mut self.told[index], true) {
            self.news.push(slot)
        }
    }
    /// A place for this thing, if it is not older than the one that has it.
    fn enter(&mut self, slot: Slot) {
        let index = slot.index as usize;
        if self.boxes.len() <= index {
            self.boxes.resize_with(index + 1, Default::default)
        }
        if slot.born > self.boxes[index].0 {
            // The thing before it left without its amounts.
            let left = self.leave(Slot {
                born: self.boxes[index].0,
                ..slot
            });
            self.lost = left.fold(self.lost, |sum, (_, a, _)| sum.plus(a));
            self.boxes[index].0 = slot.born;
        }
    }
    /// Each thing that got something since the last call, once.
    pub fn news(&mut self) -> Vec<Slot> {
        let news = std::mem::take(&mut self.news);
        news.iter()
            .for_each(|s| self.told[s.index as usize] = false);
        news
    }
    /// What has not been taken yet and is due by `t`.
    pub fn due(&self, slot: Slot, place: usize, t: Time) -> A {
        let lanes = self
            .boxes
            .get(slot.index as usize)
            .filter(|b| b.0 == slot.born)
            .map_or(&[][..], |b| &b.1);
        lanes
            .iter()
            .filter_map(|l| Some(l.amounts.get(place)?.times(l.over.share(t))))
            .fold(A::default(), A::plus)
    }
    pub(crate) fn take(&mut self, slot: Slot, t: Time, mut each: impl FnMut(usize, A)) {
        let lanes = &mut self.boxes[slot.index as usize].1;
        for place in 0..lanes.iter().map(|l| l.amounts.len()).max().unwrap_or(0) {
            let mut sum = A::default();
            for l in lanes.iter_mut().filter(|l| place < l.amounts.len()) {
                let now = l.amounts[place].times(l.over.share(t));
                l.amounts[place] = if t >= l.over.to {
                    A::default()
                } else {
                    l.amounts[place].plus(now.times(-1.))
                };
                sum = sum.plus(now);
            }
            if sum != A::default() {
                each(place, sum)
            }
        }
        self.lanes -= lanes.iter().filter(|l| l.over.to <= t).count();
        lanes.retain_mut(|l| {
            l.over.from = l.over.from.max(t);
            l.over.to > t
        });
    }
    /// A thing leaves, with all that waits for it: place, amount and the time
    /// left. Give that on to its heirs, as it is or in parts.
    pub fn leave(&mut self, slot: Slot) -> std::vec::IntoIter<(usize, A, Span)> {
        let mut out = vec![];
        self.enter(slot);
        if let Some((born, lanes)) = self
            .boxes
            .get_mut(slot.index as usize)
            .filter(|b| b.0 == slot.born)
        {
            // Whoever comes to its place has news of its own.
            if let Some(told) = self.told.get_mut(slot.index as usize) {
                *told = false;
            }
            *born += 1;
            self.lanes -= lanes.len();
            for l in std::mem::take(lanes) {
                out.extend(
                    l.amounts
                        .into_iter()
                        .enumerate()
                        .filter(|a| a.1 != A::default())
                        .map(|(p, a)| (p, a, l.over)),
                );
            }
        }
        out.into_iter()
    }
    /// The axes of a thing have changed. What waits for it turns with them.
    pub fn turn(&mut self, slot: Slot, turn: &Turn) {
        if let Some((_, lanes)) = self
            .boxes
            .get_mut(slot.index as usize)
            .filter(|b| b.0 == slot.born)
        {
            lanes
                .iter_mut()
                .flat_map(|l| &mut l.amounts)
                .for_each(|a| *a = a.turned(turn));
        }
    }
    pub(crate) fn has_news(&self) -> bool {
        !self.news.is_empty()
    }
    pub fn waits(&self) -> bool {
        self.lanes > 0
    }
    pub(crate) fn waits_for(&self, slot: Slot) -> bool {
        self.lanes > 0
            && self
                .boxes
                .get(slot.index as usize)
                .is_some_and(|b| b.0 == slot.born && !b.1.is_empty())
    }
    /// Everything that waits, for the books: slot, place, amount.
    pub fn all(&self) -> impl Iterator<Item = (Slot, usize, A)> {
        self.boxes
            .iter()
            .enumerate()
            .flat_map(|(i, (born, lanes))| {
                let slot = Slot {
                    index: i as u32,
                    born: *born,
                };
                lanes.iter().flat_map(move |l| {
                    l.amounts
                        .iter()
                        .enumerate()
                        .map(move |(p, a)| (slot, p, *a))
                })
            })
    }
}
fn add<A: Linear>(to: &mut Vec<A>, more: &[A]) {
    if to.len() < more.len() {
        to.resize(more.len(), A::default())
    }
    to.iter_mut().zip(more).for_each(|(a, b)| *a = a.plus(*b));
}
/// What the graph asks of an inbox without knowing its amounts.
pub trait AnyInbox {
    fn waits(&self) -> bool;
    /// Swallow from now on, or stop it. True if that changed.
    fn swallow(&mut self, on: bool);
    fn lost(&self) -> Option<String>;
}
impl<A: Linear> AnyInbox for Inbox<A> {
    fn waits(&self) -> bool {
        self.lanes > 0
    }
    fn swallow(&mut self, on: bool) {
        if on && !self.sink {
            let all: Vec<_> = self.all().map(|(_, _, a)| a).collect();
            self.lost = all.into_iter().fold(self.lost, A::plus);
            self.boxes.iter_mut().for_each(|b| b.1.clear());
            self.lanes = 0;
        }
        self.sink = on;
    }
    fn lost(&self) -> Option<String> {
        (self.lost != A::default()).then(|| format!("{:?}", self.lost))
    }
}

impl Keep for Slot {
    fn keep(&mut self, tape: &mut Tape) {
        self.index.keep(tape);
        self.born.keep(tape);
    }
}
impl<T: Keep + Default> Keep for Store<T> {
    fn keep(&mut self, tape: &mut Tape) {
        self.items.keep(tape);
        self.free.keep(tape);
    }
}
impl Keep for Span {
    fn keep(&mut self, tape: &mut Tape) {
        self.from.0.keep(tape);
        self.to.0.keep(tape);
    }
}
impl<A: Keep + Default> Keep for Seen<A> {
    fn keep(&mut self, tape: &mut Tape) {
        self.born.keep(tape);
        self.over.keep(tape);
        self.before.keep(tape);
        self.after.keep(tape);
    }
}
impl<A: Keep + Default> Keep for Look<A> {
    fn keep(&mut self, tape: &mut Tape) {
        self.seen.keep(tape)
    }
}
impl<A> Default for Lane<A> {
    fn default() -> Self {
        Self {
            over: Span::default(),
            amounts: vec![],
        }
    }
}
impl<A: Linear> Keep for Lane<A> {
    fn keep(&mut self, tape: &mut Tape) {
        self.over.keep(tape);
        self.amounts.keep(tape);
    }
}
impl<A: Linear> Keep for Inbox<A> {
    fn keep(&mut self, tape: &mut Tape) {
        self.boxes.keep(tape);
        self.lost.keep(tape);
        self.news.keep(tape);
        self.told.keep(tape);
        self.lanes = self.boxes.iter().map(|b| b.1.len()).sum();
    }
    fn inbox(&mut self) -> Option<&mut dyn AnyInbox> {
        Some(self)
    }
}
