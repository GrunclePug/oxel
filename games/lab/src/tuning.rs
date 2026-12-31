//! Parameters outside the world: what the player likes, configurations on the disk, and
//! numbers as people type them. The laws have theirs in the crates, see
//! [`oxel_ground::systems::params`].
use crate::{
    drive::Desk,
    looks::LOOKS,
    maps::{Map, Site},
    moved::MOVED,
    options::Options,
};
use anyhow::{Context, Result, bail, ensure};
use oxel_camera::{Clear, FOV, Follow};
use oxel_ground::systems::{
    params,
    params::{Configuration, Order, Row, Unit, Value, unit},
};
use serde::{Deserialize, Serialize};
use std::{
    env,
    f64::consts::PI,
    fs,
    path::{Path, PathBuf},
};

pub const HOUR: Unit = Unit {
    sign: "h",
    one: 3600.,
};
/// Of rain, as people read it.
const WET: Unit = Unit {
    sign: "mm/h",
    one: 1. / 3.6e6,
};

params! {
    #[derive(Debug, Default)]
    pub enum Help {
        #[default]
        Device = "by device",
        Off = "off",
        Some = "some",
        Full = "full",
    }
}
impl Help {
    pub fn for_driver(self, pad: bool) -> oxel_vehicle::DrivingHelp {
        use oxel_vehicle::DrivingHelp;
        match self {
            Self::Off => DrivingHelp::Off,
            Self::Device if pad => DrivingHelp::Some,
            Self::Some => DrivingHelp::Some,
            Self::Device | Self::Full => DrivingHelp::Full,
        }
    }
}
params! {
    /// How the game feels in the hand.
    #[derive(Clone, Debug)]
    pub struct Comfort {
        /// Off gives direct control. Some keeps factory systems. By device uses full
        /// with keys and some with a pad. Hold the handbrake or floor the throttle
        /// twice to take over until you let go.
        pub help: Help = Help::Device, "driving help";
        /// Volume and sounds at the ears.
        pub sound: oxel_machine_sound::Sound = oxel_machine_sound::Sound::default(), "sound";
        /// What the view does under the hand.
        pub camera: Camera = Camera::default(), "camera";
        /// The panels over the picture.
        pub interface: Interface = Interface::default(), "interface";
        /// Sticks and triggers of a gamepad, a controller or joypad.
        pub gamepad: Gamepad = Gamepad::default(), "gamepad";
    }
}
params! {
    #[derive(Clone, Debug)]
    pub struct Gamepad {
        /// Listen to controllers alongside the keyboard and mouse.
        pub enabled: bool = true, "enabled";
        /// So far both sticks may stand from their middle and still do nothing. More of it for
        /// a worn stick that drifts.
        pub dead: f64 = oxel_input::pad::Settings::STANDARD.dead, "dead zone" [0.0..=0.5, unit::PERCENT, 0.01];
        /// So far out a stick does all it can.
        pub full: f64 = oxel_input::pad::Settings::STANDARD.full, "full at" [0.6..=1., unit::PERCENT, 0.01];
        /// The same as the dead zone, for the triggers.
        pub slack: f64 = oxel_input::pad::Settings::STANDARD.slack, "dead zone of the triggers" [0.0..=0.5, unit::PERCENT, 0.01];
        /// Of the left stick. 1 is even, and more is finer near the middle.
        pub steers: f64 = oxel_input::pad::Settings::STANDARD.steers, "steering curve" [0.5..=4., "", 0.1];
        /// Of the throttle. 1 is even, and more is finer at the beginning.
        pub pulls: f64 = oxel_input::pad::Settings::STANDARD.pulls, "trigger curve" [0.5..=4., "", 0.1];
        /// Of the right stick. 1 is even, and more is finer near the middle.
        pub looks: f64 = oxel_input::pad::Settings::STANDARD.looks, "look curve" [0.5..=4., "", 0.1];
        /// How fast the right stick turns the view, its sensitivity.
        pub turns: f64 = 170. * unit::DEGREE.one, "look speed" [10. * unit::DEGREE.one..=720. * unit::DEGREE.one, unit::DEGREE_PER_SECOND, 10. * unit::DEGREE.one];
        /// The same up and down.
        pub tilts: f64 = 100. * unit::DEGREE.one, "look speed up and down" [10. * unit::DEGREE.one..=720. * unit::DEGREE.one, unit::DEGREE_PER_SECOND, 10. * unit::DEGREE.one];
        /// The right stick up looks down, inverted as in an aeroplane.
        pub inverted: bool = false, "look upside down";
        /// Notches of the wheel for each second that the button is down.
        pub zooms: f64 = 10., "zoom speed" [1.0..=60., "1/s", 1.];
        /// So far a trigger is pulled when it does what a button does.
        pub press: f64 = oxel_input::pad::Settings::STANDARD.press, "trigger as a button" [0.1..=0.9, unit::PERCENT, 0.05];
        /// So far a stick has to move to take over from a key that is down.
        pub takes: f64 = oxel_input::pad::Settings::STANDARD.takes, "takes over after" [0.02..=0.5, unit::PERCENT, 0.01];
        /// How long throttle and steering take to go over between keys and pad.
        pub hands: f64 = oxel_input::pad::Settings::STANDARD.hands, "change of hands" [0.01..=1., "s", 0.01];
    }
}
params! {
    #[derive(Clone, Debug)]
    pub struct Camera {
        /// How far the view turns for the same way of the mouse, its sensitivity.
        pub turns: f64 = 1., "mouse speed" [0.1..=5., "×", 0.05];
        /// How much nearer one notch of the wheel goes.
        pub zooms: f64 = 1., "zoom step" [0.1..=5., "×", 0.05];
        /// Of the free camera. It goes faster from further away.
        pub flies: f64 = 1., "flight speed" [0.1..=20., "×", 0.1];
        /// How quickly the view goes over to another craft that you get into.
        pub glides: f64 = 7., "change of craft" [0.5..=60., "1/s", 0.5];
        /// Up to here the land has its shape, the render distance or view distance. More of
        /// it takes more time per tick.
        pub sees: f64 = 1800., "land in sight" [200.0..=6000., "m", 50.];
        /// The field of view (fov), up and down. Less is like a zoom.
        pub sees_wide: f64 = FOV, "field of view" [20. * unit::DEGREE.one..=110. * unit::DEGREE.one, unit::DEGREE, unit::DEGREE.one];
        /// The field of view (fov) out of the own eyes: from the cab, the bonnet and on foot.
        /// The wheel can zoom in from there in a craft.
        pub own_wide: f64 = 62. * unit::DEGREE.one, "field of view, first person" [20. * unit::DEGREE.one..=110. * unit::DEGREE.one, unit::DEGREE, unit::DEGREE.one];
        /// Share of the tilt of a craft, its roll and pitch, that the view out of it goes
        /// along with. All of it can make people sick, and none keeps the horizon level.
        pub tilts: f64 = 0.7, "tilt with the craft" [0.0..=1., unit::PERCENT, 0.05];
        /// How the view behind a craft goes along with it.
        pub follow: Follow = Follow::default(), "follow";
        /// How the view keeps out of what is solid.
        pub clear: Clear = Clear::default(), "obstacles";
    }
}
params! {
    /// Each map brings its own season, temperature and wind.
    #[derive(Clone, Debug)]
    pub struct Weather {
        /// On, the weather of the season goes by. Off, it stays as it is set here.
        pub passes: bool = false, "passes";
        /// Of the sun, when it begins. Hour, noon, night, sunset, clock.
        pub hour: f64 = 12. * HOUR.one, "time of day" [0.0..=24. * HOUR.one, HOUR, 0.25 * HOUR.one];
        /// From New Year. Season, date, summer, winter.
        pub day: f64 = 170., "day of the year" [0.0..=365., "d", 1.];
        /// How fast the day goes by.
        pub pace: f64 = 1., "speed of time" [0.0..=1e4, "×", 1.];
        /// Where it freezes it falls as snow.
        pub rain: f64 = 0., "rain" [0.0..=500. * WET.one, WET, WET.one];
        /// The temperature of the air.
        pub air: f64 = unit::celsius(15.), "air temperature" [unit::celsius(-80.)..=unit::celsius(70.), unit::CELSIUS, 1.];
        /// Its gusts are stronger.
        pub wind: f64 = 0., "wind speed" [0.0..=40., "m/s", 0.5];
        /// Where the wind blows to.
        pub towards: f64 = 0., "wind direction" [-2. * PI..=2. * PI, unit::DEGREE];
        /// Whether the water rises and falls, where there is a sea.
        pub tide: bool = false, "tide";
    }
}
impl Weather {
    pub fn of(map: &Map) -> Self {
        Self {
            day: map.climate.day,
            air: unit::celsius(map.temperature),
            wind: map.wind.speed,
            towards: map.wind.towards,
            ..Self::default()
        }
    }
}
params! {
    #[derive(Clone, Debug)]
    pub struct Time {
        /// How fast everything moves. 1 is real time. The key M goes through three speeds of
        /// the clock.
        pub speed: f64 = 1., "slow motion" [0.0625..=1., "×", 0.01];
    }
}
impl Time {
    pub fn of(site: &Site) -> Self {
        Self {
            speed: site.show.map_or(1., |show| show.pace),
        }
    }
}
params! {
    #[derive(Clone, Debug)]
    pub struct Interface {
        /// Of all panels and their text.
        pub size: f64 = 1., "size" [0.6..=3., "×", 0.05];
        /// Of the room that the panels take on a very wide screen, for one of its height.
        pub spread: f64 = 2.4, "width" [1.2..=6., "×", 0.05];
    }
}

/// Whether it is about the hand and the eyes of the player, whatever they play. Such a one
/// stays as it is when a configuration does not name it.
pub fn personal(path: &str) -> bool {
    path == "driving help"
        || ["camera/", "interface/", "gamepad/", "sound/"]
            .iter()
            .any(|group| path.starts_with(group))
}
/// What differs from how it was made, and what was asked of things that are not there.
pub fn changed(rows: &[Row], asked: &Configuration, name: &str) -> Configuration {
    let mut values = asked.values.clone();
    for row in rows {
        if row.differs() {
            values.insert(row.path.clone(), owned(row.now));
        } else {
            values.remove(&row.path);
        }
    }
    Configuration {
        name: name.to_owned(),
        values,
        ..Configuration::default()
    }
}
pub fn owned(value: Value) -> Value<String> {
    match value {
        Value::Switch(on) => Value::Switch(on),
        Value::Number(x) => Value::Number(x),
        Value::Choice(name) => Value::Choice(name.to_owned()),
    }
}

/// A number as somebody types it, in SI: `220`, `1.5e3`, `220k`, `3,5`, and `*10` or `x10`
/// for ten times what it was made with. The unit may stand behind it.
pub fn typed(text: &str, row: &Row) -> Option<f64> {
    let (Value::Number(made), unit) = (row.made, row.spec.unit) else {
        return None;
    };
    let text = text.trim();
    let times = text.strip_prefix(['*', 'x', 'X', '×']);
    let text = times.unwrap_or(text).trim();
    let text = text.strip_suffix(unit.sign).unwrap_or(text).trim_end();
    let (text, thousand) = match text.strip_suffix(['k', 'K']) {
        Some(rest) => (rest.trim_end(), 1e3),
        None => (text, 1.),
    };
    let mut digits: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if !digits.contains('.') && digits.matches(',').count() == 1 {
        digits = digits.replace(',', ".");
    }
    let x = digits.parse::<f64>().ok().filter(|x| x.is_finite())? * thousand;
    // Twice 80 °C is 160 °C, and not twice 353 K.
    Some(unit.si(if times.is_some() {
        x * unit.shown(made)
    } else {
        x
    }))
}

/// What the window remembers of its player from one time to the next.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Habits {
    quality: u8,
    look: String,
    rays: bool,
    /// The parameters of the [`Desk`] as a configuration, as it is written.
    comfort: String,
    place: Option<(String, String, u32)>,
    terrain: Configuration,
}
impl Default for Habits {
    fn default() -> Self {
        Self {
            quality: 2,
            look: LOOKS[0].to_owned(),
            rays: false,
            comfort: String::new(),
            place: None,
            terrain: Configuration::default(),
        }
    }
}
pub(crate) const STORE_LIMIT: &str = "ground/save limit";

// Read these before constructing terrain and opening a save. Keep explicit
// overrides at the same scope, including the generator settings on Planet.
fn terrain(path: &str) -> bool {
    path == STORE_LIMIT
        || path.starts_with("planet/")
        || path.starts_with("features/resolution/")
        || path.starts_with("features/launch pad/")
}

/// What of the desk the player likes. Weather and slow motion belong to a game.
fn comfort(desk: &mut Desk) -> Configuration {
    let mut all = if desk.settings.worlds.is_empty() {
        Configuration::of("comfort", desk)
    } else {
        Configuration {
            name: "comfort".into(),
            values: desk.settings.values.clone(),
            ..Configuration::default()
        }
    };
    all.values
        .retain(|path, _| personal(path) || path.starts_with("picture/"));
    // Its default depends on the build and the card, so even a choice that
    // equals the default here has to reach the next one.
    if let Some(chosen) = desk.settings.values.get("picture/upscale") {
        all.values.insert("picture/upscale".into(), chosen.clone());
    }
    for path in ["features/clouds", "features/undergrowth"] {
        if let Some(Value::Switch(false)) = desk.settings.values.get(path) {
            all.values.insert(path.into(), Value::Switch(false));
        }
    }
    all
}
impl Habits {
    pub fn features(&self) -> Configuration {
        let mut settings = Configuration::read(&self.comfort).unwrap_or_default();
        settings.visit(|values| {
            values.retain(|k, _| matches!(k.as_str(), "features/clouds" | "features/undergrowth"));
        });
        settings.note(&Order::Add(self.terrain.clone()));
        settings
    }
    pub fn of(desk: &mut Desk) -> Self {
        // World and scene overrides must never become the next game's defaults.
        let mut drawing = desk.drawing.clone();
        if !desk.settings.worlds.is_empty() {
            let mut game = Configuration::default();
            for (path, value) in &desk.settings.values {
                if let Some(name) = path.strip_prefix("drawing/") {
                    game.values.insert(name.into(), value.clone());
                }
            }
            let _ = Order::Load(game).obey(&mut drawing);
        }
        let mut ground = desk.settings.clone();
        ground.name.clear();
        ground.visit(|values| values.retain(|path, _| terrain(path)));
        Self {
            terrain: ground,
            quality: drawing.quality,
            look: LOOKS[desk.look].to_owned(),
            rays: drawing.rays,
            comfort: comfort(desk).json(),
            place: Some((desk.map.key.into(), desk.site.key.into(), desk.seed)),
        }
    }
    /// The same after some play. What only the command line asked for is no habit.
    pub fn next(&self, desk: &mut Desk, options: &Options) -> Self {
        let mut now = Self::of(desk);
        if options.no_store
            || options.join.is_some()
            || options.together
            || desk.shared
            || options.start_within.is_some()
            || options.store.is_some()
        {
            now.place.clone_from(&self.place);
            now.terrain.clone_from(&self.terrain);
        }
        if options.quality == Some(now.quality) {
            now.quality = self.quality;
        }
        if options.look == Some(desk.look) {
            now.look.clone_from(&self.look);
        }
        if options.rays && now.rays {
            now.rays = self.rays;
        }
        now
    }
    pub fn resume(&self, options: &mut Options) {
        if let Some((map, site, seed)) = &self.place {
            options.resume(map, site, *seed);
        }
    }
    fn file() -> Option<PathBuf> {
        Some(config()?.join("habits.json"))
    }
    /// The last ones, or the usual ones if nobody can read them.
    pub fn last() -> Self {
        let file = Self::file().and_then(|f| fs::read_to_string(f).ok());
        file.and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default()
    }
    /// The number of the look, with what the command line says first.
    pub fn look(&self, options: &Options) -> usize {
        let last = || LOOKS.iter().position(|name| *name == self.look);
        options.look.or_else(last).unwrap_or_default()
    }
    /// What the command line says goes first.
    pub fn take_up(&self, desk: &mut Desk, options: &Options) {
        desk.look = self.look(options);

        if let Ok(mut comfort) = Configuration::read(&self.comfort) {
            // A named configuration decides this before a world reads any saved ground.
            if options.configuration.is_none() {
                comfort.note(&Order::Add(self.terrain.clone()));
            }
            // One from an older game may have others.
            let _ = desk.turn(Order::Add(comfort.moved(MOVED).0));
        }
        let quality = options.quality.unwrap_or(self.quality.min(3));
        if desk.drawing.quality != quality {
            desk.set("drawing/detail", Value::Number(quality as f64));
        }
        if self.rays && !desk.drawing.rays {
            desk.set("drawing/ray traced light", Value::Switch(true));
        }
    }
    /// A failed write must be retried even if the player changes nothing else.
    pub fn remember(&mut self, now: Self, write: impl FnOnce(&Self) -> Result<()>) -> Result<()> {
        if now != *self {
            write(&now)?;
            *self = now;
        }
        Ok(())
    }
    pub fn save(&self) -> Result<()> {
        let file = Self::file().context("there is no home folder")?;
        let json = serde_json::to_string_pretty(self)?;
        fs::create_dir_all(file.parent().expect("it lies in a folder"))?;
        replace(&file, &json)
    }
}

/// A configuration that somebody saved.
#[derive(Clone, Debug)]
pub struct Saved {
    pub file: PathBuf,
    pub what: Configuration,
    /// Paths in the file that this game has no parameter for any more.
    pub gone: Vec<String>,
}

/// The folder of configurations, with one file for each.
#[derive(Clone, Debug)]
pub struct Shelf {
    dir: Option<PathBuf>,
    pub all: Vec<Saved>,
    /// Files that nobody can read, by name.
    pub broken: Vec<String>,
}
fn absolute(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}
/// Where the game keeps what is for this player alone.
pub(crate) fn config() -> Option<PathBuf> {
    absolute("XDG_CONFIG_HOME")
        .or_else(|| absolute("HOME").map(|h| h.join(".config")))
        .or_else(|| absolute("APPDATA"))
        .map(|c| c.join("oxel-lab"))
}
impl Shelf {
    /// The one of this player.
    pub fn home() -> Self {
        Self::at(config().map(|c| c.join("configurations")))
    }
    pub fn at(dir: Option<PathBuf>) -> Self {
        Self {
            dir,
            all: vec![],
            broken: vec![],
        }
    }
    /// Looks at the folder again. A file that somebody put there counts too.
    pub fn read(&mut self) {
        self.all.clear();
        self.broken.clear();
        let Some(entries) = self.dir.as_ref().and_then(|d| fs::read_dir(d).ok()) else {
            return;
        };
        for file in entries.filter_map(|e| Some(e.ok()?.path())) {
            if file.extension().is_none_or(|e| e != "json") {
                continue;
            }
            match open(&file) {
                Ok((what, gone)) => self.all.push(Saved { file, what, gone }),
                Err(_) => self.broken.push(label(&file)),
            }
        }
        // A folder has no order of its own.
        self.all
            .sort_by_cached_key(|s| (s.what.name.to_lowercase(), s.file.clone()));
        self.broken.sort();
    }
    pub fn find(&self, name: &str) -> Option<usize> {
        self.all.iter().position(|s| s.what.name == name)
    }
    /// Writes it, over the one of the same name if there is one.
    pub fn save(&mut self, what: &Configuration) -> Result<()> {
        let dir = self.dir.clone().context("there is no home folder")?;
        let file = match self.find(&what.name) {
            Some(i) => self.all[i].file.clone(),
            None => free(&dir, &what.name)?,
        };
        write(&file, what)?;
        self.read();
        Ok(())
    }
    /// A second one with the same values.
    pub fn copy(&mut self, i: usize) -> Result<String> {
        let mut what = self.all[i].what.clone();
        let base = what.name.clone();
        what.name = (1..)
            .map(|n| match n {
                1 => format!("{base} copy"),
                n => format!("{base} copy {n}"),
            })
            .find(|name| self.find(name).is_none())
            .expect("numbers go on");
        self.save(&what)?;
        Ok(what.name)
    }
    pub fn delete(&mut self, i: usize) -> Result<Configuration> {
        fs::remove_file(&self.all[i].file)?;
        let gone = self.all[i].what.clone();
        self.read();
        Ok(gone)
    }
    /// Puts a file where people look for files, never over another one.
    pub fn export(&self, i: usize) -> Result<PathBuf> {
        let home = absolute("HOME")
            .or_else(|| absolute("USERPROFILE"))
            .context("there is no home folder")?;
        let downloads = absolute("XDG_DOWNLOAD_DIR").unwrap_or_else(|| home.join("Downloads"));
        let dir = if downloads.is_dir() { downloads } else { home };
        let what = &self.all[i].what;
        let file = free(&dir, &what.name)?;
        write(&file, what)?;
        Ok(file)
    }
}
fn label(file: &Path) -> String {
    file.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}
/// A file in this folder that is not there yet, called like the configuration.
fn free(dir: &Path, name: &str) -> Result<PathBuf> {
    ensure!(!name.trim().is_empty(), "it needs a name");
    let plain: String = name
        .trim()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .take(60)
        .collect();
    fs::create_dir_all(dir)?;
    let names = (1..1000).map(|n| match n {
        1 => format!("{plain}.json"),
        n => format!("{plain}-{n}.json"),
    });
    names
        .map(|name| dir.join(name))
        .find(|file| !file.exists())
        .context("there are too many of that name")
}
fn write(file: &Path, what: &Configuration) -> Result<()> {
    replace(file, &what.json())
}
/// A crash in the middle leaves the old file.
fn replace(file: &Path, text: &str) -> Result<()> {
    let part = file.with_extension("part");
    fs::write(&part, text)?;
    fs::rename(&part, file)?;
    Ok(())
}
/// What is in a file, with the paths of today, and the old ones that lead nowhere.
pub fn open(file: &Path) -> Result<(Configuration, Vec<String>)> {
    let json = fs::read_to_string(file).with_context(|| format!("{}", file.display()))?;
    let what = Configuration::read(&json)
        .with_context(|| format!("{} is no configuration", file.display()))?;
    Ok(what.moved(MOVED))
}
/// Says on the terminal that a setting of an older version is gone for good.
pub fn lost(whose: &str, path: &str) {
    eprintln!("{whose}: {path}: there is no such parameter any more");
}
/// The same for all that a configuration lost.
fn told(name: &str, (what, gone): (Configuration, Vec<String>)) -> Configuration {
    for path in gone {
        lost(&format!("Configuration {name:?}"), &path);
    }
    what
}
/// By its name on the shelf, or from a file.
pub fn named(name: &str) -> Result<Configuration> {
    let mut shelf = Shelf::home();
    shelf.read();
    if let Some(i) = shelf.find(name) {
        let saved = shelf.all.swap_remove(i);
        return Ok(told(name, (saved.what, saved.gone)));
    }
    let file = Path::new(name);
    if file.is_file() {
        return Ok(told(name, open(file)?));
    }
    let known: Vec<_> = shelf.all.iter().map(|s| s.what.name.as_str()).collect();
    bail!(
        "There is no configuration {name:?}. Saved are: {}",
        known.join(", ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_ground::systems::params::{Board, Tuned};

    fn folder(name: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("oxel-lab-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }
    #[test]
    fn a_number_is_read_as_people_type_it() {
        let mut comfort = Tuned::new(Comfort::default());
        let mut board = Board::default();
        board.read(&mut comfort);
        let row = |path: &str| board.rows.iter().find(|r| r.path == path).unwrap();
        let sees = row("camera/land in sight");
        for (text, wanted) in [
            ("900", Some(900.)),
            (" 1.5e3 m", Some(1500.)),
            ("2k", Some(2000.)),
            ("3,5", Some(3.5)),
            ("*2", Some(3600.)),
            ("x 0.5", Some(900.)),
            ("1 200", Some(1200.)),
            ("-4", Some(-4.)),
            ("", None),
            ("far", None),
            ("inf", None),
            ("1,2,3", None),
        ] {
            assert_eq!(typed(text, sees), wanted, "{text:?}");
        }
    }
    #[test]
    fn a_temperature_is_typed_in_degrees() {
        let made = Weather {
            air: unit::celsius(80.),
            ..Weather::default()
        };
        let mut board = Board::default();
        board.read(&mut Tuned::new(made));
        let air = board.rows.iter().find(|r| r.path == "air temperature");
        for (text, wanted) in [("20", 20.), ("-5 °C", -5.), ("*0.5", 40.)] {
            let k = typed(text, air.unwrap()).unwrap();
            assert!((k - unit::celsius(wanted)).abs() < 1e-9, "{text}: {k} K");
        }
    }
    #[test]
    fn the_window_remembers_its_player_and_the_command_line_goes_first() {
        use clap::Parser;
        let desk = |arguments: &[&str]| {
            let arguments = ["test"].iter().chain(arguments);
            let options = Options::parse_from(arguments);
            let site = options.site().unwrap();
            let mut field = crate::field::Field::new(options.map, site, 1, None);
            let game = crate::game::Game::new(&options, site, &mut field);
            (game.desk, options)
        };
        let (mut first, _) = desk(&[]);
        first.look = 1;
        first.set("driving help", Value::Choice("off".into()));
        let scene = Order::Set("driving help".into(), Value::Choice("some".into()));
        assert!(
            first
                .turn_at(oxel_ground::systems::params::Layer::Scene, scene)
                .is_empty()
        );
        assert_eq!(first.helm().controls.help, oxel_vehicle::DrivingHelp::Some);
        first.set("drawing/detail", Value::Number(3.));
        first.set("drawing/ray traced light", Value::Switch(true));
        for path in ["camera/zoom step", "picture/finish/contrast"] {
            let set = Order::Set(path.into(), Value::Number(2.));
            assert_eq!(first.turn(set), []);
        }
        // Nobody wants the storm and the slow motion of yesterday.
        first.set("weather/rain", Value::Number(1e-5));
        first.key(egui::Key::M, false);
        let json = serde_json::to_string(&Habits::of(&mut first)).unwrap();
        let habits: Habits = serde_json::from_str(&json).unwrap();
        let (mut next, options) = desk(&["--quality", "1"]);
        habits.take_up(&mut next, &options);
        assert_eq!(
            (next.drawing.quality, next.look, next.drawing.rays),
            (1, 1, true)
        );
        assert_eq!(next.comfort.camera.zooms, 2.);
        assert_eq!(next.helm().controls.help, oxel_vehicle::DrivingHelp::Off);
        assert_eq!(next.picture.finish.contrast, 2.);
        assert_eq!((next.weather.rain, next.speed()), (0., 1.));
        // Once with less detail does not make it a habit, but a choice in the game does.
        assert_eq!(habits.next(&mut next, &options), habits);
        next.set("drawing/detail", Value::Number(0.));
        assert_eq!(habits.next(&mut next, &options).quality, 0);
        // An older game may have written less.
        let bare: Habits = serde_json::from_str("{\"quality\":0}").unwrap();
        assert_eq!(
            bare,
            Habits {
                quality: 0,
                ..Habits::default()
            }
        );
    }
    #[test]
    fn reopening_the_window_remembers_the_map_place_and_seed() {
        use clap::Parser;
        let first =
            Options::parse_from(["test", "--map", "grounds", "--site", "sand", "--seed", "73"]);
        let site = first.site().unwrap();
        let mut field = crate::field::Field::new(first.map, site, first.seed, None);
        let mut desk = crate::game::Game::new(&first, site, &mut field).desk;
        let saved = Habits::default().next(&mut desk, &first);
        let mut launch = Options::parse_from(["test"]);
        saved.resume(&mut launch);
        assert_eq!(
            (launch.map, launch.site().unwrap(), launch.seed),
            (first.map, site, 73)
        );
        launch.resume("grounds", "gone", 12);
        assert_eq!(launch.seed, 73);
    }

    #[test]
    fn save_limit_remembers_its_scope_on_restart() {
        use clap::Parser;
        use oxel_ground::systems::params::Layer;
        let mut options = Options::parse_from(["test", "--map", "grounds"]);
        let map = options.map;
        let site = &map.sites[0];
        let mut field = crate::field::Field::new(map, site, 42, None);
        let mut desk = crate::game::Game::new(&options, site, &mut field).desk;
        let limit = |gb| Order::Set(STORE_LIMIT.into(), Value::Number(gb));
        assert!(desk.turn_at(Layer::World, limit(3.)).is_empty());
        assert!(desk.turn_at(Layer::Scene, limit(0.5)).is_empty());
        let sea = "planet/sea level";
        let pitch = "features/resolution/fine/x";
        desk.set(sea, Value::Number(30.));
        assert!(
            desk.turn_at(Layer::Scene, Order::Set(pitch.into(), Value::Number(9.)))
                .is_empty()
        );
        let json = serde_json::to_string(&Habits::of(&mut desk)).unwrap();
        let saved: Habits = serde_json::from_str(&json).unwrap();
        let choices = saved.features();
        let here = choices.resolved(map.scope(site));
        assert_eq!(here.values.get(sea), Some(&Value::Number(30.)));
        assert_eq!(here.values.get(pitch), Some(&Value::Number(9.)));
        assert!(
            !choices
                .resolved(map.scope(&map.sites[1]))
                .values
                .contains_key(pitch)
        );
        let value = |map: &Map, site| {
            choices
                .resolved(map.scope(site))
                .values
                .get(STORE_LIMIT)
                .cloned()
        };
        assert_eq!(value(map, site), Some(Value::Number(0.5)));
        assert_eq!(value(map, &map.sites[1]), Some(Value::Number(3.)));
        assert_eq!(value(crate::maps::find("lake").unwrap(), site), None);

        let mut next = crate::game::Game::new(&options, site, &mut field).desk;
        saved.take_up(&mut next, &options);
        assert_eq!(Habits::of(&mut next).features(), choices);
        next.set(sea, Value::Number(50.));
        assert!(next.turn_at(Layer::Scene, limit(1.)).is_empty());
        for flags in [&["--no-store"][..], &["--store", "film"]] {
            let temporary = Options::parse_from(["test"].into_iter().chain(flags.iter().copied()));
            assert_eq!(saved.next(&mut next, &temporary).features(), choices);
        }
        options.configuration = Some("fresh ground".into());
        let mut fresh = crate::game::Game::new(&options, site, &mut field).desk;
        saved.take_up(&mut fresh, &options);
        assert!(Habits::of(&mut fresh).features().is_empty());
    }
    #[test]
    fn an_unwritable_file_does_not_acknowledge_resume_settings() {
        let mut last = Habits::default();
        let next = Habits {
            place: Some(("lake".into(), "beach".into(), 9)),
            ..last.clone()
        };
        assert!(last.remember(next.clone(), |_| bail!("full")).is_err());
        assert_eq!(last, Habits::default());
        last.remember(next.clone(), |_| Ok(())).unwrap();
        assert_eq!(last, next);
    }
    #[test]
    fn configurations_survive_a_restart_and_never_run_over_each_other() {
        let dir = folder("shelf");
        let mut comfort = Tuned::new(Comfort::default());
        let set = Order::Set("camera/zoom step".into(), Value::Number(2.));
        assert_eq!(set.obey(&mut comfort), []);
        let mut shelf = Shelf::at(Some(dir.clone()));
        shelf.read();
        assert!(shelf.all.is_empty());
        // Both have the same name on a disk.
        for name in ["far: away", "far? away"] {
            shelf.save(&Configuration::of(name, &mut comfort)).unwrap();
        }
        shelf
            .save(&Configuration::of("far: away", &mut comfort))
            .unwrap();
        assert_eq!(shelf.copy(0).unwrap(), "far: away copy");
        fs::write(dir.join("other.json"), "[]").unwrap();

        let mut again = Shelf::at(Some(dir.clone()));
        again.read();
        let names: Vec<_> = again.all.iter().map(|s| &*s.what.name).collect();
        assert_eq!(names, ["far: away", "far: away copy", "far? away"]);
        assert_eq!(again.broken, ["other.json"]);
        let mut fresh = Tuned::new(Comfort::default());
        assert_eq!(Order::Load(again.all[2].what.clone()).obey(&mut fresh), []);
        assert_eq!(fresh.camera.zooms, 2.);
        again.delete(1).unwrap();
        assert_eq!(again.all.len(), 2);
        assert!(again.save(&Configuration::default()).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
