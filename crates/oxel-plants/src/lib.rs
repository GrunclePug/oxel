//! Trees that hold by their roots. A stiff plate of soil and roots hangs on
//! strands and rests on pads, and each takes its strength from the soil at its
//! own depth. Wind, a bumper, a cable, a flood, a spade and frost are loads on
//! that one law or changes of that soil, so nothing decides beforehand whether
//! a tree uproots or breaks.
pub mod around;
pub mod beam;
pub mod bits;
pub mod floor;
pub mod forest;
pub mod grove;
pub mod limbs;
pub mod math;
pub mod moving;
pub mod roots;
pub mod shape;
pub mod soil;
pub mod species;
pub mod stand;
pub mod strength;
pub mod sway;
pub mod water;
pub mod winch;
pub mod woods;
pub use roots::{LAW, Law, Roots};
pub use soil::{Ground, Soil};
pub use species::{Species, Tree};
