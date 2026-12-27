//! Puts grass, ferns, moss, litter and stones into the picture. What stands where comes from the
//! rule in `oxel-plants`, worked out tile by tile beside the frames, and the graphics card does
//! the rest.
use crate::show::Moment;
use anyhow::Result;
use oxel_ground::{CELL, Location};
use oxel_ground_render::{
    Floor, Gpu,
    crowd::{Picture, Pictures},
    crowd_floor::{Cut, Kind as Look, Stands},
};
use oxel_plants::{
    floor::{self, Kind, Lay, Models, SIDE, Season, Tile, lay, tile_corner, tile_of},
    grove::{self, Grove, Lush, Name, Stem},
    shape::pictures::FLOOR,
    woods::{Plan, SEED, Seen},
};
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Condvar, Mutex, mpsc},
    thread::JoinHandle,
};

const HANDS: usize = 3;
/// A tile that is so far away, m, holds only what shows from there on. The last is the end.
const FAR: [f64; 6] = [0., 36., 64., 100., 150., 210.];
/// A tile gets more before anybody sees that it has too little.
const EARLY: f64 = 12.;

/// How a kind shows: whole up to the first distance and gone from the second one on, m, and the
/// same for the pieces that it is made of. Nothing begins to go nearer than 30 m.
fn reach(kind: Kind) -> ([f32; 2], [f32; 2]) {
    use Kind::*;
    match kind {
        GrassTall | GrassDry | Marram => ([34., 205.], [30., 65.]),
        GrassShort => ([30., 150.], [30., 60.]),
        Fern | FernSmall => ([45., 205.], [30., 70.]),
        Bilberry | Heather => ([32., 205.], [30., 60.]),
        Nettle | Fir | Birchling | Oakling => ([45., 170.], [30., 90.]),
        // They are the colour of the ground, and go last.
        MossA | MossB | Needles | LitterBirch | LitterOak | Wrack => ([36., 205.], [30., 60.]),
        Sorrel | Celandine | Dandelion => ([30., 110.], [30., 70.]),
        LeavesBirch | LeavesOak => ([30., 70.], [30., 60.]),
        Cone | BarkA | BarkB => ([30., 60.], [1., 2.]),
        StoneA | StoneB | StoneC => ([30., 120.], [1., 2.]),
        BranchA | BranchB | BranchC => ([34., 110.], [1., 2.]),
        Stump | Log | DriftA | DriftB => ([150., 210.], [1., 2.]),
    }
}
/// The share of a kind that a tile needs which is so far away, as the shader has it.
fn keeps(kind: Kind, far: f64) -> f64 {
    let ([whole, gone], _) = reach(kind);
    let (whole, gone) = (f64::from(whole), f64::from(gone));
    if far >= gone {
        return 0.;
    }
    // Those on their way out count too.
    (whole / far.max(1e-3)).min(1.).powi(2) * 1.2
}
fn looks(winter: bool) -> Vec<Look> {
    use Kind::*;
    let models = Models::get();
    let one = |kind: Kind| {
        let look = models.look(kind);
        let (shows, whole) = reach(kind);
        let leafy = match kind {
            GrassTall | GrassShort => 0.9,
            Fern | FernSmall => 0.65,
            GrassDry | Marram => 0.6,
            Bilberry | Nettle | Birchling | Oakling | Sorrel | Celandine => 0.7,
            Dandelion | Heather | Fir => 0.3,
            _ => 0.,
        };
        let stands = match look.stands {
            floor::Stands::Plant => Stands::Plant,
            floor::Stands::Cloth => Stands::Cloth,
            floor::Stands::Solid => Stands::Solid,
        };
        let (dyes, lush) = match kind {
            GrassTall | GrassShort if winter => ([[3.0, 1.75, 2.4], [3.9, 2.3, 3.2]], [0.9; 3]),
            GrassTall | GrassShort => ([[0.62, 0.88, 0.9], [1.08, 1.12, 0.95]], [0.80, 1.0, 0.85]),
            GrassDry => ([[0.8, 0.8, 0.8], [1.3, 1.25, 1.2]], [0.75; 3]),
            Fern | FernSmall => ([[0.85, 0.95, 0.9], [1.25, 1.2, 0.9]], [0.95, 1.05, 0.9]),
            Bilberry => ([[0.75, 0.52, 0.8], [1.5, 0.8, 1.1]], [0.85, 0.95, 0.9]),
            Sorrel => ([[0.7, 0.55, 0.6], [1.0, 0.75, 0.75]], [0.85, 0.95, 0.9]),
            MossA | MossB => ([[0.6, 0.8, 1.0], [1.15, 1.2, 1.6]], [0.75, 0.95, 0.9]),
            // Damp litter is dark.
            Needles => ([[0.75, 0.75, 0.75], [1.2, 1.15, 1.1]], [0.62, 0.56, 0.52]),
            LitterBirch | LitterOak | LeavesBirch | LeavesOak => {
                ([[0.65, 0.62, 0.6], [1.2, 1.15, 1.1]], [0.6, 0.55, 0.52])
            }
            StoneA | StoneB | StoneC => ([[0.8, 0.8, 0.8], [1.5, 1.5, 1.55]], [0.7, 0.8, 0.6]),
            _ => ([[0.8, 0.85, 0.85], [1.2, 1.15, 1.05]], [0.85, 0.9, 0.85]),
        };
        Look {
            radius: look.radius,
            high: look.high,
            stands,
            cuts: look
                .cuts
                .iter()
                .map(|c| Cut {
                    first: c.first,
                    count: c.count,
                    base: c.base,
                    until: c.until,
                })
                .collect(),
            shows,
            whole,
            rough: if leafy > 0. { 0.65 } else { 0.92 },
            through: leafy,
            shades: stands != Stands::Cloth && !matches!(kind, LeavesBirch | LeavesOak),
            grows: match stands {
                // Few stand in snow, and wide ones would show on it as shards.
                Stands::Plant if winter => 1.5,
                Stands::Plant => 4.,
                Stands::Cloth => 4.,
                Stands::Solid => 1.,
            },
            dyes,
            lush,
        }
    };
    Kind::ALL.iter().copied().map(one).collect()
}
fn pictures(gpu: &Gpu) -> Result<Pictures> {
    let read = |bytes| image::load_from_memory(bytes).map(|i| i.into_rgb8());
    let pages = FLOOR
        .iter()
        .map(|(page, _)| {
            Ok(Picture {
                colour: read(page.colour)?,
                relief: read(page.relief)?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Pictures::new(&gpu.device, &gpu.queue, &[], &pages)
}

/// What the hands still have to do, the nearest first.
#[derive(Default)]
struct Open {
    pictures: bool,
    tiles: VecDeque<(Tile, usize)>,
    over: bool,
}
enum Done {
    Pictures(Box<Pictures>),
    Tile(Tile, usize, Vec<[u32; 3]>),
}
struct Hands {
    open: Arc<(Mutex<Open>, Condvar)>,
    done: mpsc::Receiver<Done>,
    waiting: usize,
    threads: Vec<JoinHandle<()>>,
}
/// The trees around a tile, which a thread keeps for the next ones beside it.
struct Trees {
    grove: Grove,
    single: Vec<Stem>,
    known: HashMap<grove::Tile, Arc<[Stem]>>,
}
impl Trees {
    fn new(plan: &Plan, lush: Lush) -> Self {
        let single = (plan.single)().into_iter().map(|(tree, at, yaw)| Stem {
            name: Name {
                tile: grove::tile_of(at),
                place: u32::MAX,
            },
            tree,
            at,
            yaw,
            leans: [0.; 2],
            seed: 0,
        });
        Self {
            grove: plan.grove(lush),
            single: single.collect(),
            known: HashMap::new(),
        }
    }
    fn around(&mut self, tile: Tile) -> Vec<Stem> {
        /// No crown reaches farther, m.
        const REACH: f64 = 9.;
        let wide = SIDE as f64 * CELL;
        let low = grove::tile_of(tile_corner(tile).translated([-REACH, 0., -REACH]));
        let top = grove::tile_of(tile_corner(tile).translated([wide + REACH, 0., wide + REACH]));
        if self.known.len() > 400 {
            self.known.clear();
        }
        let mut all = self.single.clone();
        for x in low[0]..=top[0] {
            for z in low[1]..=top[1] {
                let grove = &self.grove;
                let stems = self
                    .known
                    .entry([x, z])
                    .or_insert_with(|| grove.stand([x, z]).into());
                all.extend_from_slice(stems);
            }
        }
        all
    }
}
/// Sends the other hands home when one has failed. As long as one of them waits for jobs,
/// a replay waits for what the failed one was to bring.
struct Falls<'a>(&'a (Mutex<Open>, Condvar));
impl Drop for Falls<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            if let Ok(mut jobs) = self.0.0.lock() {
                jobs.over = true;
            }
            self.0.1.notify_all();
        }
    }
}
impl Hands {
    fn new(gpu: &Gpu, seen: &Seen, winter: bool) -> Self {
        let (plan, lush) = (seen.plan, seen.lush);
        let open = Arc::<(Mutex<Open>, Condvar)>::default();
        let (finished, done) = mpsc::channel();
        let hand = |_| {
            let (open, finished, gpu) = (open.clone(), finished.clone(), gpu.clone());
            std::thread::spawn(move || {
                let _falls = Falls(&open);
                let mut trees = Trees::new(plan, lush);
                loop {
                    let (jobs, asked) = &*open;
                    let idle = |o: &mut Open| !o.over && !o.pictures && o.tiles.is_empty();
                    let mut jobs = asked
                        .wait_while(jobs.lock().expect("no other hand has failed"), idle)
                        .expect("nor now");
                    if jobs.over {
                        return;
                    }
                    let job = if std::mem::take(&mut jobs.pictures) {
                        None
                    } else {
                        jobs.tiles.pop_front()
                    };
                    drop(jobs);
                    let out = if let Some((tile, level)) = job {
                        let stems = trees.around(tile);
                        let plants = lay(
                            tile,
                            &Lay {
                                seed: SEED,
                                site: &plan.site,
                                stems: &stems,
                                season: if winter {
                                    Season::Winter
                                } else {
                                    Season::Summer
                                },
                                keep: &|kind| keeps(kind, FAR[level]),
                            },
                        );
                        Done::Tile(tile, level, plants.iter().map(|p| p.packed()).collect())
                    } else {
                        Done::Pictures(Box::new(
                            pictures(&gpu).expect("the embedded pictures are whole"),
                        ))
                    };
                    if finished.send(out).is_err() {
                        return;
                    }
                }
            })
        };
        let threads = (0..HANDS).map(hand).collect();
        Self {
            open,
            done,
            waiting: 0,
            threads,
        }
    }
}
impl Drop for Hands {
    fn drop(&mut self) {
        let (jobs, asked) = &*self.open;
        // One that has failed is over as well.
        if let Ok(mut jobs) = jobs.lock() {
            jobs.over = true;
        }
        asked.notify_all();
        // One that still sent pictures to the graphics card as the game ended would take the
        // driver down.
        for thread in self.threads.drain(..) {
            // One that has failed said so by itself.
            let _ = thread.join();
        }
    }
}

/// The plants of a map.
#[derive(Default)]
pub struct Carpet {
    pub floor: Floor,
    hands: Option<Hands>,
    now: Option<(u64, bool, Lush)>,
    /// Whether the floor has its pictures.
    dressed: bool,
    /// How much each tile shall have, by its place in `FAR`.
    tiles: HashMap<Tile, usize>,
    /// The tile of the eye, and how near the picture brings what is far, in eighths.
    around: Option<(Tile, u8)>,
}
impl Carpet {
    /// Forget everything, for a map without plants.
    pub fn clear(&mut self) {
        if self.now.is_none() {
            return;
        }
        self.floor.clear();
        self.tiles.clear();
        (self.hands, self.now, self.around) = (None, None, None);
    }
    /// What the next frame shows.
    pub fn show(&mut self, gpu: &Gpu, seen: &Seen, moment: &Moment) {
        let now = Some((moment.epoch, moment.winter, seen.lush));
        if self.now != now {
            self.clear();
            self.now = now;
            let models = Models::get();
            self.floor.side = SIDE;
            self.floor
                .shapes(gpu, models.corners, &models.indices, &looks(moment.winter));
        }
        let tuned = moment.picture.undergrowth;
        (self.floor.dense, self.floor.reach) = (tuned.dense as f32, tuned.reach as f32);
        let mut hands = self.hands.take().unwrap_or_else(|| {
            let mut hands = Hands::new(gpu, seen, moment.winter);
            if !self.dressed {
                let mut open = hands.open.0.lock().expect("no hand has failed");
                open.pictures = true;
                drop(open);
                hands.open.1.notify_one();
                hands.waiting += 1;
            }
            hands
        });
        self.ask(&mut hands, moment.eye);
        while hands.waiting > 0 {
            let done = if moment.wait {
                hands.done.recv().ok()
            } else {
                hands.done.try_recv().ok()
            };
            let Some(done) = done else { break };
            hands.waiting -= 1;
            match done {
                Done::Pictures(pictures) => {
                    self.floor.wear(*pictures);
                    self.dressed = true;
                }
                Done::Tile(tile, level, plants) => {
                    // Somebody may have asked again since then.
                    if self.tiles.get(&tile) == Some(&level) && !self.floor.lay(gpu, tile, &plants)
                    {
                        // No room for it now. It is asked for again on the next tile.
                        self.tiles.remove(&tile);
                    }
                }
            }
        }
        self.hands = Some(hands);
        let blows = seen.air.at(moment.eye, 1.5, seen.time).wind;
        self.floor.wind = [blows[0], blows[2]].map(|v| (tuned.wind * v) as f32);
    }
    /// The tiles that are missing or have too little for how near they are.
    fn ask(&mut self, hands: &mut Hands, eye: Location) {
        let here = tile_of(eye);
        // Rounded down, so that a tile never has less than the card asks for.
        let zoom = (self.floor.zoom() * 8.).min(8.) as u8;
        if self.around == Some((here, zoom)) {
            return;
        }
        self.around = Some((here, zoom));
        let zoom = f64::from(zoom) / 8.;
        let wide = SIDE as f64 * CELL;
        let end = FAR[FAR.len() - 1];
        let far = |tile: &Tile| {
            let [x, z] = [0, 1].map(|k| (tile[k] - here[k]) as f64 * wide);
            // From anywhere on the tile of the eye to the nearest corner of that one.
            (x.hypot(z) - 1.5 * wide).max(0.)
        };
        let floor = &mut self.floor;
        self.tiles.retain(|tile, _| {
            let stays = far(tile) < end + 2. * EARLY;
            if !stays {
                floor.lift(*tile);
            }
            stays
        });
        let reach = (end / wide) as i128 + 2;
        let mut missing = vec![];
        for z in -reach..=reach {
            for x in -reach..=reach {
                let tile = [here[0] + x, here[1] + z];
                let away = far(&tile);
                if away >= end {
                    continue;
                }
                let level = FAR
                    .iter()
                    .rposition(|f| *f <= (away - EARLY).max(0.) * zoom);
                let level = level.unwrap_or(0);
                // One that has more than it needs keeps it until it is two steps too much.
                if self
                    .tiles
                    .get(&tile)
                    .is_none_or(|&had| level < had || level > had + 1)
                {
                    missing.push(((away * 1000.) as u64, tile, level));
                }
            }
        }
        missing.sort_unstable();
        let mut open = hands.open.0.lock().expect("no hand has failed");
        // What nobody has begun yet may be out of date.
        let given_up = std::mem::take(&mut open.tiles);
        hands.waiting -= given_up.len();
        let mut again: Vec<(u64, Tile, usize)> = given_up
            .into_iter()
            .filter(|(tile, level)| {
                self.tiles.get(tile) == Some(level) && missing.iter().all(|m| m.1 != *tile)
            })
            .map(|(tile, level)| ((far(&tile) * 1000.) as u64, tile, level))
            .collect();
        again.append(&mut missing);
        again.sort_unstable();
        hands.waiting += again.len();
        for (_, tile, level) in again {
            self.tiles.insert(tile, level);
            open.tiles.push_back((tile, level));
        }
        drop(open);
        hands.open.1.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// A full card ends one hand. A replay then waited for its pictures for ever, since the
    /// other hands went on waiting for jobs.
    #[test]
    fn nobody_waits_for_a_hand_that_has_failed() {
        let open = Arc::<(Mutex<Open>, Condvar)>::default();
        let (finished, done) = mpsc::channel::<()>();
        let others: Vec<_> = (0..2)
            .map(|_| {
                let (open, finished) = (open.clone(), finished.clone());
                std::thread::spawn(move || {
                    let _finished = finished;
                    let jobs = open.0.lock().unwrap();
                    drop(open.1.wait_while(jobs, |o| !o.over).unwrap());
                })
            })
            .collect();
        let failed = std::thread::spawn(move || {
            let _finished = finished;
            let _falls = Falls(&open);
            std::panic::resume_unwind(Box::new("the card is full"));
        });
        assert!(failed.join().is_err());
        let end = done.recv_timeout(Duration::from_secs(20));
        assert_eq!(end, Err(mpsc::RecvTimeoutError::Disconnected));
        others.into_iter().for_each(|o| o.join().unwrap());
    }
}
