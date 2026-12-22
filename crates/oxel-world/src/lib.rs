//! Doors and interiors for Oxel. Collision and navigation adapters are optional.

pub mod door;
pub mod interior;

pub use door::{Door, DoorState, Hinge};
pub use interior::{Doorway, EnvironmentOverride, IndoorFog, Indoors, InteriorSpace};
