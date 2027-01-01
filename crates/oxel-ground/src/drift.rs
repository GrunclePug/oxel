//! Snow and dry sand that the wind carries along the ground.
//!
//! ```
//! use std::f64::consts::FRAC_PI_2;
//! use oxel_ground::drift::{Drift, SIDE, Weather, sheet::{Cell, Sheet}};
//! use oxel_systems::Time;
//!
//! // Half a metre of snow with a rut 42 cm wide and 15 cm deep across the wind.
//! let rut = |x: usize| (32..35).contains(&x);
//! let mut sheet = Sheet::new([6, 1], [false, true], |x, _| Cell {
//!     snow: 250. * if rut(x) { 0.35 } else { 0.5 },
//!     density: 250.,
//!     ..Cell::default()
//! });
//! let mut drift = Drift::default();
//! sheet.expose(&mut drift, Time(0));
//! // Half an hour of 10 m/s towards +X at -8 C.
//! let later = Time(0).ticks(60 * 1800);
//! sheet.blow(&mut drift, &Weather::steady(10., FRAC_PI_2, -8.), [Time(0), later]);
//! assert!(sheet.cell(33, SIDE / 2).top() > 0.48);
//! ```
//!
//! In a world, [`Drifts::join`] is all that it takes.
//!
//! [`law`] says when grains start to fly and how much a wind carries. [`shape`]
//! says how strong the wind is along a ground that is not flat. [`Drift`] moves
//! the grains over any [`Ground`], in steps of up to a minute.
pub mod law;
mod seen;
pub mod shape;
pub mod sheet;
mod sweep;
mod system;
mod things;
pub use law::{LawParams, Lifts};
pub use seen::{LayerParams, Picture, SeenParams};
pub use shape::{ShapeParams, Stands};
pub use sweep::{Drift, Ground, Lies, Spot, SweepParams, Weather};
pub use system::Drifts;
pub use things::Block;

/// Edge of a cell in m, and cells along a side of a tile.
pub const CELL: f64 = oxel_systems::CELL;
pub const SIDE: usize = 16;
pub const CELLS: usize = SIDE * SIDE;
/// A tile by its place in the lattice of tiles.
pub type Key = [i128; 2];
