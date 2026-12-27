//! Water in three dimensions, only where something stirs it.
#![expect(
    unsafe_code,
    reason = "vector instructions, and rows of one tile that several threads fill side by side"
)]
pub mod air;
mod beside;
pub mod block;
pub mod carry;
pub mod cells;
pub mod churn;
mod contact;
pub mod foam;
mod lanes;
pub mod leap;
pub mod press;
pub mod race;
mod shares;
pub mod solid;
pub mod spinner;
pub mod world;
pub use block::{Block, Books, PARTS};
pub use contact::{HullContact, Strip};
pub use race::{AROUND, Race};
pub use solid::{Bottom, Solid};
pub use spinner::{Section, Spinner};
pub use world::{Push, Screw, Shown, Stirred, Work};
