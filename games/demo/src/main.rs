//! `oxel-demo`: walk a small lamplit gallery on the Oxel engine.

use std::process::ExitCode;

use oxel_demo::Act;
use oxel_demo::client::{BINDINGS, look, sounds};

fn main() -> ExitCode {
    oxel_app::run::<oxel_demo::Demo>(&oxel_app::Client::<Act> {
        name: env!("CARGO_PKG_NAME"),
        version: env!("CARGO_PKG_VERSION"),
        assets: oxel_demo::assets::asset_set,
        look: look(),
        bindings: BINDINGS,
        ui: Some(oxel_demo::ui::draw_ui),
        sounds,
        autosave_minutes: oxel_app::saves::AUTOSAVE_MINUTES,
    })
}
