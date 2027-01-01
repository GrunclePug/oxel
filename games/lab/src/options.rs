//! Site, instrument and replay names have one shared registry.
use crate::{
    craft::{Card, FLEET},
    film::Film,
    hud::Panel,
    looks::LOOKS,
    maps::{self, Map, Site},
    stamp,
};
use anyhow::{Context, Result, bail, ensure};
use clap::Parser;
use oxel_ground::{Location, Material, Tool, TyreKind, systems::params::Value};
use serde::{Deserialize, Deserializer};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy)]
pub struct Choice<T> {
    pub value: T,
    pub key: &'static str,
    pub label: &'static str,
}
macro_rules! choices {
    ($table:ident, $ty:ident, $($item:ident $key:literal $label:literal),+ $(,)?)=>{
        pub const $table:&[Choice<$ty>]=&[$(Choice{value:$ty::$item,key:$key,label:$label}),+];
    }
}
choices!(TOOLS,Tool,
    Drive "drive" "Drive",Excavate "excavate" "Dig",PourSoil "soil" "Soil",
    PourWater "water" "Water",Blast "blast" "Blast",Grade "grade" "Grade");
choices!(MEDIA,Material,
    Asphalt "asphalt" "Asphalt",Gravel "gravel" "Gravel",Sand "sand" "Sand",
    Dirt "dirt" "Dirt",Mud "mud" "Mud",Snow "snow" "Snow");
choices!(TYRES,TyreKind,
    Highway "highway" "Highway",AllTerrain "allTerrain" "All-terrain",
    OffRoad "offRoad" "Off-road",Mud "mud" "Mud",Chains "chains" "Chains");

pub fn find<T: Copy>(table: &[Choice<T>], key: &str) -> Result<T> {
    if let Some(entry) = table.iter().find(|entry| entry.key == key) {
        return Ok(entry.value);
    }
    bail!(
        "Unknown option {key:?}. Choose one of {}",
        table.iter().map(|c| c.key).collect::<Vec<_>>().join(", ")
    )
}
pub fn entry<T: Eq + Copy>(table: &[Choice<T>], value: T) -> Choice<T> {
    *table
        .iter()
        .find(|x| x.value == value)
        .expect("registered control")
}
fn parse_map(value: &str) -> Result<&'static Map> {
    maps::find(value)
}
pub fn craft(key: &str) -> Result<&'static Card> {
    let known = || FLEET.iter().map(|c| c.key).collect::<Vec<_>>().join(", ");
    Card::find(key).with_context(|| format!("Unknown craft {key:?}. Choose one of {}", known()))
}
pub fn key(name: &str) -> Result<egui::Key> {
    egui::Key::from_name(name).with_context(|| format!("Unknown key {name:?}"))
}
fn parse_look(value: &str) -> Result<usize> {
    let known = LOOKS
        .iter()
        .position(|name| name.eq_ignore_ascii_case(value));
    known.with_context(|| format!("Unknown look {value:?}. Choose one of {}", LOOKS.join(", ")))
}
fn parse_ticks(value: &str) -> Result<f64> {
    let ticks: f64 = value.parse()?;
    ensure!(
        (15. ..=240.).contains(&ticks),
        "from 15 to 240 ticks a second"
    );
    Ok(ticks)
}
/// Drive a physical pickup, move the observer, and experiment with soil and water.
#[derive(Clone, Parser, Debug)]
#[command(version = stamp::VERSION, about)]
pub struct Options {
    #[arg(long, hide = true, conflicts_with = "join")]
    pub local_host: bool,
    /// Start or join the same local session as the Places menu.
    #[arg(long,conflicts_with_all=["local_host","join"])]
    pub together: bool,
    /// Join a local Grounds or Lake server at 127.0.0.1:PORT.
    #[arg(long)]
    pub join: Option<std::net::SocketAddrV4>,
    /// Seats in a synchronised film. Explicit seats default to a pair.
    #[arg(long,requires="headless",value_parser=clap::value_parser!(u8).range(1..=8))]
    pub players: Option<u8>,
    /// Local parking space. Omit to take the first available space.
    #[arg(long,value_parser=clap::value_parser!(u8).range(0..=7))]
    pub seat: Option<u8>,
    /// divide, lake, grounds, playground, snow, planet, hall
    #[arg(long,default_value=maps::MAPS[0].key,value_parser=parse_map)]
    pub map: &'static Map,
    /// Visual style. Every one can also be picked while driving.
    /// Natural, unless the window remembers another one.
    #[arg(long,value_parser=parse_look)]
    pub look: Option<usize>,
    /// Where to begin. The lake has slip, beach, trees, bar, island, ford, meadow
    /// and pad, snow a place for each kind of it, and the hall one for each
    /// experiment. Divide has route, bog, coast, quarry, rollover and dam, and grounds
    /// dirt, gravel, sand, wet-sand, mud and flooded. Playground has sprint,
    /// clearance, stairs, ramps, mount, balance and grip. A wrong name lists them
    #[arg(long, visible_alias = "site")]
    scenario: Option<String>,
    /// What to start in: pickup, person, crate, boat, skiff, wheel or flange, and on the
    /// lake lander, rocket or orbiter. Any other than the pickup is put beside it
    /// where the map has no place for it.
    #[arg(long, value_parser=craft)]
    pub craft: Option<&'static Card>,
    #[arg(long, default_value_t = 42)]
    pub seed: u32,
    /// Begin with this configuration of parameters, by its name or from a file.
    #[arg(long)]
    pub configuration: Option<String>,
    /// Fixed steps of the world in each second, from 15 to 240. Without this the window
    /// steps by the time that has passed, and a replay takes 60, one for each frame.
    #[arg(long, value_parser=parse_ticks)]
    pub ticks: Option<f64>,
    /// Steps from 1/240 to 1/30 s, each of another length, as the window can have them.
    /// They are the same in each run, and the replay takes as long as with even ones.
    #[arg(long, requires = "blind", conflicts_with = "ticks")]
    pub uneven: bool,
    /// Detail from 0 to 3. It is 2, unless the window remembers another one.
    #[arg(long,value_parser=clap::value_parser!(u8).range(0..=3))]
    pub quality: Option<u8>,
    /// Let rays find the shadows of the sun, where the graphics card can.
    #[arg(long)]
    pub rays: bool,
    #[arg(long,default_value_t=1440,value_parser=clap::value_parser!(u32).range(160..=7680))]
    pub width: u32,
    #[arg(long,default_value_t=900,value_parser=clap::value_parser!(u32).range(120..=4320))]
    pub height: u32,
    /// Run scripted input and GPU rendering without a window.
    #[arg(long)]
    pub headless: bool,
    /// Use the reference body in fitted shorts for validation pictures.
    #[arg(long, requires = "headless")]
    pub base_body: bool,
    /// Read and save terrain here. Headless runs otherwise use only memory.
    #[arg(long, value_name = "DIR", conflicts_with_all = ["no_store", "join"])]
    pub store: Option<PathBuf>,
    /// Play without loading or saving terrain.
    #[arg(long)]
    pub no_store: bool,
    /// Number of frames, including initial frame zero.
    #[arg(long,default_value_t=1,value_parser=clap::value_parser!(u32).range(1..))]
    pub frames: u32,
    /// Exclude the first N frames from the warm measurements.
    #[arg(long, default_value_t = 30)]
    pub warmup: u32,
    /// PNG output directory.
    #[arg(long, requires = "headless")]
    pub capture: Option<PathBuf>,
    /// Record desktop frame timing, controls and physical state to a JSONL file.
    #[arg(long, conflicts_with = "headless")]
    pub session_log: Option<PathBuf>,
    /// Close the window at the first picture of the world, say what took how long until then,
    /// and fail if it was more than so many seconds.
    #[arg(long, value_name = "SECONDS", conflicts_with = "headless")]
    pub start_within: Option<f32>,
    /// Capture interval. The last frame is always included.
    #[arg(long,default_value_t=1,value_parser=clap::value_parser!(u32).range(1..))]
    pub every: u32,
    /// Begin to draw and to capture at this frame. The world runs from the start.
    #[arg(long, default_value_t = 0, requires = "capture")]
    pub from: u32,
    /// JSON input events as documented in REPLAY.md.
    #[arg(long, requires = "headless")]
    pub script: Option<PathBuf>,
    #[arg(long, requires = "headless")]
    pub metrics: Option<PathBuf>,
    /// Per-frame JSONL with independently sampled wheels and ground.
    #[arg(long, requires = "headless")]
    pub trace: Option<PathBuf>,
    /// Play the script and write its trace or what its ticks took, but draw nothing.
    /// Needs no graphics card.
    #[arg(long, requires = "headless", conflicts_with_all = ["capture", "metrics", "film"])]
    pub blind: bool,
    /// Draw only the frames that are saved, as a display does that shows every second
    /// tick. For long films on a machine without a graphics card.
    #[arg(long, requires = "capture", conflicts_with_all = ["metrics", "timings", "film"])]
    pub sparse: bool,
    /// Wait for nothing that loads beside the frames, and take a step's time for each, so that
    /// the pictures show what a player sees after the start.
    #[arg(long, requires = "headless", conflicts_with_all = ["film", "blind", "sparse"])]
    pub impatient: bool,
    /// Per-frame wall times and geometry transfers, separate from deterministic state.
    #[arg(long, requires = "headless")]
    pub timings: Option<PathBuf>,
    /// Include whole-world mass differences in the trace every N frames.
    #[arg(long,requires="trace",value_parser=clap::value_parser!(u32).range(1..))]
    pub inventory_every: Option<u32>,
    #[arg(long)]
    pub no_hud: bool,
    #[command(flatten)]
    pub film: Film,
    /// Print the credits of the embedded models and field recordings and exit.
    #[arg(long)]
    pub credits: bool,
}
impl Options {
    pub fn look(&self) -> usize {
        self.look.unwrap_or(0)
    }
    pub fn quality(&self) -> u8 {
        self.quality.unwrap_or(2)
    }
    /// The catalogue can change between visits. Ignore a place that went away.
    pub fn resume(&mut self, key: &str, site: &str, seed: u32) {
        if let Ok(map) = maps::find(key)
            && map.site(Some(site)).is_ok()
        {
            self.map = map;
            self.scenario = Some(site.to_owned());
            self.seed = seed;
        }
    }
    /// Where to begin on the chosen map.
    pub fn site(&self) -> Result<&'static Site> {
        let site = self.map.site(self.scenario.as_deref())?;
        if let Some(craft) = self.craft {
            ensure!(self.map.takes(craft), "{craft:?} is not on this map");
            ensure!(site.show.is_none(), "nobody gets into an experiment");
        }
        ensure!(
            self.from < self.frames || !self.headless,
            "--from leaves out all of the {} frames",
            self.frames
        );
        Ok(site)
    }
    pub fn size(&self) -> [u32; 2] {
        [self.width, self.height]
    }
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct PointInput {
    pub point: [f64; 3],
}
#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct ToolInput {
    pub point: [f64; 3],
    pub tool: String,
    pub material: Option<String>,
    pub radius: Option<f64>,
    pub strength: Option<f64>,
    pub moisture: Option<f64>,
    /// One click, instead of a button that stays down.
    #[serde(default)]
    pub click: bool,
}
#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Column {
    pub point: [f64; 3],
    pub material: String,
    pub radius: f64,
    pub height: f64,
}
/// A place on the ground, alone or with the speed on the way there.
#[derive(Deserialize, Debug)]
#[serde(untagged)]
pub enum Stop {
    Paced([f64; 3]),
    At([f64; 2]),
}
/// Places to drive or walk through, at a speed in m/s.
#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct DriveInput {
    pub to: Vec<Stop>,
    /// To each place without one of its own. Backwards when negative. Nobody on
    /// foot minds it.
    #[serde(default = "DriveInput::usual")]
    pub speed: f64,
}
impl DriveInput {
    fn usual() -> f64 {
        8.
    }
    /// Each place with the speed on the way there.
    pub fn places(&self) -> impl Iterator<Item = ([f64; 2], f64)> + '_ {
        self.to.iter().map(move |stop| match *stop {
            Stop::Paced([x, z, speed]) => ([x, z], speed),
            Stop::At(place) => (place, self.speed),
        })
    }
}
/// Who looks at the craft: somebody at a place, or somebody who keeps beside it.
#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields, untagged)]
pub enum WatchInput {
    From { from: [f64; 2], height: f64 },
    Beside { beside: [f64; 3] },
}
/// A place of the panel of places.
#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct PlaceInput {
    pub map: String,
    pub site: Option<String>,
}
impl PlaceInput {
    pub fn find(&self) -> Result<(&'static Map, &'static Site)> {
        let map = maps::find(&self.map)?;
        Ok((map, map.site(self.site.as_deref())?))
    }
}
/// Heat in W and smoke in kg/s from burning material at a map position.
#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Fire {
    pub at: [f64; 3],
    pub radius: f64,
    pub heat: f64,
    pub smoke: f64,
}
/// Put a craft down in any attitude, to start a take with a dropped motorcycle or with
/// somebody on the ground. It falls from there by itself.
#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct LayInput {
    pub craft: String,
    pub at: [f64; 2],
    #[serde(default)]
    pub heading: f64,
    /// Over to the left, and nose down, rad.
    #[serde(default)]
    pub tilt: [f64; 2],
    /// Metres over where it would stand.
    #[serde(default)]
    pub above: f64,
    /// How far the handlebar is turned to the left, rad.
    #[serde(default)]
    pub bars: f64,
}
/// Fly the detached camera to another target without changing the viewing angle.
#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct FlightInput {
    pub to: [f64; 3],
    pub seconds: f64,
}
/// Weather that passes over the map.
#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct SkyInput {
    /// Days since New Year. The map has a season of its own.
    pub day: Option<f64>,
    /// By the sun.
    pub hour: f64,
    /// Seconds of the planet in one of the game.
    pub pace: f64,
}
fn optional<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Event {
    pub tick: u32,
    pub anchor: Option<[String; 2]>,
    pub target_cell: Option<[String; 2]>,
    pub relocate_cell: Option<[String; 2]>,
    pub probes: Option<Vec<[f64; 3]>>,
    pub throttle: Option<f64>,
    pub brake: Option<bool>,
    pub steer: Option<f64>,
    pub low_gear: Option<bool>,
    pub diff_lock: Option<bool>,
    pub four_wheel_drive: Option<bool>,
    pub tyre: Option<String>,
    pub craft: Option<String>,
    pub lay: Option<Vec<LayInput>>,
    pub keys: Option<Vec<String>>,
    pub press: Option<Vec<String>>,
    pub place: Option<PlaceInput>,
    #[serde(default)]
    pub restart: bool,
    pub fly: Option<FlightInput>,
    #[serde(default, deserialize_with = "optional")]
    pub drive: Option<Option<DriveInput>>,
    #[serde(default, deserialize_with = "optional")]
    pub watch: Option<Option<WatchInput>>,
    #[serde(default, deserialize_with = "optional")]
    pub tree: Option<Option<[[f64; 3]; 2]>>,
    /// Parameters by their path, in SI. Null puts one back.
    pub set: Option<BTreeMap<String, Option<Value<String>>>>,
    pub pause: Option<bool>,
    pub rescue: Option<bool>,
    pub relocate: Option<[f64; 3]>,
    pub yaw: Option<f64>,
    pub pitch: Option<f64>,
    pub range: Option<f64>,
    pub follow: Option<bool>,
    /// Where the player looks from, by the name in the panel.
    pub camera: Option<String>,
    pub target: Option<[f64; 3]>,
    #[serde(default, deserialize_with = "optional")]
    pub above_water: Option<Option<f64>>,
    pub view: Option<u8>,
    #[serde(default, deserialize_with = "optional")]
    pub brush: Option<Option<ToolInput>>,
    pub column: Option<Column>,
    #[serde(default, deserialize_with = "optional")]
    pub probe: Option<Option<PointInput>>,
    pub rain: Option<f64>,
    pub temperature: Option<f64>,
    pub wind: Option<f64>,
    pub wind_towards: Option<f64>,
    #[serde(default, deserialize_with = "optional")]
    pub sky: Option<Option<SkyInput>>,
    pub sky_pace: Option<f64>,
    pub fires: Option<Vec<Fire>>,
    pub tide: Option<bool>,
    /// A configuration by its name or file.
    pub configuration: Option<String>,
    /// What stands in the search of the menu of parameters.
    pub search: Option<String>,
    #[serde(default, deserialize_with = "optional")]
    pub panel: Option<Option<Panel>>,
}
fn coordinates(point: [f64; 3]) -> Result<()> {
    ensure!(
        point.into_iter().all(|v| v.is_finite() && v.abs() <= 1e7),
        "use a signed cell anchor for very distant locations"
    );
    Ok(())
}
pub fn chart(at: &[String; 2]) -> Result<Location> {
    let [x, z] = [at[0].parse::<i128>()?, at[1].parse::<i128>()?];
    ensure!(
        [x, z].into_iter().all(|v| v.unsigned_abs() <= 1 << 116),
        "anchor exceeds supported range"
    );
    Ok(Location::at_cell(x, z))
}
impl Event {
    fn validate(&self) -> Result<()> {
        if let Some(a) = &self.anchor {
            ensure!(self.tick == 0, "set the reference anchor at tick 0");
            chart(a)?;
        }
        for (cell, offset) in [
            (&self.target_cell, self.target),
            (&self.relocate_cell, self.relocate),
        ] {
            if let Some(c) = cell {
                ensure!(
                    offset.is_some(),
                    "a cell requires its metric offset in the same event"
                );
                chart(c)?;
            }
        }
        if let Some(Some([from, to])) = self.tree {
            coordinates(from)?;
            coordinates(to)?;
            ensure!(from != to, "a line of sight needs two places");
        }
        if let Some(points) = &self.probes {
            for p in points {
                coordinates(*p)?;
            }
        }
        for p in [self.target, self.relocate].into_iter().flatten() {
            coordinates(p)?;
        }
        if let Some(Some(p)) = &self.probe {
            coordinates(p.point)?;
        }
        for v in [self.throttle, self.steer].into_iter().flatten() {
            ensure!((-1.0..=1.).contains(&v), "drive input out of range");
        }
        ensure!(
            self.range.is_none_or(|r| (0.16..=1250.).contains(&r)),
            "camera range outside 0.16 to 1250 metres"
        );
        ensure!(
            self.pitch.is_none_or(|p| p.abs() <= 1.56),
            "pitch outside viewing hemisphere"
        );
        ensure!(
            self.view.unwrap_or_default() <= 7,
            "view must be 0 through 7"
        );
        ensure!(
            self.rain.is_none_or(|x| (0.0..=500.).contains(&x)),
            "rain outside 0 to 500 mm/h"
        );
        ensure!(
            self.temperature.is_none_or(|x| (-80.0..=70.).contains(&x)),
            "temperature outside -80 to 70 C"
        );
        ensure!(
            self.wind.is_none_or(|x| (0.0..=40.).contains(&x)),
            "wind outside 0 to 40 m/s"
        );
        ensure!(
            self.wind_towards.is_none_or(f64::is_finite),
            "the wind blows nowhere"
        );
        if let Some(fires) = &self.fires {
            ensure!(
                fires.len() <= 128
                    && fires.iter().all(|f| f.at.iter().all(|p| p.abs() <= 1e7)
                        && (0.1..=400.).contains(&f.radius)
                        && (0. ..=1e12).contains(&f.heat)
                        && (0. ..=1e5).contains(&f.smoke)
                        && f.heat + f.smoke > 0.),
                "invalid fire position, radius, heat, smoke or count"
            );
        }
        let paces = self
            .sky
            .iter()
            .flatten()
            .map(|s| s.pace)
            .chain(self.sky_pace);
        ensure!(
            paces.into_iter().all(|x| (0.0..=1e4).contains(&x)),
            "pace of the sky outside 0 to 10,000"
        );
        if let Some(Some(s)) = &self.sky {
            ensure!(
                (0.0..=24.).contains(&s.hour) && s.day.is_none_or(|d| (0.0..366.).contains(&d)),
                "no such day or hour"
            );
        }
        if let Some(name) = &self.craft {
            craft(name)?;
        }
        for lay in self.lay.iter().flatten() {
            craft(&lay.craft)?;
            coordinates([lay.at[0], lay.above, lay.at[1]])?;
            let turns = [lay.heading, lay.tilt[0], lay.tilt[1], lay.bars];
            ensure!(turns.iter().all(|a| a.abs() <= 7.), "lay it within a turn");
        }
        for name in self.keys.iter().chain(&self.press).flatten() {
            key(name)?;
        }
        if let Some(fly) = &self.fly {
            coordinates(fly.to)?;
            ensure!(
                fly.seconds.is_finite() && fly.seconds > 0.,
                "flight needs a positive duration"
            );
        }
        if let Some(place) = &self.place {
            ensure!(!self.restart, "choose a place or restart this one");
            place.find()?;
        }
        if let Some(Some(way)) = &self.drive {
            for ([x, z], speed) in way.places() {
                ensure!((0.2..=60.).contains(&speed.abs()), "drive at 0.2 to 60 m/s");
                coordinates([x, 0., z])?;
            }
        }
        match self.watch {
            Some(Some(WatchInput::From {
                from: [x, z],
                height,
            })) => coordinates([x, height, z])?,
            Some(Some(WatchInput::Beside { beside })) => coordinates(beside)?,
            _ => {}
        }
        if let Some(tyre) = &self.tyre {
            find(TYRES, tyre)?;
        }
        if let Some(Some(b)) = &self.brush {
            coordinates(b.point)?;
            find(TOOLS, &b.tool)?;
            if let Some(material) = &b.material {
                find(MEDIA, material)?;
            }
            ensure!(
                b.radius.is_none_or(|r| (0.05..=20.).contains(&r)),
                "brush radius must be 0.05 to 20 metres"
            );
            ensure!(
                b.strength.is_none_or(|x| (0.0..=25.).contains(&x)),
                "invalid strength"
            );
            ensure!(
                b.moisture.is_none_or(|x| (0.0..=1.).contains(&x)),
                "invalid moisture"
            );
        }
        if let Some(col) = &self.column {
            coordinates(col.point)?;
            find(MEDIA, &col.material)?;
            ensure!(
                (0.05..=30.).contains(&col.radius) && col.height > 0. && col.height <= 50.,
                "invalid column size"
            );
        }
        Ok(())
    }
}
fn decode(data: &[u8]) -> Result<Vec<Event>> {
    let events: Vec<Event> = serde_json::from_slice(data)?;
    let mut last = 0;
    for event in &events {
        ensure!(event.tick >= last, "out of order tick {}", event.tick);
        event
            .validate()
            .with_context(|| format!("event at tick {}", event.tick))?;
        last = event.tick;
    }
    Ok(events)
}
pub fn load_script(path: Option<&Path>) -> Result<Vec<Event>> {
    let Some(p) = path else { return Ok(vec![]) };
    decode(&fs::read(p)?).with_context(|| format!("script {}", p.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_reference_body_is_only_for_headless_pictures() {
        assert!(Options::try_parse_from(["lab", "--base-body"]).is_err());
        assert!(
            Options::try_parse_from(["lab", "--headless", "--craft", "person", "--base-body"])
                .is_ok()
        );
    }

    #[test]
    fn measured_height_steps_are_not_quantized_to_centimetres() {
        for (h, ok) in [
            (0.001, true),
            (0.0001, true),
            (0., false),
            (-0.1, false),
            (50.1, false),
        ] {
            let s = serde_json::json!([{"tick":1,"column":{"point":[0,0,0],"radius":0.72,"height":h,"material":"sand"}}]);
            assert_eq!(decode(s.to_string().as_bytes()).is_ok(), ok);
        }
    }
    #[test]
    fn exact_event_contract() {
        let e = decode(br#"[{"tick":0,"lowGear":true,"tyre":"offRoad"},{"tick":8,"brush":null}]"#)
            .unwrap();
        assert!(e[0].brush.is_none());
        assert!(matches!(e[1].brush, Some(None)));
        assert!(decode(br#"[{"tick":0,"tyres":"typo"}]"#).is_err());
        assert!(decode(br#"[{"tick":0,"steer":2.0}]"#).is_err());
        assert!(decode(br#"[{"tick":0,"view":2}]"#).is_ok());
        assert!(decode(br#"[{"tick":0,"view":7}]"#).is_ok());
        assert!(decode(br#"[{"tick":0,"view":8}]"#).is_err());
        assert!(decode(br#"[{"tick":3},{"tick":2}]"#).is_err());
        assert!(
            decode(br#"[{"tick":0,"press":["E"],"place":{"map":"lake","site":"slip"}}]"#).is_ok()
        );
        assert!(decode(br#"[{"tick":0,"place":{"map":"lake","site":"bog"}}]"#).is_err());
        assert!(decode(br#"[{"tick":0,"anchor":["-1237940039285380274899124224","40"]}]"#).is_ok());
    }
    #[test]
    fn local_offsets_survive_a_distant_observer_change() {
        let data=br#"[{"tick":60,"target":[0.003,2,-0.001],"targetCell":["-1237940039285380274899124224","40"],"probes":[[0,0,0],[0.2,0,0.3]]}]"#;
        let e = &decode(data).unwrap()[0];
        let at = chart(e.target_cell.as_ref().unwrap()).unwrap();
        assert_eq!(at.cell, [-(1 << 90), 40]);
        let p = at.translated(e.target.unwrap());
        assert!((p.relative_to(at)[2] + 0.001).abs() < 1e-12);
        assert!(decode(br#"[{"tick":4,"targetCell":["0","1"]}]"#).is_err());
        assert!(decode(br#"[{"tick":4,"relocateCell":["340282366920938463463374607431768211455","0"],"relocate":[0,1,2]}]"#).is_err());
    }
    #[test]
    fn registered_keys_map_back_to_their_values() {
        fn check<T: Copy + Eq + std::fmt::Debug>(table: &[Choice<T>]) {
            for x in table {
                assert_eq!(find(table, entry(table, x.value).key).unwrap(), x.value);
            }
        }
        check(TOOLS);
        check(MEDIA);
        check(TYRES);
    }
    #[test]
    fn documented_example_is_executable() {
        let data = include_str!("../REPLAY.md")
            .split("```json\n")
            .nth(1)
            .unwrap()
            .split("```")
            .next()
            .unwrap();
        assert_eq!(decode(data.as_bytes()).unwrap().len(), 5);
    }
}
