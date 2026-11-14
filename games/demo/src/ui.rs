//! HUD elements, debug performance overlay and demo menu for `oxel-demo` (SPEC 5.10, 13).

use oxel_app::{DebugStats, UiContext, UiDrawList, UiState};
use oxel_core::Health;
use oxel_physics::Gaits;

use crate::Player;

/// Widget IDs of the menu.
const RESUME: u64 = 1001;
const LOCATIONS: u64 = 1002;
const CLOSE: u64 = 1003;

/// Places the menu lists; more than fit, so the list scrolls.
const PLACES: [&str; 7] = [
    "Lamplit Gallery",
    "Meadow Yard",
    "Lamps Hall",
    "Stair Landing",
    "North Arcade",
    "Well Court",
    "Gate House",
];

/// The debug overlay's figures: the runner's, plus the player's feet as the
/// position (in third person the camera is metres away from them).
pub fn debug_stats(state: &UiState<'_>) -> DebugStats {
    let mut debug = state.debug_stats();
    debug.player_pos = state
        .world
        .query::<&Player>()
        .iter()
        .next()
        .map(|p| p.walker.body.feet.to_array());
    debug
}

/// Immediate-mode UI callback registered with the runner.
pub fn draw_ui(state: &UiState<'_>, ui: &mut UiContext, list: &mut UiDrawList) {
    let font = state.font;
    let s = ui.scale() as f32;
    let (sw, sh) = (state.screen_size.0 as f32, state.screen_size.1 as f32);
    // A bar fits one line of text with a pixel of room above and below.
    let bar_h = (font.line_height + 2.0) * s;
    if let Some(story_state) = state.world.query::<&crate::story::State>().iter().next() {
        let story = crate::assets::story();
        let mut lines = Vec::new();
        if let Some(node) = story_state.dialogue.current(story) {
            lines.push(node.speaker.clone());
            lines.extend(node.lines.iter().cloned());
            // J selects the third response while the conversation is open.
            for (key, (_, choice)) in ["K", "L", "J"]
                .into_iter()
                .zip(story_state.dialogue.choices(story, &story_state.quests))
            {
                lines.push(format!("{key}: {}", choice.text));
            }
        }
        lines.extend(story_state.quests.journal.iter().cloned());
        for (i, line) in lines.iter().enumerate() {
            ui.label(
                list,
                font,
                [16.0 * s, sh - (lines.len() - i) as f32 * bar_h - 16.0 * s],
                line,
                [1.0; 4],
            );
        }
    }

    // 1. HUD bars (top left), from the player's own components.
    let mut players = state.world.query::<(&Player, Option<&Health>)>();
    let player = players.iter().next();
    let mut y = 16.0 * s;
    if let Some((_, Some(health))) = player {
        let fraction = (f64::from(health.current) / f64::from(health.max.max(1))) as f32;
        let label = format!("HP {}/{}", health.current, health.max);
        let rect = [16.0 * s, y, 180.0 * s, bar_h];
        ui.progress_bar_labeled(list, font, rect, fraction, [0.85, 0.20, 0.25, 0.95], &label);
        y += bar_h + 4.0 * s;
    }
    if let Some((p, _)) = player {
        let full = Gaits::default().stamina;
        let fraction = (p.walker.stamina / full).clamp(0.0, 1.0) as f32;
        let label = format!("STAMINA {:.0}%", fraction * 100.0);
        let rect = [16.0 * s, y, 180.0 * s, bar_h];
        ui.progress_bar_labeled(list, font, rect, fraction, [0.92, 0.72, 0.18, 0.95], &label);
    }

    // 2. HUD crosshair (screen centre)
    ui.crosshair(list, [sw * 0.5, sh * 0.5], 5.0, [1.0, 1.0, 1.0, 0.85]);

    // 3. Debug overlay (top right).
    let debug = debug_stats(state);
    let widest = oxel_app::ui::debug_lines(&debug)
        .iter()
        .map(|l| font.measure(l, s)[0])
        .fold(0.0, f32::max);
    let debug_w = widest + 12.0 * s;
    let debug_pos = [(sw - debug_w - 16.0 * s).max(16.0 * s), 16.0 * s];
    ui.debug_overlay(list, font, debug_pos, &debug);

    // 4. Interactive demo menu (Tab opens it, Escape closes it)
    if ui.is_interactive() {
        list.push_rect([0.0, 0.0, sw, sh], [0.0, 0.0, 0.0, 0.55]);

        let menu_w = 280.0 * s;
        let menu_h = 320.0 * s;
        let menu_x = ((sw - menu_w) * 0.5).floor();
        let menu_y = ((sh - menu_h) * 0.5).floor();
        ui.panel(
            list,
            font,
            [menu_x, menu_y, menu_w, menu_h],
            Some("DEMO MENU"),
        );

        let pad = 12.0 * s;
        let mut cur_y = menu_y + 36.0 * s;

        let resume = [menu_x + pad, cur_y, menu_w - pad * 2.0, 26.0 * s];
        if ui.button(list, font, RESUME, resume, "Resume") {
            ui.set_interactive(false);
        }
        cur_y += 34.0 * s;

        let label_color = [0.85, 0.90, 0.95, 1.0];
        ui.label(
            list,
            font,
            [menu_x + pad, cur_y],
            "SELECT LOCATION:",
            label_color,
        );
        cur_y += 18.0 * s;

        let places = [menu_x + pad, cur_y, menu_w - pad * 2.0, 80.0 * s];
        let mut selected = *ui.memory(LOCATIONS);
        if ui.list(list, font, LOCATIONS, places, &PLACES, &mut selected) {
            *ui.memory(LOCATIONS) = selected;
        }
        cur_y += 90.0 * s;

        let hint = [0.65, 0.70, 0.78, 1.0];
        ui.label(
            list,
            font,
            [menu_x + pad, cur_y],
            "TAB: next  ENTER: press",
            hint,
        );
        cur_y += 16.0 * s;
        ui.label(list, font, [menu_x + pad, cur_y], "ESC: close menu", hint);
        cur_y += 24.0 * s;

        let close = [menu_x + pad, cur_y, menu_w - pad * 2.0, 26.0 * s];
        if ui.button(list, font, CLOSE, close, "Close Menu") {
            ui.set_interactive(false);
        }
    }
}
