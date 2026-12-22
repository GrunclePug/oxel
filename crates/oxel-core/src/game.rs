//! The game interface and the headless simulation runner.

use std::path::Path;

use anyhow::Context as _;

use crate::chunk::{ChunkCoord, ChunkSource, ChunkView, Chunks};
use crate::dump::{Dump, DumpError};
use crate::input::{Action, InputFrame};
use crate::save::{self, GameState, Registry, SaveError, SaveFile, SaveKind};
use crate::sim::{Sim, Tick};
use crate::snapshot::Snapshot;

/// A setting the pause menu offers the player, such as what the character wears:
/// a heading, its options and the one in effect.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Choice {
    /// The heading, such as `APPAREL`.
    pub name: String,
    /// The options, such as `NUDE`, `UNDERWEAR`, `OUTFIT`.
    pub options: Vec<String>,
    /// The index of the option in effect.
    pub current: usize,
}

/// A game: its simulation, written as plain functions called in order from [`Game::tick`].
///
/// The game owns its resources as fields. The engine owns the [`Sim`] and the
/// chunks, and makes sure every chunk the game requires is resident before
/// [`Game::new`] and each [`Game::tick`] run.
pub trait Game: Sized {
    /// The game's input actions.
    type Action: Action;
    /// What a loaded chunk holds. `()` with [`crate::NoChunks`] for games without chunks.
    type Chunk: Send + 'static;

    /// The loader for the game's chunks. Runs on the loader thread.
    fn chunk_source() -> Box<dyn ChunkSource<Self::Chunk>>;

    /// The chunks [`Game::new`] needs.
    fn start_chunks() -> Vec<ChunkCoord> {
        Vec::new()
    }

    /// Builds the starting world.
    ///
    /// # Errors
    ///
    /// Any error aborts the run.
    fn new(sim: &mut Sim, chunks: &ChunkView<'_, Self::Chunk>) -> anyhow::Result<Self>;

    /// Starts a named scene. Games with one starting world can use the default.
    /// Like [`Self::new`], this runs after the start chunks are loaded.
    ///
    /// # Errors
    ///
    /// Returns any scene selection or construction error.
    fn new_in_scene(
        sim: &mut Sim,
        chunks: &ChunkView<'_, Self::Chunk>,
        _scene: &str,
    ) -> anyhow::Result<Self> {
        Self::new(sim, chunks)
    }

    /// The chunks the next tick needs, written into `out` (already cleared).
    fn required_chunks(&self, _sim: &Sim, _out: &mut Vec<ChunkCoord>) {}

    /// Advances the simulation by one tick with this tick's input.
    ///
    /// # Errors
    ///
    /// Any error aborts the run.
    fn tick(
        &mut self,
        sim: &mut Sim,
        chunks: &ChunkView<'_, Self::Chunk>,
        input: &InputFrame<Self::Action>,
    ) -> anyhow::Result<()>;

    /// Fills `out` (already cleared) with what the renderer needs. Instances must be sorted by key.
    /// Simulations without presentation can leave the snapshot empty.
    fn extract(&self, _sim: &Sim, _out: &mut Snapshot) {}

    /// Whether a game screen wants Escape delivered through its action bindings.
    /// The window runner queries simulation state; the engine menu keeps priority.
    fn wants_escape(&self, sim: &Sim) -> bool {
        let _ = sim;
        false
    }

    /// Whether a game screen wants the pointer free for the mouse (an
    /// inventory, say). The window turns cursor mode on while it does and
    /// back off after, unless the player turned it on themselves.
    fn wants_cursor(&self, sim: &Sim) -> bool {
        let _ = sim;
        false
    }

    /// Places the pause menu offers to jump to, by name. None by default.
    fn places(&self) -> Vec<String> {
        Vec::new()
    }

    /// Moves the player to place `index` of [`Game::places`], between ticks.
    /// A jump is not recorded input, so the runner stops recording after one.
    ///
    /// # Errors
    ///
    /// Returns an error when the place doesn't exist or the move fails; the
    /// game must be left as it was.
    fn go_to(&mut self, sim: &mut Sim, index: usize) -> anyhow::Result<()> {
        let _ = sim;
        anyhow::bail!("no place {index}")
    }

    /// Settings the pause menu offers, such as what the character wears. None by default.
    fn choices(&self, sim: &Sim) -> Vec<Choice> {
        let _ = sim;
        Vec::new()
    }

    /// Sets option `option` of choice `choice` (see [`Game::choices`]), between
    /// ticks. Not recorded input, so the runner stops recording after one.
    ///
    /// # Errors
    ///
    /// Returns an error when the choice or option doesn't exist; the game must
    /// be left as it was.
    fn choose(&mut self, sim: &mut Sim, choice: usize, option: usize) -> anyhow::Result<()> {
        let _ = sim;
        anyhow::bail!("no choice {choice} option {option}")
    }

    #[cfg(feature = "weather")]
    /// Opt in to the seeded weather process, including save and dump integration.
    /// Games that leave it disabled keep the conditions they extract themselves.
    const WEATHER: bool = false;

    #[cfg(feature = "weather")]
    /// Called only when [`Self::WEATHER`] is enabled. Defaults to the seeded
    /// process with the local climate.
    fn weather_mode(&self, sim: &Sim) -> crate::weather::WeatherMode {
        crate::weather::WeatherMode::Dynamic(self.weather_climate(sim))
    }

    #[cfg(feature = "weather")]
    /// Local biome climate used by the default `weather_mode` implementation.
    /// Selected by the game without a core terrain dependency.
    fn weather_climate(&self, sim: &Sim) -> crate::weather::WeatherClimate {
        let _ = sim;
        crate::weather::WeatherClimate::default()
    }

    /// Adds the components and resources that make up the game's state.
    ///
    /// # Errors
    ///
    /// Returns serialization errors from the dump.
    fn dump(&self, sim: &Sim, out: &mut Dump) -> Result<(), DumpError>;

    /// The game's saves: its id and save data version. `None`,
    /// the default, for a game that doesn't save.
    const SAVES: Option<SaveKind> = None;

    /// Adds the game's components to `registry`, which holds the engine's
    /// already. Every component of a keyed entity must be registered.
    fn components(registry: &mut Registry) {
        let _ = registry;
    }

    /// Writes the game's own state (its fields, not its entities) into `out`.
    ///
    /// # Errors
    ///
    /// Returns serialization errors from [`GameState::put`].
    fn save(&self, sim: &Sim, out: &mut GameState) -> Result<(), SaveError> {
        let _ = (sim, out);
        Ok(())
    }

    /// Rebuilds the game from a loaded save: `sim` holds the saved entities,
    /// `chunks` the chunks the save needs and `state` what [`Game::save`]
    /// wrote. Rebuild what isn't saved (such as a physics world) from them,
    /// so the run continues exactly. The default fails: the game can't load.
    ///
    /// # Errors
    ///
    /// Any error aborts the load.
    fn load(
        sim: &mut Sim,
        chunks: &ChunkView<'_, Self::Chunk>,
        state: &GameState,
    ) -> anyhow::Result<Self> {
        let _ = (sim, chunks, state);
        anyhow::bail!("this game can't load saves")
    }

    /// Brings a save of older game data up to the game's current
    /// [`SaveKind::version`], editing `save` in place and setting its
    /// version. The default has no migrations.
    ///
    /// # Errors
    ///
    /// Returns [`SaveError::NoMigration`] when `save` can't be migrated.
    fn migrate(save: &mut SaveFile) -> Result<(), SaveError> {
        Err(SaveError::NoMigration {
            game: save.game.clone(),
            found: save.version,
            supported: Self::SAVES.map_or(0, |k| k.version),
        })
    }
}

/// Steps a game tick by tick, keeping the previous and current snapshots.
pub struct SimRunner<G: Game> {
    /// The game.
    pub game: G,
    /// The simulation.
    pub sim: Sim,
    chunks: Chunks<G::Chunk>,
    needed: Vec<ChunkCoord>,
    prev: Snapshot,
    curr: Snapshot,
}

impl<G: Game> SimRunner<G> {
    /// Loads the start chunks, creates the game with `seed` and takes the tick-0 snapshot.
    ///
    /// # Errors
    ///
    /// Returns chunk loading errors and the game's construction error.
    pub fn new(seed: u64) -> anyhow::Result<Self> {
        Self::new_in_scene(seed, None)
    }

    /// Starts the selected scene, or the default world if no scene was given.
    ///
    /// # Errors
    ///
    /// Returns chunk loading errors and the game's construction error.
    pub fn new_in_scene(seed: u64, scene: Option<&str>) -> anyhow::Result<Self> {
        let mut chunks = Chunks::new(G::chunk_source())?;
        chunks.require(&G::start_chunks())?;
        let mut sim = Sim::new(seed);
        #[cfg(feature = "weather")]
        if G::WEATHER {
            sim.weather = Some(crate::weather::WeatherState::new(&sim.rng));
        }
        let game = match scene {
            Some(name) => G::new_in_scene(&mut sim, &chunks.view(), name)?,
            None => G::new(&mut sim, &chunks.view())?,
        };
        let mut curr = Snapshot::default();
        extract(&game, &sim, &mut curr);
        Ok(Self {
            game,
            sim,
            chunks,
            needed: Vec::new(),
            prev: curr.clone(),
            curr,
        })
    }

    /// Loads the chunks the game requires, runs one tick with `input`, then takes a new snapshot.
    ///
    /// # Errors
    ///
    /// Returns chunk loading errors and the game's tick error.
    pub fn step(&mut self, input: &InputFrame<G::Action>) -> anyhow::Result<()> {
        self.needed.clear();
        self.game.required_chunks(&self.sim, &mut self.needed);
        self.chunks.require_for_tick(&self.needed)?;
        self.game.tick(&mut self.sim, &self.chunks.view(), input)?;
        #[cfg(feature = "weather")]
        if G::WEATHER {
            let mode = self.game.weather_mode(&self.sim);
            if let Some(weather) = &mut self.sim.weather {
                weather.step_mode(mode);
            }
        }
        self.sim.tick = Tick(self.sim.tick.0 + 1);
        std::mem::swap(&mut self.prev, &mut self.curr);
        self.curr.clear();
        extract(&self.game, &self.sim, &mut self.curr);
        Ok(())
    }

    /// The snapshot before the last tick.
    pub fn prev(&self) -> &Snapshot {
        &self.prev
    }

    /// The snapshot after the last tick.
    pub fn curr(&self) -> &Snapshot {
        &self.curr
    }

    /// Makes the previous snapshot the current one, so rendering doesn't
    /// interpolate across a cut such as a jump to another place.
    pub fn cut(&mut self) {
        self.prev.clone_from(&self.curr);
    }

    /// The chunk set, for render-side `want` and `get_any`. Each step retires
    /// chunks leaving the required set. Evict render-only requests explicitly.
    pub fn chunks_mut(&mut self) -> &mut Chunks<G::Chunk> {
        &mut self.chunks
    }

    /// Writes the whole simulation as a save.
    ///
    /// # Errors
    ///
    /// Returns [`SaveError::Unsupported`] for a game without [`Game::SAVES`],
    /// and the errors of [`save::write`].
    pub fn save(&self) -> Result<String, SaveError> {
        self.save_with(None, None)
    }

    /// Saves the simulation, optional renderer state and slot metadata in one pass.
    ///
    /// # Errors
    ///
    /// As for [`Self::save`], or a malformed RON value in `render`.
    pub fn save_with(
        &self,
        render: Option<&str>,
        meta: Option<&save::SaveMeta>,
    ) -> Result<String, SaveError> {
        let kind = G::SAVES.ok_or(SaveError::Unsupported)?;
        let mut state = GameState::default();
        self.game.save(&self.sim, &mut state)?;
        let mut chunks = Vec::new();
        self.game.required_chunks(&self.sim, &mut chunks);
        let mut file = save::capture(kind, &registry::<G>(), &self.sim, &chunks, state)?;
        file.render = render.map(save::render_value).transpose()?;
        file.meta = meta.cloned();
        save::to_text(&file)
    }

    /// Writes a save to `path` atomically ([`save::write_atomic`]).
    ///
    /// # Errors
    ///
    /// Returns the errors of [`SimRunner::save`] and the write's I/O errors.
    pub fn save_to(&self, path: &Path) -> Result<(), SaveError> {
        save::write_atomic(path, &self.save()?)
    }

    /// Loads a save written by [`SimRunner::save`]: the simulation, the
    /// chunks it needs and the game, with a snapshot of the loaded tick as
    /// both the previous and current one. Stepping it continues the saved run
    /// exactly.
    ///
    /// # Errors
    ///
    /// Returns the header and parse errors of [`save::read`] (a truncated
    /// file, another game's save, a newer format or game version), the game's
    /// migration error for older game data, and chunk and game load errors.
    pub fn load(text: &str) -> anyhow::Result<Self> {
        Self::load_with_render(text).map(|(runner, _)| runner)
    }

    /// Loads a game and returns its optional renderer state from the same parse.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`Self::load`].
    pub fn load_with_render(text: &str) -> anyhow::Result<(Self, Option<String>)> {
        let kind = G::SAVES.ok_or(SaveError::Unsupported)?;
        let mut file = save::read(text, kind)?;
        if file.version < kind.version {
            G::migrate(&mut file)?;
            if file.version != kind.version {
                return Err(SaveError::NoMigration {
                    game: file.game,
                    found: file.version,
                    supported: kind.version,
                }
                .into());
            }
        }
        let render = file
            .render
            .take()
            .map(|value| Box::<str>::from(value).into_string());
        let restored = save::restore(file, &registry::<G>())?;
        let mut sim = restored.sim;
        #[cfg(feature = "weather")]
        if G::WEATHER {
            sim.weather
                .get_or_insert_with(|| crate::weather::WeatherState::new(&sim.rng));
        } else {
            sim.weather = None;
        }
        let mut chunks = Chunks::new(G::chunk_source())?;
        chunks.require(&restored.chunks)?;
        let game = G::load(&mut sim, &chunks.view(), &restored.state).context("load game")?;
        let mut curr = Snapshot::default();
        extract(&game, &sim, &mut curr);
        let runner = Self {
            game,
            sim,
            chunks,
            needed: Vec::new(),
            prev: curr.clone(),
            curr,
        };
        Ok((runner, render))
    }

    /// Loads the save at `path` ([`SimRunner::load`]).
    ///
    /// # Errors
    ///
    /// Returns read errors and the errors of [`SimRunner::load`].
    pub fn load_from(path: &Path) -> anyhow::Result<Self> {
        let text = save::read_file(path)?;
        Self::load(&text).with_context(|| format!("load {}", path.display()))
    }

    /// Dumps the current state as text.
    ///
    /// # Errors
    ///
    /// Returns serialization errors from the game's dump.
    pub fn dump(&self) -> Result<String, DumpError> {
        let mut dump = Dump::new(&self.sim);
        #[cfg(feature = "weather")]
        if let Some(weather) = &self.sim.weather {
            dump.resource("weather", weather)?;
        }
        self.game.dump(&self.sim, &mut dump)?;
        Ok(dump.finish())
    }
}

/// The engine's components and the game's.
fn registry<G: Game>() -> Registry {
    let mut registry = Registry::engine();
    G::components(&mut registry);
    registry
}

fn extract<G: Game>(game: &G, sim: &Sim, s: &mut Snapshot) {
    game.extract(sim, s);
    #[cfg(feature = "weather")]
    if let Some(weather) = &sim.weather {
        s.environment.weather = weather.conditions();
    }
    s.tick = sim.tick;
    debug_assert!(
        s.instances.windows(2).all(|w| w[0].key < w[1].key),
        "Game::extract must sort instances by key without duplicates"
    );
}
