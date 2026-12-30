//! The sides of the truck's panels as something that water runs over: how far a side goes on
//! before something stands on it, and what is behind its edge. All places are in the frame
//! of the body, so nothing here ever changes.
use crate::hull::near;
use oxel_systems::math::*;
use oxel_vehicle::rigid::HULL_BOXES;

/// One side of a panel.
#[derive(Clone, Copy, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct Face {
    pub panel: u8,
    pub axis: u8,
    /// The side at the upper end of the axis.
    pub up: bool,
}
/// What water finds at an edge.
#[derive(Clone, Copy, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) enum Next {
    Open,
    /// A side that goes on as this one does.
    Level(Face),
    /// A side that stands on this one.
    Corner(Face),
    /// Another panel, which covers the side already here.
    Covered,
}
pub(crate) fn sign(up: bool) -> f64 {
    if up { 1. } else { -1. }
}

/// The panels around a place.
pub(crate) fn holding(p: Vec3) -> impl Iterator<Item = usize> {
    near(p, p).filter(move |&i| {
        let [lo, hi] = HULL_BOXES[i];
        (0..3).all(|k| lo[k] < p[k] && p[k] < hi[k])
    })
}

impl Face {
    /// A step from one panel to the next that water runs over, and a gap between them, m.
    const STEP_M: f64 = 0.01;
    const GAP_M: f64 = 2e-3;
    /// The tailgate, the sides of the bed and the rails on the roof are thinner than this
    /// in m, and water finds its way under them. The cab and the engine are not.
    const THIN_M: f64 = 0.2;

    pub fn number(self) -> u16 {
        6 * u16::from(self.panel) + 2 * u16::from(self.axis) + u16::from(self.up)
    }
    pub fn numbered(n: u16) -> Self {
        Self {
            panel: (n / 6) as u8,
            axis: (n % 6 / 2) as u8,
            up: n % 2 == 1,
        }
    }
    /// The side on which something lies that touches the body there, with that normal.
    pub fn under(p: Vec3, normal: Vec3) -> Self {
        let axis = (1..3).fold(0, |a, k| {
            if normal[k].abs() > normal[a].abs() {
                k
            } else {
                a
            }
        });
        let up = normal[axis] > 0.;
        let off = |i: usize| {
            let far: Vec3 = std::array::from_fn(|k| {
                let [lo, hi] = HULL_BOXES[i];
                if k == axis {
                    p[k] - if up { hi[k] } else { lo[k] }
                } else {
                    p[k] - p[k].clamp(lo[k], hi[k])
                }
            });
            dot(far, far)
        };
        let closest =
            |some: &mut dyn Iterator<Item = usize>| some.min_by(|&a, &b| off(a).total_cmp(&off(b)));
        const REACH: f64 = 0.02;
        let panel = closest(&mut near(p.map(|v| v - REACH), p.map(|v| v + REACH)))
            .or_else(|| closest(&mut (0..HULL_BOXES.len())));
        Self {
            panel: panel.unwrap_or(0) as u8,
            axis: axis as u8,
            up,
        }
    }

    pub fn axis(self) -> usize {
        usize::from(self.axis)
    }
    pub fn sign(self) -> f64 {
        sign(self.up)
    }
    /// The two axes along it.
    pub fn along(self) -> [usize; 2] {
        [(self.axis() + 1) % 3, (self.axis() + 2) % 3]
    }
    pub fn end(self, axis: usize, up: bool) -> f64 {
        HULL_BOXES[usize::from(self.panel)][usize::from(up)][axis]
    }
    /// Where somebody comes out who gets through to the other side of a thin panel.
    pub fn through(self) -> Option<f64> {
        let far = self.end(self.axis(), !self.up);
        ((far - self.end(self.axis(), self.up)).abs() < Self::THIN_M).then_some(far)
    }
    /// A place on it, or so far in front of it.
    pub fn at(self, [a, b]: [f64; 2], off: f64) -> Vec3 {
        let mut p = [0.; 3];
        let [first, second] = self.along();
        (p[first], p[second]) = (a, b);
        p[self.axis()] = self.end(self.axis(), self.up) + self.sign() * off;
        p
    }
    /// When two boxes overlap, the surface of the body in this direction
    /// is on the outermost box. Each such step advances along the normal.
    pub fn covering(self, from: [f64; 2]) -> Option<Self> {
        let end = |face: Self| face.sign() * face.end(face.axis(), face.up);
        holding(self.at(from, Self::STEP_M))
            .map(|i| Self {
                panel: i as u8,
                ..self
            })
            .max_by(|&a, &b| end(a).total_cmp(&end(b)))
    }
    /// Where the side ends for somebody who goes from a place on it along the first or
    /// second of its axes, up or down, and what is there.
    pub fn beyond(self, m: usize, up: bool, from: [f64; 2]) -> (f64, Next) {
        let d = self.along()[m];
        // Somebody who stands at a wall already does not stand in it.
        let mut here = from;
        here[m] -= sign(up) * 1e-6;
        if holding(self.at(here, Self::STEP_M)).next().is_some() {
            return (from[m], Next::Covered);
        }
        let rim = self.end(d, up);
        let mut to = from;
        to[m] = rim + sign(up) * Self::GAP_M;
        // Whatever stands on the side ends it before its rim.
        let (start, end) = (self.at(from, Self::STEP_M), self.at(to, Self::STEP_M));
        let ends = |i: usize| {
            let [lo, hi] = HULL_BOXES[i];
            let beside = (0..3).any(|k| k != d && !(lo[k] < start[k] && start[k] < hi[k]));
            let (first, last) = if up { (lo[d], hi[d]) } else { (-hi[d], -lo[d]) };
            let (start, end) = (sign(up) * start[d], sign(up) * end[d]);
            (!beside && first < end && last > start).then(|| first.max(start))
        };
        let [lo, hi] = if up { [start, end] } else { [end, start] };
        let wall = near(lo, hi)
            .filter_map(|i| Some((ends(i)?, i)))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((at, i)) = wall {
            let at = sign(up) * at;
            let at = if up { at.min(rim) } else { at.max(rim) };
            return (
                at,
                Next::Corner(Self {
                    panel: i as u8,
                    axis: d as u8,
                    up: !up,
                }),
            );
        }
        let level = |i: usize| Self {
            panel: i as u8,
            ..self
        };
        let out = |i: usize| self.sign() * level(i).end(self.axis(), self.up);
        let next = holding(self.at(to, -Self::STEP_M)).max_by(|&a, &b| out(a).total_cmp(&out(b)));
        (rim, next.map_or(Next::Open, |i| Next::Level(level(i))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every place on every side that nothing stands on, in a net of 6 cm.
    fn places() -> impl Iterator<Item = (Face, [f64; 2])> {
        (0..6 * HULL_BOXES.len() as u16)
            .map(Face::numbered)
            .flat_map(|face| {
                let [a, b] = face.along().map(|k| {
                    let [lo, hi] = [false, true].map(|up| face.end(k, up));
                    let n = ((hi - lo) / 0.06).ceil().max(1.);
                    (0..n as usize).map(move |i| lo + (i as f64 + 0.5) / n * (hi - lo))
                });
                a.flat_map(move |a| b.clone().map(move |b| (face, [a, b])))
            })
    }

    #[test]
    fn a_side_goes_on_until_something_stands_on_it() {
        let (mut open, mut level, mut corner) = (0, 0, 0);
        for (face, at) in
            places().filter(|&(f, at)| holding(f.at(at, Face::STEP_M)).next().is_none())
        {
            assert_eq!(Face::numbered(face.number()), face);
            for (m, up) in [(0, false), (0, true), (1, false), (1, true)] {
                let (end, next) = face.beyond(m, up, at);
                assert!(
                    sign(up) * (end - at[m]) >= 0.,
                    "{face:?} ends behind {at:?}"
                );
                // Nothing is in the way before that.
                for k in 0..20 {
                    let mut p = at;
                    p[m] += (f64::from(k) + 0.5) / 20. * (end - at[m]);
                    assert_eq!(
                        holding(face.at(p, Face::STEP_M)).next(),
                        None,
                        "{face:?} at {p:?}"
                    );
                }
                let mut p = at;
                p[m] = end + sign(up) * 1.5e-3;
                match next {
                    Next::Open => open += 1,
                    Next::Level(to) => {
                        level += 1;
                        assert!(to.panel != face.panel && (to.axis, to.up) == (face.axis, face.up));
                        let step = to.end(to.axis(), to.up) - face.end(face.axis(), face.up);
                        assert!(step.abs() <= Face::STEP_M, "{face:?} to {to:?} is {step} m");
                    }
                    Next::Covered => panic!("{face:?} is covered at {at:?}"),
                    Next::Corner(wall) => {
                        corner += 1;
                        assert!(
                            holding(face.at(p, Face::STEP_M)).any(|i| i == usize::from(wall.panel))
                        );
                        assert_eq!((wall.axis(), wall.up), (face.along()[m], !up));
                    }
                }
            }
        }
        assert!(
            open > 1000 && level > 1000 && corner > 1000,
            "{open} open, {level} level, {corner} corners"
        );
    }

    /// The panel between the front wheel arches has a part of its rear side in each, and the
    /// engine covers what lies between them.
    #[test]
    fn a_side_that_another_panel_covers_ends_there() {
        let behind = Face {
            panel: 13,
            axis: 2,
            up: false,
        };
        assert_eq!(behind.beyond(1, false, [0., 0.1]), (0.1, Next::Covered));
        for x in [-0.8, 0.8] {
            assert_eq!(behind.beyond(1, false, [x, 0.1]), (-0.225, Next::Open));
            let inwards = behind.beyond(0, x < 0., [x, 0.1]);
            assert!(
                inwards.0 == 0.645 * x.signum() && matches!(inwards.1, Next::Corner(_)),
                "{inwards:?}"
            );
            assert_eq!(behind.beyond(0, x < 0., [inwards.0, 0.1]), inwards);
        }
    }

    #[test]
    fn what_touches_a_side_is_found_on_it() {
        for (face, at) in places() {
            let p = face.at(at, 1e-3);
            if holding(face.at(at, Face::STEP_M)).next().is_some() {
                continue;
            }
            let mut normal = [0.; 3];
            normal[face.axis()] = face.sign();
            let found = Face::under(p, normal);
            // Two panels may share a plane.
            assert_eq!((found.axis, found.up), (face.axis, face.up));
            let off = found.end(face.axis(), face.up) - face.end(face.axis(), face.up);
            assert!(
                off.abs() < 2e-3,
                "{at:?} on {face:?} is taken for {found:?}"
            );
        }
    }

    #[test]
    fn the_bed_leaks_under_the_tailgate_and_not_into_the_cab() {
        let bed = Face {
            panel: 0,
            axis: 1,
            up: true,
        };
        let behind = |up| match bed.beyond(0, up, [-1.2, 0.1]).1 {
            Next::Corner(wall) => wall.through(),
            next => panic!("{next:?} ends the bed"),
        };
        assert_eq!((behind(false), behind(true)), (Some(-2.278), None));
        let Next::Corner(side) = bed.beyond(1, true, [-1.2, 0.1]).1 else {
            panic!("the bed has no side")
        };
        assert_eq!(side.through(), Some(0.645));
    }
}
