//! The game interface and the headless simulation runner.

use crate::chunk::{ChunkCoord, ChunkSource, ChunkView, Chunks};
use crate::dump::{Dump, DumpError};
use crate::input::{Action, InputFrame};
use crate::sim::{Sim, Tick};
use crate::snapshot::Snapshot;

/// A game: its simulation, written as plain functions called in order from [`Game::tick`].
///
/// The game owns its resources as fields. The engine owns the [`Sim`] and the
/// chunks, and makes sure every chunk the game requires is resident before
/// [`Game::new`] and each [`Game::tick`] run (SPEC 5.5).
pub trait Game: Sized {
    /// The game's input actions.
    type Action: Action;
    /// What a loaded chunk holds. `()` with [`crate::NoChunks`] for games without chunks.
    type Chunk: Send + 'static;

    /// The loader for the game's chunks. Runs on the loader thread.
    fn chunk_source() -> Box<dyn ChunkSource<Self::Chunk>>;

    /// The chunks [`Game::new`] needs.
    fn start_chunks() -> Vec<ChunkCoord>;

    /// Builds the starting world.
    ///
    /// # Errors
    ///
    /// Any error aborts the run.
    fn new(sim: &mut Sim, chunks: &ChunkView<'_, Self::Chunk>) -> anyhow::Result<Self>;

    /// The chunks the next tick needs, written into `out` (already cleared).
    fn required_chunks(&self, sim: &Sim, out: &mut Vec<ChunkCoord>);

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
    fn extract(&self, sim: &Sim, out: &mut Snapshot);

    /// Adds the components and resources that make up the game's state.
    ///
    /// # Errors
    ///
    /// Returns serialization errors from the dump.
    fn dump(&self, sim: &Sim, out: &mut Dump) -> Result<(), DumpError>;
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
        let mut chunks = Chunks::new(G::chunk_source())?;
        chunks.require(&G::start_chunks())?;
        let mut sim = Sim::new(seed);
        let game = G::new(&mut sim, &chunks.view())?;
        let mut curr = Snapshot::default();
        game.extract(&sim, &mut curr);
        curr.tick = sim.tick;
        check_sorted(&curr);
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
        self.chunks.require(&self.needed)?;
        self.game.tick(&mut self.sim, &self.chunks.view(), input)?;
        self.sim.tick = Tick(self.sim.tick.0 + 1);
        std::mem::swap(&mut self.prev, &mut self.curr);
        self.curr.clear();
        self.game.extract(&self.sim, &mut self.curr);
        self.curr.tick = self.sim.tick;
        check_sorted(&self.curr);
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

    /// The chunk set, for render-side `want` and `get_any`.
    pub fn chunks_mut(&mut self) -> &mut Chunks<G::Chunk> {
        &mut self.chunks
    }

    /// Dumps the current state as text.
    ///
    /// # Errors
    ///
    /// Returns serialization errors from the game's dump.
    pub fn dump(&self) -> Result<String, DumpError> {
        let mut dump = Dump::new(&self.sim);
        self.game.dump(&self.sim, &mut dump)?;
        Ok(dump.finish())
    }
}

fn check_sorted(s: &Snapshot) {
    debug_assert!(
        s.instances.windows(2).all(|w| w[0].key < w[1].key),
        "Game::extract must sort instances by key without duplicates"
    );
}
