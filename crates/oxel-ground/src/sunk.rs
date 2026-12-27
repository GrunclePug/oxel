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

type Quad = ([i128; 2], [u64; 2], u64, [f64; 4]);

struct Known {
    quads: Box<[Quad]>,
    /// Counts the looks. Answers of an earlier one do not hold any more.
    look: u64,
    open: bool,
    answers: Box<[Answer]>,
}
thread_local! {
    static KNOWN: RefCell<Known> =
        RefCell::new(Known { quads: vec![([0;2],[0;2],0,[0.;4]); crate::atlas::SIDE * crate::atlas::SIDE].into(), look: 0, open: false, answers: vec![(0, [0; 2], 0, 0.); ROOM].into() });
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

/// Nearby probes on one tyre usually interpolate the very same four
/// heights. Only the weights change. The look holds one immutable road.
pub(crate) fn quad(cell: [i128; 2], load: [f64; 2], gather: impl FnOnce() -> [f64; 4]) -> [f64; 4] {
    let slot = crate::atlas::local(cell);
    let load = load.map(f64::to_bits);
    let found = KNOWN.with_borrow(|k| {
        let (at, p, look, values) = k.quads[slot];
        k.open
            .then(|| (k.look, (at, p, look) == (cell, load, k.look), values))
    });
    match found {
        None => gather(),
        Some((_, true, values)) => values,
        Some((look, false, _)) => {
            let values = gather();
            KNOWN.with_borrow_mut(|k| k.quads[slot] = (cell, load, look, values));
            values
        }
    }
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
    fn quad_holds_for_one_look_one_place_and_one_load() {
        let asked = std::cell::Cell::new(0);
        let read = |x, pressure| {
            quad([x, 0], [pressure, 0.3], || {
                asked.set(asked.get() + 1);
                [pressure; 4]
            })
        };
        look(|| {
            assert_eq!(read(1, 1.), read(1, 1.));
            assert_eq!(asked.get(), 1);
            assert_eq!(read(1, 2.), [2.; 4]);
            read(17, 2.);
            read(1, 2.);
            assert_eq!(asked.get(), 4);
        });
        look(|| read(1, 2.));
        read(1, 2.);
        assert_eq!(asked.get(), 6);
    }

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
