//! Body-fixed terrain generation and camera-independent page addressing.
/// The bundled map for the unit tests here. A crate that depends on this one would
/// bring its own copy of every type.
#[cfg(test)]
extern crate self as terrain;
mod api;
mod archive;
mod atlas;
mod cargo;
#[cfg(test)]
mod census;
mod contact;
mod coverage;
#[cfg(test)]
#[allow(dead_code, unused_imports)]
#[path = "../../terrain-divide/src/lib.rs"]
mod divide;
mod ground;
mod inventory;
mod jet;
mod mesh;
mod pressure;
#[cfg(test)]
mod profile;
mod projection;
mod shared;
mod site;
mod view;
mod workers;
pub use inventory::Inventory;
mod blend;
mod domain;
pub mod mend;
mod shown;
pub use blend::between;
mod stream;
pub use stream::{Stream, View};
mod debris;
mod dynamics;
mod edit;
mod hull;
mod murk;
mod others;
mod solid;
pub use edit::Clod;
mod bench;
#[doc(hidden)]
pub use bench::{road_dust, TestBed, ROAD_DUST};
mod panels;
mod parked;
mod tick;
mod unrest;
pub use unrest::Unrest;
mod around;
mod skin;
pub use around::{Bearing, Pool, Waves, FLOOR};
pub use debris::{Wet, WETS_M};
pub use pressure::Afloat;
mod blown;
mod sunk;
mod wade;
pub use api::*;
pub use blown::{Cover, Covering};
pub(crate) use domain::Sea;
pub use domain::{Cells, Domain, LONGEST_TICK};
pub use mesh::{MeshPatch, Piece, POSTS, QUADS};
pub use terrain_hydro::Seam;
/// Foam on the water, see [`Domain::foam`], and waves, see [`Domain::swell`].
pub use terrain_sea::{foam, swell};
pub use terrain_soil::native::{Plate, Profile, Soil, THROWS};
/// Graphs of systems, for parts of your own in the ticks of a [`Domain`].
pub use terrain_systems as systems;
/// What a [`Guest`] meets.
pub use terrain_systems::ground::{Contact, Ground, Immersion, Jet, Reaction, Underside};
pub use terrain_vehicle::{Road, Rolling, Tread, TreadCell};
pub use tick::{Guest, Land};
mod frame;
mod wind;
pub use wind::Wind;
mod falling;
mod heaven;
pub use falling::{Falling, Roof};
mod jets;
pub use jets::Blown;
/// Engines and their exhaust. [`Domain::blow`] lets it work on the ground.
pub use terrain_burn as burn;
/// Air, light and weather. [`Domain::set_sky`] puts them over a world.
pub use terrain_sky as sky;
mod geology;
mod imprint;
pub use geology::{Column, Geology, Heightmap, Inlet};
pub use ground::GroundCell;
pub use imprint::{ImprintPatch, Imprints, Texel, IMPRINT_TEXELS};

pub use frame::{recenter, CELL, PAGE_CELLS};
