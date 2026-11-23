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
}

const RESUME: u64 = 0x9a05_0001;
const SAVES: u64 = 0x9a05_0002;
const QUIT: u64 = 0x9a05_0003;
const SCALE: u64 = 0x9a05_0100;
const PLACE: u64 = 0x9a05_1000;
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

impl PauseMenu {
    /// A menu offering `places`, with the canvas drawn at `halves`.
    pub fn new(places: Vec<String>, choices: Vec<oxel_core::Choice>, halves: u32) -> Self {
        Self {
            places,
            choices,
            halves,
        }
    }

    /// Draws the menu centred on the screen and returns what was chosen.
    pub fn draw(
        &mut self,
        ui: &mut crate::UiContext,
        list: &mut crate::UiDrawList,
        font: &oxel_asset::FontData,
    ) -> PauseAction {
        let s = ui.scale() as f32;
        let (sw, sh) = ui.screen_size();
        let (sw, sh) = (sw as f32, sh as f32);
        let pad = 12.0 * s;
        let row = 22.0 * s;
        let gap = 6.0 * s;
        let heading = font.line_height * s + gap;
        let place_rows = self.places.len() as f32;
        let mut h = 32.0 * s + pad + 4.0 * (row + gap) + heading + pad;
        if place_rows > 0.0 {
            h += heading + place_rows * (row + gap);
        }
        h += self.choices.len() as f32 * (heading + row + gap);
        let w = (300.0 * s).min(sw);
        let h = h.min(sh);
        let (x, y) = ((sw - w) * 0.5, (sh - h) * 0.5);
        list.push_rect([0.0, 0.0, sw, sh], [0.0, 0.0, 0.0, 0.55]);
        ui.panel(list, font, [x, y, w, h], Some("PAUSED"));
        let (bx, bw) = (x + pad, w - 2.0 * pad);
        let mut cy = y + 32.0 * s + pad;
        let mut action = PauseAction::None;
        let grey = [0.75, 0.78, 0.85, 1.0];

        if ui.button(list, font, RESUME, [bx, cy, bw, row], "RESUME") {
            action = PauseAction::Resume;
        }
        cy += row + gap;

        if !self.places.is_empty() {
            ui.label(list, font, [bx, cy], "GO TO", grey);
            cy += heading;
            for (i, name) in self.places.iter().enumerate() {
                let id = PLACE + i as u64;
                if ui.button(list, font, id, [bx, cy, bw, row], &place_label(name)) {
                    action = PauseAction::GoTo(i);
                }
                cy += row + gap;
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

        if ui.button(list, font, SAVES, [bx, cy, bw, row], "SAVES") {
            action = PauseAction::Saves;
        }
        cy += row + gap;
        if ui.button(list, font, QUIT, [bx, cy, bw, row], "QUIT") {
            action = PauseAction::Quit;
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
}
