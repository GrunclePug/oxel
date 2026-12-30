//! The dashboard, the same one for everything that somebody rides in. What it shows is up to
//! what the craft says of itself: its engine, its switches, its gauges.
use super::*;
use crate::craft::{Dot, Engine, Switch};
use glam::{DQuat, DVec3};

pub(super) const WIDE: f32 = 244.;
const LOW: f32 = 208.;

/// The gear as it stands on the lever.
fn gear(of: i32) -> String {
    match of {
        0 => "N".into(),
        ..0 => "R".into(),
        n => n.to_string(),
    }
}
/// How far it leans to its right and how far its nose is up, rad.
pub(super) fn lean(turn: [f64; 4]) -> [f64; 2] {
    let turn = DQuat::from_array(turn);
    let (left, up, front) = (turn * DVec3::X, turn * DVec3::Y, turn * DVec3::Z);
    // Past the vertical it goes on, so that a roof reads 180 degrees.
    [left.y.atan2(up.y), front.y.clamp(-1., 1.).asin()]
}
/// The horizon as somebody in the craft sees it.
fn horizon(p: &Painter, middle: Pos2, radius: f32, [roll, pitch]: [f64; 2]) {
    p.circle_filled(middle, radius, Color::from_rgb(8, 13, 15));
    // Where it gets dangerous.
    let steep = roll.abs() > 0.5 || pitch.abs() > 0.6;
    let colour = if steep { AMBER } else { PAPER };
    let along = egui::Vec2::angled(-roll as f32);
    let down = (pitch as f32 * 1.6).clamp(-0.8, 0.8) * radius;
    // At a right angle to it on the screen, towards the ground.
    let below = vec2(-along.y, along.x);
    let across = below * down;
    let half = (radius * radius - down * down).sqrt();
    // The ground below it.
    let ground = (0..=20).map(|k| {
        let t = k as f32 / 20.;
        let from = (down / radius).asin();
        let angle = from + t * (std::f32::consts::PI - 2. * from);
        middle + along * (angle.cos() * radius) + below * (angle.sin() * radius)
    });
    p.add(egui::Shape::convex_polygon(
        ground.collect(),
        MUTED,
        Stroke::NONE,
    ));
    p.line_segment(
        [
            middle + across - along * half,
            middle + across + along * half,
        ],
        Stroke::new(1.5, colour),
    );
    // The craft itself.
    for side in [-1., 1.] {
        p.line_segment(
            [
                middle + vec2(side * 0.3 * radius, 0.),
                middle + vec2(side * 0.72 * radius, 0.),
            ],
            Stroke::new(2., AMBER),
        );
    }
    p.circle_filled(middle, 1.5, AMBER);
    p.circle_stroke(middle, radius, Stroke::new(1., LINE));
}
/// Turns of the engine up to what its controller allows.
fn revs(p: &Painter, r: Rect, engine: &Engine) {
    let share = (engine.turns / engine.limit.max(1.)).clamp(0., 1.) as f32;
    const MARKS: i32 = 30;
    let pitch = r.width() / MARKS as f32;
    for i in 0..MARKS {
        let mark = bounds(
            r.left() + i as f32 * pitch,
            r.top(),
            pitch - 1.9,
            r.height(),
        );
        let red = i >= MARKS - 4;
        let colour = match (share * MARKS as f32 > i as f32 + 0.5, red) {
            (true, true) => RED,
            (true, false) => AMBER,
            (false, true) => Color::from_rgb(84, 44, 38),
            (false, false) => LINE,
        };
        p.rect_filled(mark, 1, colour);
    }
}
fn rpm(engine: &Engine) -> String {
    if engine.stalled {
        return "stalled".into();
    }
    // The last digits only flicker.
    let turns = engine.turns * 30. / std::f64::consts::PI;
    format!("{:.0} rpm", (turns / 50.).round() * 50.)
}

impl Hud {
    /// The dashboard of something that somebody rides in.
    pub(super) fn dash(
        &mut self,
        ui: &Ui,
        d: &mut Desk,
        craft: &Shown,
        x: f32,
        bottom: f32,
        compact: bool,
    ) {
        let (w, h) = if compact { (LOW, 58.) } else { (WIDE, 101.) };
        let r = bounds(x, bottom - h, w, h);
        panel(ui, r, "drive");
        let p = ui.painter();
        let speed = (craft.speed() * 3.6).round() as i32;
        let (y, size) = if compact {
            (r.top() + 16., 14.)
        } else {
            (r.top() + 28., 36.)
        };
        // The last digit stays where it is. There is room for three.
        let end = x + 12. + 1.9 * size;
        bold(p, pos2(end, y), A::RIGHT_CENTER, speed, size, PAPER);
        let unit = end + 6.;
        text(
            p,
            pos2(unit, y + 0.2 * size),
            A::LEFT_CENTER,
            "km/h",
            11.,
            DIM,
        );

        let mut right = r.right() - 12.;
        if let Some(engine) = &craft.engine {
            if !compact {
                let radius = 17.;
                horizon(p, pos2(right - radius, y), radius, lean(craft.turn));
                right -= 2. * radius + 12.;
            }
            if let Some(now) = engine.gear {
                let size = if compact { 14. } else { 26. };
                let at = pos2(right - 0.35 * size, y);
                bold(p, at, A::CENTER_CENTER, gear(now), size, AMBER);
                right = at.x - 0.6 * size;
            }
            if let Some((short, full)) = craft.engine_note {
                if compact {
                    bold(p, pos2(right, y), A::RIGHT_CENTER, short, 11., AMBER);
                } else {
                    bold(
                        p,
                        pos2(x + 12., r.top() + 56.),
                        A::LEFT_CENTER,
                        full,
                        12.,
                        AMBER,
                    );
                }
            } else if compact {
                text(p, pos2(right, y), A::RIGHT_CENTER, rpm(engine), 11., DIM);
            } else {
                revs(p, bounds(x + 12., r.top() + 53., w - 86., 6.), engine);
                let at = pos2(r.right() - 12., r.top() + 56.);
                text(p, at, A::RIGHT_CENTER, rpm(engine), 11., PAPER);
            }
        } else {
            let name = craft.title.unwrap_or(craft.card.label);
            bold(p, pos2(right, y), A::RIGHT_CENTER, name, 13., AMBER);
        }
        let low = if compact {
            r.top() + 31.
        } else {
            r.top() + 67.
        };
        let row = bounds(x + 9., low, w - 18., if compact { 22. } else { 26. });
        if craft.card.switches.is_empty() {
            Self::gauges(p, craft, row, craft.engine.is_none() && !compact);
        } else {
            self.switches(ui, d, craft.card.switches, row);
        }
    }
    fn gauges(p: &Painter, craft: &Shown, row: Rect, tall: bool) {
        let wide = (row.width() - 5.) / craft.gauges.len().clamp(2, 3) as f32;
        // Each has a place of its own, or all would move whenever a digit does.
        for (i, (name, value)) in craft.gauges.iter().take(3).enumerate() {
            let left = row.left() + 5. + i as f32 * wide;
            let part = p.with_clip_rect(bounds(left, row.top() - 13., wide - 4., 45.));
            let (up, down) = if tall { (-5., 14.) } else { (5., 21.) };
            text(
                &part,
                pos2(left, row.top() + up),
                A::LEFT_CENTER,
                name,
                11.,
                DIM,
            );
            bold(
                &part,
                pos2(left, row.top() + down),
                A::LEFT_CENTER,
                value,
                13.,
                PAPER,
            );
        }
    }
    fn switches(&mut self, ui: &Ui, d: &mut Desk, all: &[Switch], row: Rect) {
        // The tyres have a name to show, and take what the others leave.
        let small = all.iter().filter(|s| **s != Switch::Tyres).count() as f32;
        let wide = if all.contains(&Switch::Tyres) {
            if row.height() < 25. { 38. } else { 45. }
        } else {
            (row.width() + 4.) / small - 4.
        };
        let mut left = row.left();
        for &switch in all {
            let c = &d.control;
            let key = switch.key();
            let (caption, on, does) = match switch {
                Switch::FourWheels => ("4WD", c.four_wheel_drive, "Drive all wheels"),
                Switch::LowRange => ("LOW", c.low_gear, "Low range: slow and strong"),
                Switch::Lock => (
                    "LOCK",
                    c.diff_lock,
                    "Lock the differentials, so that all wheels turn alike",
                ),
                Switch::Tyres => (
                    entry(TYRES, c.tyre).label,
                    self.panel == Some(Panel::Tyres),
                    "Other tyres",
                ),
            };
            let tyres = switch == Switch::Tyres;
            let wide = if tyres { row.right() - left } else { wide };
            let b = bounds(left, row.top(), wide, row.height());
            left += wide + 4.;
            // In a large panel its key is in the corner, as on the tools.
            let keyed = row.height() > 25.;
            let pressed = button(ui, b, switch, if keyed { "" } else { caption }, on);
            if pressed.clicked() && tyres {
                self.toggle(Panel::Tyres);
            } else if pressed.clicked() {
                d.key(key, false);
            }
            pressed.on_hover_text(format!("{does}     {}", key.name()));
            if keyed {
                let (p, ink) = (ui.painter(), if on { INK } else { PAPER });
                let at = b.center() - vec2(4., 0.);
                bold(p, at, A::CENTER_CENTER, caption, 11., ink);
                let (at, ink) = (b.right_top() + vec2(-3., 1.), if on { INK } else { DIM });
                text(p, at, A::RIGHT_TOP, key.name(), 8., ink);
            }
        }
    }
    pub(super) fn bench_width(craft: &Shown, compact: bool) -> f32 {
        let ring = match (craft.dots.is_empty(), compact) {
            (true, _) => 0.,
            (false, true) => 50.,
            (false, false) => 93.,
        };
        WIDE + ring
    }
    /// What a bench measures, and its bolts seen from the front.
    pub(super) fn bench(ui: &Ui, craft: &Shown, x: f32, bottom: f32, compact: bool) {
        let ring = !craft.dots.is_empty();
        let h = if compact { 58. } else { 101. };
        let w = Self::bench_width(craft, compact);
        let r = bounds(x, bottom - h, w, h);
        panel(ui, r, "bench");
        let p = ui.painter();
        let name = craft.title.unwrap_or(craft.card.label);
        let top = if compact { 14. } else { 22. };
        bold(p, r.min + vec2(14., top), A::LEFT_CENTER, name, 14., AMBER);
        let row = bounds(
            x + 9.,
            r.bottom() - if compact { 32. } else { 48. },
            WIDE - 18.,
            26.,
        );
        Self::gauges(p, craft, row, false);
        if ring {
            let radius = 0.5 * h - 12.;
            let middle = pos2(r.right() - 0.5 * h, r.center().y);
            p.circle_stroke(middle, radius, Stroke::new(1., LINE));
            for dot in &craft.dots {
                Self::dot(p, middle, radius, dot);
            }
        }
    }
    fn dot(p: &Painter, middle: Pos2, radius: f32, dot: &Dot) {
        let at = middle + vec2(dot.at[0], -dot.at[1]) * radius;
        let size = 0.18 * radius;
        p.circle_filled(at, size, LINE);
        // Fuller with its pull, and red when that is too much.
        let colour = if dot.fill > 1. { RED } else { MINT };
        p.circle_filled(at, size * dot.fill.clamp(0., 1.).sqrt(), colour);
        if dot.chosen {
            p.circle_stroke(at, size + 3., Stroke::new(1.5, AMBER));
        }
    }
    /// What each key does at a bench, where the tools are elsewhere.
    pub(super) fn hints(ui: &Ui, card: &Card, bar: Rect) {
        let [turn, next, puts] = card.stick;
        let all: Vec<_> = [(turn, "W S"), (next, "A D"), (puts, "Space")]
            .into_iter()
            .chain(card.help.iter().copied())
            .collect();
        panel(ui, bar, "keys");
        let columns = 2;
        let rows = all.len().div_ceil(columns);
        let wide = (bar.width() - 14.) / columns as f32;
        let high = (bar.height() - 10.) / rows as f32;
        for (i, (does, key)) in all.into_iter().enumerate() {
            let left = bar.left() + 9. + (i % columns) as f32 * wide;
            let y = bar.top() + 5. + ((i / columns) as f32 + 0.5) * high;
            let p = ui
                .painter()
                .with_clip_rect(bounds(left, y - 12., wide - 4., 24.));
            let line = p.layout_no_wrap(
                key.to_owned(),
                FontId::new(11., FontFamily::Name("bold".into())),
                INK,
            );
            let height = (high - 1.).min(18.);
            let cap = Rect::from_min_size(
                pos2(left, y - 0.5 * height),
                vec2(line.size().x + 10., height),
            );
            p.rect_filled(cap, 4, AMBER);
            p.galley(cap.center() - 0.5 * line.size(), line, INK);
            text(
                &p,
                pos2(cap.right() + 6., y),
                A::LEFT_CENTER,
                does,
                11.,
                PAPER,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    #[test]
    fn lean_to_the_right_and_a_raised_nose_count_up() {
        let of = |turn: DQuat| lean(turn.to_array());
        let yaw = DQuat::from_rotation_y(2.1);
        for angle in [-3., -1., 0., 0.4, 1.7, 3.] {
            // About the front, its left side goes down with a negative angle.
            let [roll, pitch] = of(yaw * DQuat::from_rotation_z(angle));
            assert!((roll - angle).abs() < 1e-9 && pitch.abs() < 1e-9, "{roll}");
        }
        let [roll, pitch] = of(yaw * DQuat::from_rotation_x(-0.3));
        assert!((pitch - 0.3).abs() < 1e-9 && roll.abs() < 1e-9, "{pitch}");
        // The left side up is a lean to the right.
        let turn = DQuat::from_rotation_z(0.3);
        assert!((turn * DVec3::X).y > 0. && of(turn)[0] > 0.);
    }
    /// The middle of the ground on the dial, seen from the middle of the dial.
    fn ground(lean: [f64; 2]) -> egui::Vec2 {
        let ctx = Context::default();
        let middle = pos2(100., 100.);
        let out = ctx.run_ui(egui::RawInput::default(), |ui| {
            horizon(ui.painter(), middle, 20., lean);
        });
        let found = out.shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Path(path) if path.fill == MUTED => {
                Some(path.visual_bounding_rect().center() - middle)
            }
            _ => None,
        });
        out.drop_without_applying_deltas();
        found.expect("ground")
    }
    #[test]
    fn the_ground_is_below_and_sinks_when_the_nose_goes_up() {
        let level = ground([0., 0.]);
        assert!(level.y > 5. && level.x.abs() < 0.1, "{level:?}");
        assert!(ground([0., 0.3]).y > level.y + 2.);
        assert!(ground([0., -0.3]).y < level.y - 2.);
        // Whoever leans to the right sees it come up there.
        assert!(ground([0.6, 0.]).x > 1.);
        for wild in [[PI, 1.5], [-2., -1.5], [0., 0.]] {
            assert!(ground(wild).is_finite());
        }
    }
    #[test]
    fn the_engine_reads_as_on_a_lever_and_a_dial() {
        assert_eq!([-1, 0, 4].map(gear), ["R", "N", "4"]);
        let mut engine = Engine {
            turns: 3021. * PI / 30.,
            limit: 600.,
            gear: None,
            stalled: false,
        };
        assert_eq!(rpm(&engine), "3000 rpm");
        engine.stalled = true;
        assert_eq!(rpm(&engine), "stalled");
    }
}
