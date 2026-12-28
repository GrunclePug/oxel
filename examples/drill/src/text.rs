//! Numbers and keys on top of the picture.
use crate::{
    game::Game,
    rock::{CUBE, N},
};
use egui::{Align2, Color32, Context, FontData, FontDefinitions, FontFamily, FontId, RichText};

/// The lab's font, for every size and kind of text.
pub fn fonts(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    let font = include_bytes!("../../../games/lab/fonts/SurveySans-Medium.ttf");
    fonts
        .font_data
        .insert("survey".into(), FontData::from_static(font).into());
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        fonts
            .families
            .entry(family)
            .or_default()
            .insert(0, "survey".into());
    }
    ctx.set_fonts(fonts);
}

fn distance(metres: f64) -> String {
    match metres.abs() {
        m if m < 1e4 => format!("{metres:.1} m"),
        m if m < 1e10 => format!("{:.1} km", metres / 1e3),
        m if m < 1e14 => format!("{:.1} million km", metres / 1e9),
        _ => format!("{:.2} light years", metres / 9.4607e15),
    }
}

pub fn show(ui: &mut egui::Ui, game: &Game) {
    let painter = ui.ctx().layer_painter(egui::LayerId::background());
    painter.text(
        ui.ctx().content_rect().center(),
        Align2::CENTER_CENTER,
        "+",
        FontId::monospace(22.),
        Color32::from_white_alpha(200),
    );
    egui::Area::new(egui::Id::unique("numbers"))
        .fixed_pos([14., 12.])
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(Color32::from_black_alpha(150))
                .corner_radius(6)
                .inner_margin(10)
                .show(ui, |ui| {
                    let row = |ui: &mut egui::Ui, name: &str, value: String| {
                        ui.label(RichText::new(name).color(Color32::GRAY));
                        ui.label(RichText::new(value).color(Color32::WHITE).monospace());
                        ui.end_row();
                    };
                    egui::Grid::new("rows").show(ui, |ui| {
                        let place = |k: usize| game.cube[k] as f64 * CUBE + game.at[k];
                        let away = libm::hypot(place(0), place(1));
                        row(ui, "From the start", distance(away));
                        row(ui, "Height", distance(place(2)));
                        row(ui, "Speed", format!("{:.0} m/s", game.speed));
                        let [usual, slowest] = game.picture_ms;
                        row(
                            ui,
                            "Picture",
                            format!("{usual:.1} ms, slowest {slowest:.1}"),
                        );
                        let finest = game.levels.around(game.cube).next().map_or_else(
                            || "nothing yet".into(),
                            |(l, _)| format!("{} m cells", 0.25 * f64::from(1 << l)),
                        );
                        row(ui, "Detail here", finest);
                        let cubes: usize = game.levels.stats().map(|s| s.cubes).sum();
                        let bytes: usize = game.levels.stats().map(|s| s.bytes).sum();
                        row(
                            ui,
                            "Chunks",
                            format!("{cubes}, {:.1} MB", bytes as f64 / 1e6),
                        );
                        let near = game.levels.stats().next().map_or(0., |s| s.build_ms);
                        row(ui, "Nearest box", format!("ready in {near:.1} ms"));
                        row(ui, "Drilled chunks", game.edits.len().to_string());
                        if let Some(save) = &game.save {
                            let state = save.failed.as_ref().map_or_else(
                                || {
                                    format!(
                                        "{:.1} MB, {} waiting",
                                        save.megabytes(),
                                        save.unsaved()
                                    )
                                },
                                |e| format!("failed: {e}"),
                            );
                            row(ui, "Saved", state);
                        }
                    });
                    if game.help {
                        ui.add_space(6.);
                        let drill =
                            format!("Left mouse  drill, {:.1} m wide (1 to 4)", 2. * game.radius);
                        let chunk = format!("B  show chunks ({N} cells wide)");
                        for line in [
                            "Click  take the mouse, Esc  let it go",
                            "WASD  fly, Space and Ctrl  up and down",
                            "Wheel  speed, Shift  ten times faster",
                            &drill,
                            &chunk,
                            "G  fly through rock",
                            "T  jump far away, R  back to the start",
                            "H  hide this",
                        ] {
                            ui.label(RichText::new(line).color(Color32::LIGHT_GRAY).small());
                        }
                    }
                });
        });
}
