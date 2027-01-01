//! What sticks to things, and how their motion acts on it.
//!
//! Every object can carry a [`Coat`]: a texture over its whole [`Surface`] that says
//! how much of each material sits where, as weight and as thickness. Whatever the
//! object is, only the [`Motion`] of its texels counts. Gravity, turning and shaking
//! pull at what lies there, and [`oxel_soil::matter::coating`] says what that does: it holds,
//! creeps, runs down, gathers at an edge, dries, freezes, or leaves with the velocity
//! of the place where it was. A wheel throws mud because it turns, not because it is a
//! wheel, and nothing drips that is not wet.
//!
//! - **Nothing gets lost.** Weights are whole numbers of a small step, so what one side
//!   gains the other loses to the last of them, in any order and on any processor.
//! - **Only what changes costs.** Tiles without anything on them do not exist, and one
//!   that holds still sleeps until the pull has changed by more than it can bear.
//! - **Anything coats anything.** Where two things come apart, [`touch`] shares out what
//!   lies between them, by which of the two holds it better. Where a thing dips into
//!   the ground, snow or water, [`dip`] does the same for all of it that gets there.
//! - **Any step.** Everything takes `dt`.
//!
//! A drum with mud on it throws once it turns fast enough:
//!
//! ```
//! use oxel_coat::{shapes::Mesh, *};
//! use std::sync::Arc;
//!
//! let drum = Mesh::drum(0.3, 0.2, 0.05);
//! let surface = Arc::new(Surface::new(&drum.corners, &drum.triangles, 0.02));
//! let mut coat = Coat::new(surface, Base::RUBBER);
//! // 5 kg/m² of soft mud everywhere.
//! coat.spread(Stuff::Mud, 3.6, 0.6, |_| true);
//! coat.spread(Stuff::Water, 1.8, 1., |_| true);
//! let laid = coat.kg();
//!
//! let mut gone = vec![];
//! for speed in [1., 60.] {
//!     let motion = Motion { spin: [speed, 0., 0.], ..Motion::default() };
//!     (0..30).for_each(|_| coat.step(&motion, &Air::default(), 1. / 60., &mut gone));
//!     let thrown: f64 = gone.iter().map(|p| p.kg()).sum();
//!     assert_eq!(thrown > 0.5 * laid, speed > 50.);
//! }
//! ```
mod coat;
mod dip;
mod dust;
pub mod shapes;
mod splash;
mod surface;
mod touch;
pub use coat::{
    Air, Cloud, Coat, Heater, Load, Motion, Piece, Settings, Shelter, SpotVisual, Stats, Sunshine,
    state,
};
pub use dip::{Bed, Dipped, PreparedDip, Under, dip, finish_dip, prepare_dip};
pub use dust::{Puff, settle};
pub use oxel_soil::matter::coating::{Base, Habits, STUFFS, Stock, Stuff};
pub use splash::{Lump, pass, pass_hit, splash, splash_hit};
pub use surface::{Finish, Group, Link, STEP, Spot, Surface, TEXELS, TILE, pitch_near, way};
pub use touch::{Patch, touch};
