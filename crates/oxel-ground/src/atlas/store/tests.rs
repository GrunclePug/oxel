//! Real reader and writer threads, held up and let go by hand.
use super::{pump::*, *};
use crate::{Brush, Column, Controls, Domain, Imprints, Texel, Tool, imprint};
use std::path::PathBuf;
use tempfile::TempDir;

mod air;
mod deferred;
mod drives;
mod edits;
mod errors;
mod moored;
mod opening;
mod previews;
pub(crate) mod prints;
mod sheets;
mod slots;
mod stalls;

const TIMEOUT: Duration = Duration::from_secs(10);
const DT: f64 = 1. / 60.;
const HOME: Key = [0, 0];
const A: Key = [40, 0];
const B: Key = [-40, 0];
const NOBODY: Location = Location::ZERO;

type Delivery = (Key, io::Result<Tile>, Reply);
type Sheet = (Key, Arc<Archive>);

fn place() -> (TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("world");
    (dir, path)
}

fn soil(_: [f64; 2]) -> Column {
    Column {
        soil: [0., 0.5, 0., 0.],
        moisture: 0.,
        steepest: 0.,
        ..Default::default()
    }
}

fn pond(at: [f64; 2]) -> Column {
    Column {
        water_level: Some(1.),
        ..soil(at)
    }
}

fn bare(_: [f64; 2]) -> Column {
    Column::default()
}

fn at(key: Key) -> Location {
    Location::at_cell(key[0] * SIDE as i128, key[1] * SIDE as i128)
}

fn site(ground: impl crate::Geology + 'static) -> Site {
    Site::new(Arc::new(ground))
}

fn store(site: &Site, path: &Path) -> Store {
    let (db, band) = clouds::open(path, 1, 42, 1).unwrap();
    Store::from_db(site.clone(), db, band, &AtomicBool::default()).unwrap()
}

fn atlas(site: &Site, path: &Path) -> Atlas {
    let mut map = Atlas::new(site.clone());
    map.store = Some(store(site, path));
    map
}

/// Only the tiles that somebody stands in.
fn single() -> crate::Resolution {
    let [fine, half, quarter, eighth] = Default::default();
    crate::Resolution {
        adaptive: true,
        fine,
        half,
        quarter,
        eighth,
    }
}

fn world(path: &Path) -> Domain {
    let mut w = Domain::new_empty(soil);
    assert!(w.set_resolution(single()));
    w.open_store(path, 1, 42, 1).unwrap();
    w
}

/// A world with a saved rut in each of these, and none of them in memory.
fn seeded(path: &Path, keys: impl IntoIterator<Item = Key>) -> Atlas {
    let site = site(soil);
    let mut map = atlas(&site, path);
    map.exact_retirement = true;
    map.imprints.attach(None, 0.);
    map.resolution.table = single();
    map.sleep(keys.into_iter().map(|k| rut(&site, k, 0.03125)));
    map.flush().unwrap();
    map.saved().state().recent.clear();
    map
}

/// A tile that leaves with one cell changed.
fn sheet(site: &Site, key: Key, i: usize, change: impl FnOnce(&mut GroundCell)) -> Sheet {
    let mut t = Patch::new(key, site, 0);
    change(&mut t.data[i]);
    t.data[i].sync();
    (key, Archive::exact(&mut t))
}

fn rut(site: &Site, key: Key, depth: f64) -> Sheet {
    sheet(site, key, 19, |c| c.layer.rut = depth)
}

/// A tile that leaves with so much more sand.
fn sand(site: &Site, key: Key, more: f64) -> Sheet {
    sheet(site, key, 0, |c| c.layer.soil[1] += more)
}

fn stored((key, archive): Sheet) -> (Key, Tile) {
    let archive = Some(archive);
    let tile = Tile {
        archive,
        ..Default::default()
    };
    (key, tile)
}

fn cells(tile: &Tile) -> &[GroundCell] {
    &tile.archive.as_ref().unwrap().sheet().data
}

fn accept((_, result, reply): Delivery) {
    assert!(result.is_ok());
    assert!(reply.set(result).is_ok());
}

fn picture(im: &Imprints, key: Key) -> Vec<Texel> {
    let mut out = vec![Texel::default(); 256 * 256];
    im.read(key, &mut out);
    out
}

fn tread(im: &Imprints, key: Key) -> [Texel; 3] {
    picture(im, key)[..3].try_into().unwrap()
}

fn saved_tread(tile: &Tile, key: Key) -> [Texel; 3] {
    let mut im = Imprints::default();
    im.load(key, tile.prints.clone(), CellMask::default());
    tread(&im, key)
}

impl Domain {
    fn saved(&self) -> &Store {
        self.bed.map.saved()
    }

    fn dig(&mut self, at: Location) -> f64 {
        let tool = Tool::Excavate;
        let brush = Brush {
            tool,
            ..Default::default()
        };
        self.brush(at, brush, 0.1);
        self.sample(at).height
    }
}

impl Atlas {
    fn saved(&self) -> &Store {
        self.store.as_ref().unwrap()
    }

    fn patch(&mut self, key: Key) -> &mut Patch {
        &mut self.patches[self.ids[&key]]
    }

    fn cell(&self, key: Key, i: usize) -> GroundCell {
        self.patches[self.ids[&key]].data[i]
    }

    fn alter(&mut self, key: Key, i: usize, change: impl FnOnce(&mut GroundCell)) {
        let serial = self.serial;
        let t = self.patch(key);
        change(&mut t.data[i]);
        t.data[i].sync();
        t.touch_cell(serial, i);
    }

    fn sleep(&mut self, tiles: impl IntoIterator<Item = Sheet>) {
        self.sleep_tiles(tiles.into_iter().collect(), false);
    }

    fn visit(&mut self, key: Key) {
        self.set_centres(&[at(key)]);
        self.activate_around(NOBODY);
        assert!(self.ids.contains_key(&key));
    }

    fn leave(&mut self) {
        self.set_centres(&[]);
        self.activate_around(NOBODY);
    }

    fn reveal(&mut self) {
        self.now += REVEAL_S;
        self.activate_around(NOBODY);
    }

    fn mark(&mut self, cell: Key, texel: usize, value: Texel) {
        let c = self.full(cell);
        self.imprints.press_sample(cell, &c, texel, value);
    }

    /// Forget what the picture still holds of tiles that are away.
    fn forget_prints(&mut self) {
        self.imprints.set_capacity(0);
        imprint::flush(self, None, DT, DT, 0.);
        assert!(self.imprints.is_empty());
    }
}

impl Store {
    fn waited_for(&self) -> u64 {
        self.waits.load(Relaxed)
    }

    fn pending(&self) -> usize {
        self.state().pending.bytes
    }

    fn head(&self) -> oxel_chunks::Commit {
        self.writer.db.head().unwrap()
    }

    /// As it is on the disk, or nothing if it is not there.
    fn disk(&self, key: Key) -> Option<Tile> {
        let saved = self.writer.db.read_head_cube(address(key)).unwrap();
        (!saved.is_empty()).then(|| self.writer.load(key).unwrap())
    }

    fn disk_cell(&self, key: Key, i: usize) -> GroundCell {
        cells(&self.disk(key).unwrap())[i]
    }

    fn cool_for(&self, seconds: u64) {
        self.state().next_due = Some(Instant::now() + Duration::from_secs(seconds));
    }

    /// Take completed reads off the worker. Returning at once also frees the
    /// gate that both workers share, so that the real writer goes on.
    fn intercept(&self) -> mpsc::Receiver<Delivery> {
        let (tx, rx) = mpsc::channel();
        *self.writer.deliver.lock().unwrap() = Some(Arc::new(move |key, result, reply| {
            let _ = tx.send((key, result, reply));
        }));
        rx
    }

    fn deliver(&self) {
        *self.writer.deliver.lock().unwrap() = None;
    }
}
