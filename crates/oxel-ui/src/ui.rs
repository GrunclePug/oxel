//! Immediate-mode UI layout and widget interaction.

use crate::UiDrawList;
use oxel_asset::{FontData, UiAtlas};
use oxel_core::Snapshot;
use oxel_core::hecs::World;

use crate::menu::UiTheme;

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

/// Runtime debug statistics for the UI performance overlay.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DebugStats {
    /// Current simulation tick.
    pub tick: u64,
    /// Estimated frames per second.
    pub fps: f32,
    /// CPU frame time in milliseconds.
    pub frame_time_ms: f32,
    /// Whether the frame rate is measured rather than the headless fixed rate.
    pub measured: bool,
    /// The player's position in world space, when the game supplies one.
    pub player_pos: Option<[f64; 3]>,
    /// Camera position in world space.
    pub camera_pos: [f64; 3],
    /// Camera yaw in degrees.
    pub camera_yaw_deg: f64,
    /// Camera pitch in degrees.
    pub camera_pitch_deg: f64,
    /// Count of drawn instances.
    pub instances: usize,
    /// Count of point lights in the scene.
    pub lights: usize,
}

/// The state handed to client UI callbacks per frame.
pub struct UiState<'a> {
    /// World state snapshot of the current tick.
    pub snapshot: &'a Snapshot,
    /// Simulation ECS world for entity/component queries.
    pub world: &'a World,
    /// The font the renderer's atlas holds; lay text out with this one.
    pub font: &'a FontData,
    /// Packed 2D UI icon atlas uploaded to the renderer.
    pub icons: &'a UiAtlas,
    /// Current estimated frames per second.
    pub fps: f32,
    /// Last frame CPU duration in milliseconds.
    pub frame_time_ms: f32,
    /// Whether `fps` and `frame_time_ms` are measured (windowed play), not the
    /// fixed 60 Hz a headless run reports.
    pub measured: bool,
    /// Present surface dimensions in display pixels.
    pub screen_size: (u32, u32),
}

impl UiState<'_> {
    /// Gathers debug statistics from the frame snapshot and timings. The
    /// player's position is the game's to fill in.
    pub fn debug_stats(&self) -> DebugStats {
        let cam = &self.snapshot.camera;
        DebugStats {
            tick: self.snapshot.tick.0,
            fps: self.fps,
            frame_time_ms: self.frame_time_ms,
            measured: self.measured,
            player_pos: None,
            camera_pos: [cam.pos.x, cam.pos.y, cam.pos.z],
            camera_yaw_deg: cam.yaw.to_degrees(),
            camera_pitch_deg: cam.pitch.to_degrees(),
            instances: self.snapshot.instances.len(),
            lights: self.snapshot.lights.len(),
        }
    }
}

/// One owned `(icon_name, linear_rgba_tint)` layer carried in a floating icon drag preview.
pub(crate) type DragIconLayer = (String, [f32; 4]);

/// Immediate-mode UI layout and interaction context.
#[derive(Clone, Debug, Default)]
pub struct UiContext {
    /// Screen display resolution in physical pixels.
    pub(crate) screen_size: (u32, u32),
    /// Integer UI scale factor (1x, 2x, etc.).
    scale: u32,
    /// Visual theme used by menu windows and standard widgets.
    pub(crate) theme: UiTheme,
    /// Mouse pointer position in screen coordinates.
    pub(crate) cursor_pos: Option<[f32; 2]>,
    /// Mouse primary button is currently down.
    pub(crate) mouse_down: bool,
    /// Mouse primary button went down this frame.
    pub(crate) mouse_clicked: bool,
    /// Mouse primary button went up this frame.
    pub(crate) mouse_released: bool,
    /// Active widget ID (pressed/held).
    pub(crate) active_id: Option<u64>,
    /// Widget ID holding keyboard focus.
    pub(crate) focused_id: Option<u64>,
    /// Widget IDs registered this frame in layout order.
    pub(crate) focus_order: Vec<u64>,
    /// Widget IDs registered in the previous frame.
    prev_focus_order: Vec<u64>,
    /// Whether modal interactive UI (menu) is open.
    pub(crate) interactive: bool,
    /// Tab navigation pressed.
    tab_pressed: bool,
    /// Shift key is held down.
    pub(crate) shift_held: bool,
    /// Enter key was pressed this frame.
    pub(crate) enter_pressed: bool,
    /// Space key was pressed this frame.
    pub(crate) space_pressed: bool,
    /// Up arrow was pressed this frame.
    up_pressed: bool,
    /// Down arrow was pressed this frame.
    down_pressed: bool,
    /// Escape was pressed this frame.
    escape_pressed: bool,
    /// Commands the game's screens sent this frame, for the session to queue.
    outbox: Vec<oxel_core::Command>,
    /// The secondary (right) button went down this frame.
    pub(crate) right_clicked: bool,
    /// The stack being dragged: its grid and slot, and what it shows.
    drag: Option<(SlotRef, String)>,
    /// Layered icon sprites and stack count for an icon-grid drag preview.
    drag_icon: Option<(Vec<DragIconLayer>, u32)>,
    /// Where the primary button went down, to tell a click from a drag.
    press_pos: Option<[f32; 2]>,
    /// A slot grid took this frame's release.
    drop_taken: bool,
    /// Vertical scroll delta accumulated this frame.
    pub(crate) scroll_delta: f32,
    /// Each list's first visible item, by widget ID.
    scroll: Vec<(u64, usize)>,
    /// Each clipped scroll region's pixel offset, by widget ID.
    scroll_px: Vec<(u64, f32)>,
    /// Values the game keeps between frames, by widget ID ([`UiContext::memory`]).
    memory: Vec<(u64, usize)>,
    /// Persisted drag offset `[dx, dy]` per draggable window ID.
    window_offsets: Vec<(u64, [f32; 2])>,
    /// Currently dragged window ID and pointer grab offset inside the window.
    window_drag: Option<(u64, [f32; 2])>,
    /// Opaque window rectangles drawn this frame.
    window_rects: Vec<[f32; 4]>,
    /// Opaque window rectangles drawn last frame (used for input hit-testing).
    prev_window_rects: Vec<[f32; 4]>,
}

/// A slot of one of the screens' grids.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SlotRef {
    /// The grid's ID.
    pub grid: u64,
    /// The slot's index in the grid.
    pub slot: usize,
}

/// Where a [`UiContext::slot_grid`] goes: its top-left corner, how many
/// slots wide it is, and each slot's side, in display pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridLayout {
    /// The top-left corner.
    pub origin: [f32; 2],
    /// Slots per row.
    pub cols: usize,
    /// Each slot's side.
    pub cell: f32,
}

/// What a [`UiContext::slot_grid`] slot shows.
#[derive(Clone, Copy, Debug)]
pub struct SlotView<'a> {
    /// A short label for the item; empty for an empty slot.
    pub label: &'a str,
    /// The stack's size; shown when over one.
    pub count: u32,
    /// The item's colour behind its label.
    pub tint: [f32; 4],
    /// Drawn with a highlighted edge, such as a slot the dragged item fits.
    pub highlight: bool,
}

impl SlotView<'_> {
    /// An empty slot.
    pub const EMPTY: SlotView<'static> = SlotView {
        label: "",
        count: 0,
        tint: [0.0; 4],
        highlight: false,
    };
}

/// What the player did with a slot grid this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotEvent {
    /// The pointer is over this slot (for a tooltip).
    Hover(usize),
    /// Pressed and released on this slot.
    Click(usize),
    /// Shift-clicked: split the stack.
    Split(usize),
    /// Right-clicked: use or equip it.
    Use(usize),
    /// A stack dragged from one slot and dropped on another.
    Move {
        /// Where it came from.
        from: SlotRef,
        /// Where it was dropped.
        to: SlotRef,
    },
}

/// The entry for `id` in a small ID-keyed table, added as 0 if missing.
fn slot(table: &mut Vec<(u64, usize)>, id: u64) -> &mut usize {
    let i = match table.iter().position(|(k, _)| *k == id) {
        Some(i) => i,
        None => {
            table.push((id, 0));
            table.len() - 1
        }
    };
    &mut table[i].1
}

impl UiContext {
    /// Creates a fresh UI context.
    pub fn new() -> Self {
        Self {
            scale: 1,
            ..Default::default()
        }
    }

    /// Whether interactive modal UI mode is currently active.
    pub fn is_interactive(&self) -> bool {
        self.interactive
    }

    /// Sets whether interactive mode is active.
    pub fn set_interactive(&mut self, interactive: bool) {
        self.interactive = interactive;
        if !interactive {
            self.cancel_drag();
        }
    }

    /// Cancels any active item or window drag and clears pressed button state
    /// without emitting a synthetic drop.
    pub fn cancel_drag(&mut self) {
        self.active_id = None;
        self.window_drag = None;
        self.drag = None;
        self.drag_icon = None;
        self.press_pos = None;
        self.mouse_down = false;
        self.mouse_clicked = false;
        self.right_clicked = false;
        self.mouse_released = false;
        self.drop_taken = false;
    }

    /// The slot currently being dragged, if any.
    pub fn drag_source(&self) -> Option<SlotRef> {
        self.drag.as_ref().map(|(r, _)| *r)
    }

    /// Toggles interactive mode and returns the new state.
    pub fn toggle_interactive(&mut self) -> bool {
        self.set_interactive(!self.interactive);
        self.interactive
    }

    /// Current display screen size in pixels.
    pub fn screen_size(&self) -> (u32, u32) {
        self.screen_size
    }

    /// Current integer scale factor.
    pub fn scale(&self) -> u32 {
        self.scale
    }

    /// Sets the integer scale factor.
    pub fn set_scale(&mut self, scale: u32) {
        self.scale = scale.max(1);
    }

    /// Current UI visual theme.
    pub fn theme(&self) -> &UiTheme {
        &self.theme
    }

    /// Replaces the UI visual theme.
    pub fn set_theme(&mut self, theme: UiTheme) {
        self.theme = theme;
    }

    /// Scale multiplier for drawing `font`: native-pixel proportional fonts draw
    /// near 1:1 on 1080p–1440p (and scale gently for 4K / 720p), while pixel-art
    /// bitmap fonts follow the integer UI scale.
    pub fn text_scale(&self, font: &FontData, mult: f32) -> f32 {
        if font.native_px {
            let base = if self.screen_size.1 > 1600 {
                1.25
            } else if self.screen_size.1 > 0 && self.screen_size.1 < 900 {
                0.9
            } else {
                1.0
            };
            base * mult
        } else {
            self.scale as f32 * mult
        }
    }

    /// Window title bar height in display pixels for `font`.
    pub fn header_height(&self, font: &FontData) -> f32 {
        if font.native_px {
            let base = if self.screen_size.1 > 1600 {
                1.2
            } else if self.screen_size.1 > 0 && self.screen_size.1 < 900 {
                0.9
            } else {
                1.0
            };
            (self.theme.header_height * base).round()
        } else {
            24.0 * self.scale as f32
        }
    }

    /// Whether the primary mouse button was pressed this frame.
    pub fn mouse_clicked(&self) -> bool {
        self.mouse_clicked
    }

    /// Whether the secondary (right) mouse button was pressed this frame.
    pub fn right_clicked(&self) -> bool {
        self.right_clicked
    }

    /// Whether the primary mouse button was released this frame.
    pub fn mouse_released(&self) -> bool {
        self.mouse_released
    }

    /// Whether Shift is currently held.
    pub fn shift_held(&self) -> bool {
        self.shift_held
    }

    /// Whether the cursor currently rests over any opaque menu window drawn this or last frame.
    pub fn pointer_over_ui(&self) -> bool {
        let rects = if self.window_rects.is_empty() {
            &self.prev_window_rects
        } else {
            &self.window_rects
        };
        rects.iter().any(|&r| self.is_hovered(r))
    }

    pub(crate) fn register_window_rect(&mut self, rect: [f32; 4]) {
        self.window_rects.push(rect);
    }

    pub(crate) fn window_offset(&self, id: u64) -> [f32; 2] {
        self.window_offsets
            .iter()
            .find(|(k, _)| *k == id)
            .map_or([0.0, 0.0], |(_, v)| *v)
    }

    pub(crate) fn set_window_offset(&mut self, id: u64, offset: [f32; 2]) {
        if let Some((_, v)) = self.window_offsets.iter_mut().find(|(k, _)| *k == id) {
            *v = offset;
        } else {
            self.window_offsets.push((id, offset));
        }
    }

    pub(crate) fn start_window_drag(&mut self, id: u64, grab: [f32; 2]) {
        self.window_drag = Some((id, grab));
    }

    pub(crate) fn active_window_drag(&self, id: u64) -> Option<[f32; 2]> {
        self.window_drag
            .and_then(|(k, grab)| (k == id).then_some(grab))
    }

    pub(crate) fn clear_window_drag(&mut self) {
        self.window_drag = None;
    }

    pub(crate) fn is_dragged_from(&self, slot_ref: SlotRef) -> bool {
        self.drag.as_ref().is_some_and(|(r, _)| *r == slot_ref)
    }

    /// Whether an icon drag currently owns the pointer.
    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub(crate) fn start_icon_drag(
        &mut self,
        slot_ref: SlotRef,
        layers: Vec<DragIconLayer>,
        count: u32,
    ) {
        let label = layers.first().map_or_else(String::new, |(n, _)| n.clone());
        self.drag = Some((slot_ref, label));
        self.drag_icon = Some((layers, count));
    }

    pub(crate) fn mark_drop_taken(&mut self) {
        self.drop_taken = true;
    }

    pub(crate) fn take_drag_source(&mut self) -> Option<SlotRef> {
        self.drag_icon = None;
        self.drag.take().map(|(r, _)| r)
    }

    pub(crate) fn active_drag_visual(&self) -> Option<(&[DragIconLayer], u32)> {
        let (Some((layers, count)), Some([x, y]), Some(start)) =
            (&self.drag_icon, self.cursor_pos, self.press_pos)
        else {
            return None;
        };
        if (x - start[0]).abs() + (y - start[1]).abs() < 3.0 {
            return None;
        }
        Some((layers.as_slice(), *count))
    }

    pub(crate) fn scroll_px(&self, id: u64) -> f32 {
        self.scroll_px
            .iter()
            .find(|(k, _)| *k == id)
            .map_or(0.0, |(_, v)| *v)
    }

    pub(crate) fn set_scroll_px(&mut self, id: u64, value: f32) {
        if let Some((_, v)) = self.scroll_px.iter_mut().find(|(k, _)| *k == id) {
            *v = value;
        } else {
            self.scroll_px.push((id, value));
        }
    }

    /// Recommends an integer scale factor for a given display height:
    /// 1x for < 720p, 2x for 720p - 1440p, 3x for 1440p - 2160p, 4x for >= 2160p.
    pub fn recommend_scale(height: u32) -> u32 {
        if height < 720 {
            1
        } else if height <= 1440 {
            2
        } else if height <= 2160 {
            3
        } else {
            4
        }
    }

    /// Current cursor position in screen pixels, if inside the window.
    pub fn cursor_pos(&self) -> Option<[f32; 2]> {
        self.cursor_pos
    }

    /// Whether the cursor is currently inside a rectangle `[x, y, w, h]`.
    pub fn is_hovered(&self, rect: [f32; 4]) -> bool {
        if let Some([cx, cy]) = self.cursor_pos {
            cx >= rect[0] && cx <= rect[0] + rect[2] && cy >= rect[1] && cy <= rect[1] + rect[3]
        } else {
            false
        }
    }

    /// Delivers an input event from the router to the UI context.
    pub fn on_event(&mut self, event: &UiEvent) {
        match *event {
            UiEvent::Primary(down) => {
                if down {
                    self.mouse_down = true;
                    self.mouse_clicked = true;
                    self.press_pos = self.cursor_pos;
                } else {
                    self.mouse_down = false;
                    self.mouse_released = true;
                }
            }
            UiEvent::Secondary => self.right_clicked = true,
            UiEvent::Shift(down) => self.shift_held = down,
            UiEvent::Tab => self.tab_pressed = true,
            UiEvent::Enter => self.enter_pressed = true,
            UiEvent::Space => self.space_pressed = true,
            UiEvent::Up => self.up_pressed = true,
            UiEvent::Down => self.down_pressed = true,
            UiEvent::Escape => self.escape_pressed = true,
        }
    }

    /// Updates the cursor position in screen display pixels.
    pub fn on_cursor(&mut self, x: f32, y: f32) {
        self.cursor_pos = Some([x, y]);
    }

    /// Clears cursor position when the pointer leaves the window.
    pub fn on_cursor_left(&mut self) {
        self.cursor_pos = None;
    }

    /// Adds vertical mouse scroll delta.
    pub fn on_scroll(&mut self, delta: f32) {
        self.scroll_delta += delta;
    }

    /// A value the game keeps between frames under `id`, such as a list's
    /// selection; 0 until first set.
    pub fn memory(&mut self, id: u64) -> &mut usize {
        slot(&mut self.memory, id)
    }

    /// Index of the first item list `id` shows.
    pub fn scroll_offset(&self, id: u64) -> usize {
        self.scroll
            .iter()
            .find(|(k, _)| *k == id)
            .map_or(0, |(_, v)| *v)
    }

    /// Starts a frame: takes the screen size and scale, and moves keyboard
    /// focus for a Tab pressed since the last frame. Input that arrived since
    /// the last frame stays visible to this frame's widgets until [`Self::end_frame`].
    pub fn begin_frame(&mut self, screen_size: (u32, u32), scale: u32) {
        self.screen_size = screen_size;
        self.scale = scale.max(1);
        self.prev_focus_order = std::mem::take(&mut self.focus_order);
        self.prev_window_rects = std::mem::take(&mut self.window_rects);

        // Process tab keyboard navigation across previous frame's widgets
        if self.tab_pressed && !self.prev_focus_order.is_empty() {
            let n = self.prev_focus_order.len();
            match self.focused_id {
                Some(cur) => {
                    if let Some(idx) = self.prev_focus_order.iter().position(|&id| id == cur) {
                        let next_idx = if self.shift_held {
                            if idx == 0 { n - 1 } else { idx - 1 }
                        } else {
                            (idx + 1) % n
                        };
                        self.focused_id = Some(self.prev_focus_order[next_idx]);
                    } else {
                        self.focused_id = Some(self.prev_focus_order[0]);
                    }
                }
                None => {
                    self.focused_id = Some(self.prev_focus_order[0]);
                }
            }
        }
        self.tab_pressed = false;
    }

    /// Ends a frame after the widgets ran: clears the one-shot input (clicks,
    /// releases, key presses, scrolling) they have seen.
    pub fn end_frame(&mut self) {
        if self.mouse_released {
            self.drag = None;
            self.drag_icon = None;
            self.press_pos = None;
            self.window_drag = None;
        }
        self.drop_taken = false;
        self.right_clicked = false;
        self.mouse_clicked = false;
        self.mouse_released = false;
        self.tab_pressed = false;
        self.enter_pressed = false;
        self.space_pressed = false;
        self.up_pressed = false;
        self.down_pressed = false;
        self.escape_pressed = false;
        self.scroll_delta = 0.0;
    }

    /// Sets whether Shift is held. The window passes the keyboard's modifiers
    /// on even while the keys play the game (cursor mode).
    pub fn set_shift(&mut self, held: bool) {
        self.shift_held = held;
    }

    /// Draws a grid of item slots laid out by `layout`, and reports what the
    /// player did with them.
    ///
    /// A press and release on one slot is a click (with Shift held, a split);
    /// the right button uses a slot. Pressing a filled slot and moving away
    /// drags its stack, and releasing over a slot of any grid drawn this
    /// frame moves it there. Draw the dragged stack last with
    /// [`UiContext::draw_drag`], and pick up a drop on no grid with
    /// [`UiContext::take_drop_outside`].
    pub fn slot_grid(
        &mut self,
        list: &mut UiDrawList,
        font: &FontData,
        grid: u64,
        layout: GridLayout,
        slots: &[SlotView<'_>],
    ) -> Vec<SlotEvent> {
        let GridLayout { origin, cols, cell } = layout;
        let s = self.scale as f32;
        let gap = 2.0 * s;
        let mut events = Vec::new();
        let cols = cols.max(1);
        for (i, view) in slots.iter().enumerate() {
            let (col, row) = (i % cols, i / cols);
            let rect = [
                origin[0] + col as f32 * (cell + gap),
                origin[1] + row as f32 * (cell + gap),
                cell,
                cell,
            ];
            let here = SlotRef { grid, slot: i };
            let hovered = self.interactive && self.is_hovered(rect);
            let dragged_from_here = self.drag.as_ref().is_some_and(|(r, _)| *r == here);
            let fill = if hovered {
                [0.20, 0.16, 0.12, 0.95]
            } else {
                [0.11, 0.09, 0.07, 0.92]
            };
            list.push_rect(rect, fill);
            let edge = if view.highlight {
                [0.96, 0.78, 0.22, 1.0]
            } else if hovered {
                [0.62, 0.50, 0.32, 1.0]
            } else {
                [0.34, 0.27, 0.19, 1.0]
            };
            list.push_rect_outline(rect, s, edge);
            if !view.label.is_empty() && !dragged_from_here {
                let inset = 3.0 * s;
                list.push_rect(
                    [
                        rect[0] + inset,
                        rect[1] + inset,
                        cell - 2.0 * inset,
                        cell - 2.0 * inset,
                    ],
                    view.tint,
                );
                let [tw, th] = font.measure(view.label, s);
                list.push_text(
                    font,
                    view.label,
                    [rect[0] + (cell - tw) * 0.5, rect[1] + (cell - th) * 0.5],
                    s,
                    [0.98, 0.94, 0.84, 1.0],
                    None,
                );
                if view.count > 1 {
                    let n = view.count.to_string();
                    let [nw, nh] = font.measure(&n, s);
                    list.push_text(
                        font,
                        &n,
                        [rect[0] + cell - nw - 2.0 * s, rect[1] + cell - nh - s],
                        s,
                        [1.0, 1.0, 1.0, 1.0],
                        None,
                    );
                }
            }
            if !hovered {
                continue;
            }
            events.push(SlotEvent::Hover(i));
            if self.right_clicked && !view.label.is_empty() {
                events.push(SlotEvent::Use(i));
            }
            if self.mouse_clicked && !view.label.is_empty() {
                if self.shift_held {
                    events.push(SlotEvent::Split(i));
                } else {
                    self.drag = Some((here, view.label.to_owned()));
                }
            }
            if self.mouse_released {
                self.drop_taken = true;
                if let Some((from, _)) = self.drag.take() {
                    if from == here {
                        events.push(SlotEvent::Click(i));
                    } else {
                        events.push(SlotEvent::Move { from, to: here });
                    }
                }
            }
        }
        events
    }

    /// Draws the stack being dragged at the pointer. Call it after the screens.
    pub fn draw_drag(&self, list: &mut UiDrawList, font: &FontData) {
        let (Some((_, label)), Some([x, y]), Some(start)) =
            (&self.drag, self.cursor_pos, self.press_pos)
        else {
            return;
        };
        // Only once it has moved: a click shouldn't flash a ghost.
        if (x - start[0]).abs() + (y - start[1]).abs() < 3.0 {
            return;
        }
        let s = self.scale as f32;
        let [tw, th] = font.measure(label, s);
        let rect = [
            x - tw * 0.5 - 3.0 * s,
            y - th * 0.5 - 2.0 * s,
            tw + 6.0 * s,
            th + 4.0 * s,
        ];
        list.push_rect(rect, [0.20, 0.16, 0.12, 0.85]);
        list.push_text(
            font,
            label,
            [rect[0] + 3.0 * s, rect[1] + 2.0 * s],
            s,
            [1.0, 0.96, 0.86, 1.0],
            None,
        );
    }

    /// The stack dragged and let go of over no grid this frame, if any: the
    /// screen decides what that means (dropping it, say). Call it after the grids.
    pub fn take_drop_outside(&mut self) -> Option<SlotRef> {
        if self.mouse_released && !self.drop_taken {
            self.drag_icon = None;
            self.drag.take().map(|(r, _)| r)
        } else {
            None
        }
    }

    /// Draws a row of tabs across `rect` and returns whether the selection changed.
    pub fn tabs(
        &mut self,
        list: &mut UiDrawList,
        font: &FontData,
        id: u64,
        rect: [f32; 4],
        labels: &[&str],
        selected: &mut usize,
    ) -> bool {
        let s = self.scale as f32;
        let n = labels.len().max(1) as f32;
        let w = rect[2] / n;
        let mut changed = false;
        for (i, label) in labels.iter().enumerate() {
            let r = [rect[0] + i as f32 * w, rect[1], w, rect[3]];
            let on = i == *selected;
            let hovered = self.interactive && self.is_hovered(r);
            let fill = if on {
                [0.24, 0.18, 0.12, 0.98]
            } else if hovered {
                [0.17, 0.13, 0.10, 0.95]
            } else {
                [0.10, 0.08, 0.06, 0.92]
            };
            list.push_rect(r, fill);
            if on {
                list.push_rect(
                    [r[0], r[1] + r[3] - 2.0 * s, r[2], 2.0 * s],
                    [0.86, 0.66, 0.30, 1.0],
                );
            }
            let [tw, th] = font.measure(label, s);
            let color = if on {
                [1.0, 0.92, 0.74, 1.0]
            } else {
                [0.72, 0.66, 0.56, 1.0]
            };
            list.push_text(
                font,
                label,
                [r[0] + (w - tw) * 0.5, r[1] + (r[3] - th) * 0.5],
                s,
                color,
                None,
            );
            if hovered && self.mouse_clicked && !on {
                *selected = i;
                changed = true;
            }
        }
        let _ = id;
        changed
    }

    /// Draws a bar `fraction` full (0 to 1) across `rect` in `color`, with
    /// optional text on it.
    pub fn bar(
        &self,
        list: &mut UiDrawList,
        font: &FontData,
        rect: [f32; 4],
        fraction: f32,
        color: [f32; 4],
        text: Option<&str>,
    ) {
        let s = self.scale as f32;
        list.push_rect(rect, [0.06, 0.05, 0.04, 0.92]);
        let f = fraction.clamp(0.0, 1.0);
        list.push_rect(
            [
                rect[0] + s,
                rect[1] + s,
                (rect[2] - 2.0 * s) * f,
                rect[3] - 2.0 * s,
            ],
            color,
        );
        list.push_rect_outline(rect, s, [0.34, 0.27, 0.19, 1.0]);
        if let Some(text) = text {
            let [tw, th] = font.measure(text, s);
            list.push_text(
                font,
                text,
                [
                    rect[0] + (rect[2] - tw) * 0.5,
                    rect[1] + (rect[3] - th) * 0.5,
                ],
                s,
                [1.0, 0.97, 0.90, 1.0],
                None,
            );
        }
    }

    /// Draws a tooltip of `lines` by the pointer, kept on screen. Call it
    /// after the screens so it sits on top. The first line is the title.
    pub fn tooltip(&self, list: &mut UiDrawList, font: &FontData, lines: &[&str]) {
        let Some([x, y]) = self.cursor_pos else {
            return;
        };
        if lines.is_empty() {
            return;
        }
        let s = self.scale as f32;
        let pad = 5.0 * s;
        let lh = font.line_height * s + 2.0 * s;
        let w = lines
            .iter()
            .map(|l| font.measure(l, s)[0])
            .fold(0.0, f32::max)
            + 2.0 * pad;
        let h = lines.len() as f32 * lh + 2.0 * pad;
        let (sw, sh) = (self.screen_size.0 as f32, self.screen_size.1 as f32);
        let tx = (x + 14.0 * s).min(sw - w).max(0.0);
        let ty = (y + 14.0 * s).min(sh - h).max(0.0);
        list.push_rect([tx, ty, w, h], [0.06, 0.05, 0.04, 0.96]);
        list.push_rect_outline([tx, ty, w, h], s, [0.62, 0.50, 0.32, 1.0]);
        for (i, line) in lines.iter().enumerate() {
            let color = if i == 0 {
                [1.0, 0.86, 0.52, 1.0]
            } else {
                [0.88, 0.84, 0.76, 1.0]
            };
            list.push_text(
                font,
                line,
                [tx + pad, ty + pad + i as f32 * lh],
                s,
                color,
                None,
            );
        }
    }

    /// Sends `command` to the simulation: it is queued and runs in a coming
    /// tick, recorded with the input, so a screen's mouse actions replay.
    pub fn send(&mut self, command: oxel_core::Command) {
        self.outbox.push(command);
    }

    /// The commands sent since the last call, oldest first.
    pub fn take_commands(&mut self) -> Vec<oxel_core::Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Checks if Escape was pressed during this frame, clearing the flag.
    pub fn take_escape(&mut self) -> bool {
        let esc = self.escape_pressed;
        self.escape_pressed = false;
        esc
    }

    /// Widget ID currently holding keyboard focus.
    pub fn focused_id(&self) -> Option<u64> {
        self.focused_id
    }

    /// Sets keyboard focus to a widget ID.
    pub fn set_focus(&mut self, id: Option<u64>) {
        self.focused_id = id;
    }

    /// Draws a styled opaque panel background with an optional title bar.
    pub fn panel(
        &mut self,
        list: &mut UiDrawList,
        font: &FontData,
        rect: [f32; 4],
        title: Option<&str>,
    ) {
        let theme = self.theme;
        let ts = self.text_scale(font, 1.0);
        self.register_window_rect(rect);
        // Subtle drop shadow + 100% opaque panel background
        list.push_rect(
            [rect[0] + 2.0, rect[1] + 2.0, rect[2], rect[3]],
            theme.shadow,
        );
        list.push_rect(rect, theme.panel_bg);

        if let Some(title_text) = title {
            let bar_height = self.header_height(font);
            let bar_rect = [rect[0], rect[1], rect[2], bar_height];
            list.push_gradient_h(bar_rect, theme.header_left, theme.header_right);
            list.push_rect(
                [rect[0], rect[1] + bar_height - 1.0, rect[2], 1.0],
                theme.header_border,
            );
            let [tw, th] = font.measure(title_text, ts);
            let tx = rect[0] + (rect[2] - tw) * 0.5;
            let ty = rect[1] + (bar_height - th) * 0.5;
            list.push_text_shadow(
                font,
                title_text,
                [tx, ty],
                ts,
                theme.header_text,
                theme.shadow,
                None,
            );
        }
        list.push_rect_outline(rect, theme.border_px, theme.panel_border);
    }

    /// Draws an interactive button. Returns `true` when clicked or activated with Enter/Space.
    pub fn button(
        &mut self,
        list: &mut UiDrawList,
        font: &FontData,
        id: u64,
        rect: [f32; 4],
        text: &str,
    ) -> bool {
        let theme = self.theme;
        self.focus_order.push(id);
        let ts = self.text_scale(font, 1.0);
        let hovered = self.is_hovered(rect);
        if hovered && self.mouse_clicked {
            self.active_id = Some(id);
            self.focused_id = Some(id);
        }

        let is_active = self.active_id == Some(id);
        let is_focused = self.focused_id == Some(id);

        let mut triggered = false;
        if is_active && self.mouse_released {
            if hovered {
                triggered = true;
            }
            self.active_id = None;
        }
        if is_focused && (self.enter_pressed || self.space_pressed) {
            triggered = true;
        }

        let bg_color = if is_active {
            theme.button_active
        } else if hovered {
            theme.button_hover
        } else {
            theme.button_bg
        };

        let border_color = if is_focused {
            theme.accent
        } else if hovered {
            theme.slot_hover_border
        } else {
            theme.button_border
        };

        let border_thickness = if is_focused { 2.0 } else { 1.0 };
        list.push_rect(rect, bg_color);
        list.push_rect_outline(rect, border_thickness, border_color);

        let [tw, th] = font.measure(text, ts);
        let tx = rect[0] + (rect[2] - tw) * 0.5;
        let ty = rect[1] + (rect[3] - th) * 0.5;
        let text_color = if is_active {
            theme.text_muted
        } else {
            theme.header_text
        };
        list.push_text(font, text, [tx, ty], ts, text_color, None);

        triggered
    }

    /// Draws a selectable, scrolling list of items. Returns `true` if the
    /// selection changed. A click selects; Up and Down move the selection
    /// while the list has focus; the wheel scrolls it while the pointer is
    /// over it; and the selected item is kept in view.
    pub fn list(
        &mut self,
        list: &mut UiDrawList,
        font: &FontData,
        id: u64,
        rect: [f32; 4],
        items: &[&str],
        selected: &mut usize,
    ) -> bool {
        self.focus_order.push(id);
        let s = if font.native_px {
            (self.text_scale(font, 1.0) * 1.45).max(1.25)
        } else {
            self.scale as f32
        };
        let is_focused = self.focused_id == Some(id);
        let mut changed = false;
        let item_height = 20.0 * s;
        let pad = 3.0 * s;
        // How many whole rows fit, each an item plus the gap above it.
        // A float-to-int `as` saturates, and the count is at least 1.
        let visible = (((rect[3] - pad) / (item_height + pad)).floor() as usize).max(1);
        let max_first = items.len().saturating_sub(visible);

        if is_focused {
            if self.up_pressed && *selected > 0 {
                *selected -= 1;
                changed = true;
            }
            if self.down_pressed && *selected + 1 < items.len() {
                *selected += 1;
                changed = true;
            }
        }

        let mut first = self.scroll_offset(id).min(max_first);
        if self.scroll_delta != 0.0 && self.is_hovered(rect) {
            // The wheel's positive delta scrolls up, toward the first item.
            let lines = self.scroll_delta.abs().ceil() as usize;
            first = if self.scroll_delta > 0.0 {
                first.saturating_sub(lines)
            } else {
                (first + lines).min(max_first)
            };
            self.scroll_delta = 0.0;
        }
        if changed {
            if *selected < first {
                first = *selected;
            } else if *selected >= first + visible {
                first = *selected + 1 - visible;
            }
        }
        *slot(&mut self.scroll, id) = first;

        let theme = self.theme;
        let ts = self.text_scale(font, 1.0);
        let border_color = if is_focused {
            theme.accent
        } else {
            theme.well_border
        };
        list.push_rect(rect, theme.well_bg);
        list.push_rect_outline(rect, if is_focused { 2.0 } else { 1.0 }, border_color);

        // A scroll bar on the right when not every item fits.
        let bar_w = if items.len() > visible { 4.0 * s } else { 0.0 };
        if bar_w > 0.0 {
            let track = [
                rect[0] + rect[2] - pad - bar_w,
                rect[1] + pad,
                bar_w,
                rect[3] - 2.0 * pad,
            ];
            list.push_rect(track, theme.bar_track);
            let n = items.len() as f32;
            let thumb_h = track[3] * visible as f32 / n;
            let thumb_y = track[1] + track[3] * first as f32 / n;
            list.push_rect([track[0], thumb_y, bar_w, thumb_h], theme.panel_border);
        }
        let mut y = rect[1] + pad;

        for (i, item) in items.iter().enumerate().skip(first).take(visible) {
            let item_w = rect[2] - 2.0 * pad - if bar_w > 0.0 { bar_w + pad } else { 0.0 };
            let item_rect = [rect[0] + pad, y, item_w, item_height];
            let hovered = self.is_hovered(item_rect);
            if hovered && self.mouse_clicked {
                *selected = i;
                self.focused_id = Some(id);
                changed = true;
            }

            if *selected == i {
                list.push_rect(item_rect, theme.row_selected);
                list.push_rect_outline(item_rect, 1.0, theme.row_selected_border);
            } else if hovered {
                list.push_rect(item_rect, theme.row_hover);
            }

            let text_y = y + (item_height - font.line_height * ts) * 0.5;
            list.push_text(
                font,
                item,
                [rect[0] + pad * 2.0, text_y],
                ts,
                theme.text,
                None,
            );
            y += item_height + pad;
        }

        changed
    }

    /// Draws a progress bar.
    pub fn progress_bar(
        &self,
        list: &mut UiDrawList,
        rect: [f32; 4],
        fraction: f32,
        fill_color: [f32; 4],
        bg_color: [f32; 4],
    ) {
        let s = self.scale as f32;
        list.push_progress_bar(
            rect,
            fraction,
            bg_color,
            fill_color,
            [0.25, 0.28, 0.35, 1.0],
        );
        list.push_rect_outline(rect, 1.0 * s, [0.25, 0.28, 0.35, 1.0]);
    }

    /// Draws a progress bar with a centered text label.
    pub fn progress_bar_labeled(
        &self,
        list: &mut UiDrawList,
        font: &FontData,
        rect: [f32; 4],
        fraction: f32,
        fill_color: [f32; 4],
        label: &str,
    ) {
        self.progress_bar(list, rect, fraction, fill_color, [0.10, 0.12, 0.15, 0.9]);
        let s = self.scale as f32;
        let [tw, th] = font.measure(label, s);
        let tx = rect[0] + (rect[2] - tw) * 0.5;
        let ty = rect[1] + (rect[3] - th) * 0.5;
        list.push_text(font, label, [tx, ty], s, [1.0, 1.0, 1.0, 1.0], None);
    }

    /// Draws a HUD crosshair at screen coordinates.
    pub fn crosshair(&self, list: &mut UiDrawList, center: [f32; 2], radius: f32, color: [f32; 4]) {
        let s = self.scale as f32;
        list.push_crosshair(center, radius * s, 1.0 * s, 2.0 * s, color);
    }

    /// Draws text at position.
    pub fn label(
        &self,
        list: &mut UiDrawList,
        font: &FontData,
        pos: [f32; 2],
        text: &str,
        color: [f32; 4],
    ) {
        list.push_text(font, text, pos, self.text_scale(font, 1.0), color, None);
    }

    /// Draws a compact debug performance overlay.
    pub fn debug_overlay(
        &self,
        list: &mut UiDrawList,
        font: &FontData,
        pos: [f32; 2],
        stats: &DebugStats,
    ) {
        let s = self.scale as f32;
        let line_height = 18.0 * s;
        let pad = 6.0 * s;

        let lines = debug_lines(stats);

        let mut max_width: f32 = 0.0;
        for line in &lines {
            let [w, _] = font.measure(line, s);
            if w > max_width {
                max_width = w;
            }
        }

        let total_w = max_width + pad * 2.0;
        let total_h = line_height * lines.len() as f32 + pad * 2.0;
        let bg_rect = [pos[0], pos[1], total_w, total_h];

        list.push_rect(bg_rect, [0.05, 0.06, 0.08, 0.85]);
        list.push_rect_outline(bg_rect, 1.0 * s, [0.30, 0.35, 0.45, 0.9]);

        let mut y = pos[1] + pad;
        for line in &lines {
            list.push_text(
                font,
                line,
                [pos[0] + pad, y],
                s,
                [0.90, 0.95, 1.0, 1.0],
                None,
            );
            y += line_height;
        }
    }
}

/// The debug overlay's text, one string per line.
pub fn debug_lines(stats: &DebugStats) -> Vec<String> {
    let fps = if stats.measured {
        format!("FPS:  {:.1} ({:.2} ms)", stats.fps, stats.frame_time_ms)
    } else {
        format!("FPS:  {:.1} (fixed, headless)", stats.fps)
    };
    let player = match stats.player_pos {
        Some([x, y, z]) => format!("POS:  {x:.2}, {y:.2}, {z:.2}"),
        None => "POS:  -".to_string(),
    };
    let [cx, cy, cz] = stats.camera_pos;
    vec![
        format!("TICK: {}", stats.tick),
        fps,
        player,
        format!("CAM:  {cx:.2}, {cy:.2}, {cz:.2}"),
        format!(
            "LOOK: yaw {:.1} pitch {:.1} deg",
            stats.camera_yaw_deg, stats.camera_pitch_deg
        ),
        format!(
            "OBJS: {} instances, {} lights",
            stats.instances, stats.lights
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_grids_click_drag_between_grids_and_drop_outside() {
        let mut ui = UiContext::new();
        ui.set_interactive(true);
        let item = SlotView {
            label: "Kn",
            count: 1,
            tint: [0.5; 4],
            highlight: false,
        };
        let pack = [item, SlotView::EMPTY];
        let gear = [SlotView::EMPTY];
        let down = UiEvent::Primary(true);
        let up = UiEvent::Primary(false);
        // Pack slot 0 at (10, 10), slot 1 at (42, 10); the gear slot at (10, 100).
        let draw = |ui: &mut UiContext, list: &mut UiDrawList, font: &FontData| {
            let at = |origin, cols| GridLayout {
                origin,
                cols,
                cell: 30.0,
            };
            let mut e = ui.slot_grid(list, font, 1, at([10.0, 10.0], 2), &pack);
            e.extend(ui.slot_grid(list, font, 2, at([10.0, 100.0], 1), &gear));
            let outside = ui.take_drop_outside();
            (e, outside)
        };
        // Press and release on the same slot: a click.
        ui.on_cursor(20.0, 20.0);
        frame(&mut ui, &[down], draw);
        let (events, _) = frame(&mut ui, &[up], draw);
        assert!(events.contains(&SlotEvent::Click(0)), "{events:?}");
        // Drag from pack slot 0 to the gear grid: a move between grids.
        frame(&mut ui, &[down], draw);
        ui.on_cursor(20.0, 110.0);
        let (events, _) = frame(&mut ui, &[up], draw);
        let from = SlotRef { grid: 1, slot: 0 };
        let to = SlotRef { grid: 2, slot: 0 };
        assert!(events.contains(&SlotEvent::Move { from, to }), "{events:?}");
        // Drag off every grid: dropped outside.
        ui.on_cursor(20.0, 20.0);
        frame(&mut ui, &[down], draw);
        ui.on_cursor(400.0, 400.0);
        let (_, outside) = frame(&mut ui, &[up], draw);
        assert_eq!(outside, Some(from));
        // Cancelling a drag mid-flight does not emit a drop outside.
        ui.on_cursor(20.0, 20.0);
        frame(&mut ui, &[down], draw);
        assert_eq!(ui.drag_source(), Some(from));
        ui.on_cursor(400.0, 400.0);
        ui.on_event(&down);
        ui.on_event(&UiEvent::Secondary);
        ui.cancel_drag();
        assert_eq!(ui.drag_source(), None);
        assert!(!ui.mouse_clicked());
        assert!(!ui.right_clicked());
        let (_, outside) = frame(&mut ui, &[], draw);
        assert_eq!(outside, None);
        // Leaving interactive mode keeps the last cursor position so re-opening
        // over a window recognizes hover before the pointer moves.
        ui.set_interactive(false);
        assert_eq!(ui.cursor_pos(), Some([400.0, 400.0]));
        ui.set_interactive(true);
        // Shift-click splits; the right button uses; empty slots do neither.
        ui.on_cursor(20.0, 20.0);
        ui.set_shift(true);
        let (events, _) = frame(&mut ui, &[down, up], draw);
        assert!(events.contains(&SlotEvent::Split(0)), "{events:?}");
        ui.set_shift(false);
        let (events, _) = frame(&mut ui, &[UiEvent::Secondary], draw);
        assert!(events.contains(&SlotEvent::Use(0)), "{events:?}");
        ui.on_cursor(50.0, 20.0);
        let (events, _) = frame(&mut ui, &[UiEvent::Secondary], draw);
        assert!(
            !events.iter().any(|e| matches!(e, SlotEvent::Use(_))),
            "{events:?}"
        );
    }

    #[test]
    fn recommend_scale_ladder() {
        assert_eq!(UiContext::recommend_scale(480), 1);
        assert_eq!(UiContext::recommend_scale(720), 2);
        assert_eq!(UiContext::recommend_scale(1080), 2);
        assert_eq!(UiContext::recommend_scale(1440), 2);
        assert_eq!(UiContext::recommend_scale(1441), 3);
        assert_eq!(UiContext::recommend_scale(2160), 3);
        assert_eq!(UiContext::recommend_scale(2880), 4);
    }

    /// One frame in the order windowed play uses: the input that arrived since
    /// the last frame, then `begin_frame`, the widgets, and `end_frame`.
    fn frame<T>(
        ui: &mut UiContext,
        events: &[UiEvent],
        widgets: impl FnOnce(&mut UiContext, &mut UiDrawList, &FontData) -> T,
    ) -> T {
        let font = FontData::default_font();
        for e in events {
            ui.on_event(e);
        }
        ui.begin_frame((800, 600), 1);
        let mut list = UiDrawList::new();
        let out = widgets(ui, &mut list, &font);
        ui.end_frame();
        out
    }

    const BTN: [f32; 4] = [10.0, 10.0, 100.0, 40.0];
    const DOWN: UiEvent = UiEvent::Primary(true);
    const UP: UiEvent = UiEvent::Primary(false);

    #[test]
    fn a_click_between_frames_reaches_the_button() {
        let mut ui = UiContext::new();
        ui.on_cursor(50.0, 30.0);
        let button =
            |ui: &mut UiContext, l: &mut UiDrawList, f: &FontData| ui.button(l, f, 1, BTN, "Test");
        assert!(
            !frame(&mut ui, &[DOWN], button),
            "triggers on release, not press"
        );
        assert_eq!(ui.active_id, Some(1));
        assert!(frame(&mut ui, &[UP], button), "released over the button");
        assert_eq!(ui.active_id, None);
        assert!(!frame(&mut ui, &[], button), "a click triggers once");
        // A whole click between two frames still counts.
        assert!(frame(&mut ui, &[DOWN, UP], button));
        // Released off the button: no trigger.
        frame(&mut ui, &[DOWN], button);
        ui.on_cursor(500.0, 500.0);
        assert!(!frame(&mut ui, &[UP], button));
    }

    #[test]
    fn enter_and_space_trigger_the_focused_button() {
        let mut ui = UiContext::new();
        let button =
            |ui: &mut UiContext, l: &mut UiDrawList, f: &FontData| ui.button(l, f, 42, BTN, "OK");
        frame(&mut ui, &[], button);
        assert!(
            !frame(&mut ui, &[UiEvent::Enter], button),
            "not focused yet"
        );
        assert!(!frame(&mut ui, &[UiEvent::Tab], button), "Tab only focuses");
        assert_eq!(ui.focused_id(), Some(42));
        assert!(frame(&mut ui, &[UiEvent::Enter], button));
        assert!(frame(&mut ui, &[UiEvent::Space], button));
        assert!(!frame(&mut ui, &[], button));
    }

    #[test]
    fn tab_navigation_cycles_widgets() {
        let mut ui = UiContext::new();
        let three = |ui: &mut UiContext, l: &mut UiDrawList, f: &FontData| {
            ui.button(l, f, 10, [0.0, 0.0, 50.0, 20.0], "B1");
            ui.button(l, f, 20, [0.0, 30.0, 50.0, 20.0], "B2");
            ui.button(l, f, 30, [0.0, 60.0, 50.0, 20.0], "B3");
            ui.focused_id()
        };
        assert_eq!(frame(&mut ui, &[], three), None);
        assert_eq!(frame(&mut ui, &[UiEvent::Tab], three), Some(10));
        assert_eq!(frame(&mut ui, &[UiEvent::Tab], three), Some(20));
        let shift_tab = [UiEvent::Shift(true), UiEvent::Tab];
        assert_eq!(frame(&mut ui, &shift_tab, three), Some(10));
        assert_eq!(frame(&mut ui, &shift_tab, three), Some(30), "wraps around");
    }

    const ITEMS: [&str; 6] = ["Ash", "Birch", "Cedar", "Elm", "Fir", "Oak"];
    /// Room for three rows: 3 + 3 * (20 + 3) = 72.
    const LIST: [f32; 4] = [0.0, 0.0, 100.0, 74.0];

    /// Runs one frame of the list; returns whether it changed and the first item shown.
    fn list_frame(ui: &mut UiContext, events: &[UiEvent], selected: &mut usize) -> (bool, usize) {
        let changed = frame(ui, events, |ui, l, f| {
            ui.list(l, f, 99, LIST, &ITEMS, selected)
        });
        (changed, ui.scroll_offset(99))
    }

    #[test]
    fn list_keys_move_the_selection_and_keep_it_in_view() {
        let mut ui = UiContext::new();
        let mut sel = 0;
        list_frame(&mut ui, &[], &mut sel);
        list_frame(&mut ui, &[UiEvent::Tab], &mut sel);
        assert_eq!(ui.focused_id(), Some(99));
        let down = [UiEvent::Down];
        assert_eq!(list_frame(&mut ui, &down, &mut sel), (true, 0));
        assert_eq!(sel, 1);
        list_frame(&mut ui, &down, &mut sel);
        assert_eq!(
            (sel, ui.scroll_offset(99)),
            (2, 0),
            "item 2 is the last in view"
        );
        assert_eq!(
            list_frame(&mut ui, &down, &mut sel),
            (true, 1),
            "scrolls to show item 3"
        );
        list_frame(&mut ui, &down, &mut sel);
        list_frame(&mut ui, &down, &mut sel);
        assert_eq!((sel, ui.scroll_offset(99)), (5, 3));
        assert_eq!(
            list_frame(&mut ui, &down, &mut sel),
            (false, 3),
            "stops at the end"
        );
        let up = [UiEvent::Up];
        for _ in 0..3 {
            list_frame(&mut ui, &up, &mut sel);
        }
        assert_eq!((sel, ui.scroll_offset(99)), (2, 2));
        list_frame(&mut ui, &up, &mut sel);
        assert_eq!(
            (sel, ui.scroll_offset(99)),
            (1, 1),
            "scrolls back up to item 1"
        );
    }

    #[test]
    fn the_wheel_scrolls_a_hovered_list_and_clicks_pick_shown_items() {
        let mut ui = UiContext::new();
        let mut sel = 0;
        list_frame(&mut ui, &[], &mut sel);
        // Not hovered: the wheel leaves it alone.
        ui.on_scroll(-2.0);
        assert_eq!(list_frame(&mut ui, &[], &mut sel), (false, 0));
        ui.on_cursor(50.0, 10.0);
        ui.on_scroll(-2.0);
        assert_eq!(list_frame(&mut ui, &[], &mut sel), (false, 2));
        ui.on_scroll(-10.0);
        assert_eq!(
            list_frame(&mut ui, &[], &mut sel).1,
            3,
            "clamped to the last page"
        );
        // The first row now shows item 3; clicking it selects item 3.
        ui.on_cursor(50.0, 8.0);
        assert_eq!(list_frame(&mut ui, &[DOWN, UP], &mut sel), (true, 3));
        assert_eq!(sel, 3);
        ui.on_scroll(1.0);
        assert_eq!(list_frame(&mut ui, &[], &mut sel).1, 2, "scrolls up");
        // The frame used the scroll up.
        assert_eq!(list_frame(&mut ui, &[], &mut sel).1, 2);
    }

    #[test]
    fn memory_keeps_values_between_frames() {
        let mut ui = UiContext::new();
        assert_eq!(*ui.memory(7), 0);
        *ui.memory(7) = 3;
        *ui.memory(8) = 5;
        frame(&mut ui, &[], |_, _, _| ());
        assert_eq!((*ui.memory(7), *ui.memory(8)), (3, 5));
    }

    #[test]
    fn the_overlay_shows_the_player_and_marks_fixed_rates() {
        let mut stats = DebugStats {
            tick: 400,
            fps: 60.0,
            frame_time_ms: 16.67,
            player_pos: Some([12.32, 0.14, 7.21]),
            camera_pos: [9.3, 1.74, 7.23],
            ..Default::default()
        };
        let lines = debug_lines(&stats);
        assert_eq!(lines[0], "TICK: 400");
        assert_eq!(lines[1], "FPS:  60.0 (fixed, headless)");
        assert_eq!(lines[2], "POS:  12.32, 0.14, 7.21");
        assert_eq!(lines[3], "CAM:  9.30, 1.74, 7.23");
        stats.measured = true;
        stats.player_pos = None;
        let lines = debug_lines(&stats);
        assert_eq!(lines[1], "FPS:  60.0 (16.67 ms)");
        assert_eq!(lines[2], "POS:  -");
    }
}
