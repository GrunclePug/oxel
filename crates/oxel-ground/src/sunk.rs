//! How far each cell lets a load sink, kept for as long as nobody can change the ground.
//!
//! While a wheel looks for where it touches, it asks for the height of the same few dozen
//! cells hundreds of times, and what snow or wet soil bears takes powers and exponentials
//! to answer.
use crate::ground::GroundCell;
use oxel_soil::{Layer, SoilParams};
use oxel_vehicle::rigid::bed::Bed;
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

// A tile's edit epoch can cover several tyre steps. A cell address
// can even be reused in a different world. Keep an exact stamp of the
// interpolated plate inputs instead. Moving within the same four cells
// can change the answer without a single edit.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Plate {
    pub layer: Layer,
    pub substrate: [f64; 2],
    pub width: f64,
    pub thin: f64,
}

#[derive(Default)]
struct Fits {
    law: SoilParams,
    next: usize,
    // Enough for two patches on each of the largest vehicle's wheels.
    recent: [Option<(Plate, Option<Bed>)>; 16],
}

pub(crate) fn fit(
    plate: Plate,
    law: &SoilParams,
    ask: impl FnOnce() -> Option<Bed>,
) -> Option<Bed> {
    thread_local! { static FITS: RefCell<Fits> = RefCell::default(); }
    FITS.with_borrow_mut(|f| {
        if f.law != *law {
            f.law = *law;
            f.recent.fill(None);
        }
        if let Some((_, answer)) = f.recent.iter().flatten().find(|(p, _)| *p == plate) {
            return *answer;
        }
        let answer = ask();
        f.recent[f.next] = Some((plate, answer));
        f.next = (f.next + 1) % f.recent.len();
        answer
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plate_fit_tracks_material_load_and_live_law() {
        let calls = std::cell::Cell::new(0);
        let read = |p, law: &SoilParams| {
            fit(p, law, || {
                calls.set(calls.get() + 1);
                None
            })
        };
        let mut p = Plate {
            layer: Layer::default(),
            substrate: [0.; 2],
            width: 0.3,
            thin: 0.5,
        };
        let mut law = SoilParams::default();
        read(p, &law);
        look(|| read(p, &law));
        assert_eq!(calls.get(), 1);
        p.width = p.width.next_up();
        read(p, &law);
        p.layer.rut = 0.001;
        read(p, &law);
        p.substrate[1] = 0.5;
        read(p, &law);
        p.thin = 0.7;
        read(p, &law);
        law.bearing.mud *= 1.2;
        read(p, &law);
        assert_eq!(calls.get(), 6);
    }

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
