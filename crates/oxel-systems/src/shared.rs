//! What subjects that do not know each other agree on: where something is, how
//! it moves and what pushes it. A place names its chart and an impulse its
//! axes, so that two of different ones never mix unnoticed.
pub use crate::math::{Quat, Vec3, cross};
use crate::{Blend, Linear, Side, compose, keep};

/// Metres per second, then radians per second, about the centre of mass. As
/// an impulse: N s, then N m s.
pub type Six = [f64; 6];
/// A vector after a turn.
pub fn turned(by: Quat, v: Vec3) -> Vec3 {
    let [x, y, z, w] = by;
    let t = cross([x, y, z], v).map(|v| 2. * v);
    let u = cross([x, y, z], t);
    std::array::from_fn(|i| v[i] + w * t[i] + u[i])
}
pub fn dot(a: &Six, b: &Six) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
/// Metres in a cell of the lattice.
pub const CELL: f64 = 9. / 64.;
/// The axes of an amount of nothing. Fits all others.
pub const ANY: u32 = u32::MAX;

/// An exact place: a chart or a bubble, a signed cell in it, metres in that cell.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct Location {
    pub chart: u32,
    pub cell: [i128; 2],
    pub local: Vec3,
}
impl Location {
    pub const ZERO: Self = Self {
        chart: 0,
        cell: [0; 2],
        local: [0.; 3],
    };
    /// Metres from the origin of chart 0, for places near it.
    pub fn new(x: f64, y: f64, z: f64) -> Self {
        Self::ZERO.translated([x, y, z])
    }
    /// The low corner of a cell of chart 0.
    pub fn at_cell(x: i128, z: i128) -> Self {
        Self {
            cell: [x, z],
            ..Self::ZERO
        }
    }
    /// The same cell of another chart. A ground that covers one chart may call it 0,
    /// whichever one of a planet that is.
    pub fn on(self, chart: u32) -> Self {
        Self { chart, ..self }
    }
    pub fn translated(self, by: Vec3) -> Self {
        let put = |cell: i128, x: f64| {
            let whole = (x / CELL).floor();
            // Less than a rounding error below a cell must not come out as its far end.
            (
                cell + whole as i128,
                (x - whole * CELL).clamp(0., CELL.next_down()),
            )
        };
        let [(x, a), (z, b)] = [
            put(self.cell[0], self.local[0] + by[0]),
            put(self.cell[1], self.local[2] + by[2]),
        ];
        Self {
            cell: [x, z],
            local: [a, self.local[1] + by[1], b],
            ..self
        }
    }
    pub fn relative_to(self, o: Self) -> Vec3 {
        assert!(
            self.chart == o.chart,
            "a place in chart {} seen from chart {}",
            self.chart,
            o.chart
        );
        let far = |i: usize, k: usize| {
            (self.cell[i] - o.cell[i]) as f64 * CELL + (self.local[k] - o.local[k])
        };
        [far(0, 0), self.local[1] - o.local[1], far(1, 2)]
    }
    /// Metres along x and z in a pattern that repeats every 16,384 cells.
    pub fn phase(self) -> [f64; 2] {
        [0, 1].map(|k| self.cell[k].rem_euclid(16384) as f64 * CELL + self.local[2 * k])
    }
}

/// From one chart or bubble to another: a point as both see it, and the turn
/// of the axes. A bubble that moves adds its own motion to a twist.
#[derive(Clone, Copy, Debug)]
pub struct Turn {
    pub origin: [Location; 2],
    pub by: Quat,
}
impl Turn {
    pub fn vector(&self, v: Vec3) -> Vec3 {
        turned(self.by, v)
    }
    pub fn six(&self, v: Six) -> Six {
        let [a, b] = [
            self.vector([v[0], v[1], v[2]]),
            self.vector([v[3], v[4], v[5]]),
        ];
        [a[0], a[1], a[2], b[0], b[1], b[2]]
    }
    pub fn place(&self, at: Location) -> Location {
        self.origin[1].translated(self.vector(at.relative_to(self.origin[0])))
    }
    fn axes(&self, old: u32) -> u32 {
        assert!(
            old == self.origin[0].chart || old == ANY,
            "a turn from axes {} met axes {old}",
            self.origin[0].chart
        );
        if old == ANY {
            ANY
        } else {
            self.origin[1].chart
        }
    }
}
pub(crate) fn same(a: u32, b: u32) -> u32 {
    assert!(
        a == b || a == ANY || b == ANY,
        "axes {a} meet axes {b}: turn one of them first"
    );
    a.min(b)
}

/// An impulse on a body, about its centre of mass.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Push {
    pub axes: u32,
    pub six: Six,
}
impl Default for Push {
    fn default() -> Self {
        Self {
            axes: ANY,
            six: [0.; 6],
        }
    }
}
impl Push {
    /// `j` at a point, `arm` from the centre of mass.
    pub fn at(axes: u32, arm: Vec3, j: Vec3) -> Self {
        let [a, b, c] = cross(arm, j);
        Self {
            axes,
            six: [j[0], j[1], j[2], a, b, c],
        }
    }
}
impl Linear for Push {
    fn plus(self, o: Self) -> Self {
        Self {
            axes: same(self.axes, o.axes),
            six: std::array::from_fn(|i| self.six[i] + o.six[i]),
        }
    }
    fn times(self, s: f64) -> Self {
        Self {
            six: self.six.map(|v| v * s),
            ..self
        }
    }
    fn turned(self, t: &Turn) -> Self {
        Self {
            axes: t.axes(self.axes),
            six: t.six(self.six),
        }
    }
}

/// What stirred water leaves behind for whoever keeps the water of a place: foam
/// that floats, air under the surface, and the eddies that carry both. These are
/// amounts over an area, so any body may add its part in any order, to what lies
/// there already, without a limit.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Froth {
    /// Area of the bubbles that float, each closed layer for itself, m².
    pub foam: f64,
    /// How far that foam has come along x and z since it was born, over the same
    /// area, m³. It draws the lace.
    pub came: [f64; 2],
    /// Air in bubbles under the surface, m³, one share for each of [`Self::SIZES`].
    pub air: [f64; 4],
    /// The same air times how deep it is, m⁴.
    pub depth: f64,
    /// Velocity of the water at the surface over that of the current, times the
    /// area, m³/s along x and z.
    pub swirl: [f64; 2],
}
impl Froth {
    /// Diameters of the bubbles in m that stand for all, the large ones first.
    pub const SIZES: [f64; 4] = [4e-3, 5e-4, 2e-4, 1e-4];
}
impl Linear for Froth {
    fn plus(self, o: Self) -> Self {
        let two = |a: [f64; 2], b: [f64; 2]| [a[0] + b[0], a[1] + b[1]];
        Self {
            foam: self.foam + o.foam,
            came: two(self.came, o.came),
            air: std::array::from_fn(|i| self.air[i] + o.air[i]),
            depth: self.depth + o.depth,
            swirl: two(self.swirl, o.swirl),
        }
    }
    fn times(self, s: f64) -> Self {
        Self {
            foam: self.foam * s,
            came: self.came.map(|v| v * s),
            air: self.air.map(|v| v * s),
            depth: self.depth * s,
            swirl: self.swirl.map(|v| v * s),
        }
    }
}

/// One body at the start of a step, as its engine sees it. Its axes are those
/// of the chart in `at`.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Body {
    pub at: Location,
    pub turn: Quat,
    pub twist: Six,
    /// Change of `twist` per unit of impulse, joints included.
    pub mobility: [Six; 6],
    /// What gravity and the engine's own forces add to `twist` in this step.
    pub free: Six,
}
/// Immovable, at the origin.
impl Default for Body {
    fn default() -> Self {
        Self {
            at: Location::default(),
            turn: [0., 0., 0., 1.],
            twist: [0.; 6],
            mobility: [[0.; 6]; 6],
            free: [0.; 6],
        }
    }
}
impl Body {
    /// From the centre of mass to a point of the body, given in its own axes.
    pub fn arm(&self, own: Vec3) -> Vec3 {
        turned(self.turn, own)
    }
    /// Velocity of the point at the end of an arm.
    pub fn speed(&self, arm: Vec3) -> Vec3 {
        let [x, y, z, a, b, c] = self.twist;
        let spin = cross([a, b, c], arm);
        [x + spin[0], y + spin[1], z + spin[2]]
    }
    /// What an impulse along `row` meets: the speed there at the end of the step,
    /// with what others have already given, and the mass that answers. This is
    /// the side to [`settle`](crate::settle) with.
    pub fn side(&self, row: &Six, due: Push) -> Side {
        same(self.at.chart, due.axes);
        let moved = |j: &Six| std::array::from_fn(|i| dot(&self.mobility[i], j));
        let (given, own): (Six, Six) = (moved(&due.six), moved(row));
        Side {
            level: dot(row, &self.twist) + dot(row, &self.free) + dot(row, &given),
            capacity: 1. / dot(row, &own),
        }
    }
}
impl Body {
    pub fn turned(&self, t: &Turn) -> Self {
        let half = self.mobility.map(|row| t.six(row));
        let columns: [Six; 6] = std::array::from_fn(|i| t.six(half.map(|row| row[i])));
        Self {
            at: t.place(self.at),
            turn: compose(t.by, self.turn),
            twist: t.six(self.twist),
            mobility: columns,
            free: t.six(self.free),
        }
    }
}
impl Blend for Body {
    fn blend(&self, to: &Self, s: f64) -> Self {
        let near = if self
            .turn
            .iter()
            .zip(to.turn)
            .map(|(a, b)| a * b)
            .sum::<f64>()
            < 0.
        {
            -s
        } else {
            s
        };
        let q: Quat = std::array::from_fn(|i| self.turn[i] * (1. - s) + to.turn[i] * near);
        let size = q.iter().map(|v| v * v).sum::<f64>().sqrt();
        let twist = std::array::from_fn(|i| self.twist[i] * (1. - s) + to.twist[i] * s);
        Self {
            at: self
                .at
                .translated(to.at.relative_to(self.at).map(|v| v * s)),
            turn: q.map(|v| v / size),
            twist,
            ..*to
        }
    }
}

keep!(Location { chart, cell, local });
keep!(Push { axes, six });
keep!(Froth {
    foam,
    came,
    air,
    depth,
    swirl
});
keep!(Body {
    at,
    turn,
    twist,
    mobility,
    free
});
