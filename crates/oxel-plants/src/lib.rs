//! Trees that hold by their roots. A stiff plate of soil and roots hangs on strands and rests on
//! pads, and every load meets that one law, so nothing decides beforehand whether a tree uproots or
//! breaks.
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
