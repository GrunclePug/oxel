//! What a tree looks like. The simulation owns height, thickness, lean, bend and what
//! broke, and a shape fills in the rest: `grow` the limbs of the species, `mesh` the
//! triangles on them.
mod above;
mod array;
mod foliage;
mod grow;
mod mesh;
pub mod pictures;
mod plate;
mod stand;
mod surface;
#[cfg(test)]
mod tests;
pub use mesh::{Detail, Dress, Part, Vertex, mesh};
pub use plate::{plate, sawn, wound};
pub use stand::Stand;
pub(crate) use stand::{hash, smooth, stem_radius};
pub use surface::{Material, Surface};
