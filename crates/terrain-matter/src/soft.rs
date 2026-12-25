//! What gives way between two hard faces.

/// How much of a layer can bulge out: its loaded area over the free area
/// around it. A disc has a quarter of its diameter over its thickness, a ring
/// half of its width over it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room(pub f64);
impl Room {
    pub fn ring(inner: f64, outer: f64, thick: f64) -> Self {
        Self(0.5 * (outer - inner) / thick)
    }
}

/// Friction against steel. Rubber lies on the peaks of a surface first, and
/// once it fills it more pressure gives little more.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grip {
    /// Friction under no pressure, Pa that the full contact bears, and what
    /// each further Pa of pressure adds.
    pub low: f64,
    pub full: f64,
    pub high: f64,
}
impl Grip {
    /// The same under any pressure.
    pub const fn even(rub: f64) -> Self {
        Self {
            low: 0.,
            full: 1.,
            high: rub,
        }
    }
    /// Friction under a pressure in Pa.
    pub fn under(&self, pressure: f64) -> f64 {
        let over = self.low * pressure.max(1e-3 * self.full) / self.full;
        self.low * -(-over).exp_m1() / over.max(f64::MIN_POSITIVE) + self.high
    }
}

/// Stress over the share by which it is pressed together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Curve {
    /// Rubber keeps its volume, so a wide thin layer is far stiffer than a
    /// tall one. It comes back the way that it went.
    ///
    /// The part that a free piece bears is that of Mooney and Rivlin, whose
    /// second constant is gone when rubber is pressed (Treloar 1944, Rivlin and
    /// Saunders 1951). What the bulging adds follows from rubber that keeps its
    /// volume and has a parabola for its edge, and is `2 k S²` for a small strain
    /// as Gent and Lindley 1959 measured it.
    Rubber {
        /// Young's modulus, Pa, and the share of it that goes as it stretches.
        young: f64,
        softens: f64,
        /// `k` of Lindley's tables, 0.5 for hard and 0.9 for soft rubber.
        bulges: f64,
        /// Modulus against pressure from all sides, Pa.
        bulk: f64,
    },
    /// Cork and wood across its grain: cells that bend, then fold row after row
    /// under little more stress, then lie on each other.
    ///
    /// `folds (1 + rises e + packs (e / (1 - share))^3)` with `e` counted from
    /// where they begin to fold.
    Cells {
        young: f64,
        /// Pa
        folds: f64,
        rises: f64,
        packs: f64,
        /// Part of what folded that stays folded at first, and the exponent on
        /// the way back from there. Before anything folds it is a spring.
        stays: f64,
        back: f64,
    },
    /// A pressed fibre sheet: `grows[0] (exp(grows[1] e) - 1)`, a straight line
    /// beyond `known`. On the way back the exponent is `back[0] exp(-back[1] e)
    /// + back[2]` of the largest share `e`, and `stays` of that is left.
    Fibre {
        grows: [f64; 2],
        known: f64,
        back: [f64; 3],
        stays: f64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Soft {
    /// kg/m³
    pub density: f64,
    pub curve: Curve,
    /// Share of its stress that goes with every tenfold of time.
    pub eases: f64,
    pub grip: Grip,
}

impl Soft {
    /// Natural rubber of hardness 60, filled with soot. Moduli from Lindley 1978,
    /// Engineering Design with Natural Rubber, through MCEER-06-SP07, table 6-1.
    /// Friction fitted to rubber on a steel bar under 5 to 75 MPa (Fukuda and
    /// Yamaguchi 1974, Bull. JSME 17 (103), figure 6). Filled rubber loses about 5 %
    /// of its stress in a decade, pure rubber 1.5 %.
    pub const RUBBER: Self = Self {
        density: 1130.,
        curve: Curve::Rubber {
            young: 4.45e6,
            softens: 0.48,
            bulges: 0.57,
            bulk: 1.15e9,
        },
        eases: 0.05,
        grip: Grip {
            low: 0.6,
            full: 1.18e6,
            high: 0.035,
        },
    };
    /// Boiled cork of 120 to 200 kg/m³, pressed along the radius of the tree. The
    /// curve is fitted to twelve plates (Anjos, Pereira and Rosa, relation between
    /// mechanical properties of cork, table 1, good quality). After 15 MPa it had
    /// 69 % of its height at once and 79 % a day later (Polymers 18, 2722, 2026,
    /// table A1). How it gets back there is a guess, and so is what it loses with
    /// time: Rosa and Fortes 1988 found it straight over log time, and we do not
    /// have their slope. Friction on steel is 0.4 to 1.2 and falls with pressure
    /// (Vaz and Fortes 1998), so a seal has the least of it.
    pub const CORK: Self = Self {
        density: 170.,
        curve: Curve::Cells {
            young: 17.9e6,
            folds: 0.58e6,
            rises: 2.6,
            packs: 0.268,
            stays: 0.394,
            back: 2.5,
        },
        eases: 0.05,
        grip: Grip::even(0.4),
    };
    /// Boards of spruce pressed across their grain. Modulus and strength are the
    /// means of twelve pieces of 70 by 40 mm at 65 % of humidity, which differ from
    /// each other by 64 and 19 % (Binder and others 2026, Constr. Build. Mater. 538,
    /// 147142, table 11). Nothing here was measured beyond 2 %, so the rest of the
    /// curve is a guess. It loses what bolts through timber lose in a week, 6 to
    /// 12 %, read second-hand. Friction on steel is 0.3 to 0.7 and does not follow
    /// the pressure (Aurand and Blaß 2021, INTER 54-7-5).
    pub const SPRUCE: Self = Self {
        density: 463.,
        curve: Curve::Cells {
            young: 350e6,
            folds: 2.9e6,
            rises: 3.,
            packs: 0.3,
            stays: 0.97,
            back: 1.,
        },
        eases: 0.02,
        grip: Grip::even(0.5),
    };
    /// Compressed fibre sheet. Takaki and Fukuoka 2003, J. High Pressure Inst.
    /// Japan 41 (3), measured up to 100 MPa. Its friction is that of EN 1591-1.
    pub const FIBRE: Self = Self {
        density: 1900.,
        curve: Curve::Fibre {
            grows: [12.6e6, 19.6],
            known: 0.112,
            back: [431., 37.9, 57.6],
            stays: 0.47,
        },
        eases: 0.,
        grip: Grip::even(0.25),
    };
    /// Stress and its slope when pressed by `e`, after `most`.
    pub fn press(&self, e: f64, most: f64, room: Room) -> [f64; 2] {
        if e <= 0. {
            return [0.; 2];
        }
        self.curve.press(e, most, room)
    }
    /// Stress of a free strip that is pulled to `stretch` times its length,
    /// over its first section. Only rubber stretches far enough to ask.
    pub fn pull(&self, stretch: f64) -> f64 {
        match self.curve {
            Curve::Rubber { young, softens, .. } => {
                let stiff = 1. - softens + softens / stretch.max(1.);
                young / 3. * stiff * (stretch - stretch.powi(-2))
            }
            Curve::Cells { young, .. } => young * (stretch - 1.),
            Curve::Fibre { grows, .. } => grows[0] * grows[1] * (stretch - 1.),
        }
    }
    /// Modulus against shearing, Pa, where `slope` is that against pressing now.
    pub fn shears(&self, slope: f64) -> f64 {
        match self.curve {
            Curve::Rubber { young, .. } => young / 3.,
            // Cork has 2.5 MPa of 18, and wood that rolls on its grain 50 of 350.
            Curve::Cells { young, .. } => 0.14 * young,
            // As an even material.
            Curve::Fibre { .. } => 0.4 * slope,
        }
    }
    /// How far the middle of a free edge comes out of a layer of this thickness.
    /// Cork and wood fold into themselves instead.
    pub fn bulge(&self, e: f64, thick: f64, room: Room) -> f64 {
        match self.curve {
            Curve::Rubber { .. } => 1.5 * room.0 * e.max(0.) * thick,
            _ => 0.,
        }
    }
}
impl Curve {
    fn press(&self, e: f64, most: f64, room: Room) -> [f64; 2] {
        match *self {
            Self::Rubber {
                young,
                bulges,
                bulk,
                ..
            } => {
                let edge = bulges * room.0 * room.0;
                // What takes a part `x` where only its free edge can give way.
                let bulged = |x: f64| {
                    let left = 1. - x;
                    let (two, three) = (left.powi(-2), left.powi(-3));
                    let stress = young * ((two - left) / 3. + edge * (two - 1.));
                    [stress, young * ((2. * three + 1.) / 3. + 2. * edge * three)]
                };
                // Pressed from all sides it gives a little too, and both add up to `e`.
                // From above, Newton's steps come down to that without crossing it.
                let mut x = e.min(0.99);
                for _ in 0..40 {
                    let [stress, slope] = bulged(x);
                    let step = (x + stress / bulk - e) / (1. + slope / bulk);
                    x -= step;
                    if step.abs() < 1e-14 {
                        break;
                    }
                }
                let [stress, slope] = bulged(x);
                [stress, slope / (1. + slope / bulk)]
            }
            Self::Cells {
                young,
                folds,
                stays,
                back,
                ..
            } => {
                if e >= most {
                    return self.fresh(e);
                }
                let folded = (most - folds / young).max(0.);
                let (from, back) = (stays * folded, 1. + (back - 1.) * folded / most);
                if e <= from {
                    return [0.; 2];
                }
                let top = self.fresh(most)[0];
                let share = (e - from) / (most - from);
                [
                    top * share.powf(back),
                    top * back * share.powf(back - 1.) / (most - from),
                ]
            }
            Self::Fibre { back, stays, .. } => {
                if e >= most {
                    return self.fresh(e);
                }
                let from = stays * most;
                if e <= from {
                    return [0.; 2];
                }
                let b = back[0] * (-back[1] * most).exp() + back[2];
                let a = self.fresh(most)[0] / (b * (most - from)).exp_m1();
                [
                    a * (b * (e - from)).exp_m1(),
                    a * b * (b * (e - from)).exp(),
                ]
            }
        }
    }
    /// The first time that it is pressed this far.
    fn fresh(&self, e: f64) -> [f64; 2] {
        match *self {
            Self::Rubber { .. } => self.press(e, e, Room(0.)),
            Self::Cells {
                young,
                folds,
                rises,
                packs,
                ..
            } => {
                let first = folds / young;
                if e <= first {
                    return [young * e, young];
                }
                let e = e.min(0.95);
                let (more, left) = (e - first, 1. - e);
                let close = more / left;
                let slope = rises + 3. * packs * close * close * (1. - first) / (left * left);
                [
                    folds * (1. + rises * more + packs * close.powi(3)),
                    folds * slope,
                ]
            }
            Self::Fibre {
                grows: [a, b],
                known,
                ..
            } => {
                let from = e.min(known);
                let slope = a * b * (b * from).exp();
                [a * (b * from).exp_m1() + slope * (e - from), slope]
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pressing_further_takes_more() {
        for soft in [Soft::RUBBER, Soft::CORK, Soft::SPRUCE, Soft::FIBRE] {
            for room in [0., 1., 5., 20.].map(Room) {
                let all: Vec<_> = (0..95)
                    .map(|i| soft.press(0.01 * f64::from(i), 0., room))
                    .collect();
                let falls = all
                    .windows(2)
                    .position(|w| w[1][0] <= w[0][0] || w[1][1] <= 0.);
                assert_eq!(falls, None, "per cent, {soft:?} {room:?}");
            }
        }
    }

    /// A solver walks down these slopes.
    #[test]
    fn slopes_belong_to_their_curves() {
        for soft in [Soft::RUBBER, Soft::CORK, Soft::SPRUCE, Soft::FIBRE] {
            for most in [0., 0.12, 0.3] {
                for i in 1..30 {
                    let (e, room) = (0.0101 * f64::from(i), Room(2.));
                    let at = |e: f64| soft.press(e, most, room);
                    let real = (at(e + 1e-7)[0] - at(e - 1e-7)[0]) / 2e-7;
                    let said = at(e)[1];
                    assert!(
                        (real - said).abs() < 0.03 * said.abs() + 1.,
                        "{real} {said} at {e} after {most}"
                    );
                }
            }
        }
    }
}
