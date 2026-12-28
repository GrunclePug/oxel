//! One address for every representation of a place.
//! A missing cube is a function of its address and the world's generator.
mod address;
mod diff;
mod format;
mod loader;
mod record;
mod residency;
mod slice;
mod tiers;

pub use address::*;
pub use diff::*;
pub use format::*;
pub use loader::*;
pub use oxel_systems::{Border, Span, Time};
pub use record::*;
pub use residency::{CubeSource, Empty, LoadError, Residency, View};
pub use slice::*;
pub use tiers::*;

#[cfg(feature = "disk")]
mod object;
#[cfg(feature = "disk")]
pub use object::*;
#[cfg(feature = "disk")]
mod tree;
#[cfg(feature = "disk")]
mod world;
#[cfg(feature = "disk")]
pub use world::{Prepared, WORLD_FILE_VERSION, WorldStore, put_aside_store};
#[cfg(feature = "disk")]
mod writer;
#[cfg(feature = "disk")]
pub use writer::{Completion, Writer};

mod ray;
pub use ray::*;
pub mod ray_history;
mod ray_pages;
pub use ray_pages::{RayPages, RayPatch, RayWords};

#[cfg(feature = "disk")]
mod ray_store;
#[cfg(feature = "disk")]
pub use ray_store::{RayBands, RayCache};
pub mod horizon;
pub mod orbit;
pub mod surface;
pub mod travel;
