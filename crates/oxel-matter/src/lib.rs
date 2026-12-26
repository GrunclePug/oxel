//! Solid materials by what was measured of them, for anything that is made of
//! them or lies between two of them. No shapes, no world, no solver.
//!
//! [`Soft`] is what gives way under a load that steel hardly feels: a seal, a
//! board, a sheet of cork. [`coating`] is what sticks: soil, snow, ice and water.
//! Strains count from the thickness when new and are positive when pressed.
pub mod coating;
mod relax;
mod soft;
pub use relax::{Ahead, Memory};
pub use soft::{Curve, Grip, Room, Soft};
