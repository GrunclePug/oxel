//! Runs a simulation on its own thread and hands whoever draws it smooth
//! moments between its ticks.
//!
//! A slow tick then never delays a frame, and motion is even on any display.
//! You describe your game as a [`Simulation`], [`Live`] steps it 60 times per
//! second or by the time that has passed, see [`Rate`], and each frame asks [`Live::frame`] for what to draw:
//!
//! ```no_run
//! use oxel_systems::{Graph, Io, Next, Port, Span, Step, TICK, Time};
//! use oxel_systems::clock::{Live, Mark, Simulation};
//!
//! struct Swing { place: Graph, angle: Port<f64> }
//! impl Simulation for Swing {
//!     type Command = f64;
//!     type State = f64;
//!     type Picture = (); // All there is to show is in the state.
//!     fn command(&mut self, angle: f64) { *self.place.edit(&self.angle) = angle; }
//!     fn step(&mut self, dt: f64) -> bool { self.place.set_tick(dt); self.place.advance(); true }
//!     fn state(&mut self) -> f64 { *self.place.look(&self.angle) }
//!     fn view(&self) -> Mark { Mark { time: self.place.now().seconds(), run: [0; 2] } }
//! }
//!
//! let mut place = Graph::new(Time(0));
//! let angle = place.port("angle", "rad", 0.3_f64);
//! place.add("pendulum", Step::new(-2), |w| {
//!     let (angle, mut speed) = (w.writes(&angle), 0.);
//!     move |io: &Io, over: Span| {
//!         let mut angle = io.write(&angle);
//!         speed -= 9.81 * angle.sin() * over.dt();
//!         *angle += speed * over.dt();
//!         Next::Again
//!     }
//! });
//! let mut live = Live::start(Swing { place, angle }, || {});
//! loop {
//!     let frame = live.frame();
//!     let [before, after] = frame.states;
//!     println!("{}", before + (after - before) * frame.blend);
//! }
//! ```
//!
//! What is too large to copy for every tick is a [`Picture`]. A second thread
//! finishes it. On a busy machine the simulation is already on its next tick
//! meanwhile, so the game only slows down once one of the two alone takes
//! longer than a tick.
//!
//! The simulation waits while nobody asks for frames, for example behind a
//! hidden window, and goes on from there. Dropping [`Live`] ends both threads.
//! A server or a test that wants no thread advances its graph itself.
mod schedule;

pub use schedule::SlowMotion;
use schedule::{Playhead, Schedule};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Condvar, Mutex,
        mpsc::{Receiver, Sender, SyncSender, TryRecvError, channel, sync_channel},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// Seconds of ticks that may wait for a frame before the simulation does.
const AHEAD: f64 = 0.1;
/// Seconds of already-received poses that may be queued ahead of playback.
const BUFFERED: f64 = 0.25;

/// How much of the world is in a tick.
///
/// The laws give the same with any, up to what a rig can tell. The last
/// digits differ, so two runs only end alike if they had the same ticks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rate {
    /// So many a second on any machine. One that is too slow for them shows slow motion.
    /// For tests and replays, and for players who share a world.
    Fixed(f64),
    /// Each covers the real time since the one before began. They follow each other
    /// as fast as the machine can and the display shows them, but none is shorter
    /// or longer than this many seconds. Only a machine that needs more than the
    /// longest one for it shows slow motion.
    Real { shortest: f64, longest: f64 },
}
impl Default for Rate {
    fn default() -> Self {
        Self::Fixed(60.)
    }
}
impl Rate {
    /// Seconds in the first tick.
    fn tick(self) -> f64 {
        match self {
            Self::Fixed(rate) => 1. / rate,
            Self::Real { longest, .. } => longest,
        }
    }
}

/// Your world and whatever acts on it. It lives on the simulation thread.
pub trait Simulation: Send + 'static {
    /// What the game tells the simulation. All of them arrive, in order.
    type Command: Send + 'static;
    /// What frames need to know of a tick, small enough to copy, such as a
    /// pose or events for sounds.
    type State: Clone + Send + 'static;
    /// What else they show, such as the ground. `()` for nothing.
    type Picture: Picture;

    /// Take one command, right before the next tick.
    fn command(&mut self, command: Self::Command);
    /// Advance by `dt` seconds, one tick of the [`Rate`]. Return false when time stood still, as in a
    /// pause. This runs on in a pause, so that commands and views still count.
    fn step(&mut self, dt: f64) -> bool;
    /// Called once after every step.
    fn state(&mut self) -> Self::State;
    /// What the picture of this tick is made from. Called once after that.
    fn view(&self) -> <Self::Picture as Picture>::View<'_>;
    /// Both at once: [`Self::state`], and `take` of [`Self::view`]. The next step waits for
    /// this. Who has more to read of a finished step can do that while `take` runs.
    fn read<R: Send>(
        &mut self,
        take: impl FnOnce(<Self::Picture as Picture>::View<'_>) -> R + Send,
    ) -> (Self::State, R) {
        let state = self.state();
        (state, take(self.view()))
    }
}

/// What frames show and is too large to copy for every tick. It reaches them in
/// patches. Each passes through three hands, so that neither a tick nor a frame
/// waits for the slow part, and then goes back to be filled again.
pub trait Picture: 'static {
    /// What the simulation lets see of itself between two ticks.
    type View<'a>;
    type Patch: Default + Send + 'static;
    /// What the thread of the simulation remembers of the patches it has sent.
    type Sent: Default + Send + 'static;
    /// What it takes to make them. There is one, and it goes back and forth between
    /// that thread and the one that finishes them, so that neither copies it.
    type Draft: Default + Send + 'static;

    /// Note what the last tick has changed. The next tick waits for this.
    fn take(
        sent: &mut Self::Sent,
        draft: &mut Self::Draft,
        view: Self::View<'_>,
        patch: &mut Self::Patch,
    ) -> Mark;
    /// The slow part, beside the next tick.
    fn finish(draft: &mut Self::Draft, patch: &mut Self::Patch);
    /// The picture of the first tick, from a patch that holds all of it.
    fn new(first: Self::Patch) -> Self;
    /// Go on by the ticks that a frame has reached, oldest first. `jumped` as
    /// in [`Frame::jumped`].
    fn apply(&mut self, due: &mut [Self::Patch], jumped: bool);
    /// Sample the same interval as the two states, even on a second draw of one tick.
    fn sample(&mut self, _blend: f64) {}
}
impl Picture for () {
    type View<'a> = Mark;
    type Patch = ();
    type Sent = ();
    type Draft = ();
    fn take((): &mut (), (): &mut (), mark: Mark, (): &mut ()) -> Mark {
        mark
    }
    fn finish((): &mut (), (): &mut ()) {}
    fn new((): ()) {}
    fn apply(&mut self, _: &mut [()], _: bool) {}
}

/// Where a tick stands.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mark {
    /// Simulated time, in seconds.
    pub time: f64,
    /// Other numbers than in the tick before mean that things did not move here
    /// but were put here. Nothing is shown on the way between the two.
    pub run: [u64; 2],
}

/// How well the simulation keeps up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pace {
    /// Simulated seconds per real second, over the last one. Below 1 the game
    /// runs in slow motion. Time that a new place took, see [`Mark::run`], does
    /// not count.
    pub rate: f64,
    /// Time spent in [`Simulation::step`], in milliseconds.
    pub step_ms: f64,
    /// Time that the tick then waited for the picture of the one before, in
    /// milliseconds. Much of it means that the picture holds the game up.
    pub wait_ms: f64,
    /// Time that it then took to read what frames will see, in milliseconds. The next
    /// tick starts after this.
    pub look_ms: f64,
    /// Time from the start of the tick until its picture was ready, in
    /// milliseconds. The next tick may have started before that.
    pub tick_ms: f64,
    /// Seconds by which the tick finished after its usual slot.
    pub late_s: f64,
    /// Ticks in a second of the world, by the length of this one.
    pub ticks: f64,
}

/// A moment to draw.
pub struct Frame<'a, S: Simulation> {
    /// The picture at the newest shown tick.
    pub picture: &'a S::Picture,
    /// States of the ticks on both sides of this moment.
    pub states: [&'a S::State; 2],
    /// This moment's place between `states`, from 0 to 1.
    pub blend: f64,
    /// Seconds of simulated time by which this moment trails the newest
    /// shown tick, from 0 to the length of that tick.
    pub lag_s: f64,
    /// Simulated time of this moment, in seconds.
    pub time: f64,
    /// Simulated time since the previous frame. Zero in a pause.
    pub elapsed: f64,
    /// Things were put here and did not move here, see [`Mark::run`]. True in
    /// the first frame that shows it.
    pub jumped: bool,
    /// States of the ticks since the previous frame, oldest first.
    pub passed: &'a [S::State],
    pub pace: Pace,
}

/// Seconds since the start, as fast as somebody wants them to pass.
struct Watch {
    /// What it said when it was set to its speed.
    set: Mutex<(Instant, f64, f64)>,
    turned: Condvar,
}
impl Watch {
    fn start() -> Self {
        Self {
            set: Mutex::new((Instant::now(), 0., 1.)),
            turned: Condvar::new(),
        }
    }
    fn read(&self) -> (f64, f64) {
        Self::says(&self.set.lock().expect("nobody panics with it"))
    }
    fn read_at(&self, at: Instant) -> (f64, f64) {
        Self::says_at(&self.set.lock().expect("nobody panics with it"), at)
    }
    fn says(&(then, seconds, speed): &(Instant, f64, f64)) -> (f64, f64) {
        (seconds + speed * then.elapsed().as_secs_f64(), speed)
    }
    fn says_at(&(then, seconds, speed): &(Instant, f64, f64), at: Instant) -> (f64, f64) {
        let dt = if at >= then {
            (at - then).as_secs_f64()
        } else {
            -(then - at).as_secs_f64()
        };
        (seconds + speed * dt, speed)
    }
    fn now(&self) -> f64 {
        self.read().0
    }
    fn set_speed(&self, speed: f64) {
        let mut set = self.set.lock().expect("nobody panics with it");
        *set = (Instant::now(), Self::says(&set).0, speed);
        self.turned.notify_all();
    }
    /// Until so many of its seconds have passed, also if its speed changes meanwhile.
    fn sleep(&self, seconds: f64) {
        let mut set = self.set.lock().expect("nobody panics with it");
        let end = Self::says(&set).0 + seconds;
        loop {
            let (now, speed) = Self::says(&set);
            if now >= end {
                return;
            }
            let left = Duration::from_secs_f64((end - now) / speed);
            let woken = self.turned.wait_timeout(set, left);
            set = woken.expect("nobody panics with it").0;
        }
    }
}

/// A tick that has happened, but for its patch.
struct Tick<A> {
    /// When it was due and how long after the one before, in seconds since
    /// the start of the thread.
    stamp: f64,
    gap: f64,
    ready: f64,
    /// Seconds of the world in it.
    length: f64,
    /// The length of every published tick up to and including this one.
    motion: f64,
    moved: bool,
    mark: Mark,
    state: A,
    pace: Pace,
}
type Patch<S> = <<S as Simulation>::Picture as Picture>::Patch;
type Sent<S> = <<S as Simulation>::Picture as Picture>::Sent;
type Draft<S> = <<S as Simulation>::Picture as Picture>::Draft;
type Parcel<S> = (Tick<<S as Simulation>::State>, Patch<S>);

fn take<S: Simulation>(
    simulation: &mut S,
    sent: &mut Sent<S>,
    draft: &mut Draft<S>,
    mut patch: Patch<S>,
) -> Parcel<S> {
    let (state, mark) = simulation.read(|view| S::Picture::take(sent, draft, view, &mut patch));
    let pace = Pace {
        rate: 1.,
        step_ms: 0.,
        wait_ms: 0.,
        look_ms: 0.,
        tick_ms: 0.,
        late_s: 0.,
        ticks: 0.,
    };
    let tick = Tick {
        stamp: 0.,
        gap: 1.,
        ready: 0.,
        length: 0.,
        motion: 0.,
        moved: true,
        mark,
        state,
        pace,
    };
    (tick, patch)
}

/// The simulation thread, seen from the thread that draws.
pub struct Live<S: Simulation> {
    commands: Sender<S::Command>,
    ticks: Option<Receiver<Parcel<S>>>,
    /// Lets the simulation go on when the display can buffer more poses.
    room: Option<Sender<f64>>,
    /// Arrived tick time for which the simulation has not yet been given room.
    pending_room: f64,
    /// And the usual seconds between two frames.
    rate: Arc<Mutex<(Rate, f64)>>,
    spare: Sender<Patch<S>>,
    thread: Option<JoinHandle<()>>,
    watch: Arc<Watch>,
    playhead: Playhead,
    /// Arrived ticks that are still ahead of the shown moment.
    ahead: VecDeque<Parcel<S>>,
    latest: Tick<S::State>,
    earlier: S::State,
    passed: Vec<S::State>,
    due: Vec<Patch<S>>,
    picture: S::Picture,
    time: f64,
}

impl<S: Simulation> Live<S> {
    /// Start the threads. `setup` runs on that of the simulation first, for
    /// example to pin it to a processor core.
    ///
    /// # Panics
    /// If the system cannot start a thread.
    pub fn start(mut simulation: S, setup: impl FnOnce() + Send + 'static) -> Self {
        let mut sent = Sent::<S>::default();
        let mut draft = Draft::<S>::default();
        let (first, mut patch) = take(
            &mut simulation,
            &mut sent,
            &mut draft,
            Patch::<S>::default(),
        );
        S::Picture::finish(&mut draft, &mut patch);
        let (commands, inbox) = channel();
        let (outbox, ticks) = channel();
        let (spare, returned) = channel();
        // The draft waits in one of them, or somebody works on it.
        let (parcels, taken) = sync_channel(1);
        let (done, finished) = sync_channel(1);
        let (room, vacancy) = channel();
        // The first patch is finished.
        let _ = done.send(draft);
        let watch = Arc::new(Watch::start());
        let clock = watch.clone();
        let painter = thread::Builder::new()
            .name("ground-picture".into())
            .spawn(move || finish::<S>(&clock, &taken, &done, &outbox))
            .expect("the system refused a thread for the picture");
        let clock = watch.clone();
        let rate = Arc::new(Mutex::new((Rate::default(), 0.)));
        let wanted = rate.clone();
        let thread = thread::Builder::new()
            .name("ground-tick".into())
            .spawn(move || {
                setup();
                let doors = Doors {
                    inbox,
                    vacancy,
                    finished,
                    returned,
                    parcels,
                };
                run(simulation, sent, &clock, &wanted, doors);
                if let Err(panic) = painter.join() {
                    std::panic::resume_unwind(panic);
                }
            })
            .expect("the system refused a simulation thread");
        Self {
            commands,
            ticks: Some(ticks),
            room: Some(room),
            pending_room: 0.,
            rate,
            spare,
            thread: Some(thread),
            watch,
            playhead: Playhead::new(0., 0., Rate::default().tick()),
            ahead: VecDeque::new(),
            earlier: first.state.clone(),
            passed: Vec::new(),
            due: Vec::new(),
            picture: S::Picture::new(patch),
            time: first.mark.time,
            latest: first,
        }
    }

    /// Tell the simulation something. It arrives before the next tick.
    pub fn send(&self, command: S::Command) {
        // Only a panic ends the thread early. The next frame reports it.
        let _ = self.commands.send(command);
    }

    /// For sending commands from elsewhere, or while a [`Frame`] is in use.
    pub fn sender(&self) -> Sender<S::Command> {
        self.commands.clone()
    }

    /// Show the game in slow motion, at this share of real time. Ticks of
    /// a [`Rate::Fixed`] stay the same and only come later, so the same things happen. What
    /// [`Pace`] says is in the time of this clock too.
    ///
    /// # Panics
    /// If `speed` is not above 0 and at most 1.
    pub fn set_speed(&self, speed: f64) {
        assert!(speed > 0. && speed <= 1., "{speed} is no slow motion");
        if self.watch.read().1 != speed {
            self.watch.set_speed(speed);
        }
    }

    /// From the next tick on. It is [`Rate::Fixed`] at 60 unless you change it.
    ///
    /// # Panics
    /// If a tick would have no length, or the shortest one is longer than the longest.
    pub fn set_rate(&self, rate: Rate) {
        let shortest = if let Rate::Real { shortest, .. } = rate {
            shortest
        } else {
            rate.tick()
        };
        assert!(
            shortest > 0. && shortest <= rate.tick() && rate.tick().is_finite(),
            "no world has {rate:?}"
        );
        self.rate.lock().expect("nobody panics with it").0 = rate;
    }

    /// Reserve interpolation room in real seconds so a single late step does not
    /// exhaust poses. Both values are scaled by clock speed in slow motion.
    pub fn set_reserve(&mut self, floor_s: f64, headroom_s: f64) {
        self.playhead.set_reserve(floor_s, headroom_s);
    }

    /// How the picture stays even while the machine is too slow. It counts from the next frame on.
    pub fn slow_motion(&mut self) -> &mut SlowMotion {
        &mut self.playhead.even
    }

    /// The moment to draw now. Call it once per frame. It never waits for a
    /// tick.
    ///
    /// # Panics
    /// If the simulation panicked.
    pub fn frame(&mut self) -> Frame<'_, S> {
        self.frame_at(Instant::now())
    }

    /// Sample at the window's frame boundary so variable interface, input, or
    /// patch work does not shift the time represented by this pose.
    ///
    /// # Panics
    /// If the simulation panicked.
    pub fn frame_at(&mut self, boundary: Instant) -> Frame<'_, S> {
        let (now, speed) = self.watch.read_at(boundary);
        self.playhead.set_speed(speed, now);
        self.receive();
        self.show(now)
    }

    fn receive(&mut self) {
        let ticks = self.ticks.as_ref().expect("taken only by drop");
        loop {
            match ticks.try_recv() {
                Ok(mut parcel) => {
                    let before = self.ahead.back().map_or(&self.latest, |p| &p.0);
                    let tick = &mut parcel.0;
                    tick.motion = before.motion + tick.length;
                    self.pending_room += tick.length;
                    self.playhead
                        .arrived(tick.stamp, tick.gap, tick.ready, tick.length);
                    self.ahead.push_back(parcel);
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    // The producer may be waiting for room when the painter exits.
                    self.room = None;
                    let end = self.thread.take().map(JoinHandle::join);
                    match end {
                        Some(Err(panic)) => std::panic::resume_unwind(panic),
                        _ => panic!("the simulation thread has ended"),
                    }
                }
            }
        }
    }

    fn make_room(&mut self) {
        let buffered = self
            .ahead
            .back()
            .map_or(0., |p| p.0.motion - self.latest.motion);
        let credited = buffered - self.pending_room;
        let credit = self.pending_room.min((BUFFERED - credited).max(0.));
        if credit > 0. {
            self.pending_room -= credit;
            let _ = self.room.as_ref().expect("taken only by drop").send(credit);
        }
    }

    fn show(&mut self, now: f64) -> Frame<'_, S> {
        let newest = self.ahead.back().map_or(&self.latest, |p| &p.0);
        let shown = self
            .playhead
            .sample(now, newest.stamp, newest.motion, newest.pace.rate);
        self.rate.lock().expect("nobody panics with it").1 = self.playhead.frame;
        self.passed.clear();
        let run = self.latest.mark.run;
        while !self.ahead.is_empty() && shown > self.latest.motion {
            let (tick, patch) = self.ahead.pop_front().expect("checked front");
            self.passed.push(tick.state.clone());
            self.due.push(patch);
            self.earlier = std::mem::replace(&mut self.latest, tick).state;
        }
        self.make_room();
        let tick = &mut self.latest;
        let jumped = run != tick.mark.run;
        if jumped {
            tick.moved = false;
            self.earlier = tick.state.clone();
        }
        if !self.due.is_empty() {
            self.picture.apply(&mut self.due, jumped);
        }
        for patch in self.due.drain(..) {
            let _ = self.spare.send(patch);
        }
        let blend = if jumped || !tick.moved || tick.length == 0. {
            1.
        } else {
            ((shown - tick.motion) / tick.length + 1.).clamp(0., 1.)
        };
        self.picture.sample(blend);
        let lag_s = if tick.moved {
            tick.length * (1. - blend)
        } else {
            0.
        };
        let time = tick.mark.time - lag_s;
        let before = std::mem::replace(&mut self.time, time);
        Frame {
            picture: &self.picture,
            states: [&self.earlier, &tick.state],
            blend,
            lag_s,
            time,
            elapsed: if jumped { 0. } else { (time - before).max(0.) },
            jumped,
            passed: &self.passed,
            pace: tick.pace,
        }
    }
}

impl<S: Simulation> Drop for Live<S> {
    fn drop(&mut self) {
        // Both threads find nobody left, wherever they wait.
        (self.ticks, self.room) = (None, None);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// What the thread of the simulation hears and tells.
struct Doors<S: Simulation> {
    inbox: Receiver<S::Command>,
    vacancy: Receiver<f64>,
    /// The draft, once another patch is finished.
    finished: Receiver<Draft<S>>,
    returned: Receiver<Patch<S>>,
    /// With each tick, when it started.
    parcels: SyncSender<(Parcel<S>, Draft<S>, f64)>,
}

/// Steps the simulation, never more than one tick ahead of its picture. It ends
/// once either side of a door is gone.
fn run<S: Simulation>(
    mut simulation: S,
    mut sent: Sent<S>,
    watch: &Watch,
    rate: &Mutex<(Rate, f64)>,
    doors: Doors<S>,
) {
    let clock = || watch.now();
    let wanted = || *rate.lock().expect("nobody panics with it");
    let mut schedule = Schedule::new(clock(), wanted().0);
    // Seconds of ticks that no frame has asked for yet.
    let mut ahead = 0.;
    // Where the last tick was, and how many still wait for the first picture there.
    let (mut place, mut arriving) = (None, 0);
    // Wait for someone to look before the tick, not with a tick in hand. That
    // one would be old news by the time it is seen.
    loop {
        ahead -= doors.vacancy.try_iter().sum::<f64>();
        if ahead > AHEAD - 1e-6 {
            while ahead > AHEAD - 1e-6 {
                let Ok(length) = doors.vacancy.recv() else {
                    return;
                };
                ahead -= length;
            }
            schedule.resume(clock());
        } else if let Err(TryRecvError::Disconnected) =
            doors.vacancy.try_recv().map(|length| ahead -= length)
        {
            return;
        }
        let (rate, frame) = wanted();
        schedule.set_rate(rate, frame);
        schedule.set_speed(watch.read().1);
        let wait = schedule.wait(clock());
        if arriving > 0 {
            schedule.restart();
            arriving -= 1;
        }
        if wait > 0. {
            watch.sleep(wait);
        }
        for command in doors.inbox.try_iter() {
            simulation.command(command);
        }
        let begin = clock();
        schedule.begin(begin);
        let length = schedule.tick;
        let moved = simulation.step(length);
        ahead += length;
        let stepped = clock();
        let Ok(mut draft) = doors.finished.recv() else {
            return;
        };
        let waited = clock();
        let patch = doors.returned.try_recv().unwrap_or_default();
        let (mut tick, patch) = take(&mut simulation, &mut sent, &mut draft, patch);
        if place.replace(tick.mark.run) != Some(tick.mark.run) {
            // This one, and the next one, which waits for its picture.
            arriving = 2;
        }
        (tick.stamp, tick.gap, tick.length, tick.moved) =
            (schedule.due, schedule.gap, length, moved);
        tick.pace.ticks = 1. / length;
        tick.pace.rate = schedule.rate();
        tick.pace.step_ms = 1000. * (stepped - begin);
        tick.pace.wait_ms = 1000. * (waited - stepped);
        tick.pace.look_ms = 1000. * (clock() - waited);
        if doors.parcels.send(((tick, patch), draft, begin)).is_err() {
            return;
        }
        schedule.finish(begin, clock());
    }
}

/// Finishes the patch of each tick and publishes both.
fn finish<S: Simulation>(
    watch: &Watch,
    parcels: &Receiver<(Parcel<S>, Draft<S>, f64)>,
    done: &SyncSender<Draft<S>>,
    outbox: &Sender<Parcel<S>>,
) {
    for ((mut tick, mut patch), mut draft, begin) in parcels {
        S::Picture::finish(&mut draft, &mut patch);
        tick.ready = watch.now();
        tick.pace.tick_ms = 1000. * (tick.ready - begin);
        tick.pace.late_s = (tick.ready - tick.stamp - tick.length).max(0.);
        if done.send(draft).is_err() || outbox.send((tick, patch)).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dummy;
    impl Simulation for Dummy {
        type Command = ();
        type State = f64;
        type Picture = ();
        fn command(&mut self, (): ()) {}
        fn step(&mut self, _: f64) -> bool {
            true
        }
        fn state(&mut self) -> f64 {
            0.
        }
        fn view(&self) -> Mark {
            Mark::default()
        }
    }

    fn tick(stamp: f64, gap: f64, length: f64, time: f64) -> Tick<f64> {
        Tick {
            stamp,
            gap,
            ready: stamp + 0.01,
            length,
            motion: time - 1.,
            moved: true,
            mark: Mark { time, run: [0; 2] },
            state: time,
            pace: Pace {
                rate: 1.,
                step_ms: 8.,
                wait_ms: 0.,
                look_ms: 2.,
                tick_ms: 10.,
                late_s: 0.,
                ticks: 1. / length,
            },
        }
    }

    /// After a window stall past `AHEAD`, `Schedule::resume` advances `due`
    /// across wall time that was not simulated. Presentation must still use
    /// the accumulated tick lengths across that hole.
    #[test]
    fn resuming_after_a_window_stall_never_freezes_at_zero_blend() {
        let (commands, _) = channel();
        let (spare, _) = channel();
        let first = tick(1.0, 0.016, 0.016, 1.0);
        let mut playhead = Playhead::new(1.03, 1.0, 0.016);
        playhead.arrived(1.0, 0.016, 1.01, 0.016);
        playhead.advance(1.03, 1.0);
        let mut live = Live::<Dummy> {
            commands,
            ticks: None,
            room: None,
            pending_room: 0.,
            rate: Arc::new(Mutex::new((Rate::default(), 0.016))),
            spare,
            thread: None,
            watch: Arc::new(Watch::start()),
            playhead,
            ahead: VecDeque::from([
                (tick(1.190, 0.016, 0.016, 1.016), ()),
                (tick(1.206, 0.016, 0.016, 1.032), ()),
                (tick(1.222, 0.016, 0.016, 1.048), ()),
            ]),
            latest: first,
            earlier: 0.984,
            passed: Vec::new(),
            due: Vec::new(),
            picture: (),
            time: 1.0,
        };
        let frame = live.show(1.046);
        assert!(
            frame.elapsed > 0.01 && frame.blend > 0.,
            "froze after stall: elapsed={} blend={}",
            frame.elapsed,
            frame.blend
        );
    }

    #[test]
    fn resuming_after_a_stall_keeps_the_driving_reserve() {
        let (commands, _) = channel();
        let (spare, _) = channel();
        let first = tick(1.0, 0.016, 0.016, 1.0);
        let mut playhead = Playhead::new(1.0, 1.0, 0.016);
        playhead.set_reserve(0.062, 0.030);
        playhead.arrived(1.0, 0.016, 1.01, 0.016);
        playhead.advance(1.214, 1.0);
        let mut live = Live::<Dummy> {
            commands,
            ticks: None,
            room: None,
            pending_room: 0.,
            rate: Arc::new(Mutex::new((Rate::default(), 0.016))),
            spare,
            thread: None,
            watch: Arc::new(Watch::start()),
            playhead,
            ahead: VecDeque::from([
                (tick(1.190, 0.016, 0.016, 1.016), ()),
                (tick(1.206, 0.016, 0.016, 1.032), ()),
                (tick(1.222, 0.016, 0.016, 1.048), ()),
            ]),
            latest: first,
            earlier: 0.984,
            passed: Vec::new(),
            due: Vec::new(),
            picture: (),
            time: 1.0,
        };
        let frame = live.show(1.230);
        assert!(
            frame.elapsed > 0.01 && frame.elapsed <= 0.016 + 1e-9,
            "a resumed frame jumped too far or froze: elapsed={}",
            frame.elapsed
        );
        assert_eq!(live.ahead.len(), 2, "resuming drained the buffered reserve");
    }

    #[test]
    fn ready_poses_stop_crediting_the_simulation_when_the_display_falls_behind() {
        let (commands, _) = channel();
        let (spare, _) = channel();
        let (give, ticks) = channel();
        let (room, vacancy) = channel();
        let length = 0.02;
        let mut live = Live::<Dummy> {
            commands,
            ticks: Some(ticks),
            room: Some(room),
            pending_room: 0.,
            rate: Arc::new(Mutex::new((Rate::default(), length))),
            spare,
            thread: None,
            watch: Arc::new(Watch::start()),
            playhead: Playhead::new(0., 0., length),
            ahead: VecDeque::new(),
            latest: tick(0., length, length, 0.),
            earlier: 0.,
            passed: Vec::new(),
            due: Vec::new(),
            picture: (),
            time: 0.,
        };
        for i in 1..=17 {
            let time = f64::from(i) * length;
            give.send((tick(time, length, length, time), ())).unwrap();
        }
        live.receive();
        live.make_room();
        assert!((vacancy.try_recv().unwrap() - BUFFERED).abs() < 1e-12);
        live.make_room();
        assert!(vacancy.try_recv().is_err());
        // Credit resumes by just the amount of motion the display consumed.
        live.latest = live.ahead.pop_front().unwrap().0;
        live.make_room();
        assert!((vacancy.try_recv().unwrap() - length).abs() < 1e-12);
        // A producer waiting at the limit must exit if the painter fails.
        live.thread = Some(thread::spawn(move || {
            assert!(matches!(
                vacancy.recv_timeout(Duration::from_secs(1)),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
            ));
            panic!("painter failed");
        }));
        drop(give);
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| live.receive()));
        assert_eq!(
            failed.unwrap_err().downcast_ref::<&str>(),
            Some(&"painter failed")
        );
    }

    #[test]
    fn watch_read_at_before_speed_change_never_panics() {
        let watch = Watch::start();
        let before = Instant::now();
        std::thread::sleep(Duration::from_millis(2));
        watch.set_speed(0.25);
        let (t, speed) = watch.read_at(before);
        assert!(t.is_finite() && speed == 0.25);
    }
}
