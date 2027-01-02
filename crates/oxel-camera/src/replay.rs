//! Sample a recorded drive in seconds, independently of the display or a wall clock.
//! Events go to the first tick whose midpoint lies strictly after their time.

/// The time spanned by a simulation tick. Tick zero starts at time zero.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tick {
    pub number: u32,
    pub seconds: f64,
    pub midpoint: f64,
}
impl Tick {
    /// Consume only the prefix due now, preserving the recorded order at ties.
    pub fn events<'a, T>(&self, remaining: &mut &'a [T], time: impl Fn(&T) -> f64) -> &'a [T] {
        let count = remaining
            .iter()
            .take_while(|event| time(event) < self.midpoint)
            .count();
        let (due, later) = remaining.split_at(count);
        *remaining = later;
        due
    }
}

/// Replay the duration of `frames` steps of `seconds` each. When testing with
/// uneven steps, stop at the same duration to within half the last step.
pub fn ticks(frames: u32, seconds: f64, uneven: bool) -> impl Iterator<Item = Tick> {
    assert!(seconds.is_finite() && seconds > 0.);
    let mut passed = 0.;
    (0..=u32::MAX).map_while(move |number| {
        let step = if uneven { varied(number) } else { seconds };
        let midpoint = if uneven {
            passed + 0.5 * step
        } else {
            (f64::from(number) + 0.5) * step
        };
        if midpoint > f64::from(frames) * seconds {
            return None;
        }
        passed += step;
        Some(Tick {
            number,
            seconds: step,
            midpoint,
        })
    })
}

/// Choose evenly spaced frames and always keep the end of the run.
pub fn keep(frame: u32, first: u32, last: u32, every: u32) -> bool {
    (first..=last).contains(&frame) && (frame.is_multiple_of(every) || frame == last)
}

/// Lengths without any order from 1/240 to 1/30 s, as many short ones as long ones.
#[expect(
    clippy::disallowed_methods,
    reason = "reproduce the step lengths of existing uneven lab drives"
)]
fn varied(tick: u32) -> f64 {
    let share = f64::from(
        tick.wrapping_mul(0x9e37_79b9)
            .rotate_left(15)
            .wrapping_mul(0x85eb_ca6b),
    ) / f64::from(u32::MAX);
    8_f64.powf(share) / 240.
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ties_wait_for_the_next_tick_in_recorded_order() {
        let mut events = &[0., 0.25, 0.25, 0.8][..];
        let mut run = ticks(2, 0.5, false);
        assert_eq!(run.next().unwrap().events(&mut events, |t| *t), [0.]);
        assert_eq!(
            run.next().unwrap().events(&mut events, |t| *t),
            [0.25, 0.25]
        );
        assert!(run.next().is_none());
        assert_eq!(events, [0.8]);
    }
    #[test]
    fn a_sparse_run_keeps_the_last_picture_once() {
        let shots = |last| {
            (0..=10)
                .filter(|&n| keep(n, 1, last, 3))
                .collect::<Vec<_>>()
        };
        assert_eq!(shots(8), [3, 6, 8]);
        assert_eq!(shots(9), [3, 6, 9]);
    }
    #[test]
    fn varying_the_steps_still_spans_the_same_drive() {
        let mut elapsed = 0.;
        for tick in ticks(600, 1. / 60., true) {
            assert_eq!(tick.midpoint, elapsed + tick.seconds / 2.);
            assert!(tick.midpoint <= 10.);
            elapsed += tick.seconds;
        }
        assert!((elapsed - 10.).abs() <= 1. / 60.);
    }
}
