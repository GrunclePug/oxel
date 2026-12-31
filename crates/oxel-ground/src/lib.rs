//! Body-fixed terrain generation and camera-independent page addressing.
/// The bundled map for the unit tests here. A crate that depends on this one would
/// bring its own copy of every type.
#[cfg(test)]
extern crate self as oxel_ground;
mod afar;
mod api;
mod archive;
mod atlas;
mod cargo;
#[cfg(test)]
mod census;
mod checkpoint;
/// Shared revision of the serialized ground row. Advance it on incompatible
/// changes so hosts and local slots select a new identity before decoding.
pub const GROUND_ROW_VERSION: u16 = 5;
mod coats;
mod contact;
mod coverage;
#[cfg(test)]
#[expect(
    dead_code,
    unused_imports,
    reason = "the unit tests need a part of the map"
)]
#[path = "../../oxel-divide/src/lib.rs"]
mod divide;
mod ground;
mod inventory;
mod jet;
mod mesh;
mod pressure;
#[cfg(test)]
mod profile;
mod projection;
mod resolution;
pub use resolution::{Reach, Resolution, ResolutionShape, ResolutionZone};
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
pub use coats::{Discharge, Worn};
pub use oxel_coat as coat;
mod stream;
mod surface;
pub use stream::{Stream, View};
mod debris;
mod dynamics;
mod edit;
mod hull;
mod murk;
mod others;
mod solid;
pub mod stone;
pub use edit::Clod;
mod bench;
#[doc(hidden)]
pub use bench::{ROAD_DUST, TestBed, road_dust};
mod panels;
mod parked;
mod tick;
mod unrest;
pub use unrest::Unrest;
mod around;
mod skin;
pub use around::{Bearing, FLOOR, Pool, Waves};
pub use debris::{WETS_M, Wet};
pub use pressure::Afloat;
mod blown;
mod sunk;
mod wade;
pub use afar::{STEEPEST, TEXEL, Untouched};
pub use api::*;
pub use blown::{Cover, Covering, WindTile};
pub use contact::Marks;
pub use debris::RoostParams;
pub(crate) use domain::Sea;
pub use domain::{Cells, Domain, LONGEST_TICK, SoilTuning, WaterDetail, WaterSettings};
pub use dynamics::{BankParams, SoilFlowParams};
pub use mesh::{MeshPatch, POSTS, Piece, QUADS};
pub use murk::MurkParams;
pub use oxel_hydro::Seam;
/// Foam on the water, see [`Domain::foam`], waves, see [`Domain::swell`], and
/// fetch-limited wind waves, see [`Domain::wind_sea`].
pub use oxel_sea::{foam, swell, wind_sea};
pub use oxel_soil::{GroundFirmness, GroundKind, Plate, Profile, Soil, THROWS};
/// Graphs of systems, for parts of your own in the ticks of a [`Domain`].
pub use oxel_systems as systems;
/// What a [`Guest`] meets.
pub use oxel_systems::ground::{Contact, Ground, Immersion, Jet, Reaction, Underside};
pub use oxel_vehicle::{
    CoatLoad, Controls as VehicleControls, Road, Rolling, Tread, TreadCell, Vehicle,
};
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
pub use oxel_burn as burn;
/// Air, light and weather. [`Domain::set_sky`] puts them over a world.
pub use oxel_sky as sky;
mod geology;
mod imprint;
#[cfg(feature = "store")]
pub use atlas::store::{GroundQuantity, Loading, REVEAL_S, SheetBands};
pub use geology::{Catchment, Column, Geology, Heightmap, Inlet};
pub use ground::GroundCell;
#[cfg(feature = "store")]
pub use imprint::{ContactEnd, LocalTracks, PrintReader, PrintTile, Strokes};
pub use imprint::{IMPRINT_TEXELS, ImprintPatch, Imprints, Texel};
#[cfg(feature = "store")]
pub use oxel_chunks::put_aside_store;

pub use frame::{CELL, PAGE_CELLS, recenter};
