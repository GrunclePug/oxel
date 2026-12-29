//! Shared by a skinned mesh and anything drawn on its surface.
use bytemuck::{Pod, Zeroable};

/// The shader needs `skin_joint(who, index, previous)` for the palette of each picture.
pub const WGSL: &str = include_str!("../shaders/skin.wgsl");

/// A dual quaternion. Rotate, then translate by twice the vector part of
/// `dual * conjugate(turn)`.
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
pub struct Screw {
    pub turn: [f32; 4],
    pub dual: [f32; 4],
}

/// The same point and influences as the underlying mesh, before it bends.
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
pub struct Anchor {
    pub position: [f32; 3],
    /// Amount of linear blending at a fold, from zero to one.
    pub linear: f32,
    pub joints: [[u8; 4]; 2],
    /// Decreasing shares out of 255.
    pub weights: [[u8; 4]; 2],
}
