//! The `oxel` developer tool as a library, so games can run its asset
//! previews in their own tests: `oxel_tool::preview::run(&PreviewArgs { .. })`.

pub mod anims;
pub mod crawl_cmd;
pub mod diff;
mod font;
pub mod hall;
pub mod look;
pub mod paths;
pub mod preview;
pub mod retarget;
pub mod rt_spike;
pub mod sky;
pub mod terrain_maps;
