//! Cloth that drapes, twists, flaps and holds by its eyelets.
pub mod air;
pub mod cloth;
pub mod cord;
pub mod mesh;
pub mod near;
pub mod place;
pub mod sheet;
pub mod touch;
pub mod weave;
pub mod wide;

pub use cloth::{Cloth, Pin, Scrap};
pub use mesh::Net;
pub use place::{Clothes, To};
pub use sheet::{Fabric, Sheet};
pub use touch::{Form, Relief, Solid};
pub use weave::Weave;
