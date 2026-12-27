//! One address for every representation of a place.
//! A missing cube is a function of its address and the world's generator.
mod address;
mod record;

pub use address::*;
pub use oxel_systems::{Border, Span, Time};
pub use record::*;
