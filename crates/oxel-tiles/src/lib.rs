//! Side-view tile worlds: a grid of tiles, digging through it, bodies that
//! walk on it, belts that carry things, networks, reach and light.
//!
//! Positions are in tiles, with x to the right and y down, so a larger y is
//! deeper. Tile `(x, y)` covers `x..x + 1` by `y..y + 1`. Nothing here draws
//! or reads a clock, and the same calls always give the same result.

mod aim;
mod belts;
mod body;
mod dig;
mod grid;
mod legs;
mod light;
mod net;
mod noise;
mod ray;

pub use aim::Aim;
pub use belts::{Belts, Joint, Lane, Rank, Ride, Side, Way};
pub use body::{Body, Floor};
pub use dig::{Cut, Dig, Digs, Tool};
pub use glam;
pub use grid::{Cell, Edits, Grid, Kind, Run, Shape, TileDef, TileError, TilePos, TileSet};
pub use legs::{Legs, Steer, Stride};
pub use light::{Lamp, LightMap};
pub use net::Net;
pub use noise::Noise;
pub use ray::{first_solid, in_the_way};
