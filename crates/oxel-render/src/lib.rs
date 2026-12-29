//! Pixel-art rendering pipeline of the Oxel engine on wgpu.
//!
//! Renders snapshots from `oxel-core` into a low-resolution canvas, offscreen
//! or for presentation, and reads frames back for screenshots and tests.

pub mod crawl;
pub mod foliage;
pub mod frame;
pub mod gpu;
pub mod image;
mod line;
pub mod look;
pub mod renderer;
mod rt;
pub mod shadow;
pub mod sky;
pub mod stabilize;
pub mod state;
pub mod sun;
pub mod terrain;
mod timer;
pub mod ui;
mod water;

use std::path::Path;

pub use crawl::{CrawlCount, CrawlFrame, crawl, crawl_display, crawl_map};
pub use frame::Frame;
pub use gpu::{AdapterChoice, Gpu, RT_ACCELERATION_STRUCTURES, Tier};
pub use image::{Comparison, Image, Tolerance, check_golden, compare};
pub use look::{Look, LookFog, Tonemap};
pub use renderer::{
    CANVAS_FORMAT, CpuTimes, DisplayConfig, FrameInfo, GpuTimes, HeldPoser, ProfileOmit,
    RenderConfig, Renderer, Shading, held_offsets, read_texture,
};
pub use rt::{RtCaps, RtStats};
pub use stabilize::{
    Projection, Stabilized, Stabilizer, StabilizerConfig, canvas_size, focal_length,
};
pub use state::RenderState;
pub use terrain::{TERRAIN_MATERIALS, TERRAIN_SURFACES, Terrain, TerrainField, TerrainSamples};
pub use ui::{
    GpuUi, PortraitAttachment, PortraitSubject, UiBatch, UiDrawList, UiUniforms, UiVertex,
    srgb_rgb, srgb_rgba,
};
pub use water::WaterDebug;

/// Errors from the renderer.
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    /// No adapter matched the requested choice.
    #[error("no Vulkan adapter matches {choice:?}; found: {}{hint}", available_list(.available), hint = software_hint(.choice))]
    NoAdapter {
        /// The requested choice.
        choice: String,
        /// Every adapter found.
        available: Vec<String>,
    },
    /// The device couldn't be opened.
    #[error("open device: {0}")]
    RequestDevice(#[from] wgpu::RequestDeviceError),
    /// A file couldn't be read or written.
    #[error("{path}: {source}")]
    Io {
        /// The file.
        path: String,
        /// The I/O error.
        source: std::io::Error,
    },
    /// A PNG couldn't be encoded or decoded.
    #[error("{path}: {message}")]
    Png {
        /// The file.
        path: String,
        /// The codec's error.
        message: String,
    },
    /// Invalid sizes or formats.
    #[error("{0}")]
    Format(String),
    /// A GPU buffer couldn't be read back.
    #[error("read back: {0}")]
    Map(String),
    /// The ray-traced tier was asked for on an adapter that can't run it.
    #[error("the ray-traced tier is unavailable on {adapter}: {reason}")]
    RtUnavailable {
        /// The adapter.
        adapter: String,
        /// What it lacks.
        reason: String,
    },
}

impl RenderError {
    pub(crate) fn io(path: &Path, source: std::io::Error) -> Self {
        Self::Io {
            path: path.display().to_string(),
            source,
        }
    }

    pub(crate) fn png(path: &Path, e: png::EncodingError) -> Self {
        Self::Png {
            path: path.display().to_string(),
            message: e.to_string(),
        }
    }

    pub(crate) fn png_read(path: &Path, e: png::DecodingError) -> Self {
        Self::Png {
            path: path.display().to_string(),
            message: e.to_string(),
        }
    }
}

fn available_list(available: &[String]) -> String {
    if available.is_empty() {
        "none".into()
    } else {
        available.join(", ")
    }
}

fn software_hint(choice: &str) -> &'static str {
    if choice.starts_with("software") {
        " (install lavapipe: vulkan-swrast on Arch, mesa-vulkan-drivers on Debian and Ubuntu)"
    } else {
        ""
    }
}
