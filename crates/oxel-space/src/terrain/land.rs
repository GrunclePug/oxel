//! A planet from a seed as ground to stand on. It makes what somebody comes
//! close to, on threads of its own, and forgets what lies far behind.
use crate::Relief;
use crate::terrain::cover;
use crate::terrain::fine::{self, LAST, Patch, Sheet, smooth};
use crate::terrain::globe::*;
use crate::terrain::keep::{Keep, spread};
use crate::terrain::rivers::{Course, LOW, Water};
use crate::terrain::sphere::*;
use crate::terrain::store::{self, Globe, Progress};
use crate::terrain::tile::{self, SIDE, World};
use crate::terrain::tuning::Covering;
use glam::DVec3;
use oxel_ground::Column;
use rayon::prelude::*;
use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, LazyLock, Mutex, RwLock, Weak, mpsc};

/// Level of the globe under all planets of this crate, 9.8 km a cell.
pub const GLOBE: u8 = 10;
/// Sheets in memory, 2.4 km wide and 2 MB each. A mesh that reaches 3 km
/// touches 16.
const ROOM: usize = 64;
/// Tiles whose rivers are in memory for the view from afar. Most have none and are empty.
const COURSES: usize = 1200;

/// Face, column and row of a sheet.
type Key = (u8, i32, i32);

struct Core {
    world: World,
    sheets: Keep<Key, Sheet>,
    courses: Keep<tile::Key, Course>,
}
impl Core {
    fn sheet(&self, key: Key, threads: usize) -> Arc<Sheet> {
        if !self.sheets.has(&key) {
            self.ready(&[key], threads);
        }
        let (face, x, y) = key;
        self.sheets.get(key, || self.world.sheet(face, x, y))
    }
    /// Sheets with all the tiles they need, as many at once as threads allow.
    fn ready(&self, keys: &[Key], threads: usize) {
        for part in fine::PARTS {
            self.world.ready(
                keys.iter()
                    .flat_map(|&(f, x, y)| self.world.parts(part, f, x, y)),
                threads,
            );
        }
        spread(keys, threads, |&(f, x, y)| {
            self.sheets.get((f, x, y), || self.world.sheet(f, x, y));
        });
    }
    /// The sheets around one that lie on the globe and are missing.
    fn around(&self, (face, x, y): Key) -> Vec<Key> {
        let n = SIDE as i32;
        DIRS.iter()
            .filter_map(|[a, b]| {
                self.world.globe.sphere.resolve(Id {
                    level: LAST,
                    face,
                    i: (x + a) * n + n / 2,
                    j: (y + b) * n + n / 2,
                })
            })
            .map(|(c, _)| (c.face, c.i / n, c.j / n))
            .filter(|k| !self.sheets.has(k))
            .collect()
    }
}

/// A planet the size of the Earth with plates, climate, rivers and seas.
pub struct Land {
    core: Arc<Core>,
    /// Sheets somebody has come to, whether they were there or not. The scout makes
    /// their neighbours ready.
    news: Mutex<mpsc::Sender<Key>>,
    number: u64,
    highest: f64,
    /// What covers the land, and how often somebody has turned it.
    rule: RwLock<Covering>,
    turned: AtomicU64,
}

/// What a thread remembers of the last places it was asked for: four cells of
/// 19 m, so that walking along a border does not make them again and again.
struct Memory {
    land: u64,
    turned: u64,
    rule: Covering,
    cells: [Option<(Key, [i32; 2], Patch)>; 4],
}
thread_local! {
    static MEMORY: RefCell<Memory> = RefCell::new(Memory {
        land: 0,
        turned: 0,
        rule: Covering::default(),
        cells: [const { None }; 4],
    });
}

impl Land {
    /// The planet of a seed. The first time takes seconds and leaves 230 MB in
    /// the cache folder of the user, then it takes a moment.
    pub fn open(seed: u64) -> std::io::Result<Self> {
        Self::open_and_tell(seed, &Progress::new())
    }
    /// The same for somebody who shows how far it is.
    pub fn open_and_tell(seed: u64, progress: &Progress) -> std::io::Result<Self> {
        let globe = Globe::open_and_tell(seed, GLOBE, &store::folder(), progress)?;
        Ok(Self::new(globe))
    }
    /// The planet of a seed if this machine keeps it. This never makes one.
    pub fn kept(seed: u64) -> Option<Self> {
        Globe::kept(seed, GLOBE, &store::folder()).map(Self::new)
    }
    pub fn new(globe: Globe) -> Self {
        Self::share(Arc::new(globe))
    }
    fn next_id() -> u64 {
        static COUNT: AtomicU64 = AtomicU64::new(1);
        COUNT.fetch_add(1, Relaxed)
    }

    /// Share the generated terrain and its caches, but keep a separate
    /// covering for a simulation and its background save worker.
    pub fn with_covering(&self, rule: Covering) -> Self {
        Self {
            core: self.core.clone(),
            news: Mutex::new(self.news.lock().expect("scout sender").clone()),
            number: Self::next_id(),
            highest: self.highest,
            rule: RwLock::new(rule),
            turned: AtomicU64::new(1),
        }
    }

    fn share(globe: Arc<Globe>) -> Self {
        let top = (0..globe.len())
            .into_par_iter()
            .map(|k| globe.mean(k))
            .reduce(|| 0., f32::max);
        let core = Arc::new(Core {
            world: World::new(globe),
            sheets: Keep::new(ROOM),
            courses: Keep::new(COURSES),
        });
        let (news, inbox) = mpsc::channel();
        let weak = Arc::downgrade(&core);
        std::thread::Builder::new()
            .name("scout".into())
            .spawn(move || scout(&weak, &inbox))
            .expect("a thread");
        // Peaks stand up to 2 km above the mean of 100 km² around them.
        Self {
            core,
            news: Mutex::new(news),
            number: Self::next_id(),
            highest: f64::from(top) + 2500.,
            rule: RwLock::default(),
            turned: AtomicU64::new(1),
        }
    }
    pub fn world(&self) -> &World {
        &self.core.world
    }
    /// Makes the ground within some metres of a place now, so that a start or
    /// a jump does not wait for it piece by piece.
    pub fn prepare(&self, up: DVec3, radius: f64) {
        let (face, x, y) = self.world().globe.sphere.locate(up.to_array(), LAST);
        // Cells of a face are up to 1.42 times shorter than in its middle.
        let far = 1.42 * radius / pitch(LAST);
        let n = f64::from(SIDE as i32);
        let [a, b] = [x, y].map(|v| {
            [
                ((v - far) / n).floor() as i32,
                ((v + far) / n).floor() as i32,
            ]
        });
        let side = SIDE as i32;
        let mut keys: Vec<Key> = (b[0]..=b[1])
            .flat_map(|y| (a[0]..=a[1]).map(move |x| (x, y)))
            .filter_map(|(x, y)| {
                self.world().globe.sphere.resolve(Id {
                    level: LAST,
                    face,
                    i: x * side + side / 2,
                    j: y * side + side / 2,
                })
            })
            .map(|(c, _)| (c.face, c.i / side, c.j / side))
            .collect();
        keys.sort_unstable();
        keys.dedup();
        self.core.ready(&keys, threads());
    }
    /// The ground at a place with what a picture wants to know besides.
    pub fn spot(&self, up: DVec3) -> fine::Spot {
        self.at(up, |g, p, u, v| p.spot(g, u, v))
    }
    /// Does something with the ground of the cell of 19 m around a place.
    fn at<T>(&self, up: DVec3, work: impl FnOnce(&Globe, &mut Patch, f32, f32) -> T) -> T {
        let globe = &*self.world().globe;
        let (face, x, y) = globe.sphere.locate(up.to_array(), LAST);
        let last = (1 << LAST) - 1;
        let cell = [x, y].map(|v| (v as i32).clamp(0, last));
        let part = [x - f64::from(cell[0]), y - f64::from(cell[1])].map(|v| v as f32);
        let side = SIDE as i32;
        let key = (face, cell[0] / side, cell[1] / side);
        let [i, j] = cell.map(|v| (v % side) as usize);
        MEMORY.with_borrow_mut(|m| {
            self.remember(m);
            let slot = &mut m.cells[(cell[0] & 1 | (cell[1] & 1) << 1) as usize];
            match slot {
                Some((k, c, _)) if *k == key && *c == cell => {}
                Some((k, c, p)) if *k == key => {
                    p.turn(i, j);
                    *c = cell;
                }
                _ => {
                    let sheet = self.core.sheet(key, threads());
                    // Also when the scout has made this one: else it would stop there,
                    // and whoever goes on waits at the next border. It lives as long as
                    // the core.
                    let _ = self
                        .news
                        .lock()
                        .expect("no holder of the lock panicked")
                        .send(key);
                    *slot = Some((key, cell, Patch::new(globe, sheet, i, j, 0.)));
                }
            }
            let (_, _, patch) = slot.as_mut().expect("filled just above");
            patch.rule = m.rule;
            work(globe, patch, part[0], part[1])
        })
    }
    /// Makes the memory of this thread one of this planet as it is now.
    fn remember(&self, m: &mut Memory) {
        if m.land != self.number {
            m.cells = [const { None }; 4];
        }
        let turned = self.turned.load(Relaxed);
        if (m.land, m.turned) != (self.number, turned) {
            m.rule = self.covering();
            (m.land, m.turned) = (self.number, turned);
        }
    }
    /// The same as [`Self::covering`] for those who ask for one place after the other.
    fn rule(&self) -> Covering {
        MEMORY.with_borrow_mut(|m| {
            self.remember(m);
            m.rule
        })
    }
    /// What covers the land now.
    pub fn covering(&self) -> Covering {
        *self.rule.read().expect("no holder of the lock panicked")
    }
    /// Lets something else cover it. Columns that somebody has asked for before stay as
    /// they are.
    pub fn cover(&self, rule: Covering) {
        let mut now = self.rule.write().expect("no holder of the lock panicked");
        if *now != rule {
            *now = rule;
            self.turned.fetch_add(1, Relaxed);
        }
    }
    /// Counts up whenever something else covers the land.
    pub fn turned(&self) -> u64 {
        self.turned.load(Relaxed)
    }
    /// Mean height of the cells of a level, smooth from one to the next, and rise over
    /// run of that.
    fn smooth(&self, up: DVec3, level: u8) -> [f64; 2] {
        let w = self.world();
        let globe = &*w.globe;
        let at = globe.sphere.locate(up.to_array(), level);
        let last: RefCell<Option<(Key, Arc<crate::terrain::tile::Tile>)>> = RefCell::new(None);
        let [z, dx, dy] = slant(&globe.sphere, level, at, |k| {
            if level == globe.level {
                return globe.mean(k);
            }
            let id = id_of(level, k);
            let side = SIDE as i32;
            let key = (id.face, id.i / side, id.j / side);
            let mut last = last.borrow_mut();
            if last.as_ref().is_none_or(|l| l.0 != key) {
                *last = Some((key, w.tile(level, key.0, key.1, key.2)));
            }
            last.as_ref().expect("set just above").1.mean
                [(id.j % side * side + id.i % side) as usize]
        });
        let top = (1 << level) - 1;
        let [i, j] = [at.1, at.2].map(|v| (v as i32).clamp(0, top));
        let [a, b, c] = Metric::cell(level, i, j);
        let (dx, dy, c) = (f64::from(dx), f64::from(dy), 0.5 * c);
        let rise = (b * dx * dx - 2. * c * dx * dy + a * dy * dy) / (a * b - c * c);
        [f64::from(z), rise.max(0.).sqrt() / pitch(level)]
    }
    /// Mean height of a square of `detail` metres and rise over run of that, never finer
    /// than [`LAST`].
    fn lies(&self, up: DVec3, detail: f64) -> [f64; 2] {
        let (level, part) = self.level(detail);
        let low = self.smooth(up, level);
        if part == 0. {
            return low;
        }
        let high = self.smooth(up, level + 1);
        [0, 1].map(|k| low[k] + part * (high[k] - low[k]))
    }
    /// The level for a square of `detail` metres, and the share of the next finer one,
    /// which fades in, so that nothing jumps where detail grows.
    fn level(&self, detail: f64) -> (u8, f64) {
        let coarse = self.world().globe.level;
        let x = (pitch(coarse) / detail)
            .log2()
            .clamp(0., f64::from(LAST - coarse));
        // Whoever asks for a whole level gets that one, and nobody makes the next.
        let x = if (x - x.round()).abs() < 0.01 {
            x.round()
        } else {
            x
        };
        let level = coarse + x as u8;
        (level, if level == LAST { 0. } else { x.fract() })
    }
    /// `z` with the sand that rivers have brought to their mouths.
    fn bed(&self, up: DVec3, detail: f64, z: f32) -> f32 {
        if z > LOW {
            return z;
        }
        let (level, part) = self.level(detail);
        let low = self.waters(up, level, detail, z).1;
        if part == 0. {
            return low;
        }
        low + part as f32 * (self.waters(up, level + 1, detail, z).1 - low)
    }
    /// The rivers in a square of `detail` metres at a level, the bed of the sea there, `z`,
    /// with the sand around their mouths, and what waves reach of the land.
    fn waters(&self, up: DVec3, level: u8, detail: f64, z: f32) -> (Water, f32, f32) {
        let w = self.world();
        // The globe itself has no river as wide as a share of its cells.
        if level <= w.globe.level {
            return (Water::NONE, z, 0.);
        }
        let (face, x, y) = w.globe.sphere.locate(up.to_array(), level);
        let top = (1 << level) - 1;
        let [i, j] = [x, y].map(|v| (v as i32).clamp(0, top) / SIDE as i32);
        let key = (level, face, i, j);
        let course = self.core.courses.get(key, || Course::new(w, key));
        (
            course.water(level, [x, y], detail as f32),
            course.raise(level, [x, y], z),
            course.strand(level, [x, y]),
        )
    }
}

/// How many this machine runs at once. Asking the system takes 0.2 ms.
fn threads() -> usize {
    static COUNT: LazyLock<usize> =
        LazyLock::new(|| std::thread::available_parallelism().map_or(1, usize::from));
    *COUNT
}

/// Makes the neighbours of new ground while nobody waits for them. Uses a
/// quarter of the machine, so that the game goes on.
fn scout(core: &Weak<Core>, inbox: &mpsc::Receiver<Key>) {
    let mut near: Vec<Key> = Vec::new();
    loop {
        if near.is_empty() {
            let Ok(key) = inbox.recv() else { return };
            near.push(key);
        }
        near.extend(inbox.try_iter());
        let Some(core) = core.upgrade() else { return };
        // Whoever came last says where the way leads.
        let key = near.pop().expect("one came in above if none was left");
        near.retain(|k| *k != key);
        near.drain(..near.len().saturating_sub(ROOM));
        let missing = core.around(key);
        if !missing.is_empty() {
            core.ready(&missing, (threads() / 4).max(1));
        }
    }
}

impl Relief for Land {
    fn column(&self, up: DVec3) -> Column {
        self.spot(up).column
    }
    fn height(&self, up: DVec3, detail: f64) -> f64 {
        if detail < pitch(LAST) {
            return self.column(up).height;
        }
        f64::from(
            self.rule()
                .lies(self.bed(up, detail, self.lies(up, detail)[0] as f32)),
        )
    }
    fn sea(&self) -> Option<f64> {
        Some(0.)
    }
    fn highest(&self) -> f64 {
        f64::from(self.covering().lies(self.highest as f32)).max(0.)
    }
    fn colour(&self, up: DVec3) -> [f32; 3] {
        self.far(up, pitch(self.world().globe.level)).colour
    }
    fn temperature(&self, up: DVec3) -> f64 {
        self.at(up, |g, p, u, v| p.air(g, u, v))
    }
}
/// What a square of land shows from afar.
#[derive(Clone, Copy, Debug)]
pub struct Far {
    /// Of the land or of the sea bed over the sea, m.
    pub height: f64,
    /// Share of the light that it sends back, linear.
    pub colour: [f32; 3],
    /// Metres of water there, and below zero how far land is from being under it. Rivers
    /// count where they are wider than the square, and are part of the colour elsewhere.
    pub depth: f64,
}
impl Land {
    /// The mean of a square `detail` metres wide, at least 19 m.
    pub fn far(&self, up: DVec3, detail: f64) -> Far {
        let [height, slope] = self.lies(up, detail);
        let (level, part) = self.level(detail);
        let (mut water, mut z, mut open) = self.waters(up, level, detail, height as f32);
        if part > 0. {
            let (next, high, near) = self.waters(up, level + 1, detail, height as f32);
            let part = part as f32;
            water = water.mix(next, part);
            z += part * (high - z);
            open += part * (near - open);
        }
        let rule = self.rule();
        let lies = rule.lies(z);
        let height = f64::from(lies);
        if lies < 0. {
            return Far {
                height,
                colour: cover::shoal(-lies),
                depth: -height,
            };
        }
        let globe = &*self.world().globe;
        let c = globe.sample(globe.sphere.locate(up.to_array(), globe.level));
        let river = cover::shoal(water.deep);
        // No colour of the land has a part in water that is drawn as such.
        let colour = if water.within > 0. {
            river
        } else {
            if z < LOW && open > 0. && !rule.has_dried(z) {
                open *= self.world().open(up.to_array(), level);
            } else {
                open = 0.;
            }
            let slope = slope as f32;
            let square = cover::Square {
                z,
                slope,
                rough: inside(&c, slope, detail),
                sand: fine::blown_over(globe.seed, up.to_array(), c.rain, detail)
                    .map(|much| (much * f64::from(smooth(0., 2., z))) as f32),
                open,
            };
            let land = cover::from_afar(&c, square, rule);
            std::array::from_fn(|k| land[k] + water.share * (river[k] - land[k]))
        };
        Far {
            height,
            colour,
            depth: f64::from(water.within.max(-lies)),
        }
    }
    /// Rain in m a year, and the mean warmth of the air at the ground in °C.
    pub fn climate(&self, up: DVec3) -> [f64; 2] {
        let globe = &*self.world().globe;
        let c = globe.sample(globe.sphere.locate(up.to_array(), globe.level));
        let height = self.rule().lies(self.smooth(up, LAST)[0] as f32);
        [c.rain, cover::Year::at(c.warm, c.swing, height).mean].map(f64::from)
    }
    /// The colour of the ground at a place, as somebody sees it who stands there.
    pub fn near(&self, up: DVec3) -> [f32; 3] {
        let spot = self.spot(up);
        let c = &spot.column;
        let depth = c.water_level.map_or(0., |l| l - c.height);
        if depth > 0. {
            let bed = Column { moisture: 1., ..*c };
            cover::through(cover::colour(&bed, spot.slope), depth as f32)
        } else {
            cover::colour(c, spot.slope)
        }
    }
}
/// How much the slope of the ground differs from that of a square around it `detail`
/// metres wide, along each axis.
fn inside(c: &Cause, slope: f32, detail: f64) -> f32 {
    let levels = (detail / pitch(LAST)).log2().max(0.) as f32;
    let steep = slope.max(0.35 * smooth(0.02, 0.6, c.lift));
    0.12 * levels.min(6.) * steep
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChartGround, Globe as Charts, Shape};
    use oxel_ground::Geology;

    /// A planet with cells four times as long. Made in seconds, and once.
    fn small() -> Land {
        static GLOBE: LazyLock<Arc<Globe>> =
            LazyLock::new(|| Arc::new(Globe::open(7, 8, &store::folder()).expect("a globe")));
        Land::share(GLOBE.clone())
    }
    /// Dry land far from an edge of the cube.
    fn dry(land: &Land) -> DVec3 {
        let g = &land.world().globe;
        let k = (0..g.len())
            .find(|&k| (300. ..900.).contains(&g.mean(k)) && k % 256 > 40)
            .expect("land");
        DVec3::from(g.sphere.centre(id_of(g.level, k)))
    }

    #[test]
    fn changing_the_globe_keeps_a_save_workers_generator() {
        let land = small();
        let up = dry(&land);
        let saved = land.with_covering(land.covering());
        let height = saved.column(up).height;
        land.cover(Covering {
            sea: 12.,
            ..Default::default()
        });
        assert_eq!(land.column(up).height, height - 12.);
        assert_eq!(saved.column(up).height, height);
        assert!(Arc::ptr_eq(&land.core, &saved.core));
    }

    #[test]
    fn ground_is_the_same_whoever_comes_from_wherever() {
        let (a, b) = (small(), small());
        let up = dry(&a);
        let side = up.cross(DVec3::Z).normalize();
        // Across the border of a sheet, there and back.
        let way: Vec<DVec3> = (-150..150)
            .map(|k| (up + side * f64::from(k) * 3e-6).normalize())
            .collect();
        let there: Vec<Column> = way.iter().map(|&p| a.column(p)).collect();
        let back: Vec<Column> = std::thread::scope(|s| {
            s.spawn(|| way.iter().rev().map(|&p| b.column(p)).collect())
                .join()
                .unwrap()
        });
        assert!(there.iter().eq(back.iter().rev()));
        assert!(there.iter().any(|c| c.height != there[0].height));
        // One thread that goes from one planet to the other and back.
        assert_eq!((b.column(way[7]), a.column(way[7])), (there[7], there[7]));
    }

    #[test]
    fn ground_that_is_ready_holds_all_that_a_place_needs() {
        let land = small();
        // Without the scout, who makes more while somebody walks.
        *land.news.lock().unwrap() = mpsc::channel().0;
        let up = dry(&land);
        land.prepare(up, 500.);
        let held = land.world().held();
        let side = up.cross(DVec3::Z).normalize();
        for k in -8..=8 {
            assert!(
                land.column((up + side * f64::from(k) * 60. / RADIUS).normalize())
                    .height
                    .is_finite()
            );
        }
        assert_eq!(land.world().held(), held);
    }

    /// Whoever turns what covers the land sees it near by and from afar, on every thread.
    #[test]
    fn another_covering_shows_near_and_far() {
        let land = small();
        let up = dry(&land);
        let seen = || {
            let c = land.column(up);
            (c.turf, c.crowns, c.snow_depth, land.far(up, 5000.).colour)
        };
        let before = seen();
        let buried = Covering {
            snow: -9000.,
            ..Covering::default()
        };
        land.cover(buried);
        let white = seen();
        assert!(
            white.2 > 0.5 && white.3.iter().all(|&c| c > 0.4),
            "{white:?}"
        );
        assert_eq!(std::thread::scope(|s| s.spawn(seen).join().unwrap()), white);
        land.cover(Covering {
            green: 0.,
            ..Covering::default()
        });
        assert!(seen().0.iter().all(|&t| t < 0.02) && seen().1 < 0.01);
        land.cover(Covering::default());
        assert_eq!(seen(), before);
    }

    /// Between the globe and its first level of tiles a coast asked for a tile of the globe,
    /// which there is none of, and that ended the game.
    #[test]
    fn a_coast_can_be_asked_for_at_any_width() {
        let land = small();
        let coarse = pitch(land.world().globe.level);
        let mut coasts = 0;
        for k in 0..3000 {
            let t = f64::from(k) * 2.4;
            let z = 1. - f64::from(k) / 1500.;
            let r = (1. - z * z).sqrt();
            let up = DVec3::new(r * t.cos(), r * t.sin(), z);
            if !(0.0..5.).contains(&land.height(up, coarse)) {
                continue;
            }
            coasts += 1;
            for part in [1.5, 1., 0.9, 0.7, 0.55, 0.3] {
                let far = land.far(up, part * coarse);
                assert!(far.height.is_finite() && far.colour.iter().all(|c| *c >= 0.));
                assert!((far.height - land.height(up, part * coarse)).abs() < 1e-3);
            }
        }
        assert!(coasts > 0, "no coast was found");
    }

    /// Near, far and whoever asks for a height only have to agree on it, or coasts and
    /// mountains would jump where the mesh ends.
    #[test]
    fn the_sea_rises_and_mountains_grow_near_and_far() {
        let land = small();
        let coarse = pitch(land.world().globe.level);
        let places: Vec<DVec3> = (0..4000)
            .map(|k| {
                let t = f64::from(k) * 2.4;
                let z = 1. - f64::from(k) / 2000.;
                let r = (1. - z * z).sqrt();
                DVec3::new(r * t.cos(), r * t.sin(), z)
            })
            // The globe knows this by itself. Finer ground takes a second for each place.
            .filter(|up| (-100.0..150.).contains(&land.height(*up, coarse)))
            .take(24)
            .collect();
        let near: Vec<(DVec3, Column)> = places
            .iter()
            .filter(|up| (-50.0..70.).contains(&land.height(**up, 5000.)))
            .take(4)
            .map(|up| (*up, land.column(*up)))
            .collect();
        let far: Vec<f64> = places
            .iter()
            .map(|up| land.far(*up, 5000.).height)
            .collect();
        for (sea, relief) in [(80., 1.), (-60., 1.), (0., 2.)] {
            land.cover(Covering {
                sea,
                relief,
                ..Covering::default()
            });
            let lies = |z: f64| z.max(0.) * relief + z.min(0.) - sea;
            for (up, was) in places.iter().zip(&far) {
                let square = land.far(*up, 5000.);
                assert!((square.height - lies(*was)).abs() < 0.01);
                assert!((square.height - land.height(*up, 5000.)).abs() < 0.01);
                assert_eq!(square.depth > 0., square.height < 0.);
            }
            let mut turned = 0;
            for (up, was) in &near {
                let now = land.column(*up);
                assert!((now.height - lies(was.height)).abs() < 1e-6);
                let wet = now.water_level.is_some_and(|l| l > now.height);
                if was.height > 0. && now.height < 0. {
                    assert!(wet && now.water_level == Some(0.) && now.crowns == 0.);
                    turned += 1;
                }
                if was.height < 0. && was.water_level == Some(0.) && now.height > 0. {
                    assert!(!wet && now.strand == 0.);
                    turned += 1;
                }
            }
            assert!(
                turned > 0 || sea == 0.,
                "{sea} m turned none of {}",
                near.len()
            );
        }
        land.cover(Covering::default());
        assert!(near.iter().all(|(up, c)| land.column(*up) == *c));
    }

    /// Whoever drives on finds the next sheet made each time, not every second time.
    #[test]
    fn the_scout_stays_ahead_of_somebody_who_drives_on() {
        let land = small();
        let side = f64::from(SIDE as i32);
        let sphere = &land.world().globe.sphere;
        let (face, x, y) = sphere.locate(dry(&land).to_array(), LAST);
        let row = (y / side).floor() as i32;
        let first = (x / side).floor() as i32;
        let there = |k: i32| {
            let n = SIDE as i32;
            DVec3::from(sphere.centre(Id {
                level: LAST,
                face,
                i: (first + k) * n + n / 2,
                j: row * n + n / 2,
            }))
        };
        land.column(there(0));
        for k in 1..4 {
            let since = std::time::Instant::now();
            while !land.core.sheets.has(&(face, first + k, row)) {
                assert!(
                    since.elapsed().as_secs() < 240,
                    "nobody made sheet {k} ahead of the car"
                );
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            land.column(there(k));
        }
    }

    #[test]
    fn far_ground_is_the_mean_of_near_ground() {
        let land = small();
        let up = dry(&land);
        let [e, n] = [
            up.cross(DVec3::Z).normalize(),
            up.cross(up.cross(DVec3::Z)).normalize(),
        ];
        let at = |x: f64, y: f64| (up + (e * x + n * y) / RADIUS).normalize();
        let mean = (0..400)
            .map(|k| {
                land.height(
                    at(
                        f64::from(k % 20) * 30. - 285.,
                        f64::from(k / 20) * 30. - 285.,
                    ),
                    0.,
                )
            })
            .sum::<f64>()
            / 400.;
        for detail in [20., 80., 300.] {
            let far = (0..400)
                .map(|k| {
                    land.height(
                        at(
                            f64::from(k % 20) * 30. - 285.,
                            f64::from(k / 20) * 30. - 285.,
                        ),
                        detail,
                    )
                })
                .sum::<f64>()
                / 400.;
            assert!(
                (far - mean).abs() < 0.15 * detail.max(60.),
                "{far} m from {detail} m, {mean} m from close by"
            );
        }
    }

    #[test]
    fn no_slope_is_steeper_than_the_ground_says() {
        let land = small();
        let g = land.world().globe.clone();
        let (mut known, mut all) = (0, 0);
        for k in (0..g.len())
            .step_by(9770)
            .filter(|&k| g.mean(k) > 20.)
            .take(3)
        {
            let up = DVec3::from(g.sphere.centre(id_of(g.level, k)));
            let [e, n] = [
                up.cross(DVec3::Z).normalize(),
                up.cross(up.cross(DVec3::Z)).normalize(),
            ];
            let at = |x: i32, y: i32| {
                (up + (e * f64::from(x) + n * f64::from(y)) * oxel_ground::CELL / RADIUS)
                    .normalize()
            };
            for j in 0..3000 {
                let (x, y) = (j * 7919 % 3001, j * 104_729 % 2999);
                let c = land.column(at(x, y));
                all += 1;
                if c.steepest.is_finite() {
                    known += 1;
                    let rise =
                        |a: i32, b: i32| (land.column(at(x + a, y + b)).height - c.height).abs();
                    let slope = rise(1, 0)
                        .max(rise(-1, 0))
                        .hypot(rise(0, 1).max(rise(0, -1)))
                        / oxel_ground::CELL;
                    assert!(
                        slope <= c.steepest,
                        "{slope} at {x} {y} of {k}, said to stay below {}",
                        c.steepest
                    );
                }
            }
        }
        assert!(known > all / 4, "{known} of {all}");
    }

    #[test]
    fn a_chart_of_the_planet_is_ground_for_a_world() {
        let land = Arc::new(small());
        let charts = Charts::new(
            2,
            Shape {
                radius: RADIUS,
                flat: 0.,
            },
        );
        let up = dry(&land);
        let chart = charts.owner_at(up);
        let start = chart.place(charts.shape.point(up, 0.));
        let ground = ChartGround::of(land.clone(), chart, start.on(0));
        let (here, near) = (land.column(up), ground.column(start.cell));
        assert!(
            (here.height - near.height).abs() < 0.3,
            "{} and {}",
            here.height,
            near.height
        );
        assert!(ground.temperature() < 40. && ground.temperature() > -60.);
    }
}
