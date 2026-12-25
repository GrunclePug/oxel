//! Where water that moves in cells meets the sea outside.
//!
//! In a band along the rim the water is led to what the sea outside does there,
//! gently at its inner edge and all of it in the last rows. Waves from outside
//! come in that way, and whatever runs out fades without being thrown back. The
//! band is as wide as the longest waves are long. What it takes from the cells or
//! gives them is booked, so nothing is lost between the two.
use crate::airy;
use std::f64::consts::TAU;
use terrain_hydro::flow::{Flow, Place};

/// Water below this depth has no speed of its own, m.
pub const FILM: f64 = 1e-5;

/// Water and momentum over the density that went to the sea outside: m³ and
/// m³ m/s.
#[derive(Clone, Copy, Default, Debug)]
pub struct Account {
    pub water: f64,
    pub push: [f64; 2],
}
impl Account {
    pub fn add(&mut self, water: f64, push: [f64; 2]) {
        self.water += water;
        (0..2).for_each(|a| self.push[a] += push[a]);
    }
}

/// Width of the band for a sea of this period, m, and its strength at the rim,
/// 1/s. With both, less than 5 % of a wave comes back.
pub fn band(period: f64, depth: f64) -> [f64; 2] {
    let omega = TAU / period;
    [TAU / airy::number(omega, depth), 0.95 * omega]
}
/// Strength at `to` metres from the rim. The first two rows are the sea itself,
/// or its waves would find a wall there.
pub fn strength(to: f64, cell: f64, [width, most]: [f64; 2]) -> f64 {
    if to >= width {
        0.
    } else if to < 2. * cell {
        1e6
    } else {
        most * (1. - to / width).powi(2)
    }
}

/// Cells of a chunk with their strengths and the number of the first one.
struct Led {
    place: Place,
    first: usize,
    cells: Vec<(usize, f64)>,
}
/// The cells that are led.
#[derive(Default)]
pub struct Rim {
    led: Vec<Led>,
    count: usize,
}
impl Rim {
    /// Lead these cells of a chunk. They are numbered in the order in which they
    /// come.
    pub fn lead(&mut self, place: Place, cells: impl IntoIterator<Item = (usize, f64)>) {
        let cells: Vec<_> = cells.into_iter().filter(|c| c.1 > 0.).collect();
        if !cells.is_empty() {
            let first = self.count;
            self.count += cells.len();
            self.led.push(Led {
                place,
                first,
                cells,
            });
        }
    }
    /// Lead them for `dt` seconds to the level and the velocity that the sea has at
    /// each number. Gives what went outside. `cell` is the width of a finest one.
    pub fn meet(
        &self,
        water: &mut Flow,
        cell: f64,
        dt: f64,
        sea: impl Fn(usize) -> [f64; 3],
    ) -> Account {
        let mut outside = Account::default();
        for led in &self.led {
            let area = (cell * f64::from(1_u32 << led.place.level)).powi(2);
            let mut cells = led.cells.iter().enumerate().peekable();
            water.change(led.place, |k, water| {
                let Some((i, (_, strength))) = cells.next_if(|(_, c)| c.0 == k) else {
                    return;
                };
                let share = -(-strength * dt).exp_m1();
                let [level, u, w] = sea(led.first + i);
                let h = (level - water.bed).max(0.);
                let more = share * (h - water.depth);
                let now = water.depth + more;
                let mut gone = [0.; 2];
                for (a, v) in [u, w].into_iter().enumerate() {
                    let push = share * (h * v - water.depth * water.speed[a]);
                    gone[a] = -push * area;
                    let all = water.depth * water.speed[a] + push;
                    water.speed[a] = if now > FILM { all / now } else { 0. };
                }
                water.depth = now;
                outside.add(-more * area, gone);
            });
        }
        outside
    }
}
