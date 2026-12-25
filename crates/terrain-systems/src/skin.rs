//! What a moving thing is shaped like, and what the ground, the water and the
//! air do to that shape.
//!
//! A body has a skin of small flat [`Face`]s. Everything that it can meet, a
//! [`Medium`], answers the same question for each of them: what pushes on you,
//! and what do you move? So a boat, a truck, a shovel, a tree or a foot bring
//! their shape, their mass and what drives them, and nothing else.
//!
//! - **Shape.** A [`Form`] is a closed skin in the axes of what it belongs to.
//!   [`Form::loft`] makes blades, fins, beams, wheels and buckets. A thin thing
//!   has an edge, which is a face with little area that cuts, and sides that
//!   slide. Nobody has to say which is which.
//! - **Parts.** A propeller, a wheel or an auger is a [`Part`] with a place of its
//!   own under the slot of the body in [`Ports::bodies`](crate::Ports::bodies). So
//!   it has its own pose, its own spin and its own pushes, and what drives it
//!   feels the torque.
//! - **Who answers.** Put a [`Skin`] under the slot of your body in
//!   [`Ports::skins`](crate::Ports::skins), and each medium that has a system there
//!   pushes it from then on. Without a graph, call [`meet`] with a medium.
//! - **Any step.** A face says what it moves over a span of time and gets
//!   impulses for that span. [`meet`] looks again as often as the faces need.
//! - **Two sides.** A medium books the opposite of every impulse in
//!   [`Medium::book`], and moves what the face moved out of its way.
//!
//! This one digs a spade into clay that yields at 50 kPa and lets go when the
//! hand does:
//!
//! ```
//! use terrain_systems::{*, skin::*};
//!
//! struct Clay { taken: Vec3 }
//! impl Medium for Clay {
//!     const STRIDE: f64 = 0.02;
//!     fn look(&mut self, faces: &[Face], _: &[std::ops::Range<usize>], inside: &mut Vec<usize>) {
//!         inside.extend((0..faces.len()).filter(|i| faces[*i].at[1] < 0.));
//!     }
//!     fn answer(&self, _: usize, face: &Face) -> Answer {
//!         let into = (0..3).map(|k| face.velocity[k] * face.out[k]).sum::<f64>();
//!         if into <= 0. { return Answer::default() } // it only pushes
//!         Answer { drag: face.out.map(|n| -5e4 * face.area * n), ..Answer::default() }
//!     }
//!     fn book(&mut self, _: usize, _: &Face, impulse: Vec3, _: f64) {
//!         self.taken = std::array::from_fn(|k| self.taken[k] - impulse[k]);
//!     }
//! }
//!
//! // 20 cm wide, 30 cm long and 4 mm thick, with its middle at the surface.
//! let spade = Skin::of(Form::block([0.2, 0.3, 0.004], 0.05));
//! let mobility = std::array::from_fn(|i| std::array::from_fn(|j| if i == j { [0.5, 5.][i / 3] } else { 0. }));
//! let mut hand = Body { mobility, ..Body::default() }; // 2 kg
//! let (mut clay, dt) = (Clay { taken: [0.; 3] }, 1. / 60.);
//! let mut step = |hand: &mut Body, force: f64| {
//!     let due = [Push::at(0, [0.; 3], [0., -force * dt, 0.])];
//!     let push = meet(&mut clay, &spade, &[*hand], &due, Location::default(), dt)[0];
//!     hand.twist[1] += 0.5 * (due[0].six[1] + push.six[1]);
//!     hand.at = hand.at.translated([0., hand.twist[1] * dt, 0.]);
//! };
//! // Its edge has 8 cm², so it takes 40 N.
//! (0..30).for_each(|_| step(&mut hand, 30.));
//! assert!(hand.at.local[1].abs() < 1e-4);
//! (0..6).for_each(|_| step(&mut hand, 60.));
//! assert!(hand.at.local[1] < -0.03);
//! ```
use crate::{Keep, Slot, Tape, Vec3, keep};
use std::{ops::Range, sync::Arc};

mod form;
mod meet;
pub use meet::meet;

/// A small flat piece of a skin.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Face {
    /// Its middle, m. In a [`Form`] from the centre of mass and in the axes of the
    /// part, for a [`Medium`] from the place that [`meet`] was given.
    pub at: Vec3,
    /// Away from the body, of unit length.
    pub out: Vec3,
    /// m².
    pub area: f64,
    /// m/s. In a [`Form`] what it does beyond the motion of the part, like the
    /// belt of a digger.
    pub velocity: Vec3,
}
keep!(Face {
    at,
    out,
    area,
    velocity
});

/// A closed skin in the axes of the part that it belongs to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Form {
    pub faces: Vec<Face>,
    /// Friction against loose ground over that of the ground on itself, from 0
    /// to 1. Smooth steel has about 0.5, rough or rusty steel 0.7, and what is
    /// studded or lugged 1 (Potyondy 1961, Géotechnique 11, 339, table 10).
    pub rough: f64,
}

/// A piece of a body that moves as a whole. The one with the index `k` moves as
/// the place `k` of the body does in [`Ports::bodies`](crate::Ports::bodies).
#[derive(Clone, Debug, Default)]
pub struct Part {
    pub form: Arc<Form>,
    /// It sits in the first part and only turns there, about this axis of its
    /// own through its centre of mass. The `mobility` of its body then has to say
    /// how easily it turns. Its owner hands the rest of a push on to the first.
    /// Without an axis it is as free as its own body.
    pub axis: Option<Vec3>,
}
impl PartialEq for Part {
    fn eq(&self, other: &Self) -> bool {
        self.axis == other.axis && Arc::ptr_eq(&self.form, &other.form)
    }
}

/// Which media shall push something. Its owner works out the others.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Media {
    pub ground: bool,
    pub water: bool,
    pub air: bool,
}
impl Default for Media {
    fn default() -> Self {
        Self {
            ground: true,
            water: true,
            air: true,
        }
    }
}

/// The skin of one body.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Skin {
    pub parts: Vec<Part>,
    pub asks: Media,
}
impl Skin {
    /// Of something in one piece.
    pub fn of(form: Form) -> Self {
        Self {
            parts: vec![Part {
                form: Arc::new(form),
                axis: None,
            }],
            asks: Media::default(),
        }
    }
    /// With a wheel, a propeller or an auger that turns about an axis of its own.
    pub fn with(mut self, form: Form, axis: Vec3) -> Self {
        self.parts.push(Part {
            form: Arc::new(form),
            axis: Some(axis),
        });
        self
    }
}

/// The skins of all bodies that have one, under the slots of their bodies.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Skins(Vec<Option<(Slot, Skin)>>);
impl Skins {
    pub fn set(&mut self, slot: Slot, skin: Skin) {
        let index = slot.index() as usize;
        if self.0.len() <= index {
            self.0.resize_with(index + 1, || None)
        }
        self.0[index] = Some((slot, skin));
    }
    pub fn get(&self, slot: Slot) -> Option<&Skin> {
        self.0
            .get(slot.index() as usize)?
            .as_ref()
            .filter(|s| s.0 == slot)
            .map(|s| &s.1)
    }
    pub fn leave(&mut self, slot: Slot) {
        if self.get(slot).is_some() {
            self.0[slot.index() as usize] = None
        }
    }
    pub fn iter(&self) -> impl Iterator<Item = (Slot, &Skin)> {
        self.0.iter().flatten().map(|(slot, skin)| (*slot, skin))
    }
}

keep!(Media { ground, water, air });
keep!(Form { faces, rough });
keep!(Skin { parts, asks });
impl Keep for Part {
    fn keep(&mut self, tape: &mut Tape) {
        let mut form = (*self.form).clone();
        form.keep(tape);
        if tape.plays() {
            self.form = Arc::new(form)
        }
        self.axis.keep(tape);
    }
}
impl Keep for Skins {
    fn keep(&mut self, tape: &mut Tape) {
        self.0.keep(tape)
    }
}

/// What a medium does to a face, in N on the body.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Answer {
    /// The same however it moves: the weight of the water under a hull.
    pub still: Vec3,
    /// Lasts only as long as the face moves and takes energy from it: sand that
    /// it ploughs, water that it drags along. It may depend on the velocity in
    /// any way, but never points along it.
    pub drag: Vec3,
}

/// Ground, water, air, snow, cloth: whatever a skin can meet.
pub trait Medium {
    /// How far a face may go before the medium has to look again, m. A skin whose
    /// faces are longer than four times that goes a quarter of their length.
    const STRIDE: f64;
    /// Look at all faces where they are now, and say which are in it. `parts` are
    /// the faces of each part, in the order of the skin.
    fn look(&mut self, faces: &[Face], parts: &[Range<usize>], inside: &mut Vec<usize>);
    /// What pushes on one of those at the velocity that it has here, which is not
    /// yet the one that it will have.
    fn answer(&self, index: usize, face: &Face) -> Answer;
    /// It moved like this for `dt` seconds and got this impulse in N s. The
    /// other side of that belongs to the medium.
    fn book(&mut self, index: usize, face: &Face, impulse: Vec3, dt: f64);
}
