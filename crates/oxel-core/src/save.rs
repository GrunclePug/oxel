//! Saves: the whole simulation at a tick as RON text, written
//! atomically and loaded back so the run continues exactly.
//!
//! A save holds the tick, the root RNG, the key allocator, the chunks the next
//! tick needs, every keyed entity with the components a [`Registry`] names,
//! and the game's own state ([`GameState`]). It holds no chunk contents and
//! nothing a game rebuilds on load (such as its physics world). A run that
//! draws frames may add the renderer's frame-to-frame state as an optional
//! render section ([`with_render`]), which the simulation never reads. Entities are written archetype by archetype in the world's
//! iteration order, and loading spawns them in that order, so queries visit
//! them in the same order after a load as before it.
//!
//! [Disk slots](write_file) pin their own root in a world store shared by
//! game and seed. The required addresses also travel with the RON so a slot
//! copied on its own still works. Its source regenerates the clean cubes.

use std::any::TypeId;
use std::fs::File;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use hecs::{Archetype, ColumnBatchType, Component, EntityBuilder, TypeInfo};
use oxel_chunks::Address;
use ron::value::RawValue;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::Rng;
use crate::dump::one_line;
use crate::sim::{EntityKey, Sim, Tick};

mod cubes;

/// The save format this build writes and reads.
pub const FORMAT: u32 = 1;

#[derive(Deserialize, Serialize)]
struct Cube {
    face: Option<u8>,
    level: u8,
    ijh: [i128; 3],
}

fn write_cubes<S: serde::Serializer>(addresses: &[Address], out: S) -> Result<S::Ok, S::Error> {
    out.collect_seq(addresses.iter().map(|address| Cube {
        face: address.face(),
        level: address.level(),
        ijh: address.ijh(),
    }))
}

fn read_cubes<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Vec<Address>, D::Error> {
    // Compact RON omits struct names. Decode by the fields of each format.
    #[derive(Deserialize)]
    #[serde(rename = "ChunkCoord")]
    struct Scene {
        x: i32,
        y: i32,
        z: i32,
    }

    let raw = <&RawValue>::deserialize(input)?;
    if let Ok(coords) = ron::from_str::<Vec<Scene>>(raw.get_ron()) {
        return Ok(coords
            .into_iter()
            .map(|c| crate::scene::address(c.x, c.y, c.z))
            .collect());
    }
    ron::from_str::<Vec<Cube>>(raw.get_ron())
        .map_err(serde::de::Error::custom)?
        .into_iter()
        .map(|cube| match cube.face {
            None => Ok(Address::flat(cube.level, cube.ijh)),
            Some(face) => Address::planet(face, cube.level, cube.ijh)
                .ok_or_else(|| serde::de::Error::custom("invalid planet cube")),
        })
        .collect()
}

/// Which game a save belongs to, and the version of that game's save data.
///
/// A game raises `version` when what it saves changes shape, and migrates
/// older saves in [`crate::Game::migrate`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SaveKind {
    /// The game's id, such as `oxel-demo`.
    pub game: &'static str,
    /// The version of the game's save data.
    pub version: u32,
}

/// Errors from saving and loading.
#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    /// The game has no [`SaveKind`].
    #[error("this game doesn't save")]
    Unsupported,
    /// A value couldn't be written as RON.
    #[error("save {name}: {source}")]
    Serialize {
        /// Component or state name.
        name: String,
        /// The serializer's error.
        source: ron::Error,
    },
    /// A saved value couldn't be read back.
    #[error("load {name}: {source}")]
    Deserialize {
        /// Component or state name.
        name: String,
        /// The parser's error.
        source: Box<ron::error::SpannedError>,
    },
    /// The file ends before the save does.
    #[error("the save is truncated: {0}")]
    Truncated(Box<ron::error::SpannedError>),
    /// The file isn't a save.
    #[error("the save is malformed: {0}")]
    Malformed(String),
    /// The save belongs to another game.
    #[error("the save is for game {found:?}, not {want:?}")]
    WrongGame {
        /// The game in the header.
        found: String,
        /// The game loading it.
        want: String,
    },
    /// The save format is newer than this build reads.
    #[error("the save format {found} is newer than {supported}, the newest this build reads")]
    NewerFormat {
        /// The format in the header.
        found: u32,
        /// [`FORMAT`].
        supported: u32,
    },
    /// The save format is older than this build reads.
    #[error("the save format {found} is older than {supported}, and no migration exists")]
    OlderFormat {
        /// The format in the header.
        found: u32,
        /// [`FORMAT`].
        supported: u32,
    },
    /// The game's save data is newer than this build of the game.
    #[error("the save holds {game} save data version {found}, newer than {supported}")]
    NewerVersion {
        /// The game.
        game: String,
        /// The version in the header.
        found: u32,
        /// The game's [`SaveKind::version`].
        supported: u32,
    },
    /// The game's save data is older, and the game can't migrate it.
    #[error(
        "the save holds {game} save data version {found}, and {game} has no migration to {supported}"
    )]
    NoMigration {
        /// The game.
        game: String,
        /// The version in the file.
        found: u32,
        /// The game's [`SaveKind::version`].
        supported: u32,
    },
    /// The save names a component the registry doesn't have.
    #[error("component {0:?} isn't registered")]
    UnknownComponent(String),
    /// An entity has a component the registry doesn't name, so saving it would lose it.
    #[error("entity {0} has a component no registry entry names")]
    Unregistered(u64),
    /// An entity has no [`EntityKey`], so it can't be saved.
    #[error("{0} entities have no EntityKey")]
    Unkeyed(u32),
    /// Two saved entities share a key, or a key isn't below the allocator.
    #[error("entity key {0} is duplicated or not below next_key")]
    BadKey(u64),
    /// Game state is missing a value the game reads.
    #[error("game state {0:?} is missing")]
    MissingState(String),
    /// Game state holds the same name twice.
    #[error("game state {0:?} is saved twice")]
    DuplicateState(String),
    /// Reading or writing the file failed.
    #[error("{path}: {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// The I/O error.
        source: std::io::Error,
    },
}

/// The fields every save starts with, read before the rest so a save from
/// another game or a newer build fails with a clear error.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename = "Save")]
pub struct Header {
    /// The save format ([`FORMAT`]).
    pub format: u32,
    /// The game's id.
    pub game: String,
    /// The version of the game's save data.
    pub version: u32,
}

/// A whole save, as written to the file.
///
/// Migrations ([`crate::Game::migrate`]) edit one of these before it loads.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename = "Save")]
pub struct SaveFile {
    /// The save format ([`FORMAT`]).
    pub format: u32,
    /// The game's id.
    pub game: String,
    /// The version of the game's save data.
    pub version: u32,
    /// Ticks completed.
    pub tick: Tick,
    /// The root random stream.
    pub rng: Rng,
    #[cfg(feature = "weather")]
    /// Complete weather process. Older saves initialize its independent stream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weather: Option<crate::weather::WeatherState>,
    #[cfg(not(feature = "weather"))]
    /// Preserve the saved process when adding metadata or render state without a weather simulation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weather: Option<Box<RawValue>>,
    /// The key the next spawn gets.
    pub next_key: u64,
    /// The chunks the next tick needs, loaded again from their source.
    #[serde(serialize_with = "write_cubes", deserialize_with = "read_cubes")]
    pub chunks: Vec<Address>,
    /// Immutable world root for disk saves. The inline list travels with copied slots.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cube_root: Option<oxel_chunks::Digest>,
    /// The entities, one group per archetype, in the world's order.
    pub groups: Vec<Group>,
    /// The game's own state.
    pub state: Vec<(String, Box<RawValue>)>,
    /// The renderer's frame-to-frame state, if the run that saved drew
    /// frames ([`with_render`]). The simulation never reads it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub render: Option<Box<RawValue>>,
    /// What a save list shows ([`with_meta`]). The simulation never reads it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<SaveMeta>,
}

impl SaveFile {
    /// Renames a game-state entry during migration, preserving its serialized value.
    ///
    /// # Errors
    ///
    /// Returns [`SaveError::MissingState`] for an absent source or
    /// [`SaveError::DuplicateState`] if another entry already has the new name.
    pub fn rename_state(&mut self, old: &str, new: &str) -> Result<(), SaveError> {
        let index = self
            .state
            .iter()
            .position(|(name, _)| name == old)
            .ok_or_else(|| SaveError::MissingState(old.into()))?;
        if old != new && self.state.iter().any(|(name, _)| name == new) {
            return Err(SaveError::DuplicateState(new.into()));
        }
        self.state[index].0 = new.into();
        Ok(())
    }

    /// Reads a game-state entry during migration, as [`GameState::get`] does.
    ///
    /// # Errors
    ///
    /// Returns [`SaveError::MissingState`] if there is none and
    /// [`SaveError::Deserialize`] if it doesn't read as a `T`.
    pub fn get_state<T: DeserializeOwned>(&self, name: &str) -> Result<T, SaveError> {
        get(&self.state, name)
    }

    /// Adds a game-state entry during migration, as [`GameState::put`] does.
    ///
    /// # Errors
    ///
    /// Returns [`SaveError::Serialize`] if it can't be written as RON, and
    /// [`SaveError::DuplicateState`] if `name` is taken.
    pub fn put_state<T: Serialize + ?Sized>(
        &mut self,
        name: &str,
        value: &T,
    ) -> Result<(), SaveError> {
        put(&mut self.state, name, value)
    }
}

/// What a save list shows about a save, written by the runner beside the
/// simulation state. The simulation never reads it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename = "Meta")]
pub struct SaveMeta {
    /// When it was written, in seconds since the Unix epoch (UTC).
    pub saved_at: u64,
    /// The game's own one-line label (a player's name and level), if any.
    #[serde(default)]
    pub label: String,
}

/// A save's header and list metadata, read without building its entities.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename = "Save")]
pub struct Summary {
    /// The save format ([`FORMAT`]).
    pub format: u32,
    /// The game's id.
    pub game: String,
    /// The version of the game's save data.
    pub version: u32,
    /// Ticks completed: the play time at 60 ticks a second.
    pub tick: Tick,
    /// The list metadata, if the save has any.
    #[serde(default)]
    pub meta: Option<SaveMeta>,
}

/// Reads a save's [`Summary`]: header, tick and metadata. The entities are
/// skipped over, never built.
///
/// # Errors
///
/// Returns [`SaveError::Truncated`] or [`SaveError::Malformed`] if `text`
/// isn't a save.
pub fn summary(text: &str) -> Result<Summary, SaveError> {
    ron::from_str(text).map_err(|e| parse_error(text, e))
}

/// Adds list metadata to save text written by [`write()`]; loading ignores it.
///
/// # Errors
///
/// Returns [`SaveError::Truncated`] or [`SaveError::Malformed`] if `text`
/// isn't a save.
pub fn with_meta(text: &str, meta: &SaveMeta) -> Result<String, SaveError> {
    let mut file: SaveFile = ron::from_str(text).map_err(|e| parse_error(text, e))?;
    file.meta = Some(meta.clone());
    to_text(&file)
}

/// The entities of one archetype.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Group {
    /// The registered names of its components, besides the key.
    pub components: Vec<String>,
    /// Its entities, in the archetype's order.
    pub entities: Vec<Saved>,
}

/// One entity: its key and one value per component of its group.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename = "Entity")]
pub struct Saved {
    /// Its [`EntityKey`].
    pub key: u64,
    /// Its components' values, in the group's order.
    pub values: Vec<Box<RawValue>>,
}

type SaveColumn = Box<dyn Fn(&Archetype) -> Option<Result<Vec<Box<RawValue>>, SaveError>>>;
type LoadValue = Box<dyn Fn(&RawValue, &mut EntityBuilder) -> Result<(), SaveError>>;

struct Entry {
    name: &'static str,
    info: TypeInfo,
    save: SaveColumn,
    load: LoadValue,
}

/// The component types a save holds, each under a name, with how to write
/// and read it. The engine's own components are registered by
/// [`Registry::engine`]; the game adds its own in [`crate::Game::components`].
pub struct Registry {
    entries: Vec<Entry>,
}

impl Registry {
    /// An empty registry.
    pub fn empty() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// A registry of oxel-core's components: `AnimState`.
    pub fn engine() -> Self {
        let mut r = Self::empty();
        r.component::<crate::AnimState>("AnimState");
        r
    }

    /// Registers component `T` under `name`, saved through its serde form.
    ///
    /// # Panics
    ///
    /// If `name` or `T` is registered already: registrations are fixed code.
    pub fn component<T>(&mut self, name: &'static str) -> &mut Self
    where
        T: Component + Serialize + DeserializeOwned,
    {
        let save: SaveColumn = Box::new(move |arch: &Archetype| {
            let column = arch.get::<&T>()?;
            Some(column.iter().map(|value| raw(name, value)).collect())
        });
        self.push::<T, T>(name, save, Ok)
    }

    /// Registers component `T` under `name`, saved as `S`: `to` turns a
    /// component into its saved form and `from` turns it back. For components
    /// whose serde form is for dumps and leaves something out. `from` rejects
    /// saved data that doesn't fit (a name the game no longer has) with a
    /// message; loading then fails with [`SaveError::Malformed`].
    ///
    /// # Panics
    ///
    /// If `name` or `T` is registered already: registrations are fixed code.
    pub fn component_as<T, S>(
        &mut self,
        name: &'static str,
        to: fn(&T) -> S,
        from: fn(S) -> Result<T, String>,
    ) -> &mut Self
    where
        T: Component,
        S: Serialize + DeserializeOwned + 'static,
    {
        let save: SaveColumn = Box::new(move |arch: &Archetype| {
            let column = arch.get::<&T>()?;
            Some(column.iter().map(|value| raw(name, &to(value))).collect())
        });
        self.push::<T, S>(name, save, from)
    }

    fn push<T: Component, S: DeserializeOwned + 'static>(
        &mut self,
        name: &'static str,
        save: SaveColumn,
        from: fn(S) -> Result<T, String>,
    ) -> &mut Self {
        let info = TypeInfo::of::<T>();
        assert!(
            self.entries
                .iter()
                .all(|e| e.name != name && e.info.id() != info.id()),
            "component {name} is registered twice"
        );
        let load: LoadValue = Box::new(move |value: &RawValue, builder: &mut EntityBuilder| {
            let saved: S = value.into_rust().map_err(|source| SaveError::Deserialize {
                name: name.to_string(),
                source: Box::new(source),
            })?;
            let component = from(saved)
                .map_err(|msg| SaveError::Malformed(format!("component {name}: {msg}")))?;
            builder.add(component);
            Ok(())
        });
        self.entries.push(Entry {
            name,
            info,
            save,
            load,
        });
        self
    }

    fn find(&self, name: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.name == name)
    }
}

/// The game's own state in a save: named values, like a dump's resources.
#[derive(Clone, Debug, Default)]
pub struct GameState {
    values: Vec<(String, Box<RawValue>)>,
}

impl GameState {
    /// Adds `value` under `name`.
    ///
    /// # Errors
    ///
    /// Returns [`SaveError::Serialize`] if it can't be written as RON, and
    /// [`SaveError::DuplicateState`] if `name` is taken.
    pub fn put<T: Serialize + ?Sized>(&mut self, name: &str, value: &T) -> Result<(), SaveError> {
        put(&mut self.values, name, value)
    }

    /// Reads the value saved under `name`.
    ///
    /// # Errors
    ///
    /// Returns [`SaveError::MissingState`] if there is none and
    /// [`SaveError::Deserialize`] if it doesn't read as a `T`.
    pub fn get<T: DeserializeOwned>(&self, name: &str) -> Result<T, SaveError> {
        get(&self.values, name)
    }
}

fn put<T: Serialize + ?Sized>(
    state: &mut Vec<(String, Box<RawValue>)>,
    name: &str,
    value: &T,
) -> Result<(), SaveError> {
    if state.iter().any(|(n, _)| n == name) {
        return Err(SaveError::DuplicateState(name.to_string()));
    }
    let value = raw(name, value)?;
    state.push((name.to_string(), value));
    Ok(())
}

fn get<T: DeserializeOwned>(state: &[(String, Box<RawValue>)], name: &str) -> Result<T, SaveError> {
    let (_, value) = state
        .iter()
        .find(|(n, _)| n == name)
        .ok_or_else(|| SaveError::MissingState(name.to_string()))?;
    value.into_rust().map_err(|source| SaveError::Deserialize {
        name: name.to_string(),
        source: Box::new(source),
    })
}

fn raw<T: Serialize + ?Sized>(name: &str, value: &T) -> Result<Box<RawValue>, SaveError> {
    let text = one_line(value).map_err(|source| SaveError::Serialize {
        name: name.to_string(),
        source,
    })?;
    RawValue::from_boxed_ron(text.into_boxed_str()).map_err(|source| SaveError::Deserialize {
        name: name.to_string(),
        source: Box::new(source),
    })
}

/// Writes `sim` and `state` as a save of `kind`, noting `chunks` as the ones
/// the next tick needs.
///
/// # Errors
///
/// Returns [`SaveError::Unkeyed`] for entities without a key,
/// [`SaveError::Unregistered`] for one with a component `registry` doesn't
/// name, and serialization errors.
pub fn write(
    kind: SaveKind,
    registry: &Registry,
    sim: &Sim,
    chunks: &[Address],
    state: GameState,
) -> Result<String, SaveError> {
    to_text(&capture(kind, registry, sim, chunks, state)?)
}

pub(crate) fn capture(
    kind: SaveKind,
    registry: &Registry,
    sim: &Sim,
    chunks: &[Address],
    state: GameState,
) -> Result<SaveFile, SaveError> {
    let key_id = TypeId::of::<EntityKey>();
    let mut groups = Vec::new();
    for arch in sim.world.archetypes() {
        let Some(keys) = arch.get::<&EntityKey>() else {
            if arch.is_empty() || arch.component_types().len() == 0 {
                continue;
            }
            return Err(SaveError::Unkeyed(arch.len()));
        };
        let mut names = Vec::new();
        let mut values: Vec<Vec<Box<RawValue>>> = (0..arch.len()).map(|_| Vec::new()).collect();
        for entry in &registry.entries {
            let Some(column) = (entry.save)(arch) else {
                continue;
            };
            names.push(entry.name.to_string());
            for (row, value) in values.iter_mut().zip(column?) {
                row.push(value);
            }
        }
        let covered = arch
            .component_types()
            .all(|t| t == key_id || registry.entries.iter().any(|e| e.info.id() == t));
        if !covered {
            match keys.iter().next() {
                Some(key) => return Err(SaveError::Unregistered(key.0)),
                // An empty archetype with a type the save can't name: nothing
                // keyed can be in it, so it is left out.
                None => continue,
            }
        }
        let entities = keys
            .iter()
            .zip(values)
            .map(|(key, values)| Saved { key: key.0, values })
            .collect();
        groups.push(Group {
            components: names,
            entities,
        });
    }
    let file = SaveFile {
        format: FORMAT,
        game: kind.game.to_string(),
        version: kind.version,
        tick: sim.tick,
        rng: sim.rng.clone(),
        #[cfg(feature = "weather")]
        weather: sim.weather.clone(),
        #[cfg(not(feature = "weather"))]
        weather: None,
        next_key: sim.key_counter(),
        chunks: chunks.to_vec(),
        cube_root: None,
        groups,
        state: state.values,
        render: None,
        meta: None,
    };
    Ok(file)
}

/// A save as text, the way [`write()`] lays it out.
pub(crate) fn to_text(file: &SaveFile) -> Result<String, SaveError> {
    let config = ron::ser::PrettyConfig::new()
        .struct_names(true)
        .depth_limit(4)
        .separator(" ".to_string())
        .new_line("\n".to_string());
    let mut text =
        ron::ser::to_string_pretty(file, config).map_err(|source| SaveError::Serialize {
            name: "save".to_string(),
            source,
        })?;
    text.push('\n');
    Ok(text)
}

/// Parses a save and checks its header against `kind`. A save whose game
/// data is older than `kind.version` parses; the caller migrates it.
///
/// # Errors
///
/// Returns [`SaveError::Truncated`] when the text ends early,
/// [`SaveError::Malformed`] when it isn't a save, [`SaveError::WrongGame`],
/// [`SaveError::NewerFormat`], [`SaveError::OlderFormat`] and
/// [`SaveError::NewerVersion`].
pub fn read(text: &str, kind: SaveKind) -> Result<SaveFile, SaveError> {
    let header: Header = ron::from_str(text).map_err(|e| parse_error(text, e))?;
    if header.game != kind.game {
        return Err(SaveError::WrongGame {
            found: header.game,
            want: kind.game.to_string(),
        });
    }
    if header.format > FORMAT {
        return Err(SaveError::NewerFormat {
            found: header.format,
            supported: FORMAT,
        });
    }
    if header.format < FORMAT {
        return Err(SaveError::OlderFormat {
            found: header.format,
            supported: FORMAT,
        });
    }
    if header.version > kind.version {
        return Err(SaveError::NewerVersion {
            game: header.game,
            found: header.version,
            supported: kind.version,
        });
    }
    ron::from_str(text).map_err(|e| parse_error(text, e))
}

/// A parse error that stops at the end of the text is a cut-off save.
fn parse_error(text: &str, e: ron::error::SpannedError) -> SaveError {
    let body = text.trim_end();
    let last_line = body.lines().count().max(1);
    if e.code == ron::Error::Eof || e.span.end.line >= last_line {
        SaveError::Truncated(Box::new(e))
    } else {
        SaveError::Malformed(e.to_string())
    }
}

/// What [`restore`] rebuilds: the simulation, the game's state and the chunks
/// the next tick needs.
pub struct Restored {
    /// The simulation with every saved entity.
    pub sim: Sim,
    /// The game's own state.
    pub state: GameState,
    /// The chunks the next tick needs.
    pub chunks: Vec<Address>,
}

/// Rebuilds the simulation a save holds.
///
/// # Errors
///
/// Returns [`SaveError::UnknownComponent`] for a component `registry`
/// doesn't name, [`SaveError::BadKey`] for duplicate keys, and
/// [`SaveError::Malformed`] or [`SaveError::Deserialize`] for values that
/// don't fit.
pub fn restore(file: SaveFile, registry: &Registry) -> Result<Restored, SaveError> {
    let mut sim = Sim::restored(file.tick, file.rng, file.next_key);
    #[cfg(feature = "weather")]
    {
        sim.weather = file.weather;
    }
    for group in &file.groups {
        let entries = group
            .components
            .iter()
            .map(|name| {
                registry
                    .find(name)
                    .ok_or_else(|| SaveError::UnknownComponent(name.clone()))
            })
            .collect::<Result<Vec<_>, _>>()?;
        if group.entities.is_empty() {
            // Recreate the archetype, so entities moving into it later sit
            // where they would have in the world that was saved.
            let mut ty = ColumnBatchType::new();
            ty.add::<EntityKey>();
            for entry in &entries {
                ty.add_dynamic(entry.info);
            }
            let batch = ty
                .into_batch(0)
                .build()
                .map_err(|_| SaveError::Malformed("empty archetype".to_string()))?;
            sim.world.spawn_column_batch(batch);
            continue;
        }
        for saved in &group.entities {
            if saved.values.len() != entries.len() {
                return Err(SaveError::Malformed(format!(
                    "entity {} has {} values for {} components",
                    saved.key,
                    saved.values.len(),
                    entries.len()
                )));
            }
            let mut builder = EntityBuilder::new();
            builder.add(EntityKey(saved.key));
            for (entry, value) in entries.iter().zip(&saved.values) {
                (entry.load)(value, &mut builder)?;
            }
            if !sim.spawn_saved(EntityKey(saved.key), &mut builder) {
                return Err(SaveError::BadKey(saved.key));
            }
        }
    }
    Ok(Restored {
        sim,
        state: GameState { values: file.state },
        chunks: file.chunks,
    })
}

/// Writes `text` to a unique sibling file, syncs it and replaces `path` atomically.
/// Failures before the rename leave the original intact. If syncing the
/// directory fails, the new file is visible but may not survive a crash.
///
/// # Errors
///
/// Returns [`SaveError::Io`] for the step that failed.
pub fn write_atomic(path: &Path, text: &str) -> Result<(), SaveError> {
    write_atomic_with(path, |f| f.write_all(text.as_bytes()))
}

fn write_atomic_with(
    path: &Path,
    fill: impl FnOnce(&mut File) -> std::io::Result<()>,
) -> Result<(), SaveError> {
    let io = |path: &Path| {
        let path = path.to_path_buf();
        move |source| SaveError::Io { path, source }
    };
    let parent = path
        .parent()
        .ok_or_else(|| SaveError::Malformed(format!("{} has no file name", path.display())))?;
    let dir = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(io(path))?;
    fill(tmp.as_file_mut()).map_err(io(tmp.path()))?;
    tmp.as_file().sync_all().map_err(io(tmp.path()))?;
    tmp.persist(path).map_err(|e| io(path)(e.error))?;
    File::open(dir).and_then(|d| d.sync_all()).map_err(io(dir))
}

/// Adds a render section to save text written by [`write()`]: `render` is
/// one RON value, the renderer's frame-to-frame state after the saved tick's
/// frame. Loading ignores it; [`render_of`] reads it back for the renderer.
///
/// # Errors
///
/// Returns [`SaveError::Truncated`] or [`SaveError::Malformed`] if `text`
/// isn't a save, and [`SaveError::Deserialize`] if `render` isn't one RON value.
pub fn with_render(text: &str, render: &str) -> Result<String, SaveError> {
    let mut file: SaveFile = ron::from_str(text).map_err(|e| parse_error(text, e))?;
    file.render = Some(render_value(render)?);
    to_text(&file)
}

pub(crate) fn render_value(render: &str) -> Result<Box<RawValue>, SaveError> {
    RawValue::from_boxed_ron(render.to_string().into_boxed_str()).map_err(|source| {
        SaveError::Deserialize {
            name: "render".to_string(),
            source: Box::new(source),
        }
    })
}

/// The render section of save text, as RON, or `None` if it has none.
///
/// # Errors
///
/// Returns [`SaveError::Truncated`] or [`SaveError::Malformed`] if `text`
/// isn't a save.
pub fn render_of(text: &str) -> Result<Option<String>, SaveError> {
    let file: SaveFile = ron::from_str(text).map_err(|e| parse_error(text, e))?;
    Ok(file.render.map(|r| r.get_ron().to_string()))
}

/// Writes a game slot atomically, recording its required cubes in the world store.
/// On the first overwrite of an old save, keep the original beside it as `.legacy`.
///
/// # Errors
///
/// Returns the store or file error if the save cannot be published.
pub fn write_file(path: &Path, text: &str) -> Result<(), SaveError> {
    let io = |source| SaveError::Io {
        path: path.to_owned(),
        source,
    };
    preserve_original(path).map_err(io)?;
    // A slot manager can also write opaque text, including unreadable slots.
    let Ok(mut file) = ron::from_str::<SaveFile>(text) else {
        return write_atomic(path, text);
    };
    if file.format != FORMAT {
        return write_atomic(path, text);
    }
    if let Some(root) = file.cube_root {
        file.chunks = cubes::load(path, &file, root).map_err(io)?;
    }
    // A failed rename can leave a newer head, but old slots still pin their own roots.
    file.cube_root = Some(cubes::publish(path, &file).map_err(io)?);
    let saved = to_text(&file)?;
    write_atomic(path, &saved)
}

fn preserve_original(path: &Path) -> std::io::Result<()> {
    let previous = match std::fs::read(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if let Ok(file) = ron::de::from_bytes::<SaveFile>(&previous)
        && file.cube_root.is_none()
    {
        let backup = path.with_added_extension("legacy");
        if let Err(e) = std::fs::hard_link(path, &backup) {
            // A retry after a failed rename may already have made this backup.
            if e.kind() != std::io::ErrorKind::AlreadyExists || std::fs::read(backup)? != previous {
                return Err(e);
            }
        }
    }
    Ok(())
}

/// Reads a slot as portable text, restoring the exact required set at its saved root.
///
/// # Errors
///
/// Returns the file or store error if the slot cannot be read.
pub fn read_file(path: &Path) -> Result<String, SaveError> {
    let io = |source| SaveError::Io {
        path: path.to_owned(),
        source,
    };
    let text = std::fs::read_to_string(path).map_err(io)?;
    let Ok(mut file) = ron::from_str::<SaveFile>(&text) else {
        return Ok(text);
    };
    let Some(root) = file.cube_root.take() else {
        return Ok(text);
    };
    file.chunks = cubes::load(path, &file, root).map_err(io)?;
    to_text(&file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AnimState, Clip};
    use glam::DVec3;
    use oxel_asset::AnimId;
    use oxel_combat::Health;

    fn test_registry() -> Registry {
        let mut registry = Registry::engine();
        registry.component::<Health>("Health");
        registry
    }

    #[test]
    fn a_scene_save_migrates_once_and_reopens_at_its_own_root() {
        let dir = tempfile::tempdir().unwrap();
        let slot = dir.path().join("slot.ron");
        let original = include_str!("../tests/fixtures/scene-v1.ron");
        std::fs::write(&slot, original).unwrap();
        let kind = SaveKind {
            game: "test",
            version: 1,
        };
        let file = read(&read_file(&slot).unwrap(), kind).unwrap();
        let first = Address::flat(0, [-7, 5, 2]);
        assert_eq!(file.chunks, [first, Address::flat(0, [8, 0, 0]), first]);
        let migrated = to_text(&file).unwrap();
        write_file(&slot, &migrated).unwrap();
        let backup = slot.with_added_extension("legacy");
        assert_eq!(std::fs::read_to_string(&backup).unwrap(), original);
        let saved = read(&std::fs::read_to_string(&slot).unwrap(), kind).unwrap();
        assert_eq!(saved.rng.seed(), 5);
        let root = saved.cube_root.unwrap();
        let store = cubes::open(&slot, &saved).unwrap();
        assert_eq!(store.head().unwrap().root, root);
        assert_eq!(cubes::required(&store, root).unwrap(), file.chunks);
        // Another writer already holds the database.
        assert_eq!(read_file(&slot).unwrap(), migrated);
        drop(store);

        let mut newer = file.clone();
        newer.chunks = vec![
            Address::planet(2, 4, [1, 8, -3]).unwrap(),
            Address::flat(9, [i128::MAX, i128::MIN, 5]),
        ];
        let second = dir.path().join("later.ron");
        write_file(&second, &to_text(&newer).unwrap()).unwrap();
        assert_eq!(
            read(&read_file(&second).unwrap(), kind).unwrap().chunks,
            newer.chunks
        );
        let reopened = read_file(&slot).unwrap();
        assert_eq!(reopened, migrated);
        assert_eq!(summary(&reopened).unwrap(), summary(original).unwrap());
        assert_eq!(render_of(&reopened).unwrap(), render_of(original).unwrap());
        let restored = restore(read(&reopened, kind).unwrap(), &test_registry()).unwrap();
        assert_eq!(restored.sim.rng, file.rng);
        assert_eq!(restored.state.get::<u32>("score").unwrap(), 17);
        let entity = restored.sim.entity(EntityKey(2)).unwrap();
        assert_eq!(
            restored.sim.world.get::<&Health>(entity).unwrap().current,
            3
        );
        let mut resident = oxel_chunks::Residency::new(oxel_chunks::Empty).unwrap();
        resident.require(&restored.chunks).unwrap();
        assert!(resident.get(first).is_some());

        let other = tempfile::tempdir().unwrap();
        let copy = other.path().join("portable.ron");
        std::fs::copy(&slot, &copy).unwrap();
        assert_eq!(read_file(&copy).unwrap(), migrated);
        // In the original directory the world can supply the entire list.
        let mut thin = saved;
        thin.chunks.clear();
        let thin_text = to_text(&thin).unwrap();
        write_atomic(&copy, &thin_text).unwrap();
        assert!(read_file(&copy).is_err());
        write_atomic(&slot, &thin_text).unwrap();
        assert_eq!(read_file(&slot).unwrap(), migrated);
        let tagged = with_meta(&thin_text, thin.meta.as_ref().unwrap()).unwrap();
        write_file(&slot, &tagged).unwrap();
        assert_eq!(read_file(&slot).unwrap(), migrated);
        assert_eq!(std::fs::read_to_string(backup).unwrap(), original);
    }

    #[test]
    fn compact_scene_records_migrate_without_struct_names() {
        let dir = tempfile::tempdir().unwrap();
        let slot = dir.path().join("slot.ron");
        let compact = include_str!("../tests/fixtures/scene-compact.ron");
        std::fs::write(&slot, compact).unwrap();
        write_file(&slot, compact).unwrap();
        let file: SaveFile = ron::from_str(&read_file(&slot).unwrap()).unwrap();
        assert_eq!(file.chunks[0], Address::flat(0, [-7, 5, 2]));
        assert_eq!(
            std::fs::read_to_string(slot.with_added_extension("legacy")).unwrap(),
            compact
        );
    }

    #[test]
    fn migration_never_overwrites_a_different_backup_and_can_retry() {
        let dir = tempfile::tempdir().unwrap();
        let slot = dir.path().join("slot.ron");
        let original = include_str!("../tests/fixtures/scene-v1.ron");
        std::fs::write(&slot, original).unwrap();
        let backup = slot.with_added_extension("legacy");
        std::fs::write(&backup, "unrelated").unwrap();
        assert!(write_file(&slot, "broken").is_err());
        assert!(write_file(&slot, original).is_err());
        assert_eq!(std::fs::read_to_string(&slot).unwrap(), original);
        assert_eq!(std::fs::read_to_string(&backup).unwrap(), "unrelated");
        std::fs::write(&backup, original).unwrap();
        write_file(&slot, original).unwrap();
        assert!(read_file(&slot).unwrap().contains("Cube("));
    }

    #[test]
    fn an_unreadable_autosave_slot_can_be_reused() {
        let dir = tempfile::tempdir().unwrap();
        let slot = dir.path().join("autosave.ron");
        std::fs::write(&slot, [0xff]).unwrap();
        write_file(&slot, include_str!("../tests/fixtures/scene-v1.ron")).unwrap();
        assert!(read_file(&slot).unwrap().contains("Cube("));
    }

    #[test]
    fn a_failed_write_leaves_the_previous_save() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("slot.ron");
        write_atomic(&path, "first").expect("write");
        // Fails halfway through writing.
        let err = write_atomic_with(&path, |f| {
            f.write_all(b"sec")?;
            Err(std::io::Error::other("disk full"))
        })
        .expect_err("fails");
        assert!(err.to_string().contains("disk full"), "{err}");
        assert_eq!(std::fs::read_to_string(&path).expect("read"), "first");
        let names: Vec<_> = std::fs::read_dir(dir.path())
            .expect("list")
            .map(|e| e.expect("entry").file_name())
            .collect();
        assert_eq!(names, ["slot.ron"], "the temporary file is removed");
        let missing = dir.path().join("missing/slot.ron");
        assert!(write_atomic(&missing, "second").is_err());
    }

    #[test]
    fn overlapping_writes_have_independent_temporary_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("slot.ron");
        let unrelated = dir.path().join(".slot.ron.tmp");
        std::fs::write(&unrelated, "untouched").expect("create sibling");
        write_atomic_with(&path, |outer| {
            outer.write_all(b"first")?;
            write_atomic(&path, "second").expect("inner write");
            assert_eq!(std::fs::read_to_string(&path)?, "second");
            outer.write_all(b" finished")
        })
        .expect("outer write");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "first finished");
        assert_eq!(std::fs::read_to_string(&unrelated).unwrap(), "untouched");
    }

    #[derive(Serialize, Deserialize)]
    struct Body {
        feet: DVec3,
        fall: f64,
        grounded: bool,
        facing: f64,
        stamina: f64,
    }

    /// RON is small and fast enough for a few thousand entities.
    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "measures save speed for the spec; never part of a simulation"
    )]
    fn thousands_of_entities_save_and_load() {
        const N: u32 = 5000;
        let mut sim = Sim::new(3);
        for i in 0..N {
            let x = f64::from(i);
            let anim = AnimState::new(Clip::new(AnimId(i % 4), Tick(u64::from(i))));
            sim.spawn((
                Body {
                    feet: DVec3::new(x * 0.37, 0.1 / (x + 1.0), -x * 1.3),
                    fall: -x / 7.0,
                    grounded: i % 2 == 0,
                    facing: x * 0.001,
                    stamina: 1.0 / (x + 3.0),
                },
                Health::new(i + 1),
                anim,
            ));
        }
        let mut registry = test_registry();
        registry.component::<Body>("Body");
        let kind = SaveKind {
            game: "test",
            version: 1,
        };
        let start = std::time::Instant::now();
        let text = write(kind, &registry, &sim, &[], GameState::default()).expect("write");
        let wrote = start.elapsed();
        let start = std::time::Instant::now();
        let file = read(&text, kind).expect("read");
        let restored = restore(file, &registry).expect("restore");
        let loaded = start.elapsed();
        println!(
            "{N} entities: {} bytes, write {:.1} ms, read {:.1} ms",
            text.len(),
            wrote.as_secs_f64() * 1e3,
            loaded.as_secs_f64() * 1e3
        );
        let again =
            write(kind, &registry, &restored.sim, &[], GameState::default()).expect("write");
        assert!(again == text, "a round trip changes the save");
        assert_eq!(restored.sim.keys().count(), 5000);
    }

    /// A render section rides along without touching the simulation: the
    /// save loads to the same simulation, the section reads back verbatim,
    /// and a save without one reads as `None`.
    #[test]
    fn a_render_section_rides_along() {
        let mut sim = Sim::new(5);
        sim.spawn((Health::new(4),));
        let registry = test_registry();
        let kind = SaveKind {
            game: "test",
            version: 1,
        };
        let plain = write(kind, &registry, &sim, &[], GameState::default()).expect("write");
        assert_eq!(render_of(&plain).expect("read"), None);
        assert!(!plain.contains("render"), "no section unless one is added");
        let section = "Render(version:1,anchor:Some((0.1,-0.0,0.30000000000000004,0.9)))";
        let text = with_render(&plain, section).expect("add");
        assert_eq!(render_of(&text).expect("read").as_deref(), Some(section));
        let restored = restore(read(&text, kind).expect("read"), &registry).expect("restore");
        let again =
            write(kind, &registry, &restored.sim, &[], GameState::default()).expect("write");
        assert!(again == plain, "the render section changed the simulation");
        assert!(with_render(&plain, "Render(").is_err());
        assert!(with_render("Save(format:1", section).is_err());
    }

    #[cfg(not(feature = "weather"))]
    #[test]
    fn editing_a_save_without_weather_support_keeps_its_weather() {
        let kind = SaveKind {
            game: "test",
            version: 1,
        };
        let registry = Registry::engine();
        let plain = write(kind, &registry, &Sim::new(5), &[], GameState::default()).expect("write");
        assert!(!plain.contains("weather:"));
        // A tool without the feature has no knowledge of the saved process's fields.
        let process = "WeatherState(remaining:42,control:Some(Hold(Rain)))";
        let original = plain.replacen(
            "next_key:",
            &format!("weather: Some({process}), next_key:"),
            1,
        );
        // Loading a game that opts out is different from editing its save in place.
        let restored = restore(read(&original, kind).unwrap(), &registry).unwrap();
        let saved = write(kind, &registry, &restored.sim, &[], restored.state).unwrap();
        assert_eq!(saved, plain);

        let labelled = with_meta(&original, &SaveMeta::default()).expect("add metadata");
        let rendered = with_render(&original, "Render(version:1)").expect("add render state");
        for updated in [labelled, rendered] {
            let file = read(&updated, kind).expect("read updated save");
            assert_eq!(file.weather.expect("weather preserved").get_ron(), process);
        }
    }

    /// List metadata rides along like the render section, and a summary
    /// reads it with the header and tick, render section or not.
    #[test]
    fn a_summary_reads_header_tick_and_meta() {
        let mut sim = Sim::new(5);
        sim.spawn((Health::new(4),));
        sim.tick = Tick(4321);
        let registry = test_registry();
        let kind = SaveKind {
            game: "test",
            version: 2,
        };
        let plain = write(kind, &registry, &sim, &[], GameState::default()).expect("write");
        let bare = summary(&plain).expect("summary");
        assert_eq!(
            (bare.game.as_str(), bare.version, bare.tick, bare.meta),
            ("test", 2, Tick(4321), None)
        );
        let meta = SaveMeta {
            saved_at: 1_794_000_000,
            label: "Ada, level 3".to_string(),
        };
        let with = with_render(&plain, "Render(version:1,anchor:None)").expect("render");
        let text = with_meta(&with, &meta).expect("meta");
        let s = summary(&text).expect("summary");
        assert_eq!((s.tick, s.meta.as_ref()), (Tick(4321), Some(&meta)));
        assert!(render_of(&text).expect("read").is_some(), "render kept");
        let restored = restore(read(&text, kind).expect("read"), &registry).expect("restore");
        let again =
            write(kind, &registry, &restored.sim, &[], GameState::default()).expect("write");
        assert!(again == plain, "the metadata changed the simulation");
        assert!(summary("Save(format:1").is_err());
    }
}
