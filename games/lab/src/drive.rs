//! User controls. Interactive and recorded inputs configure the same rig.
use crate::{
    craft::{Card, Eye, Helm, Keys, Shown, person::CARD as PERSON},
    field::Tunings,
    making::{Land, Place},
    maps::{Map, Site},
    options::{Options, TOOLS, TYRES},
    pad::{Pads, rear_brake},
    stage::hall,
    tuning::{Comfort, HOUR, Time, Weather},
    weather::{Outside, Passes},
};
use anyhow::{Result, bail};
use egui::{Key, PointerButton};
use oxel_ground::{
    Brush, Controls, Tool, Wind,
    systems::{
        clock::Rate,
        params::{
            Board, Configuration, Fault, Layer, Order, Params, Part, Tuned, Value, Walk, Why, unit,
        },
    },
};
use oxel_ground_render::{Picture, Upscale, camera::Orbit};
use std::{collections::BTreeSet, iter, sync::Arc, time::Instant};

/// Seconds between two frames of a film, and in a tick of a replay that names no
/// other.
pub const STEP: f64 = oxel_ground::systems::TICK;
/// The game steps by the time that has passed. The laws hold from the shortest of these to
/// the longest, and longer ones would save nothing, as the laws then take several.
const REAL: Rate = Rate::Real {
    shortest: 1. / 250.,
    longest: 1. / 30.,
};
pub const MODES: [&str; 8] = [
    "Shaded",
    "Materials",
    "Moisture",
    "Motion",
    "Normal",
    "Albedo",
    "Rough",
    "Depth",
];
pub const DETAIL: [&str; 4] = ["Low", "Medium", "High", "Ultra"];

oxel_ground::systems::params! {
    #[derive(Clone, Copy, Debug)]
    pub struct Drawing {
        /// Detail of the ground and its shadows, from low to ultra.
        pub quality: u8 = 2, "detail" [0.0..=3.];
        /// Trace direct light and one filtered bounce on supported cards. Off uses shadow maps.
        pub rays: bool = false, "ray traced light";
    }
}

pub struct Desk {
    pub map: &'static Map,
    pub seed: u32,
    pub look: usize,
    pub site: &'static Site,
    /// What the player is in, and what they can get into from there.
    pub craft: &'static Card,
    pub near: Option<&'static Card>,
    /// That one lies on its side. They pick it up first.
    pub down: bool,
    /// They cannot get out now.
    pub sealed: bool,
    /// Where the player wants to go next.
    pub enter: Option<&'static Card>,
    /// Tie the craft's cable to a tree, or let go. On foot, saw one through.
    pub tree: bool,
    pub control: Controls,
    pub camera: Orbit,
    /// Where the player looks out of the craft, if they do, and how much smaller than the
    /// field of view the wheel has made what they see there.
    pub eye: Option<&'static Eye>,
    closer: f64,
    /// Metres of the eye above the water, or the land, in a replay that wants it
    /// there. Below the water when negative.
    pub above_water: Option<f64>,
    pub brush: Brush,
    pub view: u8,
    pub drawing: Tuned<Drawing>,
    /// The original settings survive a map change even where a scene masks them.
    pub settings: Configuration,
    pub revision: u64,
    /// Whether this card can follow rays.
    pub traces: bool,
    /// On a card with DLSS, whether the last picture used Ray Reconstruction.
    pub dlss: Option<bool>,
    /// Its driver still compiles the shaders for them.
    pub learns: bool,
    pub hud: bool,
    pub paused: bool,
    /// By hand, and how fast the time goes.
    pub weather: Tuned<Weather>,
    pub time: Tuned<Time>,
    /// How experiments look.
    pub hall: Tuned<hall::Look>,
    /// Goes up with each other day or hour that the player wants.
    skies: u32,
    /// What weather that passes is like.
    pub outside: Option<Outside>,
    pub together: bool,
    pub shared: bool,
    pub save_error: Option<Arc<str>>,
    pub resume_error: Option<String>,
    pub fresh: Option<(&'static Map, &'static Site)>,
    pub reset: Option<(&'static Map, &'static Site)>,
    /// On the way to another place since this time of the player, while its ground is made.
    pub leaves: Option<(Instant, Place, Arc<Land>)>,
    pub rescue: bool,
    pub single_step: bool,
    pub pointer: Option<[f64; 2]>,
    pub pressing: bool,
    pub begin_stroke: bool,
    // egui derives repeat from a logical key. Shift can change that key
    // midway through a physical hold, so detect our own down edges.
    physical_down: BTreeSet<Key>,
    held: BTreeSet<Key>,
    // Rising edges since the last frame. A complete press and release can
    // arrive within one, and a tick has to see it all the same.
    unsampled: BTreeSet<Key>,
    pub pads: Pads,
    /// Controls were let go for the player, with any tap still under way.
    pub released: bool,
    pub fps: f32,
    /// Whole ticks by which the simulation trails real time.
    pub debt: u32,
    /// Simulated seconds per real second.
    pub rate: f32,
    pub sim_ms: f32,
    pub timings: crate::stats::Timings,
    pub visibility: oxel_ground_render::Visibility,
    /// Ticks a second that the player wants, None for what the machine can do, and
    /// how many there are.
    pub ticks: Option<f64>,
    pub ran: f64,
    /// What the window has of the parameters: how the picture looks, and what the player likes.
    pub picture: Tuned<Picture>,
    pub comfort: Tuned<Comfort>,
    /// What the world is to turn before its next tick.
    pub turns: Vec<Order>,
    /// The menu of parameters is open, and those of the world as it shows them.
    pub tuning: bool,
    pub world: Option<Arc<Tunings>>,
}
/// Metres to the camera for someone's own eyes, and up to where it counts.
pub const NEAREST: f64 = 0.16;
const EYES: f64 = 0.5;
/// Nearer than this to a craft, the next step goes into it.
const CLOSE: f64 = 2.;
/// Real time and slow motion, as shares of it.
pub const SPEEDS: [(f64, &str); 3] = [(1., "Real"), (0.25, "1/4"), (0.0625, "1/16")];

/// The view from behind a craft.
pub fn chase(craft: &Shown) -> Orbit {
    if let Some(seen) = &craft.exhibit {
        let oxel_validation::scenes::scene::View {
            middle,
            range,
            yaw,
            pitch,
        } = seen.view;
        return Orbit {
            target: middle,
            yaw,
            pitch,
            range,
            following: true,
            align: false,
            ..Orbit::default()
        };
    }
    let super::craft::Camera { range, behind, .. } = craft.card.camera;
    let mut view = Orbit {
        range,
        align: behind,
        ..Orbit::chase(craft.subject())
    };
    if craft.card.bench {
        // The worker stands to one side. Look past their shoulder.
        view.yaw = craft.heading() + 0.8;
        view.pitch = 0.45;
    }
    view
}

/// What the player turns that is not of the world.
impl Params for Desk {
    fn params(&mut self, to: &mut Walk<'_>) {
        to.group("drawing", |to| self.drawing.params(to));
        to.group("picture", |to| self.picture.params(to));
        to.group("weather", |to| self.weather.params(to));
        to.group("time", |to| self.time.params(to));
        to.group("hall", |to| self.hall.params(to));
        self.comfort.params(to);
    }
}

const PASSES: &str = "weather/passes";
const PACE: &str = "weather/speed of time";
/// Whether it is about weather that passes.
fn of_sky(path: &str) -> bool {
    path == PACE || ["weather/time of day", "weather/day of the year"].contains(&path)
}
/// Whether it is weather that somebody makes by hand. The tide goes on under any sky.
fn by_hand(path: &str) -> bool {
    path.starts_with("weather/") && !of_sky(path) && ![PASSES, "weather/tide"].contains(&path)
}
/// Leaves in `all` what the window does not know, which is for the world. Says whether there
/// is any, and what else was wrong.
fn parts(faults: Vec<Fault>, all: &mut Configuration) -> (bool, Vec<Fault>) {
    let (world, faults): (Vec<_>, _) = faults.into_iter().partition(|f| f.why == Why::Unknown);
    all.values
        .retain(|path, _| world.iter().any(|f| f.path == *path));
    (!all.values.is_empty(), faults)
}

/// Makes them as they are elsewhere. What the player has turned goes along.
fn anew<T: Part + Clone>(all: &mut Tuned<T>, made: T) {
    let turned = Configuration::of("", all);
    *all = Tuned::new(made);
    for fault in Order::Load(turned).obey(all) {
        eprintln!("{fault}");
    }
}

impl Desk {
    /// Turns what the window has of it at once, and leaves the rest to the world. Whatever
    /// the window cannot turn as asked is in the list.
    pub fn turn(&mut self, order: Order) -> Vec<Fault> {
        self.turn_at(Layer::Game, order)
    }
    pub fn turn_at(&mut self, layer: Layer, order: Order) -> Vec<Fault> {
        let sky = |w: &Weather| (w.passes, w.day, w.hour);
        let before = sky(&self.weather);
        // Under a sky of its own the weather by hand would not listen, and the other way round.
        let here = self.map.scope(self.site);
        let passes = match &order {
            Order::Set(path, _) if by_hand(path) => Some(false),
            Order::Set(path, _) if of_sky(path) => Some(true),
            Order::Add(all) if all.values.keys().any(|path| by_hand(path)) => Some(false),
            _ => None,
        };
        // Its clock has gone on since. So the same hour again is news too.
        let again = matches!(&order, Order::Set(path, _) if of_sky(path) && path != PACE);
        self.revision += 1;
        let scoped = layer != Layer::Game
            || !self.settings.worlds.is_empty()
            || matches!(&order, Order::Load(c) | Order::Add(c) if !c.worlds.is_empty());
        let automatic = passes.map(|on| Order::Set(PASSES.into(), Value::Switch(on)));
        let faults = if scoped {
            let mut next = self.settings.clone();
            if next.worlds.is_empty() {
                // Include preferences restored at startup, before the first local edit.
                next.note(&Order::Add(Configuration::of("", self)));
            }
            if let Some(set) = &automatic {
                next.edit(here, layer, set);
            }
            if let Order::Add(all) = &order {
                // Manual weather stops the clock at its own layer only.
                for (key, world) in &all.worlds {
                    let destination = next.worlds.entry(key.clone()).or_default();
                    if world.values.keys().any(|p| by_hand(p)) {
                        destination
                            .values
                            .insert(PASSES.into(), Value::Switch(false));
                    }
                    for (site, values) in &world.scenes {
                        if values.keys().any(|p| by_hand(p)) {
                            destination
                                .scenes
                                .entry(site.clone())
                                .or_default()
                                .insert(PASSES.into(), Value::Switch(false));
                        }
                    }
                }
            }
            if layer != Layer::Game {
                next.edit(here, layer, &order);
            } else if let Order::Load(mut all) = order {
                for (path, value) in next.values {
                    if crate::tuning::personal(&path) {
                        all.values.entry(path).or_insert(value);
                    }
                }
                next = all;
            } else {
                next.note(&order);
            }
            self.install(next)
        } else {
            if let Some(set) = &automatic {
                let _ = set.obey(self);
                self.settings.note(set);
            }
            let faults = self.obey(order.clone());
            if !faults.iter().any(|f| f.why == Why::Unfit) {
                self.settings.note(&order);
            }
            faults
        };
        if again || sky(&self.weather) != before {
            self.skies += 1;
        }
        faults
    }
    /// A scene may mask a game value. Split the original layers by owner before
    /// sending them to the other thread, so it can start a new map on its own.
    fn install(&mut self, all: Configuration) -> Vec<Fault> {
        let mut board = Board::default();
        board.read(self);
        let mut all = all;
        let mut invalid = Vec::new();
        let rows: std::collections::BTreeMap<_, _> = board
            .rows
            .iter()
            .chain(self.world.iter().flat_map(|w| &w.board.rows))
            .map(|r| (r.path.as_str(), r))
            .collect();
        all.visit(|values| {
            values.retain(|path, value| {
                if let Some(row) = rows.get(path.as_str())
                    && row.fits(value).is_none()
                {
                    invalid.push(Fault {
                        path: path.clone(),
                        why: Why::Unfit,
                    });
                    return false;
                }
                true
            })
        });
        if !invalid.is_empty() {
            return invalid;
        }
        self.settings = all;
        let local: BTreeSet<_> = board.rows.iter().map(|r| r.path.as_str()).collect();
        let mut world = self.settings.clone();
        world.visit(|values| values.retain(|path, _| !local.contains(path.as_str())));
        self.turns.push(Order::Load(world));
        self.resolve()
    }
    pub fn resolve(&mut self) -> Vec<Fault> {
        self.revision += 1;
        let here = self.map.scope(self.site);
        let mut faults = Order::Load(self.settings.resolved(here)).obey(self);
        faults.retain(|f| f.why != Why::Unknown);
        faults
    }
    /// A preset is just a group of parameter edits. Rays remain opt-in.
    pub fn preset(&mut self, level: usize, layer: Layer) {
        let mut values = Configuration::default();
        for (path, value) in [
            ("drawing/detail", Value::Number(level as f64)),
            ("features/clouds", Value::Switch(level >= 1)),
            ("features/undergrowth", Value::Switch(level >= 2)),
        ] {
            values.values.insert(path.into(), value);
        }
        let _ = self.turn_at(layer, Order::Add(values));
    }
    fn obey(&mut self, order: Order) -> Vec<Fault> {
        match order {
            Order::Load(all) => return self.load(all),
            Order::Add(mut all) => {
                let (world, faults) = parts(Order::Add(all.clone()).obey(self), &mut all);
                if world {
                    self.turns.push(Order::Add(all));
                }
                return faults;
            }
            _ => {}
        }
        let everything = matches!(&order, Order::Reset(path) if path.is_empty());
        let faults = order.obey(self);
        if everything || faults.iter().any(|f| f.why == Why::Unknown) {
            self.turns.push(order);
            return vec![];
        }
        faults
    }
    fn load(&mut self, mut all: Configuration) -> Vec<Fault> {
        // Camera and panels stay as the player likes them, unless it names them.
        let mut own = all.clone();
        for (path, value) in Configuration::of("", &mut self.comfort).values {
            own.values.entry(path).or_insert(value);
        }
        let (_, faults) = parts(Order::Load(own).obey(self), &mut all);
        self.turns.push(Order::Load(all));
        faults
    }
    pub fn new(opts: &Options, site: &'static Site, craft: &Shown) -> Self {
        let mut desk = Self {
            map: opts.map,
            seed: opts.seed,
            look: opts.look(),
            site,
            craft: craft.card,
            near: None,
            down: false,
            sealed: false,
            enter: None,
            tree: false,
            control: Default::default(),
            camera: chase(craft),
            eye: None,
            closer: 1.,
            above_water: None,
            brush: Default::default(),
            view: 0,
            drawing: Tuned::default(),
            settings: Configuration::default(),
            revision: 0,
            traces: false,
            dlss: None,
            learns: false,
            hud: !opts.no_hud,
            paused: false,
            weather: Tuned::new(Weather::of(opts.map)),
            time: Tuned::new(Time::of(site)),
            hall: Tuned::default(),
            skies: 0,
            outside: None,
            save_error: None,
            resume_error: None,
            fresh: None,
            reset: None,
            together: false,
            shared: opts.join.is_some() || opts.together,
            leaves: None,
            rescue: false,
            single_step: false,
            pointer: None,
            pressing: false,
            begin_stroke: false,
            physical_down: BTreeSet::new(),
            held: BTreeSet::new(),
            unsampled: BTreeSet::new(),
            pads: Pads::default(),
            released: false,
            fps: 0.,
            debt: 0,
            rate: 1.,
            sim_ms: 0.,
            timings: Default::default(),
            visibility: Default::default(),
            ticks: opts.ticks,
            ran: opts.ticks.unwrap_or(1. / STEP),
            picture: Tuned::new(Self::picture_for(opts.map, Upscale::Off)),
            comfort: Tuned::default(),
            turns: vec![],
            tuning: false,
            world: None,
        };
        if opts.quality() != desk.drawing.quality {
            desk.set("drawing/detail", Value::Number(opts.quality() as f64));
        }
        if opts.rays {
            desk.set("drawing/ray traced light", Value::Switch(true));
        }
        desk
    }
    pub fn lose_focus(&mut self) {
        self.physical_down.clear();
        self.pads.overlook(&self.comfort.gamepad);
        self.release();
    }
    pub fn release(&mut self) {
        self.control.throttle = 0.;
        self.control.steer = 0.;
        self.control.brake = false;
        self.control.handbrake = false;
        self.pressing = false;
        self.begin_stroke = false;
        self.held.clear();
        self.unsampled.clear();
        self.pads.release(&self.comfort.gamepad);
        self.released = true;
        self.pointer = None;
    }
    /// How far the land has its shape, m.
    pub fn sees(&self) -> f64 {
        (self.camera.range * 3.7).max(self.comfort.camera.sees)
    }
    pub fn speed(&self) -> f64 {
        self.time.speed
    }
    /// The next one of [`SPEEDS`], and from the slowest back to real time.
    pub fn slower(&self) -> (f64, &'static str) {
        let next = SPEEDS.into_iter().find(|s| s.0 < self.speed() - 1e-6);
        next.unwrap_or(SPEEDS[0])
    }
    /// As a player reads it.
    pub fn pace(&self) -> String {
        let known = SPEEDS.iter().find(|s| s.0 == self.speed());
        known.map_or_else(
            || format!("{:.0} %", 100. * self.speed()),
            |s| s.1.to_owned(),
        )
    }
    /// Turns something of the window itself.
    pub fn set(&mut self, path: &str, value: Value<String>) {
        for fault in self.turn(Order::Set(path.into(), value)) {
            eprintln!("{fault}");
        }
    }
    /// Changes the value that counts here, also where this world or scene has one of its own.
    pub fn set_in_force(&mut self, path: &str, value: Value<String>) {
        let here = self.map.scope(self.site);
        let found = self.settings.lookup(here, Layer::Scene, path);
        let layer = found.map_or(Layer::Game, |(layer, _)| layer);
        for fault in self.turn_at(layer, Order::Set(path.into(), value)) {
            eprintln!("{fault}");
        }
    }
    /// The sky of its own that the player wants, if any.
    pub fn passes(&self) -> Option<Passes> {
        let w = &*self.weather;
        w.passes.then_some(Passes {
            day: w.day,
            hour: w.hour / HOUR.one,
            pace: w.pace,
            turn: self.skies,
        })
    }
    /// Sets some weather by hand that waits as long as a sky of its own passes, as scripts
    /// want it.
    pub fn wait_with(&mut self, name: &str, value: Value<String>) {
        for fault in Order::Set(name.into(), value).obey(&mut self.weather) {
            eprintln!("{fault}");
        }
    }
    /// °C, and without what the way over K leaves in the last digits.
    pub fn celsius(&self) -> f64 {
        (unit::CELSIUS.shown(self.weather.air) * 1e9).round() / 1e9
    }
    pub fn wind(&self) -> Wind {
        Wind {
            speed: self.weather.wind,
            towards: self.weather.towards,
            ..self.map.wind
        }
    }
    /// A window learns about its card after loading the player's choices.
    /// Keep explicit choices, including Off, ahead of the card's default.
    pub fn offer_dlss(&mut self) {
        self.dlss = Some(false);
        let here = self.map.scope(self.site);
        anew(
            &mut self.picture,
            Self::picture_for(self.map, Upscale::DlssBalanced),
        );
        if let Some((_, value)) = self.settings.lookup(here, Layer::Scene, "picture/upscale") {
            let _ = Order::Set("upscale".into(), value.clone()).obey(&mut self.picture);
        }
    }
    /// Picture defaults for a map, setting the water body's measured optical class.
    fn picture_for(map: &Map, upscale: Upscale) -> Picture {
        // The lab's ray switch includes a bounce. Other renderers can
        // use ray shadows alone, including styles that shade their own sky.
        let mut picture = Picture {
            upscale,
            bounce: 1,
            ..Picture::default()
        };
        picture.water.kind = map.water;
        picture
    }
    /// Another map has another weather and water kind, but for what the player has turned.
    pub fn move_to(&mut self, map: &Map) {
        anew(&mut self.weather, Weather::of(map));
        let made = Self::picture_for(map, self.picture.made().upscale);
        anew(&mut self.picture, made);
    }
    /// Another experiment may begin slowed down, but for whoever has chosen a speed.
    pub fn settle(&mut self, site: &Site) {
        anew(&mut self.time, Time::of(site));
    }
    /// How the clock steps: by the time that has passed, unless somebody asked for
    /// fixed ticks on the command line.
    pub fn beat(&self) -> Rate {
        self.ticks.map_or(REAL, Rate::Fixed)
    }
    /// Sets out for another place.
    pub fn leave(&mut self, place: Place) -> Arc<Land> {
        let land = Arc::<Land>::default();
        self.leaves = Some((Instant::now(), place, land.clone()));
        land
    }
    /// Where the player is or already goes to, so that two steps in a row lead two places on.
    pub fn bound(&self) -> (&'static Map, &'static Site) {
        self.leaves
            .as_ref()
            .map_or((self.map, self.site), |(_, place, _)| *place)
    }
    /// The experiment before or after this one in the hall.
    pub fn step_aside(&mut self, step: isize) {
        // The benches are in the hall too, but nobody comes back from there by key.
        let (map, from) = self.bound();
        let mut site = from.beside(map, step);
        while site.show.is_none() && site != from {
            site = site.beside(map, step);
        }
        self.reset = Some((map, site));
    }
    /// Whether the player looks out of the eyes of the person they are.
    pub fn own_eyes(&self) -> bool {
        (self.craft.is_person() || self.craft.bench)
            && self.camera.following
            && self.camera.range < EYES
    }
    /// The place in the craft that the player looks out from.
    pub fn looks_out(&self) -> Option<&'static Eye> {
        self.eye.filter(|_| self.camera.following)
    }
    /// Whether they look out of a head, their own on foot or that of whoever drives.
    pub fn in_a_head(&self) -> bool {
        self.own_eyes()
            || self
                .looks_out()
                .is_some_and(|e| self.craft.eyes.last() == Some(e))
    }
    /// The views of a craft, in the order of the key C: from behind, out of it, and one that
    /// does not turn behind.
    fn view_of(&mut self, craft: &Card, number: usize) {
        self.look_from(number.checked_sub(1).and_then(|i| craft.eyes.get(i)));
        self.camera.align = craft.camera.behind && number <= craft.eyes.len();
        self.camera.following = true;
    }
    /// Each eye begins with the whole field of view.
    pub fn look_from(&mut self, eye: Option<&'static Eye>) {
        if std::mem::replace(&mut self.eye, eye) != eye {
            self.closer = 1.;
        }
    }
    /// Look from there, by the name that the panel gives it.
    pub fn view_from(&mut self, craft: &Card, name: &str) -> Result<()> {
        let names = iter::once("behind")
            .chain(craft.eyes.iter().map(|e| e.name))
            .chain(craft.camera.behind.then_some("orbit"));
        let Some(number) = names.clone().position(|n| n.eq_ignore_ascii_case(name)) else {
            let known = names.collect::<Vec<_>>().join(", ").to_lowercase();
            bail!("Nobody looks at {craft:?} from {name:?}. Choose one of {known}");
        };
        self.view_of(craft, number);
        Ok(())
    }
    /// From the free camera first back to how it followed before.
    fn next_view(&mut self) {
        if !std::mem::replace(&mut self.camera.following, true) {
            return;
        }
        let (eyes, behind) = (self.craft.eyes, self.craft.camera.behind);
        let now = match self.eye {
            Some(eye) => 1 + eyes.iter().position(|e| e == eye).unwrap_or(0),
            None if self.camera.align || !behind => 0,
            None => 1 + eyes.len(),
        };
        self.view_of(
            self.craft,
            (now + 1) % (1 + eyes.len() + usize::from(behind)),
        );
    }
    /// From the bottom to the top of the picture, rad.
    pub fn fov(&self) -> f64 {
        let like = &self.comfort.camera;
        if self.looks_out().is_some() {
            2. * ((0.5 * like.own_wide).tan() * self.closer).atan()
        } else if self.own_eyes() {
            like.own_wide
        } else {
            like.sees_wide
        }
    }
    /// How much slower the view turns under the hand when it is zoomed in.
    pub fn fine(&self) -> f64 {
        self.looks_out().map_or(1., |_| self.closer)
    }
    /// Shift means run. Keep the wheel vertical before egui smooths each axis,
    /// even on systems that have already turned Shift + wheel sideways.
    pub fn bind_wheel(ctx: &egui::Context) {
        ctx.options_mut(|options| {
            options.input_options.horizontal_scroll_modifier = egui::Modifiers::NONE;
            options.input_options.vertical_scroll_modifier |= egui::Modifiers::SHIFT;
        });
    }
    /// Come nearer by some steps of the wheel. The last one before a person's
    /// back goes into their head.
    pub fn zoom(&mut self, steps: f64) {
        if self.looks_out().is_some() {
            // There is no way to go, so it works as a pair of binoculars does.
            if steps < 0. && self.closer >= 1. {
                // And back out of it, to where the view from outside was left.
                self.look_from(None);
                return;
            }
            let closer = self.closer * Orbit::nearer(steps * self.comfort.camera.zooms);
            self.closer = closer.clamp(0.25, 1.);
            return;
        }
        let inside = self.own_eyes();
        let nearest = self.camera.range <= CLOSE;
        self.camera.zoom(steps * self.comfort.camera.zooms);
        if self.craft.is_person() && self.camera.following {
            self.camera.range = match (inside, self.camera.range) {
                (true, range) if range > NEAREST => 1.2,
                (false, range) if range < 1.1 => NEAREST,
                (_, range) => range,
            };
        } else if self.camera.following && nearest && steps > 0. {
            // The next step goes in through the window, to the seat.
            self.camera.range = CLOSE;
            if let Some(seat) = self.craft.eyes.last() {
                self.look_from(Some(seat));
            }
        }
    }
    pub fn cycle_tyre(&mut self) {
        let k = TYRES
            .iter()
            .position(|t| t.value == self.control.tyre)
            .expect("TYRES lists every kind");
        self.control.tyre = TYRES[(k + 1) % TYRES.len()].value;
    }
    pub fn clear_taps(&mut self) {
        self.unsampled.clear();
        self.pads.clear_flicks();
    }
    /// What the keys say, and those under the buttons of a pad.
    pub fn axes(&self, include_taps: bool) -> Controls {
        let down = |k| {
            self.held.contains(&k)
                || self.pads.held().any(|p| p == k)
                || (include_taps && self.unsampled.contains(&k))
        };
        let axis = |a, b, c, d| f64::from(down(a) || down(b)) - f64::from(down(c) || down(d));
        let chord = self.pads.handbrake() && rear_brake(self.craft);
        // Two feet: the gas, and the rear brake against it.
        let both = rear_brake(self.craft)
            && (down(Key::W) || down(Key::ArrowUp))
            && (down(Key::S) || down(Key::ArrowDown));
        Controls {
            throttle: if both {
                1.
            } else {
                axis(Key::W, Key::ArrowUp, Key::S, Key::ArrowDown)
            },
            // +Z is the nose, so +X is driver's left.
            steer: axis(Key::A, Key::ArrowLeft, Key::D, Key::ArrowRight),
            brake: down(Key::Space) && !chord,
            handbrake: chord || both || rear_brake(self.craft) && down(Key::B),
            help: self.comfort.help.for_driver(self.pads.drives()),
            keys: !self.pads.drives(),
            ..self.control
        }
    }
    /// What the hands do now.
    pub fn helm(&self) -> Helm {
        let held = self.held.iter().copied().chain(self.pads.held());
        Helm {
            controls: Controls {
                help: self.comfort.help.for_driver(self.pads.drives()),
                keys: !self.pads.drives(),
                handbrake: self.control.handbrake
                    || rear_brake(self.craft) && self.held.contains(&Key::B),
                ..self.control
            },
            look: [self.camera.yaw, self.camera.pitch],
            own_eyes: self.own_eyes(),
            lean: self.lean(),
            held: held.filter(|key| self.craft.keys.contains(key)).collect(),
            tapped: Keys::default(),
        }
    }
    /// The same with every key pressed since the last call held down.
    pub fn take_taps(&mut self) -> Option<Helm> {
        if self.unsampled.is_empty() && !self.pads.flicked() {
            return None;
        }
        let mine = |key: &&Key| self.craft.keys.contains(key);
        let tapped = self.unsampled.iter().filter(mine).copied().collect();
        let mut input = self.helm();
        input.tapped = tapped;
        // A replay drives the axes directly. Tapping just a craft key
        // must leave them where the driver put them.
        if self.pads.flicked() || !self.unsampled.iter().all(|k| self.craft.keys.contains(k)) {
            let keys = self.axes(true);
            let [throttle, steer] = self.pads.flicks([keys.throttle, keys.steer]);
            input.controls = Controls {
                throttle,
                steer,
                ..keys
            };
        }
        input.controls.handbrake |= rear_brake(self.craft) && tapped.has(Key::B);
        self.clear_taps();
        Some(input)
    }
    /// Hold exactly these keys of the craft down, for a replay.
    pub fn hold(&mut self, keys: impl IntoIterator<Item = Key>) {
        let before = std::mem::replace(&mut self.held, keys.into_iter().collect());
        self.unsampled.extend(
            self.held
                .difference(&before)
                .filter(|k| self.craft.keys.contains(k)),
        );
    }
    pub fn key(&mut self, key: Key, shift: bool) {
        match key {
            Key::Num1 | Key::Num2 | Key::Num3 | Key::Num4 | Key::Num5 | Key::Num6 => {
                let i = [
                    Key::Num1,
                    Key::Num2,
                    Key::Num3,
                    Key::Num4,
                    Key::Num5,
                    Key::Num6,
                ]
                .iter()
                .position(|k| *k == key)
                .expect("the list has the same six keys");
                self.brush.tool = TOOLS[i].value;
            }
            Key::P => self.paused = !self.paused,
            Key::Period => {
                self.paused = true;
                self.single_step = true;
            }
            Key::E if self.craft.is_person() => self.enter = self.near,
            Key::E if self.site.show.is_none() && !self.sealed => self.enter = Some(&PERSON),
            Key::M => self.set("time/slow motion", Value::Number(self.slower().0)),
            Key::A | Key::ArrowLeft if self.site.show.is_some() => self.step_aside(-1),
            Key::D | Key::ArrowRight if self.site.show.is_some() => self.step_aside(1),
            Key::Space if self.site.show.is_some() => self.rescue = true,
            Key::F | Key::L | Key::X | Key::T if !self.craft.switched_by(key) => {}
            Key::G if self.craft.hooks.is_empty() && !self.craft.is_person() => {}
            Key::G => self.tree = true,
            Key::F => self.control.four_wheel_drive = !self.control.four_wheel_drive,
            Key::L => self.control.low_gear = !self.control.low_gear,
            Key::X => self.control.diff_lock = !self.control.diff_lock,
            Key::T => self.cycle_tyre(),
            Key::V => self.view = (self.view + 1) % MODES.len() as u8,
            Key::H => self.hud = !self.hud,
            Key::F3 => self.timings.reset(),
            Key::C => self.next_view(),
            Key::R => {
                if shift {
                    self.reset = Some(self.bound());
                } else {
                    self.rescue = true;
                }
            }
            Key::OpenBracket => self.brush.radius = (self.brush.radius / 1.18).max(0.1),
            Key::CloseBracket => self.brush.radius = (self.brush.radius * 1.18).min(8.),
            _ => {}
        }
    }
    /// A key of the game goes down, on the keyboard or under a button of a pad.
    pub fn press(&mut self, code: Key, shift: bool) {
        let own = self.craft.keys.contains(&code);
        if (!self.paused || self.single_step)
            && (own
                || matches!(
                    code,
                    Key::W
                        | Key::A
                        | Key::S
                        | Key::D
                        | Key::ArrowUp
                        | Key::ArrowDown
                        | Key::ArrowLeft
                        | Key::ArrowRight
                        | Key::Space
                ))
        {
            self.unsampled.insert(code);
        }
        match code {
            // In a ship this key warps time, but not while it stands still.
            Key::Period if self.paused => self.key(code, false),
            _ if own => {}
            _ => self.key(code, shift),
        }
    }
    /// `taken` says which keys belong to a panel now.
    pub fn keyboard(
        &mut self,
        i: &egui::InputState,
        elapsed: f64,
        taken: impl Fn(Key, egui::Modifiers) -> bool,
        mut shortcut: impl FnMut(Key),
    ) {
        if !i.focused {
            self.lose_focus();
            return;
        }
        for event in &i.events {
            // One render interval can contain both loss and regain.
            if matches!(event, egui::Event::WindowFocused(false)) {
                self.lose_focus();
                continue;
            }
            if let egui::Event::Key {
                key,
                physical_key,
                pressed,
                modifiers,
                ..
            } = event
            {
                // Either hand can do it.
                let code = match physical_key.unwrap_or(*key) {
                    Key::ShiftRight => Key::ShiftLeft,
                    code => code,
                };
                if !pressed {
                    self.physical_down.remove(&code);
                    self.held.remove(&code);
                } else if self.physical_down.insert(code)
                    && !modifiers.command
                    && !modifiers.alt
                    && !taken(code, *modifiers)
                {
                    self.held.insert(code);
                    match code {
                        Key::Escape | Key::F1 | Key::F2 | Key::Backtick => shortcut(code),
                        Key::Tab if !modifiers.shift => shortcut(code),
                        _ => {
                            self.pads.follows(code);
                            self.press(code, modifiers.shift);
                        }
                    }
                }
            }
        }
        self.feel();
        self.control = self.axes(false);
        self.sticks(elapsed);
        let down = |k| f64::from(self.held.contains(&k) && !self.craft.keys.contains(&k));
        let x = down(Key::J) - down(Key::Semicolon);
        let z = down(Key::I) - down(Key::K);
        let vertical = down(Key::U) - down(Key::O);
        if x != 0. || z != 0. || vertical != 0. {
            let speed = (self.camera.range * 1.3).clamp(2., 250.)
                * self.comfort.camera.flies
                * if i.modifiers.shift { 5. } else { 1. };
            let d = elapsed.min(0.1) * speed;
            self.camera.fly(x * d, z * d, vertical * d);
        }
    }
    pub fn pointer(&mut self, ui: &egui::Ui, world: &egui::Response, blocked: bool) {
        self.begin_stroke = false;
        if blocked {
            self.pressing = false;
            self.pointer = None;
            return;
        }
        let here = world.hovered()
            || world.dragged()
            || world.clicked()
            || world.is_pointer_button_down_on();
        self.pointer = if here {
            ui.ctx().pointer_hover_pos().map(|p| {
                let px = ui.ctx().pixels_per_point();
                [(p.x * px) as f64, (p.y * px) as f64]
            })
        } else {
            None
        };
        let primary = PointerButton::Primary;
        if self.brush.tool != Tool::Drive && here {
            self.pressing =
                world.is_pointer_button_down_on() && ui.input(|i| i.pointer.button_down(primary));
            self.begin_stroke = (self.pressing || world.clicked_by(primary))
                && ui.input(|i| i.pointer.button_pressed(primary));
        } else {
            self.pressing = false;
        }
        let delta = world.drag_delta();
        let out = self.looks_out().is_some();
        if world.dragged_by(PointerButton::Middle) && !out {
            self.camera
                .pan(delta.x as f64, delta.y as f64, world.rect.height() as f64);
        } else if world.dragged_by(PointerButton::Secondary)
            || (self.brush.tool == Tool::Drive && world.dragged_by(PointerButton::Primary))
        {
            let turns = self.comfort.camera.turns * self.fine();
            self.camera
                .rotate(turns * delta.x as f64, turns * delta.y as f64);
        }
        if here {
            let scroll = ui.input(|i| i.smooth_scroll_delta().y as f64);
            if scroll != 0. {
                self.zoom(scroll / 35.);
            }
        }
    }
}

#[cfg(test)]
mod upscale_tests {
    use super::*;
    use clap::Parser;
    use oxel_ground_render::Upscale;

    #[test]
    fn picture_upscale_obeys_game_world_and_scene() {
        let options = Options::parse_from(["lab", "--headless"]);
        let site = options.site().unwrap();
        let mut field = crate::field::Field::new(options.map, site, 1, None);
        let mut desk = crate::game::Game::new(&options, site, &mut field).desk;
        assert_eq!(desk.picture.upscale, Upscale::Off);
        for (layer, choice, expected) in [
            (Layer::Game, "calm", Upscale::Calm),
            (Layer::World, "quality", Upscale::Quality),
            (Layer::Scene, "off", Upscale::Off),
            (Layer::Game, "performance", Upscale::Off),
        ] {
            let order = Order::Set("picture/upscale".into(), Value::Choice(choice.into()));
            assert!(desk.turn_at(layer, order).is_empty());
            assert_eq!(desk.picture.upscale, expected);
        }
        // The buttons change the scene that overrides the others, and nothing else.
        desk.set_in_force("picture/upscale", Value::Choice("balanced".into()));
        assert_eq!(desk.picture.upscale, Upscale::Balanced);
        let game = desk.settings.values.get("picture/upscale");
        assert_eq!(game, Some(&Value::Choice("performance".into())));
    }
}
