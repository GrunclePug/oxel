//! Runs the systems of one place in a fixed order: when several are due at
//! the same moment the one with the longest step goes first, then the lower
//! rank, then the name. Two systems overlap only if they share nothing that
//! one of them changes, so neither threads nor the history of `add` matter.
use crate::types::*;
use crate::{
    Keep, Ladder, Step, TICK, Tape,
    params::{Params, Walk},
};
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Arc, Mutex, PoisonError, RwLock, RwLockReadGuard, TryLockError};

static NAMES: AtomicU64 = AtomicU64::new(1);

/// A system that panics leaves its ports half done but whole. Whoever catches
/// the panic can still look into them and go on.
fn whole<G>(lock: Result<G, PoisonError<G>>) -> G {
    lock.unwrap_or_else(PoisonError::into_inner)
}
/// What work returns, and the microseconds it took. A browser has no clock
/// here. There all costs are 0, so nothing overlaps.
fn timed<R>(work: impl FnOnce() -> R) -> (R, f64) {
    #[cfg(target_arch = "wasm32")]
    return (work(), 0.);
    #[cfg(not(target_arch = "wasm32"))]
    {
        let begin = std::time::Instant::now();
        let result = work();
        (result, begin.elapsed().as_secs_f64() * 1e6)
    }
}

/// A port without its type.
pub(crate) trait AnyPort: Send + Sync {
    fn label(&self) -> (&str, &'static str);
    fn revision(&self) -> u64;
    fn keep(&self, tape: &mut Tape);
    fn waits(&self) -> bool;
    fn swallow(&self, on: bool);
    fn lost(&self) -> Option<String>;
}
impl<T: Keep> AnyPort for Shared<T> {
    fn label(&self) -> (&str, &'static str) {
        (&self.name, self.unit)
    }
    fn revision(&self) -> u64 {
        self.revision.load(Relaxed)
    }
    fn keep(&self, tape: &mut Tape) {
        // A snapshot may be requested through a shared reference while a
        // caller still holds a read guard on this very thread.
        let Ok(mut value) = self.value.try_write() else {
            tape.refuse("a graph port is borrowed during a save or load");
            return;
        };
        value.keep(tape);
        if tape.plays {
            self.revision.fetch_add(1, Relaxed);
        }
    }
    fn waits(&self) -> bool {
        whole(self.value.write()).inbox().is_some_and(|i| i.waits())
    }
    fn swallow(&self, on: bool) {
        if let Some(inbox) = whole(self.value.write()).inbox() {
            inbox.swallow(on);
        }
    }
    fn lost(&self) -> Option<String> {
        whole(self.value.write()).inbox()?.lost()
    }
}
fn address(port: &Arc<dyn AnyPort>) -> usize {
    Arc::as_ptr(port).cast::<()>().addr()
}

/// What a sleeper listens to.
pub(crate) struct Sensed {
    pub port: Arc<dyn AnyPort>,
    pub seen: u64,
    /// None if any change by someone else counts.
    pub sense: Option<Box<dyn Sense>>,
}
pub(crate) trait Sense: Send {
    fn remember(&mut self);
    fn moved(&self) -> bool;
    fn keep(&mut self, tape: &mut Tape);
}
impl<T: Keep, K: Keep, P, E> Sense for (Arc<Shared<T>>, P, E, Option<K>)
where
    P: Fn(&T) -> K + Send,
    E: Fn(&K, &K) -> bool + Send,
{
    fn remember(&mut self) {
        self.3 = Some(self.1(&*whole(self.0.value.read())));
    }
    fn moved(&self) -> bool {
        self.3
            .as_ref()
            .is_none_or(|was| self.2(was, &self.1(&*whole(self.0.value.read()))))
    }
    fn keep(&mut self, tape: &mut Tape) {
        let mut some = self.3.is_some();
        some.keep(tape);
        if tape.plays && some {
            self.remember();
        }
        if let Some(was) = self.3.as_mut().filter(|_| some) {
            was.keep(tape);
        }
    }
}
impl Sensed {
    fn woken(&mut self) -> bool {
        let now = self.port.revision();
        if now == self.seen {
            return false;
        }
        self.seen = now;
        self.sense.as_ref().is_none_or(|s| s.moved())
    }
}

/// Names a system in its graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Node(u64);

struct Running {
    system: Box<dyn System>,
    /// When it next has a turn. Its state is computed up to there.
    next: i64,
    /// The span it is in the middle of, and the calls made for it.
    parts: Option<(Span, usize)>,
    /// The next step is no longer than that, in seconds.
    limit: Option<f64>,
    asleep: Option<i64>,
    /// When it wants to be woken even if nothing changes.
    alarm: Option<i64>,
    senses: Vec<Sensed>,
    steps: u64,
    /// Cost of a call in microseconds: usual, and the last one.
    cost: f64,
    last: f64,
    advance_us: Option<f64>,
}
impl Running {
    fn keep(&mut self, tape: &mut Tape) {
        self.next.keep(tape);
        self.parts.keep(tape);
        self.limit.keep(tape);
        self.asleep.keep(tape);
        self.alarm.keep(tape);
        self.steps.keep(tape);
        for s in &mut self.senses {
            let mut fresh = s.seen == s.port.revision();
            fresh.keep(tape);
            s.seen = if fresh {
                s.port.revision()
            } else {
                s.port.revision().wrapping_sub(1)
            };
            s.sense.iter_mut().for_each(|s| s.keep(tape));
        }
        self.system.keep(tape);
    }
}

struct Entry {
    id: u64,
    name: String,
    step: Step,
    /// Where that is on the ladder.
    rung: u8,
    rank: i32,
    wires: Vec<(Access, Arc<dyn AnyPort>)>,
    running: Mutex<Running>,
}
/// Holds the turn of a closure that borrows, see [`Graph::guest`].
struct Absent;
impl System for Absent {
    fn step(&mut self, _: &Io, _: Span) -> Next {
        Next::Sleep
    }
    fn keep(&mut self, _: &mut Tape) {}
}
struct Guest<'g>(Node, &'g mut dyn FnMut(&Io, Span));

/// What a drawing or a panel shows of one system.
#[derive(Clone, Debug)]
pub struct Info {
    pub node: Node,
    pub name: String,
    /// Seconds in its step.
    pub step: f64,
    pub steps: u64,
    /// Usual time of a call, and that of the last one.
    pub cost_us: f64,
    pub last_us: f64,
    /// Sum of the calls in the last advance, including a call that went
    /// to sleep. None if the system had no turn.
    pub advance_us: Option<f64>,
    pub asleep: bool,
    pub wires: Vec<(Access, String, &'static str)>,
}
/// Systems that depend on each other, and the ports that carry a value from
/// an earlier step, with the longest delay in seconds.
#[derive(Clone, Debug)]
pub struct Loop {
    pub systems: Vec<String>,
    pub late: Vec<(String, f64)>,
}
struct Plan {
    waits: Vec<usize>,
    then: Vec<Vec<usize>>,
    /// Each shares something with the one before it, so none overlap.
    chain: bool,
}

/// The systems and ports of one place. It shares nothing with other places,
/// so each can run on a thread of its own, wait, or catch up.
pub struct Graph {
    id: u64,
    entries: Vec<Entry>,
    ports: BTreeMap<String, Arc<dyn AnyPort>>,
    now: Time,
    ladder: Ladder,
    plans: HashMap<Vec<usize>, Arc<Plan>>,
    /// Below this sum of usual costs, in microseconds, a moment stays on the
    /// calling thread.
    pub alone_us: f64,
    pub serial: bool,
}

impl Graph {
    pub fn new(start: Time) -> Self {
        let id = NAMES.fetch_add(1, Relaxed);
        Self {
            id,
            entries: vec![],
            ports: BTreeMap::new(),
            now: start,
            ladder: Ladder::new(TICK, Time(0)),
            plans: HashMap::new(),
            alone_us: 60.,
            serial: false,
        }
    }
    pub fn now(&self) -> Time {
        self.now
    }
    pub fn ladder(&self) -> Ladder {
        self.ladder
    }
    /// From now on a tick has this many seconds. All systems take steps of the new
    /// ladder. One that is in the middle of a step ends that first, so no time is
    /// lost or done twice.
    pub fn set_tick(&mut self, seconds: f64) {
        let ladder = Ladder::new(seconds, self.now);
        if ladder.tick() != self.ladder.tick() {
            self.ladder = ladder;
            // Ticks of any lengths leave most systems in their places.
            if self.entries.iter().any(|e| e.rung != ladder.rung(e.step)) {
                self.sort();
            }
        }
    }
    /// The next moment, or this one, at which every step of the ladder has ended.
    /// Places on the same ladder meet there.
    pub fn beat(&self) -> Time {
        Time(self.ladder.grid(self.ladder.rung(Step::new(6)), self.now.0))
    }
    /// A value to share, under a name of its own.
    pub fn port<T: Keep>(
        &mut self,
        name: impl Into<String>,
        unit: &'static str,
        value: T,
    ) -> Port<T> {
        // Ports that neither a system nor anybody else holds are gone.
        self.ports.retain(|_, p| Arc::strong_count(p) > 1);
        let name = name.into();
        assert!(
            !self.ports.contains_key(&name),
            "there is a port `{name}` already"
        );
        let shared = Arc::new(Shared {
            name: name.clone(),
            unit,
            graph: self.id,
            revision: AtomicU64::new(0),
            value: RwLock::new(value),
        });
        self.ports.insert(name, shared.clone());
        Port(shared)
    }
    pub fn look<'p, T>(&'p self, port: &'p Port<T>) -> RwLockReadGuard<'p, T> {
        assert!(
            port.0.graph == self.id,
            "`{}` belongs to another graph",
            port.0.name
        );
        whole(port.0.value.read())
    }
    /// Change a value from outside: load a map, dig, move a thing to another place.
    pub fn edit<'p, T>(&'p mut self, port: &'p Port<T>) -> Writing<'p, T> {
        assert!(
            port.0.graph == self.id,
            "`{}` belongs to another graph",
            port.0.name
        );
        Writing(whole(port.0.value.write()), &port.0.revision)
    }
    /// Leads a walk past the parameters in a port. It wakes whoever reads the port if one of
    /// them turns, and nobody if somebody only looks.
    pub fn params<T: Params>(&mut self, port: &Port<T>, to: &mut Walk<'_>) {
        let was = to.turned();
        self.edit(port).0.params(to);
        if to.turned() != was {
            port.0.revision.fetch_add(1, Relaxed);
        }
    }

    /// Add a system under a name of its own. `build` declares what it opens.
    pub fn add<S: System + 'static>(
        &mut self,
        name: impl Into<String>,
        step: Step,
        build: impl FnOnce(&mut Wires) -> S,
    ) -> Node {
        let name = name.into();
        assert!(
            self.entries.iter().all(|e| e.name != name),
            "there is a system `{name}` already"
        );
        let id = NAMES.fetch_add(1, Relaxed);
        let mut wires = Wires {
            graph: self.id,
            system: id,
            rank: 0,
            list: vec![],
            senses: vec![],
        };
        let system = Box::new(build(&mut wires));
        let running = Running {
            system,
            next: self.now.0,
            parts: None,
            limit: None,
            asleep: None,
            alarm: None,
            senses: wires.senses,
            steps: 0,
            cost: 0.,
            last: 0.,
            advance_us: None,
        };
        self.entries.push(Entry {
            id,
            name,
            step,
            rung: 0,
            rank: wires.rank,
            wires: wires.list,
            running: Mutex::new(running),
        });
        self.sort();
        Node(id)
    }
    /// Keep a turn for a closure that borrows and comes with each tick, see
    /// [`advance_with`](Self::advance_with). The handles stay with the caller.
    pub fn guest<H>(
        &mut self,
        name: impl Into<String>,
        step: Step,
        wire: impl FnOnce(&mut Wires) -> H,
    ) -> (Node, H) {
        let mut handles = None;
        let node = self.add(name, step, |w| {
            handles = Some(wire(w));
            Absent
        });
        (node, handles.expect("`add` wires each system once"))
    }
    pub fn remove(&mut self, node: Node) -> Option<Box<dyn System>> {
        let at = self.entries.iter().position(|e| e.id == node.0)?;
        let gone = self.entries.remove(at);
        self.sort();
        Some(whole(gone.running.into_inner()).system)
    }
    /// Takes effect at the system's next turn. It reaches the grid of a longer
    /// step through shorter ones, so no time is lost or done twice.
    pub fn set_step(&mut self, node: Node, step: Step) {
        let entry = self.entries.iter_mut().find(|e| e.id == node.0);
        entry.expect("a system of this graph").step = step;
        self.sort();
    }
    fn sort(&mut self) {
        for e in &mut self.entries {
            e.rung = self.ladder.rung(e.step);
        }
        self.entries
            .sort_by(|a, b| (b.rung, a.rank, &a.name).cmp(&(a.rung, b.rank, &b.name)));
        self.plans.clear();
        // An inbox that nobody takes from becomes a sink.
        let taken: Vec<_> = self
            .entries
            .iter()
            .flat_map(|e| &e.wires)
            .filter(|w| w.0 == Access::Takes)
            .map(|w| address(&w.1))
            .collect();
        for (_, port) in self
            .entries
            .iter()
            .flat_map(|e| &e.wires)
            .filter(|w| w.0 == Access::Gives)
        {
            port.swallow(!taken.contains(&address(port)));
        }
    }

    /// Run one tick. Call it from a thread of rayon's pool: another one is put
    /// to sleep and woken for every moment that runs in parallel.
    pub fn advance(&mut self) {
        self.run(self.ladder.after(self.now, 1), None);
    }
    /// Run up to a moment. A place at rest gets there at once.
    pub fn advance_to(&mut self, moment: Time) {
        self.run(moment, None);
    }
    /// Run one tick with this closure as the guest. It stays on the calling
    /// thread while systems with independent ports can work beside it.
    pub fn advance_with(&mut self, guest: Node, run: &mut dyn FnMut(&Io, Span)) {
        assert!(
            self.entries.iter().any(|e| e.id == guest.0),
            "a system of this graph"
        );
        self.run(self.ladder.after(self.now, 1), Some(Guest(guest, run)));
    }
    fn run(&mut self, end: Time, mut guest: Option<Guest>) {
        for entry in &mut self.entries {
            whole(entry.running.get_mut()).advance_us = None;
        }
        let mut due = Vec::with_capacity(self.entries.len());
        while self.now < end {
            if guest.is_none() && self.rests() {
                let alarms = self
                    .entries
                    .iter_mut()
                    .filter_map(|e| whole(e.running.get_mut()).alarm);
                self.now = Time(alarms.min().unwrap_or(end.0)).max(self.now).min(end);
                for e in &mut self.entries {
                    let r = whole(e.running.get_mut());
                    if r.next < self.now.0 || r.alarm.is_some_and(|at| at <= self.now.0) {
                        let rings = r.alarm.is_some_and(|at| at <= self.now.0);
                        r.next = if rings {
                            self.now.0
                        } else {
                            self.ladder.grid(e.rung, self.now.0)
                        };
                    }
                }
                if self.now == end {
                    return;
                }
            }
            due.clear();
            let mut cost = 0.;
            for (i, e) in self.entries.iter_mut().enumerate() {
                let r = whole(e.running.get_mut());
                if r.next == self.now.0 {
                    due.push(i);
                    cost += if r.asleep.is_some() { 0. } else { r.cost };
                }
            }
            if self.serial || due.len() < 2 || cost < self.alone_us {
                for e in due.iter().map(|&i| &self.entries[i]) {
                    e.run(self.ladder, guest.as_mut().filter(|g| g.0.0 == e.id));
                }
            } else {
                let visit = guest
                    .as_mut()
                    .filter(|g| due.iter().any(|&i| self.entries[i].id == g.0.0));
                self.overlap(&due, visit);
            }
            let soonest = self
                .entries
                .iter_mut()
                .map(|e| whole(e.running.get_mut()).next)
                .min();
            self.now.0 = soonest.unwrap_or(end.0).min(end.0);
        }
    }
    /// Everybody sleeps and nothing has changed since.
    fn rests(&mut self) -> bool {
        let mut all = self.entries.iter_mut().map(|e| whole(e.running.get_mut()));
        all.all(|r| r.asleep.is_some() && r.senses.iter().all(|s| s.seen == s.port.revision()))
    }
    fn overlap(&mut self, due: &[usize], guest: Option<&mut Guest>) {
        let (entries, ladder) = (&self.entries, self.ladder);
        if !self.plans.contains_key(due) {
            let mut plan = Plan {
                waits: vec![0; due.len()],
                then: vec![Vec::new(); due.len()],
                chain: true,
            };
            for j in 0..due.len() {
                for i in 0..j {
                    if conflict(&entries[due[i]].wires, &entries[due[j]].wires) {
                        plan.waits[j] += 1;
                        plan.then[i].push(j);
                    } else if i + 1 == j {
                        plan.chain = false;
                    }
                }
            }
            self.plans.insert(due.to_vec(), Arc::new(plan));
        }
        let plan = self.plans[due].clone();
        if plan.chain {
            let mut guest = guest;
            return due.iter().for_each(|&i| {
                entries[i].run(
                    ladder,
                    guest.as_deref_mut().filter(|g| g.0.0 == entries[i].id),
                );
            });
        }
        let waits: Vec<_> = plan.waits.iter().map(|&n| AtomicUsize::new(n)).collect();
        struct All<'s>(
            &'s [Entry],
            &'s [usize],
            &'s Plan,
            &'s [AtomicUsize],
            Ladder,
        );
        fn go<'s>(s: &rayon::Scope<'s>, mut j: usize, all: &'s All<'s>) {
            loop {
                all.0[all.1[j]].run(all.4, None);
                let mut mine = None;
                for &k in &all.2.then[j] {
                    if all.3[k].fetch_sub(1, AcqRel) == 1
                        && let Some(other) = mine.replace(k)
                    {
                        s.spawn(move |s| go(s, other, all));
                    }
                }
                let Some(k) = mine else { return };
                j = k;
            }
        }
        struct Before<'b, 's> {
            side: &'b rayon::Scope<'s>,
            all: &'s All<'s>,
            needed: &'b [bool],
            guest: usize,
        }
        fn before<'b, 's>(scope: &rayon::Scope<'b>, mut j: usize, path: &'b Before<'b, 's>) {
            let all = path.all;
            loop {
                all.0[all.1[j]].run(all.4, None);
                let mut mine = None;
                for &k in &all.2.then[j] {
                    if all.3[k].fetch_sub(1, AcqRel) != 1 || k == path.guest {
                        continue;
                    }
                    if !path.needed[k] {
                        path.side.spawn(move |side| go(side, k, all));
                    } else if let Some(other) = mine.replace(k) {
                        scope.spawn(move |scope| before(scope, other, path));
                    }
                }
                let Some(k) = mine else { return };
                j = k;
            }
        }
        let all = All(entries, due, &plan, &waits, ladder);
        if let Some(guest) = guest {
            let at = due
                .iter()
                .position(|&i| entries[i].id == guest.0.0)
                .expect("the guest is due");
            let mut needed = vec![false; due.len()];
            needed[at] = true;
            for j in (0..at).rev() {
                needed[j] = plan.then[j].iter().any(|&k| needed[k]);
            }
            let all = &all;
            rayon::in_place_scope(|side| {
                for j in (0..due.len()).filter(|&j| !needed[j] && plan.waits[j] == 0) {
                    side.spawn(move |side| go(side, j, all));
                }
                let path = Before {
                    side,
                    all,
                    needed: &needed,
                    guest: at,
                };
                // The inner scope joins only the guest's prerequisites. Every
                // system starts from its own incoming edges in either scope.
                let mut roots = (0..at).filter(|&j| needed[j] && plan.waits[j] == 0);
                if let Some(first) = roots.next() {
                    let path = &path;
                    rayon::scope(|scope| {
                        for j in roots {
                            scope.spawn(move |scope| before(scope, j, path));
                        }
                        before(scope, first, path);
                    });
                }
                entries[due[at]].run(ladder, Some(guest));
                for &k in &plan.then[at] {
                    if waits[k].fetch_sub(1, AcqRel) == 1 {
                        side.spawn(move |side| go(side, k, all));
                    }
                }
            });
            return;
        }
        rayon::scope(|s| {
            for j in (0..due.len()).filter(|&j| plan.waits[j] == 0) {
                let all = &all;
                s.spawn(move |s| go(s, j, all));
            }
        });
    }

    /// Everything that is needed to go on with the same bits, or why something
    /// in it cannot be saved.
    pub fn save(&mut self) -> Result<Vec<u8>, String> {
        self.ports.retain(|_, p| Arc::strong_count(p) > 1);
        self.save_except(&[])
    }
    /// Save between ticks when an enclosing world owns some ports separately.
    /// Pass the same names to [`Self::load_except`]. Stand-ins in those ports
    /// are deliberately excluded, while system clocks and inboxes are kept.
    pub fn save_except(&self, separate: &[&str]) -> Result<Vec<u8>, String> {
        let mut tape = Tape::default();
        let ports: Vec<_> = self
            .ports
            .iter()
            .filter(|(_, p)| Arc::strong_count(p) > 1)
            .collect();
        (
            self.names(),
            ports.iter().map(|(n, _)| (*n).clone()).collect::<Vec<_>>(),
        )
            .keep(&mut tape);
        let (mut now, mut ladder) = (self.now, self.ladder);
        now.0.keep(&mut tape);
        ladder.keep(&mut tape);
        for (name, port) in ports {
            if !separate.contains(&name.as_str()) {
                port.keep(&mut tape);
            }
        }
        let mut sorted: Vec<_> = self.entries.iter().collect();
        sorted.sort_unstable_by(|a, b| a.name.cmp(&b.name));
        for entry in sorted {
            let mut step = entry.step;
            step.keep(&mut tape);
            whole(entry.running.lock()).keep(&mut tape);
        }
        match tape.refused {
            Some(why) => Err(why.into()),
            None => Ok(tape.bytes),
        }
    }
    /// Go on from a save. The graph must have the same systems and ports, in
    /// whatever order they were added. After an error the place is unusable.
    pub fn load(&mut self, save: &[u8]) -> Result<(), String> {
        self.load_except(save, &[])
    }
    /// Resume a [`Self::save_except`] snapshot in the same graph. As with
    /// [`Self::load`], discard the graph on failure.
    pub fn load_except(&mut self, save: &[u8], separate: &[&str]) -> Result<(), String> {
        let mut tape = Tape {
            bytes: save.to_vec(),
            plays: true,
            ..Tape::default()
        };
        self.ports.retain(|_, p| Arc::strong_count(p) > 1);
        let mine = (self.names(), self.ports.keys().cloned().collect::<Vec<_>>());
        let mut saved = mine.clone();
        saved.keep(&mut tape);
        if saved != mine {
            let differ = |a: &[String], b: &[String]| {
                a.iter()
                    .filter(|n| !b.contains(n))
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let (all, own) = ([saved.0, saved.1].concat(), [mine.0, mine.1].concat());
            return Err(format!(
                "only in the save: {}; only in the graph: {}",
                differ(&all, &own),
                differ(&own, &all)
            ));
        }
        self.now.0.keep(&mut tape);
        self.ladder.keep(&mut tape);
        for (name, port) in &self.ports {
            if !separate.contains(&name.as_str()) {
                port.keep(&mut tape);
            }
        }
        let mut sorted: Vec<_> = self.entries.iter_mut().collect();
        sorted.sort_unstable_by(|a, b| a.name.cmp(&b.name));
        for entry in sorted {
            entry.step.keep(&mut tape);
            whole(entry.running.get_mut()).keep(&mut tape);
        }
        self.sort();
        if let Some(why) = tape.refused {
            return Err(why.into());
        }
        if tape.torn || tape.at != save.len() {
            Err("the save is damaged".into())
        } else {
            Ok(())
        }
    }
    fn names(&self) -> Vec<String> {
        let mut names: Vec<_> = self.entries.iter().map(|e| e.name.clone()).collect();
        names.sort();
        names
    }
    pub fn systems(&self) -> Vec<Info> {
        let one = |e: &Entry| {
            let r = whole(e.running.lock());
            let wires = e
                .wires
                .iter()
                .map(|(a, p)| (*a, p.label().0.to_owned(), p.label().1))
                .collect();
            Info {
                node: Node(e.id),
                name: e.name.clone(),
                step: self.seconds(e),
                steps: r.steps,
                cost_us: r.cost,
                last_us: r.last,
                advance_us: r.advance_us,
                asleep: r.asleep.is_some(),
                wires,
            }
        };
        self.entries.iter().map(one).collect()
    }
    fn seconds(&self, e: &Entry) -> f64 {
        Time(self.ladder.reach(e.rung)).seconds()
    }
    /// Who hands what to whom: giver, taker, port.
    fn edges(&self) -> Vec<(usize, usize, String)> {
        let mut out = Vec::new();
        for (i, a) in self.entries.iter().enumerate() {
            for (j, b) in self.entries.iter().enumerate().filter(|&(j, _)| j != i) {
                for (_, port) in a
                    .wires
                    .iter()
                    .filter(|w| matches!(w.0, Access::Writes | Access::Gives))
                {
                    if b.wires.iter().any(|w| {
                        matches!(w.0, Access::Reads | Access::Takes)
                            && address(&w.1) == address(port)
                    }) {
                        out.push((i, j, port.label().0.to_owned()));
                    }
                }
            }
        }
        out
    }
    pub fn loops(&self) -> Vec<Loop> {
        let (n, edges) = (self.entries.len(), self.edges());
        let mut reach = vec![vec![false; n]; n];
        edges.iter().for_each(|e| reach[e.0][e.1] = true);
        for k in 0..n {
            for i in 0..n {
                if reach[i][k] {
                    let row = reach[k].clone();
                    reach[i].iter_mut().zip(row).for_each(|(a, b)| *a |= b);
                }
            }
        }
        let mut seen = vec![false; n];
        let mut out = Vec::new();
        for i in 0..n {
            let ring: Vec<_> = (0..n).filter(|&j| reach[i][j] && reach[j][i]).collect();
            if seen[i] || ring.len() < 2 {
                continue;
            }
            ring.iter().for_each(|&j| seen[j] = true);
            let late = edges
                .iter()
                .filter(|e| e.0 > e.1 && ring.contains(&e.0) && ring.contains(&e.1));
            let mut late: Vec<_> = late
                .map(|e| (e.2.clone(), self.seconds(&self.entries[e.1])))
                .collect();
            // The longest wait of each port.
            late.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)));
            late.dedup_by(|a, b| a.0 == b.0);
            out.push(Loop {
                systems: ring.iter().map(|&j| self.entries[j].name.clone()).collect(),
                late,
            });
        }
        out
    }
    /// What nobody takes, gives or writes, and every amount that got lost.
    pub fn check(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (name, port) in &self.ports {
            let uses = |a: Access| {
                self.entries
                    .iter()
                    .flat_map(|e| &e.wires)
                    .any(|w| w.0 == a && address(&w.1) == address(port))
            };
            let lost = port.lost().map_or(String::new(), |l| {
                format!(", lost so far: {l} {}", port.label().1)
            });
            if uses(Access::Gives) && !uses(Access::Takes) {
                out.push(format!("{name}: given and never taken{lost}"));
            } else if !lost.is_empty() {
                out.push(format!("{name}: given to things that had left{lost}"));
            }
            if uses(Access::Takes) && !uses(Access::Gives) {
                out.push(format!("{name}: taken and never given"));
            }
            if uses(Access::Reads) && !uses(Access::Writes) && !uses(Access::Gives) {
                out.push(format!("{name}: read and never written"));
            }
        }
        out
    }
    /// The graph in the language of Graphviz.
    pub fn dot(&self) -> String {
        let mut out = "digraph { rankdir=LR; node [shape=box, fontname=sans];\n".to_owned();
        for e in &self.entries {
            let _ = writeln!(
                out,
                "  \"{}\" [label=\"{}\\n{:.4} Hz\"];",
                e.name,
                e.name,
                1. / self.seconds(e)
            );
        }
        for (a, b, port) in self.edges() {
            let style = if a > b { ", style=dashed" } else { "" };
            let _ = writeln!(
                out,
                "  \"{}\" -> \"{}\" [label=\"{port}\"{style}];",
                self.entries[a].name, self.entries[b].name
            );
        }
        out + "}\n"
    }
}

fn conflict(a: &[(Access, Arc<dyn AnyPort>)], b: &[(Access, Arc<dyn AnyPort>)]) -> bool {
    a.iter().any(|(p, s)| {
        b.iter()
            .any(|(q, t)| address(s) == address(t) && !(*p == Access::Reads && *q == Access::Reads))
    })
}
impl Entry {
    fn run(&self, ladder: Ladder, guest: Option<&mut Guest>) {
        let r = &mut *match self.running.try_lock() {
            Ok(running) => running,
            Err(TryLockError::Poisoned(broken)) => broken.into_inner(),
            Err(TryLockError::WouldBlock) => panic!("`{}` runs twice at once", self.name),
        };
        let (over, part) = r.parts.unwrap_or_else(|| {
            let rung = r.limit.take().map_or(self.rung, |most| {
                ladder.rung(Step::within(most)).min(self.rung)
            });
            (
                Span {
                    from: Time(r.next),
                    to: Time(ladder.end(rung, r.next)),
                },
                0,
            )
        });
        let rings = r.alarm.is_some_and(|at| at <= r.next);
        if r.asleep.is_some()
            && !rings
            && guest.is_none()
            && !r.senses.iter_mut().any(Sensed::woken)
        {
            r.next = r.alarm.map_or(over.to.0, |at| at.min(over.to.0));
            return;
        }
        r.alarm = None;
        let slept = r
            .asleep
            .take()
            .map_or(0., |since| Time(over.from.0 - since).seconds());
        let tick = ladder.length(0);
        let parts = part + ((over.to.0 - r.next) / tick).max(1) as usize;
        let io = Io {
            system: self.id,
            slept,
            part,
            parts,
            ladder,
            here: PhantomData,
        };
        let (next, took) = timed(|| match guest {
            Some(g) => {
                (g.1)(&io, over);
                Next::Again
            }
            None => r.system.step(&io, over),
        });
        if next == Next::More {
            assert!(
                part + 1 < parts,
                "`{}` wants more than the {parts} calls of its step",
                self.name
            );
            r.parts = Some((over, part + 1));
            r.next += tick;
        } else {
            r.parts = None;
            r.next = over.to.0;
        }
        // Whoever gives to a sleeper wakes it. What waits already keeps it up.
        let sleeps = match next {
            Next::Sleep => !self
                .wires
                .iter()
                .any(|w| w.0 == Access::Takes && w.1.waits()),
            Next::At(when) => when > over.to,
            _ => false,
        };
        if let (true, Next::At(when)) = (sleeps, next) {
            let never = i64::MAX - 2 * ladder.reach(self.rung);
            // One with steps of several ticks right then. Its grid begins anew with every
            // change of the tick, so on that it would come much too late.
            let long = self.rung > ladder.rung(Step::new(0));
            r.alarm = (when.0 < never).then(|| {
                if long {
                    when.0
                } else {
                    ladder.grid(self.rung, when.0)
                }
            });
        }
        if sleeps {
            r.asleep = Some(over.to.0);
            for s in &mut r.senses {
                s.seen = s.port.revision();
                s.sense.iter_mut().for_each(|s| s.remember());
            }
        }
        if let Next::Within(most) = next {
            r.limit = Some(most.max(TICK / 64.));
        }
        r.steps += u64::from(next != Next::More);
        r.last = took;
        *r.advance_us.get_or_insert(0.) += took;
        r.cost += (took - r.cost)
            / if r.steps < 8 {
                r.steps.max(1) as f64
            } else {
                8.
            };
    }
}
