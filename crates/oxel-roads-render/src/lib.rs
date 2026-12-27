//! What is painted on roads and yards, at the sizes of the Swedish road authority, and
//! what years of use have left there. Metres on the map, as in the rest of this folder.
//!
//! Lines after VMF 2007:305 of Vägverket: a centre line of 3 m and gaps of 9 m, an edge
//! line of 1 m and gaps of 2 m, both 0.10 m wide, a stop line of 0.4 m. Parking after the
//! ADA Standards (2010), 502: a space of 2.44 m for a car and beside it an aisle of
//! 1.52 m, hatched, for who gets out into a wheelchair. Two such spaces share one aisle.
use oxel_ground_render::{Coat, Form, Mark};
use std::{
    array::from_fn,
    f64::consts::{FRAC_PI_2, PI, TAU},
};

type At = [f64; 2];

const WHITE: [f32; 3] = [0.74, 0.74, 0.70];
const BLUE: [f32; 3] = [0.012, 0.085, 0.36];
const YELLOW: [f32; 3] = [0.70, 0.36, 0.02];
const THIN: f64 = 0.1;

fn bumps([x, z]: At, size: f64, salt: u64) -> f64 {
    let post = |x: i64, z: i64| {
        let mut h = (x as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
            ^ (z as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f)
            ^ salt;
        h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (h ^ (h >> 31)) as f64 / u64::MAX as f64 * 2. - 1.
    };
    let smooth = |t: f64| t * t * (f64::from(3) - 2. * t);
    let [(i, u), (j, v)] = [x, z].map(|p| {
        let (p, whole) = (p / size, (p / size).floor());
        (whole as i64, smooth((p - whole).clamp(0., 1.)))
    });
    let row = |j| {
        let [a, b] = from_fn(|k| post(i + k as i64, j));
        a + (b - a) * u
    };
    let (a, b) = (row(j), row(j + 1));
    a + (b - a) * v
}

/// A place on the map with a way ahead, as radians from +Z towards +X. What is drawn in
/// it has +X to its right and +Y ahead.
#[derive(Clone, Copy)]
pub struct Spot {
    pub at: At,
    pub ahead: f64,
}
impl Spot {
    pub fn new(at: At, ahead: f64) -> Self {
        Self { at, ahead }
    }
    /// So many metres to its right and ahead of it.
    pub fn on(&self, [right, ahead]: At) -> At {
        // Who looks along +Z has +X on their left.
        let (sin, cos) = self.ahead.sin_cos();
        [
            self.at[0] + ahead * sin - right * cos,
            self.at[1] + ahead * cos + right * sin,
        ]
    }
}

/// Everything on the asphalt of a map, from the lowest to the topmost.
#[derive(Default)]
pub struct Paint(Vec<Mark>);
impl Paint {
    pub fn done(self) -> Vec<Mark> {
        self.0
    }
    fn put(&mut self, form: Form, colour: [f32; 3], left: f32) {
        let coat = Coat::Paint { colour, left };
        self.0.push(Mark { form, coat });
    }
    fn bar(&mut self, ends: [At; 2], width: f64, colour: [f32; 3], left: f32) {
        self.put(Form::Bar { ends, width }, colour, left);
    }
    /// A line that follows a road: `way` gives its middle at each `z`. Without a gap it is
    /// drawn whole.
    pub fn line(&mut self, way: impl Fn(f64) -> At, [from, to]: At, dashes: At, left: f32) {
        let [dash, gap] = dashes;
        // Straight pieces of 3 m leave a bend of 100 m by a centimetre.
        const PIECE: f64 = 3.;
        let (mut z, mut start) = (from, 0.);
        while z < to - 1e-6 {
            let end = (z + PIECE).min(to);
            let ends = [way(z), way(end)];
            let width = THIN;
            let form = if gap > 0. {
                Form::Dashes {
                    ends,
                    width,
                    dash,
                    gap,
                    start,
                }
            } else {
                Form::Bar { ends, width }
            };
            // Paint does not wear the same everywhere.
            let left = left + 0.12 * bumps([z, from], 17., 91) as f32;
            self.put(form, WHITE, left.clamp(0.05, 0.97));
            start += (ends[1][0] - ends[0][0]).hypot(ends[1][1] - ends[0][1]);
            z = end;
        }
    }
    /// Across a lane, where one waits.
    pub fn stop(&mut self, ends: [At; 2], left: f32) {
        self.bar(ends, 0.4, WHITE, left);
    }
    /// An arrow of 5 m straight ahead, from its middle.
    pub fn arrow(&mut self, spot: Spot, left: f32) {
        self.bar([spot.on([0., -2.5]), spot.on([0., 0.9])], 0.15, WHITE, left);
        let head = [[-0.42, 0.85], [0.42, 0.85], [0., 2.5]].map(|p| spot.on(p));
        self.put(Form::Triangle(head), WHITE, left);
    }
    /// The three open sides of a space of this width and length, from the middle of its
    /// back. A car drives in the way that the spot looks.
    pub fn space(&mut self, spot: Spot, [wide, long]: At, left: f32) {
        for side in [-0.5, 0.5] {
            self.bar(
                [spot.on([side * wide, 0.]), spot.on([side * wide, -long])],
                THIN,
                WHITE,
                left + 0.1 * side as f32,
            );
        }
        self.bar(
            [
                spot.on([-0.5 * wide - 0.5 * THIN, 0.]),
                spot.on([0.5 * wide + 0.5 * THIN, 0.]),
            ],
            THIN,
            WHITE,
            left,
        );
    }
    /// A space for who parks with a permit: a blue ground with the symbol on it.
    pub fn accessible(&mut self, spot: Spot, size: At, left: f32) {
        self.space(spot, size, left);
        // The field is read by who drives in, so it stands upright for them.
        let field = Spot::new(spot.on([0., -0.62 * size[1]]), spot.ahead);
        const SIDE: f64 = 1.52;
        self.bar(
            [
                field.on([0., -0.5 * SIDE - 0.06]),
                field.on([0., 0.5 * SIDE + 0.06]),
            ],
            SIDE + 0.12,
            WHITE,
            left,
        );
        self.bar(
            [field.on([0., -0.5 * SIDE]), field.on([0., 0.5 * SIDE])],
            SIDE,
            BLUE,
            left,
        );
        self.wheelchair(field, 1.2, left);
    }
    /// The symbol of access of ISO 7001 (PI PF 006), `high` metres from the wheel to the
    /// top of the head.
    fn wheelchair(&mut self, spot: Spot, high: f64, left: f32) {
        // Traced on a field of 100 by 100, the foot of the wheel at 0.
        let s = high / 100.;
        let on = |[x, y]: At| spot.on([(x - 46.) * s, (y - 50.) * s]);
        let mut bar = |a: At, b: At, wide: f64| self.bar([on(a), on(b)], wide * s, WHITE, left);
        // The back, the seat, the leg and the foot, then the arm.
        bar([38., 84.], [40.4, 41.], 9.5);
        bar([36.5, 41.5], [67.5, 41.5], 9.);
        bar([64., 45.], [77.5, 13.5], 9.);
        bar([73.5, 13.], [87., 18.5], 7.5);
        bar([38., 62.], [62., 62.], 7.);
        let mut ring = |middle: At, radius: f64, wide: f64, [from, sweep]: At| {
            let form = Form::Ring {
                middle: on(middle),
                radius: radius * s,
                width: wide * s,
                // The map counts angles the other way round than the field.
                from: PI - spot.ahead - from - sweep,
                sweep,
            };
            self.put(form, WHITE, left);
        };
        ring([38., 91.5], 0., 17., [0., TAU]);
        // The wheel begins behind the back and ends below the knee.
        ring([41., 28.], 24., 8., [1.95, 4.15]);
    }
    /// White stripes at 45° between two spaces, where nobody parks. Its middle, and how
    /// wide and long it is.
    pub fn hatched(&mut self, spot: Spot, [wide, long]: At, left: f32) {
        const APART: f64 = 0.9;
        let mut start = -0.5 * long - wide;
        while start < 0.5 * long {
            // Cut where it leaves the field.
            let low = (-0.5 * long - start).max(0.);
            let high = (0.5 * long - start).min(wide);
            if high - low > 0.05 {
                let on = |t: f64| spot.on([t - 0.5 * wide, start + t]);
                self.bar([on(low), on(high)], THIN, WHITE, left);
            }
            start += APART;
        }
        for end in [-0.5, 0.5] {
            self.bar(
                [
                    spot.on([-0.5 * wide, end * long]),
                    spot.on([0.5 * wide, end * long]),
                ],
                THIN,
                WHITE,
                left,
            );
        }
    }
    /// Where a ship comes down: rings around a cross.
    pub fn landing(&mut self, middle: At, radius: f64, left: f32) {
        for (out, wide, colour) in [(radius, 0.4, WHITE), (0.45 * radius, 0.3, YELLOW)] {
            let form = Form::Ring {
                middle,
                radius: out,
                width: wide,
                from: 0.,
                sweep: TAU,
            };
            self.put(form, colour, left);
        }
        for quarter in 0..4 {
            let spot = Spot::new(middle, f64::from(quarter) * FRAC_PI_2);
            self.bar(
                [spot.on([0., 0.55 * radius]), spot.on([0., 0.92 * radius])],
                0.3,
                YELLOW,
                left,
            );
        }
    }
    /// A hole that somebody cut out square and filled, with tar around it.
    pub fn patch(&mut self, spot: Spot, [wide, long]: At, young: f32) {
        let form = Form::Bar {
            ends: [spot.on([0., -0.5 * long]), spot.on([0., 0.5 * long])],
            width: wide,
        };
        self.0.push(Mark {
            form,
            coat: Coat::Patch(young),
        });
        let corner = |i: usize| {
            let [x, z] = [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]][i % 4];
            spot.on([x * wide, z * long])
        };
        for i in 0..4 {
            let form = Form::Bar {
                ends: [corner(i), corner(i + 1)],
                width: 0.05,
            };
            self.0.push(Mark {
                form,
                coat: Coat::Tar(0.8),
            });
        }
    }
    /// What an engine drips where it stands for hours.
    pub fn oil(&mut self, middle: At, radius: f64, dark: f32) {
        let form = Form::Ring {
            middle,
            radius: 0.,
            width: 2. * radius,
            from: 0.,
            sweep: TAU,
        };
        self.0.push(Mark {
            form,
            coat: Coat::Oil(dark),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spot_has_its_right_to_the_right() {
        // Who looks along +Z has +X to the left, and who looks along +X has +Z to the right.
        let near = |a: At, b: At| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-9;
        assert!(near(Spot::new([0.; 2], 0.).on([1., 2.]), [-1., 2.]));
        assert!(near(Spot::new([0.; 2], FRAC_PI_2).on([1., 2.]), [2., 1.]));
    }
    /// Broken lines have the share of paint that the rules say, however the road bends.
    #[test]
    fn dashes_have_the_length_and_the_gaps_of_the_rules() {
        let mut paint = Paint::default();
        let end = 120. / 1.04_f64.sqrt();
        paint.line(|z| [0.2 * z, z], [0., end], [3., 9.], 0.8);
        let (mut long, mut painted) = (0., 0.);
        for mark in paint.done() {
            let Form::Dashes {
                ends: [a, b],
                dash,
                gap,
                start,
                ..
            } = mark.form
            else {
                panic!("a broken line is made of dashes")
            };
            let piece = (b[0] - a[0]).hypot(b[1] - a[1]);
            for i in 0..1000 {
                let at = start + piece * (f64::from(i) + 0.5) / 1000.;
                if at % (dash + gap) < dash {
                    painted += piece / 1000.;
                }
            }
            long += piece;
        }
        assert!((long - 120.).abs() < 1e-6, "{long} m");
        assert!(
            (painted / long - 0.25).abs() < 0.01,
            "{painted} of {long} m"
        );
    }
}
