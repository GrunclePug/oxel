//! The cells of a box of air: even across, and thin near the ground where the
//! clouds begin.

/// How a box of air is cut into cells. It repeats itself across.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    /// Cells along each side, a power of two.
    pub side: usize,
    pub levels: usize,
    /// Width of a cell, m.
    pub cell: f64,
    /// Height of the lowest one, m, and how much higher each next one is.
    pub first: f64,
    pub grows: f64,
}
impl Default for Shape {
    /// 12.8 km wide and 9 km high. Heaps of fair weather are made of some hundred
    /// cells each, as in published runs of them (Siebesma and others 2003).
    fn default() -> Self {
        Self {
            side: 128,
            levels: 64,
            cell: 100.,
            first: 40.,
            grows: 1.035,
        }
    }
}
impl Shape {
    pub fn cells(&self) -> usize {
        self.side * self.side * self.levels
    }
    /// m
    pub fn width(&self) -> f64 {
        self.side as f64 * self.cell
    }
    pub fn top(&self) -> f64 {
        self.height(self.levels as f64)
    }
    /// Height above the ground of a place counted in cells from there, m.
    pub fn height(&self, level: f64) -> f64 {
        if self.grows == 1. {
            return self.first * level;
        }
        self.first * (self.grows.powf(level) - 1.) / (self.grows - 1.)
    }
    /// And back.
    pub fn level(&self, height: f64) -> f64 {
        if self.grows == 1. {
            return height / self.first;
        }
        (1. + height.max(0.) * (self.grows - 1.) / self.first).ln() / self.grows.ln()
    }
    /// The middle of each level, m.
    pub fn middles(&self) -> Vec<f64> {
        (0..self.levels)
            .map(|k| 0.5 * (self.height(k as f64) + self.height(k as f64 + 1.)))
            .collect()
    }
    /// The number of a cell to the east, to the north and up.
    pub fn index(&self, [i, j, k]: [usize; 3]) -> usize {
        (k * self.side + j) * self.side + i
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heights_come_back() {
        for grows in [1., 1.035] {
            let shape = Shape {
                grows,
                ..Shape::default()
            };
            for level in [0., 0.5, 17.3, 64.] {
                assert!((shape.level(shape.height(level)) - level).abs() < 1e-9);
            }
        }
        assert!((8900. ..9600.).contains(&Shape::default().top()));
    }
}
