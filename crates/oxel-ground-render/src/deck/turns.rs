//! When each state of the clouds shows. The picture lies between two of them and never
//! jumps: later clouds follow from one state to the next, other clouds fade in, and so
//! they do when the clock goes back or leaps ahead.
use crate::skylight::ease;

/// Seconds in which other clouds fade in, and in which the last ones of a sky that clears
/// go.
pub const FADES: f64 = 3.;
/// Seconds in which the picture gets to the state on its way when it has to hurry, and in
/// which the same clouds come to stand in another light.
pub const RUSH: f64 = 1.;

/// What a picture knows about the sky.
#[derive(Clone, Copy, Debug)]
pub struct Moment {
    /// Seconds of the sky, and of any clock in front of the screen.
    pub clock: f64,
    pub time: f64,
    /// From one state to the next, s of the sky.
    pub stretch: f64,
    pub cloudy: bool,
    /// Something blows at them.
    pub blown: bool,
    /// The weather is another one than when somebody last asked for a state, or only the
    /// sun stands elsewhere.
    pub other: bool,
    pub relit: bool,
}
/// Where the states come from, and where they go.
pub trait Studio<M> {
    /// Wants one for a time of the sky. The clouds live on for so many seconds until then.
    /// `spare` is one that nobody needs any more.
    fn ask(&mut self, then: f64, lives: f64, spare: Option<M>);
    /// The one that was asked for, and whether it has other clouds than the one before.
    fn take(&mut self, wait: bool) -> Option<(M, bool)>;
    /// It is the later end of the picture's way now, and the one before the earlier.
    fn show(&mut self, state: &M);
}

pub struct State<M> {
    /// Of the sky, when they are like that.
    clock: f64,
    /// Seconds to fade in, if it is not simply a later one.
    fades: Option<f64>,
    pub what: M,
}
struct Fade {
    since: f64,
    lasts: f64,
    from: f64,
}
pub struct Turns<M> {
    /// The state before the picture and the one after it.
    pub ends: [Option<State<M>>; 2],
    /// The one after that, ready.
    next: Option<State<M>>,
    /// When the one that is being made will be, and whether only its light is another.
    asked: Option<(f64, bool)>,
    /// Going on by the clock of the screen and not by that of the sky.
    fade: Option<Fade>,
    /// How far the picture is on the way.
    pub share: f64,
    /// How much of the clouds is there, less than 1 while the sky clears.
    pub left: f64,
    seen: f64,
    /// There was one already.
    ever: bool,
}
impl<M> Default for Turns<M> {
    fn default() -> Self {
        Self {
            ends: [None, None],
            next: None,
            asked: None,
            fade: None,
            share: 0.,
            left: 1.,
            seen: 0.,
            ever: false,
        }
    }
}

impl<M> Turns<M> {
    /// Brings the picture to a moment. Who waits gets the same one in each run.
    pub fn go(&mut self, now: Moment, wait: bool, studio: &mut impl Studio<M>) {
        let passed = (now.time - self.seen).max(0.);
        self.seen = now.time;
        if !now.cloudy {
            self.left -= passed / FADES;
            if self.left <= 0. || self.ends[1].is_none() {
                (self.ends, self.next, self.fade) = ([None, None], None, None);
                (self.share, self.left) = (0., 1.);
            }
            return;
        }
        self.left = (self.left + passed / FADES).min(1.);
        self.keep_up(now);
        let stretch = now.stretch;
        if self.ends[1].is_none() && self.next.is_none() && self.asked.is_none() {
            studio.ask(now.clock, stretch, None);
            self.asked = Some((now.clock, false));
        }
        let (mut old, mut hurries) = (now.other || now.relit, false);
        loop {
            let done = match (&self.ends[1], &self.fade) {
                (None, _) => true,
                (_, Some(fade)) => !(0. ..fade.lasts).contains(&(now.time - fade.since)),
                (Some(end), None) => now.clock >= end.clock,
            };
            if let Some((clock, relit)) = self.asked {
                let made = if !wait || done || hurries || old {
                    studio.take(wait)
                } else {
                    None
                };
                if let Some((what, new)) = made {
                    self.asked = None;
                    let fades = if new {
                        Some(FADES)
                    } else {
                        relit.then_some(RUSH)
                    };
                    self.next = Some(State { clock, fades, what });
                }
            }
            // Nobody waits for more of the old weather when it has become another one.
            if let Some(next) = self.next.take_if(|next| old && next.fades.is_none()) {
                // They have lived until then already.
                studio.ask(next.clock, 0., Some(next.what));
                self.asked = Some((next.clock, now.relit));
                (old, hurries) = (false, true);
                continue;
            }
            if !done {
                let other = self.next.as_ref().is_some_and(|next| next.fades.is_some());
                if other && self.fade.is_none() {
                    // First to where the picture is going.
                    self.fade = Some(Fade {
                        since: now.time,
                        lasts: RUSH,
                        from: self.share,
                    });
                }
                break;
            }
            let Some(mut next) = self.next.take() else {
                break;
            };
            let first = self.ends[1].is_none();
            let fades = next.fades.or(first.then_some(FADES));
            // Whoever waits for the first picture wants to see something in it.
            let fades = fades.filter(|_| self.ever || !wait);
            self.fade = fades.map(|lasts| Fade {
                since: now.time,
                lasts,
                from: 0.,
            });
            self.ever = true;
            // The picture has come to the one before. If the next one is late, the way to
            // it is as long as ever, and nothing jumps.
            if let Some(before) = &mut self.ends[1] {
                before.clock = now.clock;
            }
            if next.clock < now.clock + 0.5 * stretch && !first {
                next.clock = now.clock + stretch;
            }
            self.ends.swap(0, 1);
            studio.show(&next.what);
            let then = next.clock + stretch;
            let spare = self.ends[1].replace(next).map(|state| state.what);
            studio.ask(then, stretch, spare);
            self.asked = Some((then, false));
            old = false;
            if !wait || !first {
                break;
            }
        }
        let [before, Some(after)] = &self.ends else {
            return;
        };
        self.share = match (before, &self.fade) {
            (_, Some(fade)) => {
                let done = ease((now.time - fade.since).max(0.), [0., fade.lasts]);
                fade.from + (1. - fade.from) * done
            }
            (None, None) => 1.,
            (Some(a), None) => {
                let way = (after.clock - a.clock).max(1e-6);
                ((now.clock - a.clock) / way).clamp(0., 1.)
            }
        };
    }
    /// What was made for another clock, another pace or calmer air comes when it should
    /// now, and the picture goes on from where it is.
    fn keep_up(&mut self, now: Moment) {
        let Moment { clock, stretch, .. } = now;
        let far = 2.5 * stretch.max(8.);
        let astray = match &self.ends {
            [Some(a), Some(b)] => clock < a.clock - 1. || b.clock > clock + far,
            [None, Some(b)] => (b.clock - clock).abs() > far,
            _ => false,
        };
        let later = if astray && let Some(end) = &mut self.ends[1] {
            end.clock = clock;
            self.fade.get_or_insert(Fade {
                since: now.time,
                lasts: FADES,
                from: self.share,
            });
            clock + stretch
        } else if now.blown
            && self.fade.is_none()
            && let [Some(a), Some(b)] = &mut self.ends
            && b.clock > clock + stretch
        {
            b.clock = clock + stretch * (1. - self.share);
            a.clock = b.clock - stretch;
            b.clock + stretch
        } else {
            return;
        };
        if let Some(next) = &mut self.next {
            next.clock = later;
        }
        if let Some((asked, _)) = &mut self.asked {
            *asked = later;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Clouds that are one number, which grows by 1 each 10 s of the sky and by 100 with
    /// each other weather. What shows is a mean of two of them.
    #[derive(Default)]
    struct Lab {
        now: f64,
        new: bool,
        made: Option<(f64, bool)>,
        /// Pictures until the next one is ready.
        late: usize,
        waits: usize,
        shown: usize,
    }
    impl Studio<f64> for Lab {
        fn ask(&mut self, _: f64, lives: f64, _: Option<f64>) {
            self.now += 0.1 * lives + if self.new { 100. } else { 0. };
            self.made = Some((self.now, self.new));
            (self.new, self.waits) = (false, self.late);
        }
        fn take(&mut self, wait: bool) -> Option<(f64, bool)> {
            if self.waits > 0 && !wait {
                self.waits -= 1;
                return None;
            }
            self.made.take()
        }
        fn show(&mut self, _: &f64) {
            self.shown += 1;
        }
    }
    struct Run {
        turns: Turns<f64>,
        lab: Lab,
        now: Moment,
        pace: f64,
        seen: Vec<f64>,
    }
    impl Run {
        fn new(pace: f64, late: usize) -> Self {
            Self {
                turns: Turns::default(),
                lab: Lab {
                    late,
                    ..Lab::default()
                },
                now: Moment {
                    clock: 1e5,
                    time: 7.,
                    stretch: 8f64.max(pace),
                    cloudy: true,
                    blown: false,
                    other: false,
                    relit: false,
                },
                pace,
                seen: Vec::new(),
            }
        }
        fn play(&mut self, seconds: f64, wait: bool) {
            for _ in 0..(60. * seconds) as usize {
                self.now.clock += self.pace / 60.;
                self.now.time += 1. / 60.;
                self.turns.go(self.now, wait, &mut self.lab);
                (self.now.other, self.now.relit) = (false, false);
                let of = |end: usize| self.turns.ends[end].as_ref().map_or(0., |s| s.what);
                let share = self.turns.share;
                self.seen
                    .push(self.turns.left * (of(0) * (1. - share) + of(1) * share));
            }
        }
        /// The largest step from one picture to the next.
        fn jump(&self) -> f64 {
            let steps = self.seen.windows(2).map(|w| (w[1] - w[0]).abs());
            steps.fold(0., f64::max)
        }
        fn last(&self) -> f64 {
            *self.seen.last().unwrap()
        }
    }

    /// At any pace, and if the states are ready late.
    #[test]
    fn clouds_go_on_steadily() {
        for (pace, late) in [(1., 0), (1., 40), (60., 0), (60., 100), (1000., 30)] {
            let mut run = Run::new(pace, late);
            run.play(20., false);
            run.seen.clear();
            let from = run.lab.shown;
            run.play(30., false);
            assert!(run.lab.shown > from + 1, "{pace} {late}");
            // Never faster than the sky, but for a state that had to wait.
            let step = 0.1 * pace / 60.;
            assert!(run.jump() < 1.5 * step, "{pace} {late}: {}", run.jump());
            assert!(run.seen.windows(2).all(|w| w[1] >= w[0] - 1e-9));
        }
    }

    /// Whatever happens to the weather, the clock and the pace: no picture differs much
    /// from the one before, and the other clouds are there soon.
    #[test]
    fn nothing_jumps() {
        for wait in [false, true] {
            for pace in [1., 60., 1000.] {
                let mut run = Run::new(pace, 5);
                run.play(20., wait);
                run.seen.clear();
                let mut soon = |change: &dyn Fn(&mut Run), name: &str| {
                    change(&mut run);
                    run.play(9., wait);
                    let growth = 0.1 * run.pace / 60.;
                    let jump = run.jump();
                    assert!(jump < 100. * 0.012 + 2. * growth, "{name} {pace} {jump}");
                    let last = run.last();
                    run.seen.clear();
                    last
                };
                let was = soon(&|_| (), "nothing");
                let new = soon(
                    &|run| (run.now.other, run.lab.new) = (true, true),
                    "other weather",
                );
                assert!(new > was + 95., "{pace} {wait}: {was} {new}");
                let back = soon(&|run| run.now.clock -= 4e4, "back");
                assert!(back >= new - 1.);
                soon(&|run| run.now.clock += 4e4, "ahead");
                soon(&|run| run.now.relit = true, "light");
                soon(&|run| (run.pace, run.now.stretch) = (1., 8.), "slower");
                let shown = run.lab.shown;
                run.play(12., wait);
                assert!(run.lab.shown > shown, "it went on after all that");
            }
        }
    }

    /// The last clouds of a sky that clears dissolve, and so do the next ones come.
    #[test]
    fn a_sky_clears_softly() {
        let mut run = Run::new(1., 5);
        run.play(20., false);
        run.seen.clear();
        let some = run.turns.ends[1].as_ref().unwrap().what;
        run.now.cloudy = false;
        run.play(4., false);
        assert!(run.last() == 0. && run.jump() < 0.02 * some);
        run.now.cloudy = true;
        run.play(8., false);
        assert!(run.last() > 0.9 * some && run.jump() < 0.02 * run.last());
    }

    /// While something blows there are more states, from the next picture on.
    #[test]
    fn a_blow_shows_soon() {
        let mut run = Run::new(1., 5);
        run.play(17., false);
        run.seen.clear();
        let shown = run.lab.shown;
        (run.now.blown, run.now.stretch) = (true, 2.);
        run.play(8., false);
        assert!(run.lab.shown >= shown + 3);
        assert!(run.jump() < 0.02, "{}", run.jump());
    }
}
