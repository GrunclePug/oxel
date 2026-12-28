//! Rows of the equations of motion. They have as many entries as the vehicle has
//! coordinates, and that is known when the solver is compiled: one copy of it for each
//! number of wheels, so that two wheels do not pay for eight.
use std::array::from_fn;

/// One entry for each coordinate: the six of the body, the speed of each wheel down its
/// guide and that about its axle.
#[derive(Clone, Copy, Debug)]
pub(super) struct Row<const W: usize> {
    pub body: [f64; 6],
    pub guide: [f64; W],
    pub spin: [f64; W],
}
impl<const W: usize> Row<W> {
    pub const ZERO: Self = Self {
        body: [0.; 6],
        guide: [0.; W],
        spin: [0.; W],
    };
    pub fn iter(&self) -> impl Iterator<Item = &f64> {
        self.body.iter().chain(&self.guide).chain(&self.spin)
    }
    pub fn map(&self, f: impl Fn(f64) -> f64) -> Self {
        Self {
            body: self.body.map(&f),
            guide: self.guide.map(&f),
            spin: self.spin.map(&f),
        }
    }
    pub fn plus(&self, by: f64, o: &Self) -> Self {
        Self {
            body: from_fn(|i| self.body[i] + by * o.body[i]),
            guide: from_fn(|i| self.guide[i] + by * o.guide[i]),
            spin: from_fn(|i| self.spin[i] + by * o.spin[i]),
        }
    }
    /// Adds `by` times another one to this.
    #[inline]
    pub fn take(&mut self, by: f64, o: &Self) {
        for (a, b) in self.body.iter_mut().zip(&o.body) {
            *a += b * by;
        }
        for (a, b) in self.guide.iter_mut().zip(&o.guide) {
            *a += b * by;
        }
        for (a, b) in self.spin.iter_mut().zip(&o.spin) {
            *a += b * by;
        }
    }
}
#[inline]
pub(super) fn product<const W: usize>(a: &Row<W>, b: &Row<W>) -> f64 {
    a.iter().zip(b.iter()).map(|(u, v)| u * v).sum()
}

/// Runs a method of the solver at the size of the vehicle.
macro_rules! sized {
    ($vehicle:expr, $size:ident => $run:expr) => {
        match $vehicle.wheels.len() {
            1 => {
                const $size: usize = 1;
                $run
            }
            2 => {
                const $size: usize = 2;
                $run
            }
            3 => {
                const $size: usize = 3;
                $run
            }
            4 => {
                const $size: usize = 4;
                $run
            }
            6 => {
                const $size: usize = 6;
                $run
            }
            8 => {
                const $size: usize = 8;
                $run
            }
            n => unreachable!("no build with {n} wheels gets this far"),
        }
    };
}
pub(super) use sized;
