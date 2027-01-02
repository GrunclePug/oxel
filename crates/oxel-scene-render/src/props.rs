//! Draws all things of `oxel_bodies::props` on the graphics card for `oxel-ground-render`.
mod cut;
pub mod finish;
mod show;

pub use oxel_bodies::props::Settings;
pub use show::{Props, detail_pixels};
