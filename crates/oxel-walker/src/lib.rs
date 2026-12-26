//! A person on the ground of `oxel-ground`: a body on two legs that steps.
pub mod deck;
#[cfg(feature = "draw")]
pub mod draw;
pub mod effort;
pub mod footing;
pub mod gait;
mod person;
mod pose;
pub mod skeleton;
mod step;
mod swim;
pub mod water;
pub use deck::Deck;
pub use person::{Books, Build, Intent, Person, Sole, Swimming};
pub use pose::Shown;
