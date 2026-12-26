//! Cloth that drapes, twists, flaps and holds by its eyelets.
pub mod air;
pub mod cloth;
pub mod cord;
pub mod mesh;
pub mod near;
pub mod params;
pub mod place;
pub mod rig;
pub mod sheet;
pub mod strand;
pub mod touch;
pub mod weave;
pub mod wet;
pub mod wide;

pub use cloth::{Cloth, Pin, Scrap};
pub use mesh::Net;
pub use params::{
    ClothParams, CordSpec, Physics, Solver, TearParams, Tuning, WetParams, WorldParams,
};
pub use place::{Clothes, To};
pub use rig::{Bone, Frame, Rig};
pub use sheet::{Fabric, Sheet};
pub use strand::{StrandPin, StrandSpec, Strands};
pub use touch::{Form, Relief, Solid};
pub use weave::Weave;
