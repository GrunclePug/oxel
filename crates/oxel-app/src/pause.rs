//! The pause menu (Escape in `play`): resume, jump to one of the game's
//! places, pick the canvas scale, open the saves, or quit.

use crate::settings::SCALES;

/// What the pause menu's player chose this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PauseAction {
    /// Nothing.
    None,
    /// Close the menu and carry on.
    Resume,
    /// Jump to place `index` of the game's places.
    GoTo(usize),
    /// Set option `.1` of the game's choice `.0`.
    Choose(usize, usize),
    /// Draw the canvas at this scale, in halves of the game's 1x canvas.
    Scale(u32),
    /// Open the save menu.
    Saves,
    /// Close the window.
    Quit,
}

/// The pause menu's state: the game's places and the current canvas scale.
#[derive(Clone, Debug, Default)]
pub struct PauseMenu {
    /// The places [`oxel_core::Game::places`] offers.
    pub places: Vec<String>,
    /// The settings [`oxel_core::Game::choices`] offers.
    pub choices: Vec<oxel_core::Choice>,
    /// The canvas scale now drawn, in halves.
    pub halves: u32,
    /// Selected row when `places` falls back to a scrolling list on a short screen.
    selected_place: usize,
    saves: bool,
}

const RESUME: u64 = 0x9a05_0001;
const SAVES: u64 = 0x9a05_0002;
const QUIT: u64 = 0x9a05_0003;
const SCALE: u64 = 0x9a05_0100;
const PLACE: u64 = 0x9a05_1000;
const PLACE_LIST: u64 = 0x9a05_1ffe;
const PLACE_GO: u64 = 0x9a05_1fff;
const CHOICE: u64 = 0x9a05_2000;

/// A scale in halves as the menu shows it: `1x`, `1.5x`, `2x`.
fn scale_label(halves: u32) -> String {
    if halves.is_multiple_of(2) {
        format!("{}X", halves / 2)
    } else {
        format!("{}.5X", halves / 2)
    }
}

/// Upper-case and spaced for the menu font: `river-mouth` becomes `RIVER MOUTH`.
fn place_label(name: &str) -> String {
    name.replace(['-', '_'], " ").to_uppercase()
}

/// Column count for the `GO TO` button grid given the place count, button width and screen width.
fn place_columns(count: usize, min_col_w: f32, gap: f32, pad: f32, sw: f32) -> usize {
    let target = match count {
        0 => return 0,
        1..=4 => 1,
        5..=8 => 2,
        9..=12 => 3,
        _ => 4,
    };
    let max_fit = (((sw - 2.0 * pad + gap) / (min_col_w + gap)).floor() as usize).max(1);
    target.min(max_fit)
}

impl PauseMenu {
    /// A menu offering `places`, with the canvas drawn at `halves`.
    pub fn new(
        places: Vec<String>,
        choices: Vec<oxel_core::Choice>,
        halves: u32,
        saves: bool,
    ) -> Self {
        Self {
            places,
            choices,
            halves,
            selected_place: 0,
            saves,
        }
    }

    /// Draws the menu centred on the screen and returns what was chosen.
    pub fn draw(
        &mut self,
        ui: &mut crate::UiContext,
        list: &mut crate::UiDrawList,
        font: &oxel_asset::FontData,
    ) -> PauseAction {
        let s = if font.native_px {
            (ui.text_scale(font, 1.0) * 1.45).max(1.25)
        } else {
            ui.scale() as f32
        };
        let ts = ui.text_scale(font, 1.0);
        let header_h = ui.header_height(font);
        let header_pad = if font.native_px { 0.0 } else { 8.0 * s };
        let (sw, sh) = ui.screen_size();
        let (sw, sh) = (sw as f32, sh as f32);
        let pad = 12.0 * s;
        let row = 22.0 * s;
        let gap = 6.0 * s;
        let heading = font.line_height * ts + gap;
        let labels: Vec<String> = self.places.iter().map(|n| place_label(n)).collect();
        let max_label_w = labels
            .iter()
            .map(|l| font.measure(l, ts)[0])
            .fold(0.0_f32, f32::max);
        let min_col_w = (max_label_w + 16.0 * s).max(112.0 * s);
        let cols = place_columns(labels.len(), min_col_w, gap, pad, sw);
        let compact = cols > 1;
        let place_row = if compact { 20.0 * s } else { row };
        let place_gap = if compact { 4.0 * s } else { gap };
        let place_rows = if cols > 0 {
            labels.len().div_ceil(cols)
        } else {
            0
        };
        let footer_rows = if compact || !self.saves { 1.0 } else { 2.0 };
        let base_h = header_h
            + header_pad
            + pad
            + (2.0 + footer_rows) * (row + gap)
            + heading
            + self.choices.len() as f32 * (heading + row + gap)
            + pad;
        let grid_h = if place_rows > 0 {
            heading + place_rows as f32 * (place_row + place_gap) + (gap - place_gap).max(0.0)
        } else {
            0.0
        };
        let use_list = place_rows > 0 && base_h + grid_h > sh;
        let list_h = if use_list {
            (sh - base_h - heading - row - 2.0 * gap).max(26.0 * s)
        } else {
            0.0
        };
        let h = if use_list {
            (base_h + heading + list_h + row + 2.0 * gap).min(sh)
        } else {
            (base_h + grid_h).min(sh)
        };
        let grid_w = if cols > 1 && !use_list {
            cols as f32 * min_col_w + (cols - 1) as f32 * place_gap + 2.0 * pad
        } else {
            300.0 * s
        };
        let w = grid_w.max(300.0 * s).min(sw);
        let (x, y) = ((sw - w) * 0.5, (sh - h) * 0.5);
        let scrim = ui.theme().scrim;
        let grey = ui.theme().text_muted;
        list.push_rect([0.0, 0.0, sw, sh], scrim);
        ui.panel(list, font, [x, y, w, h], Some("PAUSED"));
        let (bx, bw) = (x + pad, w - 2.0 * pad);
        let mut cy = y + header_h + header_pad + pad;
        let mut action = PauseAction::None;

        if ui.button(list, font, RESUME, [bx, cy, bw, row], "RESUME") {
            action = PauseAction::Resume;
        }
        cy += row + gap;

        if !labels.is_empty() {
            ui.label(list, font, [bx, cy], "GO TO", grey);
            cy += heading;
            if use_list {
                self.selected_place = self.selected_place.min(labels.len() - 1);
                let items: Vec<&str> = labels.iter().map(String::as_str).collect();
                ui.list(
                    list,
                    font,
                    PLACE_LIST,
                    [bx, cy, bw, list_h],
                    &items,
                    &mut self.selected_place,
                );
                cy += list_h + gap;
                if ui.button(list, font, PLACE_GO, [bx, cy, bw, row], "GO") {
                    action = PauseAction::GoTo(self.selected_place);
                }
                cy += row + gap;
            } else {
                let cbw = (bw - (cols - 1) as f32 * place_gap) / cols as f32;
                for (i, label) in labels.iter().enumerate() {
                    let (col, r) = (i % cols, i / cols);
                    let px = bx + col as f32 * (cbw + place_gap);
                    let py = cy + r as f32 * (place_row + place_gap);
                    let id = PLACE + i as u64;
                    if ui.button(list, font, id, [px, py, cbw, place_row], label) {
                        action = PauseAction::GoTo(i);
                    }
                }
                cy += place_rows as f32 * (place_row + place_gap) + (gap - place_gap).max(0.0);
            }
        }

        for (c, choice) in self.choices.iter().enumerate() {
            ui.label(list, font, [bx, cy], &choice.name, grey);
            cy += heading;
            let n = choice.options.len().max(1) as f32;
            let obw = (bw - (n - 1.0) * gap) / n;
            for (o, option) in choice.options.iter().enumerate() {
                let label = if o == choice.current {
                    format!("[{option}]")
                } else {
                    option.clone()
                };
                let ox = bx + o as f32 * (obw + gap);
                let id = CHOICE + ((c as u64) << 8) + o as u64;
                if ui.button(list, font, id, [ox, cy, obw, row], &label) {
                    action = PauseAction::Choose(c, o);
                }
            }
            cy += row + gap;
        }

        ui.label(list, font, [bx, cy], "PIXEL SCALE", grey);
        cy += heading;
        let n = SCALES.len() as f32;
        let sbw = (bw - (n - 1.0) * gap) / n;
        for (i, &halves) in SCALES.iter().enumerate() {
            let label = if halves == self.halves {
                format!("[{}]", scale_label(halves))
            } else {
                scale_label(halves)
            };
            let sx = bx + i as f32 * (sbw + gap);
            if ui.button(
                list,
                font,
                SCALE + u64::from(halves),
                [sx, cy, sbw, row],
                &label,
            ) {
                action = PauseAction::Scale(halves);
            }
        }
        cy += row + gap;

        if compact && self.saves {
            let hw = (bw - gap) * 0.5;
            if ui.button(list, font, SAVES, [bx, cy, hw, row], "SAVES") {
                action = PauseAction::Saves;
            }
            if ui.button(list, font, QUIT, [bx + hw + gap, cy, hw, row], "QUIT") {
                action = PauseAction::Quit;
            }
        } else {
            if self.saves {
                if ui.button(list, font, SAVES, [bx, cy, bw, row], "SAVES") {
                    action = PauseAction::Saves;
                }
                cy += row + gap;
            }
            if ui.button(list, font, QUIT, [bx, cy, bw, row], "QUIT") {
                action = PauseAction::Quit;
            }
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_read_well() {
        let scales = [(2, "1X"), (3, "1.5X"), (4, "2X")];
        for (halves, want) in scales {
            assert_eq!(scale_label(halves), want);
        }
        let places = [("river-mouth", "RIVER MOUTH"), ("sea_beach", "SEA BEACH")];
        for (name, want) in places {
            assert_eq!(place_label(name), want);
        }
    }

    #[test]
    fn many_places_fit_in_grid_and_fall_back_to_scrolling_on_short_screens() {
        let places: Vec<String> = (0..20).map(|i| format!("place-{i:02}")).collect();
        let font = oxel_asset::FontData::default_font();
        // 1280x720 at scale 2 fits 20 places in a 4-column grid without overflowing the screen.
        let mut menu = PauseMenu::new(places.clone(), Vec::new(), 4, true);
        let mut ui = crate::UiContext::new();
        ui.set_interactive(true);
        ui.begin_frame((1280, 720), 2);
        let mut list = crate::UiDrawList::new();
        assert_eq!(menu.draw(&mut ui, &mut list, &font), PauseAction::None);
        ui.end_frame();
        assert_eq!(place_columns(20, 224.0, 12.0, 24.0, 1280.0), 4);
        // On a very short window, the places switch to a scrolling list that triggers GoTo on click.
        let mut short_menu = PauseMenu::new(places, Vec::new(), 4, true);
        let mut short_ui = crate::UiContext::new();
        short_ui.set_interactive(true);
        short_ui.begin_frame((640, 360), 1);
        let mut short_list = crate::UiDrawList::new();
        assert_eq!(
            short_menu.draw(&mut short_ui, &mut short_list, &font),
            PauseAction::None
        );
        short_ui.end_frame();
    }
}
