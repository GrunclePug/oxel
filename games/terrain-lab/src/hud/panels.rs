use super::*;
use crate::{
    drive::TICKS,
    weather::{self, PACES, Passes},
};
use egui::{Align, ScrollArea, UiBuilder, style::ScrollStyle};

fn slider(ui: &Ui, r: Rect, name: &str, x: &mut f64, lo: f64, hi: f64, unit: &str) {
    let says = |x: f64| {
        if unit == "%" {
            format!("{:.0}%", x * 100.)
        } else if hi > 10. {
            format!("{x:.0} {unit}")
        } else {
            format!("{x:.2} {unit}")
        }
    };
    dial(ui, r, name, x, [lo, hi], says);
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
/// What each key does, those of the craft first.
fn controls(craft: &Card) -> Vec<(&'static str, &'static str)> {
    let [throttle, steer, brake] = craft.stick;
    let mut all = vec![(throttle, "W S"), (steer, "A D"), (brake, "Space")];
    all.extend(craft.help);
    all.extend([
        ("Get out, get in", "E"),
        ("Orbit, pan, zoom", "Right drag, middle drag, scroll"),
        ("Free flight", "I J K ;     U / O     Shift"),
        ("Follow, chase, orbit", "C"),
        ("Tools, apply, radius", "1 – 6    Left drag    [  ]"),
        ("Recover, restart", "R    Shift R"),
        ("View, telemetry, HUD", "V    Tab    H"),
        ("Pause, one tick, slow motion", "P    .    M"),
        ("Close panel, drive", "Esc"),
        ("Fullscreen, exit", "F11    Ctrl Q"),
    ]);
    // Nobody gets into an experiment.
    all.retain(|line| !line.0.is_empty() && (line.1 != "E" || Card::find(craft.key).is_some()));
    all
}
/// Where the rows of the panel of places begin, as many as this map needs. A low
/// screen has two columns of sites.
struct Places {
    columns: usize,
    pitch: f32,
    sites: f32,
    crafts: f32,
    end: f32,
    fleet: Vec<&'static Card>,
}
impl Places {
    const CHIP: f32 = 33.;
    /// The title above them and the line below.
    const FRAME: f32 = 44. + 32.;
    fn new(screen: f32, d: &Desk) -> Self {
        let (columns, pitch) = if screen < 500. { (2, 29.) } else { (1, 32.) };
        let rows = |n: usize, columns: usize| n.div_ceil(columns) as f32;
        // Nobody drives through an experiment.
        let fleet: Vec<_> = FLEET
            .iter()
            .filter(|card| d.site.show.is_none() && d.map.takes(card))
            .collect();
        let sites = rows(MAPS.len(), 3) * Self::CHIP + 7.;
        let mut end = sites + rows(d.map.sites.len(), columns) * pitch;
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
        }
    }
}
impl Hud {
    /// The maps, the places on this one and what to get into there, `wide` points
    /// across. The bar beside them shows when there is more than fits.
    fn places(&mut self, ui: &mut Ui, d: &mut Desk, view: Rect, wide: f32) {
        let rows = Places::new(ui.max_rect().height(), d);
        let opened = self.shown != Some(Panel::Sites);
        let mut ui = ui.new_child(UiBuilder::new().max_rect(view).id_salt("places"));
        ui.spacing_mut().scroll = ScrollStyle {
            bar_width: 5.,
            bar_inner_margin: 3.,
            ..ScrollStyle::solid()
        };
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
                for (i, map) in MAPS.iter().enumerate() {
                    let b = cell(i, 3, 0., Places::CHIP);
                    if chip(ui, b, ("map", i), map.label, map == d.map) && map != d.map {
                        // The same kind of place, where the new map has it.
                        let site = map.site(Some(d.site.key)).unwrap_or(&map.sites[0]);
                        d.reset = Some((map, site));
                        self.panel = None;
                    }
                }
                for (i, site) in d.map.sites.iter().enumerate() {
                    let b = cell(i, rows.columns, rows.sites, rows.pitch);
                    let here = site == d.site;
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
                        d.reset = Some((d.map, site));
                        self.panel = None;
                    }
                    if here && opened && !view.contains_rect(b) {
                        ui.scroll_to_rect(b, Some(Align::Center));
                    }
                }
                for (i, card) in rows.fleet.iter().enumerate() {
                    let b = cell(i, 3, rows.crafts, Places::CHIP);
                    if chip(ui, b, ("craft", i), card.label, *card == d.craft) && *card != d.craft {
                        d.enter = Some(card);
                        self.panel = None;
                    }
                }
            });
    }
    pub(super) fn brush(ui: &Ui, d: &mut Desk, tools: Rect, margin: f32) {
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
            bounds(margin, margin + 64., 225., h)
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
        margin: f32,
    ) {
        let screen = ui.max_rect();
        // Lines of the controls move together on a low screen.
        let pitch = ((screen.height() - 2. * margin - 66.) / controls(d.craft).len() as f32)
            .clamp(17., 23.);
        let rows = ((screen.height() - 2. * margin - 48.) / 10.).clamp(27., 32.);
        let (title, h) = match tab {
            // Below the name of the place, and over it on a low screen. What does not
            // fit there scrolls.
            Panel::Sites => {
                let above = if screen.height() < 485. { 0. } else { 65. };
                let room = screen.height() - 2. * margin - above;
                (
                    "Map, place and craft",
                    (Places::FRAME + Places::new(screen.height(), d).end).min(room),
                )
            }
            Panel::Help => ("Controls", 66. + pitch * controls(d.craft).len() as f32),
            Panel::Setup => ("Conditions and look", 48. + 11. * rows),
            Panel::Telemetry => ("Telemetry", 340.),
            Panel::Tyres => ("Tyre selection", 221.),
        };
        let width = if tab == Panel::Telemetry { 373. } else { 338. };
        let left = if matches!(tab, Panel::Sites | Panel::Tyres) {
            margin
        } else {
            screen.right() - margin - width
        };
        let y = if tab == Panel::Tyres {
            screen.bottom() - margin - 107. - h
        } else if tab == Panel::Sites {
            margin + 65.
        } else {
            margin + if d.paused { 93. } else { 54. }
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
        if glyph(
            ui,
            bounds(r.right() - 39., r.top() + 6., 32., 32.),
            Icon::Close,
            "Close  Esc",
            false,
        ) {
            self.panel = None;
        }
        let line = |y: f32| bounds(x, top + 21. + y, w, 24.);
        match tab {
            Panel::Sites => {
                let list =
                    Rect::from_min_max(pos2(x, top + 21.), pos2(r.right() - 4., r.bottom() - 32.));
                self.places(ui, d, list, w);
                let note = "Another map or place starts on fresh terrain.";
                text(
                    p,
                    r.left_bottom() + vec2(15., -15.),
                    A::LEFT_CENTER,
                    note,
                    12.,
                    DIM,
                );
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
                    let on = d.passes.is_none() == by_hand;
                    if chip(ui, beside(0, k, 116.), ("weather", k), name, on) && !on {
                        d.passes = (!by_hand).then(|| Passes::over(&d.map.climate));
                    }
                }
                if let Some(passes) = &mut d.passes {
                    // Time goes on up there. Until another day is ready, the one that was asked for.
                    let now = d.outside.filter(|o| o.turn == passes.turn);
                    let (mut day, mut hour) =
                        now.map_or((passes.day, passes.hour), |o| (o.day, o.hour));
                    let other = dial(ui, row(1), "Season", &mut day, [0., 364.], weather::date);
                    if dial(ui, row(2), "Hour", &mut hour, [0., 23.99], weather::clock) || other {
                        passes.turn_to(day.round(), hour);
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
                            passes.pace = pace;
                        }
                    }
                    let says = d
                        .outside
                        .map_or("Working out the weather…".to_owned(), |o| o.to_string());
                    text(p, row(4).right_center(), A::RIGHT_CENTER, says, 12., PAPER);
                } else {
                    slider(ui, row(1), "Rain", &mut d.rain, 0., 90., "mm/h");
                    slider(ui, row(2), "Air", &mut d.temperature, -20., 40., "°C");
                    slider(ui, row(3), "Wind", &mut d.wind.speed, 0., 40., "m/s");
                }
                let wide = if d.passes.is_some() { 60. } else { w };
                let tide = if d.tide { "Tide on" } else { "Tide off" };
                if chip(
                    ui,
                    Rect::from_min_size(row(4).min, vec2(wide, 24.)),
                    "tide",
                    tide,
                    d.tide,
                ) {
                    d.tide = !d.tide;
                }
                label(5, "Detail");
                for (i, n) in DETAIL.iter().enumerate() {
                    if chip(
                        ui,
                        beside(5, i, 56.),
                        ("detail", i),
                        n,
                        i == d.quality as usize,
                    ) {
                        d.quality = i as u8;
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
                label(9, "Ticks");
                for (i, ticks) in TICKS.iter().enumerate() {
                    let label = ticks.map_or("Auto".to_owned(), |n| format!("{n:.0}"));
                    if chip(
                        ui,
                        beside(9, i, 44.),
                        ("ticks", i),
                        &label,
                        d.ticks == *ticks,
                    ) {
                        d.ticks = *ticks;
                    }
                }
                // Only a card that follows rays has the switch.
                let half = 0.5 * (w - 4.);
                let mut last = row(10);
                if d.traces {
                    let label = if d.rays && d.learns {
                        "Rays in a moment"
                    } else {
                        "Shadows by rays"
                    };
                    if chip(
                        ui,
                        Rect::from_min_size(last.min, vec2(half, last.height())),
                        "rays",
                        label,
                        d.rays,
                    ) {
                        d.rays = !d.rays;
                    }
                    last.min.x += half + 4.;
                }
                if chip(ui, last, "reset all", "Restart    Shift R", false) {
                    d.reset = Some((d.map, d.site));
                    self.panel = None;
                }
            }
            Panel::Help => {
                for (i, (name, k)) in controls(d.craft).iter().enumerate() {
                    row(ui, line(i as f32 * pitch), name, k);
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
                row(
                    ui,
                    line(0.),
                    "Simulated",
                    format!(
                        "{:.2} s    /    {} ticks, {:.0} a second",
                        diag.time, diag.tick, d.ran
                    ),
                );
                let rate = if d.fps > 0. {
                    format!(
                        "{:.0} fps    {:.1} ms sim    {:.0} % speed",
                        d.fps,
                        d.sim_ms,
                        100. * d.rate
                    )
                } else {
                    "Fixed ticks".to_owned()
                };
                row(ui, line(23.), "Timing", rate);
                row(
                    ui,
                    line(46.),
                    "Active / moving / offscreen",
                    format!(
                        "{}  /  {}  /  {}",
                        diag.active_tiles, diag.dynamic_tiles, diag.offscreen_tiles
                    ),
                );
                row(
                    ui,
                    line(69.),
                    "Water / sediment",
                    format!("{:.2}  /  {:.3} m³", diag.water_m3, diag.sediment_m3),
                );
                row(
                    ui,
                    line(92.),
                    "Dry / wet contact",
                    format!("{:.1}  /  {:.1} N·s", diag.dry_ns, diag.wet_ns),
                );
                row(
                    ui,
                    line(115.),
                    "Snow water / particles",
                    format!("{:.2} m³  /  {}", diag.snow_swe_m3, diag.particles),
                );
                let head = top + 181.;
                for (dx, title) in [
                    (0., "Wheel"),
                    (59., "Load"),
                    (128., "Slip"),
                    (192., "Sink"),
                    (266., "Coat"),
                ] {
                    bold(p, pos2(x + dx, head), A::LEFT_CENTER, title, 11., AMBER);
                }
                for (i, wheel) in pose.wheels.iter().enumerate() {
                    let y = head + 24. + i as f32 * 23.;
                    let label = ["FR", "FL", "RR", "RL"][i];
                    for (dx, item) in [
                        (0., label.to_owned()),
                        (59., format!("{:.0} N", wheel.load)),
                        (128., format!("{:.1}%", wheel.slip * 100.)),
                        (192., format!("{:.0} mm", wheel.sinkage * 1000.)),
                        (266., format!("{:.1}%", wheel.coating * 100.)),
                    ] {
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
                let target = d.camera.target;
                text(
                    &p.with_clip_rect(r.shrink(6.)),
                    r.left_bottom() + vec2(15., -18.),
                    A::LEFT_CENTER,
                    format!("Observer cell    {}    {}", target.cell[0], target.cell[1]),
                    11.,
                    DIM,
                );
            }
        }
    }
}
