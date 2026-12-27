//! Save slots for windowed play: where they live, what they hold, and when
//! autosaves fall due.
//!
//! Saves are the game's data, under `$XDG_DATA_HOME/<game>/saves`. Headless
//! runs take explicit paths instead and never touch this directory.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Context, anyhow};
use oxel_core::save::{self, SaveMeta, Summary};

/// The quick-save slot's name (F5 writes it, F9 loads it).
pub const QUICKSAVE: &str = "quicksave";
/// How many autosave slots rotate: `autosave_1` to `autosave_3`.
pub const AUTOSAVE_SLOTS: u32 = 3;
/// Minutes of play between autosaves unless the game sets its own.
pub const AUTOSAVE_MINUTES: u32 = 5;
/// Simulation ticks per second.
const TICK_RATE: u64 = 60;

/// The data directory: `$XDG_DATA_HOME` when it is set to an absolute path,
/// else `$HOME/.local/share` (the XDG Base Directory fallback).
pub fn data_dir(xdg_data_home: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    if let Some(dir) = xdg_data_home.map(PathBuf::from)
        && dir.is_absolute()
    {
        return Some(dir);
    }
    let home = home.map(PathBuf::from).filter(|h| h.is_absolute())?;
    Some(home.join(".local/share"))
}

/// `<data dir>/<game>/saves`, from the environment.
///
/// # Errors
///
/// Fails when neither `XDG_DATA_HOME` nor `HOME` is set to an absolute path.
pub fn save_dir(game: &str) -> anyhow::Result<PathBuf> {
    let data = data_dir(std::env::var_os("XDG_DATA_HOME"), std::env::var_os("HOME"))
        .ok_or_else(|| anyhow!("neither XDG_DATA_HOME nor HOME is an absolute path"))?;
    Ok(data.join(game).join("saves"))
}

/// One save in a save directory, as a list shows it.
#[derive(Clone, Debug)]
pub struct SaveEntry {
    /// The slot name: the file name without `.ron`.
    pub name: String,
    /// The file.
    pub path: PathBuf,
    /// Its header and metadata, or why they couldn't be read.
    pub summary: Result<Summary, String>,
}

impl SaveEntry {
    /// One line for a list: name, date, play time and the game's label, or
    /// the reason the save can't be read.
    pub fn line(&self) -> String {
        match &self.summary {
            Ok(s) => {
                let when = s
                    .meta
                    .as_ref()
                    .map_or_else(|| "undated".to_string(), |m| format_time(m.saved_at));
                let mut line = format!("{}  {when}  {}", self.name, format_play(s.tick.0));
                if let Some(m) = &s.meta
                    && !m.label.is_empty()
                {
                    line.push_str("  ");
                    line.push_str(&m.label);
                }
                line
            }
            Err(e) => format!("{}  unreadable: {e}", self.name),
        }
    }

    fn saved_at(&self) -> u64 {
        self.summary
            .as_ref()
            .ok()
            .and_then(|s| s.meta.as_ref())
            .map_or(0, |m| m.saved_at)
    }
}

/// The saves in one directory: named slots, each `<name>.ron`.
#[derive(Clone, Debug)]
pub struct SaveManager {
    dir: PathBuf,
    // Older clients put all save kinds in one folder. Keep using each
    // pre-existing slot only for the game named in its header.
    legacy: Vec<(String, PathBuf)>,
}

impl SaveManager {
    /// Manages the saves in `dir`, which is created on the first write.
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            legacy: Vec::new(),
        }
    }

    pub(crate) fn for_game(root: PathBuf, game: &str) -> anyhow::Result<Self> {
        if Path::new(game).file_name() != Some(std::ffi::OsStr::new(game)) {
            anyhow::bail!("invalid save game ID {game:?}");
        }
        let dir = root.join(game);
        let legacy = Self::new(root)
            .list()?
            .into_iter()
            .filter(|entry| entry.summary.as_ref().is_ok_and(|s| s.game == game))
            .filter(|entry| !dir.join(format!("{}.ron", entry.name)).exists())
            .map(|entry| (entry.name, entry.path))
            .collect();
        Ok(Self { dir, legacy })
    }

    /// The save directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The file of slot `name`.
    ///
    /// # Errors
    ///
    /// Rejects names that are empty, hidden or not plain (letters, digits,
    /// `_` and `-`), so a slot never escapes the directory.
    pub fn path(&self, name: &str) -> anyhow::Result<PathBuf> {
        let plain = !name.is_empty()
            && !name.starts_with('-')
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        if !plain {
            anyhow::bail!("bad save slot name {name:?}");
        }
        if let Some((_, path)) = self.legacy.iter().find(|(slot, _)| slot == name) {
            return Ok(path.clone());
        }
        Ok(self.dir.join(format!("{name}.ron")))
    }

    /// Writes slot `name` atomically ([`save::write_file`]), creating the
    /// directory if needed. Returns the file written.
    ///
    /// # Errors
    ///
    /// Returns a bad name and I/O errors; any earlier save in the slot is kept.
    pub fn write(&self, name: &str, text: &str) -> anyhow::Result<PathBuf> {
        let path = self.path(name)?;
        write_file(&path, text)?;
        Ok(path)
    }

    /// Reads slot `name`'s text.
    ///
    /// # Errors
    ///
    /// Returns a bad name and I/O errors.
    pub fn read(&self, name: &str) -> anyhow::Result<String> {
        Ok(save::read_file(&self.path(name)?)?)
    }

    /// Deletes slot `name`.
    ///
    /// # Errors
    ///
    /// Returns a bad name and I/O errors.
    pub fn delete(&self, name: &str) -> anyhow::Result<()> {
        let path = self.path(name)?;
        std::fs::remove_file(&path).with_context(|| format!("delete {}", path.display()))
    }

    /// Every save in the directory, newest first (then by name), each with
    /// its summary; only headers and metadata are parsed. A missing
    /// directory has no saves.
    ///
    /// # Errors
    ///
    /// Returns I/O errors reading the directory.
    pub fn list(&self) -> anyhow::Result<Vec<SaveEntry>> {
        let mut paths = Vec::new();
        match std::fs::read_dir(&self.dir) {
            Ok(entries) => {
                for entry in entries {
                    paths.push(
                        entry
                            .with_context(|| format!("read {}", self.dir.display()))?
                            .path(),
                    );
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).with_context(|| format!("read {}", self.dir.display())),
        }
        paths.extend(
            self.legacy
                .iter()
                .filter(|(_, path)| path.is_file())
                .map(|(_, path)| path.clone()),
        );
        let mut saves = Vec::new();
        for path in paths {
            let Some(name) = path
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_suffix(".ron"))
            else {
                continue;
            };
            // Hidden files are write_atomic's temporaries.
            if !path.is_file() || self.path(name).is_err() {
                continue;
            }
            // Browsing slots only needs their headers, not the pinned cube sets.
            let summary = std::fs::read_to_string(&path)
                .map_err(|e| e.to_string())
                .and_then(|text| save::summary(&text).map_err(|e| e.to_string()));
            saves.push(SaveEntry {
                name: name.to_string(),
                path,
                summary,
            });
        }
        saves.sort_by(|a, b| {
            b.saved_at()
                .cmp(&a.saved_at())
                .then_with(|| a.name.cmp(&b.name))
        });
        Ok(saves)
    }
}

/// Writes `text` to `path` atomically, creating its directory.
pub(crate) fn write_file(path: &Path, text: &str) -> anyhow::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    }
    save::write_file(path, text).with_context(|| format!("save to {}", path.display()))
}

/// When autosaves fall due, counted in simulation ticks (play time), and
/// which slot each goes to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Autosave {
    every: u64,
    next: u64,
    slot: u32,
}

impl Autosave {
    /// Autosaves every `minutes` of play from `tick` on; `None` for 0 (off).
    pub fn new(minutes: u32, tick: u64) -> Option<Self> {
        let every = u64::from(minutes) * 60 * TICK_RATE;
        (every > 0).then_some(Self {
            every,
            next: tick + every,
            slot: 0,
        })
    }

    /// Like [`Self::due`], but prefer a missing slot and otherwise the oldest
    /// file. Recheck at each write so deleting a slot cannot disturb rotation.
    ///
    /// # Errors
    ///
    /// Reports unreadable timestamps rather than overwriting an unknown slot.
    pub fn due_for(&mut self, tick: u64, manager: &SaveManager) -> anyhow::Result<Option<String>> {
        let Some(mut slot) = self.due(tick) else {
            return Ok(None);
        };
        let mut oldest = None;
        // Start at the next logical slot to break ties on coarse filesystems.
        let first = self.slot;
        for offset in 0..AUTOSAVE_SLOTS {
            let index = (first - 1 + offset) % AUTOSAVE_SLOTS + 1;
            let name = format!("autosave_{index}");
            let path = manager.path(&name)?;
            let modified = match std::fs::metadata(&path) {
                Ok(meta) => meta.modified()?,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    self.slot = index;
                    return Ok(Some(name));
                }
                Err(e) => return Err(e).with_context(|| format!("read {}", path.display())),
            };
            if oldest.is_none_or(|prev| modified < prev) {
                oldest = Some(modified);
                self.slot = index;
                slot = name;
            }
        }
        Ok(Some(slot))
    }

    /// Starts the interval again from `tick` (after a load), keeping the slot order.
    pub fn restart(&mut self, tick: u64) {
        self.next = tick + self.every;
    }

    /// The slot to autosave into if one is due at `tick`, rotating
    /// `autosave_1`, `autosave_2`, `autosave_3`, `autosave_1`, ...
    pub fn due(&mut self, tick: u64) -> Option<String> {
        if tick < self.next {
            return None;
        }
        self.next = tick + self.every;
        self.slot = self.slot % AUTOSAVE_SLOTS + 1;
        Some(format!("autosave_{}", self.slot))
    }
}

/// What the player chose in the save menu this frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuAction {
    /// Nothing.
    None,
    /// Load the named save.
    Load(String),
    /// Delete the named save.
    Delete(String),
    /// Write a new save into the quick-save slot.
    Save,
    /// Close the menu.
    Close,
}

/// The save and load menu (F6 in `play`): the saves, newest first, with
/// their dates, and buttons to load or delete the selected one, save, or close.
#[derive(Clone, Debug, Default)]
pub struct SaveMenu {
    /// The saves listed, as [`SaveManager::list`] read them.
    pub entries: Vec<SaveEntry>,
    /// The selected row.
    pub selected: usize,
}

const MENU_LIST: u64 = 0x5a7e_0001;
const MENU_LOAD: u64 = 0x5a7e_0002;
const MENU_DELETE: u64 = 0x5a7e_0003;
const MENU_SAVE: u64 = 0x5a7e_0004;
const MENU_CLOSE: u64 = 0x5a7e_0005;

impl SaveMenu {
    /// A menu listing `entries`, the first selected.
    pub fn new(entries: Vec<SaveEntry>) -> Self {
        Self {
            entries,
            selected: 0,
        }
    }

    /// Draws the menu centred on the screen and returns what was chosen.
    pub fn draw(
        &mut self,
        ui: &mut crate::UiContext,
        list: &mut crate::UiDrawList,
        font: &oxel_asset::FontData,
    ) -> MenuAction {
        let s = if font.native_px {
            (ui.text_scale(font, 1.0) * 1.45).max(1.25)
        } else {
            ui.scale() as f32
        };
        let header_h = ui.header_height(font);
        let header_gap = if font.native_px { 10.0 } else { 8.0 * s };
        let (sw, sh) = ui.screen_size();
        let (sw, sh) = (sw as f32, sh as f32);
        let (w, h) = ((420.0 * s).min(sw), (300.0 * s).min(sh));
        let (x, y) = ((sw - w) * 0.5, (sh - h) * 0.5);
        let scrim = ui.theme().scrim;
        let muted = ui.theme().text_muted;
        list.push_rect([0.0, 0.0, sw, sh], scrim);
        ui.panel(list, font, [x, y, w, h], Some("SAVES"));
        let pad = 12.0 * s;
        let button_h = 22.0 * s;
        let top = header_h + header_gap;
        let list_rect = [
            x + pad,
            y + top,
            w - 2.0 * pad,
            h - top - button_h - 2.0 * pad,
        ];
        let lines: Vec<String> = self.entries.iter().map(SaveEntry::line).collect();
        if lines.is_empty() {
            ui.label(
                list,
                font,
                [list_rect[0], list_rect[1]],
                "No saves yet. F5 quick-saves.",
                muted,
            );
        } else {
            self.selected = self.selected.min(lines.len() - 1);
            let items: Vec<&str> = lines.iter().map(String::as_str).collect();
            ui.list(list, font, MENU_LIST, list_rect, &items, &mut self.selected);
        }
        let by = y + h - pad - button_h;
        let bw = (w - 2.0 * pad - 3.0 * 6.0 * s) / 4.0;
        let bx = |i: f32| x + pad + i * (bw + 6.0 * s);
        let selected = self.entries.get(self.selected).map(|e| e.name.clone());
        let mut action = MenuAction::None;
        if ui.button(list, font, MENU_LOAD, [bx(0.0), by, bw, button_h], "LOAD")
            && let Some(name) = &selected
        {
            action = MenuAction::Load(name.clone());
        }
        if ui.button(
            list,
            font,
            MENU_DELETE,
            [bx(1.0), by, bw, button_h],
            "DELETE",
        ) && let Some(name) = &selected
        {
            action = MenuAction::Delete(name.clone());
        }
        if ui.button(list, font, MENU_SAVE, [bx(2.0), by, bw, button_h], "SAVE") {
            action = MenuAction::Save;
        }
        if ui.button(list, font, MENU_CLOSE, [bx(3.0), by, bw, button_h], "CLOSE") {
            action = MenuAction::Close;
        }
        action
    }
}

/// The wall-clock time, in seconds since the Unix epoch, for save metadata.
#[expect(
    clippy::disallowed_methods,
    reason = "dates a save for the list; nothing simulated reads it"
)]
pub(crate) fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Metadata for a save written now.
pub(crate) fn meta_now() -> SaveMeta {
    SaveMeta {
        saved_at: now_unix(),
        label: String::new(),
    }
}

/// `secs` since the Unix epoch as `YYYY-MM-DD HH:MM UTC`.
pub fn format_time(secs: u64) -> String {
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02} UTC",
        rem / 3600,
        rem % 3600 / 60
    )
}

/// Play time of `ticks` as `H:MM:SS`.
pub fn format_play(ticks: u64) -> String {
    let secs = ticks / TICK_RATE;
    format!("{}:{:02}:{:02}", secs / 3600, secs % 3600 / 60, secs % 60)
}

/// The proleptic Gregorian date `days` after 1970-01-01 (Howard Hinnant's
/// `civil_from_days`, for non-negative days).
fn civil_from_days(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + u64::from(m <= 2);
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_data_dir_follows_xdg() {
        let cases: &[(Option<&str>, Option<&str>, Option<&str>)] = &[
            (Some("/x/data"), Some("/home/u"), Some("/x/data")),
            (None, Some("/home/u"), Some("/home/u/.local/share")),
            // A relative or empty XDG_DATA_HOME is ignored, as the spec says.
            (Some("rel"), Some("/home/u"), Some("/home/u/.local/share")),
            (Some(""), Some("/home/u"), Some("/home/u/.local/share")),
            (None, None, None),
            (None, Some("rel"), None),
        ];
        for (xdg, home, want) in cases {
            let got = data_dir(xdg.map(OsString::from), home.map(OsString::from));
            assert_eq!(got, want.map(PathBuf::from), "{xdg:?} {home:?}");
        }
    }

    #[test]
    fn dates_and_play_times_format() {
        let cases = [
            (0, "1970-01-01 00:00 UTC"),
            (951_782_400, "2000-02-29 00:00 UTC"),
            (1_794_317_045, "2026-11-10 13:24 UTC"),
        ];
        for (secs, want) in cases {
            assert_eq!(format_time(secs), want, "{secs}");
        }
        assert_eq!(format_play(0), "0:00:00");
        assert_eq!(format_play(60 * 3723), "1:02:03");
    }

    #[test]
    fn autosaves_rotate_through_three_slots() {
        assert_eq!(Autosave::new(0, 0), None, "0 minutes is off");
        let mut a = Autosave::new(5, 100).expect("on");
        let every = 5 * 60 * 60;
        assert_eq!(a.due(100 + every - 1), None);
        let mut slots = Vec::new();
        for i in 1..=4 {
            slots.push(a.due(100 + every * i).expect("due"));
            assert_eq!(a.due(100 + every * i), None, "once per interval");
        }
        assert_eq!(
            slots,
            ["autosave_1", "autosave_2", "autosave_3", "autosave_1"]
        );
        a.restart(10);
        assert_eq!(a.due(10 + every - 1), None, "a load restarts the interval");
        assert_eq!(a.due(10 + every).as_deref(), Some("autosave_2"));
    }

    #[test]
    fn slot_names_stay_in_the_directory() {
        let m = SaveManager::new(PathBuf::from("/s"));
        assert_eq!(
            m.path("autosave_1").expect("plain"),
            PathBuf::from("/s/autosave_1.ron")
        );
        for bad in ["", "../x", "a/b", ".hidden", "-x", "a.b"] {
            assert!(m.path(bad).is_err(), "{bad:?}");
        }
    }

    /// One frame of the menu with `events`, at 800x600 and scale 1.
    fn menu_frame(
        menu: &mut SaveMenu,
        ui: &mut crate::UiContext,
        events: &[crate::UiEvent],
    ) -> MenuAction {
        for e in events {
            ui.on_event(e);
        }
        ui.begin_frame((800, 600), 1);
        let mut list = crate::UiDrawList::new();
        let action = menu.draw(ui, &mut list, &oxel_asset::FontData::default_font());
        ui.end_frame();
        action
    }

    fn entry(name: &str) -> SaveEntry {
        SaveEntry {
            name: name.to_string(),
            path: PathBuf::from(format!("/s/{name}.ron")),
            summary: save::summary(&text(60, Some(0))).map_err(|e| e.to_string()),
        }
    }

    #[test]
    fn the_menu_loads_and_deletes_the_selected_save() {
        use crate::UiEvent;
        let click = [UiEvent::Primary(true), UiEvent::Primary(false)];
        // Menu 420x300 centred: x 190, y 150; buttons along y 150+300-12-22.
        let by = 150.0 + 300.0 - 34.0 + 11.0;
        let bw = (420.0 - 24.0 - 18.0) / 4.0;
        let bx = |i: f32| 190.0 + 12.0 + i * (bw + 6.0) + bw / 2.0;
        let mut menu = SaveMenu::new(vec![entry(QUICKSAVE), entry("autosave_1")]);
        let mut ui = crate::UiContext::new();
        ui.set_interactive(true);
        assert_eq!(menu_frame(&mut menu, &mut ui, &[]), MenuAction::None);
        // The second row of the list, then Load.
        ui.on_cursor(300.0, 182.0 + 23.0 + 10.0);
        menu_frame(&mut menu, &mut ui, &click);
        assert_eq!(menu.selected, 1);
        ui.on_cursor(bx(0.0), by);
        assert_eq!(
            menu_frame(&mut menu, &mut ui, &click),
            MenuAction::Load("autosave_1".to_string())
        );
        ui.on_cursor(bx(1.0), by);
        assert_eq!(
            menu_frame(&mut menu, &mut ui, &click),
            MenuAction::Delete("autosave_1".to_string())
        );
        ui.on_cursor(bx(2.0), by);
        assert_eq!(menu_frame(&mut menu, &mut ui, &click), MenuAction::Save);
        ui.on_cursor(bx(3.0), by);
        assert_eq!(menu_frame(&mut menu, &mut ui, &click), MenuAction::Close);
        // With no saves, Load and Delete do nothing.
        let mut empty = SaveMenu::default();
        ui.on_cursor(bx(0.0), by);
        assert_eq!(menu_frame(&mut empty, &mut ui, &click), MenuAction::None);
    }

    fn text(tick: u64, saved_at: Option<u64>) -> String {
        let mut s = format!(
            "Save(format:1,game:\"g\",version:1,tick:Tick({tick}),rng:(1,2,3,4),next_key:0,chunks:[],groups:[],state:[]"
        );
        if let Some(at) = saved_at {
            s.push_str(&format!(",meta:Some(Meta(saved_at:{at},label:\"L\"))"));
        }
        s.push_str(")\n");
        s
    }

    #[test]
    fn slots_belong_to_the_game_including_previously_shared_saves() {
        let root = tempfile::tempdir().unwrap();
        let old = SaveManager::new(root.path().to_owned());
        old.write(QUICKSAVE, &text(10, None)).unwrap();
        let game = SaveManager::for_game(old.dir().to_owned(), "g").unwrap();
        let other = SaveManager::for_game(old.dir().to_owned(), "other").unwrap();
        assert_eq!(game.path(QUICKSAVE).unwrap(), old.path(QUICKSAVE).unwrap());
        assert!(other.list().unwrap().is_empty());
        other.write(QUICKSAVE, "other save").unwrap();
        assert_eq!(game.read(QUICKSAVE).unwrap(), text(10, None));
        assert_eq!(game.list().unwrap().len(), 1);
        assert!(SaveManager::for_game(old.dir().to_owned(), "../escape").is_err());
        for n in 1..=3 {
            let mut autosave = Autosave::new(1, 0).unwrap();
            let slot = autosave.due_for(3600, &game).unwrap().unwrap();
            assert_eq!(slot, format!("autosave_{n}"));
            let path = game.write(&slot, &text(n, None)).unwrap();
            std::fs::File::open(path)
                .unwrap()
                .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(60 * n))
                .unwrap();
        }
        game.delete("autosave_2").unwrap();
        let mut autosave = Autosave::new(1, 0).unwrap();
        let empty = autosave.due_for(3600, &game).unwrap().unwrap();
        assert_eq!(empty, "autosave_2");
        game.write(&empty, &text(4, None)).unwrap();
        assert_eq!(
            autosave.due_for(7200, &game).unwrap().as_deref(),
            Some("autosave_1")
        );
    }

    #[test]
    fn the_list_reads_summaries_newest_first() {
        let dir = tempfile::tempdir().expect("tempdir");
        let m = SaveManager::new(dir.path().join("game/saves"));
        assert!(m.list().expect("list").is_empty(), "no directory, no saves");
        m.write("old", &text(60, Some(1000))).expect("write");
        m.write(QUICKSAVE, &text(7200, Some(2000))).expect("write");
        m.write("bare", &text(1, None)).expect("write");
        m.write("broken", "Save(format:1,game:").expect("write");
        std::fs::write(m.dir().join(".x.ron.tmp"), "junk").expect("write");
        let list = m.list().expect("list");
        let names: Vec<_> = list.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, [QUICKSAVE, "old", "bare", "broken"], "{list:?}");
        assert_eq!(
            list[0].line(),
            "quicksave  1970-01-01 00:33 UTC  0:02:00  L"
        );
        assert_eq!(list[2].line(), "bare  undated  0:00:00");
        assert!(
            list[3].line().starts_with("broken  unreadable"),
            "{}",
            list[3].line()
        );
        m.delete("old").expect("delete");
        assert!(m.delete("old").is_err(), "already gone");
        assert_eq!(m.list().expect("list").len(), 3);
        assert!(!m.dir().join(".quicksave.ron.tmp").exists());
    }
}
