//! Which of many alike parts are due. A system that moves thousands of tiles,
//! trees or ropes keeps an agenda, so that each part has a step of its own, and
//! a part at rest costs nothing.
use crate::{Keep, Ladder, Next, Slot, Span, Step, Tape, Time};
use std::collections::{BTreeMap, btree_map::Entry};

const NEVER: i64 = i64::MAX;

/// One part and the time that it has to catch up with. It stood still since
/// `over.from`, but for what others did to it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Due {
    pub slot: Slot,
    pub over: Span,
    /// Seconds that it slept right before that time. They are not in `over`.
    pub slept: f64,
}

/// The time for which a border between two parts is still open. It runs at the
/// step of the faster one, and both sides are booked at once, so the same amount
/// leaves one and reaches the other at any pair of steps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Border {
    pub over: Span,
    /// The other one is due as well and finds the same border. Each books its
    /// own side, or one of them both.
    pub both: bool,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct Part<K> {
    born: u32,
    /// None once it has left.
    key: Option<K>,
    /// The step that it wants, on the grid or not, and its place on the ladder.
    wish: Step,
    rung: u8,
    /// Its state is known at `last`, and `was` is the time before that.
    last: i64,
    was: i64,
    due: i64,
    asleep: bool,
    slept: i64,
    /// Number of the call of `turn` in which it was last due.
    turn: u64,
}

/// The steps and sleepers of all parts of one system. A part does its step when
/// the time for it is over. So it may end early when something touches it, and
/// nothing that it did has to be taken back.
///
/// ```
/// # use oxel_systems::*;
/// let mut agenda = Agenda::new(Step::new(0));
/// let [calm, wild] = [0, 1].map(Slot::fixed);
/// agenda.enter(calm, 'a', Step::new(2), Time(0));
/// agenda.enter(wild, 'b', Step::new(0), Time(0));
/// // In a system with this step, `now` is the end of its own time, `over.to`.
/// let now = Time(0).ticks(1);
/// let due = agenda.turn(now);
/// assert_eq!((due.len(), due[0].slot), (1, wild));
/// assert_eq!(agenda.border(&due[0], calm).over, due[0].over);
/// agenda.sleep(wild);
/// // Something reaches the calm one. It is due at once, for the time so far.
/// agenda.wake(calm, now);
/// assert_eq!(agenda.turn(now)[0].over, Span { from: Time(0), to: now });
/// ```
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Agenda<K> {
    parts: Vec<Part<K>>,
    /// Who is due when. Whoever is due at another time by now is still in it.
    calendar: BTreeMap<i64, Vec<(K, u32)>>,
    awake: usize,
    finest: Step,
    ladder: Ladder,
    turns: u64,
}

impl<K: Copy + Ord> Agenda<K> {
    /// `finest` is the step of the system that keeps it. No part gets a
    /// shorter one.
    pub fn new(finest: Step) -> Self {
        Self {
            parts: vec![],
            calendar: BTreeMap::new(),
            awake: 0,
            finest,
            ladder: Ladder::default(),
            turns: 0,
        }
    }
    /// Take the steps of this ladder, [`Io::ladder`](crate::Io::ladder). Do it first
    /// in each step of the system. When the tick has changed, whoever is awake and
    /// would be done in the middle of the coming one ends its step before it: they are
    /// due at `over.from`, so call [`turn`](Self::turn) for that first, or their step
    /// becomes longer than they asked for. Longer steps go on, so ticks of any lengths
    /// cost those nothing.
    pub fn follow(&mut self, ladder: Ladder) {
        if self.ladder == ladder {
            return;
        }
        self.ladder = ladder;
        let (now, ends) = (ladder.from(), ladder.from() + ladder.length(0));
        for i in 0..self.parts.len() {
            let finest = ladder.rung(self.finest);
            let part = &mut self.parts[i];
            part.rung = ladder.rung(part.wish).max(finest);
            if part.key.is_some() && !part.asleep {
                let (slot, last) = (
                    Slot {
                        index: i as u32,
                        born: part.born,
                    },
                    part.last,
                );
                if last >= now {
                    let end = part.end(ladder);
                    self.plan(slot, end);
                } else if part.due < ends {
                    self.plan(slot, last);
                }
            }
        }
    }
    /// A part whose state is known at `at`. It is awake. Parts come in the order
    /// of their keys, so the key should say what a part is, such as the place of
    /// a tile, and not when it was loaded.
    pub fn enter(&mut self, slot: Slot, key: K, step: Step, at: Time) {
        let i = slot.index as usize;
        if self.parts.len() <= i {
            self.parts.resize_with(i + 1, Part::default);
        }
        assert!(
            self.parts[i].key.is_none(),
            "{slot:?} is on the agenda already"
        );
        self.parts[i] = Part {
            born: slot.born,
            key: Some(key),
            last: at.0,
            was: at.0,
            ..Part::default()
        };
        self.awake += 1;
        self.pace(slot, step);
    }
    pub fn leave(&mut self, slot: Slot) {
        self.sleep(slot);
        if let Some(part) = self.part_mut(slot) {
            part.key = None;
        }
    }
    /// Something touches it at `at`. That ends its step or its sleep, and it is
    /// due at the next turn from then on.
    ///
    /// If you do this for a neighbour while you work out a turn, first ask for all
    /// the borders of those that are due, then call [`turn`](Self::turn) again for the
    /// same moment, and change the states only after that. Then each part goes to this
    /// moment as it was, and no border is booked twice or not at all.
    pub fn wake(&mut self, slot: Slot, at: Time) {
        let Some(part) = self.part_mut(slot) else {
            return;
        };
        if std::mem::take(&mut part.asleep) {
            part.slept = (at.0 - part.last).max(0);
            part.last = part.last.max(at.0);
            self.awake += 1;
        }
        self.plan(slot, at.0);
    }
    /// The length of the step that it is in. It grows only where the grid of the
    /// longer one begins. Shorter ones begin at once.
    pub fn pace(&mut self, slot: Slot, step: Step) {
        let ladder = self.ladder;
        let rung = ladder.rung(step).max(ladder.rung(self.finest));
        if let Some(part) = self.part_mut(slot) {
            (part.wish, part.rung) = (step, rung);
            let end = part.end(ladder);
            if !part.asleep {
                self.plan(slot, end);
            }
        }
    }
    /// Nothing moves in it from the end of its last step on. It takes no more
    /// turns until someone wakes it.
    pub fn sleep(&mut self, slot: Slot) {
        if let Some(part) = self.part_mut(slot) {
            part.due = NEVER;
            if !std::mem::replace(&mut part.asleep, true) {
                self.awake -= 1;
            }
        }
    }
    /// The same, until `when` at most.
    pub fn sleep_until(&mut self, slot: Slot, when: Time) {
        self.sleep(slot);
        self.plan(slot, when.0);
    }
    pub fn sleeps(&self, slot: Slot) -> bool {
        self.part(slot).is_some_and(|p| p.asleep)
    }
    /// How many are awake.
    pub fn awake(&self) -> usize {
        self.awake
    }

    /// Everyone whose time is over by `now`, by key. Each then begins its next
    /// step, unless you say otherwise.
    pub fn turn(&mut self, now: Time) -> Vec<Due> {
        self.turns += 1;
        let mut due = Vec::new();
        while let Some(day) = self.calendar.first_entry().filter(|d| *d.key() <= now.0) {
            let (when, list) = day.remove_entry();
            for (key, i) in list {
                let part = &mut self.parts[i as usize];
                if part.due != when || part.key != Some(key) {
                    continue;
                }
                if std::mem::take(&mut part.asleep) {
                    // Its alarm. It goes on from here.
                    part.slept = now.0 - part.last;
                    part.last = now.0;
                    self.awake += 1;
                }
                let over = Span {
                    from: Time(part.last),
                    to: now,
                };
                let slept = Time(std::mem::take(&mut part.slept)).seconds();
                (part.was, part.last, part.turn) = (part.last, now.0, self.turns);
                part.due = part.end(self.ladder);
                due.push((
                    key,
                    Due {
                        slot: Slot {
                            index: i,
                            born: part.born,
                        },
                        over,
                        slept,
                    },
                ));
            }
        }
        // Sorted lists make for little sorting the next time.
        due.sort_by_key(|d| d.0);
        // A few steps for thousands of parts.
        let mut again: Vec<(i64, Vec<(K, u32)>)> = vec![];
        for (key, d) in &due {
            let next = self.parts[d.slot.index as usize].due;
            let at = again.iter().position(|a| a.0 == next).unwrap_or_else(|| {
                again.push((next, vec![]));
                again.len() - 1
            });
            again[at].1.push((*key, d.slot.index));
        }
        for (when, list) in again {
            match self.calendar.entry(when) {
                Entry::Vacant(day) => drop(day.insert(list)),
                Entry::Occupied(day) => day.into_mut().extend(list),
            }
        }
        due.into_iter().map(|d| d.1).collect()
    }
    /// What is open between `me` and a neighbour that may be due, on its way or
    /// asleep. Ask right after the turn.
    pub fn border(&self, me: &Due, other: Slot) -> Border {
        let Some(o) = self.part(other) else {
            return Border {
                over: me.over,
                both: false,
            };
        };
        let both = o.last == me.over.to.0 && o.turn == self.turns;
        let last = if both { o.was } else { o.last };
        Border {
            over: Span {
                from: me.over.from.max(Time(last)).min(me.over.to),
                to: me.over.to,
            },
            both,
        }
    }
    /// When the next one is due.
    pub fn soonest(&mut self) -> Option<Time> {
        // Days on which nobody is due any more.
        let parts = &self.parts;
        let holds = |when: i64, e: &(K, u32)| {
            parts[e.1 as usize].due == when && parts[e.1 as usize].key == Some(e.0)
        };
        while let Some(day) = self
            .calendar
            .first_entry()
            .filter(|d| !d.get().iter().any(|e| holds(*d.key(), e)))
        {
            day.remove();
        }
        self.calendar.keys().next().map(|t| Time(*t))
    }
    /// What the system wants after its step to `now`.
    pub fn next(&mut self, now: Time) -> Next {
        // It is called for the time that ends when the next one is due.
        let rung = self.ladder.rung(self.finest);
        let begins = self.soonest().map_or(NEVER, |t| {
            self.ladder.grid(rung, t.0 - self.ladder.reach(rung))
        });
        if begins <= now.0 {
            Next::Again
        } else {
            Next::At(Time(begins))
        }
    }

    fn part(&self, slot: Slot) -> Option<&Part<K>> {
        self.parts
            .get(slot.index as usize)
            .filter(|p| p.born == slot.born && p.key.is_some())
    }
    fn part_mut(&mut self, slot: Slot) -> Option<&mut Part<K>> {
        self.parts
            .get_mut(slot.index as usize)
            .filter(|p| p.born == slot.born && p.key.is_some())
    }
    fn plan(&mut self, slot: Slot, when: i64) {
        let Some(part) = self.part_mut(slot) else {
            return;
        };
        if std::mem::replace(&mut part.due, when) != when {
            let entry = (part.key.expect("checked"), slot.index);
            self.calendar.entry(when).or_default().push(entry);
        }
    }
}
impl<K> Part<K> {
    /// When the step that began at `last` ends.
    fn end(&self, ladder: Ladder) -> i64 {
        ladder.end(self.rung, self.last)
    }
}
impl<K> Default for Part<K> {
    fn default() -> Self {
        Self {
            born: 0,
            key: None,
            wish: Step::new(0),
            rung: 0,
            last: 0,
            was: 0,
            due: NEVER,
            asleep: false,
            slept: 0,
            turn: 0,
        }
    }
}
impl<K: Keep + Default> Keep for Part<K> {
    fn keep(&mut self, tape: &mut Tape) {
        self.born.keep(tape);
        self.key.keep(tape);
        self.wish.keep(tape);
        self.rung.keep(tape);
        [
            &mut self.last,
            &mut self.was,
            &mut self.due,
            &mut self.slept,
        ]
        .into_iter()
        .for_each(|t| t.keep(tape));
        self.asleep.keep(tape);
        self.turn.keep(tape);
    }
}
impl<K: Keep + Default + Copy + Ord> Keep for Agenda<K> {
    fn keep(&mut self, tape: &mut Tape) {
        self.parts.keep(tape);
        self.finest.keep(tape);
        self.ladder.keep(tape);
        self.turns.keep(tape);
        if tape.plays() {
            self.calendar.clear();
            self.awake = 0;
            for (i, part) in self.parts.iter().enumerate() {
                let Some(key) = part.key else { continue };
                self.awake += usize::from(!part.asleep);
                if part.due != NEVER {
                    self.calendar
                        .entry(part.due)
                        .or_default()
                        .push((key, i as u32));
                }
            }
        }
    }
}
