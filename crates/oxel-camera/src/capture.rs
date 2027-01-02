//! Offline frame selection and measurement. Games supply their own images and captions.
mod measure;
pub mod sheet;
pub use measure::{Flicker, Judge, KEPT, Layer, blur, residual};
use std::path::{Path, PathBuf};

/// Finish a successful headless render after closing the files and dropping the GPU.
/// On Linux the shader compiler can still be running when the loader unloads
/// the graphics driver. Skip those exit handlers on Linux.
pub fn finish_headless() -> std::io::Result<()> {
    use std::io::Write;
    std::io::stdout().flush()?;
    std::io::stderr().flush()?;
    #[cfg(target_os = "linux")]
    signal_hook::low_level::exit(0);
    #[cfg(not(target_os = "linux"))]
    Ok(())
}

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
        crate::replay::keep(frame, self.first, self.last, self.every)
            .then(|| self.dir.join(format!("frame-{frame:06}.png")))
    }
}
