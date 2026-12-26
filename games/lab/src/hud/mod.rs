//! The instrument overlay is rendered after the scene. No UI value is fed
//! back into a body or surface except through an explicit input command.
mod board;
mod cable;
mod flight;
mod icons;
mod panels;
mod parameters;
use crate::{
    craft::{Card, FLEET, Shown},
    drive::{DETAIL, Desk, MODES, SPEEDS},
    field::Footing,
    game::Game,
    looks::LOOKS,
    maps::{MAPS, Map, Site},
    options::{MEDIA, TOOLS, TYRES, entry},
    stamp,
};
use egui::{
    Align2 as A, Color32 as Color, Context, FontData, FontDefinitions, FontFamily, FontId, Key,
    Painter, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
use icons::{Icon, icon};
use oxel_ground::{Diagnostics, Tool, TruckPose};
pub use parameters::Menu;

pub const INK: Color = Color::from_rgb(15, 22, 25);
pub const PAPER: Color = Color::from_rgb(247, 247, 241);
pub const DIM: Color = Color::from_rgb(178, 192, 196);
pub const AMBER: Color = Color::from_rgb(255, 185, 79);
const MUTED: Color = Color::from_rgb(50, 63, 68);
const LINE: Color = Color::from_rgb(67, 77, 80);
const MINT: Color = Color::from_rgb(139, 224, 193);
const DIALS: [Icon; 6] = [
    Icon::Drive,
    Icon::Dig,
    Icon::Soil,
    Icon::Water,
    Icon::Blast,
    Icon::Grade,
];

#[derive(PartialEq, Eq, Clone, Copy, Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Panel {
    Sites,
    Setup,
    Help,
    Telemetry,
    Tyres,
    Parameters,
}

pub struct Hud {
    pub panel: Option<Panel>,
    /// The one in the last picture.
    shown: Option<Panel>,
    dismissing: bool,
    /// The map whose places the player looks through.
    browsed: Option<&'static Map>,
    /// Seconds for which the world has been slower than time, one at most.
    late: f64,
    pub menu: Menu,
}
fn bounds(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}
pub fn text(p: &Painter, at: Pos2, align: A, s: impl ToString, size: f32, c: Color) {
    p.text(at, align, s.to_string(), FontId::proportional(size), c);
}
pub fn bold(p: &Painter, at: Pos2, align: A, s: impl ToString, size: f32, c: Color) {
    p.text(
        at,
        align,
        s.to_string(),
        FontId::new(size, FontFamily::Name("bold".into())),
        c,
    );
}
fn panel(ui: &Ui, rect: Rect, id: &str) {
    let p = ui.painter();
    p.rect_filled(
        rect.translate(vec2(0., 2.)),
        10,
        Color::from_black_alpha(39),
    );
    p.rect_filled(rect, 10, Color::from_rgba_unmultiplied(13, 21, 25, 231));
    p.rect_stroke(
        rect,
        10,
        Stroke::new(1., Color::from_white_alpha(38)),
        StrokeKind::Inside,
    );
    ui.interact(rect, ui.scope_id().with(id), Sense::CLICK | Sense::DRAG);
}
fn action(ui: &Ui, r: Rect, id: impl std::hash::Hash + std::fmt::Debug) -> Response {
    ui.interact(r, ui.scope_id().with(id), Sense::CLICK | Sense::DRAG)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}
/// A button with a word on it, `on` or off.
fn button(
    ui: &Ui,
    r: Rect,
    id: impl std::hash::Hash + std::fmt::Debug,
    caption: &str,
    on: bool,
) -> Response {
    let res = action(ui, r, id);
    let p = ui.painter();
    p.rect_filled(
        r,
        5,
        if on {
            AMBER
        } else if res.hovered() {
            LINE
        } else {
            MUTED
        },
    );
    bold(
        p,
        r.center(),
        A::CENTER_CENTER,
        caption,
        11.,
        if on { INK } else { PAPER },
    );
    res
}
fn chip(
    ui: &Ui,
    r: Rect,
    id: impl std::hash::Hash + std::fmt::Debug,
    caption: &str,
    on: bool,
) -> bool {
    button(ui, r, id, caption, on).clicked()
}
fn glyph(ui: &Ui, r: Rect, which: Icon, caption: &str, on: bool) -> bool {
    let res = action(ui, r, caption);
    let p = ui.painter();
    if on || res.hovered() {
        p.rect_filled(r, 6, if on { AMBER } else { MUTED });
    }
    icon(p, which, r.center(), 20., if on { INK } else { PAPER });
    let result = res.clicked();
    res.on_hover_text(caption);
    result
}
fn emblem(p: &Painter, map: &Map, center: Pos2) {
    p.rect_filled(
        Rect::from_center_size(center, Vec2::splat(36.)),
        7,
        map.colour,
    );
    icon(p, Icon::Ridge, center, 26., INK);
}
/// Degrees from north over east. The yaw of a camera counts from +Z towards +X, and on the
/// maps north is along -Z, see `oxel_ground::sky::Site`.
fn bearing(yaw: f64) -> f64 {
    (180. - yaw.to_degrees()).rem_euclid(360.)
}
fn heading(ui: &Ui, d: &Desk, x: f32, y: f32) {
    let p = ui.painter();
    let bearing = bearing(d.camera.yaw) as f32;
    let names = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
    let r = bounds(x - 140., y, 280., 39.);
    panel(ui, r, "heading");
    let center = r.center();
    let p = p.with_clip_rect(r.shrink(5.));
    let start = (bearing / 5.).floor() as i32;
    for i in start - 11..=start + 11 {
        let offset = (i as f32 * 5. - bearing) * 2.75;
        if offset.abs() < 38. || offset.abs() > 129. {
            continue;
        }
        let mark = center + vec2(offset, -1.);
        if i % 9 == 0 {
            bold(
                &p,
                mark,
                A::CENTER_CENTER,
                names[i.div_euclid(9).rem_euclid(8) as usize],
                12.,
                PAPER,
            );
        } else {
            let length = if i % 3 == 0 { 6. } else { 3. };
            p.line_segment(
                [mark - Vec2::Y * length, mark + Vec2::Y * length],
                Stroke::new(1., DIM),
            );
        }
    }
    bold(
        &p,
        center,
        A::CENTER_CENTER,
        format!(
            "{:03}° {}",
            bearing.round() as u32 % 360,
            names[(bearing / 45.).round() as usize % 8]
        ),
        14.,
        AMBER,
    );
}
impl Hud {
    pub fn new(ctx: &Context) -> Self {
        let mut fonts = FontDefinitions::default();
        for (name, family, ttf) in [
            (
                "medium",
                FontFamily::Proportional,
                include_bytes!("../../fonts/SurveySans-Medium.ttf").as_slice(),
            ),
            (
                "bold",
                FontFamily::Name("bold".into()),
                include_bytes!("../../fonts/SurveySans-Bold.ttf").as_slice(),
            ),
        ] {
            fonts
                .font_data
                .insert(name.into(), FontData::from_static(ttf).into());
            fonts
                .families
                .entry(family)
                .or_default()
                .insert(0, name.into());
        }
        ctx.set_fonts(fonts);
        ctx.set_visuals(egui::Visuals::dark());
        Self {
            panel: None,
            shown: None,
            dismissing: false,
            browsed: None,
            late: 0.,
            menu: Menu::default(),
        }
    }
    fn toggle(&mut self, next: Panel) {
        self.panel = if self.panel == Some(next) {
            None
        } else {
            Some(next)
        };
    }
    pub fn draw(&mut self, ui: &mut Ui, g: &mut Game, elapsed: Option<f64>) {
        let r = ui.max_rect();
        let world = ui.interact(r, ui.scope_id().with("terrain"), Sense::CLICK | Sense::DRAG);
        let d = &mut g.desk;
        let input = elapsed.is_some() && ui.ctx().current_pass_index() == 0;
        let menu = self.panel == Some(Panel::Parameters);
        if let Some(dt) = elapsed
            && input
        {
            let ctx = ui.ctx().clone();
            let writes = ctx.text_edit_focused();
            if ui.input(|i| i.modifiers.command && i.key_pressed(Key::F)) {
                self.panel = Some(Panel::Parameters);
                self.menu.seek();
                d.hud = true;
            }
            let mut reset = false;
            let mut reveal = false;
            let mut escape = false;
            ui.input(|i| {
                let list = &self.menu;
                let taken = |key, _: egui::Modifiers| menu && list.takes(key, writes);
                let mut pressed = vec![];
                d.keyboard(i, dt, taken, |key| pressed.push(key));
                for key in pressed {
                    reveal = true;
                    match key {
                        Key::Escape if menu => escape = true,
                        Key::Escape => {
                            self.panel = None;
                            reset = true;
                        }
                        Key::F1 => self.toggle(Panel::Help),
                        Key::Tab => self.toggle(Panel::Telemetry),
                        Key::F2 | Key::Backtick => self.toggle(Panel::Parameters),
                        _ => unreachable!(),
                    }
                }
            });
            if escape && !self.menu.back(&ctx) {
                self.panel = None;
            }
            if reset {
                d.brush.tool = Tool::Drive;
            }
            d.hud |= reveal;
        }
        let menu = self.panel == Some(Panel::Parameters) && d.hud;
        if menu && self.shown != self.panel {
            self.menu.show(d.craft.key);
        } else if !menu && d.tuning {
            self.menu.leave(ui.ctx());
        }
        d.tuning = menu;
        if d.hud && r.width() >= 400. && r.height() >= 230. {
            let diag = g.diagnostics;
            let width = r.width();
            let height = r.height();
            let margin = if height < 550. { 8. } else { 20. };
            let compact = width < 955. || height < 510.;
            // On a very wide screen they stay where one can read them without turning the head.
            let side = margin + 0.5 * (width - d.comfort.interface.spread as f32 * height).max(0.);
            // At laptop heights a full-height popup competes with the
            // instrument bars. Leave a clean side of the screen for driving.
            let popup_only = height < 485. && self.panel.is_some();
            if !popup_only {
                let p = ui.painter();
                let place = g.aloft.whereabouts(g.crafts[g.helm].at);
                let [name, route] =
                    place.unwrap_or_else(|| [d.map.label, d.site.label].map(str::to_owned));
                let w = if width < 575. { 173. } else { 225. };
                let header = bounds(side, margin, w, 57.);
                panel(ui, header, "project box");
                let link = action(ui, header, "project");
                if link.hovered() {
                    p.rect_filled(header.shrink(3.), 8, MUTED);
                }
                if link.clicked() {
                    self.toggle(Panel::Sites);
                }
                let left = header.left() + if w > 180. { 58. } else { 12. };
                if w > 180. {
                    emblem(p, d.map, header.left_center() + vec2(28., 0.));
                }
                bold(
                    p,
                    pos2(left, header.top() + 19.),
                    A::LEFT_CENTER,
                    name,
                    17.,
                    PAPER,
                );
                text(
                    p,
                    pos2(left, header.top() + 39.),
                    A::LEFT_CENTER,
                    route,
                    12.,
                    DIM,
                );
                icon(
                    p,
                    Icon::Down,
                    header.right_center() - vec2(19., 0.),
                    16.,
                    PAPER,
                );
                if !compact {
                    heading(ui, d, r.center().x, margin);
                }
                let slot = if width < 575. { 35. } else { 41. };
                let controls = bounds(width - side - slot * 6. - 10., margin, slot * 6. + 10., 47.);
                panel(ui, controls, "controls");
                let at =
                    |i: f32| bounds(controls.left() + 6. + slot * i, margin + 5., slot - 2., 37.);
                let paused = d.paused;
                if glyph(
                    ui,
                    at(0.),
                    if paused { Icon::Play } else { Icon::Pause },
                    if paused { "Resume  P" } else { "Pause  P" },
                    paused,
                ) {
                    d.paused = !paused;
                }
                if glyph(ui, at(1.), Icon::Reset, "Recover  R", false) {
                    d.rescue = true;
                }
                for (i, which, title, tab) in [
                    (2., Icon::Chart, "Telemetry  Tab", Panel::Telemetry),
                    (3., Icon::Setup, "Conditions and quality", Panel::Setup),
                    (4., Icon::Knob, "Parameters  F2", Panel::Parameters),
                    (5., Icon::Help, "Controls  F1", Panel::Help),
                ] {
                    if glyph(ui, at(i), which, title, self.panel == Some(tab)) {
                        self.toggle(tab);
                    }
                }
                if d.paused {
                    let button = bounds(
                        controls.left(),
                        controls.bottom() + 8.,
                        controls.width(),
                        29.,
                    );
                    if chip(ui, button, "tick", "Paused, one step with  .", true) {
                        d.single_step = true;
                    }
                }
                let percent = (100. * d.rate).round();
                // One hitch is no news. It has to last, and then to be over for good.
                self.late = match elapsed {
                    _ if d.paused => 0.,
                    Some(dt) if input && percent < if self.late >= 1. { 93. } else { 85. } => {
                        (self.late + dt).min(1.)
                    }
                    Some(_) if input => 0.,
                    _ => self.late,
                };
                let late = self.late >= 1.;
                // The board of an experiment says so itself.
                let slowed = d.pace > 0 && d.site.show.is_none();
                let mut y = if compact || width < 700. {
                    margin + 64.
                } else {
                    margin + 47.
                };
                if let Some(under) = g.footing {
                    Self::footing(ui, under, pos2(r.center().x, y));
                    y += 35.;
                }
                if d.leaves.is_some_and(|t| t.elapsed().as_secs_f32() > 0.3) {
                    let note = bounds(r.center().x - 190., y, 380., 29.);
                    panel(ui, note, "on the way");
                    let first = if d.map.key == "planet" {
                        ". The first visit takes minutes"
                    } else {
                        ""
                    };
                    let caption = format!("Making the ground of {}{first}", d.map.label);
                    bold(p, note.center(), A::CENTER_CENTER, caption, 12., AMBER);
                } else if (late || slowed) && !d.paused {
                    let note = bounds(r.center().x - 160., y, 320., 29.);
                    panel(ui, note, "slow motion");
                    let caption = if slowed {
                        let next = SPEEDS[(d.pace + 1) % SPEEDS.len()].1.to_lowercase();
                        let next = if next == "real" { "real time" } else { &next };
                        format!("Slow motion {}, M for {next}", SPEEDS[d.pace].1)
                    } else {
                        format!("Runs at {percent} % of real time. Less detail helps")
                    };
                    bold(p, note.center(), A::CENTER_CENTER, caption, 12., AMBER);
                }
                // What stands to the left of them.
                let here = &g.crafts[g.helm];
                let taken = side
                    + match () {
                        _ if compact => 0.,
                        _ if here.exhibit.is_some() => 372.,
                        _ if here.flight.is_some() => 396.,
                        _ => 208.,
                    };
                // Nobody digs from an orbit or in an experiment.
                let digs = here.exhibit.is_none() && !g.aloft.away();
                if !digs {
                    d.brush.tool = Tool::Drive;
                }
                let tools = Self::tools(ui, d, r, margin, compact, taken, digs);
                if d.brush.tool != Tool::Drive && (self.panel.is_none() || menu) {
                    Self::brush(ui, d, tools, [side, margin]);
                }
                if (self.panel.is_none() || menu) && d.brush.tool == Tool::Drive {
                    let y = tools.top() - if compact { 38. } else { 42. };
                    let fast = g.crafts[g.helm].speed() > 3.;
                    Self::invitation(ui, d, fast, pos2(tools.center().x, y));
                }
                let corner = if compact {
                    pos2(r.right() - 6., tools.top() - 5.)
                } else {
                    r.right_bottom() - vec2(margin, 2.)
                };
                Self::stamp(p, corner, elapsed.is_some());
                if width >= 620. {
                    let here = &g.crafts[g.helm];
                    if let Some(seen) = &here.exhibit {
                        // The panel of places needs the same corner.
                        if self.panel != Some(Panel::Sites) {
                            Self::board(ui, d, seen, side, height - margin, compact);
                        }
                    } else if let Some(dials) = &here.flight {
                        flight::dials(ui, dials, side, height - margin, compact);
                    } else if d.craft.is_pickup() {
                        self.dashboard(ui, d, diag, side, height - margin, compact);
                    } else {
                        Self::gauges(ui, here, side, height - margin, compact);
                    }
                }
                if let Some(line) = g.woods.as_ref().and_then(|w| w.line.as_ref())
                    && width >= 620.
                    && self.panel.is_none()
                    && digs
                {
                    let above = if compact {
                        tools.top() - 8.
                    } else {
                        height - margin - 81.
                    };
                    Self::cable(ui, line, width - side, above);
                }
                if !compact {
                    Self::camera(ui, d, width - side, height - margin);
                } else if width < 620. && d.brush.tool == Tool::Drive {
                    let small = bounds(side, tools.top() - 34., 130., 28.);
                    panel(ui, small, "speed");
                    bold(
                        p,
                        small.center(),
                        A::CENTER_CENTER,
                        format!(
                            "{:02.0} km/h     {}",
                            g.crafts[g.helm].speed() * 3.6,
                            if !d.craft.is_pickup() {
                                d.craft.label
                            } else if d.control.four_wheel_drive {
                                "4WD"
                            } else {
                                "2WD"
                            }
                        ),
                        12.,
                        PAPER,
                    );
                }
            }
            if let Some(tab) = self.panel {
                self.popover(ui, tab, d, diag, g.pose, [side, margin]);
            }
            if self.panel != Some(Panel::Sites) {
                self.browsed = None;
            }
            self.shown = self.panel;
        }
        if input {
            let primary = egui::PointerButton::Primary;
            let (focused, pressed, down) = ui.input(|i| {
                (
                    i.focused,
                    i.pointer.button_pressed(primary),
                    i.pointer.button_down(primary),
                )
            });
            if d.hud
                && self.panel.is_some()
                && pressed
                && (world.is_pointer_button_down_on() || world.clicked_by(primary))
            {
                // One turns something and watches what the craft does. So the menu stays.
                if menu {
                    self.menu.leave(ui.ctx());
                } else {
                    self.panel = None;
                    self.dismissing = true;
                }
            }
            d.pointer(ui, &world, self.dismissing || !focused);
            if !down || !focused {
                self.dismissing = false;
            }
        }
    }
    /// The kind of snow under the player, and what has become of it.
    fn footing(ui: &Ui, under: Footing, top: Pos2) {
        let p = ui.painter();
        let set = |s: String, family, size, colour| {
            p.layout_no_wrap(s, FontId::new(size, family), colour)
        };
        let mut lines = vec![set(
            under.name.to_owned(),
            FontFamily::Name("bold".into()),
            13.,
            AMBER,
        )];
        let mut say = |s: String| lines.push(set(s, FontFamily::Proportional, 12., PAPER));
        if under.depth > 0. {
            say(format!("{:.0} cm", 100. * under.depth));
            say(format!("{:.0} kg/m³", under.density));
            // Rounded first, since nobody reads a minus zero.
            say(format!("{} °C", under.celsius.round() as i32));
        }
        if let Some(track) = under.track {
            say(format!("under the wheels {track:.0} kg/m³"));
        }
        let wide = lines.iter().map(|l| l.size().x).sum::<f32>() + 16. * (lines.len() - 1) as f32;
        let r = Rect::from_min_size(top - vec2(0.5 * wide + 14., 0.), vec2(wide + 28., 29.));
        panel(ui, r, "footing");
        let mut left = r.left() + 14.;
        for line in lines {
            let size = line.size();
            p.galley(pos2(left, r.center().y - 0.5 * size.y), line, PAPER);
            left += size.x + 16.;
        }
    }
    /// The tools, to the right of `taken`. Only their place, if there is nothing to do with them.
    fn tools(
        ui: &Ui,
        d: &mut Desk,
        r: Rect,
        margin: f32,
        compact: bool,
        taken: f32,
        shown: bool,
    ) -> Rect {
        let reserved = if compact && r.width() >= 620. {
            216.
        } else {
            0.
        };
        let slot = if compact {
            ((r.width() - 2. * margin - 12. - reserved) / 6.).min(63.)
        } else {
            73.
        };
        let h = if compact { 58. } else { 73. };
        let bar = bounds(
            (r.center().x - slot * 3. - 6.)
                .max(margin + reserved)
                .max(taken + 8.),
            r.bottom() - h - margin,
            slot * 6. + 12.,
            h,
        );
        if !shown {
            return bar;
        }
        panel(ui, bar, "toolbox");
        let p = ui.painter();
        for (i, k) in TOOLS.iter().enumerate() {
            let item = bounds(
                bar.left() + 7. + i as f32 * slot,
                bar.top() + 6.,
                slot - 2.,
                h - 12.,
            );
            let response = action(ui, item, ("tool", i));
            if response.clicked() {
                d.brush.tool = k.value;
            }
            let current = d.brush.tool == k.value;
            if response.hovered() || current {
                p.rect_filled(item, 6, if current { AMBER } else { MUTED });
            }
            let col = if current { INK } else { PAPER };
            icon(
                p,
                DIALS[i],
                item.center() - vec2(0., 8.),
                if compact { 19. } else { 23. },
                col,
            );
            bold(
                p,
                item.center() + vec2(0., if compact { 12. } else { 15. }),
                A::CENTER_CENTER,
                k.label,
                12.,
                col,
            );
            if !compact {
                text(
                    p,
                    item.right_top() + vec2(-6., 4.),
                    A::RIGHT_TOP,
                    i + 1,
                    9.,
                    if current { INK } else { DIM },
                );
            }
        }
        bar
    }
    /// Which state of the game this is. A film says nothing of its age, or it would
    /// change with every showing.
    fn stamp(p: &Painter, corner: Pos2, live: bool) {
        let age = stamp::age();
        let said = if live {
            format!("{}, {}", stamp::VERSION, stamp::ago(age))
        } else {
            stamp::VERSION.to_owned()
        };
        let colour = if live && stamp::old(age) { AMBER } else { DIM };
        let line = p.layout_no_wrap(said, FontId::proportional(10.), colour);
        let r = A::RIGHT_BOTTOM.anchor_size(corner, line.size() + vec2(10., 2.));
        p.rect_filled(r, 4, Color::from_rgba_unmultiplied(13, 21, 25, 190));
        p.galley(r.min + vec2(5., 1.), line, colour);
    }
    /// What `E` does here: get out, or into what is near.
    /// Nobody asks for it at speed.
    fn invitation(ui: &Ui, d: &mut Desk, fast: bool, at: Pos2) {
        let caption = match d.near {
            _ if d.site.show.is_some() || d.sealed || fast => return,
            _ if !d.craft.is_person() => "Get out and walk".to_owned(),
            Some(card) => format!("Get into the {}", card.label.to_lowercase()),
            None => return,
        };
        let r = Rect::from_center_size(at, vec2(214., 32.));
        panel(ui, r, "invitation");
        let p = ui.painter();
        let link = action(ui, r, "get in");
        if link.hovered() {
            p.rect_filled(r.shrink(2.), 8, MUTED);
        }
        let key = Rect::from_center_size(r.left_center() + vec2(20., 0.), Vec2::splat(21.));
        p.rect_filled(key, 4, AMBER);
        bold(p, key.center(), A::CENTER_CENTER, "E", 12., INK);
        text(
            p,
            r.left_center() + vec2(41., 0.),
            A::LEFT_CENTER,
            caption,
            13.,
            PAPER,
        );
        if link.clicked() {
            d.key(Key::E, false);
        }
    }
    /// The dashboard of a craft without switches.
    fn gauges(ui: &Ui, craft: &Shown, x: f32, bottom: f32, compact: bool) {
        let h = if compact { 58. } else { 101. };
        let r = bounds(x, bottom - h, 208., h);
        panel(ui, r, "gauges");
        let p = ui.painter();
        let speed = (craft.speed() * 3.6).round() as i32;
        let (y, size) = if compact {
            (r.top() + 16., 14.)
        } else {
            (r.top() + 29., 36.)
        };
        let number = p.text(
            pos2(x + 14., y),
            A::LEFT_CENTER,
            format!("{speed:02}"),
            FontId::new(size, FontFamily::Name("bold".into())),
            PAPER,
        );
        text(
            p,
            pos2(number.right() + 7., y + 0.2 * size),
            A::LEFT_CENTER,
            "km/h",
            11.,
            DIM,
        );
        bold(
            p,
            pos2(r.right() - 14., y),
            A::RIGHT_CENTER,
            craft.title.unwrap_or(craft.card.label),
            13.,
            AMBER,
        );
        let font = |family, size| FontId::new(size, family);
        let columns: Vec<_> = (craft.gauges.iter().take(3))
            .map(|(name, value)| {
                let set = |s: &str, font, colour| p.layout_no_wrap(s.to_owned(), font, colour);
                if compact {
                    vec![(
                        set(value, font(FontFamily::Proportional, 12.), PAPER),
                        r.bottom() - 15.,
                    )]
                } else {
                    let bold = FontFamily::Name("bold".into());
                    vec![
                        (
                            set(name, font(FontFamily::Proportional, 11.), DIM),
                            r.top() + 64.,
                        ),
                        (set(value, font(bold, 13.), PAPER), r.top() + 82.),
                    ]
                }
            })
            .collect();
        // A place of its own for each, or all would move whenever a digit does.
        let mut left = x + 14.;
        for lines in columns {
            for (line, y) in lines {
                let top = y - 0.5 * line.size().y;
                p.galley(pos2(left, top), line, PAPER);
            }
            left += (r.width() - 22.) / 3.;
        }
    }
    fn dashboard(
        &mut self,
        ui: &Ui,
        d: &mut Desk,
        diag: Diagnostics,
        x: f32,
        bottom: f32,
        compact: bool,
    ) {
        let h = if compact { 58. } else { 101. };
        let r = bounds(x, bottom - h, 208., h);
        panel(ui, r, "drive");
        let p = ui.painter();
        let y = r.top();
        let speed = (diag.speed.abs() * 3.6).round() as i32;
        if compact {
            bold(
                p,
                pos2(x + 14., y + 16.),
                A::LEFT_CENTER,
                format!("{speed:02} km/h"),
                14.,
                PAPER,
            );
        } else {
            bold(
                p,
                pos2(x + 14., y + 29.),
                A::LEFT_CENTER,
                format!("{speed:02}"),
                36.,
                PAPER,
            );
            text(
                p,
                pos2(x + if speed < 100 { 71. } else { 93. }, y + 36.),
                A::LEFT_CENTER,
                "km/h",
                11.,
                DIM,
            );
        }
        let tyre = if compact {
            bounds(x + 108., y + 5., 92., 22.)
        } else {
            bounds(x + 108., y + 11., 92., 32.)
        };
        if chip(
            ui,
            tyre,
            "tyres",
            entry(TYRES, d.control.tyre).label,
            self.panel == Some(Panel::Tyres),
        ) {
            self.toggle(Panel::Tyres);
        }
        // Speed marks cover 0..120 km/h. The numeric speed remains unbounded.
        if !compact {
            for i in 0..36 {
                let r = bounds(x + 10. + i as f32 * 5.25, y + 54., 3.35, 5.);
                p.rect_filled(r, 1, if i * 120 < speed * 36 { AMBER } else { LINE });
            }
        }
        let b = |i: f32| {
            if compact {
                bounds(x + 9. + i * 64., y + 31., 61., 22.)
            } else {
                bounds(x + 9. + i * 64., y + 67., 61., 26.)
            }
        };
        let c = &d.control;
        for (i, caption, key, on, does) in [
            (
                0.,
                "4WD",
                Key::F,
                c.four_wheel_drive,
                "Drive the front wheels too",
            ),
            (1., "LOW", Key::L, c.low_gear, "Low range: slow and strong"),
            (
                2.,
                "LOCK",
                Key::X,
                c.diff_lock,
                "Lock the differentials, so that all wheels turn alike",
            ),
        ] {
            let b = b(i);
            let pressed = button(ui, b, caption, caption, on);
            if pressed.clicked() {
                d.key(key, false);
            }
            pressed.on_hover_text(format!("{does}     {}", key.name()));
            // The key in the corner, as on the tools.
            let ink = if on { INK } else { DIM };
            text(
                p,
                b.right_top() + vec2(-4., 2.),
                A::RIGHT_TOP,
                key.name(),
                8.,
                ink,
            );
        }
    }
    fn camera(ui: &Ui, d: &mut Desk, right: f32, bottom: f32) {
        let r = bounds(right - 195., bottom - 73., 195., 73.);
        panel(ui, r, "view");
        let p = ui.painter();
        let line = |offset: f32| bounds(r.left() + 4., r.top() + offset, r.width() - 8., 31.);
        let top = line(4.);
        let low = line(38.);
        let mode = if !d.camera.following {
            "Free camera"
        } else if d.own_eyes() {
            "First person"
        } else if d.camera.align {
            "Chase camera"
        } else {
            "Orbit camera"
        };
        if action(ui, top, "follow").clicked() {
            d.key(Key::C, false);
        }
        if action(ui, low, "mode").clicked() {
            d.key(Key::V, false);
        }
        icon(
            p,
            if d.camera.following {
                Icon::Camera
            } else {
                Icon::Back
            },
            top.left_center() + vec2(17., 0.),
            17.,
            MINT,
        );
        text(
            p,
            top.left_center() + vec2(33., 0.),
            A::LEFT_CENTER,
            mode,
            13.,
            PAPER,
        );
        text(
            p,
            low.left_center() + vec2(13., 0.),
            A::LEFT_CENTER,
            format!(
                "{}  /  {}",
                MODES[d.view as usize], DETAIL[d.quality as usize]
            ),
            12.,
            DIM,
        );
        for (b, s) in [(top, "C"), (low, "V")] {
            p.rect_filled(
                Rect::from_center_size(b.right_center() - vec2(18., 0.), Vec2::splat(21.)),
                4,
                MUTED,
            );
            bold(
                p,
                b.right_center() - vec2(18., 0.),
                A::CENTER_CENTER,
                s,
                11.,
                PAPER,
            );
        }
        p.line_segment(
            [
                r.left_center() + vec2(12., 0.),
                r.right_center() - vec2(12., 0.),
            ],
            Stroke::new(1., LINE),
        );
    }
}

#[cfg(test)]
mod tests;
