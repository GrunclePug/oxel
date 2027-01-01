//! Device-independent tick input and replay. Only windowed clients enable
//! physical key routing or start the gamepad thread.
#[cfg(feature = "window")]
pub mod window;
use serde::Serialize;

#[cfg(feature = "window")]
pub mod bindings;
#[cfg(feature = "window")]
mod controller;
#[cfg(feature = "window")]
pub use controller::Controller;
pub mod input;
pub mod pad;
#[cfg(feature = "window")]
pub mod router;

/// Logical actions delivered to the active UI. The host maps devices to these events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiEvent {
    /// Primary pointer button pressed or released.
    Primary(bool),
    /// Secondary pointer button pressed.
    Secondary,
    /// Reverse focus traversal while held.
    Shift(bool),
    /// Move keyboard focus.
    Tab,
    /// Confirm the selection.
    Enter,
    /// Activate the focused control.
    Space,
    /// Select the previous row.
    Up,
    /// Select the next row.
    Down,
    /// Dismiss the current menu.
    Escape,
}

/// Writes `value` as RON on one line, with spaces after separators.
pub fn one_line<T: Serialize + ?Sized>(value: &T) -> Result<String, ron::Error> {
    let config = ron::ser::PrettyConfig::new()
        .compact_arrays(true)
        .compact_structs(true)
        .compact_maps(true)
        .new_line("\n".to_string())
        .separator(" ".to_string());
    ron::ser::to_string_pretty(value, config)
}
