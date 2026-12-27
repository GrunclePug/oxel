//! Offline frame selection and measurement. Games supply their own images and captions.
mod measure;
pub mod sheet;
pub use measure::{Flicker, Judge, KEPT, Layer, blur, residual};
use std::path::{Path, PathBuf};

/// A sparse sequence of numbered PNGs. Both frame bounds are inclusive.
pub struct Sequence {
    dir: PathBuf,
    first: u32,
    last: u32,
    every: u32,
}
impl Sequence {
    pub fn new(dir: impl AsRef<Path>, first: u32, last: u32, every: u32) -> std::io::Result<Self> {
        if every == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "frame interval must be positive",
            ));
        }
        let dir = dir.as_ref().to_owned();
        std::fs::create_dir_all(&dir)?;
        Ok(Self {
            dir,
            first,
            last,
            every,
        })
    }
    /// Check before rendering so an omitted frame needs no GPU work.
    pub fn path(&self, frame: u32) -> Option<PathBuf> {
        oxel_replay::keep(frame, self.first, self.last, self.every)
            .then(|| self.dir.join(format!("frame-{frame:06}.png")))
    }
}
