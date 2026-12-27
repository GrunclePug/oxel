#![deprecated(note = "Use oxel_chunks for residency and oxel_landscape for generation")]
pub use oxel_landscape::*;
pub mod stream {
    pub use oxel_landscape::water;
}
