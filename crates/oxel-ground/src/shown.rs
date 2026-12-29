//! How the ground becomes a mesh: the world is read into its grid between two
//! ticks, and the triangles come out of the grid beside the next one. Nothing is
//! copied so that a picture can have it later.
use crate::{
    Domain, Location, Mesh, TerrainSample,
    atlas::{Atlas, StampIndex, Weathering},
    mesh::{self, Asks, Moment},
    projection::Optics,
    view::{Look, Reader, Wet},
};
use news::News;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};
mod news;

impl Domain {
    /// The ground around `origin` as triangles, brought up to date in `out`.
    ///
    /// From detail 2 on, vertices up to 4 m from `origin` stand 70 mm apart, as
    /// close as the finer cells. The rings out to 8 to 13 m by `detail` always show
    /// the ground as it is. What changes in the next ring shows within
    /// 1/30 s of the world's time, and in each ring after it within twice as
    /// long, up to 4/15 s. Nothing lags for longer, however rarely this is
    /// called, and nothing at all while the world's clock stands still.
    /// If an observer misses the entire history of a saved world, it keeps
    /// its picture and catches up one expired ring per call, innermost first.
    pub fn mesh(&self, origin: Location, radius_m: f64, detail: u8, out: &mut Mesh) {
        self.look(origin, radius_m, detail, out);
        out.draw();
    }
    /// The first half of [`Self::mesh`], which reads the ground as it is now.
    /// [`Mesh::draw`] is the other one. The world may go on beside it.
    pub fn look(&self, origin: Location, radius_m: f64, detail: u8, out: &mut Mesh) {
        if out.discard_if_closed() {
            return;
        }
        let map = &self.bed.map;
        // Whoever draws the same world at the same time has it as well. A thread
        // that held the lock while it waits for a part might pick up one of those.
        let index = {
            let mut index = map.stamps.lock().expect("no holder of the lock panicked");
            if index.serial() != map.serial {
                index.refresh(map);
            }
            index.clone()
        };
        out.draw();
        if out.owner != self.id || out.cache.serial() > map.serial {
            out.invalidate();
            out.owner = self.id;
            out.untouched = crate::Untouched::of(&map.site);
        }
        let weather = map.weather.as_ref().map(Weathering::portrait);
        let finer = if detail >= 2 { map.split.0 as usize } else { 0 };
        // A comparison built on the same grid reads the live world
        // directly, without deferral or retained columns.
        #[cfg(not(test))]
        let waits = true;
        #[cfg(test)]
        let waits = out.cache.stands.is_none();
        let keep = waits && map.site.repeated().is_none();
        let mut fresh = out.fresh.take().unwrap_or_else(|| {
            Box::new(Fresh {
                map: Atlas::new(map.site.clone()),
                originals: keep.then(|| crate::site::Originals::new(origin.cell, radius_m)),
                index: StampIndex::default(),
                finer,
                news: Default::default(),
            })
        });
        if let Some(originals) = &mut fresh.originals {
            originals.follow(origin.cell);
        }
        fresh.finer = finer;
        fresh.index.follow(&index);
        fresh.map.weather = weather.clone();
        let news = Mutex::new(std::mem::take(&mut fresh.news));
        let now = Moment {
            serial: map.serial,
            time: self.bed.trace.time,
        };
        let stop = out.stop.clone();
        let shown = Shown {
            look: Look {
                originals: fresh.originals.as_ref(),
                map,
                weather: weather.as_ref(),
            },
            index: &index,
            waits,
            stop: [stop.as_deref(), None],
            finer,
            news: &news,
            #[cfg(feature = "store")]
            active: Default::default(),
        };
        crate::workers::inside(|| mesh::look_at(origin, radius_m, detail, out, Some(now), &shown));
        if out.discard_if_closed() {
            return;
        }
        fresh.news = news.into_inner().expect("no holder of the lock panicked");
        out.fresh = Some(fresh);
    }
}
impl Mesh {
    fn discard_if_closed(&mut self) -> bool {
        if !self
            .stop
            .as_ref()
            .is_some_and(|s| s.load(Ordering::Relaxed))
        {
            return false;
        }
        self.invalidate();
        self.vertices.clear();
        self.changed.clear();
        true
    }
    /// Make triangles of what [`Domain::look`] has read. It does nothing without
    /// that. No tick waits for the threads that it takes.
    pub fn draw(&mut self) {
        self.finish(None);
        self.discard_if_closed();
    }
    /// Like [`Self::draw`], leaving the workers that finish live pictures free.
    /// Run this on a background thread when refining a view that is still in use.
    /// Consumes the grid so a cancelled picture cannot escape half drawn.
    pub fn draw_background(mut self, stop: &AtomicBool) -> Option<Self> {
        self.finish(Some(stop));
        (!stop.load(Ordering::Relaxed) && !self.discard_if_closed()).then_some(self)
    }
    /// Whether this grid was sampled from that world.
    pub fn belongs_to(&self, world: &Domain) -> bool {
        self.owner == world.id
    }
    fn finish(&mut self, stop: Option<&AtomicBool>) {
        if !self.cache.begun() {
            return;
        }
        let fresh = self.fresh.take().expect("whoever looks leaves it here");
        let closing = self.stop.clone();
        crate::workers::beside(stop.is_some(), || {
            let map = &fresh.map;
            let news = Default::default();
            mesh::draw(
                self,
                &Shown {
                    look: Look {
                        originals: fresh.originals.as_ref(),
                        map,
                        weather: map.weather.as_ref(),
                    },
                    index: &fresh.index,
                    waits: false,
                    stop: [closing.as_deref(), stop],
                    finer: fresh.finer,
                    news: &news,
                    #[cfg(feature = "store")]
                    active: Default::default(),
                },
            );
        });
        self.fresh = Some(fresh);
    }
}

/// The land where nobody has ever changed anything, as the world has it in the
/// same weather. To make it takes long, and the next tick need not wait for that.
pub(crate) struct Fresh {
    originals: Option<crate::site::Originals>,
    map: Atlas,
    index: StampIndex,
    finer: usize,
    news: News,
}

/// Land as it lies, for a mesh. Its finer rings show the finer cells.
struct Shown<'a> {
    #[cfg(feature = "store")]
    active: crate::atlas::store::Active,
    look: Look<'a>,
    index: &'a StampIndex,
    /// Whether what nobody has touched can wait.
    waits: bool,
    /// A closed window or a background view that has been replaced.
    stop: [Option<&'a AtomicBool>; 2],
    finer: usize,
    /// Room for what has changed.
    news: &'a Mutex<News>,
}
impl mesh::Land for Shown<'_> {
    type News = News;
    fn cancelled(&self) -> bool {
        self.stop
            .iter()
            .flatten()
            .any(|flag| flag.load(Ordering::Relaxed))
    }
    fn finer(&self) -> usize {
        self.finer
    }
    fn reader(&self) -> impl mesh::Reads {
        let reader = Reader::new(self.look);
        #[cfg(feature = "store")]
        let reader = {
            let mut reader = reader;
            reader.active = Some(&self.active);
            reader
        };
        reader
    }
    fn serial(&self) -> u64 {
        self.index.serial()
    }
    fn history_start(&self) -> u64 {
        self.index.reset_before
    }
    fn news(&self, cells: [[i128; 2]; 2], since: [u64; 2]) -> News {
        let room = std::mem::take(&mut *self.news.lock().expect("no holder of the lock panicked"));
        self.index.news(self.look.map, cells, since, room)
    }
    fn forget(&self, news: News) {
        *self.news.lock().expect("no holder of the lock panicked") = news;
    }
    fn ask(&self, news: &News, since: u64, asks: &mut Asks) {
        news.ask(self.index, since, asks);
    }
    fn untouched(&self, at: Location, half_m: f64) -> bool {
        #[cfg(feature = "store")]
        if self.index.stored {
            let map = self.look.map;
            return self.waits
                && map.generated(at, half_m)
                && !news::shapes_near(map, crate::atlas::tile(at.cell));
        }
        self.waits && self.index.untouched(at, half_m)
    }
}

impl mesh::Reads for Reader<'_> {
    #[cfg(feature = "store")]
    fn distant(&self, at: Location, level: usize, height: &mut f64) {
        self.distant_height(at, level, height);
    }

    fn sample(&mut self, at: Location) -> TerrainSample {
        Reader::sample(self, at)
    }
    fn ground(&mut self, at: Location) -> TerrainSample {
        Reader::ground(self, at)
    }
    fn water(&mut self, at: Location) -> Wet {
        self.wet(at)
    }
    fn project(&mut self, at: Location, level: usize, own: [f64; 2], centre: Optics) -> Optics {
        Reader::project(self, at, level, own, centre)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Controls;
    use crate::divide::Scenario;

    #[test]
    fn closing_between_read_and_draw_discards_the_unfinished_grid() {
        let world = Domain::new_empty(|_: [f64; 2]| crate::Column::default());
        let stop = std::sync::Arc::<AtomicBool>::default();
        let mut grid = Mesh::until(stop.clone());
        world.look(Location::ZERO, 100., 1, &mut grid);
        assert!(grid.belongs_to(&world));
        stop.store(true, Ordering::Relaxed);
        grid.draw();
        assert_eq!(grid.owner(), 0);
        assert!(grid.vertices.is_empty() && grid.changed.is_empty() && grid.pieces.is_empty());
    }

    fn drive(w: &mut Domain, tick: usize) {
        let steer = [0., 0.3, -0.3][tick / 20 % 3];
        w.step(
            1. / 60.,
            Controls {
                throttle: 1.,
                steer,
                ..Default::default()
            },
        );
    }
    fn same(a: &Mesh, b: &Mesh) {
        assert_eq!((a.anchor, a.revision), (b.anchor, b.revision));
        assert!(a.vertices == b.vertices && a.pieces == b.pieces);
    }

    /// The world steps on while its last moment is still being drawn, and
    /// neither the picture nor the world may show it.
    #[test]
    fn a_mesh_made_beside_the_next_tick_is_the_mesh_made_between_ticks() {
        for air in [-2., 8.] {
            let world = || {
                let mut w = crate::divide::open(Scenario::ProvingGround, 42);
                w.set_weather(2e-6, air, false);
                w
            };
            let (mut alone, mut beside) = (world(), world());
            let (mut a, mut b) = (Mesh::default(), Mesh::default());
            for tick in 0..150 {
                drive(&mut alone, tick);
                let at = alone.pose().position;
                alone.mesh(at, 400., 2, &mut a);
                if tick == 0 {
                    drive(&mut beside, tick);
                }
                beside.look(at, 400., 2, &mut b);
                std::thread::scope(|s| {
                    s.spawn(|| b.draw());
                    drive(&mut beside, tick + 1);
                });
                same(&a, &b);
            }
            drive(&mut alone, 150);
            let bits = |w: &Domain| {
                w.bed
                    .map
                    .patches
                    .iter()
                    .map(|t| (t.key, t.level, t.stamp, (*t.data).clone()))
                    .collect::<Vec<_>>()
            };
            assert!(bits(&alone) == bits(&beside), "drawing reached the ground");
            assert_eq!(alone.pose().position, beside.pose().position);
        }
    }
}
