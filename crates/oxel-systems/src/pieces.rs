//! What of a body is solid, piece by piece, for whatever may run into it: another body, a
//! trunk, sand that flies, the wind.
//!
//! Whoever moves a body puts its [`Pieces`] under its slot in
//! [`Ports::pieces`](crate::Ports::pieces). All that wants to know what is in the way takes
//! them from there, in the pose that the body has in [`Ports::bodies`](crate::Ports::bodies)
//! at a moment of its own. So a thing is described once, and nobody asks what it is.
//!
//! What flows along a body and what cuts into the ground is its [`skin`](crate::skin).
use crate::{Keep, Quat, Slot, Tape, Vec3, keep, turned};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

/// A form without hollows around its own origin, m. Round ones stand along their Y axis.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub enum Shape {
    Ball {
        radius: f64,
    },
    /// Half of each side.
    Cuboid {
        half: Vec3,
    },
    Cylinder {
        radius: f64,
        half: f64,
    },
    /// A cylinder of twice `half` with half a ball on each end.
    Capsule {
        radius: f64,
        half: f64,
    },
    /// The smallest one around these points.
    Hull {
        points: Vec<Vec3>,
    },
}
impl Default for Shape {
    fn default() -> Self {
        Self::Ball { radius: 0. }
    }
}
fn long(v: Vec3) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}
impl Shape {
    pub fn cuboid(half: Vec3) -> Self {
        Self::Cuboid { half }
    }
    pub fn ball(radius: f64) -> Self {
        Self::Ball { radius }
    }
    /// How far it goes from its own origin, m.
    pub fn reach(&self) -> f64 {
        match self {
            Self::Ball { radius } => *radius,
            Self::Cuboid { half } => long(*half),
            Self::Cylinder { radius, half } => radius.hypot(*half),
            Self::Capsule { radius, half } => radius + half,
            Self::Hull { points } => points.iter().map(|p| long(*p)).fold(0., f64::max),
        }
    }
    /// The box around it, in its own axes: from one corner to the other.
    pub fn bounds(&self) -> [Vec3; 2] {
        let around = |half: Vec3| [half.map(|h| -h), half];
        match self {
            Self::Ball { radius } => around([*radius; 3]),
            Self::Cuboid { half } => around(*half),
            Self::Cylinder { radius, half } => around([*radius, *half, *radius]),
            Self::Capsule { radius, half } => around([*radius, half + radius, *radius]),
            Self::Hull { points } => points.iter().fold(
                [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]],
                |[low, high], p| {
                    [
                        std::array::from_fn(|k| low[k].min(p[k])),
                        std::array::from_fn(|k| high[k].max(p[k])),
                    ]
                },
            ),
        }
    }
}
/// Its kind, and its measures as points.
impl Keep for Shape {
    fn keep(&mut self, tape: &mut Tape) {
        let (mut kind, mut points) = match std::mem::take(self) {
            Self::Ball { radius } => (0_u8, vec![[radius, 0., 0.]]),
            Self::Cuboid { half } => (1, vec![half]),
            Self::Cylinder { radius, half } => (2, vec![[radius, half, 0.]]),
            Self::Capsule { radius, half } => (3, vec![[radius, half, 0.]]),
            Self::Hull { points } => (4, points),
        };
        kind.keep(tape);
        points.keep(tape);
        let [radius, half, _] = points.first().copied().unwrap_or_default();
        *self = match kind {
            0 => Self::Ball { radius },
            1 => Self::Cuboid {
                half: points.first().copied().unwrap_or_default(),
            },
            2 => Self::Cylinder { radius, half },
            3 => Self::Capsule { radius, half },
            _ => Self::Hull { points },
        };
    }
}

/// How a piece answers something hard and narrow, such as a trunk.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gives {
    /// N for each metre that it gives way.
    pub stiff: f64,
    /// Share of that way that springs back.
    pub springs: f64,
    /// Friction of bark on it.
    pub grip: f64,
}
impl Gives {
    /// Harder than wood, with the friction of steel on green wood that Lundström 2009
    /// measured. It is the wood under its edge that gives way: 5 % of 119 kJ in 20 to
    /// 75 mm, from the same.
    pub const HARD: Self = Self {
        stiff: 5e6,
        springs: 0.2,
        grip: 0.3,
    };
    /// The front of a pickup in crash tests takes about 1 MN/m, and cars leave a fast impact
    /// with 0.1 to 0.2 of their speed. The friction of bark on it is a guess.
    pub const SHEET: Self = Self {
        stiff: 1e6,
        springs: 0.04,
        grip: 0.4,
    };
    pub const TYRE: Self = Self {
        stiff: 2.5e5,
        springs: 1.,
        grip: 0.7,
    };
}
impl Default for Gives {
    fn default() -> Self {
        Self::HARD
    }
}

/// Who runs into a piece. A boat is open for a crate and for sand, but a trunk lies across
/// it from side to side. Feet step onto a low thing, so for a crate a person begins above
/// their knees, and still it is their shins that stop the sand.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Meets {
    /// Other bodies.
    pub bodies: bool,
    pub trunks: bool,
    /// Whatever is small or flows: grains, drops, the wind.
    pub grains: bool,
}
impl Meets {
    pub const BODIES: Self = Self {
        bodies: true,
        trunks: false,
        grains: false,
    };
    pub const TRUNKS: Self = Self {
        bodies: false,
        trunks: true,
        grains: false,
    };
    pub const GRAINS: Self = Self {
        bodies: false,
        trunks: false,
        grains: true,
    };
    pub const fn and(self, o: Self) -> Self {
        Self {
            bodies: self.bodies || o.bodies,
            trunks: self.trunks || o.trunks,
            grains: self.grains || o.grains,
        }
    }
}
/// All of them.
impl Default for Meets {
    fn default() -> Self {
        Self::BODIES.and(Self::TRUNKS).and(Self::GRAINS)
    }
}

/// One piece of a body.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub shape: Shape,
    /// From the centre of mass of the body, in its axes.
    pub at: Vec3,
    pub turn: Quat,
    pub gives: Gives,
    pub meets: Meets,
}
impl Default for Piece {
    fn default() -> Self {
        Self::new(Shape::default())
    }
}
impl Piece {
    /// One that all run into, as hard as steel.
    pub fn new(shape: Shape) -> Self {
        Self {
            shape,
            at: [0.; 3],
            turn: [0., 0., 0., 1.],
            gives: Gives::default(),
            meets: Meets::default(),
        }
    }
    /// A box between two corners.
    pub fn block([low, high]: [Vec3; 2]) -> Self {
        let half: Vec3 = std::array::from_fn(|k| (high[k] - low[k]) * 0.5);
        Self {
            at: std::array::from_fn(|k| low[k] + half[k]),
            ..Self::new(Shape::Cuboid { half })
        }
    }
    pub fn at(self, at: Vec3) -> Self {
        Self { at, ..self }
    }
    pub fn turned(self, turn: Quat) -> Self {
        Self { turn, ..self }
    }
    pub fn gives(self, gives: Gives) -> Self {
        Self { gives, ..self }
    }
    pub fn meets(self, meets: Meets) -> Self {
        Self { meets, ..self }
    }
    /// The place of a point that is told from its own middle and in its own axes.
    pub fn place(&self, own: Vec3) -> Vec3 {
        let arm = turned(self.turn, own);
        std::array::from_fn(|k| self.at[k] + arm[k])
    }
}

/// All pieces of one body. Copies share them.
#[derive(Clone, Debug)]
pub struct Pieces {
    all: Arc<[Piece]>,
    /// Friction against another body.
    pub friction: f64,
}
impl Default for Pieces {
    fn default() -> Self {
        Self::new([])
    }
}
/// The very same ones. Those that only look alike count as new.
impl PartialEq for Pieces {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.all, &other.all) && self.friction == other.friction
    }
}
impl Pieces {
    /// With the friction of dry wood on wood or on stone, 0.25 to 0.6 (Bowden and Tabor
    /// 1950, The Friction and Lubrication of Solids).
    pub fn new(all: impl IntoIterator<Item = Piece>) -> Self {
        Self {
            all: all.into_iter().collect(),
            friction: 0.45,
        }
    }
    pub fn rubbing(self, friction: f64) -> Self {
        Self { friction, ..self }
    }
    pub fn iter(&self) -> std::slice::Iter<'_, Piece> {
        self.all.iter()
    }
}

/// The pieces of all bodies that have some, under the slots of these.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Solids {
    all: Vec<Option<(Slot, Pieces)>>,
    changes: u64,
}
impl Solids {
    /// Put the very same ones there again, and nothing has changed.
    pub fn set(&mut self, slot: Slot, pieces: Pieces) {
        if self.get(slot) == Some(&pieces) {
            return;
        }
        let index = slot.index() as usize;
        if self.all.len() <= index {
            self.all.resize_with(index + 1, || None)
        }
        self.all[index] = Some((slot, pieces));
        self.changed();
    }
    /// Never the same number twice, or a reader would take what a save brings for what they
    /// have seen.
    fn changed(&mut self) {
        static LAST: AtomicU64 = AtomicU64::new(0);
        self.changes = LAST.fetch_add(1, Ordering::Relaxed) + 1;
    }
    pub fn get(&self, slot: Slot) -> Option<&Pieces> {
        self.all
            .get(slot.index() as usize)?
            .as_ref()
            .filter(|s| s.0 == slot)
            .map(|s| &s.1)
    }
    pub fn leave(&mut self, slot: Slot) {
        if self.get(slot).is_none() {
            return;
        }
        self.all[slot.index() as usize] = None;
        self.changed();
    }
    pub fn iter(&self) -> impl Iterator<Item = (Slot, &Pieces)> {
        self.all
            .iter()
            .flatten()
            .map(|(slot, pieces)| (*slot, pieces))
    }
    /// Another number as soon as one has come, changed or left.
    pub fn changes(&self) -> u64 {
        self.changes
    }
}

/// What a reader makes of the pieces of each body, made anew only for one whose pieces are
/// others.
#[derive(Clone, Debug)]
pub struct Seen<T> {
    changes: Option<u64>,
    all: std::collections::BTreeMap<Slot, (Pieces, T)>,
}
impl<T> Default for Seen<T> {
    fn default() -> Self {
        Self {
            changes: None,
            all: Default::default(),
        }
    }
}
impl<T> Seen<T> {
    /// `make` gets what was there before. A body for which it makes nothing is left out.
    /// The answer is what has gone.
    pub fn look(
        &mut self,
        solids: &Solids,
        mut make: impl FnMut(Slot, &Pieces, Option<T>) -> Option<T>,
    ) -> Vec<(Slot, T)> {
        if self.changes.replace(solids.changes) == Some(solids.changes) {
            return vec![];
        }
        let mut old = std::mem::take(&mut self.all);
        for (slot, pieces) in solids.iter() {
            let made = match old.remove(&slot) {
                Some((was, made)) if was == *pieces => Some(made),
                was => make(slot, pieces, was.map(|w| w.1)),
            };
            if let Some(made) = made {
                self.all.insert(slot, (pieces.clone(), made));
            }
        }
        old.into_iter()
            .map(|(slot, (_, made))| (slot, made))
            .collect()
    }
    pub fn get(&self, slot: Slot) -> Option<&T> {
        self.all.get(&slot).map(|s| &s.1)
    }
    pub fn iter(&self) -> impl Iterator<Item = (Slot, &T)> {
        self.all.iter().map(|(slot, s)| (*slot, &s.1))
    }
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (Slot, &mut T)> {
        self.all.iter_mut().map(|(slot, s)| (*slot, &mut s.1))
    }
    pub fn get_mut(&mut self, slot: Slot) -> Option<&mut T> {
        self.all.get_mut(&slot).map(|s| &mut s.1)
    }
}

keep!(Gives {
    stiff,
    springs,
    grip
});
keep!(Meets {
    bodies,
    trunks,
    grains
});
keep!(Piece {
    shape,
    at,
    turn,
    gives,
    meets
});
impl Keep for Pieces {
    fn keep(&mut self, tape: &mut Tape) {
        let mut all = self.all.to_vec();
        all.keep(tape);
        self.friction.keep(tape);
        if tape.plays() {
            self.all = all.into()
        }
    }
}
impl Keep for Solids {
    fn keep(&mut self, tape: &mut Tape) {
        self.all.keep(tape);
        if tape.plays() {
            self.changed()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Body, Look};

    fn shapes() -> [Shape; 5] {
        let corner = |i: usize| [0, 1, 2].map(|k| if i >> k & 1 == 0 { 0.1 } else { 0.4 });
        [
            Shape::ball(0.3),
            Shape::cuboid([1., 2., 3.]),
            Shape::Cylinder {
                radius: 0.5,
                half: 0.1,
            },
            Shape::Capsule {
                radius: 0.2,
                half: 0.4,
            },
            Shape::Hull {
                points: (0..8).map(corner).collect(),
            },
        ]
    }
    #[test]
    fn a_block_is_where_its_corners_are() {
        let piece = Piece::block([[1., 0., -2.], [3., 4., 2.]]);
        assert_eq!(
            (piece.at, piece.shape.bounds()),
            ([2., 2., 0.], [[-1., -2., -2.], [1., 2., 2.]])
        );
        assert_eq!(
            (piece.place([-1., -2., -2.]), piece.shape.reach()),
            ([1., 0., -2.], 3.)
        );
        for shape in shapes() {
            let [low, high] = shape.bounds();
            assert!(
                (0..3).all(|k| shape.reach() >= high[k].max(-low[k]) - 1e-12),
                "{shape:?}"
            );
        }
    }
    /// Who looks again and again compares a number, and works again only for what is new.
    #[test]
    fn only_what_is_new_is_looked_at_again() {
        let mut bodies = Look::<Body>::default();
        let [a, b] = [0, 1].map(|_| bodies.enter(vec![Body::default()]));
        let mut all = Solids::default();
        let ball = Pieces::new([Piece::new(Shape::ball(1.))]);
        let mut seen = Seen::<usize>::default();
        let mut made = 0;
        let mut look = |all: &Solids| {
            let gone = seen.look(all, |_, pieces, was| {
                made += 1;
                Some(pieces.iter().count() + 10 * was.unwrap_or(0))
            });
            (made, gone, seen.iter().map(|s| *s.1).collect::<Vec<_>>())
        };
        all.set(a, ball.clone());
        assert_eq!(look(&all), (1, vec![], vec![1]));
        all.set(a, ball.clone());
        all.set(b, ball.clone());
        assert_eq!(look(&all), (2, vec![], vec![1, 1]));
        all.set(a, Pieces::new(ball.iter().cloned()));
        assert_eq!(look(&all), (3, vec![], vec![11, 1]));
        all.leave(a);
        assert_eq!(look(&all), (3, vec![(a, 11)], vec![1]));
        assert!(all.get(a).is_none() && all.get(b) == Some(&ball));
    }
    #[test]
    fn all_shapes_come_back_from_a_tape() {
        let mut bodies = Look::<Body>::default();
        let slot = bodies.enter(vec![Body::default()]);
        let mut all = Solids::default();
        let of = |shape| {
            Piece::new(shape)
                .at([1., 2., 3.])
                .gives(Gives::TYRE)
                .meets(Meets::TRUNKS)
        };
        all.set(slot, Pieces::new(shapes().map(of)).rubbing(0.7));
        let mut tape = Tape::default();
        all.keep(&mut tape);
        let mut back = Solids::default();
        back.keep(&mut Tape {
            plays: true,
            at: 0,
            ..tape
        });
        let [was, now] = [&all, &back].map(|s| s.get(slot).unwrap());
        assert!(was.iter().eq(now.iter()) && now.friction == 0.7);
    }
}
