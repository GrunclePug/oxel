//! Stress that goes while the strain stays.

/// One element for each decade of time, the first of a second and the last of
/// 115 days.
const DECADES: usize = 8;

/// What a piece of soft matter remembers of how long it has been pressed. Its
/// stress falls by the same share of what it would be with every tenfold of
/// time, as rubber and wood do. The answer to one step is exact however long it
/// is, as long as the strain keeps still in it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Memory([f64; DECADES]);
/// How stress follows in the next step: `follows` times what it would be without
/// any memory, less `gone`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ahead {
    pub follows: f64,
    pub gone: f64,
}
impl Ahead {
    /// Stress and slope with a memory from those without.
    pub fn of(&self, [fresh, slope]: [f64; 2]) -> [f64; 2] {
        let stress = fresh * self.follows - self.gone;
        if stress <= 0. {
            [0.; 2]
        } else {
            [stress, slope * self.follows]
        }
    }
}
impl Default for Ahead {
    fn default() -> Self {
        Self {
            follows: 1.,
            gone: 0.,
        }
    }
}
impl Memory {
    fn left(dt: f64) -> impl Iterator<Item = f64> {
        (0..DECADES as i32).map(move |k| (-dt / 10f64.powi(k)).exp())
    }
    /// What a step of `dt` seconds makes of the stress. `share` of it is lost with
    /// each decade.
    pub fn ahead(&self, share: f64, dt: f64) -> Ahead {
        if share == 0. {
            return Ahead::default();
        }
        let all = self.0.iter().zip(Self::left(dt));
        all.fold(Ahead::default(), |sum, (lost, left)| Ahead {
            follows: sum.follows - share * (1. - left),
            gone: sum.gone + lost * left,
        })
    }
    /// Take that step. `fresh` is the stress at its end without a memory.
    pub fn pass(&mut self, fresh: f64, share: f64, dt: f64) {
        if share == 0. {
            return;
        }
        for (lost, left) in self.0.iter_mut().zip(Self::left(dt)) {
            *lost = *lost * left + share * fresh * (1. - left);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ten seconds in one step or in a thousand, and the same share in each decade.
    #[test]
    fn steps_do_not_matter() {
        let share = 0.03;
        let run = |n: usize, seconds: f64| {
            let mut m = Memory::default();
            (0..n).for_each(|_| m.pass(1., share, seconds / n as f64));
            m.ahead(share, 0.).of([1., 1.])[0]
        };
        assert!((run(1, 10.) - run(1000, 10.)).abs() < 1e-12);
        for decade in 1..6 {
            let now = |k: i32| run(1, 10f64.powi(k));
            let lost = now(decade) - now(decade + 1);
            assert!(
                (lost / share - 1.).abs() < 0.05,
                "{lost} in decade {decade}"
            );
        }
    }
}
