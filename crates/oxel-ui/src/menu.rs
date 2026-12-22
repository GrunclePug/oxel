//! Reusable themed menu windows, layout helpers, icon slot grids, and tooltips.
//!
//! Built on [`crate::UiDrawList`] and [`oxel_asset::UiAtlas`]. Every panel
//! and control pulls its colors from [`UiTheme`], with opaque surfaces and crisp
//! borders by default.

use crate::{UiDrawList, srgb_rgb, srgb_rgba};
use oxel_asset::{FontData, UiAtlas};

use crate::ui::{SlotEvent, SlotRef, UiContext};

/// Visual palette and chrome metrics shared across menu windows and built-in menus.
///
/// Colors are linear RGBA (use [`crate::srgb_rgb`] or [`crate::srgb_rgba`]
/// to convert authored sRGB hex values accurately for the sRGB UI render target).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiTheme {
    /// Main opaque window body fill.
    pub panel_bg: [f32; 4],
    /// Crisp outer window border.
    pub panel_border: [f32; 4],
    /// Subtle inner bevel line inside the outer border.
    pub panel_inner_border: [f32; 4],
    /// Window title bar left gradient stop.
    pub header_left: [f32; 4],
    /// Window title bar right gradient stop.
    pub header_right: [f32; 4],
    /// Hairline below the title bar.
    pub header_border: [f32; 4],
    /// Title bar text color.
    pub header_text: [f32; 4],
    /// Darker recessed inner well (grids, lists, paperdoll areas).
    pub well_bg: [f32; 4],
    /// Border around recessed wells.
    pub well_border: [f32; 4],
    /// Thin section divider line.
    pub divider: [f32; 4],
    /// Item/gear slot idle background.
    pub slot_bg: [f32; 4],
    /// Item/gear slot hovered background.
    pub slot_hover: [f32; 4],
    /// Locked/unavailable slot background.
    pub slot_locked_bg: [f32; 4],
    /// Item/gear slot idle border.
    pub slot_border: [f32; 4],
    /// Item/gear slot hovered border.
    pub slot_hover_border: [f32; 4],
    /// Highlighted or valid drop-target slot border.
    pub slot_highlight_border: [f32; 4],
    /// Tab bar idle strip background.
    pub tab_bar_bg: [f32; 4],
    /// Active tab background.
    pub tab_active_bg: [f32; 4],
    /// Hovered inactive tab background.
    pub tab_hover_bg: [f32; 4],
    /// Active tab bottom underline indicator.
    pub tab_indicator: [f32; 4],
    /// Standard button idle fill.
    pub button_bg: [f32; 4],
    /// Standard button hovered fill.
    pub button_hover: [f32; 4],
    /// Standard button pressed fill.
    pub button_active: [f32; 4],
    /// Standard button border.
    pub button_border: [f32; 4],
    /// Warm highlight/accent color (primary buttons, focus rings, diamond bullets).
    pub accent: [f32; 4],
    /// Selected list row background.
    pub row_selected: [f32; 4],
    /// Selected list row border.
    pub row_selected_border: [f32; 4],
    /// Hovered list row background.
    pub row_hover: [f32; 4],
    /// Progress bar track background.
    pub bar_track: [f32; 4],
    /// Primary progress bar fill (weight, crafting).
    pub bar_fill: [f32; 4],
    /// Secondary progress bar fill (skill XP, fitness).
    pub bar_fill_alt: [f32; 4],
    /// Primary readable text color.
    pub text: [f32; 4],
    /// Muted secondary labels and hints.
    pub text_muted: [f32; 4],
    /// Gold highlight text (item titles, coins, levels).
    pub text_gold: [f32; 4],
    /// Positive / sufficient indicator color.
    pub text_good: [f32; 4],
    /// Negative / missing / warning indicator color.
    pub text_bad: [f32; 4],
    /// Opaque tooltip card background.
    pub tooltip_bg: [f32; 4],
    /// Tooltip card border.
    pub tooltip_border: [f32; 4],
    /// Close button hover fill.
    pub close_hover: [f32; 4],
    /// Drop shadow tint for windows, tooltips, and badges.
    pub shadow: [f32; 4],
    /// Full-screen scrim behind modal pause/save dialogs.
    pub scrim: [f32; 4],
    /// Outer border thickness in display pixels.
    pub border_px: f32,
    /// Title bar height in unscaled menu pixels.
    pub header_height: f32,
    /// Standard inner padding in unscaled menu pixels.
    pub padding: f32,
}

impl Default for UiTheme {
    fn default() -> Self {
        Self::dark_slate()
    }
}

impl UiTheme {
    /// Neutral opaque dark slate theme suitable as a generic engine default.
    pub fn dark_slate() -> Self {
        Self {
            panel_bg: srgb_rgb(28, 30, 34),
            panel_border: srgb_rgb(84, 92, 106),
            panel_inner_border: srgb_rgb(44, 48, 56),
            header_left: srgb_rgb(46, 54, 66),
            header_right: srgb_rgb(70, 82, 98),
            header_border: srgb_rgb(102, 114, 130),
            header_text: srgb_rgb(238, 242, 248),
            well_bg: srgb_rgb(19, 21, 24),
            well_border: srgb_rgb(52, 57, 66),
            divider: srgb_rgb(56, 61, 70),
            slot_bg: srgb_rgb(23, 25, 29),
            slot_hover: srgb_rgb(40, 44, 52),
            slot_locked_bg: srgb_rgb(16, 18, 21),
            slot_border: srgb_rgb(62, 68, 78),
            slot_hover_border: srgb_rgb(138, 174, 214),
            slot_highlight_border: srgb_rgb(166, 202, 238),
            tab_bar_bg: srgb_rgb(34, 37, 42),
            tab_active_bg: srgb_rgb(28, 30, 34),
            tab_hover_bg: srgb_rgb(45, 49, 57),
            tab_indicator: srgb_rgb(184, 204, 224),
            button_bg: srgb_rgb(44, 48, 56),
            button_hover: srgb_rgb(60, 66, 78),
            button_active: srgb_rgb(31, 34, 40),
            button_border: srgb_rgb(82, 90, 102),
            accent: srgb_rgb(122, 166, 212),
            row_selected: srgb_rgb(42, 52, 64),
            row_selected_border: srgb_rgb(104, 138, 176),
            row_hover: srgb_rgb(39, 43, 50),
            bar_track: srgb_rgb(42, 46, 54),
            bar_fill: srgb_rgb(112, 162, 214),
            bar_fill_alt: srgb_rgb(206, 214, 224),
            text: srgb_rgb(228, 232, 238),
            text_muted: srgb_rgb(148, 155, 166),
            text_gold: srgb_rgb(232, 204, 120),
            text_good: srgb_rgb(118, 196, 110),
            text_bad: srgb_rgb(220, 102, 92),
            tooltip_bg: srgb_rgb(21, 23, 27),
            tooltip_border: srgb_rgb(92, 102, 116),
            close_hover: srgb_rgb(150, 58, 50),
            shadow: srgb_rgba(0, 0, 0, 215),
            scrim: srgb_rgba(0, 0, 0, 145),
            border_px: 1.0,
            header_height: 34.0,
            padding: 12.0,
        }
    }
}

/// Configuration for [`UiContext::begin_window`].
#[derive(Clone, Copy, Debug)]
pub struct WindowConfig<'a> {
    /// Stable widget ID used to persist dragged offsets across frames.
    pub id: u64,
    /// Title rendered in the header bar.
    pub title: &'a str,
    /// Optional icon name from [`UiAtlas`] drawn on the left of the header bar.
    pub icon: Option<&'a str>,
    /// Default `[x, y, width, height]` before any player drag offset.
    pub default_rect: [f32; 4],
    /// Whether dragging the header bar moves the window.
    pub draggable: bool,
    /// Whether to draw a right-side close (`X`) button in the header bar.
    pub closable: bool,
}

/// Geometry and events returned by [`UiContext::begin_window`].
#[derive(Clone, Copy, Debug)]
pub struct WindowFrame {
    /// Final clamped outer window rectangle `[x, y, width, height]`.
    pub rect: [f32; 4],
    /// Inner content rectangle below the title bar, inset by `1px`.
    pub body: [f32; 4],
    /// True if the player clicked the header's close (`X`) button this frame.
    pub closed: bool,
}

/// One tab entry in [`UiContext::tab_strip`].
#[derive(Clone, Copy, Debug)]
pub struct TabItem<'a> {
    /// Optional label text (empty for icon-only tabs).
    pub label: &'a str,
    /// Optional icon name from [`UiAtlas`].
    pub icon: Option<&'a str>,
}

/// Layout for [`UiContext::icon_slot_grid`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IconGridLayout {
    /// Top-left corner `[x, y]` in display pixels.
    pub origin: [f32; 2],
    /// Number of columns per row.
    pub cols: usize,
    /// Slot outer square size in display pixels.
    pub cell: f32,
    /// Gap between adjacent slots in display pixels.
    pub gap: f32,
    /// Drawn icon size in display pixels (use an integer multiple of source icon pixels).
    pub icon_size: f32,
}

/// One composited sprite layer in a multi-part icon, drawn in order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IconLayer<'a> {
    /// Sprite name in [`UiAtlas`].
    pub icon: &'a str,
    /// Linear RGBA tint multiplied onto the sprite.
    pub tint: [f32; 4],
}

/// Visual contents of one slot in [`UiContext::icon_slot_grid`].
#[derive(Clone, Copy, Debug)]
pub struct IconSlotView<'a> {
    /// Icon name in [`UiAtlas`] when the slot holds a single-sprite item.
    pub icon: Option<&'a str>,
    /// Optional multi-layer tinted icon sprites drawn in order (overrides `icon` when non-empty).
    pub icon_layers: &'a [IconLayer<'a>],
    /// Optional monochrome silhouette icon name drawn when empty.
    pub placeholder_icon: Option<&'a str>,
    /// Stack quantity; a bottom-right shadowed badge is drawn only when `count > 1`.
    pub count: u32,
    /// Optional short corner tag (e.g. gear slot label on an empty slot when no silhouette exists).
    pub empty_hint: &'a str,
    /// Draw a highlighted gold edge (e.g. selected or valid drop target).
    pub highlight: bool,
    /// Draw as a locked/unexpanded slot (non-interactive).
    pub locked: bool,
    /// Optional custom item-grade border tint (e.g. tier/rarity frame).
    pub border_color: Option<[f32; 4]>,
    /// Optional corner tier/socket pips drawn in top-left order inside the slot frame.
    pub pips: &'a [[f32; 4]],
}

impl IconSlotView<'_> {
    /// An empty unlocked slot with no silhouette.
    pub const EMPTY: IconSlotView<'static> = IconSlotView {
        icon: None,
        icon_layers: &[],
        placeholder_icon: None,
        count: 0,
        empty_hint: "",
        highlight: false,
        locked: false,
        border_color: None,
        pips: &[],
    };

    /// A locked visual expansion slot.
    pub const LOCKED: IconSlotView<'static> = IconSlotView {
        icon: None,
        icon_layers: &[],
        placeholder_icon: None,
        count: 0,
        empty_hint: "",
        highlight: false,
        locked: true,
        border_color: None,
        pips: &[],
    };
}

/// Direction of a comparison delta displayed next to a stat or socket row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeltaKind {
    /// Better than the equipped comparison target (green upward arrow).
    Better,
    /// Worse than the equipped comparison target (red downward arrow).
    Worse,
    /// Equal or informational difference (muted neutral text).
    Neutral,
}

/// Optional inline comparison delta badge (e.g. `"+220"` with a green `▲`).
#[derive(Clone, Copy, Debug)]
pub struct TooltipDelta<'a> {
    /// Short delta string (e.g. `"+220"`, `"-30"`, `"+2 tiers"`, `"Same tier"`).
    pub text: &'a str,
    /// Visual direction and color treatment.
    pub kind: DeltaKind,
}

/// One color-coded component or socket entry inside [`ItemTooltip`].
#[derive(Clone, Copy, Debug)]
pub struct TooltipSocket<'a> {
    /// Part slot label (e.g. `"Slot A"`, `"Core"`, `"Frame"`).
    pub slot: &'a str,
    /// Installed component name (e.g. `"Standard Core"`, `"Alloy Frame"`).
    pub name: &'a str,
    /// Short tier/grade pill label shown right-aligned in `color` (e.g. `"Tier 3"`).
    pub grade: &'a str,
    /// Optional compact effect sub-line beneath the component name.
    pub detail: &'a str,
    /// Linear RGBA color for the gem pip, component name, and tier pill.
    pub color: [f32; 4],
    /// Optional comparison delta rendered beside `detail`.
    pub delta: Option<TooltipDelta<'a>>,
}

/// One progress bar row in [`UiContext::progress_row`].
#[derive(Clone, Copy, Debug)]
pub struct ProgressRow<'a> {
    /// Optional icon name in [`UiAtlas`].
    pub icon: Option<&'a str>,
    /// Row title (e.g. skill name).
    pub title: &'a str,
    /// Right-aligned top string (e.g. `"86.94%"`).
    pub top_right: &'a str,
    /// Right-aligned subtitle below `top_right` (e.g. `"Rank 4"`).
    pub sub_right: &'a str,
    /// Color for `sub_right`.
    pub sub_color: [f32; 4],
    /// Progress fill in `0.0..=1.0`.
    pub progress: f32,
    /// Fill color for the thin bar.
    pub bar_color: [f32; 4],
}

/// Rich opaque tooltip content for [`UiContext::item_tooltip`] and [`UiContext::item_tooltip_pair`].
#[derive(Clone, Copy, Debug)]
pub struct ItemTooltip<'a> {
    /// Optional tab banner perched flush atop the card (e.g. `"Item Equipped"`).
    pub header_badge: Option<&'a str>,
    /// Optional subtle grade-tinted card border and header gradient wash.
    pub card_accent: Option<[f32; 4]>,
    /// Optional icon name in [`UiAtlas`] drawn beside the title.
    pub icon: Option<&'a str>,
    /// Optional multi-layer tinted icon sprites drawn beside the title (overrides `icon` when non-empty).
    pub icon_layers: &'a [IconLayer<'a>],
    /// Item name.
    pub title: &'a str,
    /// Optional custom title & icon-frame color (defaults to `theme.text_gold`).
    pub title_color: Option<[f32; 4]>,
    /// Category or equipment slot subtitle.
    pub subtitle: &'a str,
    /// Authored flavor/functional description (word-wrapped automatically).
    pub description: &'a str,
    /// Optional color-coded component/socket rows shown above regular stats.
    pub sockets: &'a [TooltipSocket<'a>],
    /// Key-value metadata rows (e.g. `("Weight", "0.90 kg")`).
    pub stats: &'a [(&'a str, &'a str)],
    /// Optional inline comparison deltas indexed parallel to `stats`.
    pub stat_deltas: &'a [Option<TooltipDelta<'a>>],
    /// Optional action hint line at the bottom.
    pub hint: &'a str,
}

impl UiContext {
    /// Draws a themed opaque menu window with a gradient header, optional
    /// icon, draggable title bar, and optional close button.
    pub fn begin_window(
        &mut self,
        list: &mut UiDrawList,
        font: &FontData,
        icons: &UiAtlas,
        cfg: WindowConfig<'_>,
    ) -> WindowFrame {
        let theme = self.theme;
        let (sw, sh) = (self.screen_size.0 as f32, self.screen_size.1 as f32);
        let header_h = self.header_height(font);
        let [dx, dy] = self.window_offset(cfg.id);
        let w = cfg.default_rect[2].min(sw.max(64.0));
        let h = cfg.default_rect[3].min(sh.max(header_h + 24.0));
        let mut x = (cfg.default_rect[0] + dx).clamp(0.0, (sw - w).max(0.0));
        let mut y = (cfg.default_rect[1] + dy).clamp(0.0, (sh - h).max(0.0));

        let close_w = if cfg.closable { header_h } else { 0.0 };
        let drag_bar = [x, y, (w - close_w).max(0.0), header_h];

        if cfg.draggable {
            if self.interactive
                && self.mouse_clicked
                && self.is_hovered(drag_bar)
                && let Some([cx, cy]) = self.cursor_pos
            {
                self.start_window_drag(cfg.id, [cx - x, cy - y]);
            }
            if let Some(grab) = self.active_window_drag(cfg.id) {
                if self.mouse_down {
                    if let Some([cx, cy]) = self.cursor_pos {
                        let nx = (cx - grab[0]).clamp(0.0, (sw - w).max(0.0));
                        let ny = (cy - grab[1]).clamp(0.0, (sh - h).max(0.0));
                        let new_off = [nx - cfg.default_rect[0], ny - cfg.default_rect[1]];
                        self.set_window_offset(cfg.id, new_off);
                        x = nx;
                        y = ny;
                    }
                } else {
                    self.clear_window_drag();
                }
            }
        }

        let rect = [x.round(), y.round(), w.round(), h.round()];
        self.register_window_rect(rect);

        // Subtle drop shadow + 100% opaque body
        list.push_rect(
            [rect[0] + 3.0, rect[1] + 3.0, rect[2], rect[3]],
            theme.shadow,
        );
        list.push_rect(rect, theme.panel_bg);

        // Themed gradient header bar
        let header_rect = [rect[0], rect[1], rect[2], header_h];
        list.push_gradient_h(header_rect, theme.header_left, theme.header_right);
        list.push_rect(
            [rect[0], rect[1] + header_h - 1.0, rect[2], 1.0],
            theme.header_border,
        );

        // Optional left header icon + title
        let mut tx = rect[0] + 10.0;
        if let Some(icon_name) = cfg.icon
            && let Some(uv) = icons.uv(icon_name)
        {
            let native = icons.size(icon_name).map_or(24.0, |[w, _]| w as f32);
            let isize = if native <= header_h - 6.0 {
                native
            } else {
                (header_h - 10.0).clamp(16.0, 24.0).floor()
            };
            let iy = rect[1] + (header_h - isize) * 0.5;
            list.push_icon([tx, iy, isize, isize], uv, [1.0, 1.0, 1.0, 1.0]);
            tx += isize + 8.0;
        }
        let ts = self.text_scale(font, 1.05);
        let [_, th] = font.measure(cfg.title, ts);
        let ty = rect[1] + (header_h - th) * 0.5;
        list.push_text_shadow(
            font,
            cfg.title,
            [tx, ty],
            ts,
            theme.header_text,
            theme.shadow,
            None,
        );

        // Optional right close button
        let mut closed = false;
        if cfg.closable {
            let btn_size = header_h - 8.0;
            let close_rect = [
                rect[0] + rect[2] - btn_size - 4.0,
                rect[1] + 4.0,
                btn_size,
                btn_size,
            ];
            let hovered = self.interactive && self.is_hovered(close_rect);
            if hovered {
                list.push_rect(close_rect, theme.close_hover);
            }
            let x_scale = self.text_scale(font, 0.95);
            let [xw, xh] = font.measure("X", x_scale);
            list.push_text_shadow(
                font,
                "X",
                [
                    close_rect[0] + (close_rect[2] - xw) * 0.5,
                    close_rect[1] + (close_rect[3] - xh) * 0.5,
                ],
                x_scale,
                theme.header_text,
                theme.shadow,
                None,
            );
            if hovered && self.mouse_clicked {
                closed = true;
            }
        }

        // Crisp themed outer border
        list.push_rect_outline(rect, theme.border_px, theme.panel_border);

        WindowFrame {
            rect,
            body: [
                rect[0] + 1.0,
                rect[1] + header_h,
                (rect[2] - 2.0).max(0.0),
                (rect[3] - header_h - 1.0).max(0.0),
            ],
            closed,
        }
    }

    /// Draws an opaque recessed inner well with a subtle 1px border.
    pub fn well(&self, list: &mut UiDrawList, rect: [f32; 4]) {
        list.push_rect(rect, self.theme.well_bg);
        list.push_rect_outline(rect, 1.0, self.theme.well_border);
    }

    /// Draws a horizontal 1px themed divider.
    pub fn divider_h(&self, list: &mut UiDrawList, x: f32, y: f32, w: f32) {
        list.push_rect([x, y, w, 1.0], self.theme.divider);
    }

    /// Draws a vertical 1px themed divider.
    pub fn divider_v(&self, list: &mut UiDrawList, x: f32, y: f32, h: f32) {
        list.push_rect([x, y, 1.0, h], self.theme.divider);
    }

    /// Draws a section heading with a warm diamond accent marker (`◆ Title`).
    pub fn section_heading(
        &self,
        list: &mut UiDrawList,
        font: &FontData,
        pos: [f32; 2],
        title: &str,
    ) {
        let ts = self.text_scale(font, 0.95);
        let lh = font.line_height * ts;
        let dot = 5.0;
        list.push_rect(
            [pos[0], pos[1] + (lh - dot) * 0.5, dot, dot],
            self.theme.accent,
        );
        list.push_text(
            font,
            title,
            [pos[0] + dot + 6.0, pos[1]],
            ts,
            self.theme.text,
            None,
        );
    }

    /// Draws a tab bar with optional icons and active bottom underline indicator.
    /// Returns `true` when the selected tab changed.
    #[expect(
        clippy::too_many_arguments,
        reason = "explicit immediate-mode widget arguments"
    )]
    pub fn tab_strip(
        &mut self,
        list: &mut UiDrawList,
        font: &FontData,
        icons: &UiAtlas,
        _id: u64,
        rect: [f32; 4],
        tabs: &[TabItem<'_>],
        selected: &mut usize,
    ) -> bool {
        let theme = self.theme;
        list.push_rect(rect, theme.tab_bar_bg);
        list.push_rect(
            [rect[0], rect[1] + rect[3] - 1.0, rect[2], 1.0],
            theme.divider,
        );
        if tabs.is_empty() {
            return false;
        }
        let w = rect[2] / tabs.len() as f32;
        let ts = self.text_scale(font, 0.95);
        let mut changed = false;
        for (i, tab) in tabs.iter().enumerate() {
            let r = [rect[0] + i as f32 * w, rect[1], w, rect[3]];
            let active = i == *selected;
            let hovered = self.interactive && self.is_hovered(r);
            if active {
                list.push_rect([r[0], r[1], r[2], r[3] - 1.0], theme.tab_active_bg);
                list.push_rect([r[0], r[1] + r[3] - 2.0, r[2], 2.0], theme.tab_indicator);
            } else if hovered {
                list.push_rect([r[0], r[1], r[2], r[3] - 1.0], theme.tab_hover_bg);
            }
            if i > 0 {
                list.push_rect(
                    [r[0], r[1] + 6.0, 1.0, (r[3] - 12.0).max(0.0)],
                    theme.divider,
                );
            }
            let icon_uv = tab.icon.and_then(|name| icons.uv(name));
            let icon_sz = tab
                .icon
                .and_then(|name| icons.size(name))
                .map_or(0.0, |[iw, _]| (iw as f32).min(r[3] - 6.0));
            let [tw, th] = if tab.label.is_empty() {
                [0.0, 0.0]
            } else {
                font.measure(tab.label, ts)
            };
            let gap = if icon_uv.is_some() && !tab.label.is_empty() {
                6.0
            } else {
                0.0
            };
            let content_w = icon_sz + gap + tw;
            let mut cx = r[0] + (r[2] - content_w) * 0.5;
            if let Some(uv) = icon_uv {
                let tint = if active {
                    [1.0, 1.0, 1.0, 1.0]
                } else if hovered {
                    [0.85, 0.82, 0.78, 1.0]
                } else {
                    [0.55, 0.52, 0.50, 1.0]
                };
                list.push_icon(
                    [cx, r[1] + (r[3] - icon_sz) * 0.5, icon_sz, icon_sz],
                    uv,
                    tint,
                );
                cx += icon_sz + gap;
            }
            if !tab.label.is_empty() {
                let color = if active {
                    theme.header_text
                } else if hovered {
                    theme.text
                } else {
                    theme.text_muted
                };
                list.push_text(
                    font,
                    tab.label,
                    [cx, r[1] + (r[3] - th) * 0.5],
                    ts,
                    color,
                    None,
                );
            }
            if hovered && self.mouse_clicked && !active {
                *selected = i;
                changed = true;
            }
        }
        changed
    }

    /// Draws a themed opaque button. Set `primary = true` for accented actions.
    pub fn styled_button(
        &mut self,
        list: &mut UiDrawList,
        font: &FontData,
        id: u64,
        rect: [f32; 4],
        label: &str,
        primary: bool,
    ) -> bool {
        let theme = self.theme;
        self.focus_order.push(id);
        let hovered = self.interactive && self.is_hovered(rect);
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
        let bg = if is_active {
            theme.button_active
        } else if hovered {
            theme.button_hover
        } else {
            theme.button_bg
        };
        let border = if is_focused || primary {
            theme.accent
        } else if hovered {
            theme.slot_hover_border
        } else {
            theme.button_border
        };
        list.push_rect(rect, bg);
        list.push_rect_outline(rect, 1.0, border);
        let ts = self.text_scale(font, 0.95);
        let [tw, th] = font.measure(label, ts);
        let text_color = if primary {
            theme.header_text
        } else {
            theme.text
        };
        list.push_text(
            font,
            label,
            [
                rect[0] + (rect[2] - tw) * 0.5,
                rect[1] + (rect[3] - th) * 0.5,
            ],
            ts,
            text_color,
            None,
        );
        triggered
    }

    /// Draws a themed square checkbox with a label to its right; returns `true` when toggled.
    pub fn checkbox(
        &mut self,
        list: &mut UiDrawList,
        font: &FontData,
        id: u64,
        pos: [f32; 2],
        label: &str,
        checked: bool,
    ) -> bool {
        let theme = self.theme;
        self.focus_order.push(id);
        let box_sz = 16.0_f32;
        let ts = self.text_scale(font, 0.86);
        let [tw, th] = font.measure(label, ts);
        let hit_h = box_sz.max(th) + 4.0;
        let hit_w = box_sz + if label.is_empty() { 0.0 } else { 7.0 + tw };
        let hit_rect = [pos[0], pos[1], hit_w, hit_h];
        let hovered = self.interactive && self.is_hovered(hit_rect);
        if hovered && self.mouse_clicked {
            self.active_id = Some(id);
            self.focused_id = Some(id);
        }
        let is_active = self.active_id == Some(id);
        let is_focused = self.focused_id == Some(id);
        let mut toggled = false;
        if is_active && self.mouse_released {
            if hovered {
                toggled = true;
            }
            self.active_id = None;
        }
        if is_focused && (self.enter_pressed || self.space_pressed) {
            toggled = true;
        }

        let by = (pos[1] + (hit_h - box_sz) * 0.5).round();
        let box_rect = [pos[0].round(), by, box_sz, box_sz];
        let bg = if hovered {
            theme.slot_hover
        } else {
            theme.well_bg
        };
        let border = if checked || is_focused {
            theme.accent
        } else if hovered {
            theme.slot_hover_border
        } else {
            theme.button_border
        };
        list.push_rect(box_rect, bg);
        list.push_rect_outline(box_rect, 1.0, border);
        if checked {
            // Crisp pixel-art checkmark inside the 16x16 box.
            let bx = box_rect[0];
            let check_col = theme.text_gold;
            for &(dx, dy) in &[
                (3.0, 8.0),
                (4.0, 9.0),
                (5.0, 10.0),
                (6.0, 11.0),
                (7.0, 10.0),
                (8.0, 9.0),
                (9.0, 8.0),
                (10.0, 7.0),
                (11.0, 6.0),
                (12.0, 5.0),
            ] {
                list.push_rect([bx + dx, by + dy, 2.0, 2.0], check_col);
            }
        }
        if !label.is_empty() {
            let label_col = if checked || hovered {
                theme.header_text
            } else {
                theme.text
            };
            list.push_text(
                font,
                label,
                [pos[0] + box_sz + 7.0, pos[1] + (hit_h - th) * 0.5],
                ts,
                label_col,
                None,
            );
        }
        toggled
    }

    /// Draws a left-label / right-value stat row inside `rect`.
    pub fn stat_row(
        &self,
        list: &mut UiDrawList,
        font: &FontData,
        rect: [f32; 4],
        label: &str,
        value: &str,
        value_color: [f32; 4],
    ) {
        let ts = self.text_scale(font, 0.9);
        let [vw, vh] = font.measure(value, ts);
        let y = rect[1] + (rect[3] - vh) * 0.5;
        list.push_text(font, label, [rect[0], y], ts, self.theme.text_muted, None);
        list.push_text(
            font,
            value,
            [rect[0] + rect[2] - vw, y],
            ts,
            value_color,
            None,
        );
    }

    /// Draws a compact skill/progress row with optional icon, title, right-aligned
    /// percentage + colored rank subtitle, and a thin bar underneath.
    pub fn progress_row(
        &self,
        list: &mut UiDrawList,
        font: &FontData,
        icons: &UiAtlas,
        rect: [f32; 4],
        row: ProgressRow<'_>,
    ) {
        let theme = self.theme;
        let ts = self.text_scale(font, 0.9);
        let sub_s = self.text_scale(font, 0.8);
        let mut x = rect[0];
        let bar_h = 4.0;
        let content_h = (rect[3] - bar_h - 4.0).max(16.0);

        if let Some(icon_name) = row.icon
            && let Some(uv) = icons.uv(icon_name)
        {
            let isize = icons.size(icon_name).map_or(24.0, |[w, _]| w as f32);
            list.push_icon(
                [x, rect[1] + (content_h - isize) * 0.5, isize, isize],
                uv,
                [0.92, 0.90, 0.86, 1.0],
            );
            x += isize + 8.0;
        }
        let [_, th] = font.measure(row.title, ts);
        list.push_text(
            font,
            row.title,
            [x, rect[1] + (content_h - th) * 0.5],
            ts,
            theme.text,
            None,
        );
        if !row.top_right.is_empty() {
            let [rw, _] = font.measure(row.top_right, sub_s);
            list.push_text(
                font,
                row.top_right,
                [rect[0] + rect[2] - rw, rect[1]],
                sub_s,
                theme.text,
                None,
            );
        }
        if !row.sub_right.is_empty() {
            let [sw, sh] = font.measure(row.sub_right, sub_s);
            list.push_text(
                font,
                row.sub_right,
                [rect[0] + rect[2] - sw, rect[1] + (content_h - sh).max(0.0)],
                sub_s,
                row.sub_color,
                None,
            );
        }
        let bar_y = rect[1] + rect[3] - bar_h;
        list.push_rect([rect[0], bar_y, rect[2], bar_h], theme.bar_track);
        let fill_w = rect[2] * row.progress.clamp(0.0, 1.0);
        if fill_w > 0.0 {
            list.push_rect([rect[0], bar_y, fill_w, bar_h], row.bar_color);
        }
    }

    /// Draws a segmented N-pip ability bar (label above `total` equal pips, `filled` lit).
    pub fn segmented_bar(
        &self,
        list: &mut UiDrawList,
        font: &FontData,
        rect: [f32; 4],
        label: &str,
        filled: u32,
        total: u32,
    ) {
        let theme = self.theme;
        let ts = self.text_scale(font, 0.85);
        list.push_text(font, label, [rect[0], rect[1]], ts, theme.text_muted, None);
        let total = total.max(1);
        let pip_h = 5.0;
        let pip_y = rect[1] + rect[3] - pip_h;
        let gap = 5.0;
        let pip_w = (rect[2] - gap * (total - 1) as f32) / total as f32;
        for i in 0..total {
            let px = rect[0] + i as f32 * (pip_w + gap);
            let color = if i < filled {
                theme.bar_fill_alt
            } else {
                theme.bar_track
            };
            list.push_rect([px, pip_y, pip_w, pip_h], color);
        }
    }

    /// Draws an icon-based slot grid with empty silhouettes, bottom-right shadowed
    /// quantity badges (`count > 1`), drag-and-drop across grids, right-click use,
    /// and shift-click split.
    pub fn icon_slot_grid(
        &mut self,
        list: &mut UiDrawList,
        font: &FontData,
        icons: &UiAtlas,
        grid: u64,
        layout: IconGridLayout,
        slots: &[IconSlotView<'_>],
    ) -> Vec<SlotEvent> {
        let theme = self.theme;
        let IconGridLayout {
            origin,
            cols,
            cell,
            gap,
            icon_size,
        } = layout;
        let cols = cols.max(1);
        let mut events = Vec::new();
        let qty_scale = self.text_scale(font, 0.82);
        let hint_scale = self.text_scale(font, 0.72);
        let pointer_in_clip = list.current_clip().is_none_or(|c| self.is_hovered(c));

        for (i, view) in slots.iter().enumerate() {
            let (col, row) = (i % cols, i / cols);
            let rect = [
                origin[0] + col as f32 * (cell + gap),
                origin[1] + row as f32 * (cell + gap),
                cell,
                cell,
            ];
            let here = SlotRef { grid, slot: i };
            let hovered =
                !view.locked && self.interactive && pointer_in_clip && self.is_hovered(rect);
            let dragged_from_here = self.is_dragged_from(here);

            let bg = if view.locked {
                theme.slot_locked_bg
            } else if hovered {
                theme.slot_hover
            } else {
                theme.slot_bg
            };
            let (border, thickness) = if view.locked {
                (theme.well_border, 1.0)
            } else if view.highlight {
                (theme.slot_highlight_border, 1.5)
            } else if let Some(grade) = view.border_color {
                (grade, if hovered { 2.0 } else { 1.5 })
            } else if hovered {
                (theme.slot_hover_border, 1.0)
            } else {
                (theme.slot_border, 1.0)
            };

            list.push_rect(rect, bg);
            list.push_rect_outline(rect, thickness, border);

            if view.locked {
                // Subtle locked slot mark
                let cx = rect[0] + rect[2] * 0.5;
                let cy = rect[1] + rect[3] * 0.5;
                let mark = theme.well_border;
                list.push_rect([cx - 4.0, cy - 0.5, 8.0, 1.0], mark);
                list.push_rect([cx - 0.5, cy - 4.0, 1.0, 8.0], mark);
                continue;
            }

            let has_item = (!view.icon_layers.is_empty() || view.icon.is_some()) && view.count > 0;
            if has_item && !dragged_from_here {
                let ix = rect[0] + (cell - icon_size) * 0.5;
                let iy = rect[1] + (cell - icon_size) * 0.5;
                if !view.icon_layers.is_empty() {
                    for layer in view.icon_layers {
                        if let Some(uv) = icons.uv(layer.icon) {
                            list.push_icon([ix, iy, icon_size, icon_size], uv, layer.tint);
                        }
                    }
                } else if let Some(icon_name) = view.icon
                    && let Some(uv) = icons.uv(icon_name)
                {
                    list.push_icon([ix, iy, icon_size, icon_size], uv, [1.0, 1.0, 1.0, 1.0]);
                }
                if !view.pips.is_empty() {
                    let pip_sz = (cell * 0.13).clamp(5.0, 8.0).round();
                    let pip_gap = 2.0;
                    let py = rect[1] + 4.0;
                    let mut px = rect[0] + 4.0;
                    let pip_frame = srgb_rgb(16, 14, 18);
                    for &pip_col in view.pips {
                        if px + pip_sz > rect[0] + cell - 3.0 {
                            break;
                        }
                        list.push_rect([px - 1.0, py - 1.0, pip_sz + 2.0, pip_sz + 2.0], pip_frame);
                        list.push_rect([px, py, pip_sz, pip_sz], pip_col);
                        px += pip_sz + pip_gap;
                    }
                }
                if view.count > 1 {
                    let qty = view.count.to_string();
                    let [qw, qh] = font.measure(&qty, qty_scale);
                    let qx = rect[0] + cell - qw - 4.0;
                    let qy = rect[1] + cell - qh - 2.0;
                    list.push_text_shadow(
                        font,
                        &qty,
                        [qx, qy],
                        qty_scale,
                        theme.header_text,
                        theme.shadow,
                        None,
                    );
                }
            } else if let Some(sil) = view.placeholder_icon
                && let Some(uv) = icons.uv(sil)
            {
                let ix = rect[0] + (cell - icon_size) * 0.5;
                let iy = rect[1] + (cell - icon_size) * 0.5;
                list.push_icon([ix, iy, icon_size, icon_size], uv, [0.42, 0.39, 0.36, 0.55]);
            } else if !view.empty_hint.is_empty() {
                let [hw, hh] = font.measure(view.empty_hint, hint_scale);
                list.push_text(
                    font,
                    view.empty_hint,
                    [rect[0] + (cell - hw) * 0.5, rect[1] + (cell - hh) * 0.5],
                    hint_scale,
                    theme.text_muted,
                    None,
                );
            }

            if !hovered {
                continue;
            }
            events.push(SlotEvent::Hover(i));
            if self.right_clicked && has_item {
                events.push(SlotEvent::Use(i));
            }
            if self.mouse_clicked && has_item {
                if self.shift_held {
                    events.push(SlotEvent::Split(i));
                } else {
                    let drag_layers = if !view.icon_layers.is_empty() {
                        view.icon_layers
                            .iter()
                            .map(|l| (l.icon.to_owned(), l.tint))
                            .collect()
                    } else if let Some(name) = view.icon {
                        vec![(name.to_owned(), [1.0, 1.0, 1.0, 1.0])]
                    } else {
                        Vec::new()
                    };
                    self.start_icon_drag(here, drag_layers, view.count);
                }
            }
            if self.mouse_released {
                self.mark_drop_taken();
                if let Some(from) = self.take_drag_source() {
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

    /// Draws a trash/discard drop socket; dropping a dragged stack onto it returns `Some(from)`.
    pub fn trash_drop_slot(
        &mut self,
        list: &mut UiDrawList,
        icons: &UiAtlas,
        rect: [f32; 4],
        trash_icon: Option<&str>,
    ) -> Option<SlotRef> {
        let theme = self.theme;
        let hovered = self.interactive && self.is_hovered(rect);
        let dragging = self.is_dragging();
        let bg = if hovered && dragging {
            theme.close_hover
        } else if hovered {
            theme.slot_hover
        } else {
            srgb_rgb(84, 34, 32)
        };
        let border = if hovered && dragging {
            theme.text_bad
        } else {
            srgb_rgb(138, 60, 54)
        };
        list.push_rect(rect, bg);
        list.push_rect_outline(rect, 1.0, border);
        if let Some(name) = trash_icon
            && let Some(uv) = icons.uv(name)
        {
            let isize = icons
                .size(name)
                .map_or(24.0, |[w, _]| (w as f32).min(rect[2].min(rect[3]) - 8.0));
            list.push_icon(
                [
                    rect[0] + (rect[2] - isize) * 0.5,
                    rect[1] + (rect[3] - isize) * 0.5,
                    isize,
                    isize,
                ],
                uv,
                [1.0, 0.95, 0.92, 1.0],
            );
        }
        if hovered && self.mouse_released && dragging {
            self.mark_drop_taken();
            return self.take_drag_source();
        }
        None
    }

    /// Draws the floating dragged item icon at the pointer. Call after all windows.
    pub fn draw_icon_drag(
        &self,
        list: &mut UiDrawList,
        font: &FontData,
        icons: &UiAtlas,
        icon_size: f32,
    ) {
        let Some((layers, count)) = self.active_drag_visual() else {
            return;
        };
        let Some([x, y]) = self.cursor_pos else {
            return;
        };
        let theme = self.theme;
        let box_sz = icon_size + 6.0;
        let rect = [x - box_sz * 0.5, y - box_sz * 0.5, box_sz, box_sz];
        list.push_rect(
            [rect[0] + 2.0, rect[1] + 2.0, rect[2], rect[3]],
            theme.shadow,
        );
        list.push_rect(rect, theme.tooltip_bg);
        list.push_rect_outline(rect, 1.0, theme.slot_highlight_border);
        for (icon_name, tint) in layers {
            if let Some(uv) = icons.uv(icon_name) {
                list.push_icon(
                    [rect[0] + 3.0, rect[1] + 3.0, icon_size, icon_size],
                    uv,
                    *tint,
                );
            }
        }
        if count > 1 {
            let qs = self.text_scale(font, 0.8);
            let qty = count.to_string();
            let [qw, qh] = font.measure(&qty, qs);
            list.push_text_shadow(
                font,
                &qty,
                [rect[0] + rect[2] - qw - 3.0, rect[1] + rect[3] - qh - 2.0],
                qs,
                theme.header_text,
                theme.shadow,
                None,
            );
        }
    }

    /// Updates and returns the vertical scroll offset in pixels for a clipped scroll region.
    pub fn scroll_region(&mut self, id: u64, rect: [f32; 4], content_h: f32) -> f32 {
        let max_scroll = (content_h - rect[3]).max(0.0);
        let mut offset = self.scroll_px(id).clamp(0.0, max_scroll);
        if self.scroll_delta != 0.0 && self.interactive && self.is_hovered(rect) {
            offset = (offset - self.scroll_delta * 36.0).clamp(0.0, max_scroll);
            self.scroll_delta = 0.0;
        }
        self.set_scroll_px(id, offset);
        offset
    }

    /// Draws a subtle vertical scrollbar along the right edge of `rect` when `content_h > rect[3]`.
    pub fn draw_scrollbar(
        &self,
        list: &mut UiDrawList,
        rect: [f32; 4],
        scroll_y: f32,
        content_h: f32,
    ) {
        if content_h <= rect[3] + 1.0 {
            return;
        }
        let theme = self.theme;
        let bar_w = 5.0;
        let track = [
            rect[0] + rect[2] - bar_w - 2.0,
            rect[1] + 2.0,
            bar_w,
            rect[3] - 4.0,
        ];
        list.push_rect(track, theme.bar_track);
        let thumb_h = (track[3] * (rect[3] / content_h)).max(20.0).min(track[3]);
        let max_scroll = (content_h - rect[3]).max(1.0);
        let thumb_y = track[1] + (track[3] - thumb_h) * (scroll_y / max_scroll).clamp(0.0, 1.0);
        list.push_rect([track[0], thumb_y, bar_w, thumb_h], theme.panel_border);
    }

    /// Draws a rich, opaque item tooltip near the cursor, automatically kept on screen.
    pub fn item_tooltip(
        &self,
        list: &mut UiDrawList,
        font: &FontData,
        icons: &UiAtlas,
        tip: &ItemTooltip<'_>,
    ) {
        self.item_tooltip_pair(list, font, icons, tip, None);
    }

    /// Draws a primary item tooltip alongside an optional comparison card (e.g. currently
    /// equipped item or installed component), linked by a directional comparison chevron.
    pub fn item_tooltip_pair(
        &self,
        list: &mut UiDrawList,
        font: &FontData,
        icons: &UiAtlas,
        primary: &ItemTooltip<'_>,
        compared: Option<&ItemTooltip<'_>>,
    ) {
        let Some([cx, cy]) = self.cursor_pos else {
            return;
        };
        let (sw, sh) = (self.screen_size.0 as f32, self.screen_size.1 as f32);
        let gap = 12.0_f32;
        // On compact viewports, omit the side-by-side comparison card so the primary
        // tooltip stays legible instead of clipping past the viewport edge.
        let compared = compared.filter(|_| sw >= 420.0);

        let Some(comp) = compared else {
            let max_w = (sw - 12.0).max(160.0);
            let p_card = self.prepare_tooltip_card(font, icons, primary, max_w);
            let mut tx = cx + 16.0;
            if tx + p_card.w > sw - 6.0 {
                tx = (cx - p_card.w - 12.0).max(6.0);
            }
            let min_y = 6.0 + p_card.badge_h;
            let mut ty = (cy + 16.0).max(min_y);
            if ty + p_card.h > sh - 6.0 {
                ty = (sh - p_card.h - 6.0).max(min_y);
            }
            self.draw_prepared_tooltip(
                list,
                font,
                icons,
                primary,
                &p_card,
                [tx.round(), ty.round()],
            );
            return;
        };

        let pair_max_w = ((sw - gap - 12.0) * 0.5).max(160.0);
        let p_card = self.prepare_tooltip_card(font, icons, primary, pair_max_w);
        let c_card = self.prepare_tooltip_card(font, icons, comp, pair_max_w);
        let pair_w = p_card.w + gap + c_card.w;
        let max_h = p_card.h.max(c_card.h);
        let top_badge = p_card.badge_h.max(c_card.badge_h);
        let min_y = 6.0 + top_badge;
        let mut ty = (cy + 16.0).max(min_y);
        if ty + max_h > sh - 6.0 {
            ty = (sh - max_h - 6.0).max(min_y);
        }
        let ty = ty.round();

        // Place the hovered item closest to the cursor, with the equipped comparison beside it:
        // cursor on left -> [Hovered] « [Equipped]; cursor on right -> [Equipped] » [Hovered].
        let (px, comp_x, point_left) = if cx + 16.0 + pair_w <= sw - 6.0 {
            let px = cx + 16.0;
            (px, px + p_card.w + gap, true)
        } else if cx - 14.0 - pair_w >= 6.0 {
            let px = cx - 14.0 - p_card.w;
            (px, px - gap - c_card.w, false)
        } else if cx <= sw * 0.5 {
            let px = (sw - 6.0 - pair_w).max(6.0);
            (px, px + p_card.w + gap, true)
        } else {
            let comp_x = 6.0_f32;
            (comp_x + c_card.w + gap, comp_x, false)
        };

        self.draw_prepared_tooltip(list, font, icons, comp, &c_card, [comp_x.round(), ty]);
        self.draw_prepared_tooltip(list, font, icons, primary, &p_card, [px.round(), ty]);

        let seam_x = if point_left {
            px.round() + p_card.w + gap * 0.5
        } else {
            comp_x.round() + c_card.w + gap * 0.5
        };
        let seam_y = ty + (p_card.h.min(c_card.h) * 0.5).clamp(44.0, 140.0);
        draw_compare_chevron(
            list,
            seam_x,
            seam_y,
            point_left,
            self.theme.header_text,
            self.theme.shadow,
        );
    }

    fn prepare_tooltip_card<'a>(
        &self,
        font: &FontData,
        icons: &UiAtlas,
        tip: &ItemTooltip<'a>,
        max_w: f32,
    ) -> PreparedTooltip<'a> {
        let pad = 12.0;
        let base_w = if tip.sockets.is_empty() && tip.stat_deltas.iter().all(Option::is_none) {
            304.0_f32
        } else {
            336.0_f32
        };
        let w = base_w.min(max_w);
        let inner_w = w - 2.0 * pad;
        let title_s = self.text_scale(font, 1.02);
        let body_s = self.text_scale(font, 0.88);
        let hint_s = self.text_scale(font, 0.78);
        let badge_h = if tip.header_badge.is_some() {
            22.0
        } else {
            0.0
        };

        let has_layers = !tip.icon_layers.is_empty()
            && tip.icon_layers.iter().any(|l| icons.uv(l.icon).is_some());
        let icon_uv = if has_layers {
            None
        } else {
            tip.icon.and_then(|n| icons.uv(n))
        };
        let has_icon = has_layers || icon_uv.is_some();
        let icon_sz: f32 = if has_icon { 32.0 } else { 0.0 };
        let header_text_w = if has_icon {
            (inner_w - (icon_sz + 12.0)).max(64.0)
        } else {
            inner_w
        };
        let title_layout = font.layout(tip.title, title_s, Some(header_text_w));
        let sub_layout = if tip.subtitle.is_empty() {
            None
        } else {
            Some(font.layout(tip.subtitle, hint_s, Some(header_text_w)))
        };
        let header_text_h =
            title_layout.height + sub_layout.as_ref().map_or(0.0, |s| 2.0 + s.height);
        let header_h = (icon_sz + 4.0).max(header_text_h);
        let desc_layout = if tip.description.is_empty() {
            None
        } else {
            Some(font.layout(tip.description, body_s, Some(inner_w)))
        };

        let line_h = font.line_height * body_s;
        let slot_col_w = tip
            .sockets
            .iter()
            .map(|s| font.measure(s.slot, body_s)[0])
            .fold(0.0_f32, f32::max)
            .min(inner_w * 0.28)
            + if tip.sockets.is_empty() { 0.0 } else { 10.0 };
        let mut socket_layouts: Vec<SocketLayout<'a>> = Vec::with_capacity(tip.sockets.len());
        let mut sockets_h = 0.0_f32;
        for sock in tip.sockets {
            let pip_sz = 6.0_f32;
            let pip_x = slot_col_w;
            let name_x = pip_x + pip_sz + 6.0;
            let (pill_w, pill_h, grade_w, grade_h) = if sock.grade.is_empty() {
                (0.0, 0.0, 0.0, 0.0)
            } else {
                let [gw, gh] = font.measure(sock.grade, hint_s);
                let pw = (gw + 10.0).min((inner_w - name_x) * 0.55);
                let ph = (gh + 4.0).max(line_h - 1.0);
                (pw, ph, gw, gh)
            };
            let name_w =
                (inner_w - name_x - if pill_w > 0.0 { pill_w + 6.0 } else { 0.0 }).max(48.0);
            let name = font.layout(sock.name, body_s, Some(name_w));
            let top_h = line_h.max(pill_h).max(name.height);
            let delta_w = sock
                .delta
                .map_or(0.0, |d| measure_delta_badge(font, d, hint_s));
            let detail_avail =
                (inner_w - name_x - if delta_w > 0.0 { delta_w + 6.0 } else { 0.0 }).max(48.0);
            let detail = if sock.detail.is_empty() {
                None
            } else {
                Some(font.layout(sock.detail, hint_s, Some(detail_avail)))
            };
            let detail_y = top_h + 1.0;
            let sub_h = match (&detail, sock.delta) {
                (Some(d), _) => d.height.max(font.line_height * hint_s),
                (None, Some(_)) => font.line_height * hint_s,
                (None, None) => 0.0,
            };
            let height = if sub_h > 0.0 {
                detail_y + sub_h + 5.0
            } else {
                top_h + 4.0
            };
            sockets_h += height;
            socket_layouts.push(SocketLayout {
                slot: sock.slot,
                name,
                grade: sock.grade,
                pill_w,
                pill_h,
                grade_w,
                grade_h,
                detail,
                detail_y,
                delta: sock.delta,
                delta_w,
                pip_x,
                name_x,
                top_h,
                height,
                color: sock.color,
            });
        }

        let col_gap = 12.0;
        let mut stat_layouts: Vec<StatLayout<'a>> = Vec::with_capacity(tip.stats.len());
        let mut stats_h = 0.0_f32;
        for (idx, &(k, v)) in tip.stats.iter().enumerate() {
            let delta = tip.stat_deltas.get(idx).copied().flatten();
            let delta_w = delta.map_or(0.0, |d| measure_delta_badge(font, d, hint_s));
            let delta_gap = if delta_w > 0.0 { 6.0 } else { 0.0 };
            let [kw, kh] = font.measure(k, body_s);
            let [vw, _] = font.measure(v, body_s);
            let total_v = vw + delta_gap + delta_w;
            let layout = if kw + col_gap + total_v <= inner_w {
                let row_h = line_h.max(kh) + 3.0;
                StatLayout::Single {
                    key: k,
                    val: v,
                    val_x: inner_w - total_v,
                    delta,
                    delta_x: inner_w - delta_w,
                    height: row_h,
                }
            } else if kw <= inner_w * 0.36 {
                let val_x = kw + col_gap;
                let val_w = (inner_w - val_x).max(48.0);
                let val = font.layout(v, body_s, Some(val_w));
                let val_h = val.height;
                let delta_extra = if delta.is_some() {
                    font.line_height * hint_s + 2.0
                } else {
                    0.0
                };
                let row_h = kh.max(val_h + delta_extra) + 4.0;
                StatLayout::WrappedRight {
                    key: k,
                    val,
                    val_x,
                    delta,
                    delta_y: val_h + 1.0,
                    height: row_h,
                }
            } else {
                let key = font.layout(k, body_s, Some(inner_w));
                let val = font.layout(v, body_s, Some((inner_w - 8.0).max(48.0)));
                let val_y = key.height + 1.0;
                let val_h = val.height;
                let delta_extra = if delta.is_some() {
                    font.line_height * hint_s + 2.0
                } else {
                    0.0
                };
                let row_h = val_y + val_h + delta_extra + 4.0;
                StatLayout::Stacked {
                    key,
                    val,
                    val_y,
                    delta,
                    delta_y: val_y + val_h + 1.0,
                    height: row_h,
                }
            };
            stats_h += match &layout {
                StatLayout::Single { height, .. }
                | StatLayout::WrappedRight { height, .. }
                | StatLayout::Stacked { height, .. } => *height,
            };
            stat_layouts.push(layout);
        }

        let hint_layout = if tip.hint.is_empty() {
            None
        } else {
            Some(font.layout(tip.hint, hint_s, Some(inner_w)))
        };

        let mut h = pad + header_h + 8.0;
        if let Some(ref d) = desc_layout {
            h += 1.0 + 8.0 + d.height + 8.0;
        }
        if !socket_layouts.is_empty() {
            h += 1.0 + 7.0 + sockets_h + 3.0;
        }
        if !stat_layouts.is_empty() {
            h += 1.0 + 6.0 + stats_h + 4.0;
        }
        if let Some(ref hl) = hint_layout {
            h += 1.0 + 6.0 + hl.height;
        }
        h += pad;

        PreparedTooltip {
            w: w.round(),
            h: h.round(),
            pad,
            inner_w,
            badge_h,
            body_s,
            hint_s,
            line_h,
            has_layers,
            icon_uv,
            has_icon,
            icon_sz,
            header_h,
            title_layout,
            sub_layout,
            desc_layout,
            socket_layouts,
            stat_layouts,
            hint_layout,
        }
    }

    fn draw_prepared_tooltip(
        &self,
        list: &mut UiDrawList,
        font: &FontData,
        icons: &UiAtlas,
        tip: &ItemTooltip<'_>,
        card: &PreparedTooltip<'_>,
        origin: [f32; 2],
    ) {
        let theme = self.theme;
        let rect = [origin[0], origin[1], card.w, card.h];
        let border_col = tip.card_accent.map_or(theme.tooltip_border, |a| {
            blend_rgba(theme.tooltip_border, a, 0.68)
        });

        // Optional top banner tab (e.g. "Item Equipped" / "Currently Installed").
        if let Some(badge) = tip.header_badge {
            let [bw, bh] = font.measure(badge, card.hint_s);
            let tab_w = (bw + 26.0).clamp(116.0, (rect[2] - 24.0).max(80.0));
            let tab_h = card.badge_h;
            let tab_x = (rect[0] + (rect[2] - tab_w) * 0.5).round();
            let tab_y = rect[1] - tab_h + 1.0;
            let tab_rect = [tab_x, tab_y, tab_w.round(), tab_h];
            list.push_rect(
                [
                    tab_rect[0] + 2.0,
                    tab_rect[1] + 2.0,
                    tab_rect[2],
                    tab_rect[3],
                ],
                theme.shadow,
            );
            list.push_rect(tab_rect, srgb_rgb(20, 18, 22));
            list.push_rect([tab_rect[0], tab_rect[1], tab_rect[2], 1.0], border_col);
            list.push_rect([tab_rect[0], tab_rect[1], 1.0, tab_rect[3]], border_col);
            list.push_rect(
                [
                    tab_rect[0] + tab_rect[2] - 1.0,
                    tab_rect[1],
                    1.0,
                    tab_rect[3],
                ],
                border_col,
            );
            list.push_text(
                font,
                badge,
                [
                    tab_rect[0] + (tab_rect[2] - bw) * 0.5,
                    tab_rect[1] + (tab_rect[3] - bh) * 0.5,
                ],
                card.hint_s,
                theme.header_text,
                None,
            );
        }

        // Shadow, opaque card fill, optional subtle grade wash across header, and outer border.
        list.push_rect(
            [rect[0] + 3.0, rect[1] + 3.0, rect[2], rect[3]],
            theme.shadow,
        );
        list.push_rect(rect, theme.tooltip_bg);
        if let Some(accent) = tip.card_accent {
            let wash_h = (card.pad + card.header_h + 26.0)
                .min(rect[3] - 2.0)
                .max(0.0);
            let wash_top = blend_rgba(theme.tooltip_bg, accent, 0.22);
            list.push_gradient_v(
                [rect[0] + 1.0, rect[1] + 1.0, rect[2] - 2.0, wash_h],
                wash_top,
                theme.tooltip_bg,
            );
        }
        list.push_rect_outline(rect, 1.0, border_col);

        let mut y = rect[1] + card.pad;
        let mut hx = rect[0] + card.pad;
        let title_col = tip.title_color.unwrap_or(theme.text_gold);
        if card.has_icon {
            let ibox = [hx, y, card.icon_sz + 4.0, card.icon_sz + 4.0];
            list.push_rect(ibox, theme.slot_bg);
            list.push_rect_outline(ibox, 1.0, tip.title_color.unwrap_or(theme.slot_border));
            if card.has_layers {
                for layer in tip.icon_layers {
                    if let Some(uv) = icons.uv(layer.icon) {
                        list.push_icon(
                            [hx + 2.0, y + 2.0, card.icon_sz, card.icon_sz],
                            uv,
                            layer.tint,
                        );
                    }
                }
            } else if let Some(uv) = card.icon_uv {
                list.push_icon(
                    [hx + 2.0, y + 2.0, card.icon_sz, card.icon_sz],
                    uv,
                    [1.0; 4],
                );
            }
            hx += card.icon_sz + 12.0;
        }
        for g in &card.title_layout.glyphs {
            list.push_quad(
                [hx + g.rect[0], y + g.rect[1], g.rect[2], g.rect[3]],
                g.uv,
                title_col,
            );
        }
        if let Some(ref sub) = card.sub_layout {
            let sy = y + card.title_layout.height + 2.0;
            for g in &sub.glyphs {
                list.push_quad(
                    [hx + g.rect[0], sy + g.rect[1], g.rect[2], g.rect[3]],
                    g.uv,
                    theme.text_muted,
                );
            }
        }
        y += card.header_h + 8.0;

        if let Some(ref desc) = card.desc_layout {
            self.divider_h(list, rect[0] + card.pad, y, card.inner_w);
            y += 9.0;
            for g in &desc.glyphs {
                list.push_quad(
                    [
                        rect[0] + card.pad + g.rect[0],
                        y + g.rect[1],
                        g.rect[2],
                        g.rect[3],
                    ],
                    g.uv,
                    theme.text,
                );
            }
            y += desc.height + 8.0;
        }

        if !card.socket_layouts.is_empty() {
            self.divider_h(list, rect[0] + card.pad, y, card.inner_w);
            y += 8.0;
            let sx = rect[0] + card.pad;
            let pip_frame = srgb_rgb(16, 14, 18);
            let pill_bg = srgb_rgb(20, 18, 22);
            for row in &card.socket_layouts {
                let text_y = y + ((row.top_h - card.line_h) * 0.5).max(0.0);
                let name_y = y + ((row.top_h - row.name.height) * 0.5).max(0.0);
                list.push_text(
                    font,
                    row.slot,
                    [sx, text_y],
                    card.body_s,
                    theme.text_muted,
                    None,
                );
                let pip_y = y + ((row.top_h - 6.0) * 0.5).max(0.0);
                list.push_rect([sx + row.pip_x - 1.0, pip_y - 1.0, 8.0, 8.0], pip_frame);
                list.push_rect([sx + row.pip_x, pip_y, 6.0, 6.0], row.color);
                for g in &row.name.glyphs {
                    list.push_quad(
                        [
                            sx + row.name_x + g.rect[0],
                            name_y + g.rect[1],
                            g.rect[2],
                            g.rect[3],
                        ],
                        g.uv,
                        row.color,
                    );
                }
                if row.pill_w > 0.0 {
                    let pill_x = sx + card.inner_w - row.pill_w;
                    let pill_y = y + ((row.top_h - row.pill_h) * 0.5).max(0.0);
                    let pill_rect = [pill_x, pill_y, row.pill_w, row.pill_h];
                    list.push_rect(pill_rect, pill_bg);
                    list.push_rect_outline(pill_rect, 1.0, row.color);
                    let gx = pill_x + (row.pill_w - row.grade_w) * 0.5;
                    let gy = pill_y + (row.pill_h - row.grade_h) * 0.5;
                    list.push_text(font, row.grade, [gx, gy], card.hint_s, row.color, None);
                }
                if let Some(ref detail) = row.detail {
                    for g in &detail.glyphs {
                        list.push_quad(
                            [
                                sx + row.name_x + g.rect[0],
                                y + row.detail_y + g.rect[1],
                                g.rect[2],
                                g.rect[3],
                            ],
                            g.uv,
                            theme.text_muted,
                        );
                    }
                }
                if let Some(delta) = row.delta {
                    draw_delta_badge(
                        list,
                        font,
                        theme,
                        delta,
                        [sx + card.inner_w - row.delta_w, y + row.detail_y],
                        card.hint_s,
                    );
                }
                y += row.height;
            }
            y += 3.0;
        }

        if !card.stat_layouts.is_empty() {
            self.divider_h(list, rect[0] + card.pad, y, card.inner_w);
            y += 7.0;
            let sx = rect[0] + card.pad;
            let delta_y_off = ((card.line_h - font.line_height * card.hint_s) * 0.5).max(0.0);
            for row in &card.stat_layouts {
                match row {
                    StatLayout::Single {
                        key,
                        val,
                        val_x,
                        delta,
                        delta_x,
                        height,
                    } => {
                        list.push_text(font, key, [sx, y], card.body_s, theme.text_muted, None);
                        list.push_text(font, val, [sx + *val_x, y], card.body_s, theme.text, None);
                        if let Some(d) = *delta {
                            draw_delta_badge(
                                list,
                                font,
                                theme,
                                d,
                                [sx + *delta_x, y + delta_y_off],
                                card.hint_s,
                            );
                        }
                        y += *height;
                    }
                    StatLayout::WrappedRight {
                        key,
                        val,
                        val_x,
                        delta,
                        delta_y,
                        height,
                    } => {
                        list.push_text(font, key, [sx, y], card.body_s, theme.text_muted, None);
                        for g in &val.glyphs {
                            list.push_quad(
                                [sx + *val_x + g.rect[0], y + g.rect[1], g.rect[2], g.rect[3]],
                                g.uv,
                                theme.text,
                            );
                        }
                        if let Some(d) = *delta {
                            draw_delta_badge(
                                list,
                                font,
                                theme,
                                d,
                                [sx + *val_x, y + *delta_y],
                                card.hint_s,
                            );
                        }
                        y += *height;
                    }
                    StatLayout::Stacked {
                        key,
                        val,
                        val_y,
                        delta,
                        delta_y,
                        height,
                    } => {
                        for g in &key.glyphs {
                            list.push_quad(
                                [sx + g.rect[0], y + g.rect[1], g.rect[2], g.rect[3]],
                                g.uv,
                                theme.text_muted,
                            );
                        }
                        for g in &val.glyphs {
                            list.push_quad(
                                [
                                    sx + 8.0 + g.rect[0],
                                    y + *val_y + g.rect[1],
                                    g.rect[2],
                                    g.rect[3],
                                ],
                                g.uv,
                                theme.text,
                            );
                        }
                        if let Some(d) = *delta {
                            draw_delta_badge(
                                list,
                                font,
                                theme,
                                d,
                                [sx + 8.0, y + *delta_y],
                                card.hint_s,
                            );
                        }
                        y += *height;
                    }
                }
            }
            y += 4.0;
        }

        if let Some(ref hl) = card.hint_layout {
            self.divider_h(list, rect[0] + card.pad, y, card.inner_w);
            y += 7.0;
            for g in &hl.glyphs {
                list.push_quad(
                    [
                        rect[0] + card.pad + g.rect[0],
                        y + g.rect[1],
                        g.rect[2],
                        g.rect[3],
                    ],
                    g.uv,
                    theme.text_muted,
                );
            }
        }
    }
}

struct SocketLayout<'a> {
    slot: &'a str,
    name: oxel_asset::TextLayout,
    grade: &'a str,
    pill_w: f32,
    pill_h: f32,
    grade_w: f32,
    grade_h: f32,
    detail: Option<oxel_asset::TextLayout>,
    detail_y: f32,
    delta: Option<TooltipDelta<'a>>,
    delta_w: f32,
    pip_x: f32,
    name_x: f32,
    top_h: f32,
    height: f32,
    color: [f32; 4],
}

enum StatLayout<'a> {
    Single {
        key: &'a str,
        val: &'a str,
        val_x: f32,
        delta: Option<TooltipDelta<'a>>,
        delta_x: f32,
        height: f32,
    },
    WrappedRight {
        key: &'a str,
        val: oxel_asset::TextLayout,
        val_x: f32,
        delta: Option<TooltipDelta<'a>>,
        delta_y: f32,
        height: f32,
    },
    Stacked {
        key: oxel_asset::TextLayout,
        val: oxel_asset::TextLayout,
        val_y: f32,
        delta: Option<TooltipDelta<'a>>,
        delta_y: f32,
        height: f32,
    },
}

struct PreparedTooltip<'a> {
    w: f32,
    h: f32,
    pad: f32,
    inner_w: f32,
    badge_h: f32,
    body_s: f32,
    hint_s: f32,
    line_h: f32,
    has_layers: bool,
    icon_uv: Option<[f32; 4]>,
    has_icon: bool,
    icon_sz: f32,
    header_h: f32,
    title_layout: oxel_asset::TextLayout,
    sub_layout: Option<oxel_asset::TextLayout>,
    desc_layout: Option<oxel_asset::TextLayout>,
    socket_layouts: Vec<SocketLayout<'a>>,
    stat_layouts: Vec<StatLayout<'a>>,
    hint_layout: Option<oxel_asset::TextLayout>,
}

fn blend_rgba(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
        a[3] + (b[3] - a[3]) * t,
    ]
}

fn measure_delta_badge(font: &FontData, delta: TooltipDelta<'_>, scale: f32) -> f32 {
    let [open_w, _] = font.measure("(", scale);
    let [close_w, _] = font.measure(")", scale);
    let [txt_w, _] = font.measure(delta.text, scale);
    let arrow_w = match delta.kind {
        DeltaKind::Better | DeltaKind::Worse => 9.0,
        DeltaKind::Neutral => 0.0,
    };
    open_w + arrow_w + txt_w + close_w
}

fn draw_delta_badge(
    list: &mut UiDrawList,
    font: &FontData,
    theme: UiTheme,
    delta: TooltipDelta<'_>,
    pos: [f32; 2],
    scale: f32,
) {
    let col = match delta.kind {
        DeltaKind::Better => theme.text_good,
        DeltaKind::Worse => theme.text_bad,
        DeltaKind::Neutral => theme.text_muted,
    };
    let mut x = pos[0];
    let y = pos[1];
    let [open_w, lh] = font.measure("(", scale);
    list.push_text(font, "(", [x, y], scale, theme.text_muted, None);
    x += open_w;
    match delta.kind {
        DeltaKind::Better => {
            draw_delta_arrow(list, x + 1.0, y + lh * 0.5, true, col);
            x += 9.0;
        }
        DeltaKind::Worse => {
            draw_delta_arrow(list, x + 1.0, y + lh * 0.5, false, col);
            x += 9.0;
        }
        DeltaKind::Neutral => {}
    }
    let [txt_w, _] = font.measure(delta.text, scale);
    list.push_text(font, delta.text, [x, y], scale, col, None);
    x += txt_w;
    list.push_text(font, ")", [x, y], scale, theme.text_muted, None);
}

fn draw_delta_arrow(list: &mut UiDrawList, x: f32, cy: f32, up: bool, color: [f32; 4]) {
    // 7x4 crisp pixel-art triangle centered on cy.
    let top = (cy - 2.0).round();
    for row in 0..4 {
        let half = if up { row } else { 3 - row };
        let w = (half * 2 + 1) as f32;
        let rx = (x + (3 - half) as f32).round();
        list.push_rect([rx, top + row as f32, w, 1.0], color);
    }
}

fn draw_compare_chevron(
    list: &mut UiDrawList,
    cx: f32,
    cy: f32,
    point_left: bool,
    color: [f32; 4],
    shadow: [f32; 4],
) {
    let dir = if point_left { 1.0_f32 } else { -1.0_f32 };
    for offset in [-3.0_f32, 3.0_f32] {
        let bx = cx + offset;
        for step in -7i32..=7 {
            let x = (bx + (step.abs() as f32) * dir - 3.5 * dir).round();
            let y = (cy + step as f32).round();
            list.push_rect([x + 1.0, y + 1.0, 2.0, 2.0], shadow);
            list.push_rect([x, y, 2.0, 2.0], color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::UiEvent;

    #[test]
    fn default_theme_panels_are_fully_opaque() {
        let t = UiTheme::default();
        assert_eq!(t.panel_bg[3], 1.0);
        assert_eq!(t.well_bg[3], 1.0);
        assert_eq!(t.tooltip_bg[3], 1.0);
        assert_eq!(t.slot_bg[3], 1.0);
    }

    #[test]
    fn menu_window_drags_clamps_and_closes() {
        let font = FontData::default_font();
        let icons = UiAtlas::empty();
        let mut ui = UiContext::new();
        ui.set_interactive(true);
        let cfg = WindowConfig {
            id: 100,
            title: "Inventory",
            icon: None,
            default_rect: [200.0, 100.0, 300.0, 200.0],
            draggable: true,
            closable: true,
        };

        // Frame 1: click header bar to begin drag.
        ui.on_cursor(250.0, 110.0);
        ui.on_event(&UiEvent::Primary(true));
        ui.begin_frame((800, 600), 1);
        let mut list = UiDrawList::new();
        let f1 = ui.begin_window(&mut list, &font, &icons, cfg);
        assert!(!f1.closed);
        assert_eq!(f1.rect, [200.0, 100.0, 300.0, 200.0]);
        assert!(ui.pointer_over_ui());
        ui.end_frame();

        // Frame 2: move mouse right by +50, down by +30.
        ui.on_cursor(300.0, 140.0);
        ui.begin_frame((800, 600), 1);
        let f2 = ui.begin_window(&mut list, &font, &icons, cfg);
        assert_eq!(f2.rect[0], 250.0);
        assert_eq!(f2.rect[1], 130.0);
        ui.end_frame();

        // Frame 3: release mouse, then click the close button in the moved header.
        ui.on_event(&UiEvent::Primary(false));
        ui.begin_frame((800, 600), 1);
        let _ = ui.begin_window(&mut list, &font, &icons, cfg);
        ui.end_frame();

        ui.on_cursor(250.0 + 300.0 - 10.0, 130.0 + 10.0);
        ui.on_event(&UiEvent::Primary(true));
        ui.begin_frame((800, 600), 1);
        let f4 = ui.begin_window(&mut list, &font, &icons, cfg);
        assert!(f4.closed);
        ui.end_frame();
    }

    #[test]
    fn icon_slot_grid_emits_right_click_use_and_cross_grid_move() {
        let font = FontData::default_font();
        let icons = UiAtlas::empty();
        let mut ui = UiContext::new();
        ui.set_interactive(true);
        let layout = IconGridLayout {
            origin: [10.0, 10.0],
            cols: 2,
            cell: 48.0,
            gap: 4.0,
            icon_size: 32.0,
        };
        let slots = [
            IconSlotView {
                icon: Some("sword"),
                icon_layers: &[],
                placeholder_icon: None,
                count: 1,
                empty_hint: "",
                highlight: false,
                locked: false,
                border_color: None,
                pips: &[],
            },
            IconSlotView::EMPTY,
        ];

        // Right-click slot 0 emits Use(0).
        ui.on_cursor(30.0, 30.0);
        ui.on_event(&UiEvent::Secondary);
        ui.begin_frame((800, 600), 1);
        let mut list = UiDrawList::new();
        let evs = ui.icon_slot_grid(&mut list, &font, &icons, 1, layout, &slots);
        ui.end_frame();
        assert!(evs.contains(&SlotEvent::Use(0)));

        // Drag slot 0 to slot 1 emits Move.
        ui.on_cursor(30.0, 30.0);
        ui.on_event(&UiEvent::Primary(true));
        ui.begin_frame((800, 600), 1);
        let _ = ui.icon_slot_grid(&mut list, &font, &icons, 1, layout, &slots);
        ui.end_frame();

        ui.on_cursor(80.0, 30.0);
        ui.on_event(&UiEvent::Primary(false));
        ui.begin_frame((800, 600), 1);
        let evs = ui.icon_slot_grid(&mut list, &font, &icons, 1, layout, &slots);
        ui.end_frame();
        assert!(evs.contains(&SlotEvent::Move {
            from: SlotRef { grid: 1, slot: 0 },
            to: SlotRef { grid: 1, slot: 1 },
        }));
    }

    #[test]
    fn icon_slot_grid_ignores_slots_outside_active_clip() {
        let font = FontData::default_font();
        let icons = UiAtlas::empty();
        let mut ui = UiContext::new();
        ui.set_interactive(true);
        // Slot 1 sits at y = 50..94, outside clip y = 0..46.
        ui.on_cursor(20.0, 70.0);
        ui.on_event(&UiEvent::Secondary);
        ui.begin_frame((400, 400), 1);
        let mut list = UiDrawList::new();
        list.push_clip([0.0, 0.0, 200.0, 46.0]);
        let slots = [
            IconSlotView {
                icon: Some("a"),
                count: 1,
                ..IconSlotView::EMPTY
            },
            IconSlotView {
                icon: Some("b"),
                count: 1,
                ..IconSlotView::EMPTY
            },
        ];
        let events = ui.icon_slot_grid(
            &mut list,
            &font,
            &icons,
            99,
            IconGridLayout {
                origin: [0.0, 0.0],
                cols: 1,
                cell: 44.0,
                gap: 6.0,
                icon_size: 32.0,
            },
            &slots,
        );
        list.pop_clip();
        ui.end_frame();
        assert!(
            events.is_empty(),
            "clipped-out slot must not fire hover or click events"
        );
    }

    #[test]
    fn item_tooltip_wraps_long_stat_values_within_frame() {
        let font = FontData::default_font();
        let icons = UiAtlas::empty();
        let mut ui = UiContext::new();
        ui.set_interactive(true);
        ui.on_cursor(100.0, 100.0);
        ui.begin_frame((1280, 720), 1);
        let mut list = UiDrawList::new();
        ui.item_tooltip(
            &mut list,
            &font,
            &icons,
            &ItemTooltip {
                header_badge: None,
                card_accent: None,
                icon: None,
                icon_layers: &[],
                title: "Test Item With Long Title",
                title_color: None,
                subtitle: "Tier 4 · Modular Device",
                description: "Short description.",
                sockets: &[
                    TooltipSocket {
                        slot: "Core",
                        name: "Very Long Wrapped Core Module Name",
                        grade: "Tier 4",
                        detail: "Output: Grade A",
                        color: srgb_rgb(232, 92, 92),
                        delta: Some(TooltipDelta {
                            text: "+2 tiers",
                            kind: DeltaKind::Better,
                        }),
                    },
                    TooltipSocket {
                        slot: "Frame",
                        name: "Reinforced Frame",
                        grade: "Tier 3",
                        detail: "1.50x cycle rate",
                        color: srgb_rgb(238, 198, 72),
                        delta: None,
                    },
                ],
                stats: &[
                    (
                        "Core",
                        "Very Long Socket Value That Must Wrap Inside Right Column",
                    ),
                    (
                        "Very Long Stat Label Name",
                        "Stacked Long Value That Wraps Cleanly Below The Label",
                    ),
                    ("Rating", "+230"),
                    ("Weight", "1.60 kg"),
                ],
                stat_deltas: &[
                    None,
                    None,
                    Some(TooltipDelta {
                        text: "+120",
                        kind: DeltaKind::Better,
                    }),
                    None,
                ],
                hint: "Drag modules here",
            },
        );
        ui.end_frame();
        // Quad 0 is the 3px drop shadow (vertices 0..4), Quad 1 is the tooltip frame (vertices 4..8).
        assert!(list.vertices.len() > 20);
        let frame_min_x = list.vertices[4].pos[0];
        let frame_min_y = list.vertices[4].pos[1];
        let frame_max_x = list.vertices[6].pos[0];
        let frame_max_y = list.vertices[6].pos[1];
        for v in list.vertices.iter().skip(8) {
            assert!(
                v.pos[0] >= frame_min_x - 0.5 && v.pos[0] <= frame_max_x + 0.5,
                "vertex {:?} overflowed tooltip horizontally ({frame_min_x}..{frame_max_x})",
                v.pos
            );
            assert!(
                v.pos[1] >= frame_min_y - 0.5 && v.pos[1] <= frame_max_y + 0.5,
                "vertex {:?} overflowed tooltip vertically ({frame_min_y}..{frame_max_y})",
                v.pos
            );
        }
    }

    #[test]
    fn item_tooltip_pair_stays_within_screen_on_wide_and_narrow_viewports() {
        let font = FontData::default_font();
        let icons = UiAtlas::empty();
        let primary = ItemTooltip {
            header_badge: None,
            card_accent: Some(srgb_rgb(232, 92, 92)),
            icon: None,
            icon_layers: &[],
            title: "Precision Core Module",
            title_color: Some(srgb_rgb(232, 92, 92)),
            subtitle: "Tier 4 · Component",
            description: "High-grade replacement module.",
            sockets: &[TooltipSocket {
                slot: "Core",
                name: "Precision Core",
                grade: "Tier 4",
                detail: "Max grade: Tier 4",
                color: srgb_rgb(232, 92, 92),
                delta: Some(TooltipDelta {
                    text: "+4 tiers",
                    kind: DeltaKind::Better,
                }),
            }],
            stats: &[("Rating", "+230"), ("Weight", "0.11 kg")],
            stat_deltas: &[
                Some(TooltipDelta {
                    text: "+220",
                    kind: DeltaKind::Better,
                }),
                None,
            ],
            hint: "Right-click to install",
        };
        let compared = ItemTooltip {
            header_badge: Some("Currently Installed"),
            card_accent: Some(srgb_rgb(174, 178, 186)),
            icon: None,
            icon_layers: &[],
            title: "Basic Core",
            title_color: Some(srgb_rgb(174, 178, 186)),
            subtitle: "Tier 0 · Device",
            description: "Installed core module.",
            sockets: &[TooltipSocket {
                slot: "Core",
                name: "Basic Core",
                grade: "Tier 0",
                detail: "Max grade: Tier 0",
                color: srgb_rgb(174, 178, 186),
                delta: None,
            }],
            stats: &[("Rating", "+10")],
            stat_deltas: &[],
            hint: "",
        };

        for (screen, cursors) in [
            ((1280_u32, 720_u32), [[40.0_f32, 20.0], [1220.0, 680.0]]),
            ((600, 720), [[40.0, 40.0], [560.0, 680.0]]),
            ((384, 720), [[20.0, 40.0], [360.0, 680.0]]),
        ] {
            for cursor in cursors {
                let mut ui = UiContext::new();
                ui.set_interactive(true);
                ui.on_cursor(cursor[0], cursor[1]);
                ui.begin_frame(screen, 1);
                let mut list = UiDrawList::new();
                ui.item_tooltip_pair(&mut list, &font, &icons, &primary, Some(&compared));
                ui.end_frame();
                assert!(list.vertices.len() > 20);
                for v in &list.vertices {
                    assert!(
                        v.pos[0] >= 0.0 && v.pos[0] <= screen.0 as f32,
                        "screen {screen:?} cursor {cursor:?}: vertex {:?} outside X bounds",
                        v.pos
                    );
                    assert!(
                        v.pos[1] >= 0.0 && v.pos[1] <= screen.1 as f32,
                        "screen {screen:?} cursor {cursor:?}: vertex {:?} outside Y bounds",
                        v.pos
                    );
                }
            }
        }
    }
}
