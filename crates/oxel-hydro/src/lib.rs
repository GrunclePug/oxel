//! Finite-volume surface water in metres, seconds and unit density.
//! Positive face normal points from the left cell to the right cell.
pub mod bubble;
mod silt;
pub use silt::*;
mod face;
pub use face::{
    body_pressure, body_pressure_moment, displaced_face, face, occupied_face,
    supported_body_pressure_moment, Face,
};

mod cell;
pub use cell::{
    bed_drag, bed_velocity_factor, wave_velocity_factor, Cell, BED_DRAG_CF, STONE_ROUGH,
    SURFACE_TENSION, VISCOSITY,
};
pub mod flow;
mod mixing;
pub use mixing::mixing_flux;

mod snow;
pub use snow::dry_snow_temperature;

mod column;
pub(crate) use column::dunes;
pub use column::*;
pub mod relief;
pub use relief::Relief;

mod diameter_pairs;
mod drum;
pub use drum::*;
mod spray;
mod tread_data;
pub use spray::*;

mod impact;
mod spatial;
pub use impact::{MovingBox, SprayHit};
mod contact;
mod cylinder;
mod rig_data;
pub use contact::*;
pub use entering::*;
mod entering;
mod entry;
pub use entry::{Broken, Entry};
mod submerged;
pub use submerged::Form;
