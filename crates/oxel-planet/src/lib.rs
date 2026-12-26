//! Real-size planets from a seed: mountains, rivers, coasts and seas that
//! belong together. [`land::Land`] is one as the ground of a world.
//!
//! Plates, climate and rock are laid out once on a globe of 9.8 km cells, and
//! all its water is led to a sea or a basin ([`globe`], [`store`]). Each finer
//! level keeps the rivers of the one above and solves the land between them,
//! down to 19 m ([`tile`]). Below that a formula answers for each cell
//! ([`fine`]). What covers it follows one rule at every distance ([`cover`]). A place is the same bit for bit whoever comes first.
#![expect(
    clippy::needless_range_loop,
    clippy::type_complexity,
    reason = "grids are walked by index here, and several of them at once"
)]
pub mod check;
pub mod climate;
pub mod cover;
pub mod fine;
pub mod globe;
pub mod keep;
pub mod land;
pub mod law;
pub mod measure;
pub mod moon;
pub mod noise;
pub mod places;
mod rivers;
pub mod sites;
pub mod sphere;
pub mod stats;
pub mod store;
pub mod tile;
pub mod tuning;
