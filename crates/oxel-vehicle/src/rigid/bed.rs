//! A pneumatic wheel on ground that gives way, after Bekker, Janosi and
//! Hanamoto, and Wong and Reece. The ground supplies how deep a plate sinks
//! under a pressure and how its shear stress grows with displacement. Here
//! both are summed over the arc that the tyre presses into the ground.
//!
//! The tyre is a circle that its load has flattened. In front it meets the
//! ground where the undeflected circle crosses the surface, behind it leaves
//! where the flat part ends, since soil does not rise again.
use crate::build::Tyre;

/// Where the greatest pressure lies between the lowest point and the front
/// edge, at rest and per unit of slip. Wong and Reece (1967), compact sand.
const PEAK: [f64; 2] = [0.43, 0.32];

/// Slip in the table of one load. The grip rises steeply at first.
const SLIPS: [f64; 8] = [0., 0.01, 0.03, 0.07, 0.15, 0.3, 0.6, 1.];

/// Where in `SLIPS` the hole that a driven tread digs has become as costly as it gets.
/// The pull on dry sand is greatest at 26 % slip, falls to 0.71 of that at 73 % and is
/// back at 0.86 at 95 % (Turnage 1972, WES TR 3-666 report 8, figure 3a). Fitted to that:
/// ours is greatest at 30 %, falls to 0.75 at 60 % and is back at 0.93.
const DEAREST: usize = 6;

/// Gauss points over a half of the arc, on 0 to 1.
const STATIONS: [(f64, f64); 5] = [
    (0.046910077030668, 0.118463442528095),
    (0.230765344947158, 0.239314335249683),
    (0.5, 0.284444444444444),
    (0.769234655052842, 0.239314335249683),
    (0.953089922969332, 0.118463442528095),
];

/// How many times deeper than at rest a wheel sits whose tread drives or slides
/// sideways. The form is that of Lyasko (2010), from memory. It meets a pickup tyre on tilled sandy loam from
/// 10 to 75 % slip within 0.02 of the diameter (Naranjo 2013), unfitted.
fn dug(slip: f64) -> f64 {
    (1. + slip) / (1. - 0.5 * slip)
}

/// The same for a wheel that is braked, by its skid. It drags the soil forward under a share
/// of its arc that grows about as the skid does, and over a way that does so too. So what it
/// digs goes with the square, as in nine runs of two tyres braked on dry sand (Smith and
/// Turnage 1975, AFWL-TR-74-315, table II). The factor is fitted to the angles at which a
/// braked rigid wheel met loose dry sand at 5 to 74 % of skid (AD0451678, 1964, figures 27 to
/// 37). They are read to some 1.5 degrees, which gives 4 to 5. The nearly locked pneumatic
/// tyre in table II still sinks farther. Beyond the last measured arc,
/// interpolate to the full wedge. Its size at lock already accounts for
/// the skid over the whole arc. The loose-bed fit gives six times the
/// rolling depth. Fit the packed endpoint to both drag and sinkage of
/// the pneumatic tyre at 94% skid in table II, test 7.
fn shoved(skid: f64, packed: f64) -> f64 {
    const LAST: f64 = 0.74;
    let sliding = skid.min(LAST);
    let locking = (skid - sliding) / (1. - LAST);
    lerp(1. + 4.5 * sliding * sliding, 6. + packed, locking)
}

/// Dry sand carries a wheel better at speed. The sand number of the same pull at
/// 20 % slip falls by this factor from 1.5 to 5.5 m/s (Turnage 1972, WES TR
/// 3-666 report 8, plate 6). Outside, the nearest measured speed holds.
fn hurried(speed: f64) -> f64 {
    1. + 0.262 * (speed.abs().clamp(1.52, 5.5) - 1.52)
}

/// What a wheel meets at one place, per square metre of its patch.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bed {
    /// A plate as wide as the tyre sinks by `sinkage` in m under `pressure` in
    /// Pa, and under others by their ratio to the power of 1/`exponent`.
    pub pressure: f64,
    pub sinkage: f64,
    pub exponent: f64,
    /// Greatest shear stress, `cohesion` in Pa and `friction` times the pressure.
    pub cohesion: f64,
    pub friction: f64,
    /// Displacement in m to 63 % of that stress, and its growth per m of sinkage.
    pub shear: [f64; 2],
    /// Share of dry sand, which carries more at speed.
    pub sand: f64,
    /// Relative packing of sand under a cone test, from loose to firm.
    pub packing: f64,
    /// How far earlier wheels have already pressed the ground down, m.
    pub rut: f64,
}

/// How much deeper a wheel makes a rut that would sink by `first` in m where none
/// has been. The squares add up, so equal wheels make it grow with the root
/// of their number. It fits ruts of 4.4, 9.3 and 13 cm after 1, 4 and 8 trucks
/// (Affleck 2005, silty sand). A light wheel in the rut of a heavy one hardly sinks.
fn deeper(rut: f64, first: f64) -> f64 {
    first * first / (rut.hypot(first) + rut)
}
impl Bed {
    /// From the answers of the ground to two pressures in Pa, the second
    /// larger. None where it does not give way.
    pub fn from_plates(pressures: [f64; 2], plates: [super::Strength; 2]) -> Option<Self> {
        let [p, q] = pressures;
        let [a, b] = plates;
        if !(a.sinkage > 0. && b.sinkage > 0.) {
            return None;
        }
        // A plate that has reached the rock sinks no further.
        let exponent = (q / p).ln() / (b.sinkage / a.sinkage).ln().max(0.1);
        let friction = (b.shear_pa - a.shear_pa) / (q - p);
        let growth = if b.sinkage > a.sinkage {
            (b.shear_length - a.shear_length) / (b.sinkage - a.sinkage)
        } else {
            0.
        };
        Some(Self {
            pressure: p,
            sinkage: a.sinkage,
            exponent,
            cohesion: (a.shear_pa - friction * p).max(0.),
            friction: friction.max(0.),
            shear: [a.shear_length - growth * a.sinkage, growth],
            sand: 0.,
            packing: 0.,
            rut: 0.,
        })
    }
}

/// How a wheel gets on under one load at one slip.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Footing {
    /// Shear over the load, along the slip of the tread.
    pub grip: f64,
    /// Resistance over the load of ground pressed down and pushed ahead, how much more
    /// it is once the wheel has dug itself in as deep as `dragged`, and the most that it
    /// is for a tread that drives.
    pub drag: f64,
    pub deeper: f64,
    pub most: f64,
    /// Depth in m that the load presses the ground down here, and where no wheel
    /// has been.
    pub sinkage: f64,
    pub first: f64,
    /// Depth in m of the ground that slip drags along under the wheel.
    pub dragged: f64,
}

/// Share of what slip digs that leaves to the sides and not behind the wheel, where
/// it fills the rut again. The ruts of one tyre in loose sand were 1.2 times as deep
/// after 20 % and after 50 % of slip as after none (Ravichandran 2024), so 0.6 and 0.2
/// of what the slip dug stayed open there. This lies between them.
const ASIDE: f64 = 1. / 3.;

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}
impl Footing {
    /// Resistance over the load of a wheel that is this much deeper in m than the
    /// ground ahead. A tread that `drives` takes the soil in front along under the wheel
    /// instead of pushing it ahead, so past some slip its hole costs it no more. A braked
    /// wheel shoves the soil ahead of it and bears the whole drag (Smith and Turnage
    /// 1975).
    pub fn resistance(&self, hole: f64, drives: bool) -> f64 {
        let dug = (hole - self.sinkage) / self.dragged.max(f64::MIN_POSITIVE);
        let whole = self.drag + self.deeper * dug.clamp(0., 1.);
        if drives { whole.min(self.most) } else { whole }
    }
    fn towards(self, b: Self, t: f64) -> Self {
        self.between(b, t, t)
    }
    fn between(self, b: Self, t: f64, depth: f64) -> Self {
        Self {
            grip: lerp(self.grip, b.grip, t),
            drag: lerp(self.drag, b.drag, t),
            deeper: lerp(self.deeper, b.deeper, t),
            most: lerp(self.most, b.most, t),
            sinkage: lerp(self.sinkage, b.sinkage, depth),
            first: lerp(self.first, b.first, depth),
            dragged: lerp(self.dragged, b.dragged, depth),
        }
    }
}

type Row = [Footing; SLIPS.len()];

/// The wheel on one bed at one speed. It works out loads as they come and
/// keeps the two between which the last one lay.
#[derive(Clone, Copy, Debug)]
pub struct Track {
    bed: Bed,
    radius: f64,
    width: f64,
    stiffness: f64,
    /// Pressure at each station over that at the greatest depth.
    share: [[f64; STATIONS.len()]; SLIPS.len()],
    /// Those of a tread that drives, then those of a braked one.
    rows: [[(i32, Row); 2]; 2],
}

fn peak(slip: f64) -> f64 {
    PEAK[0] + PEAK[1] * slip
}

impl Track {
    pub fn new(mut bed: Bed, speed: f64, tyre: &Tyre) -> Self {
        bed.pressure *= 1. + bed.sand * (hurried(speed) - 1.);
        let share = SLIPS.map(|slip| {
            let peak = peak(slip);
            STATIONS.map(|(at, _)| {
                let x = lerp(peak, 1., at);
                (1. - x * x).powf(bed.exponent)
            })
        });
        Self {
            bed,
            radius: tyre.radius,
            width: tyre.width,
            stiffness: tyre.stiffness,
            share,
            rows: [[(i32::MIN, Row::default()); 2]; 2],
        }
    }
    /// Half the chord that the wheel cuts off at this depth.
    fn chord(&self, depth: f64) -> f64 {
        let y = depth.clamp(0., self.radius);
        (y * (2. * self.radius - y)).sqrt()
    }
    pub fn bed(&self) -> &Bed {
        &self.bed
    }

    /// Slip is negative where the wheel is braked. Loads outside 60 N to 8 MN count as the
    /// nearest.
    pub fn footing(&mut self, load: f64, slip: f64) -> Footing {
        let load = load.clamp(64., 8e6);
        let octave = load.log2().floor() as i32;
        let braked = slip < 0.;
        let side = usize::from(braked);
        let kept = self.rows[side];
        if kept[0].0 != octave {
            self.rows[side] = if kept[1].0 == octave {
                [kept[1], (octave + 1, self.row(octave + 1, braked))]
            } else if kept[0].0 == octave + 1 {
                [(octave, self.row(octave, braked)), kept[0]]
            } else {
                [octave, octave + 1].map(|o| (o, self.row(o, braked)))
            };
        }
        let rows = &self.rows[side];
        let slip = slip.abs().min(1.);
        let k = SLIPS
            .partition_point(|&s| s < slip)
            .clamp(1, SLIPS.len() - 1);
        let (a, b) = (SLIPS[k - 1], SLIPS[k]);
        let t = (slip - a) / (b - a);
        // Shear is tabulated against slip. For a braked wheel interpolate
        // the depths against the volume the tread shoves ahead of it.
        // Linear interpolation in skid overestimates that quadratic rise,
        // most noticeably under light braking on a ribbed road tyre.
        let depth = if braked {
            let packed = self.bed.sand * self.bed.packing;
            let from = shoved(a, packed);
            (shoved(slip, packed) - from) / (shoved(b, packed) - from)
        } else {
            t
        };
        let [low, high] = [&rows[0].1, &rows[1].1].map(|r| r[k - 1].between(r[k], t, depth));
        low.towards(high, load / f64::from(octave).exp2() - 1.)
    }

    /// The same where only this share of the slip is a brake's.
    pub(super) fn partly_braked(&mut self, load: f64, slip: f64, share: f64) -> Footing {
        if share <= 0. {
            self.footing(load, slip)
        } else if share >= 1. {
            self.footing(load, -slip)
        } else {
            let braked = self.footing(load, -slip);
            self.footing(load, slip).towards(braked, share)
        }
    }

    fn row(&self, octave: i32, braked: bool) -> Row {
        let load = f64::from(octave).exp2();
        let Self { radius, width, .. } = *self;
        let Bed {
            pressure,
            sinkage,
            exponent: n,
            cohesion,
            friction,
            shear,
            rut,
            ..
        } = self.bed;
        let give = (load / self.stiffness).min(0.5 * radius);
        let back = self.chord(give);
        let mean = |i: usize| -> f64 {
            let of = self.share[i].iter().zip(STATIONS);
            of.map(|(p, (_, w))| p * w).sum()
        };
        // Depth at which the arc carries the load on fresh ground. The logarithm of what it
        // carries is nearly straight over that of the depth.
        let wanted = (load / (width * pressure * mean(0))).ln();
        let mut z = sinkage;
        for _ in 0..6 {
            let y = (z + give).min(radius);
            let front = self.chord(y);
            let miss = n * (z / sinkage).ln() + (front + back).ln() - wanted;
            let slope = n + z * (radius - y) / (front * (front + back));
            z = (z * (-miss / slope).clamp(-3., 3.).exp()).min(radius);
        }
        let first = z;
        let give_way = (shear[0] + shear[1] * first).max(1e-4);
        let z = deeper(rut, first);
        // Smith and Turnage (1975), AFWL-TR-74-315, eq. 6 and fig. 14.
        // On compacted sand the grains hold a rolling wheel near the surface
        // until shear destroys their support. The ordinary plate law for loose
        // soil misses this. The mean curve falls from 0.16 diameters at lock
        // to 0.06 at a sand numeric of 10 and 0.024 at 20.
        let diameter = 2. * radius;
        // Cone index gradient from 8 to 12.6 psi/in in Pa/m.
        let gradient = lerp(2.17e6, 3.42e6, self.bed.packing);
        let number = gradient * (width * diameter).powf(1.5) / load;
        let packed = self.bed.sand * self.bed.packing;
        let row: Row = std::array::from_fn(|i| {
            let slip = SLIPS[i];
            // Grip and drag over the load at a depth.
            let forces = |depth: f64| {
                let front = self.chord(depth + give);
                // The peak presses with the load over the area, weighted by share.
                let top = load / (width * (front + back) * mean(i));
                let edge = peak(slip) * front;
                let (mut grip, mut drag) = (0., 0.);
                for (&(at, weight), &share) in STATIONS.iter().zip(&self.share[i]) {
                    let p = top * share;
                    let ahead = (lerp(edge, front, at), front - edge);
                    let behind = (lerp(edge, -back, at), edge + back);
                    for (x, span) in [ahead, behind] {
                        let rise = 2. * depth * x.max(0.) / (front * front);
                        let moved = slip * (front - x);
                        let held = (cohesion + p * friction) * -(-moved / give_way).exp_m1();
                        grip += weight * span * held;
                        // Shear on the rising front turns the wheel, but only its
                        // level part pushes the axle.
                        let lost = held * ((1. + rise * rise).sqrt() - 1.);
                        // Losing horizontal shear reduces both the pull of
                        // a driven wheel and the drag of a braked one.
                        let correction = if braked { -lost } else { lost };
                        drag += weight * span * (p * rise + correction);
                    }
                }
                [grip, drag].map(|f| f * width / load)
            };
            let digs = if braked {
                shoved(slip, packed)
            } else {
                dug(slip)
            };
            let mut depth = (z * digs).min(radius);
            let mut pressed = lerp(z, depth, ASIDE);
            if packed > 0. {
                // Rolling joins the two branches. As a driven tread breaks
                // the crust, return to the measured pull curve by peak slip.
                let skid = if braked { slip } else { 0. };
                let share = if braked {
                    packed
                } else {
                    packed * (1. - slip / SLIPS[DEAREST - 1]).max(0.)
                };
                let revised = number * (1. - skid.sqrt());
                let sunk = deeper(rut, diameter * 0.16 * (-revised / 10.5).exp());
                // From the peak of traction until near lock the sheared
                // tread breaks up the packed surface. At lock the wheel
                // pushes a wedge of loose grains ahead of itself.
                let peak_slip = SLIPS[DEAREST - 1];
                let loosened = ((skid - peak_slip) / (2. * peak_slip)).clamp(0., 1.);
                let less = (pressed - sunk).max(0.) * share * (1. - loosened);
                pressed -= less;
                depth -= less;
            }
            let [grip, deep] = forces(depth);
            let drag = forces(pressed)[1];
            Footing {
                grip,
                drag,
                deeper: deep - drag,
                most: 0.,
                sinkage: pressed,
                first: (pressed * (2. * rut + pressed)).sqrt(),
                dragged: depth - pressed,
            }
        });
        let most = row[DEAREST].drag + row[DEAREST].deeper;
        row.map(|f| Footing { most, ..f })
    }
}

impl Bed {
    /// One representative arc for an axle. Integrate the same pressure
    /// distribution at two Gauss stations instead of tabulating every slip
    /// and load. The average shear displacement sets the elastic slip
    /// needed to mobilise the available pull.
    pub(super) fn axle(self, t: &Tyre, load: f64, speed: f64, slip: f64) -> [f64; 4] {
        let radius = t.radius;
        let chord = |d: f64| {
            let y = d.min(radius);
            (y * (2. * radius - y)).sqrt()
        };
        let give = (load / t.stiffness).min(0.5 * radius);
        let back = chord(give);
        let pressure = self.pressure * (1. + self.sand * (hurried(speed) - 1.));
        let point = 0.5 / 3_f64.sqrt();
        let stations = [0.5 - point, 0.5 + point];
        let shares = stations.map(|u| (1. - lerp(peak(0.), 1., u).powi(2)).powf(self.exponent));
        let total = shares[0] + shares[1];
        let length = 2. * load / (t.width * pressure * total);
        let mut first = self.sinkage;
        for _ in 0..2 {
            let front = chord(first + give);
            let slope =
                self.exponent + first * (radius - first - give).max(0.) / (front * (front + back));
            first = (first
                * (length / (front + back) * (self.sinkage / first).powf(self.exponent))
                    .powf(1. / slope))
            .min(radius);
        }
        let packed = self.packing * self.sand;
        let digs = if slip < 0. {
            shoved(-slip, packed)
        } else {
            dug(slip)
        };
        let mut depth = deeper(self.rut, first) * lerp(1., digs, ASIDE);
        if packed > 0. {
            let diameter = 2. * radius;
            let number = lerp(2.17e6, 3.42e6, self.packing) * (t.width * diameter).powf(1.5) / load;
            let sunk = deeper(self.rut, diameter * 0.16 * (-number / 10.5).exp());
            depth -=
                (depth - sunk).max(0.) * packed * (1. - slip.abs() / SLIPS[DEAREST - 1]).max(0.);
        }
        let front = chord(depth + give);
        let span = front + back;
        let edge = peak(slip.abs()) * front;
        let mut mean = 0.;
        for (u, p) in stations.into_iter().zip(shares) {
            mean += p
                * ((front - edge) * lerp(edge, front, u)
                    + (edge + back) * lerp(edge, -back, u).max(0.));
        }
        mean /= span * total;
        let drag = 2. * depth * mean / (front * front);
        // Only part of the loosened layer stays behind in a rut,
        // but all of it contributes to shear along the tread.
        let dragged = (deeper(self.rut, first) * digs).min(radius);
        let bearing = chord(dragged + give) + back;
        let grip = self.friction + self.cohesion * t.width * bearing / load;
        let displacement = (self.shear[0] + self.shear[1] * first).max(1e-4);
        [grip, drag, depth, displacement / (front - mean).max(1e-4)]
    }
}
