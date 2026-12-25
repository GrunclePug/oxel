//! When ticks run, and which moment a frame shows. Plain arithmetic on
//! seconds, so that tests need no real clock.
use super::Rate;

/// Beyond this much delay the past is dropped instead of caught up, in seconds.
const FORGET: f64 = 0.1;
/// Longest time that a frame trails the newest tick, for very slow machines.
const PATIENCE: f64 = 0.25;
/// Ticks of the last three seconds, a tenth of a second in each slot, say how far
/// a frame has to trail the newest one. A delay counts when so many slots needed
/// about as much. Fewer are a hitch: the picture stood still for it already, and
/// to trail by more after it would only make the controls late.
const SLOT: f64 = 0.1;
const SLOTS: usize = 30;
const OFTEN: usize = 3;
const ABOUT: f64 = 1.15;
/// Filled slots below which there is no telling, so that the longest counts.
const FEW: usize = 6;
/// Real time in seconds over which the pace is measured.
const MEMORY: f64 = 1.;
/// The same for what a tick costs.
const USUAL: f64 = 0.2;
/// Share of a tick above which its cost is too much to go on like that, and the
/// one below which half of the tick would do as well.
const STRAIN: f64 = 0.95;
const EASE: f64 = 0.8;
/// Seconds that it has to be so.
const HOLDS: [f64; 2] = [0.5, 1.];
/// Seconds from one trial to the next, and where the last one says that short ticks
/// would not fit at all. Depending on the scene, half a tick can cost around 0.46 of
/// a whole one on dry land or 0.96 in water, so nothing but trying it tells.
const TRIES: [f64; 2] = [1., 5.];
/// A short tick that is too much within so many seconds was a mistake. For the next
/// ones after that it takes clearly less work than there was then to try again.
const HASTY: f64 = 10.;
const WARY: f64 = 60.;
const LESS: f64 = 0.85;

/// Starts ticks at a steady rate. While they cost more than a tick lasts, the
/// rate itself goes down smoothly, so that slow motion runs evenly.
pub(super) struct Schedule {
    /// Seconds of the world in the coming tick.
    pub tick: f64,
    rate: Rate,
    trial: Trial,
    /// Real seconds for which the cost has been out of bounds, too much or little.
    strained: f64,
    eased: f64,
    /// Seconds since the tick is what it is, and the share of the one before that
    /// was used when it was cut in half, or None if it was not.
    since: f64,
    tried: Option<f64>,
    /// Share that may be used to try half of the tick, and how long that holds.
    enough: f64,
    wary: f64,
    /// When the coming tick should start.
    pub due: f64,
    /// Time between the previous tick and the coming one.
    pub gap: f64,
    load: f64,
    /// Simulated and real seconds of late. The older, the less they count.
    passed: [f64; 2],
}

/// While ticks are long, two of half the length now and then take the place of one.
/// That covers the same time of the world at the same place, so against the long ones
/// right before and after them they say what short ticks would cost here, whatever a
/// tick consists of.
#[derive(Default)]
struct Trial {
    /// What is still to come of it: two short ticks and a long one.
    left: u8,
    /// Cost of the short ones, of the long one before them, and seconds since then.
    short: f64,
    long: f64,
    since: f64,
    /// Cost of half a tick as a share of that of a whole one, once it is known.
    half: Option<f64>,
}

impl Schedule {
    pub fn new(now: f64, rate: Rate) -> Self {
        let tick = rate.tick();
        Self {
            tick,
            rate,
            trial: Trial::default(),
            strained: 0.,
            eased: 0.,
            since: 0.,
            tried: None,
            enough: EASE,
            wary: 0.,
            due: now,
            gap: tick,
            load: 0.,
            passed: [tick; 2],
        }
    }
    /// Another rate, from the coming tick on.
    pub fn set_rate(&mut self, rate: Rate) {
        if self.rate != rate {
            self.rate = rate;
            self.turn(rate.tick());
            (self.tried, self.wary) = (None, 0.);
        }
    }
    /// The coming tick is so long. It still comes as long after the last one as it
    /// covers itself, so that motion stays even.
    fn turn(&mut self, tick: f64) {
        self.cover(tick);
        (self.strained, self.eased, self.since) = (0., 0., 0.);
        self.trial = Trial::default();
    }
    fn cover(&mut self, tick: f64) {
        let change = tick - self.tick;
        (self.tick, self.gap, self.due) = (tick, self.gap + change, self.due + change);
    }
    /// Longer ticks before the game slows down, and back again. The last one cost so much.
    fn choose(&mut self, cost: f64) {
        let Rate::Free { usual, least } = self.rate else {
            return;
        };
        self.wary -= self.gap;
        if self.wary <= 0. {
            self.enough = EASE;
        }
        let used = self.load / self.tick;
        // What short ticks would use here.
        let short = self
            .trial
            .half
            .map_or(f64::INFINITY, |half| 2. * half * used);
        let count = |now: bool, so_far: f64| if now { so_far + self.gap } else { 0. };
        (self.strained, self.eased) = (
            count(used > STRAIN, self.strained),
            count(short < self.enough, self.eased),
        );
        self.since += self.gap;
        self.trial.since += self.gap;
        if self.strained > HOLDS[0] && 0.5 / self.tick > least * (1. - 1e-9) {
            if let Some(used) = self.tried.take().filter(|_| self.since < HASTY) {
                (self.enough, self.wary) = (LESS * used, WARY);
            }
            self.turn(2. * self.tick);
        } else if self.eased > HOLDS[1] && 2. / self.tick < usual * (1. + 1e-9) {
            self.tried = Some(short);
            self.turn(0.5 * self.tick);
        } else if self.trial.since > TRIES[usize::from(self.trial.half.is_some() && short > 1.)]
            && 2. / self.tick < usual * (1. + 1e-9)
            && used < self.enough
        {
            // Two halves never cost less than the whole, so above that there is no need.
            self.trial = Trial {
                left: 3,
                long: cost,
                half: self.trial.half,
                ..Trial::default()
            };
            self.cover(0.5 * self.tick);
        }
    }
    /// Seconds to wait before the coming tick.
    pub fn wait(&mut self, now: f64) -> f64 {
        if now - self.due > FORGET {
            self.passed[1] += now - self.due;
            (self.due, self.gap) = (now, self.tick);
        }
        (self.due - now).max(0.)
    }
    /// Nobody had room for the coming tick until `now`. It is not late for
    /// that, or the delay would stay in the picture.
    pub fn resume(&mut self, now: f64) {
        if now > self.due {
            (self.due, self.gap) = (now, self.tick);
        }
    }
    /// Things were put somewhere else, and nobody saw the way there. The time
    /// that it took is no slow motion.
    pub fn restart(&mut self) {
        self.passed = [self.tick; 2];
    }
    /// Plan the next tick after one that ran from `start` to `end`.
    pub fn finish(&mut self, start: f64, end: f64) {
        let cost = end - start;
        if self.trial.left > 1 {
            self.trial.short += cost;
            self.gap = self.tick;
            self.due += self.gap;
        } else {
            // One hitch says little about the ticks after it.
            let usual = cost.min(2.5 * self.load.max(self.tick));
            self.load += (usual - self.load) * -(-self.gap / USUAL).exp_m1();
            let late = (end - self.due - self.tick).max(0.);
            self.gap = (self.load + 0.15 * late).max(self.tick);
            self.due += self.gap;
        }
        match self.trial.left {
            0 => self.choose(cost),
            left => {
                self.trial.left -= 1;
                if left == 2 {
                    self.cover(2. * self.tick);
                } else if left == 1 {
                    let half = self.trial.short / (self.trial.long + cost);
                    self.trial.half =
                        Some(self.trial.half.map_or(half, |known| 0.5 * (known + half)));
                }
            }
        }
        let fade = (-self.gap / MEMORY).exp();
        let [simulated, real] = self.passed.map(|t| t * fade);
        self.passed = [simulated + self.tick, real + self.gap];
    }
    /// Simulated seconds per real second, as measured over the last one. Time
    /// that was dropped counts. Time in which nobody had room does not.
    pub fn rate(&self) -> f64 {
        self.passed[0] / self.passed[1]
    }
}

/// Moves evenly through the published ticks, just far enough behind the
/// newest one that the next arrives in time.
pub(super) struct Playhead {
    shown: f64,
    now: f64,
    /// Usual time between two frames.
    frame: f64,
    delay: f64,
    /// Longest delay that a tick needed, by the slot of time in which it was
    /// ready, and the newest of these.
    needs: [f64; SLOTS],
    slot: i64,
}

impl Playhead {
    pub fn new(now: f64, stamp: f64, tick: f64) -> Self {
        Self {
            shown: stamp,
            now,
            frame: 1. / 60.,
            delay: tick,
            needs: [0.; SLOTS],
            slot: 0,
        }
    }
    /// A tick due at `stamp`, `gap` after the one before it, was ready at
    /// `ready`. Until then only the one before it could be shown.
    pub fn arrived(&mut self, stamp: f64, gap: f64, ready: f64, tick: f64) {
        let slot = (ready / SLOT) as i64;
        let place = |slot: i64| slot.rem_euclid(SLOTS as i64) as usize;
        for empty in (self.slot + 1..=slot).take(SLOTS) {
            self.needs[place(empty)] = 0.;
        }
        self.slot = slot;
        let need = &mut self.needs[place(slot)];
        *need = need.max((ready - stamp + gap + 0.001).min(PATIENCE));
        let mut needs = self.needs;
        needs.sort_unstable_by(|a, b| b.total_cmp(a));
        let sure = needs[FEW - 1] > 0.;
        self.delay = if sure {
            needs[0].min(ABOUT * needs[OFTEN - 1])
        } else {
            needs[0]
        }
        .max(tick);
    }
    /// The moment to show at `now`, on the scale of the stamps.
    pub fn advance(&mut self, now: f64, newest: f64) -> f64 {
        let dt = (now - self.now).max(0.);
        self.now = now;
        // Timer noise around a steady display rate would show as a tremble.
        let step = if (dt / self.frame - 1.).abs() < 0.35 {
            self.frame
        } else {
            dt
        };
        self.frame += (dt.clamp(1e-4, 0.1) - self.frame) * 0.1;
        let next = self.shown + step;
        let error = now - self.delay - next;
        let next = if error.abs() > 1.5 * FORGET {
            now - self.delay
        } else {
            next + (error * (1. - (-dt / 0.3).exp())).clamp(-0.1 * step, 0.1 * step)
        };
        self.shown = next.min(newest).max(self.shown);
        self.shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TICK;

    const SIXTY: Rate = Rate::Fixed(60.);

    /// Play `cost(k)` for each tick against a display, one row per frame:
    /// wall time, shown moment and simulated time at that moment.
    fn play(display: f64, seconds: f64, cost: impl Fn(usize) -> f64) -> (Vec<[f64; 3]>, Schedule) {
        play_at(SIXTY, display, seconds, |k, _| cost(k))
    }
    /// The same at another rate. The cost may depend on the length of the tick.
    fn play_at(
        rate: Rate,
        display: f64,
        seconds: f64,
        cost: impl Fn(usize, f64) -> f64,
    ) -> (Vec<[f64; 3]>, Schedule) {
        let mut schedule = Schedule::new(0., rate);
        let mut ticks: Vec<[f64; 5]> = Vec::new();
        let mut world = 0.;
        let mut now = 0.;
        while now < seconds {
            now += schedule.wait(now);
            let (stamp, gap, tick) = (schedule.due, schedule.gap, schedule.tick);
            let end = now + cost(ticks.len(), tick);
            schedule.finish(now, end);
            world += tick;
            ticks.push([stamp, gap, end, tick, world]);
            now = end;
        }
        let mut head = Playhead::new(0., 0., TICK);
        let (mut at, mut seen) = (0, 0);
        let mut rows = Vec::new();
        for i in 1..(seconds * display) as usize {
            let now = i as f64 / display;
            while ticks.get(seen).is_some_and(|t| t[2] <= now) {
                head.arrived(
                    ticks[seen][0],
                    ticks[seen][1],
                    ticks[seen][2],
                    ticks[seen][3],
                );
                seen += 1;
            }
            if seen == 0 {
                continue;
            }
            let shown = head.advance(now, ticks[seen - 1][0]);
            while at + 1 < seen && shown > ticks[at][0] {
                at += 1;
            }
            let [stamp, gap, _, tick, world] = ticks[at];
            let alpha = ((shown - stamp) / gap + 1.).clamp(0., 1.);
            // One tick late, as a frame is that waits for the next one.
            rows.push([now, shown, world - TICK - tick * (1. - alpha)]);
        }
        (rows, schedule)
    }

    #[test]
    fn time_flows_evenly_at_any_rate() {
        for rate in [15., 30., 72., 120., 144.] {
            for display in [60., 144.] {
                let (rows, schedule) = play_at(Rate::Fixed(rate), display, 12., |_, _| 0.004);
                let [lo, hi] = speeds(&rows[(6. * display) as usize..]);
                assert!(
                    lo > 0.96 && hi < 1.04,
                    "{rate} ticks on {display} Hz show time at {lo} to {hi}"
                );
                assert!((schedule.rate() - 1.).abs() < 1e-9 && schedule.tick == 1. / rate);
            }
        }
    }

    /// A tick costs 9 ms and 0.3 ms more for each ms that it covers.
    #[test]
    fn a_slow_machine_takes_longer_ticks_before_it_slows_the_game() {
        let free = Rate::Free {
            usual: 60.,
            least: 15.,
        };
        for (slower, tick) in [(1., 1.), (1.4, 2.), (2., 4.)] {
            let cost = |_: usize, tick: f64| slower * (0.009 + 0.3 * tick);
            let (rows, schedule) = play_at(free, 120., 40., cost);
            assert!(
                (schedule.tick * 60. - tick).abs() < 1e-9,
                "{} s at {slower}",
                schedule.tick
            );
            assert!(schedule.rate() > 0.97, "{} at {slower}", schedule.rate());
            let [lo, hi] = speeds(&rows[(20. * 120.) as usize..]);
            assert!(lo > 0.9 && hi < 1.1, "{lo} to {hi} at {slower}");
        }
        // Whoever wants the same game on any machine gets slow motion.
        let (_, fixed) = play_at(SIXTY, 120., 20., |_, tick| 1.4 * (0.009 + 0.3 * tick));
        assert!(fixed.tick == TICK && fixed.rate() < 0.9);
    }

    #[test]
    fn a_hard_minute_ends_and_the_short_ticks_come_back() {
        let free = Rate::Free {
            usual: 60.,
            least: 15.,
        };
        // Hard for the first ten seconds of ticks.
        let (_, schedule) = play_at(free, 60., 40., |k, tick| {
            if k < 400 {
                0.012 + 0.4 * tick
            } else {
                0.003 + 0.1 * tick
            }
        });
        assert_eq!(schedule.tick, TICK);
        // At the edge it does not go to and fro. Once a minute is not seen.
        let mut turns = 0;
        let mut at = Schedule::new(0., free);
        let mut now = 0.;
        while now < 600. {
            now += at.wait(now);
            let begin = now;
            now += if at.tick > 1.5 * TICK { 0.012 } else { 0.0175 };
            let before = at.usual();
            at.finish(begin, now);
            turns += usize::from(at.usual() != before);
        }
        assert!(turns < 40, "{turns} changes in ten minutes");
    }

    /// Seconds at which the length of the tick changed, and the new one in sixtieths.
    fn turns(seconds: f64, cost: impl Fn(f64, f64) -> f64) -> Vec<(f64, f64)> {
        let mut schedule = Schedule::new(
            0.,
            Rate::Free {
                usual: 60.,
                least: 30.,
            },
        );
        let (mut now, mut turns) = (0., Vec::new());
        while now < seconds {
            now += schedule.wait(now);
            let (begin, before) = (now, schedule.usual());
            now += cost(now, schedule.tick);
            schedule.finish(begin, now);
            if schedule.usual() != before {
                turns.push((now, 60. * schedule.usual()));
            }
        }
        turns
    }
    impl Schedule {
        /// The length of a tick outside a trial.
        fn usual(&self) -> f64 {
            if self.trial.left > 1 {
                2. * self.tick
            } else {
                self.tick
            }
        }
    }
    /// Representative tick times in seconds on dry land and in water, linear in the
    /// tick length, as measured at 60 and 30 ticks per second.
    fn dry(tick: f64) -> f64 {
        0.0013 + 0.37 * tick
    }
    fn pond(tick: f64) -> f64 {
        0.0102 + 0.55 * tick
    }

    #[test]
    fn the_short_ticks_are_back_a_second_after_a_hard_spot() {
        let turns = turns(60., |now, tick| {
            if (10. ..25.).contains(&now) {
                pond(tick)
            } else {
                dry(tick)
            }
        });
        assert!(turns.len() == 2, "{turns:?}");
        let [into, out] = [turns[0].0 - 10., turns[1].0 - 25.];
        assert!(
            into < 1. && turns[0].1 == 2. && out < 1.6 && turns[1].1 == 1.,
            "{turns:?}"
        );
    }

    /// The same long tick, 71 % of its time. What half of it costs decides.
    #[test]
    fn short_ticks_come_back_where_they_fit_and_only_there() {
        for (half, back) in [(0.5, true), (0.55, true), (0.6, false), (0.9, false)] {
            let turns = turns(100., |now, tick| match (now < 10., tick > 0.02) {
                (true, _) => 1.05 * tick,
                (false, true) => 0.0237,
                (false, false) => half * 0.0237,
            });
            let ticks: Vec<_> = turns.iter().map(|t| t.1).collect();
            assert_eq!(
                ticks,
                if back { vec![2., 1.] } else { vec![2.] },
                "half a tick costs {half} of it: {turns:?}"
            );
            assert!(!back || turns[1].0 < 13., "{turns:?}");
        }
    }

    /// In the pond the cost goes up and down, and in between a short tick seems to do.
    #[test]
    fn a_hard_spot_with_easy_moments_does_not_make_the_tick_flap() {
        let easy = |now: f64| (now / 4.).fract() < 0.4;
        let turns = turns(150., |now, tick| match now {
            10. ..110. if easy(now) => 0.6 * pond(tick),
            10. ..110. => 1.1 * pond(tick),
            _ => dry(tick),
        });
        assert!(turns.len() <= 8, "{} changes: {turns:?}", turns.len());
        let &(last, tick) = turns.last().unwrap();
        assert!(tick == 1. && last < 112., "{turns:?}");
    }

    /// Smallest and largest speed of simulated time between frames.
    fn speeds(rows: &[[f64; 3]]) -> [f64; 2] {
        rows.windows(2)
            .map(|w| (w[1][2] - w[0][2]) / (w[1][0] - w[0][0]))
            .fold([f64::MAX, 0.], |[lo, hi], v| [lo.min(v), hi.max(v)])
    }

    #[test]
    fn time_flows_evenly_on_any_display_while_tick_costs_vary() {
        for display in [48., 60., 75., 144., 165., 240., 360.] {
            let cost = |k: usize| 0.006 + 0.004 * ((k * 7919) % 100) as f64 / 100.;
            let (rows, schedule) = play(display, 12., cost);
            let [lo, hi] = speeds(&rows[(4. * display) as usize..]);
            assert!(
                lo > 0.96 && hi < 1.04,
                "{display} Hz shows time at {lo} to {hi}"
            );
            assert_eq!(schedule.rate(), 1.);
            let [now, shown, _] = rows[rows.len() - 1];
            assert!(now - shown < TICK + 0.013, "{} s behind", now - shown);
        }
    }

    #[test]
    fn one_slow_tick_is_caught_up_without_losing_time() {
        let (rows, schedule) = play(240., 8., |k| if k == 180 { 0.06 } else { 0.008 });
        let [now, _, simulated] = rows[rows.len() - 1];
        assert!(now - simulated < 0.09, "{} s lost", now - simulated);
        assert!(schedule.rate() > 0.9999);
        let [lo, hi] = speeds(&rows[1400..]);
        assert!(lo > 0.96 && hi < 1.04);
    }

    /// What the player does shows as much later as the picture trails.
    #[test]
    fn a_second_after_a_slow_tick_the_controls_are_back() {
        for slow in [0.05, 0.1, 0.2] {
            let (rows, _) = play(240., 20., |k| if k == 300 { slow } else { 0.006 });
            let hitch = 300. * TICK;
            let trails = |at: f64| {
                rows.iter()
                    .find(|r| r[0] >= at)
                    .map(|r| r[0] - r[1])
                    .expect("a frame then")
            };
            let usual = trails(hitch - 0.1);
            let late = [1., 2., 10.].map(|after| trails(hitch + slow + after) - usual);
            assert!(
                late[0] < 0.015 && late[1] < 0.006 && late[2] < 0.001,
                "{late:.3?} s later than before after {slow} s"
            );
            // Nobody sees it catch up.
            let from = |at: f64| {
                rows.iter()
                    .position(|r| r[0] > hitch + slow + at)
                    .expect("a frame then")
            };
            assert!(
                speeds(&rows[from(0.05)..])[1] < 1.11,
                "{:?} after {slow} s",
                speeds(&rows[from(0.05)..])
            );
            assert!(
                speeds(&rows[from(0.5)..])[0] > 0.96,
                "{:?} after {slow} s",
                speeds(&rows[from(0.5)..])
            );
        }
    }

    #[test]
    fn slow_ticks_that_keep_coming_do_not_stop_the_picture() {
        let (rows, _) = play(240., 12., |k| if k % 40 == 0 { 0.04 } else { 0.006 });
        let [lo, hi] = speeds(&rows[4 * 240..]);
        assert!(lo > 0.96 && hi < 1.04, "time at {lo} to {hi}");
    }

    #[test]
    fn an_overloaded_machine_gets_even_slow_motion() {
        // Down to a quarter of the speed, with ticks a third longer or shorter.
        for mean in [0.022, 0.026, 0.045, 0.065] {
            let cost = |k: usize| mean * (0.7 + 0.6 * ((k * 7919) % 100) as f64 / 100.);
            let (rows, schedule) = play(240., 20., cost);
            let expected = TICK / mean;
            assert!(
                (schedule.rate() / expected - 1.).abs() < 0.15,
                "{}",
                schedule.rate()
            );
            let [lo, hi] = speeds(&rows[2000..]);
            let [lo, hi] = [lo / expected, hi / expected];
            assert!(
                lo > 0.7 && hi < 1.35,
                "ticks of {mean} s show time at {lo} to {hi}"
            );
        }
    }

    #[test]
    fn a_long_gap_is_never_fast_forwarded() {
        let mut schedule = Schedule::new(0., SIXTY);
        schedule.finish(0., 0.008);
        assert_eq!(schedule.wait(30.), 0.);
        assert_eq!((schedule.due, schedule.gap), (30., TICK));
        let mut head = Playhead::new(0., 0., TICK);
        head.arrived(0., TICK, 0.008, TICK);
        head.advance(30., 0.);
        head.arrived(30., TICK, 30.008, TICK);
        let shown = head.advance(30.01, 30.);
        assert!((shown - (30.01 - head.delay)).abs() < 1e-9);
    }

    /// Ticks that wait for a long picture lose time once it is too much to
    /// catch up. The pace used to say 1 all along.
    #[test]
    fn time_that_is_dropped_shows_in_the_pace() {
        let mut schedule = Schedule::new(0., SIXTY);
        let mut now = 0.;
        let mut rates = Vec::new();
        for k in 0..420 {
            now += schedule.wait(now);
            rates.push(schedule.rate());
            let begin = now;
            now += if k == 120 { 0.4 } else { 0.004 };
            schedule.finish(begin, now);
        }
        // 0.4 s of real time brought the world on by a tick.
        assert_eq!(rates[120], 1.);
        assert!((0.6..0.8).contains(&rates[121]), "{}", rates[121]);
        assert!(rates[150] < rates[180] && rates[419] > 0.99);
    }

    /// The world finds no room for a tick while nobody looks. Too short a
    /// pause to be forgotten used to stay in the picture for seconds.
    #[test]
    fn a_pause_of_the_viewer_adds_no_delay() {
        for pause in [0.02, 0.05, 0.09, 0.2] {
            let mut schedule = Schedule::new(0., SIXTY);
            let mut head = Playhead::new(0., 0., TICK);
            let mut now = 0.;
            for k in 0..120 {
                if k == 60 {
                    now = schedule.due + pause;
                    schedule.resume(now);
                }
                let begin = now + schedule.wait(now);
                now = begin + 0.004;
                head.arrived(schedule.due, schedule.gap, now, TICK);
                schedule.finish(begin, now);
            }
            assert!(
                head.delay < TICK + 0.006,
                "{pause} s without room leave {} s",
                head.delay
            );
        }
    }

    #[test]
    fn the_shown_moment_never_goes_back_or_past_the_newest_tick() {
        let mut head = Playhead::new(0., 0., TICK);
        let mut last = 0.;
        for i in 1..2000 {
            let now = i as f64 / 144. + 0.003 * ((i * 31) % 7) as f64 / 7.;
            let newest = (now / TICK).floor() * TICK;
            if i % 400 == 0 {
                head.arrived(newest, TICK, now + 0.05, TICK);
            }
            let shown = head.advance(now, newest);
            assert!(shown >= last && shown <= newest);
            last = shown;
        }
    }
}
