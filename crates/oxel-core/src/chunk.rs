//! Chunked world streaming.
//!
//! The simulation only ever sees chunks it required, and a tick doesn't run
//! until they're resident, so load speed never changes simulation results.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::error::Error;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;

use glam::DVec3;
use oxel_asset::SceneData;
use serde::{Deserialize, Serialize};

/// Edge length of a chunk in metres.
pub const CHUNK_SIZE: f64 = 64.0;

/// Stable identity of a placement on a global square grid. The game chooses
/// the kind and cell size. Cell coordinates are independent of chunk residency.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CellKey<K> {
    /// The kind placed in this cell.
    pub kind: K,
    /// Global cell column.
    pub x: i64,
    /// Global cell row.
    pub z: i64,
}

/// A chunk's integer coordinates in a realm.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct ChunkCoord {
    /// East-west.
    pub x: i32,
    /// Up-down.
    pub y: i32,
    /// North-south.
    pub z: i32,
}

impl ChunkCoord {
    /// Creates a coordinate.
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }

    /// The chunk containing `pos`, or `None` outside the representable range.
    pub fn containing(pos: DVec3) -> Option<Self> {
        Some(Self::new(cell(pos.x)?, cell(pos.y)?, cell(pos.z)?))
    }

    /// The world position of the chunk's minimum corner.
    pub fn origin(self) -> DVec3 {
        DVec3::new(
            f64::from(self.x) * CHUNK_SIZE,
            f64::from(self.y) * CHUNK_SIZE,
            f64::from(self.z) * CHUNK_SIZE,
        )
    }
}

fn cell(v: f64) -> Option<i32> {
    let c = libm::floor(v / CHUNK_SIZE);
    let in_range = c >= f64::from(i32::MIN) && c <= f64::from(i32::MAX);
    // `c` is a whole number within i32's range here, so the cast is exact.
    in_range.then_some(c as i32)
}

/// Loads chunk data. Runs on the loader thread.
pub trait ChunkSource<D>: Send {
    /// Loads the chunk at `coord`.
    ///
    /// # Errors
    ///
    /// Any error is reported to whoever required or wanted the chunk.
    fn load(&mut self, coord: ChunkCoord) -> Result<D, Box<dyn Error + Send + Sync>>;
}

impl<D, S: ChunkSource<D> + ?Sized> ChunkSource<D> for Box<S> {
    fn load(&mut self, coord: ChunkCoord) -> Result<D, Box<dyn Error + Send + Sync>> {
        (**self).load(coord)
    }
}

/// A source for games without chunked content: every chunk is `()`.
pub struct NoChunks;

impl ChunkSource<()> for NoChunks {
    fn load(&mut self, _: ChunkCoord) -> Result<(), Box<dyn Error + Send + Sync>> {
        Ok(())
    }
}

/// A source of scene chunks from a game's built assets: each chunk
/// is the scene that fills it, or `None` where there's no scene.
pub struct SceneChunks {
    scenes: Vec<SceneData>,
}

impl SceneChunks {
    /// A source over `scenes`, at most one per chunk (the asset build checks that).
    pub fn new(scenes: Vec<SceneData>) -> Self {
        Self { scenes }
    }
}

impl ChunkSource<Option<SceneData>> for SceneChunks {
    fn load(
        &mut self,
        coord: ChunkCoord,
    ) -> Result<Option<SceneData>, Box<dyn Error + Send + Sync>> {
        let key = [coord.x, coord.y, coord.z];
        Ok(self.scenes.iter().find(|s| s.chunk == key).cloned())
    }
}

/// Errors from chunk streaming.
#[derive(Debug, thiserror::Error)]
pub enum ChunkError {
    /// The source failed to load a chunk.
    #[error("load chunk ({}, {}, {}): {message}", coord.x, coord.y, coord.z)]
    Load {
        /// The chunk.
        coord: ChunkCoord,
        /// The source's error and its causes.
        message: String,
    },
    /// The loader thread couldn't be started.
    #[error("start chunk loader: {0}")]
    Spawn(std::io::Error),
    /// The loader thread is gone (it panicked).
    #[error("chunk loader thread stopped")]
    LoaderGone,
}

#[derive(Clone, Copy)]
enum Request {
    Required(ChunkCoord),
    Wanted(ChunkCoord),
}

type Loaded<D> = (ChunkCoord, Result<D, String>);

/// The resident chunk set and its loader thread.
pub struct Chunks<D> {
    resident: BTreeMap<ChunkCoord, D>,
    required: BTreeSet<ChunkCoord>,
    pending: BTreeSet<ChunkCoord>,
    failed: BTreeMap<ChunkCoord, String>,
    requests: Option<Sender<Request>>,
    results: Option<Receiver<Loaded<D>>>,
    loader: Option<JoinHandle<()>>,
}

impl<D: Send + 'static> Chunks<D> {
    /// Starts a loader thread that reads chunks from `source`.
    ///
    /// The loader serves required chunks before wanted ones.
    ///
    /// # Errors
    ///
    /// Returns [`ChunkError::Spawn`] if the thread can't be started.
    pub fn new(source: impl ChunkSource<D> + 'static) -> Result<Self, ChunkError> {
        let (request_tx, request_rx) = mpsc::channel::<Request>();
        let (result_tx, result_rx) = mpsc::channel::<Loaded<D>>();
        let loader = std::thread::Builder::new()
            .name("oxel-chunks".into())
            .spawn(move || load_loop(source, &request_rx, &result_tx))
            .map_err(ChunkError::Spawn)?;
        Ok(Self {
            resident: BTreeMap::new(),
            required: BTreeSet::new(),
            pending: BTreeSet::new(),
            failed: BTreeMap::new(),
            requests: Some(request_tx),
            results: Some(result_rx),
            loader: Some(loader),
        })
    }

    /// Makes `coords` the simulation's required set and blocks until all of them are resident.
    ///
    /// A chunk that failed before (for example as a best-effort want) is retried
    /// once. Chunks no longer required stay resident until [`Chunks::evict`].
    ///
    /// # Errors
    ///
    /// Returns the load failure of the first chunk in `coords` order that
    /// failed, or [`ChunkError::LoaderGone`].
    pub fn require(&mut self, coords: &[ChunkCoord]) -> Result<(), ChunkError> {
        self.required = coords.iter().copied().collect();
        for &coord in coords {
            self.failed.remove(&coord);
            self.request(Request::Required(coord))?;
        }
        while coords.iter().any(|c| self.pending.contains(c)) {
            let results = self.results.as_ref().ok_or(ChunkError::LoaderGone)?;
            let loaded = results.recv().map_err(|_| ChunkError::LoaderGone)?;
            self.accept(loaded);
        }
        self.drain();
        for &coord in coords {
            if let Some(message) = self.failed.get(&coord) {
                return Err(ChunkError::Load {
                    coord,
                    message: message.clone(),
                });
            }
        }
        Ok(())
    }

    /// Retire the previous tick's simulation data as its required set moves.
    /// Independent render requests are still owned by the caller of `want`.
    pub(crate) fn require_for_tick(&mut self, coords: &[ChunkCoord]) -> Result<(), ChunkError> {
        let previous = std::mem::take(&mut self.required);
        let result = self.require(coords);
        for coord in previous.difference(&self.required) {
            self.resident.remove(coord);
            self.failed.remove(coord);
        }
        result
    }

    /// Asks for `coords` without waiting, for rendering only.
    ///
    /// # Errors
    ///
    /// Returns [`ChunkError::LoaderGone`] if the loader thread has stopped.
    pub fn want(&mut self, coords: &[ChunkCoord]) -> Result<(), ChunkError> {
        for &coord in coords {
            self.request(Request::Wanted(coord))?;
        }
        self.drain();
        Ok(())
    }

    /// A required, resident chunk.
    pub fn get(&self, coord: ChunkCoord) -> Option<&D> {
        if self.required.contains(&coord) {
            self.resident.get(&coord)
        } else {
            None
        }
    }

    /// Any resident chunk, required or not. For rendering only: simulation
    /// code gets a [`ChunkView`], which hides this.
    pub fn get_any(&self, coord: ChunkCoord) -> Option<&D> {
        self.resident.get(&coord)
    }

    /// The simulation's read-only view: required chunks only.
    pub fn view(&self) -> ChunkView<'_, D> {
        ChunkView { chunks: self }
    }

    /// Drops resident chunks, and forgets failures, that aren't required and aren't in `keep`.
    pub fn evict(&mut self, keep: &[ChunkCoord]) {
        let required = &self.required;
        self.resident
            .retain(|c, _| required.contains(c) || keep.contains(c));
        self.failed
            .retain(|c, _| required.contains(c) || keep.contains(c));
    }

    fn request(&mut self, request: Request) -> Result<(), ChunkError> {
        let (Request::Required(coord) | Request::Wanted(coord)) = request;
        let is_required = matches!(request, Request::Required(_));
        let known = self.resident.contains_key(&coord) || self.failed.contains_key(&coord);
        // A pending want is re-sent as required so the loader moves it up its queue.
        if known || (self.pending.contains(&coord) && !is_required) {
            return Ok(());
        }
        let sender = self.requests.as_ref().ok_or(ChunkError::LoaderGone)?;
        sender.send(request).map_err(|_| ChunkError::LoaderGone)?;
        self.pending.insert(coord);
        Ok(())
    }

    fn drain(&mut self) {
        let Some(results) = &self.results else {
            return;
        };
        let loaded: Vec<_> = results.try_iter().collect();
        for l in loaded {
            self.accept(l);
        }
    }

    fn accept(&mut self, (coord, result): Loaded<D>) {
        self.pending.remove(&coord);
        match result {
            Ok(data) => {
                self.resident.insert(coord, data);
            }
            Err(message) => {
                self.failed.insert(coord, message);
            }
        }
    }
}

fn load_loop<D>(
    mut source: impl ChunkSource<D>,
    requests: &Receiver<Request>,
    results: &Sender<Loaded<D>>,
) {
    let mut required: VecDeque<ChunkCoord> = VecDeque::new();
    let mut wanted: VecDeque<ChunkCoord> = VecDeque::new();
    loop {
        // Block only when nothing is queued; otherwise take what has arrived.
        if required.is_empty() && wanted.is_empty() {
            match requests.recv() {
                Ok(r) => enqueue(r, &mut required, &mut wanted),
                Err(_) => return,
            }
        }
        for r in requests.try_iter() {
            enqueue(r, &mut required, &mut wanted);
        }
        let Some(coord) = required.pop_front().or_else(|| wanted.pop_front()) else {
            continue;
        };
        let result = source.load(coord).map_err(|e| error_chain(e.as_ref()));
        // A closed channel means Chunks was dropped: stop after the current load.
        if results.send((coord, result)).is_err() {
            return;
        }
    }
}

fn enqueue(r: Request, required: &mut VecDeque<ChunkCoord>, wanted: &mut VecDeque<ChunkCoord>) {
    match r {
        Request::Required(c) => {
            wanted.retain(|&w| w != c);
            if !required.contains(&c) {
                required.push_back(c);
            }
        }
        Request::Wanted(c) => {
            if !required.contains(&c) && !wanted.contains(&c) {
                wanted.push_back(c);
            }
        }
    }
}

/// An error and its causes, joined with ": ".
fn error_chain(e: &(dyn Error + 'static)) -> String {
    let mut out = e.to_string();
    let mut cause = e.source();
    while let Some(c) = cause {
        out.push_str(": ");
        out.push_str(&c.to_string());
        cause = c.source();
    }
    out
}

impl<D> Drop for Chunks<D> {
    fn drop(&mut self) {
        // Dropping the receiver first makes the loader's next send fail, so it
        // stops after its current load instead of working through its queue.
        self.results = None;
        self.requests = None;
        if let Some(loader) = self.loader.take() {
            // A panic in the loader was already reported as LoaderGone.
            let _ = loader.join();
        }
    }
}

/// What the simulation may see of the chunks: required, resident chunks only.
pub struct ChunkView<'a, D> {
    chunks: &'a Chunks<D>,
}

impl<D> ChunkView<'_, D> {
    /// A required, resident chunk.
    pub fn get(&self, coord: ChunkCoord) -> Option<&D> {
        if self.chunks.required.contains(&coord) {
            self.chunks.resident.get(&coord)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[expect(
        clippy::disallowed_methods,
        reason = "tests time the loader, not the simulation"
    )]
    fn now() -> Instant {
        Instant::now()
    }

    struct Slow(u64);

    impl ChunkSource<String> for Slow {
        fn load(&mut self, c: ChunkCoord) -> Result<String, Box<dyn Error + Send + Sync>> {
            std::thread::sleep(Duration::from_millis(self.0));
            if c.x < 0 {
                return Err("no chunks to the west".into());
            }
            Ok(format!("{},{},{}", c.x, c.y, c.z))
        }
    }

    struct Panics;

    impl ChunkSource<u8> for Panics {
        fn load(&mut self, _: ChunkCoord) -> Result<u8, Box<dyn Error + Send + Sync>> {
            panic!("source broke");
        }
    }

    #[test]
    fn containing_floors_toward_negative() {
        let cases = [
            (DVec3::new(0.0, 0.0, 0.0), Some(ChunkCoord::new(0, 0, 0))),
            (
                DVec3::new(63.9, -0.1, 64.0),
                Some(ChunkCoord::new(0, -1, 1)),
            ),
            (
                DVec3::new(-64.0, -64.1, 1e6),
                Some(ChunkCoord::new(-1, -2, 15625)),
            ),
            (DVec3::new(f64::NAN, 0.0, 0.0), None),
            (DVec3::new(1e300, 0.0, 0.0), None),
        ];
        for (pos, want) in cases {
            assert_eq!(ChunkCoord::containing(pos), want, "{pos}");
        }
    }

    #[test]
    fn required_chunks_are_resident_after_require() {
        let mut chunks = Chunks::new(Slow(5)).expect("loader starts");
        let a = ChunkCoord::new(0, 0, 0);
        let b = ChunkCoord::new(1, 0, 0);
        chunks.require(&[a, b]).expect("loads");
        assert_eq!(chunks.get(a).map(String::as_str), Some("0,0,0"));
        assert_eq!(chunks.view().get(b).map(String::as_str), Some("1,0,0"));
    }

    #[test]
    fn wanted_chunks_are_hidden_from_the_simulation() {
        let mut chunks = Chunks::new(Slow(1)).expect("loader starts");
        let far = ChunkCoord::new(5, 0, 0);
        chunks.want(&[far]).expect("requests");
        let start = now();
        while chunks.get_any(far).is_none() && start.elapsed() < Duration::from_secs(5) {
            chunks.want(&[]).expect("drains");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(chunks.get_any(far).is_some());
        assert!(chunks.get(far).is_none());
        assert!(chunks.view().get(far).is_none());
        chunks.evict(&[]);
        assert!(chunks.get_any(far).is_none());
    }

    #[test]
    fn required_chunks_jump_the_queue() {
        let mut chunks = Chunks::new(Slow(20)).expect("loader starts");
        let wants: Vec<ChunkCoord> = (10..40).map(|x| ChunkCoord::new(x, 0, 0)).collect();
        chunks.want(&wants).expect("requests");
        let start = now();
        chunks.require(&[ChunkCoord::new(0, 0, 0)]).expect("loads");
        // 30 wants would take 600 ms; the requirement waits for at most a couple.
        assert!(
            start.elapsed() < Duration::from_millis(300),
            "{:?}",
            start.elapsed()
        );
    }

    #[test]
    fn drop_does_not_wait_for_the_queue() {
        let mut chunks = Chunks::new(Slow(20)).expect("loader starts");
        let wants: Vec<ChunkCoord> = (0..50).map(|x| ChunkCoord::new(x, 0, 0)).collect();
        chunks.want(&wants).expect("requests");
        let start = now();
        drop(chunks);
        assert!(
            start.elapsed() < Duration::from_millis(200),
            "{:?}",
            start.elapsed()
        );
    }

    #[test]
    fn load_errors_are_reported_in_order_and_retried() {
        let mut chunks = Chunks::new(Slow(1)).expect("loader starts");
        let (w1, w2) = (ChunkCoord::new(-1, 0, 0), ChunkCoord::new(-2, 0, 0));
        chunks.want(&[w2]).expect("requests");
        let err = chunks.require(&[w1, w2]).expect_err("west fails");
        let msg = err.to_string();
        assert!(
            msg.contains("(-1, 0, 0)") && msg.contains("no chunks to the west"),
            "{msg}"
        );
        chunks.require(&[]).expect("nothing required");
        chunks.evict(&[]);
        assert!(chunks.require(&[w1]).is_err(), "retried and failed again");
    }

    #[test]
    fn require_after_evict_reloads() {
        let mut chunks = Chunks::new(Slow(1)).expect("loader starts");
        let a = ChunkCoord::new(3, 0, 0);
        chunks.require(&[a]).expect("loads");
        chunks.require(&[]).expect("nothing required");
        chunks.evict(&[]);
        assert!(chunks.get_any(a).is_none());
        chunks.require(&[a]).expect("reloads");
        assert!(chunks.get(a).is_some());
    }

    #[test]
    fn a_panicking_source_reports_loader_gone() {
        let mut chunks = Chunks::new(Panics).expect("loader starts");
        let err = chunks
            .require(&[ChunkCoord::new(0, 0, 0)])
            .expect_err("source panics");
        assert!(matches!(err, ChunkError::LoaderGone), "{err}");
    }
}
