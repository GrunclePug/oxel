//! A person on the ground of `oxel-ground`: a body on two legs that steps.
mod climb;
pub mod deck;
#[cfg(feature = "draw")]
pub mod draw;
pub mod effort;
pub mod fall;
pub mod footing;
pub mod gait;
mod habit;
mod limbs;
pub mod motorcycle;
mod person;
mod pose;
pub mod room;
pub mod seat;
pub mod skeleton;
mod solid;
pub mod state;
mod step;
pub mod stride;
mod swim;
pub mod tool;
pub mod water;
pub use deck::Deck;
pub use habit::Habit;
pub use limbs::Manner;
pub use person::{Books, BootMotion, BootWater, Build, Intent, Person, Sole, Swimming, Touch};
pub use pose::{ReachPose, Shown};
pub use tool::{
    ActionStyle, Bite, HandleGrip, SawRig, ToolKind, ToolMesh, ToolSpec, ToolTuning, Wield,
};
