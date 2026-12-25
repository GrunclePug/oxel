//! How far each cell lets a load sink, kept for as long as nobody can change the ground.
//!
//! While a wheel looks for where it touches, it asks for the height of the same few dozen
//! cells hundreds of times, and what snow or wet soil bears takes powers and exponentials
//! to answer.
use crate::ground::GroundCell;
use std::cell::RefCell;

/// More than the cells that a wheel can reach. A power of two.
const ROOM: usize = 512;

/// Where the cell lies in memory, the bits of the pressure and of the width, the look and
/// the answer.
type Answer = (usize, [u64; 2], u64, f64);

struct Known {
    /// Counts the looks. Answers of an earlier one do not hold any more.
    look: u64,
    open: bool,
    answers: Box<[Answer]>,
}
thread_local! {
    static KNOWN: RefCell<Known> =
        RefCell::new(Known { look: 0, open: false, answers: vec![(0, [0; 2], 0, 0.); ROOM].into() });
}

/// Look at ground that stays as it is until this ends. The borrow of the ground sees to
/// that, so only call it with one at hand.
pub(crate) fn look<T>(body: impl FnOnce() -> T) -> T {
    struct Ends;
    impl Drop for Ends {
        fn drop(&mut self) {
            KNOWN.with_borrow_mut(|k| k.open = false);
        }
    }
    KNOWN.with_borrow_mut(|k| (k.look, k.open) = (k.look + 1, true));
    let _ends = Ends;
    body()
}

/// The answer of `ask` for a cell of the ground under a load of this pressure and width, or
/// the one it gave before in the same look.
pub(crate) fn answer(
    cell: &GroundCell,
    load: [f64; 2],
    ask: impl FnOnce(&GroundCell) -> f64,
) -> f64 {
    let place = std::ptr::from_ref(cell) as usize;
    let load = load.map(f64::to_bits);
    let slot = place / size_of::<GroundCell>() % ROOM;
    let known = KNOWN.with_borrow(|k| {
        let (at, p, look, value) = k.answers[slot];
        k.open
            .then(|| (k.look, (at, p, look) == (place, load, k.look), value))
    });
    match known {
        None => ask(cell),
        Some((_, true, value)) => value,
        Some((look, false, _)) => {
            let value = ask(cell);
            KNOWN.with_borrow_mut(|k| k.answers[slot] = (place, load, look, value));
            value
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_holds_for_one_look_and_one_load() {
        let cells = vec![GroundCell::default(); 2 * ROOM];
        let asked = std::cell::Cell::new(0);
        let ask = |k: usize, pressure: f64| {
            answer(&cells[k], [pressure, 0.3], |_| {
                asked.set(asked.get() + 1);
                k as f64 + pressure
            })
        };
        let wide = |k: usize| answer(&cells[k], [2., 0.6], |_| 9.);
        let count = |n: usize| assert_eq!(asked.replace(0), n);
        assert_eq!([ask(3, 1.), ask(3, 1.)], [4.; 2]);
        count(2);
        look(|| {
            assert_eq!(
                [ask(3, 1.), ask(3, 1.), ask(4, 1.), ask(3, 1.)],
                [4., 4., 5., 4.]
            );
            count(2);
            assert_eq!([ask(3, 2.), ask(3, 2.)], [5.; 2]);
            count(1);
            assert_eq!([wide(3), ask(3, 2.)], [9., 5.]);
            count(1);
            // These two share a place.
            assert_eq!(
                [ask(3, 2.), ask(3 + ROOM, 2.), ask(3, 2.)],
                [5., 5. + ROOM as f64, 5.]
            );
            count(2);
        });
        look(|| ask(3, 2.));
        ask(3, 2.);
        count(2);
    }
}
