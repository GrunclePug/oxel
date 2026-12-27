//! How long steps are. All steps of a graph come from one ladder: its tick
//! times a power of two. So any two systems meet at the end of the longer
//! step, whatever the tick is.
use crate::{Keep, Tape, Time};

/// Seconds in the usual tick.
pub const TICK: f64 = 1. / 60.;

/// Rungs above and below the tick.
const RUNGS: i8 = 8;
pub(crate) const PARTS: i64 = 1 << RUNGS;

/// For how long a system steps, or a part of one.
///
/// A law says up to which step it holds, and takes the longest one of the
/// ladder below that, however long the tick is: [`Step::within`]. What belongs
/// to the tick itself is on a rung of its own: [`Step::new`].
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd, serde::Serialize, serde::Deserialize)]
pub struct Step {
    most: f64,
    rung: Option<i8>,
}
impl Step {
    /// The tick times 2^n.
    pub const fn new(n: i8) -> Self {
        assert!(
            n >= -6 && n <= 6,
            "a step is the tick times 2^n with n from -6 to 6"
        );
        Self {
            most: f64::INFINITY,
            rung: Some(n),
        }
    }
    /// The longest one that is not longer than `seconds`.
    pub const fn within(seconds: f64) -> Self {
        assert!(seconds >= TICK / 64., "no step is that short");
        Self {
            most: seconds,
            rung: None,
        }
    }
}

impl Keep for Step {
    fn keep(&mut self, tape: &mut Tape) {
        self.most.keep(tape);
        self.rung.keep(tape);
    }
}

/// The tick of a graph and the moment from which its steps count.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Ladder {
    part: i64,
    from: i64,
}
impl Default for Ladder {
    fn default() -> Self {
        Self::new(TICK, Time(0))
    }
}
impl Ladder {
    /// Ticks of this many seconds from a moment on. It goes to the nearest
    /// length that a [`Time`] can count, which is exact for all usual rates.
    pub fn new(tick: f64, from: Time) -> Self {
        let part = (tick * Time::SECOND as f64 / PARTS as f64).round();
        assert!(
            (1. ..=(10 * Time::SECOND) as f64).contains(&part),
            "no tick is {tick} s long"
        );
        Self {
            part: part as i64,
            from: from.0,
        }
    }
    /// Seconds in a tick.
    pub fn tick(self) -> f64 {
        Time(self.length(0)).seconds()
    }
    /// The same moment so many ticks later.
    pub fn after(self, t: Time, ticks: i64) -> Time {
        Time(t.0 + ticks * self.length(0))
    }
    /// The first moment from `t` on at which such a step begins, if all went on
    /// its grid.
    pub fn next(self, step: Step, t: Time) -> Time {
        Time(self.grid(self.rung(step), t.0))
    }
    /// The rung of a step, from the shortest one, 0, upwards.
    pub(crate) fn rung(self, step: Step) -> u8 {
        let n = step.rung.unwrap_or_else(|| {
            // A hair more, so that a law for 1/60 s takes a tick of 1/60 s.
            let n = (step.most * (1. + 1e-9) / self.tick()).log2().floor();
            n.clamp(f64::from(-RUNGS), f64::from(RUNGS)) as i8
        });
        (n + RUNGS) as u8
    }
    pub(crate) fn from(self) -> i64 {
        self.from
    }
    pub(crate) fn length(self, n: i8) -> i64 {
        self.part << (n + RUNGS)
    }
    pub(crate) fn reach(self, rung: u8) -> i64 {
        self.part << rung
    }
    /// When a step that begins at `now` ends: after its own length, or earlier
    /// to come onto the grid of that length.
    pub(crate) fn end(self, rung: u8, now: i64) -> i64 {
        let at = now - self.from;
        // Whoever was in the middle of a step when the tick changed comes to the
        // new grid: a step of several ticks ends with one of them, and a short one
        // takes one or two more. None is shorter than a quarter.
        let own = self.reach(rung).min(self.length(0));
        let over = at.rem_euclid(own);
        if over > 0 && self.reach(rung) > self.length(0) {
            return now - over + self.reach(rung);
        }
        if over > 0 {
            let left = own - over;
            return now + if 4 * left < own { left + own / 2 } else { left };
        }
        let at = at / self.part;
        if at == 0 {
            now + self.reach(rung)
        } else {
            now + self.reach(rung).min(self.part * at.isolate_lowest_one())
        }
    }
    /// The first moment from `t` on at which such a step can begin.
    pub(crate) fn grid(self, rung: u8, t: i64) -> i64 {
        t + (self.from - t).rem_euclid(self.reach(rung))
    }
}
impl Keep for Ladder {
    fn keep(&mut self, tape: &mut Tape) {
        self.part.keep(tape);
        self.from.keep(tape);
    }
}
