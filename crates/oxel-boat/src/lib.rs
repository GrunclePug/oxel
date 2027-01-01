//! A boat that only its turning blades push.
//!
//! [`Boat`] is what a game steers: a [`Guest`](oxel_ground::Guest) of a
//! [`Domain`](oxel_ground::Domain). The laws below it know no world and run alone.
pub mod whitewater;
pub mod body;
mod checkpoint;
mod contact;
mod craft;
pub use craft::state;
pub mod data;
pub mod designs;
pub mod fin;
pub mod foil;
pub mod hull;
pub mod limbs;
/// Painted hulls and moving parts, available with the `draw` feature.
#[cfg(any(feature = "draw", test))]
pub mod look;
pub mod prop;
pub mod race;
pub mod shapes;
pub mod skiff;
pub mod solid;
pub mod tow;
pub mod tuning;
pub mod vessel;
pub mod waves;
pub use checkpoint::Checkpoint;
pub use craft::{Blades, Boat, Controls, Gauges, Leg, Pose, Section, Wake};
