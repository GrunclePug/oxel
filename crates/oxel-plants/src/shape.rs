//! What a tree looks like. The simulation owns height, thickness, lean, bend and what
//! broke, and a shape fills in the rest: `grow` the limbs of the species, `mesh` the
//! triangles on them.
mod above;
mod array;
mod broken;
mod foliage;
mod grow;
mod mesh;
pub mod pictures;
mod plate;
mod stand;
mod surface;
#[cfg(test)]
mod tests;
pub use broken::{bit, fibre, is_foot, sawn, splinters, wound};
pub use mesh::{Detail, Dress, Part, Vertex, mesh};
pub use plate::{Plate, plate, root};
pub use stand::{Stand, stem};
pub(crate) use stand::{hash, smooth, stem_radius};
pub use surface::{Material, Surface};
