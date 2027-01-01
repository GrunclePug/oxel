//! Puts grass, ferns, moss, litter and stones into the picture. What stands where comes from the
//! rule in `oxel-plants`, worked out tile by tile beside the frames, and the graphics card does
//! the rest.
use crate::plants::show::Moment;
use anyhow::Result;
use oxel_ground::{CELL, Location};
use oxel_ground_render::{
    Floor, Gpu,
    crowd::{Picture, Pictures},
    crowd_floor::{Cut, FLOOR_RADIUS, Kind as Look, Stands},
};
use oxel_plants::{
    floor::{self, Kind, Lay, Models, SIDE, Season, Tile, lay, tile_corner, tile_of},
    grove::{self, Grove, Lush, Name, Stem},
    shape::pictures::FLOOR,
    woods::{Plan, SEED, Seen},
};
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Condvar, Mutex},
    thread::JoinHandle,
    time::Instant,
};

const HANDS: usize = 3;
/// A tile that is so far away, m, holds only what shows from there on. Only stones are left at the last level.
const FAR: [f64; 6] = [0., 36., 64., 100., 150., 210.];
/// A tile gets more before anybody sees that it has too little.
const EARLY: f64 = 12.;
/// Packed stone scale below which `crowd_floor.wgsl` discards stones past 68 m (`grown < 0.48`).
const LOOSE_STONE_SCALE: u8 = 48;
/// Tile distance threshold from which loose stones are omitted; refreshes at `< 112 m` (44 m before 68 m).
const LOOSE_STONE_DROP_FAR: f64 = 100.;

fn tile_level(away: f64, zoom: f64) -> usize {
    if away >= FAR[FAR.len() - 1] + EARLY {
        FAR.len() - 1
    } else {
        FAR.iter()
            .rposition(|f| *f <= (away - EARLY).max(0.) * zoom)
            .unwrap_or(0)
    }
}

/// Lay a tile for distance `FAR[level]`, dropping loose stones (`scale < 48`) from far tile jobs
/// where the GPU discards them past 68 m while preserving larger rocks and deterministic layout.
fn tile_plants(tile: Tile, level: usize, ask: &Lay<'_>) -> Vec<[u32; 3]> {
    let drop_loose = FAR[level] >= LOOSE_STONE_DROP_FAR;
    lay(tile, ask)
        .into_iter()
        .filter(|p| {
            !(drop_loose
                && matches!(
                    Kind::ALL[usize::from(p.looks[0])],
                    Kind::StoneA | Kind::StoneB | Kind::StoneC
                )
                && p.looks[2] < LOOSE_STONE_SCALE)
        })
        .map(|p| p.packed())
        .collect()
}

/// How a kind shows: whole up to the first distance and gone from the second one on, m, and the
/// same for the pieces that it is made of. Nothing begins to go nearer than 30 m.
fn reach(kind: Kind) -> ([f32; 2], [f32; 2]) {
    use Kind::*;
    match kind {
        GrassTall | GrassDry | Marram | Fescue | Bent | Timothy | HairGrass | Cocksfoot | Sedge
        | Rush | Cogon => ([34., 205.], [30., 65.]),
        Reed | Cattail => ([64., 205.], [54., 118.]),
        GrassShort | MeadowGrass | Plantain | Yarrow => ([30., 150.], [30., 60.]),
        Fern | FernSmall | Bracken | OstrichFern | SwordFern => ([45., 205.], [30., 70.]),
        Bilberry | Heather => ([32., 205.], [30., 60.]),
        Nettle | Fir | Birchling | Oakling => ([45., 170.], [30., 90.]),
        // They are the colour of the ground, and go last.
        MossA | MossB | Wrack => ([36., 205.], [30., 60.]),
        Needles | LitterBirch | LitterOak => ([36., 205.], [0.; 2]),
        Sorrel | Celandine | Dandelion => ([30., 110.], [30., 70.]),
        LeavesBirch | LeavesOak => ([30., 70.], [30., 60.]),
        Cone | BarkA | BarkB => ([30., 60.], [1., 2.]),
        StoneA | StoneB | StoneC => ([f32::MAX; 2], [1., 2.]),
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
/// How the floor shader draws each shape, including in the fixture hall.
pub fn stands(kind: Kind) -> Stands {
    use Kind::*;
    match Models::get().look(kind).stands {
        _ if kind.blades() => Stands::Blades,
        _ if matches!(kind, StoneA | StoneB | StoneC) => Stands::Stone,
        floor::Stands::Plant => Stands::Plant,
        floor::Stands::Cloth => Stands::Cloth,
        floor::Stands::Solid => Stands::Solid,
    }
}
/// Common material and distance rules for wild ground and the fixture meadow.
pub fn looks(winter: bool) -> Vec<Look> {
    use Kind::*;
    let models = Models::get();
    let one = |kind: Kind| {
        let look = models.look(kind);
        let (shows, whole) = reach(kind);
        let leafy = match kind {
            _ if kind.fern() => 0.65,
            GrassDry | Marram | Reed | Cattail | Rush => 0.6,
            _ if kind.blades() => 0.9,
            Bilberry | Nettle | Birchling | Oakling | Sorrel | Celandine => 0.7,
            Dandelion | Heather | Fir => 0.3,
            _ => 0.,
        };
        let stands = stands(kind);
        let (dyes, lush) = match kind {
            _ if kind.blades() && winter && !matches!(kind, GrassDry | Marram) => {
                ([[3.0, 1.75, 2.4], [3.9, 2.3, 3.2]], [0.9; 3])
            }
            GrassTall | GrassShort | Fescue | Bent | Timothy | HairGrass | MeadowGrass | Sedge
            | Cocksfoot | Rush | Reed | Cattail | Cogon => {
                ([[0.62, 0.88, 0.9], [1.08, 1.12, 0.95]], [2.55, 1.06, 1.25])
            }
            GrassDry => ([[0.8, 0.8, 0.8], [1.3, 1.25, 1.2]], [0.75; 3]),
            _ if kind.fern() && winter && kind != SwordFern => {
                ([[1.4, 0.64, 0.45], [2.2, 1., 0.72]], [1.; 3])
            }
            Bracken => ([[1.02, 1.03, 0.75], [1.53, 1.31, 0.82]], [0.96, 1.06, 0.9]),
            OstrichFern => ([[0.9, 1.21, 1.15], [1.42, 1.6, 1.18]], [0.92, 1.11, 1.]),
            SwordFern => ([[0.56, 0.86, 1.24], [0.86, 1.15, 1.36]], [0.95, 1.08, 0.98]),
            _ if kind.fern() => ([[0.85, 0.95, 0.9], [1.25, 1.2, 0.9]], [0.95, 1.05, 0.9]),
            Bilberry => ([[0.75, 0.52, 0.8], [1.5, 0.8, 1.1]], [0.85, 0.95, 0.9]),
            Sorrel => ([[0.7, 0.55, 0.6], [1.0, 0.75, 0.75]], [0.85, 0.95, 0.9]),
            MossA | MossB => ([[0.6, 0.8, 1.0], [1.15, 1.2, 1.6]], [0.75, 0.95, 0.9]),
            // Damp litter is dark.
            Needles => ([[0.75, 0.75, 0.75], [1.2, 1.15, 1.1]], [0.62, 0.56, 0.52]),
            LitterBirch | LitterOak | LeavesBirch | LeavesOak => {
                ([[0.65, 0.62, 0.6], [1.2, 1.15, 1.1]], [0.6, 0.55, 0.52])
            }
            StoneA | StoneB | StoneC => ([[0.8, 0.8, 0.8], [1.5, 1.5, 1.55]], [0.48, 0.45, 0.42]),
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
                Stands::Plant | Stands::Blades if winter => 1.5,
                Stands::Blades => 2.4,
                Stands::Plant | Stands::Cloth => 1.6,
                Stands::Solid | Stands::Stone => 1.,
            },
            dyes: if stands == Stands::Blades {
                dyes.map(|d| std::array::from_fn(|i| d[i] * look.colour[i]))
            } else {
                dyes
            },
            lush,
        }
    };
    Kind::ALL.iter().copied().map(one).collect()
}
/// The floor pages are shared with the fixture meadow.
pub fn pictures(gpu: &Gpu) -> Result<Pictures> {
    let read = |bytes| image::load_from_memory(bytes).map(|i| i.into_rgb8());
    let mut pages = FLOOR
        .iter()
        .map(|(page, _)| {
            Ok(Picture {
                colour: read(page.colour)?,
                relief: read(page.relief)?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let side = pages[0].colour.width();
    let (colour, relief) =
        oxel_plants::floor::bracken::bake_page(side, crate::plants::shoots::bake::shown);
    pages.push(Picture {
        colour: image::RgbImage::from_raw(side, side, colour)
            .ok_or_else(|| anyhow::anyhow!("bracken colour page dimensions mismatch"))?,
        relief: image::RgbImage::from_raw(side, side, relief)
            .ok_or_else(|| anyhow::anyhow!("bracken relief page dimensions mismatch"))?,
    });
    Pictures::new(&gpu.device, &gpu.queue, &[], &pages)
}

/// What the hands still have to do, the nearest first, and what they have finished.
#[derive(Default)]
struct Open {
    pictures: Option<Box<Gpu>>,
    tiles: VecDeque<(Tile, usize, bool)>,
    done: VecDeque<Done>,
    /// Jobs that the first picture needs (pictures and near tiles), not yet finished.
    soon: usize,
    /// All jobs handed out and not yet taken.
    waiting: usize,
    over: bool,
    failed: bool,
}
enum Done {
    Pictures(Box<Pictures>),
    Tile(Tile, usize, Vec<[u32; 3]>),
}
struct Hands {
    open: Arc<(Mutex<Open>, Condvar)>,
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
        let single = plan.single_trees().into_iter().map(|(tree, at, yaw)| Stem {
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
                jobs.failed = true;
            }
            self.0.1.notify_all();
        }
    }
}
impl Hands {
    fn new(plan: &'static Plan, lush: Lush, winter: bool) -> Self {
        let open = Arc::<(Mutex<Open>, Condvar)>::default();
        let hand = |_| {
            let open = open.clone();
            std::thread::spawn(move || {
                let _falls = Falls(&open);
                let mut trees = Trees::new(plan, lush);
                loop {
                    let (jobs, asked) = &*open;
                    let idle = |o: &mut Open| !o.over && o.pictures.is_none() && o.tiles.is_empty();
                    let mut jobs = asked
                        .wait_while(jobs.lock().expect("no other hand has failed"), idle)
                        .expect("nor now");
                    if jobs.over {
                        return;
                    }
                    let (job, near) = if let Some(gpu) = jobs.pictures.take() {
                        (Err(gpu), true)
                    } else {
                        let (tile, level, near) = jobs.tiles.pop_front().expect("not empty");
                        (Ok((tile, level)), near)
                    };
                    drop(jobs);
                    let out = match job {
                        Ok((tile, level)) => {
                            let stems = trees.around(tile);
                            let plants = tile_plants(
                                tile,
                                level,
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
                            Done::Tile(tile, level, plants)
                        }
                        Err(gpu) => Done::Pictures(Box::new(
                            pictures(&gpu).expect("the embedded pictures are whole"),
                        )),
                    };
                    let mut jobs = open.0.lock().expect("no other hand has failed");
                    if near {
                        jobs.soon = jobs.soon.saturating_sub(1);
                    }
                    jobs.done.push_back(out);
                    drop(jobs);
                    open.1.notify_all();
                }
            })
        };
        let threads = (0..HANDS).map(hand).collect();
        Self { open, threads }
    }
    fn pictures(&self, gpu: &Gpu) {
        let mut open = self.open.0.lock().expect("no hand has failed");
        if open.pictures.is_none() {
            open.pictures = Some(Box::new(gpu.clone()));
            open.soon += 1;
            open.waiting += 1;
        }
        drop(open);
        self.open.1.notify_one();
    }
    fn drain(&self) -> Vec<Done> {
        let mut open = self.open.0.lock().expect("no hand has failed");
        let taken: Vec<Done> = open.done.drain(..).collect();
        open.waiting = open.waiting.saturating_sub(taken.len());
        taken
    }
    fn wait_all(&self) -> Vec<Done> {
        let (jobs, asked) = &*self.open;
        let mut open = asked
            .wait_while(jobs.lock().expect("no hand has failed"), |o| {
                !o.failed && o.waiting > 0 && o.done.is_empty()
            })
            .expect("nor now");
        assert!(!open.failed, "a floor hand failed");
        let taken: Vec<Done> = open.done.drain(..).collect();
        open.waiting = open.waiting.saturating_sub(taken.len());
        taken
    }
    fn wait_soon(&self, until: Instant) -> (Vec<Done>, bool) {
        let (jobs, asked) = &*self.open;
        let idle = |o: &mut Open| !o.failed && o.soon > 0 && o.done.is_empty();
        let rest = until.saturating_duration_since(Instant::now());
        let mut open = asked
            .wait_timeout_while(jobs.lock().expect("no hand has failed"), rest, idle)
            .expect("nor now")
            .0;
        let taken: Vec<Done> = open.done.drain(..).collect();
        open.waiting = open.waiting.saturating_sub(taken.len());
        let more = !open.failed && open.soon > 0 && Instant::now() < until;
        (taken, more)
    }
    fn waiting(&self) -> usize {
        self.open.0.lock().expect("no hand has failed").waiting
    }
    fn failed(&self) -> bool {
        self.open.0.lock().expect("no hand has failed").failed
    }
    fn stands(&self) -> bool {
        let open = self.open.0.lock().expect("no hand has failed");
        !open.failed && open.soon == 0 && open.done.is_empty()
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

/// Foreground grass and ferns that hands begin laying before the first frame shows them.
pub struct FloorAhead {
    plan: &'static Plan,
    grows: (Lush, bool),
    hands: Hands,
    dresses: bool,
    /// Tiles that were queued for the first picture, with their level.
    asked: Vec<(Tile, usize)>,
    /// Tiles finished before the world arrived on screen.
    tiles: Vec<(Tile, usize, Vec<[u32; 3]>)>,
}
impl FloorAhead {
    /// Start laying the near grass and ferns around `eye` on background threads.
    pub fn new(seen: &Seen, winter: bool, eye: Location) -> Self {
        let grows = (seen.lush, winter);
        let hands = Hands::new(seen.plan, seen.lush, winter);
        let here = tile_of(eye);
        let wide = SIDE as f64 * CELL;
        let near_end = FAR[1];
        let reach = ((near_end + EARLY) / wide) as i128 + 2;
        let mut missing = vec![];
        for z in -reach..=reach {
            for x in -reach..=reach {
                let tile = [here[0] + x, here[1] + z];
                let [dx, dz] = [0, 1].map(|k| (tile[k] - here[k]) as f64 * wide);
                let away = (dx.hypot(dz) - (wide + 0.5 * wide)).max(0.);
                if away < near_end {
                    missing.push(((away * 1000.) as u64, tile, 0_usize));
                }
            }
        }
        missing.sort_unstable();
        let asked: Vec<(Tile, usize)> = missing
            .iter()
            .map(|&(_, tile, level)| (tile, level))
            .collect();
        let mut open = hands.open.0.lock().expect("no hand has failed");
        for &(_, tile, level) in &missing {
            open.tiles.push_back((tile, level, true));
            open.soon += 1;
            open.waiting += 1;
        }
        drop(open);
        hands.open.1.notify_all();
        Self {
            plan: seen.plan,
            grows,
            hands,
            dresses: false,
            asked,
            tiles: vec![],
        }
    }
    /// Ask the hands to decode and upload the floor texture pages to `gpu`.
    pub fn dress(&mut self, gpu: &Gpu) {
        if !std::mem::replace(&mut self.dresses, true) {
            self.hands.pictures(gpu);
        }
    }
    fn stands(&self) -> bool {
        self.hands.stands()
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
    /// Foreground grass and ferns for the next world, warmed ahead of frame 0.
    next: Option<FloorAhead>,
}
impl Carpet {
    /// Hand over the warmed foreground floor of the next world.
    pub fn sow(&mut self, gpu: &Gpu, mut next: Option<FloorAhead>) {
        if let Some(next) = &mut next
            && !self.dressed
        {
            next.dress(gpu);
        }
        self.next = next;
    }
    /// Take ready work from the next world's floor. Returns true once its first frame is ready.
    pub fn tend(&mut self) -> bool {
        let Some(mut next) = self.next.take() else {
            return true;
        };
        let done = next.hands.drain();
        self.keep(&mut next, done);
        if next.hands.failed() {
            return true;
        }
        let stands = next.stands();
        self.next = Some(next);
        stands
    }
    /// Wait until the next world's foreground grass and ferns are ready, or until `until`.
    pub fn stand(&mut self, until: Instant) {
        let Some(mut next) = self.next.take() else {
            return;
        };
        let mut more = true;
        while more {
            let done;
            (done, more) = next.hands.wait_soon(until);
            self.keep(&mut next, done);
        }
        if !next.hands.failed() {
            self.next = Some(next);
        }
    }
    fn keep(&mut self, next: &mut FloorAhead, done: Vec<Done>) {
        for done in done {
            match done {
                Done::Pictures(pictures) => {
                    self.floor.wear(*pictures);
                    self.dressed = true;
                }
                Done::Tile(tile, level, plants) => {
                    next.tiles.push((tile, level, plants));
                }
            }
        }
    }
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
            let grows = (seen.lush, moment.winter);
            let ours = |n: &mut FloorAhead| std::ptr::eq(n.plan, seen.plan) && n.grows == grows;
            if let Some(next) = self.next.take_if(ours)
                && !next.hands.failed()
            {
                for (tile, level) in next.asked {
                    self.tiles.insert(tile, level);
                }
                for (tile, level, plants) in next.tiles {
                    if self.tiles.get(&tile) == Some(&level) && !self.floor.lay(gpu, tile, &plants)
                    {
                        self.tiles.remove(&tile);
                    }
                }
                self.hands = Some(next.hands);
            }
        }
        let tuned = moment.picture.undergrowth;
        (self.floor.dense, self.floor.reach) = (tuned.dense as f32, tuned.reach as f32);
        let mut hands = self.hands.take().unwrap_or_else(|| {
            let hands = Hands::new(seen.plan, seen.lush, moment.winter);
            if !self.dressed {
                hands.pictures(gpu);
            }
            hands
        });
        self.ask(&mut hands, moment.eye);
        loop {
            let done = if moment.wait {
                if hands.waiting() == 0 {
                    break;
                }
                hands.wait_all()
            } else {
                let d = hands.drain();
                if d.is_empty() {
                    break;
                }
                d
            };
            for done in done {
                match done {
                    Done::Pictures(pictures) => {
                        self.floor.wear(*pictures);
                        self.dressed = true;
                    }
                    Done::Tile(tile, level, plants) => {
                        // Somebody may have asked again since then.
                        if self.tiles.get(&tile) == Some(&level)
                            && !self.floor.lay(gpu, tile, &plants)
                        {
                            // No room for it now. It is asked for again on the next tile.
                            self.tiles.remove(&tile);
                        }
                    }
                }
            }
            if !moment.wait {
                break;
            }
        }
        self.hands = Some(hands);
        let blows = seen.air.at(moment.eye, 1.5, seen.time).wind;
        self.floor.wind = [blows[0], blows[2]].map(|v| (tuned.wind * v) as f32);
        let mut blasts: Vec<_> = seen
            .blasts
            .iter()
            .map(|b| (b.at, b.speed as f32, b.reach as f32))
            .collect();
        blasts.sort_by(|a, b| b.1.total_cmp(&a.1));
        blasts.truncate(4);
        self.floor.blasts = blasts;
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
        let end = FLOOR_RADIUS;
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
                let level = tile_level(away, zoom);
                // One that has more than it needs keeps it until it is two steps too much.
                if self.tiles.get(&tile).is_none_or(|&had| {
                    level < had || level > had + 1 || (level == FAR.len() - 1 && had != level)
                }) {
                    missing.push(((away * 1000.) as u64, tile, level));
                }
            }
        }
        missing.sort_unstable();
        let mut open = hands.open.0.lock().expect("no hand has failed");
        // What nobody has begun yet may be out of date.
        let given_up = std::mem::take(&mut open.tiles);
        open.waiting = open.waiting.saturating_sub(given_up.len());
        let mut again: Vec<(u64, Tile, usize, bool)> = Vec::new();
        for (tile, level, near) in given_up {
            if self.tiles.get(&tile) == Some(&level) && missing.iter().all(|m| m.1 != tile) {
                again.push(((far(&tile) * 1000.) as u64, tile, level, near));
            } else if near {
                open.soon = open.soon.saturating_sub(1);
            }
        }
        for (dist, tile, level) in missing {
            again.push((dist, tile, level, false));
        }
        again.sort_unstable();
        open.waiting += again.len();
        for (_, tile, level, near) in again {
            self.tiles.insert(tile, level);
            open.tiles.push_back((tile, level, near));
        }
        drop(open);
        hands.open.1.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_ground::{Column, Domain};
    use oxel_plants::{
        floor::Site,
        grove::{Cover, Layer},
        math::STANDARD_GRAVITY,
        species::*,
    };
    use std::time::Duration;

    #[test]
    fn stones_keep_their_places_in_every_tile() {
        let kinds = looks(false);
        for stone in [Kind::StoneA, Kind::StoneB, Kind::StoneC] {
            assert_eq!(kinds[stone as usize].stands, Stands::Stone);
            for far in FAR {
                assert!(keeps(stone, far) >= 1.);
            }
        }
    }

    fn gravel_site(_: Location) -> Site {
        let mut s = Site::of(
            &Column {
                soil: [0.88, 0.10, 0.02, 0.],
                moisture: 0.08,
                ..Column::default()
            },
            7.,
        );
        s.grown = Some([0.; 4]);
        s.trodden = 0.2;
        s
    }
    const GRAVEL: Plan = Plan {
        cover: None,
        holds: None,
        single: None,
        ground: |_| 0.,
        far: None,
        site: gravel_site,
    };

    /// Far tile jobs omit loose stones (`scale < 48`) that the GPU discards past 68 m while
    /// keeping larger rocks (`>= 48`) and triggering a tile refresh well before 68 m.
    #[test]
    fn far_tile_jobs_omit_loose_stones_and_refresh_before_cutoff() {
        let run_jobs =
            |plan: &'static Plan, jobs: &[(Tile, usize)]| -> Vec<(Tile, usize, Vec<[u32; 3]>)> {
                let hands = Hands::new(plan, Lush::default(), false);
                {
                    let mut open = hands.open.0.lock().unwrap();
                    open.waiting += jobs.len();
                    for &(tile, level) in jobs {
                        open.tiles.push_back((tile, level, false));
                    }
                }
                hands.open.1.notify_all();
                let mut out = Vec::new();
                while out.len() < jobs.len() {
                    for done in hands.wait_all() {
                        if let Done::Tile(tile, level, plants) = done {
                            out.push((tile, level, plants));
                        }
                    }
                }
                out
            };
        let is_stone = |p: &[u32; 3]| {
            matches!(
                Kind::ALL[(p[1] & 255) as usize],
                Kind::StoneA | Kind::StoneB | Kind::StoneC
            )
        };
        let scale = |p: &[u32; 3]| ((p[1] >> 16) & 255) as u8;

        let gravel_out = run_jobs(&GRAVEL, &[([0, 0], 5), ([0, 1], 3), ([0, 2], 2)]);
        let far5 = &gravel_out.iter().find(|r| r.1 == 5).unwrap().2;
        let far3 = &gravel_out.iter().find(|r| r.1 == 3).unwrap().2;
        let near2 = &gravel_out.iter().find(|r| r.1 == 2).unwrap().2;
        assert!(
            far5.iter().all(|p| !is_stone(p) || scale(p) >= 48),
            "level 5 gravel tile should omit loose stones (< 48), got {}",
            far5.len()
        );
        assert!(
            far3.iter().all(|p| !is_stone(p) || scale(p) >= 48),
            "level 3 gravel tile should omit loose stones (< 48), got {}",
            far3.len()
        );
        assert!(
            near2
                .iter()
                .filter(|p| is_stone(p) && scale(p) < 48)
                .count()
                > 100,
            "level 2 gravel tile must keep loose stones before 68 m"
        );

        // Woodland tiles at level 5 still keep larger rocks (scale >= 48) while omitting < 48.
        let wood_jobs: Vec<_> = (0..12).map(|x| ([x, 0], 5usize)).collect();
        let wood_out = run_jobs(&MEADOW, &wood_jobs);
        let mut kept_large = 0usize;
        for (_, _, plants) in &wood_out {
            for p in plants {
                if is_stone(p) {
                    assert!(
                        scale(p) >= 48,
                        "loose stone leaked into level 5 woodland tile"
                    );
                    kept_large += 1;
                }
            }
        }
        assert!(
            kept_large > 0,
            "expected larger woodland rocks (>= 48) to remain at level 5"
        );

        // Any tile approaching 68 m drops below level 3 at away < 112 m (44 m buffer before 68 m),
        // so `level < had` refreshes it well before the 68 m GPU cutoff without popping.
        for zoom in [0.25, 0.5, 0.75, 1.0] {
            for away in [0., 40., 68., 80., 100., 108.] {
                let level = tile_level(away, zoom);
                assert!(
                    FAR[level] < LOOSE_STONE_DROP_FAR,
                    "tile at away={away} m zoom={zoom} stayed at level {level} (FAR={})",
                    FAR[level]
                );
            }
        }
    }

    /// A full card ends one hand. A replay then waited for its pictures for ever, since the
    /// other hands went on waiting for jobs.
    #[test]
    fn nobody_waits_for_a_hand_that_has_failed() {
        let open = Arc::<(Mutex<Open>, Condvar)>::default();
        let others: Vec<_> = (0..2)
            .map(|_| {
                let open = open.clone();
                std::thread::spawn(move || {
                    let jobs = open.0.lock().unwrap();
                    drop(open.1.wait_while(jobs, |o| !o.over).unwrap());
                })
            })
            .collect();
        let failed = std::thread::spawn({
            let open = open.clone();
            move || {
                let _falls = Falls(&open);
                std::panic::resume_unwind(Box::new("the card is full"));
            }
        });
        assert!(failed.join().is_err());
        assert!(open.0.lock().unwrap().failed);
        others.into_iter().for_each(|o| o.join().unwrap());
    }

    fn cover(_: Location) -> Option<Cover> {
        Some(Cover::of([Layer::new(vec![(&SPRUCE, 1.)], 300., 50.)]))
    }
    fn site(_: Location) -> Site {
        Site::of(
            &Column {
                soil: [0.05, 0.35, 0.6, 0.],
                moisture: 0.3,
                ..Column::default()
            },
            7.,
        )
    }
    const MEADOW: Plan = Plan {
        cover: Some(cover),
        holds: None,
        single: None,
        ground: |_| 0.,
        far: None,
        site,
    };

    /// Grass and ferns warmed ahead of time are on the card in the very first non-waiting frame.
    #[test]
    fn a_carpet_that_was_begun_before_stands_in_the_first_picture() {
        let gpu = Gpu::new(&wgpu::Instance::default(), None)
            .expect("a graphics driver, which may be Mesa's lavapipe");
        let world = Domain::new_empty(|_: [f64; 2]| Column::default());
        let seen = Seen {
            plan: &MEADOW,
            lush: Lush::default(),
            grain: Default::default(),
            known: Arc::default(),
            pieces: Arc::default(),
            places: Arc::default(),
            flown: Arc::default(),
            chains: vec![],
            ahead: 0.,
            line: None,
            blasts: Arc::default(),
            air: world.graph().look(&world.ports().air).clone(),
            gravity: STANDARD_GRAVITY,
            time: world.graph().now(),
        };
        let moment = Moment {
            epoch: 0,
            winter: false,
            laden: 0.,
            eye: Location::default(),
            wait: false,
            picture: Default::default(),
        };
        let mut ahead = FloorAhead::new(&seen, false, moment.eye);
        ahead.dress(&gpu);
        let mut carpet = Carpet::default();
        carpet.sow(&gpu, Some(ahead));
        // It goes on as soon as all is ready. A busy machine without a card is slow at it.
        carpet.stand(Instant::now() + Duration::from_secs(300));
        carpet.show(&gpu, &seen, &moment);
        assert!(carpet.dressed, "floor textures not ready on frame 0");
        assert!(
            carpet.floor.count() > 1000,
            "expected grass and ferns on frame 0, got {}",
            carpet.floor.count()
        );
    }
}
