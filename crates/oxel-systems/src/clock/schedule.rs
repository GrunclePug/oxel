//! When ticks run, and which moment a frame shows. Plain arithmetic on
//! seconds, so that tests need no real clock.
use super::Rate;

crate::params! {
    /// How the picture stays even while the machine is too slow for the world.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct SlowMotion {
        /// Share by which the world falls behind when the picture takes all of this care.
        pub full: f64 = 0.1, "full care" [0.01..=1., "", 0.01];
        /// Time that the poses in hand last beyond the next tick then.
        pub spare: f64 = 0.05, "spare" [0.0..=0.2, "s", 0.005];
        /// Time in which the picture comes to the pace for that.
        pub eases: f64 = 0.03, "eases" [0.001..=0.5, "s", 0.005];
        /// Longest time that a frame trails the newest tick, also for one long tick.
        pub slowest: f64 = 0.4, "longest delay" [0.05..=1., "s", 0.01];
        /// Highest pace, in that of the last second, while there are poses in hand.
        pub catches_up: f64 = 1.1, "catches up" [1.0..=2., "", 0.05];
    }
}

/// An interval so many times longer than usual is a stall, of the display or of a tick.
const LATE: f64 = 2.5;
/// Share of each interval in the mean length of a frame.
const EVENS: f64 = 0.1;
/// Share of what a tick came late that the next ones make up for at once.
const CATCHES: f64 = 0.15;
/// Real time in seconds in which the picture comes to the moment that it should show.
const NEARER: f64 = 0.3;
/// Seconds between two frames before anybody has measured them.
const FRAME: f64 = 1. / 60.;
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
/// Share of a frame after which the next real tick may start. A thread wakes up a little
/// late, and laws that take 1/60 or 1/240 s would need one step more for a hair more.
const EARLY: f64 = 0.98;
/// Ticks come in lengths that a graph can count, or the world would drift from its clock.
const PARTS: f64 = (crate::Time::SECOND / crate::ladder::PARTS) as f64;

/// Says when ticks start and how much of the world is in each. While a machine is too
/// slow for them, the rate itself goes down smoothly, so that slow motion runs evenly.
pub(super) struct Schedule {
    /// Seconds of the world in the coming tick, or in the one that runs.
    pub tick: f64,
    rate: Rate,
    /// Usual seconds between two frames. Nobody sees more ticks than that.
    frame: f64,
    /// When the coming tick should start. For [`Rate::Real`] when the last one did.
    pub due: f64,
    /// Time between the previous tick and the coming one.
    pub gap: f64,
    load: f64,
    /// Seconds of the clock in a real one.
    speed: f64,
    /// Simulated and real seconds of late. The older, the less they count.
    passed: [f64; 2],
}

impl Schedule {
    pub fn new(now: f64, rate: Rate) -> Self {
        let tick = rate.tick();
        Self {
            tick,
            rate,
            frame: 0.,
            due: now,
            gap: tick,
            load: 0.,
            speed: 1.,
            passed: [tick; 2],
        }
    }
    /// Another rate, from the coming tick on, and the usual time between two frames.
    pub fn set_rate(&mut self, rate: Rate, frame: f64) {
        self.frame = frame;
        if self.rate == rate {
            return;
        }
        // `due` is the start of the last tick for one kind and of the coming one for the other.
        match (self.rate, rate) {
            (Rate::Fixed(_), Rate::Real { .. }) => self.due -= self.gap,
            (Rate::Real { .. }, Rate::Fixed(_)) => self.due += rate.tick(),
            (Rate::Fixed(_), Rate::Fixed(_)) => self.due += rate.tick() - self.tick,
            _ => {}
        }
        (self.rate, self.tick, self.gap) = (rate, rate.tick(), rate.tick());
    }
    /// The clock goes at this speed. The machine needs as long for a tick as before.
    pub fn set_speed(&mut self, speed: f64) {
        if speed != self.speed {
            self.load *= speed / std::mem::replace(&mut self.speed, speed);
            self.passed = [self.tick; 2];
        }
    }
    /// Seconds to wait before the coming tick.
    pub fn wait(&mut self, now: f64) -> f64 {
        let next = match self.rate {
            Rate::Fixed(_) => self.due,
            Rate::Real { shortest, longest } => {
                self.due + (EARLY * self.frame).clamp(shortest, longest)
            }
        };
        if now - next > FORGET {
            self.passed[1] += now - next;
            self.due += now - next;
            self.gap = self.tick;
            return 0.;
        }
        (next - now).max(0.)
    }
    /// The tick starts now. A real one covers the time since the start of the last one.
    /// After a hitch the next ones make up for what does not fit into it, but a machine
    /// that always needs longer than that shows slow motion.
    pub fn begin(&mut self, now: f64) {
        if let Rate::Real { shortest, longest } = self.rate {
            let since = now - self.due;
            self.tick = (since.clamp(shortest, longest) * PARTS).floor() / PARTS;
            let paced = (self.load + CATCHES * (since - self.load).max(0.)).min(since);
            self.gap = if since > longest {
                paced.max(self.tick)
            } else {
                self.tick
            };
            self.due += self.gap;
        }
    }
    /// Nobody had room for the coming tick until `now`. It is not late for
    /// that, or the delay would stay in the picture.
    pub fn resume(&mut self, now: f64) {
        match self.rate {
            Rate::Fixed(_) if now > self.due => (self.due, self.gap) = (now, self.tick),
            Rate::Real { shortest, .. } => self.due = self.due.max(now - self.frame.max(shortest)),
            Rate::Fixed(_) => {}
        }
    }
    /// Things were put somewhere else, and nobody saw the way there. The time
    /// that it took is no slow motion.
    pub fn restart(&mut self) {
        self.passed = [self.tick; 2];
    }
    /// Plan the next tick after one that ran from `start` to `end`.
    pub fn finish(&mut self, start: f64, end: f64) {
        // One hitch says little about the ticks after it.
        let usual = (end - start).min(2.5 * self.load.max(self.tick));
        self.load += (usual - self.load) * -(-self.gap / USUAL).exp_m1();
        if let Rate::Fixed(_) = self.rate {
            let late = (end - self.due - self.tick).max(0.);
            self.gap = (self.load + CATCHES * late).max(self.tick);
            self.due += self.gap;
        }
        let fade = (-self.gap / (MEMORY * self.speed)).exp();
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
    /// Seconds played through the actual lengths of the published ticks.
    motion: f64,
    /// Simulated seconds per second of the watch, for the presentation clock.
    motion_rate: f64,
    now: f64,
    /// Usual time between two frames.
    pub frame: f64,
    /// Last observed frame interval, including a possible display stall.
    frame_gap: f64,
    delay: f64,
    /// Longest delay that a tick needed, by the slot of time in which it was
    /// ready, and the newest of these.
    needs: [f64; SLOTS],
    slot: i64,
    /// Seconds of the clock in a real one. All that the player sees and feels is in real ones.
    speed: f64,
    /// When that changed. Ticks from before say nothing about the delay that is needed now.
    since: f64,
    /// The picture is still on its way to the delay that belongs to the new speed.
    turns: bool,
    /// Minimum interpolation reserve and headroom above the usual delay, in real seconds.
    reserve_floor: f64,
    reserve_margin: f64,
    /// When the newest tick was ready, and the usual time between two of them.
    ready: f64,
    usual: f64,
    /// Highest pace at which the poses in hand last until the next tick.
    pace: f64,
    pub even: SlowMotion,
}

impl Playhead {
    pub fn new(now: f64, stamp: f64, tick: f64) -> Self {
        Self {
            shown: stamp,
            motion: 0.,
            motion_rate: 1.,
            now,
            frame: FRAME,
            frame_gap: FRAME,
            delay: tick,
            needs: [0.; SLOTS],
            slot: 0,
            speed: 1.,
            since: f64::MIN,
            turns: false,
            reserve_floor: 0.,
            reserve_margin: 0.,
            ready: now,
            usual: tick,
            pace: 1.,
            even: SlowMotion::default(),
        }
    }
    /// Reserve interpolation room in real seconds so a single late step does not
    /// exhaust poses. Scaled by clock speed in slow motion.
    pub fn set_reserve(&mut self, floor_s: f64, headroom_s: f64) {
        let clean = |s: f64| {
            if s.is_finite() {
                s.clamp(0., PATIENCE)
            } else {
                0.
            }
        };
        self.reserve_floor = clean(floor_s);
        self.reserve_margin = clean(headroom_s);
    }
    /// How much of the care for slow motion the picture needs, from 0 to 1.
    fn slow(&self) -> f64 {
        ((1. - self.motion_rate) / self.even.full).clamp(0., 1.)
    }
    fn target_delay(&self) -> f64 {
        let floor = self.reserve_floor * self.speed;
        let margin = self.reserve_margin * self.speed;
        // A road-speed buffer can afford to retain the space needed for an
        // outlier while the simulation is already losing time.
        let mut delay = self.delay;
        if margin > 0. && self.motion_rate < 0.95 {
            delay = self.needs.iter().copied().fold(delay, f64::max);
        }
        let delay = (delay + margin).max(floor).min(PATIENCE);
        if self.reserve_floor > 0. {
            // One tick may take twice as long as usual.
            (delay + self.slow() * self.usual).min(self.even.slowest)
        } else {
            delay
        }
    }
    /// The clock goes at this speed from `now` on.
    pub fn set_speed(&mut self, speed: f64, now: f64) {
        if speed == self.speed {
            return;
        }
        self.frame *= speed / self.speed;
        self.frame_gap *= speed / self.speed;
        self.usual *= speed / self.speed;
        self.needs = [0.; SLOTS];
        self.motion_rate = 1.;
        (self.speed, self.since, self.turns) = (speed, now, true);
        self.slot = self.slot_at(now);
    }
    fn slot_at(&self, ready: f64) -> i64 {
        (ready / (SLOT * self.speed)) as i64
    }
    /// A tick due at `stamp`, `gap` after the one before it, was ready at
    /// `ready`. Until then only the one before it could be shown.
    pub fn arrived(&mut self, stamp: f64, gap: f64, ready: f64, tick: f64) {
        if stamp - gap < self.since {
            return;
        }
        // One hitch says little about the ticks after it.
        let since = (ready - self.ready).clamp(0., LATE * self.usual);
        self.usual += 0.5 * (since - self.usual);
        self.ready = ready;
        let slot = self.slot_at(ready);
        let place = |slot: i64| slot.rem_euclid(SLOTS as i64) as usize;
        for empty in (self.slot + 1..=slot).take(SLOTS) {
            self.needs[place(empty)] = 0.;
        }
        self.slot = slot;
        let need = &mut self.needs[place(slot)];
        *need = need.max((ready - stamp + gap + 0.001 * self.speed).min(PATIENCE));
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
    /// Sample the reconstructed clock in seconds of simulation. Published
    /// ticks can cover different fractions of their scheduled wall slots.
    pub fn sample(&mut self, now: f64, stamp: f64, latest: f64, rate: f64) -> f64 {
        let last_frame = self.now;
        let elapsed = (now - last_frame).max(0.);
        let stalled = self.reserve_floor > 0.
            && elapsed > LATE * self.frame
            && elapsed > 1.5 * self.frame_gap;
        if elapsed > 0. {
            self.frame_gap = elapsed;
        }
        let dt = if stalled { self.frame } else { elapsed };
        if stamp >= self.since {
            self.motion_rate += (rate - self.motion_rate) * -(-dt / (0.25 * self.speed)).exp_m1();
        }
        let turning = now - self.since < self.speed;
        let (before, cadence) = (self.shown, self.frame);
        let mut shown = self.advance(now, stamp);
        if stalled {
            // One long wait says little about how fast the display goes. It counts as the
            // shortest that is a stall, so that the frames get longer if they keep coming.
            self.frame = self.frame.min(cadence + EVENS * (LATE - 1.) * cadence);
            // Rebase wall time while spending only one frame of motion.
            shown = (now - self.target_delay()).min(stamp).max(before);
            self.shown = shown;
        }
        let goal = if turning {
            (now - self.target_delay()).min(stamp)
        } else {
            shown
        };
        let target = latest + (goal - stamp) * self.motion_rate;
        let step = dt * self.motion_rate;
        let predicted = self.motion + step;
        let correction = (target - predicted) * -(-dt / (NEARER * self.speed)).exp_m1();
        let next = if stalled {
            predicted
        } else if dt > FORGET * self.speed {
            target
        } else if turning {
            predicted + correction
        } else {
            predicted + correction.clamp(-0.1 * step, 0.1 * step)
        };
        let tail = 0.25 * step;
        let remaining = latest - next;
        let limit = if self.reserve_floor > 0.
            && !turning
            && dt <= FORGET * self.speed
            && tail > 0.
            && remaining < tail
        {
            // Spend the last of the reserve gradually if the producer drops
            // behind. A frame still has a real pair of poses to blend.
            latest - tail * (remaining / tail - 1.).exp()
        } else {
            latest
        };
        // In slow motion a few long ticks in a row bring less than the pace of the last second
        // takes, and the picture would stand still before each of them. The poses in hand
        // have to last until the next tick is usually there. That slows the picture evenly,
        // and not at the end of each tick.
        let spare = self.slow() * self.even.spare * self.speed;
        let limit = if self.reserve_floor > 0.
            && !turning
            && !stalled
            && dt > 0.
            && dt <= FORGET * self.speed
            && spare > 1e-4 * self.speed
        {
            let left = (latest - self.motion).max(0.);
            let wait = (self.ready + self.usual - last_frame).max(0.) + spare;
            let eased = -(-dt / (self.even.eases * self.speed)).exp_m1();
            self.pace += ((left / wait).min(self.even.catches_up) - self.pace) * eased;
            let last = -left * (-dt / (0.25 * spare)).exp_m1();
            limit.min(self.motion + last.min(self.pace * dt))
        } else {
            self.pace = 1.;
            limit
        };
        self.motion = next.min(limit).max(self.motion);
        self.motion
    }
    /// The moment to show at `now`, on the scale of the stamps.
    pub fn advance(&mut self, now: f64, newest: f64) -> f64 {
        let dt = (now - self.now).max(0.);
        self.now = self.now.max(now);
        // Smooth only the frame cadence handed back to the scheduler.
        // The pose has to cover the actual elapsed interval.
        self.frame += (dt.clamp(1e-4, 0.1) - self.frame) * EVENS;
        let step = dt;
        let delay = self.target_delay();
        let next = self.shown + step;
        let error = now - delay - next;
        let nearer = error * -(-dt / (NEARER * self.speed)).exp_m1();
        let told = self.needs.iter().any(|need| *need > 0.);
        self.turns &= !told || nearer.abs() > 0.1 * step;
        let next = if error.abs() > 1.5 * FORGET {
            now - delay
        } else if self.turns {
            // The world goes from one speed to the other within a second, and jumps nowhere.
            next + nearer
        } else {
            next + nearer.clamp(-0.1 * step, 0.1 * step)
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
    const REAL: Rate = Rate::Real {
        shortest: 1. / 250.,
        longest: 1. / 30.,
    };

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
        play_turned(rate, Turn::NONE, display, seconds, cost)
    }
    /// Somebody makes the clock go at another speed then.
    #[derive(Clone, Copy)]
    struct Turn {
        at: f64,
        from: f64,
        to: f64,
    }
    impl Turn {
        const NONE: Self = Self {
            at: f64::MAX,
            from: 1.,
            to: 1.,
        };
        fn speed(&self, real: f64) -> f64 {
            if real < self.at { self.from } else { self.to }
        }
        /// What the clock says, and when it says that.
        fn watch(&self, real: f64) -> f64 {
            self.from * real.min(self.at) + self.to * (real - self.at).max(0.)
        }
        fn real(&self, watch: f64) -> f64 {
            let before = (watch / self.from).min(self.at);
            before + (watch - self.from * before) / self.to
        }
    }
    /// Costs and the first of each row are in real time, the rest is in that of the clock.
    fn play_turned(
        rate: Rate,
        turn: Turn,
        display: f64,
        seconds: f64,
        cost: impl Fn(usize, f64) -> f64,
    ) -> (Vec<[f64; 3]>, Schedule) {
        let mut schedule = Schedule::new(0., rate);
        let mut ticks: Vec<[f64; 5]> = Vec::new();
        let mut world = 0.;
        let mut now = 0.;
        while turn.real(now) < seconds {
            let speed = turn.speed(turn.real(now));
            schedule.set_rate(rate, speed / display);
            schedule.set_speed(speed);
            now += schedule.wait(now);
            schedule.begin(now);
            let (stamp, gap, tick) = (schedule.due, schedule.gap, schedule.tick);
            let end = turn.watch(turn.real(now) + cost(ticks.len(), tick));
            schedule.finish(now, end);
            world += tick;
            ticks.push([stamp, gap, end, tick, world]);
            now = end;
        }
        let mut head = Playhead::new(0., 0., TICK);
        let (mut at, mut seen) = (0, 0);
        let mut rows = Vec::new();
        for i in 1..(seconds * display) as usize {
            let real = i as f64 / display;
            let now = turn.watch(real);
            head.set_speed(turn.speed(real), now);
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
            rows.push([real, shown, world - TICK - tick * (1. - alpha)]);
        }
        (rows, schedule)
    }

    /// At road speed even a millisecond is a couple of centimetres. A display
    /// that alternates long and short frames must cover exactly that road,
    /// including when zero or several fresh poses arrive between pictures.
    #[test]
    fn road_speed_matches_each_uneven_frame_at_any_step_rate() {
        for hz in [30., 60., 144.] {
            let step = 1. / hz;
            for display in [30., 60., 144.] {
                let mut head = Playhead::new(0., 0., step);
                let (mut now, mut latest, mut before) = (0., 0., 0.);
                for i in 0..(display * 8.) as usize {
                    let dt = [0.84, 1.04, 1.31, 0.81][i % 4] / display;
                    now += dt;
                    while latest + step + 0.004 <= now {
                        latest += step;
                        head.arrived(latest, step, latest + 0.004, step);
                    }
                    let shown = head.advance(now, latest);
                    if now > 4. {
                        for speed in [60., 82., 100.] {
                            let error = ((shown - before - dt) * speed / 3.6).abs();
                            assert!(
                                error < 0.001,
                                "{speed} km/h at {hz} steps, {display} Hz: {error} m in {dt} s"
                            );
                        }
                    }
                    before = shown;
                }
            }
        }
    }

    /// Run `play_turned`-style replay with an explicit road-speed reserve,
    /// returning `(rows, blend_exhausted, max_delay)`.
    fn play_reserved(
        rate: Rate,
        display: f64,
        seconds: f64,
        reserve: (f64, f64),
        cost: impl Fn(usize, f64) -> f64,
    ) -> (Vec<[f64; 3]>, usize, f64) {
        let mut schedule = Schedule::new(0., rate);
        let mut ticks: Vec<[f64; 6]> = Vec::new();
        let (mut world, mut now) = (0., 0.);
        while now < seconds {
            schedule.set_rate(rate, 1. / display);
            now += schedule.wait(now);
            schedule.begin(now);
            let (stamp, gap, tick) = (schedule.due, schedule.gap, schedule.tick);
            let end = now + cost(ticks.len(), tick);
            schedule.finish(now, end);
            world += tick;
            ticks.push([stamp, gap, end, tick, world, schedule.rate()]);
            now = end;
        }
        let mut head = Playhead::new(0., 0., TICK);
        head.set_reserve(reserve.0, reserve.1);
        let (mut at, mut seen, mut exhausted, mut max_delay) = (0, 0, 0, 0_f64);
        let mut rows = Vec::new();
        for i in 1..(seconds * display) as usize {
            let t = i as f64 / display;
            while ticks.get(seen).is_some_and(|tk| tk[2] <= t) {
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
            let [stamp, _, _, _, available, rate] = ticks[seen - 1];
            let shown = head.sample(t, stamp, available, rate);
            while at + 1 < seen && shown > ticks[at][4] {
                at += 1;
            }
            let [_, _, _, tick, world, _] = ticks[at];
            let alpha = ((shown - world) / tick + 1.).clamp(0., 1.);
            if t > 2. {
                exhausted += usize::from(at + 1 == seen && alpha >= 1. - 1e-9);
                max_delay = max_delay.max(head.target_delay());
            }
            rows.push([t, shown, world - TICK - tick * (1. - alpha)]);
        }
        (rows, exhausted, max_delay)
    }

    /// A single 42.43 ms late step measured at 84 km/h on the Grounds must
    /// never run out of poses or drop displacement on 60 or 240 Hz displays.
    #[test]
    fn a_single_late_step_at_road_speed_never_exhausts_poses_at_60_or_240_hz() {
        for display in [60., 240.] {
            let (rows, exhausted, _) = play_reserved(REAL, display, 6., (0.062, 0.030), |k, _| {
                if k == 180 { 0.04243 } else { 0.011 }
            });
            assert_eq!(exhausted, 0, "ran out of poses at {display} Hz");
            let start = (2. * display) as usize;
            for w in rows[start..].windows(2) {
                let dt = w[1][0] - w[0][0];
                let sim = w[1][2] - w[0][2];
                let error = ((sim - dt) * (84. / 3.6)).abs();
                assert!(
                    error < 0.005,
                    "84 km/h at {display} Hz: {error:.4} m error in {dt:.4} s (sim {sim:.4} s)"
                );
            }
            // Overloaded slow motion (Divide-like 45 ms mean with a 65 ms late step)
            // keeps moving smoothly without exhausting poses.
            let (slow_rows, slow_exhausted, _) =
                play_reserved(REAL, display, 8., (0.062, 0.030), |k, _| {
                    if k == 100 { 0.065 } else { 0.045 }
                });
            assert_eq!(
                slow_exhausted, 0,
                "overloaded Divide starved at {display} Hz"
            );
            let [lo, hi] = speeds(&slow_rows[(3. * display) as usize..]);
            assert!(
                lo > 0.5 && hi < 0.95,
                "overloaded Divide uneven at {display} Hz: {lo}..{hi}"
            );
            // Parked or walking (zero reserve) adds no extra control latency.
            let (_, _, idle_delay) = play_reserved(REAL, display, 4., (0., 0.), |_, _| 0.011);
            assert!(
                idle_delay < 0.035,
                "idle delay {idle_delay:.4} s at {display} Hz"
            );
        }
    }

    #[test]
    fn the_divide_drive_keeps_moving_at_its_actual_pace() {
        // Measured tick costs from the Divide field route at road speed.
        // Each includes the step, the previous picture wait, and the next picture read.
        const COST_MS: [f64; 59] = [
            34.4, 38.6, 35.9, 34.8, 41.6, 36.9, 36.6, 35.2, 41.3, 38.4, 54.2, 46.0, 55.7, 35.4,
            39.6, 39.8, 46.3, 42.2, 44.0, 35.4, 28.2, 26.9, 27.4, 28.5, 29.0, 33.0, 42.7, 36.6,
            48.7, 35.5, 33.1, 34.3, 41.5, 37.0, 50.1, 38.2, 39.2, 39.0, 32.7, 34.6, 40.0, 49.1,
            38.5, 32.8, 38.0, 36.5, 37.8, 41.4, 41.0, 39.3, 37.9, 38.2, 40.1, 110.5, 34.0, 35.5,
            35.8, 42.9, 52.5,
        ];
        for display in [60., 144.] {
            let (rows, _, _) = play_reserved(REAL, display, 24., (0.062, 0.030), |k, _| {
                COST_MS[k % COST_MS.len()] * 1e-3
            });
            let steady = &rows[(8. * display) as usize..];
            let first = steady[0];
            let last = steady[steady.len() - 1];
            let mean = (last[2] - first[2]) / (last[0] - first[0]);
            assert!((0.75..0.9).contains(&mean), "{mean} simulated s/s");
            let off = steady
                .windows(2)
                .filter(|w| {
                    let wanted = (w[1][0] - w[0][0]) * mean;
                    (w[1][2] - w[0][2] - wanted).abs() > 0.2 * wanted
                })
                .count();
            assert!(
                off * 100 < steady.len(),
                "{off} of {} frames uneven at {display} Hz (rate {mean})",
                steady.len() - 1
            );
        }
    }

    /// What each tick of two recorded drives took on the thread of the world, with the read of
    /// the picture. The game ran at half and at three quarters of real time.
    const RECORDED_MS: [[f64; 96]; 2] = [
        [
            65.4, 51.7, 60.6, 72.6, 74.2, 59.7, 69.2, 60.6, 93.7, 86.5, 51.5, 68.1, 73.4, 73.9,
            75.3, 91.2, 53.8, 49.5, 75.7, 85.2, 64.9, 71.5, 68.5, 51.1, 73.2, 77.5, 87.1, 59.9,
            78.1, 73.0, 80.0, 62.5, 61.2, 73.4, 71.8, 66.3, 79.9, 72.5, 61.8, 78.7, 126.9, 57.1,
            138.5, 65.2, 68.8, 77.1, 72.2, 71.2, 72.2, 76.4, 58.6, 66.4, 65.8, 88.3, 63.2, 73.7,
            66.8, 71.1, 70.6, 57.9, 73.5, 65.9, 63.1, 64.6, 73.9, 66.4, 77.6, 66.1, 111.9, 77.3,
            65.7, 68.4, 64.1, 58.5, 59.1, 63.7, 51.9, 49.1, 58.1, 63.2, 53.8, 62.8, 55.8, 45.2,
            67.1, 49.8, 53.8, 66.9, 63.6, 56.2, 54.8, 68.4, 64.1, 59.2, 66.3, 67.0,
        ],
        [
            51.2, 46.1, 45.3, 65.4, 74.3, 57.5, 69.9, 58.2, 55.0, 64.6, 33.9, 58.2, 64.6, 50.1,
            47.9, 56.2, 37.3, 40.4, 49.2, 42.5, 42.5, 43.2, 46.9, 33.5, 38.7, 30.5, 49.2, 35.6,
            47.7, 44.6, 31.2, 32.9, 33.7, 29.3, 38.6, 41.9, 45.4, 31.9, 42.3, 39.4, 41.6, 46.7,
            43.3, 42.3, 36.7, 32.4, 36.0, 42.7, 37.6, 32.9, 31.9, 30.7, 30.1, 28.8, 38.6, 34.0,
            39.7, 38.8, 36.9, 34.0, 42.3, 35.2, 38.8, 58.9, 45.8, 43.8, 58.1, 44.2, 44.2, 33.9,
            40.3, 48.1, 43.8, 41.5, 29.8, 41.0, 33.7, 28.5, 36.5, 56.1, 40.2, 40.3, 43.4, 35.5,
            31.1, 42.7, 36.3, 60.6, 41.6, 31.4, 31.2, 30.1, 23.9, 29.1, 32.2, 35.5,
        ],
    ];

    /// "Going fast shows you move in distinct steps": after a few long ticks in a row
    /// the picture stood still before each one and then went on at full pace.
    #[test]
    fn a_recorded_slow_drive_never_stands_still_between_ticks() {
        for costs in RECORDED_MS {
            for display in [60., 144.] {
                // At 7 m/s, at 10 m/s and at full speed.
                for reserve in [(0.008, 0.004), (0.0335, 0.016), (0.062, 0.030)] {
                    let (rows, _, _) = play_reserved(REAL, display, 24., reserve, |k, _| {
                        costs[k % costs.len()] * 1e-3
                    });
                    let steady = &rows[(4. * display) as usize..];
                    let (first, last) = (steady[0], steady[steady.len() - 1]);
                    let mean = (last[2] - first[2]) / (last[0] - first[0]);
                    let pace: Vec<_> = steady
                        .windows(2)
                        .map(|w| (w[1][2] - w[0][2]) * display / mean)
                        .collect();
                    let still = pace.iter().filter(|v| **v < 0.05).count();
                    // From one picture of a 60 Hz display to the next.
                    let turns = (pace.iter().zip(&pace[(display / 60.) as usize..]))
                        .map(|(a, b)| (a - b).abs())
                        .fold(0., f64::max);
                    assert!(
                        still == 0 && turns < 0.3,
                        "{display} Hz, reserve {reserve:?}: {still} frames stand still, \
                         and the pace changes by {turns:.2} at once"
                    );
                }
            }
        }
    }

    /// The care for slow motion never holds back a picture that has poses enough.
    #[test]
    fn a_world_just_below_real_time_catches_up_after_a_stall_of_the_display() {
        for display in [60., 144.] {
            for rate in [0.98, 0.95] {
                let mut head = Playhead::new(0., 0., TICK);
                head.set_reserve(0.062, 0.030);
                let (mut now, mut stamp, mut latest) = (0., 0., 0.);
                let mut left = Vec::new();
                for i in 0..(8. * display) as usize {
                    now += if i == (4. * display) as usize {
                        0.2
                    } else {
                        1. / display
                    };
                    while stamp + TICK + 0.004 <= now {
                        stamp += TICK;
                        latest += rate * TICK;
                        head.arrived(stamp, TICK, stamp + 0.004, rate * TICK);
                    }
                    left.push(latest - head.sample(now, stamp, latest, rate));
                }
                let at = |seconds: f64| left[(seconds * display) as usize - 1];
                let (before, after) = (at(4.), at(7.));
                assert!(
                    after < before + 0.03,
                    "{display} Hz at rate {rate}: {before:.3} s in hand before, {after:.3} after"
                );
            }
        }
    }

    #[test]
    fn sustained_late_ticks_do_not_stop_the_picture_on_entry() {
        for display in [60., 144.] {
            let (rows, exhausted, _) = play_reserved(REAL, display, 6., (0.062, 0.030), |k, _| {
                if k < 180 {
                    0.011
                } else {
                    0.041 + (k % 4) as f64 * 0.006
                }
            });
            assert_eq!(exhausted, 0, "the picture ran out of poses at {display} Hz");
            let tail = &rows[(2. * display) as usize..];
            assert!(tail.windows(2).all(|w| w[1][2] > w[0][2]));
        }
    }

    #[test]
    fn the_first_ten_frames_after_a_display_stall_keep_the_driving_reserve() {
        let mut failures = Vec::new();
        for display in [60., 144.] {
            let frame = 1. / display;
            for stall in [0.05_f64, 0.1, 0.25, 0.5] {
                let mut head = Playhead::new(0., 0., TICK);
                head.set_reserve(0.062, 0.030);
                let (mut stamp, mut latest, mut shown) = (0., 0., 0.);
                let mut publish = |head: &mut Playhead, until: f64| {
                    while stamp + TICK <= until + 1e-9 {
                        stamp += TICK;
                        latest += TICK;
                        head.arrived(stamp, TICK, stamp, TICK);
                    }
                    (stamp, latest)
                };
                for i in 1..=(4. * display) as u32 {
                    let now = f64::from(i) * frame;
                    let (stamp, latest) = publish(&mut head, now);
                    shown = head.sample(now, stamp, latest, 1.);
                }
                // The simulation can fill at most 100 ms of new poses
                // while the display is stalled. Then its wall clock skips
                // to where it can continue publishing.
                let (stamp, latest) = publish(&mut head, 4. + stall.min(0.1));
                let (mut stamp, mut latest) = (stamp, latest);
                let cadence = head.frame;
                for i in 0..10 {
                    let now = 4. + stall + f64::from(i) * frame;
                    if i > 0 && latest + TICK <= 4. + stall.min(0.1) + f64::from(i) * frame + 1e-9 {
                        latest += TICK;
                        stamp = now;
                        head.arrived(stamp, TICK, now, TICK);
                    }
                    let next = head.sample(now, stamp, latest, 1.);
                    let moved = next - shown;
                    let buffered = latest - next;
                    assert!(
                        (head.frame / cadence - 1.).abs() < 0.16,
                        "a wait of {stall} s makes frames of {cadence} s into {}",
                        head.frame
                    );
                    if !(0.8 * frame..=1.2 * frame).contains(&moved) || buffered < 2. * TICK {
                        failures.push((display, stall, i + 1, moved, buffered));
                    }
                    shown = next;
                }
            }
        }
        assert!(
            failures.is_empty(),
            "(Hz, stall, frame, moved, reserve): {failures:?}"
        );
    }

    #[test]
    fn alternating_long_frames_do_not_accumulate_playback_lag() {
        let mut head = Playhead::new(0., 0., TICK);
        head.set_reserve(0.062, 0.030);
        let (mut now, mut stamp, mut shown) = (0., 0., 0.);
        for i in 0..600 {
            now += if i % 2 == 0 { TICK } else { 4. * TICK };
            while stamp + TICK <= now + 1e-9 {
                stamp += TICK;
                head.arrived(stamp, TICK, stamp, TICK);
            }
            shown = head.sample(now, stamp, stamp, 1.);
        }
        assert!(
            stamp - shown < 0.15,
            "{:.3} s of lag after {now:.3} s",
            stamp - shown
        );
    }

    #[test]
    fn the_motion_reserve_follows_a_change_to_slow_motion() {
        let mut head = Playhead::new(0., 0., TICK);
        head.set_reserve(0.062, 0.030);
        let turn = Turn {
            at: 4.,
            from: 1.,
            to: 0.0625,
        };
        let mut schedule = Schedule::new(0., SIXTY);
        let (mut now, mut world) = (0., 0.);
        let mut ticks = Vec::new();
        while turn.real(now) < 8. {
            schedule.set_speed(turn.speed(turn.real(now)));
            now += schedule.wait(now);
            let end = turn.watch(turn.real(now) + 0.050);
            world += TICK;
            ticks.push([schedule.due, schedule.gap, end, world, schedule.rate()]);
            schedule.finish(now, end);
            now = end;
        }
        let mut seen = 0;
        let mut samples = [[0.; 2]; 2];
        for k in 1..=8 * 144 {
            let real = f64::from(k) / 144.;
            let now = turn.watch(real);
            let speed = turn.speed(real);
            head.set_speed(speed, now);
            while ticks.get(seen).is_some_and(|tick| tick[2] <= now) {
                let [stamp, gap, ready, ..] = ticks[seen];
                head.arrived(stamp, gap, ready, TICK);
                seen += 1;
            }
            if seen == 0 {
                continue;
            }
            let [stamp, _, _, latest, rate] = ticks[seen - 1];
            let shown = head.sample(now, stamp, latest, rate);
            if k == 5 * 144 {
                samples[0] = [shown, latest - shown];
            } else if k == 8 * 144 {
                samples[1] = [shown, latest - shown];
            }
        }
        let [[first, reserve], [last, _]] = samples;
        assert!(reserve < 2. * TICK, "{reserve:.4} s behind after 1 second");
        let wanted = 3. * turn.to;
        assert!(
            (last - first - wanted).abs() < TICK,
            "shown {:.4} s instead of {wanted:.4}",
            last - first
        );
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

    /// A tick costs 3 ms and 0.3 ms more for each ms that it covers, more or less.
    #[test]
    fn a_real_tick_covers_the_time_since_the_last_one() {
        for slower in [0.5, 1., 2.] {
            let cost = |k: usize, tick: f64| {
                slower * (0.7 + 0.6 * ((k * 7919) % 100) as f64 / 100.) * (0.003 + 0.3 * tick)
            };
            for display in [60., 144., 240.] {
                let (rows, schedule) = play_at(REAL, display, 20., cost);
                assert!(
                    (schedule.rate() - 1.).abs() < 1e-9,
                    "{} at {slower}",
                    schedule.rate()
                );
                let [lo, hi] = speeds(&rows[(8. * display) as usize..]);
                assert!(
                    lo > 0.9 && hi < 1.1,
                    "{lo} to {hi} on {display} Hz at {slower}"
                );
                let [now, _, world] = rows[rows.len() - 1];
                assert!((now - world - TICK) < 0.05, "{} s behind", now - world);
            }
        }
    }

    /// A hitch is over once the ticks after it have made up for it.
    #[test]
    fn real_ticks_catch_up_after_a_hitch() {
        let (rows, schedule) = play_at(REAL, 144., 12., |k, _| if k == 400 { 0.1 } else { 0.006 });
        assert!(schedule.rate() > 0.9999, "{}", schedule.rate());
        let behind = |r: &[f64; 3]| r[0] - r[2];
        let hitch = rows
            .iter()
            .position(|r| behind(r) > 2. * behind(&rows[300]))
            .expect("it is seen");
        let calm = rows[hitch..]
            .iter()
            .find(|r| behind(r) < 1.3 * behind(&rows[300]))
            .expect("it ends");
        // The picture makes up a tenth of the time that passes, so 0.1 s take a second.
        assert!(
            calm[0] - rows[hitch][0] < 1.2,
            "{} s",
            calm[0] - rows[hitch][0]
        );
    }

    /// Nobody sees more ticks than frames, and no law is asked for more than it can.
    #[test]
    fn real_ticks_are_as_short_as_frames_and_as_long_as_the_laws_allow() {
        let mean = |display: f64, cost: f64| {
            let (_, schedule) = play_at(REAL, display, 10., |_, _| cost);
            (schedule.tick, schedule.rate())
        };
        for display in [60., 120., 144., 240.] {
            let part = mean(display, 0.002).0 * display;
            assert!(
                part <= 1. && part > 0.95,
                "{part} of a frame at {display} Hz"
            );
        }
        assert!((mean(500., 0.001).0 - 1. / 250.).abs() < 1e-4);
        assert!((mean(144., 0.012).0 - 0.012).abs() < 1e-4);
        // Then the game slows down, evenly.
        let (tick, rate) = mean(60., 0.05);
        assert!(
            (tick - 1. / 30.).abs() < 1e-4 && (rate - 2. / 3.).abs() < 0.01,
            "{tick} s, {rate}"
        );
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

    /// The picture trails by as much as it does in a game that always ran like this, and
    /// nobody sees how it gets there: the world goes on, never faster than before.
    #[test]
    fn a_second_after_another_speed_the_controls_are_as_quick_as_ever() {
        let speeds = [(1., 0.25), (1., 0.0625), (0.25, 0.0625), (0.0625, 1.)];
        for (from, to) in speeds {
            for rate in [REAL, SIXTY] {
                for (display, cost) in [
                    (60., 0.004),
                    (60., 0.012),
                    (60., 0.025),
                    (144., 0.004),
                    (144., 0.012),
                    (144., 0.025),
                ] {
                    let turn = Turn { at: 5., from, to };
                    let (rows, _) = play_turned(rate, turn, display, 60., |_, _| cost);
                    let case = format!("{from} to {to}, {display} Hz, {cost} s, {rate:?}");
                    let trails = |at: f64| {
                        let rows = rows.iter().filter(|r| (at..at + 1.).contains(&r[0]));
                        let late = rows.map(|r| (turn.watch(r[0]) - r[1]) / to);
                        late.fold(0., f64::max)
                    };
                    // A machine that is too slow for the game may take longer.
                    let by = if cost > TICK { 3.5 } else { 1. };
                    let [soon, usual] = [turn.at + by, 58.].map(trails);
                    assert!(
                        soon < 1.25 * usual + 0.005,
                        "{soon:.3} s late after {by} s, and {usual:.3} in the end: {case}"
                    );
                    let after = rows.iter().position(|r| r[0] > turn.at).expect("a frame");
                    let [lo, hi] = self::speeds(&rows[after..]);
                    assert!(
                        lo >= 0. && hi < 1.1 * from.max(to),
                        "the world goes at {lo} to {hi}: {case}"
                    );
                    let still = rows[after..]
                        .windows(2)
                        .filter(|w| w[1][2] == w[0][2])
                        .count();
                    assert!(
                        (still as f64) < 0.1 * display,
                        "it stands still for {still} frames: {case}"
                    );
                }
            }
        }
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
