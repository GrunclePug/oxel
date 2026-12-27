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
mod shoot;
mod stand;
mod surface;
#[cfg(test)]
mod tests;
pub use broken::{bit, fibre, is_foot, sawn, splinters, wound};
pub use foliage::Tuft;
pub use mesh::{Detail, Dress, Part, ROOT, SECOND, Vertex, mesh, mesh_with_tufts};
pub use plate::{Plate, plate, root};
pub use shoot::{Needle, PineShoot, Shoot, shoot};
pub use stand::Stand;
pub(crate) use stand::{hash, smooth};
pub use surface::{Material, Surface};
