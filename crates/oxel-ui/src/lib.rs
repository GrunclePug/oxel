//! Window-independent UI. Feed logical input events to [`UiContext`] and submit
//! the resulting [`UiDrawList`] at display resolution.

mod draw;
pub mod menu;
pub mod ui;

pub use draw::{
    PortraitAttachment, PortraitSubject, UiBatch, UiDrawList, UiVertex, srgb_rgb, srgb_rgba,
};
pub use menu::{
    DeltaKind, IconGridLayout, IconLayer, IconSlotView, ItemTooltip, ProgressRow, TabItem,
    TooltipDelta, TooltipSocket, UiTheme, WindowConfig, WindowFrame,
};
pub use ui::{
    DebugStats, GridLayout, SlotEvent, SlotRef, SlotView, UiContext, UiEvent, UiState, debug_lines,
};
