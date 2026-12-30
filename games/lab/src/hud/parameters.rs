//! The menu of all parameters, built from what the crates say of theirs. It turns them,
//! finds them, and keeps them as configurations.
//!
//! The keys that drive go on driving while it is open. Letters belong to it only while
//! somebody types, and the arrows while a line of it is chosen.
use super::{panels::list, *};
use crate::tuning::{self, Shelf};
use anyhow::Context as _;
use egui::{
    CursorIcon, EventFilter, Id, Modifiers, ScrollArea, TextEdit, UiBuilder,
    text::{CCursor, CCursorRange, LayoutJob, TextWrapping},
};
use oxel_ground::systems::params::{Board, Configuration, Kind, Layer, Order, Row, Scope, Value};
use std::{collections::BTreeSet, mem::take, ops::Range, path::PathBuf, sync::Arc};

const PITCH: f32 = 27.;
const GAP: f32 = 4.;
/// Columns of a line, from its right end: value, default and the way back to it.
const BACK: f32 = 22.;
const MADE: f32 = 66.;
const VALUE: f32 = 104.;
const SLIDER: f32 = 92.;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Tab {
    #[default]
    All,
    Changed,
    Saved,
}

/// A line of the list.
#[derive(Clone, PartialEq, Debug)]
enum Line {
    /// The path of a group, how deep it lies, which rows are in it and how many of
    /// them were turned.
    Group {
        path: String,
        depth: usize,
        rows: usize,
        changed: usize,
        open: bool,
    },
    Row {
        row: usize,
        depth: usize,
    },
    /// A configuration on the shelf.
    Saved(usize),
    /// One value of the configuration above it: its path, what is in it, and now.
    Holds {
        path: String,
        value: String,
        now: String,
        same: bool,
    },
    Note(String),
}

/// Somebody types a value for this path. It began as `was`.
#[derive(Debug)]
struct Typing {
    path: String,
    words: String,
    was: String,
}
/// What was done last or why it was not, and how the world was before, if there is a way back.
#[derive(Debug)]
struct Said {
    text: String,
    good: bool,
    before: Option<Configuration>,
}
impl Said {
    fn new(text: impl Into<String>, good: bool) -> Self {
        Self {
            text: text.into(),
            good,
            before: None,
        }
    }
}

#[derive(Default)]
pub struct Menu {
    layer: Layer,
    place: Scope<'static>,
    settings: Configuration,
    revision: u64,
    tab: Tab,
    words: String,
    /// All parameters of both sides, and what the world was when it was read.
    board: Board,
    world: Option<Arc<crate::field::Tunings>>,
    /// Which state of those of the window is in it.
    window: [u64; 5],
    lines: Vec<Line>,
    /// The lines are not those of now.
    stale: bool,
    open: BTreeSet<String>,
    /// The line with the keyboard, by its place, and whether to scroll there.
    chosen: Option<usize>,
    reveal: bool,
    /// Points of the list above the first that shows.
    scrolled: f32,
    typing: Option<Typing>,
    /// Its box was in the last picture, or opens in the next one.
    typed: bool,
    /// A value under the hand, before it is rounded.
    pulled: f64,
    shelf: Option<Shelf>,
    /// The name to save under, and the one that was loaded or saved last.
    name: String,
    current: Option<Configuration>,
    /// By their files, since the others move when one comes or goes.
    compared: Option<PathBuf>,
    /// Asked once whether to delete it.
    doomed: Option<PathBuf>,
    said: Option<Said>,
    /// Put the keyboard into the search in the next frame.
    seek: bool,
    /// Where a caret stands in the field that opened now.
    fresh: bool,
}

fn seek() -> Id {
    Id::unique("search of the parameters")
}
fn field() -> Id {
    Id::unique("value of a parameter")
}
fn title() -> Id {
    Id::unique("name of a configuration")
}
fn capital(name: &str) -> String {
    let mut letters = name.chars();
    letters
        .next()
        .map(|c| c.to_uppercase().chain(letters).collect())
        .unwrap_or_default()
}
/// `boat/engine/total power` as people read it.
fn crumbs(path: &str) -> String {
    path.split('/')
        .map(capital)
        .collect::<Vec<_>>()
        .join("  /  ")
}
/// Settings of an older version that are gone for good.
fn lost(paths: &[String]) -> String {
    let names: Vec<_> = paths.iter().filter_map(|p| p.rsplit('/').next()).collect();
    let are = if names.len() == 1 {
        "setting is"
    } else {
        "settings are"
    };
    format!("{} {are} gone: {}.", names.len(), names.join("; "))
}
/// A value without its unit.
fn figure<P>(row: &Row<P>, value: &Value) -> String {
    match value {
        Value::Switch(on) => if *on { "On" } else { "Off" }.to_owned(),
        Value::Choice(name) => capital(name),
        Value::Number(x) => {
            let shown = row.spec.unit.shown(*x);
            let digits = row.decimals();
            // Something small that was typed must not look like zero.
            let tiny = shown != 0. && shown.abs() < 0.5 * 10_f64.powi(-(digits as i32));
            if tiny {
                format!("{shown:.1e}")
            } else {
                format!("{shown:.digits$}")
            }
        }
    }
}
/// What stands before the name of a parameter.
fn group(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |p| p.0)
}
/// Where a value stands on its slider.
fn share<P>(row: &Row<P>, x: f64) -> f64 {
    let [low, high] = row.usual();
    let at = if row.spec.wide() {
        (x / low).ln() / (high / low).ln()
    } else {
        (x - low) / (high - low)
    };
    at.clamp(0., 1.)
}
fn at_share<P>(row: &Row<P>, t: f64) -> f64 {
    let [low, high] = row.usual();
    if row.spec.wide() {
        low * (high / low).powf(t)
    } else {
        low + (high - low) * t
    }
}
/// To a whole number of steps in the unit that shows, so that people meet round numbers.
fn round<P>(row: &Row<P>, x: f64) -> f64 {
    // Whole steps in what people read, or 80 °C becomes 81.85 °C.
    let (unit, step) = (row.spec.unit, row.step() / row.spec.unit.one);
    let shown = unit.shown(x);
    // Far above its default a step is too fine to see.
    let size = shown.abs().max(1e-300).log10().floor();
    let step = if row.spec.wide() {
        step.max(10_f64.powf(size - 2.))
    } else {
        step
    };
    let [low, high] = row.spec.range;
    unit.si((shown / step).round() * step).clamp(low, high)
}

impl Menu {
    /// Looks for these words, as if somebody had typed them.
    pub fn search(&mut self, words: &str) {
        self.words = words.to_owned();
        (self.stale, self.chosen, self.tab) = (true, None, Tab::All);
    }
    /// It opens with the keyboard in its search.
    pub(super) fn show(&mut self, craft: &str) {
        self.seek = true;
        self.stale = true;
        self.doomed = None;
        if self.open.is_empty() {
            self.open.insert(craft.to_owned());
        }
    }
    pub(super) fn seek(&mut self) {
        self.seek = true;
    }
    /// The keyboard goes back to the craft.
    pub(super) fn leave(&mut self, ctx: &Context) {
        self.chosen = None;
        self.typing = None;
        ctx.memory_mut(|m| [seek(), field(), title()].map(|id| m.surrender_focus(id)));
    }
    /// Whether a key that went down is for the menu and not for the craft.
    pub(super) fn takes(&self, key: Key, writes: bool) -> bool {
        let function = matches!(key, Key::F1 | Key::F2 | Key::F3 | Key::Escape);
        let moves = matches!(
            key,
            Key::ArrowUp
                | Key::ArrowDown
                | Key::ArrowLeft
                | Key::ArrowRight
                | Key::Enter
                | Key::Backspace
                | Key::Delete
        );
        !function && (writes || moves && self.chosen.is_some())
    }
    /// The way out, one step at a time. Whether there was still something to leave.
    pub(super) fn back(&mut self, ctx: &Context) -> bool {
        if self.typing.take().is_some() || self.doomed.take().is_some() {
            ctx.memory_mut(|m| m.surrender_focus(field()));
            return true;
        }
        let looked = !self.words.is_empty();
        self.words.clear();
        self.stale = true;
        looked
    }

    fn listen(&mut self, d: &mut Desk) {
        let other = match (&self.world, &d.world) {
            (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
            (None, None) => false,
            _ => true,
        };
        // The size of the panels has keys of its own.
        let [picture, comfort, weather, time, hall] = &mut self.window;
        let turned = d.picture.news(picture)
            | d.comfort.news(comfort)
            | d.weather.news(weather)
            | d.time.news(time)
            | d.hall.news(hall);
        if other || turned || self.revision != d.revision || self.board.rows.is_empty() {
            self.revision = d.revision;
            self.place = d.map.scope(d.site);
            self.settings.clone_from(&d.settings);
            self.world.clone_from(&d.world);
            self.board = Board::default();
            self.board.read(d);
            // Reference integrator overrides are for captures. The player
            // chooses the whole mode with drawing/ray traced light.
            self.board.rows.retain(|row| {
                !matches!(
                    row.path.as_str(),
                    "picture/bounce samples" | "picture/reuse bounce" | "picture/filter bounce"
                )
            });
            if let Some(world) = &self.world {
                self.board.rows.extend_from_slice(&world.board.rows);
            }
        } else if !self.stale {
            return;
        }
        if !self.settings.worlds.is_empty() {
            for row in &mut self.board.rows {
                let layer = if self.tab == Tab::Saved {
                    Layer::Scene
                } else {
                    self.layer
                };
                self.settings.show(self.place, layer, row);
            }
        }
        self.lines = self.compose();
        self.stale = false;
        if let Some(i) = self.chosen {
            self.chosen = (!self.lines.is_empty()).then(|| i.min(self.lines.len() - 1));
        }
    }
    /// All as a configuration, once the world has said how it stands.
    fn now(&self, name: &str) -> anyhow::Result<Configuration> {
        let world = self
            .world
            .as_ref()
            .context("The world is still being made. Try again in a moment.")?;
        if self.settings.worlds.is_empty() {
            return Ok(tuning::changed(&self.board.rows, &world.asked, name));
        }
        let mut saved = self.settings.clone();
        saved.name = name.to_owned();
        Ok(saved)
    }
    /// The way back to here. It names what else would stay as it is.
    fn back_here(&self) -> anyhow::Result<Configuration> {
        let mut all = self.now("")?;
        for row in self.board.rows.iter().filter(|r| tuning::personal(&r.path)) {
            let mut base = row.clone();
            if !all.worlds.is_empty() {
                all.show(self.place, Layer::Game, &mut base);
            }
            all.values.insert(row.path.clone(), tuning::owned(base.now));
        }
        Ok(all)
    }
    fn changed(&self, row: &Row) -> bool {
        if self.layer == Layer::Game {
            return row.differs();
        }
        self.settings
            .lookup(self.place, self.layer, &row.path)
            .is_some_and(|(layer, _)| layer == self.layer)
    }
    fn compose(&self) -> Vec<Line> {
        let rows = &self.board.rows;
        let words = self.words.trim();
        let mut lines = vec![];
        let said = |name: &str| {
            let name = name.to_lowercase();
            words
                .split_whitespace()
                .all(|w| name.contains(&w.to_lowercase()))
        };
        let shelf = self.shelf.iter().flat_map(|s| s.all.iter().enumerate());
        let saved = shelf.filter(|(_, s)| said(&s.what.name));
        if self.tab == Tab::Saved {
            for (i, s) in saved {
                lines.push(Line::Saved(i));
                if self.compared.as_ref() == Some(&s.file) {
                    self.compare(&s.what, &mut lines);
                }
            }
            if lines.is_empty() {
                let note = if words.is_empty() {
                    "Nothing is saved yet. Turn something, give it a name below and save it."
                } else {
                    "No configuration has this name."
                };
                lines.push(Line::Note(note.into()));
            }
            for name in self.shelf.iter().flat_map(|s| &s.broken) {
                lines.push(Line::Note(format!("{name} cannot be read")));
            }
            return lines;
        }
        let kept = |row: &Row| self.tab == Tab::All || self.changed(row);
        if words.is_empty() && self.tab == Tab::All {
            self.tree(&mut lines);
            return lines;
        }
        // The best come first, each under the group that it is in.
        lines.extend(
            saved
                .filter(|_| !words.is_empty())
                .map(|(i, _)| Line::Saved(i)),
        );
        let found: Vec<usize> = self
            .board
            .search(words)
            .filter(|r| kept(r))
            .filter_map(|r| rows.iter().position(|o| std::ptr::eq(o, r)))
            .collect();
        let mut groups: Vec<&str> = vec![];
        for &i in &found {
            if !groups.contains(&group(&rows[i].path)) {
                groups.push(group(&rows[i].path));
            }
        }
        for path in groups {
            let mine = || found.iter().filter(|i| group(&rows[**i].path) == path);
            lines.push(Line::Group {
                path: path.to_owned(),
                depth: 0,
                rows: mine().count(),
                changed: mine().filter(|i| self.changed(&rows[**i])).count(),
                open: true,
            });
            lines.extend(mine().map(|&row| Line::Row { row, depth: 1 }));
        }
        if lines.is_empty() {
            lines.push(Line::Note(match (self.tab, words.is_empty()) {
                (Tab::Changed, true) => "Everything stands at its default.".into(),
                (Tab::Changed, false) => format!("Nothing that was changed goes by “{words}”."),
                _ => format!("Nothing goes by “{words}”. Try a unit, or a part of a name."),
            }));
        }
        lines
    }
    /// Groups that fold, in the order of the crates.
    fn tree(&self, lines: &mut Vec<Line>) {
        let rows = &self.board.rows;
        let mut last = "";
        for (i, row) in rows.iter().enumerate() {
            let here = group(&row.path);
            let ends = here.match_indices('/').map(|(k, _)| k);
            let mut seen = true;
            let mut depth = 0;
            for end in ends.chain([here.len()]).filter(|_| !here.is_empty()) {
                let path = &here[..end];
                let within = |p: &str| {
                    p.strip_prefix(path)
                        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
                };
                let open = self.open.contains(path);
                if seen && !within(last) {
                    let all: Range<usize> = i..rows[i..]
                        .iter()
                        .position(|r| !within(group(&r.path)))
                        .map_or(rows.len(), |n| i + n);
                    lines.push(Line::Group {
                        path: path.to_owned(),
                        depth,
                        rows: all.len(),
                        changed: rows[all].iter().filter(|r| self.changed(r)).count(),
                        open,
                    });
                }
                seen &= open;
                depth += 1;
            }
            if seen {
                lines.push(Line::Row { row: i, depth });
            }
            last = here;
        }
    }
    /// What a configuration would change, and what it would put back.
    fn compare(&self, what: &Configuration, lines: &mut Vec<Line>) {
        let what = what.resolved(self.place);
        let rows = &self.board.rows;
        let find = |path: &str| rows.iter().find(|r| r.path == path);
        let from = lines.len();
        for (path, value) in &what.values {
            let row = find(path);
            let shown = |row: &Row, v: &Value| {
                let sign = row.spec.unit.sign;
                let gap = if sign.is_empty() { "" } else { " " };
                format!("{}{gap}{sign}", figure(row, v))
            };
            let value = match (row, value) {
                (Some(row), Value::Number(x)) => shown(row, &Value::Number(*x)),
                (_, Value::Number(x)) => x.to_string(),
                (_, Value::Switch(on)) => if *on { "On" } else { "Off" }.to_owned(),
                (_, Value::Choice(name)) => capital(name),
            };
            let now = row.map_or("not in this game".into(), |r| shown(r, &r.now));
            lines.push(Line::Holds {
                path: path.clone(),
                same: value == now,
                value,
                now,
            });
        }
        for row in rows.iter().filter(|r| r.differs()) {
            if !what.values.contains_key(&row.path) && !tuning::personal(&row.path) {
                lines.push(Line::Holds {
                    path: row.path.clone(),
                    value: "Default".into(),
                    now: row.to_string(),
                    same: false,
                });
            }
        }
        if lines.len() == from {
            lines.push(Line::Note("Everything in it stands at its default.".into()));
        }
    }

    fn set(&mut self, d: &mut Desk, i: usize, value: Value) {
        let row = &self.board.rows[i];
        let value = match value {
            Value::Number(x) if x.is_nan() => return,
            Value::Number(x) => {
                let [low, high] = row.spec.range;
                Value::Number(x.clamp(low, high))
            }
            other => other,
        };
        if row.now != value || self.layer != Layer::Game && !self.changed(row) {
            self.put(d, i, value);
        }
    }
    fn put(&mut self, d: &mut Desk, row: usize, value: Value) {
        let row = &mut self.board.rows[row];
        // It shows at once, and the world says so a tick later.
        row.now = value;
        let value = match value {
            Value::Switch(on) => Value::Switch(on),
            Value::Number(x) => Value::Number(x),
            Value::Choice(name) => Value::Choice(name.to_owned()),
        };
        // The range is met, so nothing can fail.
        let _ = d.turn_at(self.layer, Order::Set(row.path.clone(), value));
        self.said = None;
    }
    /// The next value in one direction, `by` steps away.
    fn step(&mut self, d: &mut Desk, i: usize, by: f64) {
        let row = &self.board.rows[i];
        let next = match row.now {
            Value::Switch(_) => Value::Switch(by > 0.),
            Value::Choice(name) => {
                let Kind::Choice(all) = row.kind else { return };
                let at = all.iter().position(|o| *o == name).unwrap_or(0) as isize;
                let next = (at + by.signum() as isize).rem_euclid(all.len() as isize);
                Value::Choice(all[next as usize])
            }
            Value::Number(x) => {
                let step = row.step().max((round(row, x) - x).abs());
                Value::Number(round(row, x + by * step))
            }
        };
        self.set(d, i, next);
    }
    fn reset(&mut self, d: &mut Desk, path: &str) {
        for row in &mut self.board.rows {
            let rest = row.path.strip_prefix(path);
            if path.is_empty() || rest.is_some_and(|r| r.is_empty() || r.starts_with('/')) {
                row.now = row.made;
            }
        }
        let _ = d.turn_at(self.layer, Order::Reset(path.to_owned()));
        (self.said, self.stale) = (None, true);
    }
    fn say(&mut self, done: anyhow::Result<String>) {
        self.said = Some(match done {
            Ok(text) => Said::new(text, true),
            Err(why) => Said::new(format!("{why:#}"), false),
        });
        self.stale = true;
    }
    /// With `add` whatever it does not name stays as it is.
    /// `gone` are paths of an older version that lead nowhere now.
    fn load(&mut self, d: &mut Desk, what: &Configuration, gone: &[String], add: bool) {
        let before = match self.back_here() {
            Ok(before) => before,
            Err(why) => return self.say(Err(why)),
        };
        // What does not fit is counted below, on both sides at once.
        let _ = d.turn(if add {
            Order::Add(what.clone())
        } else {
            Order::Load(what.clone())
        });
        let find = |path: &str| self.board.rows.iter().find(|r| r.path == path);
        let (mut unknown, mut cut) = (vec![], 0);
        let active = what.resolved(self.place);
        for (path, value) in &active.values {
            match (find(path), value) {
                (None, _) => unknown.push(path.as_str()),
                (Some(row), Value::Number(x)) => {
                    cut += usize::from(!(row.spec.range[0]..=row.spec.range[1]).contains(x));
                }
                _ => {}
            }
        }
        let done = if add { "added to the rest" } else { "loaded" };
        let mut text = format!("“{}” is {done}.", what.name);
        if let Some(first) = unknown.first() {
            let more = match unknown.len() {
                1 => String::new(),
                n => format!(" and {} more", n - 1),
            };
            text += &format!(" This game has no {first}{more}.");
        }
        if cut > 0 {
            text += &format!(" {cut} went to the end of their range.");
        }
        // Last, as this can be long.
        if !gone.is_empty() {
            text += &format!(" {}", lost(gone));
        }
        if add {
            self.current = None;
        } else {
            self.name.clone_from(&what.name);
            self.current = Some(what.clone());
        }
        self.said = Some(Said {
            text,
            good: unknown.is_empty() && gone.is_empty() && cut == 0,
            before: Some(before),
        });
        self.stale = true;
    }
    fn save(&mut self) {
        let what = match self.now(self.name.trim()) {
            Ok(what) => what,
            Err(why) => return self.say(Err(why)),
        };
        let shelf = self.shelf.get_or_insert_with(Shelf::home);
        let done = shelf.save(&what);
        if done.is_ok() {
            self.current = Some(what.clone());
        }
        self.say(done.map(|()| format!("“{}” is saved, {}.", what.name, count(what.len()))));
    }
    /// The keys of the list. The craft does not get them.
    fn keys(&mut self, ui: &Ui, d: &mut Desk) {
        let pressed = |key| ui.input(|i| i.key_pressed(key));
        let shift = ui.input(|i| i.modifiers.shift);
        let writes = ui.ctx().text_edit_focused();
        if self.typing.is_some() {
            return;
        }
        if writes {
            // From the search down into what it found.
            if ui.memory(|m| m.has_focus(seek()))
                && (pressed(Key::ArrowDown) || pressed(Key::Enter))
            {
                self.chosen = self.next(None, 1);
                self.reveal = true;
                ui.memory_mut(|m| m.surrender_focus(seek()));
            }
            return;
        }
        let Some(at) = self.chosen else { return };
        for (key, way) in [(Key::ArrowDown, 1), (Key::ArrowUp, -1)] {
            if pressed(key) {
                match self.next(Some(at), way) {
                    Some(i) => self.chosen = Some(i),
                    // Above the first line is the search.
                    None if way < 0 => (self.chosen, self.seek) = (None, true),
                    None => {}
                }
                self.reveal = true;
                return;
            }
        }
        let fast = if shift { 10. } else { 1. };
        match self.lines.get(at).cloned() {
            Some(Line::Row { row, .. }) => {
                if pressed(Key::ArrowRight) {
                    self.step(d, row, fast);
                } else if pressed(Key::ArrowLeft) {
                    self.step(d, row, -fast);
                } else if pressed(Key::Enter) {
                    self.enter(d, row);
                } else if pressed(Key::Backspace) || pressed(Key::Delete) {
                    let path = self.board.rows[row].path.clone();
                    self.reset(d, &path);
                }
            }
            Some(Line::Group { path, open, .. }) if self.folds() => {
                let turn = pressed(Key::Enter)
                    || pressed(Key::ArrowRight) && !open
                    || pressed(Key::ArrowLeft) && open;
                if turn {
                    self.fold(&path, open);
                }
            }
            Some(Line::Saved(i)) if pressed(Key::Enter) => {
                if let Some(s) = self.shelf.as_ref().and_then(|s| s.all.get(i)) {
                    let (what, gone) = (s.what.clone(), s.gone.clone());
                    self.load(d, &what, &gone, false);
                }
            }
            _ => {}
        }
    }
    fn folds(&self) -> bool {
        self.tab == Tab::All && self.words.trim().is_empty()
    }
    fn fold(&mut self, path: &str, open: bool) {
        if open {
            self.open.remove(path);
        } else {
            self.open.insert(path.to_owned());
        }
        self.stale = true;
    }
    /// The next line that does something. In a search the groups are only titles.
    fn next(&self, from: Option<usize>, way: isize) -> Option<usize> {
        let folds = self.folds();
        let mut i = from.map_or(-1, |i| i as isize);
        loop {
            i += way;
            match self.lines.get(usize::try_from(i).ok()?)? {
                Line::Row { .. } | Line::Saved(_) => return Some(i as usize),
                Line::Group { .. } if folds => return Some(i as usize),
                _ => {}
            }
        }
    }
    /// Turn a switch, or type a number.
    fn enter(&mut self, d: &mut Desk, i: usize) {
        let row = &self.board.rows[i];
        match row.now {
            Value::Number(_) => {
                let was = figure(row, &row.now);
                self.typing = Some(Typing {
                    path: row.path.clone(),
                    words: was.clone(),
                    was,
                });
                // The wheel may have taken the line out of sight.
                (self.fresh, self.typed, self.reveal) = (true, true, true);
            }
            Value::Switch(on) => self.set(d, i, Value::Switch(!on)),
            Value::Choice(_) => self.step(d, i, 1.),
        }
    }
    /// Takes what was typed. Only a look at a value does not round it.
    fn finish(&mut self, d: &mut Desk) {
        self.fresh = false;
        let Some(Typing { path, words, was }) = self.typing.take() else {
            return;
        };
        let Some(k) = self.board.rows.iter().position(|r| r.path == path) else {
            return;
        };
        let row = self.board.rows[k].clone();
        let Some(x) = tuning::typed(&words, &row).filter(|_| words != was) else {
            return;
        };
        let [low, high] = row.spec.range;
        // Also the value that stands there: the same hour again begins the day again.
        self.put(d, k, Value::Number(x.clamp(low, high)));
        if !(low..=high).contains(&x) {
            let ends = [low, high].map(|x| figure(&row, &Value::Number(x)));
            let sign = row.spec.unit.sign;
            let text = format!("It goes from {} to {} {sign}.", ends[0], ends[1]);
            self.said = Some(Said::new(text, false));
        }
    }
}
fn count(n: usize) -> String {
    match n {
        0 => "all at the default".into(),
        1 => "1 value".into(),
        n => format!("{n} values"),
    }
}
/// A line of text to write in, in the colours of the panels. Whether it changed and
/// whether Enter ended it.
fn write(ui: &mut Ui, r: Rect, id: Id, text: &mut String, hint: &'static str) -> [bool; 2] {
    let focused = ui.memory(|m| m.has_focus(id));
    let p = ui.painter();
    p.rect_filled(r, 5, Color::from_rgb(8, 13, 15));
    let edge = if focused { AMBER } else { LINE };
    p.rect_stroke(r, 5, Stroke::new(1., edge), StrokeKind::Inside);
    if text.is_empty() {
        super::text(
            p,
            r.left_center() + vec2(8., 0.),
            A::LEFT_CENTER,
            hint,
            12.,
            DIM,
        );
    }
    let mut inner = ui.new_child(UiBuilder::new().max_rect(r.shrink2(vec2(8., 4.))));
    let visuals = inner.visuals_mut();
    visuals.selection.bg_fill = Color::from_rgb(112, 78, 28);
    visuals.text_cursor.stroke = Stroke::new(1.5, AMBER);
    let edit = TextEdit::singleline(text)
        .id(id)
        .frame(egui::Frame::NONE)
        .margin(egui::Margin::ZERO)
        .font(FontId::proportional(12.))
        .text_color(PAPER)
        .align(A::LEFT_CENTER)
        .desired_width(r.width() - 16.)
        .char_limit(80)
        .event_filter(EventFilter {
            horizontal_arrows: true,
            vertical_arrows: true,
            escape: true,
            tab: false,
        });
    let out = inner.put(r.shrink2(vec2(8., 4.)), edit);
    let ended = out.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    [out.changed(), ended]
}
/// A small button with a drawing in it.
fn small(
    ui: &Ui,
    r: Rect,
    id: impl std::hash::Hash + std::fmt::Debug,
    what: Icon,
    tip: &str,
) -> bool {
    let res = action(ui, r, id);
    let colour = if res.hovered() { AMBER } else { DIM };
    icon(ui.painter(), what, r.center(), 14., colour);
    let clicked = res.clicked();
    res.on_hover_text(tip);
    clicked
}

impl Hud {
    /// The menu, in `r`.
    pub(super) fn parameters(&mut self, ui: &mut Ui, r: Rect, d: &mut Desk) {
        let menu = &mut self.menu;
        if menu.shelf.is_none() {
            let mut shelf = Shelf::home();
            shelf.read();
            menu.shelf = Some(shelf);
        }
        menu.listen(d);
        menu.keys(ui, d);
        menu.listen(d);
        let x = r.left() + 15.;
        let w = r.right() - x - (x - r.left());
        let top = r.top() + 44.;

        // The search and what it looks through.
        let find = bounds(x, top, w, PITCH + GAP);
        let [changed, _] = write(
            ui,
            find,
            seek(),
            &mut menu.words,
            "Search names, units and what they do     Ctrl F",
        );
        if changed {
            (menu.stale, menu.chosen) = (true, None);
        }
        if take(&mut menu.seek) {
            ui.memory_mut(|m| m.request_focus(seek()));
        }
        if !menu.words.is_empty() {
            let side = find.height() - 2. * GAP;
            let end = bounds(find.right() - side - GAP, find.top() + GAP, side, side);
            if small(ui, end, "clear the search", Icon::Close, "Clear") {
                menu.words.clear();
                (menu.stale, menu.seek) = (true, true);
            }
        }
        let differ = menu.board.rows.iter().filter(|r| menu.changed(r)).count();
        let saved = menu.shelf.as_ref().map_or(0, |s| s.all.len());
        let tabs = [
            (Tab::All, format!("All  {}", menu.board.rows.len())),
            (Tab::Changed, format!("Changed  {differ}")),
            (Tab::Saved, format!("Configurations  {saved}")),
        ];
        let mut left = x;
        for ((tab, caption), wide) in tabs.into_iter().zip([0.25, 0.32, 0.43]) {
            let b = bounds(left, find.bottom() + GAP, wide * w - GAP, PITCH - 2.);
            left += wide * w;
            if chip(ui, b, ("tab", wide.to_bits()), &caption, menu.tab == tab) {
                (menu.tab, menu.stale, menu.chosen) = (tab, true, None);
                menu.doomed = None;
            }
        }
        let top = if menu.tab == Tab::Saved {
            top
        } else {
            let mut left = x;
            let layers = [
                (Layer::Game, "Game"),
                (Layer::World, "World"),
                (Layer::Scene, "Scene"),
            ];
            let width = (w - BACK) / (layers.len() + crate::drive::DETAIL.len()) as f32;
            let y = find.bottom() + 2. * GAP + PITCH;
            for (layer, caption) in layers {
                let b = bounds(left, y, width - GAP, PITCH - GAP);
                if chip(ui, b, ("scope", caption), caption, menu.layer == layer) {
                    menu.finish(d);
                    menu.layer = layer;
                    menu.stale = true;
                }
                left += width;
            }
            left += BACK;
            for (i, caption) in crate::drive::DETAIL.iter().enumerate() {
                let b = bounds(left + GAP, y, width - GAP, PITCH - GAP);
                if chip(ui, b, ("preset", i), caption, false) {
                    menu.finish(d);
                    d.preset(i, menu.layer);
                    menu.said = Some(Said::new(
                        format!(
                            "{caption} detail, clouds and undergrowth applied to {:?}.",
                            menu.layer
                        ),
                        true,
                    ));
                }
                left += width;
            }
            top + PITCH + 2.
        };
        menu.listen(d);

        let foot = if menu.tab == Tab::Saved { 74. } else { 108. };
        // What the grey numbers are.
        if menu.tab != Tab::Saved {
            let at = pos2(x + w - BACK - GAP, top + 73.);
            let active = at.x - MADE - VALUE - SLIDER - BACK;
            let place = format!("{} / {}", menu.place.world, menu.place.scene);
            let mut job = LayoutJob::simple_singleline(place, FontId::proportional(10.), DIM);
            job.wrap = TextWrapping::truncate_at_width(active - x - 2. * BACK);
            let line = ui.painter().layout_job(job);
            ui.painter()
                .galley(pos2(x + GAP, at.y - line.size().y * 0.5), line, DIM);
            text(
                ui.painter(),
                pos2(active, at.y),
                A::RIGHT_CENTER,
                "Active",
                10.,
                DIM,
            );
            text(
                ui.painter(),
                pos2(x + w * 0.5, at.y),
                A::LEFT_CENTER,
                "Apply quality preset",
                10.,
                DIM,
            );
            text(ui.painter(), at, A::RIGHT_CENTER, "Default", 10., DIM);
        }
        let view = Rect::from_min_max(pos2(x, top + 82.), pos2(r.right() - GAP, r.bottom() - foot));
        let wide = w;
        let lines = take(&mut menu.lines);
        let mut pointed = None;
        let mut inside = list(ui, view, "parameters");
        let mut area = ScrollArea::vertical().auto_shrink(false).animated(false);
        if take(&mut menu.reveal)
            && let Some(at) = menu.chosen
        {
            let now = menu.scrolled;
            let line = at as f32 * PITCH;
            let best = now.clamp(
                (line + 2. * PITCH - view.height()).max(0.),
                (line - PITCH).max(0.),
            );
            if best != now {
                area = area.vertical_scroll_offset(best);
            }
        }
        let shown = area
            .id_salt("lines")
            .show_rows(&mut inside, PITCH, lines.len(), |ui, seen| {
                for i in seen {
                    let (r, _) = ui.allocate_exact_size(vec2(wide, PITCH), Sense::hover());
                    if menu.line(ui, r, &lines[i], i, d) {
                        pointed = Some(i);
                    }
                }
            });
        menu.scrolled = shown.state.clamped_offset().y;
        if !take(&mut menu.typed) && menu.typing.is_some() {
            // Its line is out of sight, so nobody types there any more.
            menu.finish(d);
            ui.memory_mut(|m| m.surrender_focus(field()));
        }
        let about = pointed.or(menu.chosen).and_then(|i| lines.get(i).cloned());
        // Unless something in it was turned, these are still the lines.
        if menu.lines.is_empty() {
            menu.lines = lines;
        }
        let p = ui.painter();
        let rule = r.bottom() - foot + 5.;
        p.line_segment([pos2(x, rule), pos2(x + w, rule)], Stroke::new(1., LINE));
        let foot = Rect::from_min_max(pos2(x, rule + 7.), pos2(x + w, r.bottom() - 12.));
        if menu.tab == Tab::Saved {
            menu.saving(ui, foot, d);
        } else {
            menu.about(ui, foot, about.as_ref(), differ, d);
        }
    }
}
impl Menu {
    /// Draws one line. Whether the pointer is on it.
    fn line(&mut self, ui: &mut Ui, r: Rect, line: &Line, i: usize, d: &mut Desk) -> bool {
        let over = ui.rect_contains_pointer(r);
        let p = ui.painter().clone();
        let here = self.chosen == Some(i);
        if here {
            p.rect_filled(r.shrink2(vec2(0., 1.)), 4, Color::from_rgb(35, 46, 50));
            p.rect_stroke(
                r.shrink2(vec2(0., 1.)),
                4,
                Stroke::new(1., Color::from_rgb(120, 92, 48)),
                StrokeKind::Inside,
            );
        } else if over && !matches!(line, Line::Note(_)) {
            p.rect_filled(r.shrink2(vec2(0., 1.)), 4, Color::from_rgb(25, 34, 38));
        }
        match line {
            Line::Group {
                path,
                depth,
                rows,
                changed,
                open,
            } => {
                let folds = self.folds();
                if folds && action(ui, r, ("group", path)).clicked() {
                    self.fold(path, *open);
                    self.chosen = Some(i);
                }
                let left = r.left() + 14. * *depth as f32;
                let mut at = left + 6.;
                if folds {
                    let mark = if *open { Icon::Down } else { Icon::Right };
                    icon(&p, mark, pos2(left + 11., r.center().y), 11., DIM);
                    at += 18.;
                }
                let name = if folds {
                    capital(path.rsplit('/').next().unwrap_or(path))
                } else {
                    crumbs(path)
                };
                bold(&p, pos2(at, r.center().y), A::LEFT_CENTER, name, 13., PAPER);
                let mut right = r.right() - 6.;
                if *changed > 0 {
                    let b = bounds(r.right() - BACK, r.top() + 2., BACK, PITCH - GAP);
                    if small(
                        ui,
                        b,
                        ("back", path),
                        Icon::Reset,
                        "All of these to their defaults",
                    ) {
                        self.reset(d, path);
                    }
                    right -= BACK;
                    let turned = format!("{changed} changed");
                    let drawn = p.text(
                        pos2(right, r.center().y),
                        A::RIGHT_CENTER,
                        turned,
                        FontId::proportional(11.),
                        AMBER,
                    );
                    right = drawn.left() - 10.;
                }
                if folds && !open {
                    text(
                        &p,
                        pos2(right, r.center().y),
                        A::RIGHT_CENTER,
                        rows,
                        11.,
                        DIM,
                    );
                }
            }
            Line::Row { row, depth } => self.row(ui, r, *row, *depth, i, d),
            Line::Saved(k) => self.saved(ui, r, *k, i, d),
            Line::Holds {
                path,
                value,
                now,
                same,
            } => {
                let y = r.center().y;
                let half = r.left() + 0.52 * r.width();
                let part = p.with_clip_rect(Rect::from_min_max(r.min, pos2(half - 6., r.bottom())));
                text(
                    &part,
                    pos2(r.left() + 20., y),
                    A::LEFT_CENTER,
                    crumbs(path),
                    12.,
                    DIM,
                );
                let colour = if *same { DIM } else { AMBER };
                bold(&p, pos2(half, y), A::LEFT_CENTER, value, 12., colour);
                let now = if *same {
                    "as it is now".into()
                } else {
                    format!("now {now}")
                };
                text(&p, pos2(r.right() - 6., y), A::RIGHT_CENTER, now, 11., DIM);
            }
            Line::Note(note) => {
                text(
                    &p,
                    r.left_center() + vec2(6., 0.),
                    A::LEFT_CENTER,
                    note,
                    12.,
                    DIM,
                );
            }
        }
        over
    }
    fn row(&mut self, ui: &mut Ui, r: Rect, k: usize, depth: usize, i: usize, d: &mut Desk) {
        let p = ui.painter().clone();
        let row = self.board.rows[k].clone();
        let y = r.center().y;
        let back = bounds(r.right() - BACK, r.top() + 2., BACK, PITCH - GAP);
        let made = back.left() - MADE;
        let value = bounds(made - VALUE - GAP, r.top() + 3., VALUE, PITCH - 6.);
        let slider = bounds(value.left() - SLIDER - 12., r.top(), SLIDER, PITCH);
        let left = r.left() + 14. * depth as f32 + 6.;
        let source = self
            .settings
            .lookup(self.place, Layer::Scene, &row.path)
            .map_or(Layer::Game, |(layer, _)| layer);
        let (name, colour) = match source {
            Layer::Game => ("Game", DIM),
            Layer::World => ("World", MINT),
            Layer::Scene => ("Scene", AMBER),
        };
        let label = if source > self.layer {
            let mut active = row.clone();
            self.settings.show(self.place, Layer::Scene, &mut active);
            format!("{name} {}", figure(&active, &active.now))
        } else {
            name.to_owned()
        };
        let mut job = LayoutJob::simple_singleline(label, FontId::proportional(10.), colour);
        job.wrap = TextWrapping::truncate_at_width(MADE);
        let source = p.layout_job(job);
        let edge = slider.left() - 2. * GAP - source.size().x;
        p.galley(pos2(edge, y - 0.5 * source.size().y), source, colour);
        let name = Rect::from_min_max(pos2(left, r.top()), pos2(edge - GAP, r.bottom()));
        if self.changed(&row) {
            p.circle_filled(pos2(left - 6., y), 2.5, AMBER);
        }
        let short = row.path.rsplit('/').next().unwrap_or(&row.path);
        let mut job = LayoutJob::simple_singleline(
            capital(short),
            FontId::proportional(12.),
            if self.changed(&row) { AMBER } else { PAPER },
        );
        job.wrap = TextWrapping::truncate_at_width(name.width().max(0.));
        let label = p.layout_job(job);
        let long = label.elided;
        p.with_clip_rect(name)
            .galley(pos2(left, y - 0.5 * label.size().y), label, PAPER);
        let touched = ui.interact(name, ui.scope_id().with(("name", &row.path)), Sense::CLICK);
        if touched.clicked() {
            self.chosen = Some(i);
        }
        if long {
            touched.on_hover_text(capital(short));
        }
        match row.now {
            Value::Number(x) => {
                self.slide(ui, slider, k, x, i, d);
                self.number(ui, value, k, x, i, d);
            }
            Value::Switch(on) => {
                let both = Rect::from_min_max(pos2(slider.left(), value.top()), value.max);
                let enabled =
                    if row.path == "drawing/ray traced light" && on && d.drawing.rays && d.learns {
                        "Preparing…"
                    } else {
                        "On"
                    };
                for (n, (caption, which)) in
                    [("Off", false), (enabled, true)].into_iter().enumerate()
                {
                    let half = 0.5 * both.width();
                    let b = bounds(
                        both.left() + n as f32 * half,
                        both.top(),
                        half - 3. * (1 - n) as f32,
                        both.height(),
                    );
                    if chip(ui, b, (&row.path, which), caption, on == which) {
                        self.chosen = Some(i);
                        self.set(d, k, Value::Switch(which));
                    }
                }
            }
            Value::Choice(name) => {
                let both = Rect::from_min_max(pos2(slider.left(), value.top()), value.max);
                p.rect_filled(both, 5, MUTED);
                let end = |x: f32| bounds(x, both.top(), 24., both.height());
                bold(
                    &p,
                    both.center(),
                    A::CENTER_CENTER,
                    capital(name),
                    11.,
                    PAPER,
                );
                for (b, which, way) in [
                    (end(both.left()), Icon::Left, -1.),
                    (end(both.right() - 24.), Icon::Right, 1.),
                ] {
                    if small(ui, b, (&row.path, way as i32), which, "Another one") {
                        self.chosen = Some(i);
                        self.step(d, k, way);
                    }
                }
            }
        }
        text(
            &p,
            pos2(back.left() - 4., y),
            A::RIGHT_CENTER,
            figure(&row, &row.made),
            11.,
            DIM,
        );
        if self.changed(&row)
            && small(
                ui,
                back,
                ("back", &row.path),
                Icon::Reset,
                "Clear this layer",
            )
        {
            self.reset(d, &row.path);
        }
    }
    fn slide(&mut self, ui: &Ui, r: Rect, k: usize, x: f64, i: usize, d: &mut Desk) {
        let row = &self.board.rows[k];
        let id = ui.scope_id().with(("slider", &row.path));
        let res = ui
            .interact(r, id, Sense::CLICK | Sense::DRAG)
            .on_hover_cursor(CursorIcon::ResizeHorizontal);
        let p = ui.painter();
        let bar = Rect::from_center_size(r.center(), vec2(r.width(), 4.));
        let place = |x: f64| bar.left() + share(row, x) as f32 * bar.width();
        p.rect_filled(bar, 2, LINE);
        let knob = place(x);
        let Value::Number(made) = row.made else {
            return;
        };
        // From the default to where it stands now.
        let home = place(made);
        let turned = Rect::from_x_y_ranges(home.min(knob)..=home.max(knob), bar.y_range());
        p.rect_filled(turned, 2, AMBER);
        p.rect_filled(
            Rect::from_center_size(pos2(home, r.center().y), vec2(1.5, 11.)),
            0,
            DIM,
        );
        p.circle_filled(
            pos2(knob, r.center().y),
            if res.hovered() || res.dragged() {
                6.
            } else {
                5.
            },
            PAPER,
        );
        let primary = egui::PointerButton::Primary;
        if (res.dragged_by(primary) || res.clicked_by(primary) || res.is_pointer_button_down_on())
            && let Some(at) = res.interact_pointer_pos()
        {
            let t = ((at.x - bar.left()) / bar.width()).clamp(0., 1.);
            // Near the default it holds on to it.
            let to = if (at.x - home).abs() < 3. {
                made
            } else {
                round(row, at_share(row, f64::from(t)))
            };
            self.chosen = Some(i);
            self.set(d, k, Value::Number(to));
        }
    }
    /// The value in its box. A click types, a drag turns it finely, and its ends step.
    fn number(&mut self, ui: &mut Ui, r: Rect, k: usize, x: f64, i: usize, d: &mut Desk) {
        let row = self.board.rows[k].clone();
        if let Some(Typing { path, words, was }) = &mut self.typing
            && *path == row.path
        {
            self.typed = true;
            let bad = tuning::typed(words, &row).is_none();
            let [edited, entered] = write(ui, r, field(), words, "");
            if edited && self.layer != Layer::Game {
                // Typing an inherited value pins it. Merely opening it does not.
                was.clear();
            }
            if take(&mut self.fresh) {
                ui.memory_mut(|m| m.request_focus(field()));
                let mut state = TextEdit::load_state(ui.ctx(), field()).unwrap_or_default();
                let all = CCursorRange::two(CCursor::new(0), CCursor::new(words.chars().count()));
                state.cursor.set_char_range(Some(all));
                TextEdit::store_state(ui.ctx(), field(), state);
                return;
            }
            if bad {
                let red = Color::from_rgb(240, 112, 92);
                ui.painter()
                    .rect_stroke(r, 5, Stroke::new(1., red), StrokeKind::Inside);
            }
            let ends = !ui.memory(|m| m.has_focus(field()));
            if entered || ends {
                self.finish(d);
            }
            return;
        }
        let id = ui.scope_id().with(("value", &row.path));
        let res = ui.interact(r, id, Sense::CLICK | Sense::DRAG);
        let over = ui.rect_contains_pointer(r);
        let p = ui.painter().clone();
        p.rect_filled(r, 5, if over { LINE } else { MUTED });
        let sign = row.spec.unit.sign;
        let y = r.center().y;
        let mut right = r.right() - 8.;
        if over {
            // Room for the steps.
            right -= 13.;
        }
        if !sign.is_empty() {
            let drawn = p.text(
                pos2(right, y),
                A::RIGHT_CENTER,
                sign,
                FontId::proportional(10.),
                DIM,
            );
            right = drawn.left() - 4.;
        }
        bold(
            &p,
            pos2(right, y),
            A::RIGHT_CENTER,
            figure(&row, &row.now),
            12.,
            PAPER,
        );
        if over {
            for (at, which, way) in [
                (r.left(), Icon::Minus, -1.),
                (r.right() - 18., Icon::Plus, 1.),
            ] {
                if small(
                    ui,
                    bounds(at, r.top(), 18., r.height()),
                    ("step", &row.path, way as i32),
                    which,
                    "One step. Drag the number for more",
                ) {
                    self.chosen = Some(i);
                    let fast = ui.input(|i| i.modifiers.shift);
                    self.step(d, k, if fast { 10. * way } else { way });
                }
            }
        }
        let res = res.on_hover_cursor(CursorIcon::ResizeHorizontal);
        if res.drag_started() {
            self.pulled = x;
        }
        if res.dragged() {
            let Modifiers { shift, .. } = ui.input(|i| i.modifiers);
            let steps = f64::from(res.drag_delta().x) / if shift { 0.4 } else { 4. };
            // By factors where the range is wide, or the end would be miles away.
            self.pulled = if row.spec.wide() {
                self.pulled * 1.01_f64.powf(steps)
            } else {
                self.pulled + steps * row.step()
            };
            self.chosen = Some(i);
            let to = round(&row, self.pulled);
            self.set(d, k, Value::Number(to));
        } else if res.clicked() {
            self.chosen = Some(i);
            self.enter(d, k);
        }
    }
    fn saved(&mut self, ui: &Ui, r: Rect, k: usize, i: usize, d: &mut Desk) {
        let Some(saved) = self.shelf.as_ref().and_then(|s| s.all.get(k)).cloned() else {
            return;
        };
        let p = ui.painter();
        let y = r.center().y;
        let mut right = r.right();
        let mut button = |caption: &str, wide: f32, on: bool| {
            right -= wide + 4.;
            let b = bounds(right, r.top() + 3., wide, PITCH - 6.);
            chip(ui, b, ("saved", k, caption.to_owned()), caption, on)
        };
        let doomed = self.doomed.as_ref() == Some(&saved.file);
        let wish = if doomed { "Really?" } else { "Delete" };
        let delete = button(wish, 52., doomed);
        let export = button("Export", 50., false);
        let copy = button("Copy", 42., false);
        let compared = self.compared.as_ref() == Some(&saved.file) && self.tab == Tab::Saved;
        let compare = button("Compare", 60., compared);
        let add = button("Add", 36., false);
        let load = button("Load", 42., false);
        let current = self
            .current
            .as_ref()
            .is_some_and(|c| c.name == saved.what.name);
        let name = Rect::from_min_max(r.min, pos2(right - 6., r.bottom()));
        let part = p.with_clip_rect(name);
        let colour = if current { AMBER } else { PAPER };
        let drawn = part.text(
            pos2(r.left() + 8., y),
            A::LEFT_CENTER,
            &saved.what.name,
            FontId::new(13., FontFamily::Name("bold".into())),
            colour,
        );
        text(
            &part,
            pos2(drawn.right() + 10., y),
            A::LEFT_CENTER,
            count(saved.what.len()),
            11.,
            DIM,
        );
        if ui
            .interact(name, ui.scope_id().with(("name", k)), Sense::CLICK)
            .clicked()
        {
            self.chosen = Some(i);
            self.name.clone_from(&saved.what.name);
        }
        if load || add {
            self.load(d, &saved.what, &saved.gone, add);
        }
        if compare {
            self.compared = (!compared).then(|| saved.file.clone());
            (self.tab, self.stale) = (Tab::Saved, true);
        }
        let Some(shelf) = &mut self.shelf else { return };
        let less = match &saved.gone[..] {
            [] => String::new(),
            gone => format!(" {}", lost(gone)),
        };
        if copy {
            let done = shelf.copy(k);
            if let Ok(name) = &done {
                self.name.clone_from(name);
            }
            self.doomed = None;
            self.say(done.map(|name| format!("“{name}” is a copy of it.{less}")));
        } else if export {
            let done = shelf.export(k);
            self.say(done.map(|file| format!("Written to {}.{less}", file.display())));
        } else if delete && doomed {
            let done = shelf.delete(k);
            self.doomed = None;
            self.say(done.map(|gone| format!("“{}” is deleted.", gone.name)));
        } else if delete {
            self.doomed = Some(saved.file);
        }
    }
    /// The name to save under.
    fn saving(&mut self, ui: &mut Ui, r: Rect, d: &mut Desk) {
        let known = self.shelf.as_ref().and_then(|s| s.find(self.name.trim()));
        let caption = if known.is_some() {
            "Save over it"
        } else {
            "Save as this"
        };
        let named = !self.name.trim().is_empty();
        let b = bounds(r.right() - 100., r.top(), 100., 28.);
        let mut name = take(&mut self.name);
        let line = bounds(r.left(), r.top(), r.width() - 106., 28.);
        let [_, entered] = write(ui, line, title(), &mut name, "Name for what stands now");
        self.name = name;
        if (chip(ui, b, "save", caption, named) || entered) && named {
            self.save();
        }
        self.message(ui, pos2(r.left(), r.top() + 43.), r.width(), d);
    }
    /// What was done last, or why it was not, and the way back from it.
    fn message(&mut self, ui: &Ui, at: Pos2, wide: f32, d: &mut Desk) -> bool {
        let Some(Said { text, good, before }) = &self.said else {
            return false;
        };
        let p = ui.painter();
        let room = wide - if before.is_some() { 60. } else { 0. };
        let color = if *good { MINT } else { AMBER };
        let mut job = LayoutJob::simple_singleline(text.clone(), FontId::proportional(12.), color);
        job.wrap = TextWrapping::truncate_at_width(room);
        let line = p.layout_job(job);
        let long = line.elided;
        let r = A::LEFT_CENTER.anchor_size(at, line.size());
        p.galley(r.min, line, color);
        if long {
            let id = Id::unique("message of the parameters");
            ui.interact(r, id, Sense::hover()).on_hover_text(text);
        }
        if let Some(before) = before {
            let b = bounds(at.x + wide - 52., at.y - 11., 52., 22.);
            if chip(ui, b, "undo", "Undo", false) {
                let _ = d.turn(Order::Load(before.clone()));
                self.said = Some(Said::new("Everything is as it was.", true));
                (self.current, self.stale) = (None, true);
            }
        }
        true
    }
    /// What the line under the hand or the keyboard does.
    fn about(&mut self, ui: &mut Ui, r: Rect, line: Option<&Line>, differ: usize, d: &mut Desk) {
        let p = ui.painter().clone();
        if let Some(Line::Row { row, .. }) = line
            && let Some(row) = self.board.rows.get(*row)
        {
            let help = p.layout(
                row.spec.help().to_owned(),
                FontId::proportional(12.),
                PAPER,
                r.width(),
            );
            p.with_clip_rect(bounds(r.left(), r.top(), r.width(), 34.))
                .galley(r.min, help, PAPER);
            let mut facts = row.path.clone();
            if let Value::Number(_) = row.now {
                let [low, high] = row.spec.range.map(|x| figure(row, &Value::Number(x)));
                facts += &format!("     from {low} to {high} {}", row.spec.unit.sign);
            }
            text(
                &p,
                pos2(r.left(), r.top() + 41.),
                A::LEFT_CENTER,
                facts,
                11.,
                DIM,
            );
        } else {
            let hint = "Click a value to type, drag it to turn it. *10 is ten times the default.";
            text(&p, r.min + vec2(0., 7.), A::LEFT_CENTER, hint, 12., DIM);
            let hint = "Arrows choose and step, Shift ten at once, Enter types, Delete resets.";
            text(&p, r.min + vec2(0., 25.), A::LEFT_CENTER, hint, 12., DIM);
        }
        let low = r.bottom() - 9.;
        if !self.message(ui, pos2(r.left(), low), r.width(), d) && differ > 0 {
            let b = bounds(r.right() - 136., low - 11., 136., 22.);
            if chip(
                ui,
                b,
                "all back",
                if self.layer == Layer::Game {
                    "All to their defaults"
                } else {
                    "Clear this layer"
                },
                false,
            ) {
                match self.back_here() {
                    Ok(before) => {
                        self.reset(d, "");
                        self.current = None;
                        self.said = Some(Said {
                            before: Some(before),
                            ..Said::new("Cleared this layer.", true)
                        });
                    }
                    Err(why) => self.say(Err(why)),
                }
            }
            let b = bounds(r.right() - 266., low - 11., 124., 22.);
            if chip(ui, b, "to save", "Save them as…", false) {
                (self.tab, self.stale, self.chosen) = (Tab::Saved, true, None);
                ui.memory_mut(|m| m.request_focus(title()));
            }
        }
    }
}

#[cfg(test)]
mod tests;
