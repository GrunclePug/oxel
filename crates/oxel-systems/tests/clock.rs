//! What the clock promises to any simulation, without a ground.
use oxel_systems::clock::{Live, Mark, Picture, Rate, Simulation};
use oxel_systems::*;
use std::time::Duration;

/// Counts its ticks, and says where a new count began.
struct Count {
    place: Graph,
    ticks: Port<u64>,
    runs: u64,
}
impl Count {
    fn new() -> Self {
        let mut place = Graph::new(Time(0));
        let ticks = place.port("ticks", "", 0);
        place.add("count", Step::new(0), |w| {
            let ticks = w.writes(&ticks);
            move |io: &Io, _: Span| {
                *io.write(&ticks) += 1;
                Next::Again
            }
        });
        Self {
            place,
            ticks,
            runs: 0,
        }
    }
}
impl Simulation for Count {
    type Command = u64;
    type State = u64;
    type Picture = Digits;
    fn command(&mut self, from: u64) {
        *self.place.edit(&self.ticks) = from;
        self.runs += 1;
    }
    fn step(&mut self, dt: f64) -> bool {
        self.place.set_tick(dt);
        self.place.advance();
        true
    }
    fn state(&mut self) -> u64 {
        *self.place.look(&self.ticks)
    }
    fn view(&self) -> (u64, Mark) {
        (
            *self.place.look(&self.ticks),
            Mark {
                time: self.place.now().seconds(),
                run: [self.runs, 0],
            },
        )
    }
}
/// The sum of all counts so far, which one lost or doubled patch would spoil.
#[derive(Debug, PartialEq)]
struct Digits {
    sum: u64,
    last: u64,
    jumps: usize,
    /// How often one patch has been filled.
    uses: usize,
}
#[derive(Default)]
struct Digit {
    count: u64,
    order: u64,
    finished: bool,
    uses: usize,
}
impl Picture for Digits {
    type View<'a> = (u64, Mark);
    type Patch = Digit;
    type Sent = u64;
    type Draft = u64;
    fn take(sent: &mut u64, _: &mut u64, (count, mark): (u64, Mark), patch: &mut Digit) -> Mark {
        *sent += 1;
        (patch.count, patch.order, patch.finished) = (count, *sent, false);
        patch.uses += 1;
        mark
    }
    fn finish(draft: &mut u64, patch: &mut Digit) {
        *draft += 1;
        assert_eq!(*draft, patch.order, "patches are finished in order");
        patch.finished = true;
    }
    fn new(first: Digit) -> Self {
        Self {
            sum: first.count,
            last: first.order,
            jumps: 0,
            uses: 1,
        }
    }
    fn apply(&mut self, due: &mut [Digit], jumped: bool) {
        self.jumps += usize::from(jumped);
        for patch in due {
            assert!(patch.finished && patch.order == self.last + 1);
            (self.sum, self.last, self.uses) = (
                self.sum + patch.count,
                patch.order,
                self.uses.max(patch.uses),
            );
        }
    }
}

#[test]
fn every_patch_arrives_once_in_order_and_goes_back() {
    let mut live = Live::start(Count::new(), || {});
    let (mut sum, mut newest, mut jumps, mut uses, mut moved) = (0, 0, 0, 0, 0.);
    for frame in 0..300 {
        if frame == 150 {
            live.send(1000);
        }
        let f = live.frame();
        sum += f.passed.iter().sum::<u64>();
        assert_eq!(
            (f.picture.sum, *f.states[1]),
            (sum, f.passed.last().copied().unwrap_or(newest))
        );
        let [before, after] = f.states;
        assert!(after - before <= 1 && (0. ..=1.).contains(&f.blend) && f.lag_s <= TICK);
        assert_eq!(f.jumped, *after > 1000 && newest < 1000);
        (newest, uses, moved) = (*after, f.picture.uses, moved + f.elapsed);
        jumps += usize::from(f.jumped);
        assert_eq!(f.picture.jumps, jumps);
        std::thread::sleep(Duration::from_millis(3));
    }
    assert!(jumps == 1 && newest > 1010, "{jumps} jumps, at {newest}");
    assert!(uses > 5, "a patch was filled {uses} times at most");
    assert!((0.5..1.3).contains(&moved), "{moved} s");
}

#[test]
fn the_rate_changes_while_the_game_runs() {
    let mut live = Live::start(Count::new(), || {});
    for rate in [144., 30., 72.] {
        live.set_rate(Rate::Fixed(rate));
        // Until the last ticks of the other rate are through.
        for _ in 0..60 {
            live.frame();
            std::thread::sleep(Duration::from_millis(5));
        }
        let (start, mut ticks, mut moved) = (std::time::Instant::now(), 0, 0.);
        for _ in 0..100 {
            let f = live.frame();
            (ticks, moved) = (ticks + f.passed.len(), moved + f.elapsed);
            assert!(
                (f.pace.ticks - rate).abs() < 1e-6 && f.lag_s <= 1. / rate,
                "{:?}",
                f.pace
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        let real = start.elapsed().as_secs_f64();
        assert!(
            (moved / real - 1.).abs() < 0.12,
            "{moved} s of the world in {real} s at {rate}"
        );
        assert!(
            (ticks as f64 / rate / real - 1.).abs() < 0.12,
            "{ticks} ticks in {real} s at {rate}"
        );
    }
}

/// Ticks that take no time, and a picture that takes `every` milliseconds. At
/// the first tick of a new count it takes as many as the command says.
struct Slow {
    count: Count,
    every: u64,
    first: u64,
}
struct Heavy;
impl Picture for Heavy {
    type View<'a> = (u64, Mark);
    type Patch = u64;
    type Sent = ();
    type Draft = ();
    fn take((): &mut (), (): &mut (), (cost, mark): (u64, Mark), patch: &mut u64) -> Mark {
        *patch = cost;
        mark
    }
    fn finish((): &mut (), cost: &mut u64) {
        std::thread::sleep(Duration::from_millis(*cost));
    }
    fn new(_: u64) -> Self {
        Self
    }
    fn apply(&mut self, _: &mut [u64], _: bool) {}
}
impl Simulation for Slow {
    type Command = u64;
    type State = ();
    type Picture = Heavy;
    fn command(&mut self, first: u64) {
        self.count.command(0);
        self.first = first;
    }
    fn step(&mut self, dt: f64) -> bool {
        self.count.step(dt)
    }
    fn state(&mut self) {}
    fn view(&self) -> (u64, Mark) {
        let (ticks, mark) = self.count.view();
        (if ticks == 1 { self.first } else { self.every }, mark)
    }
}

#[test]
fn a_game_that_waits_for_its_picture_says_so() {
    let mut live = Live::start(
        Slow {
            count: Count::new(),
            every: 40,
            first: 40,
        },
        || {},
    );
    let (mut begin, mut pace) = (None, None);
    for _ in 0..500 {
        let f = live.frame();
        // Let it settle for a second.
        if f.time > 0.4 && begin.is_none() {
            begin = Some((std::time::Instant::now(), f.time));
        }
        pace = Some((f.pace, f.time));
        std::thread::sleep(Duration::from_millis(5));
    }
    let ((start, from), (pace, to)) = (begin.unwrap(), pace.unwrap());
    let measured = (to - from) / start.elapsed().as_secs_f64();
    assert!(
        (pace.rate - measured).abs() < 0.08 && measured < 0.5,
        "{} shown, {measured} measured",
        pace.rate
    );
    assert!(pace.wait_ms > 25. && pace.step_ms < 5., "{pace:?}");
}

#[test]
fn a_new_place_that_takes_its_time_is_no_slow_motion() {
    let mut live = Live::start(
        Slow {
            count: Count::new(),
            every: 0,
            first: 0,
        },
        || {},
    );
    let (mut jumps, mut slowest) = (0, 1_f64);
    for frame in 0..400 {
        if frame == 100 {
            live.send(500);
        }
        let f = live.frame();
        jumps += usize::from(f.jumped);
        slowest = slowest.min(f.pace.rate);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        jumps == 1 && slowest > 0.8,
        "{jumps} jumps, at a pace of {slowest}"
    );
}

#[test]
fn in_slow_motion_the_same_ticks_come_later() {
    let mut live = Live::start(Count::new(), || {});
    live.set_speed(0.25);
    let start = std::time::Instant::now();
    let mut shown = live.frame().time;
    while start.elapsed() < Duration::from_millis(800) {
        let time = live.frame().time;
        assert!(
            (0. ..0.03).contains(&(time - shown)),
            "from {shown} to {time} s"
        );
        shown = time;
        std::thread::sleep(Duration::from_millis(3));
    }
    // A fifth of a second, less what it takes to begin.
    assert!((0.08..0.23).contains(&shown), "{shown} s");
}

/// The controls answer in the player's time, whatever the clock did before.
#[test]
fn soon_after_the_change_to_slow_motion_an_order_shows_at_once() {
    // Others may use the machine as well, so the best of a few counts.
    let late = [(); 4].map(|()| late_in_slow_motion());
    let best = late.into_iter().fold(f64::MAX, f64::min);
    assert!(best < 0.15, "{late:.3?} s");
}
fn late_in_slow_motion() -> f64 {
    let mut live = Live::start(Count::new(), || {});
    live.set_rate(Rate::Real {
        shortest: 1. / 250.,
        longest: 1. / 30.,
    });
    let frames = |live: &mut Live<Count>, most: f64| {
        let start = std::time::Instant::now();
        while start.elapsed().as_secs_f64() < most && !live.frame().jumped {
            std::thread::sleep(Duration::from_millis(16));
        }
        start.elapsed().as_secs_f64()
    };
    frames(&mut live, 0.7);
    live.set_speed(0.0625);
    frames(&mut live, 1.);
    live.send(1000);
    frames(&mut live, 2.)
}

/// The longest time without anything new in the picture.
fn stands_still(live: &mut Live<Count>, seconds: f64) -> f64 {
    let start = std::time::Instant::now();
    let (mut shown, mut moved, mut longest) = (live.frame().time, start, 0f64);
    while start.elapsed().as_secs_f64() < seconds {
        std::thread::sleep(Duration::from_millis(4));
        let time = live.frame().time;
        if time > shown {
            (shown, moved) = (time, std::time::Instant::now());
        }
        longest = longest.max(moved.elapsed().as_secs_f64());
    }
    longest
}
/// The thread of the simulation may just be waiting for the next tick of slow motion, a
/// quarter of a second away.
#[test]
fn back_at_full_speed_the_world_goes_on_at_once() {
    // At four moments of such a wait. Others may use the machine as well, so one may fail.
    let mut still = [0., 0.067, 0.133, 0.2].map(|more| {
        let mut live = Live::start(Count::new(), || {});
        stands_still(&mut live, 0.2);
        live.set_speed(0.0625);
        stands_still(&mut live, 0.6 + more);
        live.set_speed(1.);
        stands_still(&mut live, 0.4)
    });
    still.sort_by(f64::total_cmp);
    assert!(still[2] < 0.08, "it stood still for {still:.3?} s");
}
