//! What a tree looks like. A shape is stored for a stem of height 1 and
//! thickness 1. The simulation owns height, thickness, lean, bend and what
//! broke, and a shape fills in the rest. `bake` grew them beforehand.
mod array;
mod file;
mod foliage;
mod mesh;
mod plate;
mod stand;
mod surface;
#[cfg(test)]
mod tests;
pub use foliage::BLADE;
pub(crate) use mesh::stem_radius;
pub use mesh::{Detail, Dress, Part, Vertex, mesh};
pub use plate::{plate, sawn, wound};
pub use stand::Stand;
pub(crate) use stand::hash;
pub use surface::{Marks, Material, Surface};

/// A straight piece of wood, thinner at its far end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limb {
    /// The limb it grows from. The first limb of a shape is its own parent.
    pub parent: u16,
    /// 0 for the stem, 1 for a branch on it, 2 for a branch on that. A bent
    /// branch is several limbs of one order, each the parent of the next.
    pub order: u8,
    /// Foot of the stem at the origin, Y up. X and Z in crown radii, Y in heights.
    pub from: [f32; 3],
    pub to: [f32; 3],
    /// Radius at both ends over the stem's thickness at 1.3 m.
    pub radius: [f32; 2],
}

/// Leaves or needles that are drawn as one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cluster {
    pub limb: u16,
    pub at: [f32; 3],
    /// Where its tip points, a unit vector.
    pub out: [f32; 3],
    /// Length in crown radii.
    pub size: f32,
}

/// Limbs come after their parents. Any first few clusters cover the whole
/// crown.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shape {
    pub limbs: Vec<Limb>,
    pub clusters: Vec<Cluster>,
    /// Where the crown starts, in heights.
    pub base: f32,
    /// Crown radius in heights, as it grew.
    pub wide: f32,
    /// As it grew, m.
    pub height: f32,
}
