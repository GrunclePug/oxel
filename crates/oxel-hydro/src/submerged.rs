//! Drag of a body in deep water, well away from the surface and the bed.
//!
//! Balls, rods, discs and plates in a wind tunnel: Wieselsberger 1922, NACA TN 121,
//! read from fig. 2 to 4 to about 2 %. A cube has 5 % less than a square plate
//! (Hoerner 1965, p. 3-17). Real stones have edges and more drag than a ball.
use crate::{VISCOSITY, WATER_DENSITY};

/// Shape and size in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Form {
    Ball {
        radius: f64,
    },
    /// Round, along X.
    Rod {
        radius: f64,
        length: f64,
    },
    Block {
        size: [f64; 3],
    },
}

/// Reynolds number and drag of a smooth ball, fig. 3. Above 2e5 the drag of a
/// smooth ball in smooth flow falls to 0.2. Nothing in a river is that smooth, so
/// the table ends before.
const BALL: [[f64; 2]; 11] = [
    [1., 26.],
    [10., 4.2],
    [100., 1.05],
    [500., 0.6],
    [1000., 0.5],
    [2000., 0.43],
    [4000., 0.385],
    [1e4, 0.41],
    [2e4, 0.465],
    [4e4, 0.48],
    [1e5, 0.47],
];
/// Diameter over length and drag of a rod across the flow, fig. 2.
const ROD: [[f64; 2]; 8] = [
    [0., 1.2],
    [0.025, 0.99],
    [0.05, 0.93],
    [0.1, 0.82],
    [0.2, 0.74],
    [0.34, 0.75],
    [0.5, 0.69],
    [1., 0.62],
];
/// Short over long side and drag of a plate face on, fig. 4.
const PLATE: [[f64; 2]; 7] = [
    [0., 2.],
    [0.05, 1.4],
    [0.08, 1.29],
    [0.12, 1.28],
    [0.25, 1.2],
    [0.5, 1.15],
    [1., 1.1],
];
/// Flat round end of a disc, sec. 4, and of a rod longer than it is thick. The
/// second is the 0.9 of common textbook tables, whose source we have not seen.
const END: [f64; 2] = [1.1, 0.9];

fn read(table: &[[f64; 2]], x: f64) -> f64 {
    let i = table.partition_point(|p| p[0] <= x);
    if i == 0 {
        return table[0][1];
    }
    if i == table.len() {
        return table[i - 1][1];
    }
    let ([a, u], [b, v]) = (table[i - 1], table[i]);
    u + (v - u) * (x - a) / (b - a)
}

fn ball(reynolds: f64) -> f64 {
    let [first, drag] = BALL[0];
    if reynolds <= first {
        // Stokes, up to the first point.
        return drag * first / reynolds.max(1e-9);
    }
    let i = BALL.partition_point(|p| p[0] <= reynolds);
    if i == BALL.len() {
        return BALL[i - 1][1];
    }
    let ([a, u], [b, v]) = (BALL[i - 1], BALL[i]);
    u * (v / u).powf((reynolds / a).ln() / (b / a).ln())
}

impl Form {
    /// Drag over the dynamic pressure, m², for water that comes along each axis
    /// at `speed` m/s.
    pub fn areas(self, speed: f64) -> [f64; 3] {
        use std::f64::consts::PI;
        match self {
            Self::Ball { radius } => {
                [ball(2. * radius * speed.abs() / VISCOSITY) * PI * radius * radius; 3]
            }
            Self::Rod { radius, length } => {
                let [disc, long] = END;
                let end = disc + (long - disc) * (0.5 * length / radius).min(1.);
                let side = read(&ROD, 2. * radius / length) * 2. * radius * length;
                [end * PI * radius * radius, side, side]
            }
            Self::Block { size } => std::array::from_fn(|i| {
                let [a, b] = [size[(i + 1) % 3], size[(i + 2) % 3]];
                read(&PLATE, a.min(b) / a.max(b)) * a * b
            }),
        }
    }
    /// Area in m² across water that comes this way, in the axes of the form.
    pub fn shadow(self, way: [f64; 3]) -> f64 {
        let long = way.iter().map(|u| u * u).sum::<f64>().sqrt();
        if long == 0. {
            return 0.;
        }
        let [x, y, z] = way.map(|u| u.abs() / long);
        match self {
            Self::Ball { radius } => std::f64::consts::PI * radius * radius,
            Self::Rod { radius, length } => {
                x * std::f64::consts::PI * radius * radius + y.hypot(z) * 2. * radius * length
            }
            Self::Block { size: [a, b, c] } => x * b * c + y * a * c + z * a * b,
        }
    }
    /// The area in m² of a disc face on that pushes water aside as hard as the flat sides
    /// of the form do, for water that comes this way, in its axes. An air hole behind
    /// anything that breaks the surface is as wide as its drag asks for. That is measured for
    /// discs alone. For a hand it is an assumption: at 2 to 4 m/s one that goes in up to
    /// 20 degrees askew takes 0.1 to 0.9 litres of air along, and a flat one 3 to 9.
    /// Only sides with `edges` count: water stays on whatever is round and wet, below
    /// some 7 m/s (Duez and others 2007).
    pub fn opens(self, way: [f64; 3], edges: [bool; 3]) -> f64 {
        let long: f64 = way.iter().map(|u| u * u).sum();
        if long == 0. {
            return 0.;
        }
        let areas = self.areas(long.sqrt());
        (0..3)
            .filter(|i| edges[*i])
            .map(|i| areas[i] * way[i] * way[i])
            .sum::<f64>()
            / (long * END[0])
    }
    /// Force in N of water that runs past at `flow` m/s, both in the axes of the
    /// form. Water that comes askew pushes each axis by its own share of the speed.
    /// For a cube on its edge that gives 0.78 on its shadow, measured 0.80
    /// (Hoerner 1965, p. 3-17).
    pub fn force(self, flow: [f64; 3]) -> [f64; 3] {
        let speed = flow.iter().map(|u| u * u).sum::<f64>().sqrt();
        if speed == 0. {
            return [0.; 3];
        }
        let areas = self.areas(speed);
        std::array::from_fn(|i| 0.5 * WATER_DENSITY * speed * areas[i] * flow[i])
    }
}

/// Weight in the drag of a rod of the water that knows no surface, from the water
/// over its top in diameters. The mass of water that moves along with a rod is 95 %
/// of that far below once one diameter covers it (DNV-RP-C205 2010, fig. 6-11).
pub(crate) fn deep(cover: f64) -> f64 {
    let t = cover.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ball_has_the_measured_drag_over_five_decades() {
        // Krumins 1972, NASA CR-126742, table I, and Stokes.
        for (reynolds, drag, spread) in [(0.1, 240., 0.1), (1e4, 0.40, 0.04)] {
            let got = ball(reynolds);
            assert!((got / drag - 1.).abs() < spread, "{reynolds}: {got}");
        }
        let all = (0..600).map(|i| ball(10_f64.powf(f64::from(i) * 0.01 - 1.)));
        let all: Vec<_> = all.collect();
        assert!(all.windows(2).all(|w| (w[1] / w[0] - 1.).abs() < 0.03));
    }

    #[test]
    fn water_from_any_side_slows_every_form() {
        let forms = [
            Form::Ball { radius: 0.1 },
            Form::Rod {
                radius: 0.1,
                length: 1.,
            },
            Form::Rod {
                radius: 0.5,
                length: 0.05,
            },
            Form::Block {
                size: [0.2, 0.5, 1.],
            },
        ];
        for form in forms {
            for flow in [[1., 0., 0.], [0.3, -2., 0.1], [-0.01, 0.02, 0.7]] {
                let force = form.force(flow);
                let power: f64 = force.iter().zip(flow).map(|(f, u)| f * u).sum();
                assert!(power > 0.);
                assert_eq!(form.force(flow.map(|u| -u)), force.map(|f| -f));
            }
            assert_eq!(form.force([0.; 3]), [0.; 3]);
        }
    }

    #[test]
    fn a_long_rod_has_twice_the_drag_of_a_stubby_one() {
        let side = |length: f64| {
            let radius = 0.05;
            Form::Rod { radius, length }.areas(1.)[1] / (2. * radius * length)
        };
        assert!((side(0.1) - 0.62).abs() < 1e-9);
        assert!((side(10.) - 1.12).abs() < 0.02);
    }
}
