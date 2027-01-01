use super::*;
use crate::{
    craft::Switch,
    pad,
    tuning::HOUR,
    weather::{self, PACES},
};
use egui::{Align, ScrollArea, UiBuilder, style::ScrollStyle};
use oxel_ground::systems::params::{Value, unit};

/// Whether somebody moves it.
fn slider(ui: &Ui, r: Rect, name: &str, x: &mut f64, lo: f64, hi: f64, unit: &str) -> bool {
    let says = |x: f64| {
        if unit == "%" {
            format!("{:.0}%", x * 100.)
        } else if hi > 10. {
            format!("{x:.0} {unit}")
        } else {
            format!("{x:.2} {unit}")
        }
    };
    dial(ui, r, name, x, [lo, hi], says)
}
/// A slider with words of its own for a value. Whether somebody moves it.
fn dial(
    ui: &Ui,
    r: Rect,
    name: &str,
    x: &mut f64,
    [lo, hi]: [f64; 2],
    says: impl Fn(f64) -> String,
) -> bool {
    let a = r.left() + if r.width() < 250. { 64. } else { 77. };
    let b = r.right() - if r.width() < 250. { 55. } else { 75. };
    let bar = bounds(a, r.center().y - 2., b - a, 4.);
    let response = ui
        .interact(
            bar.expand2(vec2(6., 10.)),
            ui.scope_id().with(name),
            Sense::CLICK | Sense::DRAG,
        )
        .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
    let primary = egui::PointerButton::Primary;
    let held = (response.dragged_by(primary)
        || response.clicked_by(primary)
        || (response.is_pointer_button_down_on() && ui.input(|i| i.pointer.button_down(primary))))
    .then(|| response.interact_pointer_pos())
    .flatten();
    if let Some(at) = held {
        *x = lo + (hi - lo) * ((at.x - a) / (b - a)).clamp(0., 1.) as f64;
    }
    let p = ui.painter();
    text(p, r.left_center(), A::LEFT_CENTER, name, 12., DIM);
    let right = a + (b - a) * ((*x - lo) / (hi - lo)).clamp(0., 1.) as f32;
    p.rect_filled(bar, 2, LINE);
    p.rect_filled(bounds(a, bar.top(), right - a, 4.), 2, AMBER);
    p.circle_filled(
        pos2(right, r.center().y),
        if response.hovered() { 6. } else { 5. },
        PAPER,
    );
    bold(p, r.right_center(), A::RIGHT_CENTER, says(*x), 12., PAPER);
    held.is_some()
}

/// Without the sign of a zero.
fn whole(x: f64) -> f64 {
    if x.abs() < 0.05 { 0. } else { x }
}
fn row(ui: &Ui, r: Rect, name: &str, caption: impl ToString) {
    text(
        ui.painter(),
        r.left_center(),
        A::LEFT_CENTER,
        name,
        12.,
        DIM,
    );
    bold(
        ui.painter(),
        r.right_center(),
        A::RIGHT_CENTER,
        caption,
        12.,
        PAPER,
    );
}
/// Room for a list that scrolls, with a bar in the look of the panels.
pub(super) fn list(ui: &mut Ui, view: Rect, name: &str) -> Ui {
    let mut ui = ui.new_child(UiBuilder::new().max_rect(view).id_salt(name));
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    ui.spacing_mut().scroll = ScrollStyle {
        bar_width: 5.,
        bar_inner_margin: 3.,
        ..ScrollStyle::solid()
    };
    ui
}
/// What each key does, those of the craft first.
fn controls(d: &Desk) -> Vec<(&'static str, &'static str)> {
    let craft = d.craft;
    let [throttle, steer, brake] = craft.stick;
    let mut all = vec![(throttle, "W S"), (steer, "A D"), (brake, "Space")];
    if d.shared && craft.key == "person" {
        all.extend(craft.help.iter().filter_map(|&(label, key)| match key {
            "F" => Some(("Take hold of a bike or board", key)),
            "T" => Some(("Cut a held board in two", key)),
            "G" => None,
            _ => Some((label, key)),
        }));
    } else {
        all.extend(craft.help);
    }
    // Those that its own lines do not name.
    let named = |key: Key| {
        let mut keys = craft.help.iter().flat_map(|line| line.1.split("    "));
        keys.any(|k| k == key.name())
    };
    for switch in craft.switches.iter().filter(|s| !named(s.key())) {
        all.push(match switch {
            Switch::FourWheels => ("Drive all wheels", "F"),
            Switch::LowRange => ("Low range", "L"),
            Switch::Lock => ("Lock the differentials", "X"),
            Switch::Tyres => ("Cycle tyres", "T"),
        });
    }
    if !craft.hooks.is_empty() && !named(Key::G) {
        all.push(("Cable to a tree, let go", "G"));
    }
    all.extend([
        ("Get out, get in", "E"),
        ("Orbit, pan, zoom", "Right drag, middle drag, scroll"),
        ("Free flight", "I J K ;     U / O     Shift"),
        if craft.camera.behind {
            ("Next view", "C")
        } else {
            ("Follow", "C")
        },
        ("Tools, apply, radius", "1 – 6    Left drag    [  ]"),
        ("Recover, restart", "R    Shift R"),
        ("View, telemetry, HUD", "V    Tab    H"),
        ("Parameters, search them", "F2    Ctrl F"),
        ("Pause, one tick, slow motion", "P    .    M"),
        ("Close panel, drive", "Esc"),
        ("Fullscreen, exit", "F11    Ctrl Q"),
    ]);
    // Nobody gets into an experiment.
    let out = Card::find(craft.key).is_some() && !d.sealed;
    all.retain(|line| !line.0.is_empty() && (line.1 != "E" || out));
    // Nor is there a cable or a saw for a tree where none grows.
    if !(d.map.woods)(d.site).is_some_and(oxel_plants::woods::Plan::grows_trees) {
        all.retain(|line| !line.0.to_lowercase().contains("tree") && !line.0.contains("cable"));
    }
    all
}
/// How wide a column of the controls is.
const COLUMN: f32 = 338.;
/// The help for the keys and that for a gamepad, if there is one. A screen without room for both
/// has the one for what the player used last.
pub(super) fn guides(d: &Desk, room: f32) -> Vec<(&'static str, Vec<(String, String)>)> {
    let keys = controls(d);
    let mut all = vec![];
    let both = room >= 2. * COLUMN;
    if d.pads.here() && (both || d.pads.leads()) {
        all.push(("Gamepad", pad::help(d.craft, &keys)));
    }
    if all.is_empty() || both {
        let own = |(what, key): (&str, &str)| (what.to_owned(), key.to_owned());
        all.insert(0, ("Controls", keys.into_iter().map(own).collect()));
    }
    all
}
/// Where the rows of the panel of places begin, as many as this map needs. Switches
/// to two columns of sites on a low screen or whenever one column would scroll and two fit.
struct Places {
    columns: usize,
    pitch: f32,
    sites: f32,
    crafts: f32,
    end: f32,
    fleet: Vec<&'static Card>,
    together: bool,
}
impl Places {
    const CHIP: f32 = 33.;
    /// The title above them and the line below.
    const FRAME: f32 = 44. + 32.;
    fn room(screen: f32, margin: f32) -> f32 {
        let above = if screen < 485. { 0. } else { 65. };
        screen - 2. * margin - above
    }
    fn new(screen: f32, room: f32, d: &Desk, map: &'static Map) -> Self {
        let rows = |n: usize, columns: usize| n.div_ceil(columns) as f32;
        // Nobody drives through an experiment, and a craft is for the map one is on.
        let fleet: Vec<_> = FLEET
            .iter()
            .filter(|_| d.site.show.is_none() && map == d.map)
            .filter(|card| {
                !d.shared
                    || oxel_server::Kind::craft(card.key)
                        .is_some_and(|kind| !kind.boat() || map.key == "lake")
            })
            .collect();
        let together =
            map == d.map && matches!(map.key, "grounds" | "lake") && d.site.show.is_none();
        let sites = rows(MAPS.len(), 3) * Self::CHIP + 7. + if together { Self::CHIP } else { 0. };
        let crafts_h = if fleet.is_empty() {
            0.
        } else {
            7. + rows(fleet.len(), 3) * Self::CHIP
        };
        let fits = |columns: usize, pitch: f32| {
            sites + rows(map.sites.len(), columns) * pitch + crafts_h <= room - Self::FRAME
        };
        let (columns, pitch) = if screen < 500. || (!fits(1, 32.) && fits(2, 29.)) {
            (2, 29.)
        } else {
            (1, 32.)
        };
        let mut end = sites + rows(map.sites.len(), columns) * pitch;
        let crafts = end + 7.;
        if !fleet.is_empty() {
            end = crafts + rows(fleet.len(), 3) * Self::CHIP;
        }
        Self {
            columns,
            pitch,
            sites,
            crafts,
            end,
            fleet,
            together,
        }
    }
}
/// The first place where a craft stands that is not on every map.
fn home(card: &Card) -> Option<(&'static Map, &'static Site)> {
    MAPS.iter()
        .filter(|map| map.takes(card))
        .flat_map(|map| map.sites.iter().map(move |site| (map, site)))
        .find(|(_, site)| site.crafts().any(|(c, ..)| c == card))
}
impl Hud {
    /// The map whose places are in the panel. It begins with the one the player is on.
    fn browsed(&self, d: &Desk) -> &'static Map {
        self.browsed
            .filter(|_| self.shown == Some(Panel::Sites))
            .unwrap_or(d.map)
    }
    /// The maps, the places on this one and what to get into there, `wide` points
    /// across. The bar beside them shows when there is more than fits.
    fn places(&mut self, ui: &mut Ui, d: &mut Desk, view: Rect, wide: f32, room: f32) {
        let map = self.browsed(d);
        let rows = Places::new(ui.max_rect().height(), room, d, map);
        let opened = self.shown != Some(Panel::Sites);
        let mut ui = list(ui, view, "places");
        ScrollArea::vertical()
            .auto_shrink(false)
            .animated(false)
            .show(&mut ui, |ui| {
                let (all, _) = ui.allocate_exact_size(vec2(wide, rows.end), Sense::hover());
                let cell = |i: usize, columns: usize, y: f32, pitch: f32| {
                    let wide = (wide + 4.) / columns as f32;
                    let (column, row) = ((i % columns) as f32, (i / columns) as f32);
                    bounds(
                        all.left() + column * wide,
                        all.top() + y + row * pitch,
                        wide - 4.,
                        pitch - 4.,
                    )
                };
                for (i, one) in MAPS.iter().enumerate() {
                    let b = cell(i, 3, 0., Places::CHIP);
                    // Only to look what is there. The ground stays until a place is chosen.
                    if chip(ui, b, ("map", i), one.label, one == map) {
                        self.browsed = Some(one);
                    }
                }
                if rows.together {
                    let label = if d.shared {
                        "Leave the local game"
                    } else {
                        "Play together on this computer"
                    };
                    let place = cell(0, 1, rows.sites - Places::CHIP, Places::CHIP);
                    if chip(ui, place, "together", label, d.shared) {
                        d.together = true;
                        self.panel = None;
                    }
                }
                for (i, site) in map.sites.iter().enumerate() {
                    let b = cell(i, rows.columns, rows.sites, rows.pitch);
                    let here = map == d.map && site == d.site;
                    let res = action(ui, b, ("site", i));
                    if res.hovered() || here {
                        ui.painter().rect_filled(b, 5, MUTED);
                    }
                    text(
                        ui.painter(),
                        b.left_center() + vec2(12., 0.),
                        A::LEFT_CENTER,
                        site.label,
                        13.,
                        if here { AMBER } else { PAPER },
                    );
                    if res.clicked() {
                        d.reset = Some((map, site));
                        self.panel = None;
                    }
                    if here && opened && !view.contains_rect(b) {
                        ui.scroll_to_rect(b, Some(Align::Center));
                    }
                }
                for (i, card) in rows.fleet.iter().enumerate() {
                    let b = cell(i, 3, rows.crafts, Places::CHIP);
                    let res = button(ui, b, ("craft", i), card.label, *card == d.craft);
                    let elsewhere = (!d.map.takes(card)).then(|| home(card)).flatten();
                    if let Some((map, _)) = elsewhere {
                        icon(
                            ui.painter(),
                            Icon::Ridge,
                            b.left_center() + vec2(11., 0.),
                            12.,
                            DIM,
                        );
                        res.clone().on_hover_text(format!("Goes to {}", map.label));
                    }
                    if res.clicked() && *card != d.craft {
                        d.reset = elsewhere.or(d.reset);
                        d.enter = Some(card);
                        self.panel = None;
                    }
                }
            });
    }
    pub(super) fn brush(ui: &Ui, d: &mut Desk, tools: Rect, [left, margin]: [f32; 2]) {
        let soil = d.brush.tool == Tool::PourSoil;
        let side = ui.max_rect().height() < 760. || ui.max_rect().width() < 1240.;
        let h = if soil && side {
            166.
        } else if soil {
            135.
        } else {
            74.
        };
        let r = if side {
            bounds(left, margin + 64., 225., h)
        } else {
            bounds(tools.left(), tools.top() - h - 6., tools.width(), h)
        };
        panel(ui, r, "brush");
        let mut y = r.top() + 7.;
        if soil {
            let columns = if side { 3 } else { 6 };
            let w = (r.width() - 16.) / columns as f32;
            for (i, m) in MEDIA.iter().enumerate() {
                let c = bounds(
                    r.left() + 10. + (i % columns) as f32 * w,
                    y + (i / columns) as f32 * 31.,
                    w - 4.,
                    26.,
                );
                if chip(ui, c, ("medium", i), m.label, d.brush.material == m.value) {
                    d.brush.material = m.value;
                }
            }
            y += 31. * (6 / columns) as f32;
        }
        let field = |offset: f32| bounds(r.left() + 15., y + offset, r.width() - 30., 29.);
        slider(ui, field(0.), "Radius", &mut d.brush.radius, 0.1, 8., "m");
        slider(
            ui,
            field(30.),
            "Strength",
            &mut d.brush.strength,
            0.05,
            4.,
            "×",
        );
        if soil {
            slider(
                ui,
                field(60.),
                "Moisture",
                &mut d.brush.moisture,
                0.,
                1.,
                "%",
            );
        }
    }
    pub(super) fn popover(
        &mut self,
        ui: &mut Ui,
        tab: Panel,
        d: &mut Desk,
        diag: Diagnostics,
        pose: TruckPose,
        [side, margin]: [f32; 2],
    ) {
        let screen = ui.max_rect();
        let guides = match tab {
            Panel::Help => guides(d, screen.width() - 2. * side),
            _ => vec![],
        };
        // Lines of the controls move together on a low screen.
        let lines = guides.iter().map(|g| g.1.len()).max().unwrap_or(1) as f32;
        let pitch = ((screen.height() - 2. * margin - 66.) / lines).clamp(17., 23.);
        let show_dlss = d.dlss.is_some() && d.drawing.rays;
        let setup_rows = if show_dlss { 11. } else { 10. };
        let rows = ((screen.height() - 2. * margin - 48.) / setup_rows).clamp(27., 32.);
        let world = if d.craft.is_pickup() { 478. } else { 356. };
        // Scroll long panels between the view controls and the heading.
        let upper = if d.paused { 93. } else { 54. };
        let above = if screen.height() < 485. { 0. } else { upper };
        let below = if screen.height() < 510. || screen.width() < 955. {
            0.
        } else {
            81.
        };
        let room = screen.height() - 2. * margin - above - below;
        let (title, h) = match tab {
            // Below the name of the place, and over it on a low screen. What does not
            // fit there scrolls.
            Panel::Sites => {
                let room = Places::room(screen.height(), margin);
                (
                    "Map, place and craft",
                    (Places::FRAME + Places::new(screen.height(), room, d, self.browsed(d)).end)
                        .min(room),
                )
            }
            Panel::Help => (guides[0].0, 66. + pitch * lines),
            Panel::Setup => ("Conditions and look", 48. + setup_rows * rows),
            Panel::Telemetry => ("Telemetry", (world + f32::from(timing::HEIGHT)).min(room)),
            Panel::Tyres => ("Tyre selection", 221.),
            Panel::Parameters => ("Parameters", room.min(980.)),
        };
        let width = match tab {
            Panel::Telemetry => 412_f32.min(screen.width() - 2. * side),
            Panel::Parameters => 500_f32.min(screen.width() - 2. * side),
            Panel::Help => COLUMN * guides.len() as f32,
            _ => COLUMN,
        };
        let left = if matches!(tab, Panel::Sites | Panel::Tyres) {
            side
        } else {
            screen.right() - side - width
        };
        let y = if tab == Panel::Tyres {
            screen.bottom() - margin - 107. - h
        } else if tab == Panel::Sites {
            margin + 65.
        } else {
            margin + upper
        };
        let r = bounds(
            left,
            y.max(margin).min((screen.bottom() - h - margin).max(0.)),
            width,
            h,
        );
        let p = &ui.painter().clone();
        panel(ui, r, "floating");
        p.rect_filled(r.shrink(1.), 9, INK);
        let x = r.left() + 15.;
        let top = r.top() + 23.;
        let w = r.width() - 30.;
        bold(p, pos2(x, top), A::LEFT_CENTER, title, 16., PAPER);
        let close = bounds(r.right() - 39., r.top() + 6., 32., 32.);
        if glyph(ui, close, Icon::Close, "Close  Esc", false) {
            self.panel = None;
        }
        let line = |y: f32| bounds(x, top + 21. + y, w, 24.);
        match tab {
            Panel::Parameters => self.parameters(ui, r, d),
            Panel::Sites => {
                let list =
                    Rect::from_min_max(pos2(x, top + 21.), pos2(r.right() - 4., r.bottom() - 32.));
                self.places(ui, d, list, w, Places::room(screen.height(), margin));
                let here = (d.map, d.site);
                let footer = bounds(x, list.bottom() + 2., w, line(0.).height());
                let caption =
                    |s, colour| text(p, footer.left_center(), A::LEFT_CENTER, s, 12., colour);
                if self.browsed(d) != d.map
                    || d.site.show.is_some()
                    || d.leaves.is_some()
                    || d.shared
                {
                    self.confirm_fresh = None;
                    caption("Choose a place to go there.", DIM);
                } else if self.confirm_fresh == Some(here) {
                    let question = if d.map.shared_terrain() {
                        "Reset the whole map?"
                    } else {
                        "Reset this terrain?"
                    };
                    caption(question, AMBER);
                    let width = footer.width() * 0.25;
                    let yes = bounds(footer.right() - width, footer.top(), width, footer.height());
                    let no = yes.translate(-Vec2::X * (width + ui.spacing().item_spacing.x));
                    if chip(ui, no, "keep terrain", "Cancel", false) {
                        self.confirm_fresh = None;
                    }
                    if chip(ui, yes, "reset terrain", "Start fresh", false) {
                        self.confirm_fresh = None;
                        d.fresh = Some(here);
                        self.panel = None;
                    }
                } else if chip(ui, footer, "fresh terrain", "Start this place fresh", false) {
                    self.confirm_fresh = Some(here);
                }
            }
            Panel::Setup => {
                let row = |i: usize| line(i as f32 * rows);
                let label = |i: usize, name: &str| {
                    bold(p, row(i).left_center(), A::LEFT_CENTER, name, 12., PAPER)
                };
                // Chips beside a label.
                let beside = |i: usize, k: usize, wide: f32| {
                    let r = row(i);
                    bounds(x + 69. + k as f32 * (wide + 4.), r.top(), wide, r.height())
                };
                label(0, "Weather");
                for (k, (name, by_hand)) in [("By hand", true), ("Passes", false)]
                    .into_iter()
                    .enumerate()
                {
                    let on = d.weather.passes != by_hand;
                    if chip(ui, beside(0, k, 116.), ("weather", k), name, on) && !on {
                        d.set("weather/passes", Value::Switch(!by_hand));
                    }
                }
                if let Some(passes) = d.passes() {
                    // Time goes on up there. Until another day is ready, the one that was asked for.
                    let now = d.outside.filter(|o| o.turn == passes.turn);
                    let (mut day, mut hour) =
                        now.map_or((passes.day, passes.hour), |o| (o.day, o.hour));
                    let other = dial(ui, row(1), "Season", &mut day, [0., 364.], weather::date);
                    if dial(ui, row(2), "Hour", &mut hour, [0., 23.99], weather::clock) || other {
                        // As the date above it reads.
                        d.set("weather/day of the year", Value::Number(day.floor()));
                        d.set("weather/time of day", Value::Number(hour * HOUR.one));
                    }
                    text(p, row(3).left_center(), A::LEFT_CENTER, "Time", 12., DIM);
                    for (k, (pace, name)) in PACES.into_iter().enumerate() {
                        if chip(
                            ui,
                            beside(3, k, 76.),
                            ("pace", k),
                            name,
                            passes.pace == pace,
                        ) {
                            d.set("weather/speed of time", Value::Number(pace));
                        }
                    }
                    let says =
                        now.map_or("Working out the weather…".to_owned(), |o| o.to_string());
                    text(p, row(4).right_center(), A::RIGHT_CENTER, says, 12., PAPER);
                } else {
                    let mut rain = d.weather.rain * 3.6e6;
                    let (mut air, mut wind) = (d.celsius(), d.weather.wind);
                    if slider(ui, row(1), "Rain", &mut rain, 0., 90., "mm/h") {
                        d.set("weather/rain", Value::Number(rain / 3.6e6));
                    }
                    if slider(ui, row(2), "Air", &mut air, -20., 40., "°C") {
                        d.set("weather/air temperature", Value::Number(unit::celsius(air)));
                    }
                    if slider(ui, row(3), "Wind", &mut wind, 0., 40., "m/s") {
                        d.set("weather/wind speed", Value::Number(wind));
                    }
                }
                let wide = if d.weather.passes { 60. } else { w };
                let on = d.weather.tide;
                let tide = if on { "Tide on" } else { "Tide off" };
                if chip(
                    ui,
                    Rect::from_min_size(row(4).min, vec2(wide, 24.)),
                    "tide",
                    tide,
                    on,
                ) {
                    d.set("weather/tide", Value::Switch(!on));
                }
                label(5, "Detail");
                for (i, n) in DETAIL.iter().enumerate() {
                    if chip(
                        ui,
                        beside(5, i, 56.),
                        ("detail", i),
                        n,
                        i == d.drawing.quality as usize,
                    ) {
                        d.preset(i, oxel_ground::systems::params::Layer::Game);
                    }
                }
                label(6, "View");
                for (i, n) in MODES.iter().enumerate() {
                    if chip(
                        ui,
                        beside(6 + i / 4, i % 4, 56.),
                        ("view", i),
                        n,
                        i == d.view as usize,
                    ) {
                        d.view = i as u8;
                    }
                }
                label(8, "Look");
                for (i, n) in LOOKS.iter().enumerate() {
                    if chip(ui, beside(8, i, 76.), ("look", i), n, i == d.look) {
                        d.look = i;
                    }
                }
                // Only a card that follows rays has the switch.
                let half = 0.5 * (w - 4.);
                let mut last = row(9);
                if d.traces {
                    let label = if d.drawing.rays && d.learns {
                        "Preparing rays…"
                    } else {
                        "Ray traced light"
                    };
                    if chip(
                        ui,
                        Rect::from_min_size(last.min, vec2(half, last.height())),
                        "rays",
                        label,
                        d.drawing.rays,
                    ) {
                        d.set("drawing/ray traced light", Value::Switch(!d.drawing.rays));
                    }
                    last.min.x += half + 4.;
                }
                if chip(ui, last, "reset all", "Restart    Shift R", false) {
                    d.reset = Some(d.bound());
                    self.panel = None;
                }
                if show_dlss {
                    use oxel_ground_render::Upscale;
                    let mode = d.picture.upscale;
                    label(10, "DLSS RR");
                    let mut left = x + 62.;
                    for (caption, value, selected, width) in [
                        ("Off", "off", mode.portable() == mode, 34.),
                        (
                            "Quality",
                            "DLSS RR quality",
                            mode == Upscale::DlssQuality,
                            53.,
                        ),
                        (
                            "Balanced",
                            "DLSS RR balanced",
                            mode == Upscale::DlssBalanced,
                            64.,
                        ),
                        (
                            "Performance",
                            "DLSS RR performance",
                            mode == Upscale::DlssPerformance,
                            82.,
                        ),
                    ] {
                        let rect = bounds(left, row(10).top(), width, row(10).height());
                        let response = button(ui, rect, ("dlss", value), caption, selected)
                            .on_hover_text("DLSS Ray Reconstruction denoises ray traced light and restores the picture to the window size.");
                        if response.clicked() && !selected {
                            d.set_in_force("picture/upscale", Value::Choice(value.into()));
                        }
                        left += width + 4.;
                    }
                }
            }
            Panel::Help => {
                let wide = w - (guides.len() - 1) as f32 * COLUMN;
                for (column, (title, lines)) in guides.iter().enumerate() {
                    let aside = vec2(column as f32 * COLUMN, 0.);
                    if column > 0 {
                        bold(p, pos2(x, top) + aside, A::LEFT_CENTER, title, 16., PAPER);
                    }
                    for (i, (name, k)) in lines.iter().enumerate() {
                        let line = line(i as f32 * pitch).with_max_x(x + wide);
                        row(ui, line.translate(aside), name, k);
                    }
                }
            }
            Panel::Tyres => {
                for (i, t) in TYRES.iter().enumerate() {
                    if chip(
                        ui,
                        bounds(x, top + 21. + i as f32 * 33., w, 29.),
                        ("tyre", i),
                        t.label,
                        d.control.tyre == t.value,
                    ) {
                        d.control.tyre = t.value;
                        self.panel = None;
                    }
                }
            }
            Panel::Telemetry => {
                timing::reset(ui, close, &mut d.timings);
                let view = Rect::from_min_max(pos2(x, top + 21.), r.right_bottom() - vec2(4., 6.));
                let mut ui = list(ui, view, "telemetry");
                ScrollArea::vertical()
                    .auto_shrink(false)
                    .animated(false)
                    .show(&mut ui, |ui| {
                        let offset = f32::from(timing::HEIGHT);
                        let (all, _) =
                            ui.allocate_exact_size(vec2(w, world - 50. + offset), Sense::hover());
                        timing::draw(ui, all, &d.timings);
                        let p = ui.painter();
                        let top = all.top() + offset;
                        let x = all.left();
                        p.hline(all.x_range(), top, Stroke::new(1., LINE));
                        let pitch = 23.;
                        let line = |index: usize| bounds(x, top + pitch * index as f32, w, 24.);
                        row(
                            ui,
                            line(0),
                            "Simulated",
                            format!(
                                "{:.2} s    /    {} steps, now {:.1} ms",
                                diag.time,
                                diag.tick,
                                1000. / d.ran
                            ),
                        );
                        let rate = if d.fps > 0. {
                            format!(
                                "{:.0} fps    {:.1} ms sim    {:.0} % speed",
                                d.fps,
                                d.sim_ms,
                                100. * f64::from(d.rate) * d.speed()
                            )
                        } else {
                            "Fixed steps".to_owned()
                        };
                        row(ui, line(1), "Timing", rate);
                        row(
                            ui,
                            line(2),
                            "Active / moving / offscreen",
                            format!(
                                "{}  /  {}  /  {}",
                                diag.active_tiles, diag.dynamic_tiles, diag.offscreen_tiles
                            ),
                        );
                        row(
                            ui,
                            line(3),
                            "Water / sediment",
                            format!("{:.2}  /  {:.3} m³", diag.water_m3, diag.sediment_m3),
                        );
                        row(
                            ui,
                            line(4),
                            "Dry / wet contact",
                            format!("{:.1}  /  {:.1} N·s", diag.dry_ns, diag.wet_ns),
                        );
                        row(
                            ui,
                            line(5),
                            "Snow water / particles",
                            format!("{:.2} m³  /  {}", diag.snow_swe_m3, diag.particles),
                        );
                        let v = d.visibility;
                        for (i, (name, n)) in [
                            ("View pieces / triangles", v.eye.drawn),
                            ("Outside view", v.eye.outside),
                            ("Behind surfaces", v.eye.hidden),
                            ("Shadow pieces / triangles", v.shadow.drawn),
                            ("Outside shadow maps", v.shadow.outside),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            row(
                                ui,
                                line(6 + i),
                                name,
                                format!("{}  /  {}", n.pieces, n.triangles),
                            );
                        }
                        row(
                            ui,
                            line(11),
                            "Enclosed triangles",
                            v.eye.enclosed.to_string(),
                        );
                        let target = d.camera.target;
                        text(
                            p,
                            all.left_bottom() - vec2(0., pitch * 0.5),
                            A::LEFT_CENTER,
                            format!("Observer cell    {}    {}", target.cell[0], target.cell[1]),
                            11.,
                            DIM,
                        );
                        // Only the pickup has these wheels.
                        if !d.craft.is_pickup() {
                            return;
                        }
                        let head = top + 13. * pitch;
                        let columns = [0., 59., 128., 192., 266.];
                        for (dx, title) in columns
                            .into_iter()
                            .zip(["Wheel", "Load", "Slip", "Sink", "Coat"])
                        {
                            bold(p, pos2(x + dx, head), A::LEFT_CENTER, title, 11., AMBER);
                        }
                        for (i, wheel) in pose.wheels.iter().enumerate() {
                            let y = head + (i + 1) as f32 * pitch;
                            let label = ["FR", "FL", "RR", "RL"][i];
                            for (dx, item) in columns.into_iter().zip([
                                label.to_owned(),
                                format!("{:.0} N", wheel.load),
                                format!("{:.1}%", whole(wheel.slip * 100.)),
                                format!("{:.0} mm", wheel.sinkage * 1000.),
                                format!("{:.1}%", wheel.coating * 100.),
                            ]) {
                                text(
                                    p,
                                    pos2(x + dx, y),
                                    A::LEFT_CENTER,
                                    item,
                                    12.,
                                    if wheel.grounded { PAPER } else { DIM },
                                );
                            }
                        }
                    });
            }
        }
    }
}
