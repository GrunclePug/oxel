//! Puts trees into the picture. Those that stand come from the same rule as in
//! the world, worked out beside the frames, so far ones cost the world
//! nothing. Those that moved come from the world piece by piece.
use crate::plants::{
    bits::Bits,
    class::{Class, Drawing, Levels, pictures},
    floor::FloorAhead,
    torn,
};
use oxel_ground::{CELL, Location, systems::Time};
use oxel_ground_render::{
    Crowd, Gpu, Picture,
    crowd::{Coat, Copy, Corner, FarTree, Joint, Level, Model, Pictures, Plot},
};
use oxel_plants::{
    forest::{Bow, Canopy, Drawn, Held, looks},
    grove::{Lush, Name, SIDE, Stem, Tile, corner, tile_of},
    math::{DQuat, DVec3, STANDARD_GRAVITY, dvec3},
    stand::{StandTile, StandTree, State},
    sway::{Gusts, Sway, Swing},
    woods::{Line, Plan, Seen},
};
use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque, hash_map::Entry},
    f64::consts::PI,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock},
    thread::{JoinHandle, available_parallelism},
    time::Instant,
};

mod cuts;

/// From how near on trees need their finest shapes, m, unless somebody wants them finer. Those
/// begin to show at half of that, on the finest screen.
const FINE: f64 = 100.;
/// Within this distance tiles are whole, m. Those beyond lack trees lower than so much, m,
/// which are as small there as a grass blade at one's feet.
const WHOLE: f64 = 330.;
const LOW: f64 = 3.5;
/// So many threads work on what grows beside a game. Before a wood shows there may be more,
/// up to a third of the processor.
const HANDS: usize = 4;
const MOST: usize = 10;
/// So many shapes that only later pictures need wait for a frame at most, and it takes no
/// more. The hands are faster than a frame, and one that takes all that comes never ends.
const READY: usize = 8;
/// Around the eye trees have most of their levels in the first picture. Farther away they
/// begin with what shows from there in a window of ordinary size, m.
const CLOSE: f64 = 200.;

/// One that stands as it grew.
struct One {
    name: Name,
    class: Class,
    copy: Copy,
    /// How its top moves, while it is near.
    swing: Option<Swing>,
}
struct Patch {
    count: u64,
    /// Whether it has the low ones too, or they have been asked for.
    whole: bool,
    ones: Vec<One>,
    canopy: Canopy,
    /// Share of the sky over the ground between them.
    sky: f32,
    /// As they show from afar, once all of their shapes are there.
    still: Option<Arc<Plot>>,
}
impl Patch {
    /// Holds the place of one until it is there.
    fn empty(whole: bool) -> Self {
        Self {
            count: 0,
            whole,
            ones: vec![],
            canopy: Canopy::default(),
            sky: 1.,
            still: None,
        }
    }
}
/// A tile, whether it is to have the low trees too, and whether it is close to the eye.
type Place = (Tile, bool, bool);
enum Job {
    /// The card that shall have them.
    Pictures(Box<Gpu>),
    Tile(Place),
    FarTile(Tile),
    Class(Class, Levels),
    Plate(torn::Kind),
    Cut(Box<cuts::Work>),
}
enum Done {
    Pictures(Box<Pictures>),
    Tile(Tile, Patch),
    FarTile(Tile, StandTile),
    Class(Class, Levels, Box<Made>),
    Plate(torn::Kind, Box<(Model, Vec<Coat>)>),
    Cut(Box<cuts::Done>),
}
struct Made {
    shoots: Vec<oxel_ground_render::crowd::Shoot>,
    model: Model,
    coats: Vec<Coat>,
    sway: Sway,
    bow: Bow,
    middle: f64,
}
/// What outlasts a wood: the shapes that the card has, for all who make more of them.
#[derive(Clone, Default)]
pub struct Nursery(Arc<Stock>);
#[derive(Default)]
struct Stock {
    /// Those with most of their levels.
    drawn: Mutex<HashSet<Class>>,
    /// Whether the card follows rays. Hands may begin before anybody knows, and wait here.
    rays: OnceLock<bool>,
}
impl Nursery {
    /// Now there is a card. Until then no shape gets done.
    pub fn opens(&self, rays: bool) {
        self.0.rays.get_or_init(|| rays);
    }
    fn drawn(&self) -> MutexGuard<'_, HashSet<Class>> {
        self.0.drawn.lock().expect("nobody fails with it")
    }
}
/// What the hands have to do and what they have done.
#[derive(Default)]
struct Open {
    /// What the first picture of a wood needs, and then tiles, the nearest first. All of them
    /// go before the finest levels, and those before the middle ones of trees far away.
    soon: VecDeque<Job>,
    cuts: VecDeque<Box<cuts::Work>>,
    tiles: VecDeque<Place>,
    far_tiles: VecDeque<Tile>,
    finest: VecDeque<Class>,
    later: VecDeque<(Class, Levels)>,
    /// With whether somebody close to the eye needs it.
    asked: HashMap<Class, bool>,
    /// How much of the first two is not done, and of the last two.
    left: [usize; 2],
    small: VecDeque<Done>,
    large: VecDeque<Done>,
    /// Shapes for later pictures in the hands. With `large` they fill the room there is.
    held: usize,
    over: bool,
    failed: bool,
}
impl Open {
    /// With whether it is only for later pictures.
    fn next(&mut self) -> Option<(Job, bool)> {
        // A cut must be ready as the tree falls. A whole wood returning
        // to view still has the same limit on work prepared in advance.
        if self.held < HANDS
            && self.held + self.large.len() < READY
            && let Some(work) = self.cuts.pop_front()
        {
            self.held += 1;
            return Some((Job::Cut(work), true));
        }
        let tile = |open: &mut Self| open.tiles.pop_front().map(Job::Tile);
        if let Some(job) = self.soon.pop_front().or_else(|| tile(self)) {
            return Some((job, false));
        }
        if self.held >= HANDS || self.held + self.large.len() >= READY {
            return None;
        }
        let finest = self.finest.pop_front().map(|c| (c, Levels::Finest));
        if let Some((class, levels)) = finest.or_else(|| self.later.pop_front()) {
            self.held += 1;
            return Some((Job::Class(class, levels), true));
        }
        let tile = self.far_tiles.pop_front()?;
        self.held += 1;
        Some((Job::FarTile(tile), true))
    }
    fn soon(&mut self, class: Class, levels: Levels) {
        self.soon.push_back(Job::Class(class, levels));
        self.left[0] += 1;
    }
    fn later(&mut self, class: Class, levels: Levels) {
        self.later.push_back((class, levels));
        self.left[1] += 1;
    }
    /// All that is small, and so many shapes. What goes on with a shape comes after its begin.
    fn take(&mut self, mut room: usize) -> Vec<Done> {
        let mut out: Vec<_> = self.small.drain(..).collect();
        while room > 0
            && let Some(done) = self.large.pop_front()
        {
            room -= 1;
            // One of them has as many triangles as all of the others.
            if room < READY && matches!(done, Done::Class(_, Levels::Finest, _)) {
                room = 0;
            }
            out.push(done);
        }
        out
    }
}
/// What hands share.
struct Table {
    open: Mutex<Open>,
    turn: Condvar,
    nursery: Nursery,
    /// Trees begin with what shows of them from afar.
    sketches: bool,
}
impl Table {
    fn open(&self) -> MutexGuard<'_, Open> {
        self.open.lock().expect("nobody fails with it")
    }
    /// Has a tree of this kind made, if that is still to do.
    fn ask(&self, open: &mut Open, class: Class, close: bool) {
        if self.nursery.drawn().contains(&class) {
            return;
        }
        let Some(was) = open.asked.insert(class, close) else {
            if self.sketches {
                open.soon(class, Levels::Afar);
            } else {
                open.later(class, Levels::Most);
            }
            return;
        };
        if was {
            open.asked.insert(class, true);
        } else if close && let Some(i) = open.later.iter().position(|(c, _)| *c == class) {
            // A tile that is farther away asked for it first.
            let (_, levels) = open.later.remove(i).expect("it is there");
            open.left[1] -= 1;
            open.soon(class, levels);
        }
    }
    /// Until nobody wants anything any more.
    fn work(&self, plan: &Plan, lush: Lush, winter: bool) {
        let grove = plan.grove(lush);
        let mut open = self.open();
        loop {
            if open.over {
                return;
            }
            let Some((job, later)) = open.next() else {
                open = self.turn.wait(open).expect("nobody fails with it");
                continue;
            };
            drop(open);
            let done = match job {
                Job::Pictures(gpu) => {
                    let pictures = pictures(&gpu).expect("the embedded pictures are whole");
                    Done::Pictures(Box::new(pictures))
                }
                Job::Tile((tile, whole, close)) => {
                    let stems = if whole {
                        grove.stand(tile)
                    } else {
                        grove.stand_far(tile, LOW)
                    };
                    let rough = if whole { None } else { plan.far };
                    let ground = rough.unwrap_or(plan.ground);
                    let patch = patch(ground, tile, 0, &stems, winter);
                    let mut open = self.open();
                    for one in &patch.ones {
                        self.ask(&mut open, one.class, close);
                    }
                    Done::Tile(tile, Patch { whole, ..patch })
                }
                Job::FarTile(tile) => {
                    let stems = grove.stand_far(tile, LOW);
                    if stems.is_empty() {
                        Done::FarTile(tile, StandTile::empty())
                    } else {
                        let ground = plan.far.unwrap_or(plan.ground);
                        let stand = StandTile::from_stems(ground, tile, &stems);
                        let mut open = self.open();
                        for rec in &stand.trees {
                            self.ask(&mut open, Class::of_stand(rec, winter), false);
                        }
                        Done::FarTile(tile, stand)
                    }
                }
                Job::Class(class, levels) => {
                    let made = Made::new(&class, levels, *self.nursery.0.rays.wait());
                    Done::Class(class, levels, Box::new(made))
                }
                Job::Cut(work) => Done::Cut(Box::new(work.make(*self.nursery.0.rays.wait()))),
                Job::Plate(kind) => {
                    let (levels, coats) = kind.draw();
                    let model = Model::new(&levels, *self.nursery.0.rays.wait());
                    Done::Plate(kind, Box::new((model, coats)))
                }
            };
            open = self.open();
            if let Done::Class(class, Levels::Afar, _) = done {
                if open.asked.get(&class) == Some(&true) {
                    open.soon(class, Levels::Middle);
                } else {
                    open.later(class, Levels::Middle);
                }
            }
            open.left[usize::from(later)] -= 1;
            open.held -= usize::from(later);
            match done {
                Done::Class(_, Levels::Afar, _)
                | Done::Tile(..)
                | Done::Pictures(_)
                | Done::Plate(..) => {
                    open.small.push_back(done);
                }
                Done::FarTile(_, ref stand) if stand.trees.is_empty() => {
                    open.small.push_back(done);
                }
                Done::Class(..) | Done::Cut(_) | Done::FarTile(..) => open.large.push_back(done),
            }
            self.turn.notify_all();
        }
    }
}
impl Made {
    fn new(class: &Class, levels: Levels, rays: bool) -> Self {
        let Drawing {
            shoots,
            levels,
            coats,
            sway,
            bow,
            middle,
        } = class.draw(levels);
        Self {
            shoots,
            model: Model::new(&levels, rays),
            coats,
            sway,
            bow,
            middle,
        }
    }
}
/// Threads that work out tiles and shapes beside the frames.
struct Hands {
    table: Arc<Table>,
    threads: Vec<JoinHandle<()>>,
}
impl Hands {
    fn new(
        plan: &'static Plan,
        (lush, winter): (Lush, bool),
        nursery: &Nursery,
        (count, sketches): (usize, bool),
    ) -> Self {
        let table = Arc::new(Table {
            open: Mutex::default(),
            turn: Condvar::new(),
            nursery: nursery.clone(),
            sketches,
        });
        let hand = |_| {
            let table = table.clone();
            std::thread::spawn(move || {
                let work = AssertUnwindSafe(|| table.work(plan, lush, winter));
                if catch_unwind(work).is_err() {
                    // The panic has said why. Nobody waits for the others then.
                    table.open().failed = true;
                    table.turn.notify_all();
                }
            })
        };
        let threads = (0..count).map(hand).collect();
        Self { table, threads }
    }
    fn pictures(&self, gpu: &Gpu) {
        let mut open = self.table.open();
        open.soon.push_front(Job::Pictures(Box::new(gpu.clone())));
        open.left[0] += 1;
        self.table.turn.notify_all();
    }
    fn tiles(&self, tiles: impl Iterator<Item = Place>) {
        let mut open = self.table.open();
        let before = open.tiles.len();
        open.tiles.extend(tiles);
        open.left[0] += open.tiles.len() - before;
        self.table.turn.notify_all();
    }
    fn far_tiles(&self, tiles: impl Iterator<Item = Tile>) {
        let mut open = self.table.open();
        let before = open.far_tiles.len();
        open.far_tiles.extend(tiles);
        open.left[1] += open.far_tiles.len() - before;
        self.table.turn.notify_all();
    }
    /// Somebody close to the eye needs this shape.
    fn shape(&self, class: Class) {
        self.table.ask(&mut self.table.open(), class, true);
        self.table.turn.notify_all();
    }
    /// Of a tree that begins to tip, so it is wanted at once.
    fn plate(&self, kind: torn::Kind) {
        let mut open = self.table.open();
        open.soon.push_front(Job::Plate(kind));
        open.left[0] += 1;
        self.table.turn.notify_all();
    }
    fn cut(&self, work: cuts::Work) {
        let mut open = self.table.open();
        open.cuts.push_back(Box::new(work));
        open.left[1] += 1;
        self.table.turn.notify_all();
    }
    fn finest(&self, class: Class) {
        let mut open = self.table.open();
        open.finest.push_back(class);
        open.left[1] += 1;
        self.table.turn.notify_all();
    }
    /// What a frame takes of all that is there.
    fn done(&self) -> Vec<Done> {
        let done = self.table.open().take(READY);
        if !done.is_empty() {
            self.table.turn.notify_all();
        }
        done
    }
    /// Waits for anything, and says whether there is more to wait for. With a moment that is
    /// for what the first picture needs, and until then at most.
    fn wait(&self, until: Option<Instant>) -> (Vec<Done>, bool) {
        let left = |o: &Open| {
            let later = if until.is_none() { o.left[1] } else { 0 };
            !o.failed && o.left[0] + later > 0
        };
        let idle = |o: &mut Open| left(o) && o.small.is_empty() && o.large.is_empty();
        let (open, turn) = (self.table.open(), &self.table.turn);
        let mut open = if let Some(until) = until {
            let rest = until.saturating_duration_since(Instant::now());
            let waited = turn.wait_timeout_while(open, rest, idle);
            waited.expect("nobody fails with it").0
        } else {
            turn.wait_while(open, idle).expect("nobody fails with it")
        };
        assert!(until.is_some() || !open.failed, "a tree could not be made");
        let late = until.is_some_and(|until| until <= Instant::now());
        let out = (open.take(usize::MAX), left(&open) && !late);
        turn.notify_all();
        out
    }
    fn are_done(&self) -> bool {
        self.table.open().left == [0; 2]
    }
}
impl Drop for Hands {
    fn drop(&mut self) {
        // One that has failed is over as well.
        if let Ok(mut open) = self.table.open.lock() {
            open.over = true;
        }
        // Who still waits for a card gets none any more.
        self.table.nursery.opens(false);
        self.table.turn.notify_all();
        // One that still sent pictures to the graphics card as the game ended would take the
        // driver down.
        for thread in self.threads.drain(..) {
            // One that has failed said so by itself.
            let _ = thread.join();
        }
    }
}
/// A wood that hands begin with before a frame shows it.
pub struct Ahead {
    plan: &'static Plan,
    grows: (Lush, bool),
    here: Tile,
    reach: i128,
    hands: Hands,
    /// Whether somebody has asked for pictures.
    dresses: bool,
    /// Those that frames of another world have taken.
    tiles: Vec<Done>,
    /// Foreground grass and ferns warmed alongside the trees.
    floor: Option<FloorAhead>,
}
impl Ahead {
    /// What the first picture of this wood shows from an eye, for so many metres.
    pub fn new(seen: &Seen, winter: bool, eye: Location, far: f64, nursery: &Nursery) -> Self {
        let grows = (seen.lush, winter);
        let third = available_parallelism().map_or(1, |n| n.get() / 3);
        let count = third.clamp(HANDS, MOST);
        let hands = Hands::new(seen.plan, grows, nursery, (count, true));
        let (here, reach) = (tile_of(eye), reach(far));
        hands.tiles(around(here, reach));
        let floor = Some(FloorAhead::new(seen, winter, eye));
        Self {
            plan: seen.plan,
            grows,
            here,
            reach,
            hands,
            dresses: false,
            tiles: vec![],
            floor,
        }
    }
    /// Has this card get the pictures of bark, leaves and floor plants too.
    pub fn dress(&mut self, gpu: &Gpu) {
        if !std::mem::replace(&mut self.dresses, true) {
            self.hands.pictures(gpu);
            if let Some(floor) = &mut self.floor {
                floor.dress(gpu);
            }
        }
    }
    /// Takes the warmed foreground floor to hand to [`crate::plants::Carpet`].
    pub fn take_floor(&mut self) -> Option<FloorAhead> {
        self.floor.take()
    }
    /// Whether its first picture lacks nothing, and has to take no more than any other.
    fn stands(&self) -> bool {
        let open = self.hands.table.open();
        open.failed || open.left[0] == 0 && open.large.len() <= READY
    }
}
/// How many tiles away trees show that do so for so many metres.
fn reach(far: f64) -> i128 {
    (far / (SIDE as f64 * CELL)) as i128
}
fn within([x, z]: [i128; 2], reach: i128) -> bool {
    x * x + z * z <= reach * reach
}
/// The places whose trees show from here, the nearest first.
fn around(here: Tile, reach: i128) -> impl Iterator<Item = Place> {
    let [all, close] = [WHOLE, CLOSE].map(self::reach);
    let ways = (-reach..=reach).flat_map(|z| (-reach..=reach).map(move |x| [x, z]));
    let mut ways: Vec<_> = ways.filter(|way| within(*way, reach)).collect();
    ways.sort_unstable_by_key(|[x, z]| (x * x + z * z, *x, *z));
    ways.into_iter().map(move |way| {
        let tile = [here[0] + way[0], here[1] + way[1]];
        (tile, within(way, all), within(way, close))
    })
}
/// Distant tiles outside `near_reach` and inside `far_reach`, nearest first.
fn ring(here: Tile, near_reach: i128, far_reach: i128) -> impl Iterator<Item = Tile> {
    let ways =
        (-far_reach..=far_reach).flat_map(move |z| (-far_reach..=far_reach).map(move |x| [x, z]));
    let mut ways: Vec<_> = ways
        .filter(|way| !within(*way, near_reach) && within(*way, far_reach))
        .collect();
    ways.sort_unstable_by_key(|[x, z]| (x * x + z * z, *x, *z));
    ways.into_iter()
        .map(move |way| [here[0] + way[0], here[1] + way[1]])
}
struct FarEntry {
    count: u64,
    tile: StandTile,
    uploaded: bool,
}
fn patch(
    ground: fn(Location) -> f64,
    tile: Tile,
    count: u64,
    stems: &[Stem],
    winter: bool,
) -> Patch {
    let from = corner(tile);
    let area = (SIDE as f64 * CELL).powi(2);
    let covered: f64 = stems
        .iter()
        .map(|s| PI * (0.5 * s.tree.crown_width()).powi(2))
        .sum();
    let sky = 1. - 0.75 * (covered / area).min(1.) as f32;
    let one = |stem: &Stem| {
        let mut at = stem.at.relative_to(from);
        at[1] = ground(stem.at);
        let class = Class::of(&stem.tree, looks(stem.seed), winter);
        let copy = Copy {
            at: at.map(|v| v as f32),
            turn: stem.turn().as_quat().to_array(),
            size: class.stretch(&stem.tree),
            tint: (stem.seed >> 40 & 255) as f32 / 255.,
            sky,
            ..Copy::default()
        };
        One {
            name: stem.name,
            class,
            copy,
            swing: None,
        }
    };
    Patch {
        count,
        whole: true,
        ones: stems.iter().map(one).collect(),
        canopy: Canopy::of(stems.iter().map(|s| &s.tree), area),
        sky,
        still: None,
    }
}

/// Nobody sees trees sway otherwise where gravity differs by less than this share.
const ALIKE: f64 = 0.01;
#[derive(Clone, Copy)]
struct Shape {
    number: usize,
    /// Whether it has more than what shows from afar, and whether it has all.
    most: bool,
    finest: bool,
    sway: Sway,
    bow: Bow,
    middle: f64,
}
/// The trees of a map as a crowd.
#[derive(Default)]
pub struct Grown {
    pub crowd: Crowd,
    /// Whether the crowd has its pictures.
    dressed: bool,
    /// Which world it shows, and what grows there.
    now: Option<(u64, bool, Lush)>,
    plan: Option<&'static Plan>,
    hands: Option<Hands>,
    /// In a fixed order, so that two runs give the same picture.
    patches: BTreeMap<Tile, Patch>,
    /// Compact standing trees for non-empty tiles beyond `woods.far` up to `woods.horizon`.
    far_tiles: HashMap<Tile, FarEntry>,
    /// Distant tiles already queued or scanned (including empty tiles).
    far_seen: HashSet<Tile>,
    /// Distant tiles waiting for one of their shape classes to finish building.
    far_pending: Vec<Tile>,
    /// The tile of the eye and near/far tile reaches when somebody last looked for missing ones.
    around: Option<(Tile, i128, i128)>,
    /// Tops of those that are bodies, and show the sway of a stem as well.
    loose: BTreeMap<Name, Option<Swing>>,
    /// When and how far around the eye trees swayed in the last frame, m.
    last: Option<(Time, f64)>,
    shapes: HashMap<Class, Shape>,
    nursery: Nursery,
    /// The next wood, while the world that it is in is not in the picture.
    next: Option<Ahead>,
    /// Those whose finest level is there or on its way.
    finest: HashSet<Class>,
    /// Those that are there or on their way.
    plates: HashMap<torn::Kind, Option<usize>>,
    roots: Option<[usize; torn::LOOKS]>,
    ends: HashMap<torn::End, usize>,
    cuts: cuts::Sections,
    stood: HashMap<Name, (Location, Copy)>,
    bits: Bits,
    pines: crate::plants::shoots::Pines,
    cable: Option<usize>,
    /// How strongly the place pulls down for which the shapes sway, m/s².
    gravity: f64,
}
/// What a frame says about its moment.
pub struct Moment {
    pub epoch: u64,
    /// Bare trees, and how much snow lies on the others.
    pub winter: bool,
    pub laden: f32,
    pub eye: Location,
    /// Wait for all that is still in the making, as a replay does.
    pub wait: bool,
    pub picture: Picture,
}
impl Grown {
    /// Tells whoever has this nursery which shapes the card has, from the start.
    pub fn share(&mut self, nursery: Nursery) {
        self.nursery = nursery;
    }
    /// The next world has this wood.
    pub fn sow(&mut self, gpu: &Gpu, mut wood: Option<Ahead>) {
        if let Some(wood) = &mut wood
            && !self.dressed
        {
            wood.dress(gpu);
        }
        self.next = wood;
    }
    /// Takes a share of the next wood in each frame before that, or the first one would have
    /// to take all of it. Says whether it stands.
    pub fn tend(&mut self, gpu: &Gpu) -> bool {
        let Some(mut next) = self.next.take() else {
            return true;
        };
        let done = next.hands.done();
        self.keep(gpu, &mut next, done);
        let stands = next.stands();
        self.next = Some(next);
        stands
    }
    /// The same without any frame that would have to go on. Waits until the wood stands, or
    /// until then.
    pub fn stand(&mut self, gpu: &Gpu, until: Instant) {
        let Some(mut next) = self.next.take() else {
            return;
        };
        let mut more = true;
        while more {
            let done;
            (done, more) = next.hands.wait(Some(until));
            self.keep(gpu, &mut next, done);
        }
        self.next = Some(next);
    }
    fn keep(&mut self, gpu: &Gpu, next: &mut Ahead, done: Vec<Done>) {
        for done in done {
            if let Done::Tile(..) = done {
                next.tiles.push(done);
            } else {
                self.take(gpu, done);
            }
        }
    }
    /// Forget everything, for a map without trees.
    pub fn clear(&mut self) {
        self.crowd.plots.clear();
        self.crowd.clear_far();
        self.patches.clear();
        self.far_tiles.clear();
        self.far_seen.clear();
        self.far_pending.clear();
        self.loose.clear();
        self.stood.clear();
        self.cuts.clear(&mut self.crowd);
        (self.around, self.last) = (None, None);
        (self.hands, self.now) = (None, None);
    }
    /// The same wood in a new world, where nobody has touched it. What grew by the rule
    /// alone and the hands that go on with it stay.
    fn regrow(&mut self, eye: Location, far: f64, horizon: f64) {
        self.crowd.plots.clear();
        let here = tile_of(eye);
        let near = reach(far);
        let far_reach = reach(horizon.max(far));
        // As far as a new wood would reach, so that both give the same picture.
        self.patches
            .retain(|t, p| p.count == 0 && within([t[0] - here[0], t[1] - here[1]], near));
        let drop_far: Vec<Tile> = self
            .far_tiles
            .iter()
            .filter(|(t, f)| {
                f.count != 0
                    || within([t[0] - here[0], t[1] - here[1]], near)
                    || !within([t[0] - here[0], t[1] - here[1]], far_reach)
            })
            .map(|(t, _)| *t)
            .collect();
        for tile in drop_far {
            self.far_tiles.remove(&tile);
            self.far_seen.remove(&tile);
            self.crowd.remove_far_tile(tile);
        }
        self.far_seen.retain(|t| {
            !within([t[0] - here[0], t[1] - here[1]], near)
                && within([t[0] - here[0], t[1] - here[1]], far_reach)
        });
        let all = self.patches.values_mut().flat_map(|p| &mut p.ones);
        all.for_each(|one| one.swing = None);
        self.loose.clear();
        self.stood.clear();
        self.cuts.clear(&mut self.crowd);
        if let Some(hands) = &self.hands {
            self.cuts.cancel_old(hands);
        }
        (self.around, self.last) = (None, None);
    }
    /// What the next frame shows.
    pub fn show(&mut self, gpu: &Gpu, seen: &Seen, moment: &Moment) {
        if (seen.gravity - self.gravity).abs() > ALIKE * self.gravity {
            self.gravity = seen.gravity;
            let sways = |(class, shape): (&Class, &mut Shape)| {
                shape.sway = Sway::of(&class.tree(), seen.gravity);
            };
            self.shapes.iter_mut().for_each(sways);
        }
        let now = Some((moment.epoch, moment.winter, seen.lush));
        if self.now != now {
            let same = self.plan.is_some_and(|plan| std::ptr::eq(plan, seen.plan))
                && self
                    .now
                    .is_some_and(|n| (n.1, n.2) == (moment.winter, seen.lush));
            if same {
                self.regrow(
                    moment.eye,
                    moment.picture.woods.far,
                    moment.picture.woods.horizon,
                );
            } else {
                self.clear();
                let done = |c: &Class| self.shapes.get(c).is_some_and(|s| s.finest);
                self.finest.retain(done);
                let grows = (seen.lush, moment.winter);
                let ours = |n: &mut Ahead| std::ptr::eq(n.plan, seen.plan) && n.grows == grows;
                if let Some(next) = self.next.take_if(ours) {
                    let empty = around(next.here, next.reach);
                    let empty = empty.map(|(tile, whole, _)| (tile, Patch::empty(whole)));
                    self.patches.extend(empty);
                    next.tiles.into_iter().for_each(|one| self.take(gpu, one));
                    self.hands = Some(next.hands);
                }
                self.plates.retain(|_, shape| shape.is_some());
            }
            (self.now, self.plan) = (now, Some(seen.plan));
        }
        self.nursery.opens(gpu.rays);
        let hands = self.hands.take().unwrap_or_else(|| {
            let grows = (seen.lush, moment.winter);
            let hands = Hands::new(seen.plan, grows, &self.nursery, (HANDS, !moment.wait));
            if !self.dressed {
                hands.pictures(gpu);
            }
            hands
        });
        self.stood.clear();
        self.crowd.set_far_tile_side((SIDE as f64 * CELL) as f32);
        self.ask_tiles(
            &hands,
            seen,
            moment.eye,
            moment.picture.woods.far,
            moment.picture.woods.horizon,
        );
        loop {
            let mut more = true;
            while more {
                let done;
                (done, more) = if moment.wait {
                    hands.wait(None)
                } else {
                    (hands.done(), false)
                };
                done.into_iter().for_each(|one| self.take(gpu, one));
            }
            for piece in &*seen.pieces {
                self.ask_class(&hands, Class::of(&piece.tree, piece.looks, moment.winter));
                if let Some(kind) = plate_of(seen, piece, moment)
                    && let Entry::Vacant(new) = self.plates.entry(kind)
                {
                    new.insert(None);
                    hands.plate(kind);
                }
            }
            self.ask_finest(&hands, seen, moment);
            if !moment.wait || hands.are_done() {
                break;
            }
        }
        self.hands = Some(hands);
        self.upload_far(gpu, moment.winter);
        self.place(gpu, seen, moment);
    }
    fn ask_class(&self, hands: &Hands, class: Class) {
        if self.shapes.get(&class).is_none_or(|s| !s.most) {
            hands.shape(class);
        }
    }
    /// The finest levels of what stands or lies near the eye.
    fn ask_finest(&mut self, hands: &Hands, seen: &Seen, moment: &Moment) {
        let (shapes, finest) = (&self.shapes, &mut self.finest);
        let mut ask = |class: Class| {
            if shapes.get(&class).is_some_and(|s| s.most) && finest.insert(class) {
                hands.finest(class);
            }
        };
        let near = |at: Location, more: f64| {
            let [x, _, z] = at.relative_to(moment.eye);
            x.hypot(z) < FINE * moment.picture.woods.fine + more
        };
        let half = 0.5 * SIDE as f64 * CELL;
        for (&tile, patch) in &self.patches {
            let from = corner(tile);
            if near(from.translated([half, 0., half]), 1.5 * half) {
                let ones = patch.ones.iter();
                ones.filter(|one| near(from.translated(one.copy.at.map(f64::from)), 0.))
                    .for_each(|one| ask(one.class));
            }
        }
        for piece in &*seen.pieces {
            if near(piece.origin, piece.tree.height) {
                ask(Class::of(&piece.tree, piece.looks, moment.winter));
            }
        }
    }
    /// The nearest tiles that are missing or out of date, a few at a time.
    fn ask_tiles(&mut self, hands: &Hands, seen: &Seen, eye: Location, far: f64, horizon: f64) {
        let here = tile_of(eye);
        let far_reach = reach(horizon.max(far));
        let reach = reach(far);
        let around = Some((here, reach, far_reach));
        let moved = std::mem::replace(&mut self.around, around) != around;
        let winter = self.now.is_some_and(|n| n.1);
        if moved {
            let leaving: Vec<Tile> = self
                .patches
                .keys()
                .copied()
                .filter(|t| !within([t[0] - here[0], t[1] - here[1]], reach))
                .collect();
            for tile in leaving {
                if let Some(patch) = self.patches.remove(&tile) {
                    let way = [tile[0] - here[0], tile[1] - here[1]];
                    if within(way, far_reach) && !patch.ones.is_empty() {
                        let stand = stand_from_patch(&patch);
                        self.far_seen.insert(tile);
                        self.far_tiles.insert(
                            tile,
                            FarEntry {
                                count: patch.count,
                                tile: stand,
                                uploaded: false,
                            },
                        );
                        self.far_pending.push(tile);
                    }
                }
            }
            let drop_far: Vec<Tile> = self
                .far_tiles
                .keys()
                .copied()
                .filter(|t| !within([t[0] - here[0], t[1] - here[1]], far_reach + 2))
                .collect();
            for tile in drop_far {
                self.far_tiles.remove(&tile);
                self.crowd.remove_far_tile(tile);
            }
            self.far_seen
                .retain(|t| within([t[0] - here[0], t[1] - here[1]], far_reach + 2));
        }
        for (tile, (count, stems)) in &*seen.known {
            let way = [tile[0] - here[0], tile[1] - here[1]];
            let near = within(way, reach);
            let in_far = !near && within(way, far_reach);
            if near && self.patches.get(tile).is_none_or(|p| p.count != *count) {
                // At once: a tree that starts to move must not stand there twice.
                let patch = patch(seen.plan.ground, *tile, *count, stems, winter);
                patch
                    .ones
                    .iter()
                    .for_each(|one| self.ask_class(hands, one.class));
                self.settle(*tile, patch);
            } else if in_far && self.far_tiles.get(tile).is_none_or(|f| f.count != *count) {
                self.far_seen.insert(*tile);
                let ground = seen.plan.far.unwrap_or(seen.plan.ground);
                let kept: Vec<Stem> = stems
                    .iter()
                    .copied()
                    .filter(|s| s.tree.crown_top() >= LOW)
                    .collect();
                if kept.is_empty() {
                    self.far_tiles.insert(
                        *tile,
                        FarEntry {
                            count: *count,
                            tile: StandTile::empty(),
                            uploaded: true,
                        },
                    );
                    self.crowd.remove_far_tile(*tile);
                } else {
                    let stand = StandTile::from_stems(ground, *tile, &kept);
                    for rec in &stand.trees {
                        self.ask_class(hands, Class::of_stand(rec, winter));
                    }
                    self.far_tiles.insert(
                        *tile,
                        FarEntry {
                            count: *count,
                            tile: stand,
                            uploaded: false,
                        },
                    );
                    self.far_pending.push(*tile);
                }
            }
        }
        if !moved {
            return;
        }
        let lacks = |(tile, whole, _): &Place| {
            let held = self.patches.get(tile);
            held.is_none_or(|p| !p.whole && *whole)
        };
        let missing: Vec<_> = self::around(here, reach).filter(lacks).collect();
        for (tile, whole, _) in &missing {
            // One that was seen from afar stays until then.
            let held = self.patches.entry(*tile);
            held.or_insert(Patch::empty(*whole)).whole = *whole;
        }
        hands.tiles(missing.into_iter());
        if far_reach > reach {
            let missing_far: Vec<Tile> = ring(here, reach, far_reach)
                .filter(|tile| {
                    !self.patches.contains_key(tile)
                        && !self.far_seen.contains(tile)
                        && !seen.known.contains_key(tile)
                })
                .collect();
            for &tile in &missing_far {
                self.far_seen.insert(tile);
            }
            if !missing_far.is_empty() {
                hands.far_tiles(missing_far.into_iter());
            }
        }
    }
    /// Puts a tile in the place of what it was before. Whoever stands on both goes on
    /// to sway, and so does whoever became a body or stands again.
    fn settle(&mut self, tile: Tile, mut patch: Patch) {
        if self.far_tiles.remove(&tile).is_some() {
            self.crowd.remove_far_tile(tile);
        }
        self.far_seen.remove(&tile);
        let old = self.patches.remove(&tile).into_iter().flat_map(|p| p.ones);
        let mut swings: BTreeMap<Name, _> =
            old.map(|one| (one.name, (one.swing, one.copy))).collect();
        for one in &mut patch.ones {
            one.swing = swings
                .remove(&one.name)
                .map(|(s, _)| s)
                .or_else(|| self.loose.remove(&one.name))
                .flatten();
        }
        for (name, (swing, copy)) in swings {
            self.stood.insert(
                name,
                (corner(tile).translated(copy.at.map(f64::from)), copy),
            );
            self.loose.insert(name, swing);
        }
        self.patches.insert(tile, patch);
    }
    /// Upload any pending distant tiles whose shape classes have finished building.
    fn upload_far(&mut self, gpu: &Gpu, winter: bool) {
        if self.far_pending.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut self.far_pending);
        let mut packed = Vec::new();
        for tile in pending {
            let Some(entry) = self.far_tiles.get_mut(&tile) else {
                continue;
            };
            if entry.uploaded {
                continue;
            }
            let ready = entry.tile.trees.iter().all(|rec| {
                rec.state() != State::Standing
                    || self.shapes.contains_key(&Class::of_stand(rec, winter))
            });
            if !ready {
                self.far_pending.push(tile);
                continue;
            }
            packed.clear();
            let sky = entry.tile.sky;
            for rec in &entry.tile.trees {
                if rec.state() != State::Standing {
                    continue;
                }
                let class = Class::of_stand(rec, winter);
                let Some(shape) = self.shapes.get(&class) else {
                    continue;
                };
                let stretch = class.stretch(&rec.to_tree());
                if let Some(gpu_tree) = FarTree::pack(
                    [rec.x, rec.z],
                    rec.ground_y,
                    stretch,
                    shape.number,
                    [rec.yaw, rec.tint, sky],
                ) {
                    packed.push(gpu_tree);
                }
            }
            self.crowd.set_far_tile(gpu, tile, corner(tile), &packed);
            entry.uploaded = true;
        }
    }
    fn take(&mut self, gpu: &Gpu, done: Done) {
        match done {
            Done::Pictures(pictures) => {
                self.crowd.wear(*pictures);
                self.dressed = true;
            }
            Done::Tile(tile, patch) => {
                if self
                    .patches
                    .get(&tile)
                    .is_some_and(|p| p.count == patch.count && p.whole == patch.whole)
                {
                    self.settle(tile, patch);
                }
            }
            Done::FarTile(tile, stand) => {
                if !stand.trees.is_empty()
                    && !self.patches.contains_key(&tile)
                    && self.far_seen.contains(&tile)
                    && self.far_tiles.get(&tile).is_none_or(|f| f.count == 0)
                {
                    self.far_tiles.insert(
                        tile,
                        FarEntry {
                            count: 0,
                            tile: stand,
                            uploaded: false,
                        },
                    );
                    self.far_pending.push(tile);
                }
            }
            Done::Class(class, levels, made) => {
                let Made {
                    shoots,
                    model,
                    coats,
                    sway,
                    bow,
                    middle,
                } = *made;
                if let Some(shape) = self.shapes.get_mut(&class) {
                    let has = match levels {
                        Levels::Most | Levels::Afar => return,
                        Levels::Middle => &mut shape.most,
                        Levels::Finest => &mut shape.finest,
                    };
                    // Two woods may have asked for the same.
                    if std::mem::replace(has, true) {
                        return;
                    }
                    self.crowd.refine(gpu, shape.number, model, &coats);
                    self.pines
                        .attach(gpu, &mut self.crowd, shape.number, shoots);
                } else {
                    assert!(
                        matches!(levels, Levels::Most | Levels::Afar),
                        "a shape begins with what shows from afar"
                    );
                    let off = (self.gravity - STANDARD_GRAVITY).abs();
                    let sway = if off <= ALIKE * STANDARD_GRAVITY {
                        sway
                    } else {
                        Sway::of(&class.tree(), self.gravity)
                    };
                    let shape = Shape {
                        number: self.crowd.add(gpu, model, &coats),
                        most: levels == Levels::Most,
                        finest: false,
                        sway,
                        bow,
                        middle,
                    };
                    self.shapes.insert(class, shape);
                }
                if matches!(levels, Levels::Most | Levels::Middle) {
                    self.nursery.drawn().insert(class);
                }
            }
            Done::Cut(done) => self.cuts.receive(*done),
            Done::Plate(kind, made) => {
                let (model, coats) = *made;
                let shape = self.crowd.add(gpu, model, &coats);
                self.plates.insert(kind, Some(shape));
            }
        }
    }

    fn place(&mut self, gpu: &Gpu, seen: &Seen, moment: &Moment) {
        let side = SIDE as f64 * CELL;
        // Keep the previous moving trees until the new plots take their
        // place. A split may need to hold one of their exact poses.
        let mut plots = vec![];
        // In a light wind nobody sees trees sway from far away. The circle grows no
        // faster than anybody could see.
        let air_here = DVec3::from_array(seen.air.at(moment.eye, 10., seen.time).wind);
        let blows = air_here.length();
        if self.crowd.has_far() {
            // Collective wind lean for distant wood beyond `woods.far`, m per m/s and limit, m.
            const FAR_BEND_PER_SPEED: f32 = 0.01;
            const FAR_BEND_GUST: f32 = 0.25;
            const FAR_BEND_LIMIT: f32 = 0.5;
            let phase = (seen.time.seconds() as f32).sin();
            let factor = FAR_BEND_PER_SPEED * (1. + FAR_BEND_GUST * phase);
            let bend = [
                (air_here.x as f32 * factor).clamp(-FAR_BEND_LIMIT, FAR_BEND_LIMIT),
                (air_here.z as f32 * factor).clamp(-FAR_BEND_LIMIT, FAR_BEND_LIMIT),
            ];
            self.crowd
                .set_far_wind(bend, [air_here.x as f32, air_here.z as f32], moment.laden);
        }
        let wide = (30. * (blows / 0.3).min(1.) + 6. * blows).min(moment.picture.woods.sways);
        let dt = self
            .last
            .map(|(then, _)| Time(seen.time.0 - then.0).seconds());
        let was = self.last.map_or(wide, |(_, was)| was);
        let sways = was + (wide - was) * (1. - (-0.5 * dt.unwrap_or(0.).max(0.)).exp());
        self.last = Some((seen.time, sways));
        let gusts = |canopy: &Canopy, at: Location| {
            Gusts::new(
                seen.time.seconds(),
                canopy
                    .wind(&seen.air, at, canopy.top().max(10.), seen.time)
                    .length(),
            )
        };
        for (&tile, patch) in &mut self.patches {
            if patch.ones.is_empty() {
                continue;
            }
            let from = corner(tile);
            let center = from.translated([0.5 * side, 0., 0.5 * side]);
            let [x, _, z] = moment.eye.relative_to(center);
            let blasted = seen.blasts.iter().any(|b| {
                let [bx, _, bz] = b.at.relative_to(center);
                bx.abs().max(bz.abs()) < b.reach + 0.5 * side
            });
            let near = blasted || x.abs().max(z.abs()) < sways + 0.5 * side;
            if let (false, Some(still)) = (near, &patch.still) {
                plots.push(still.clone());
                continue;
            }
            let gusts =
                near.then(|| gusts(&patch.canopy, from.translated([0.5 * side, 0., 0.5 * side])));
            let mut copies = Vec::with_capacity(patch.ones.len());
            for one in &mut patch.ones {
                let Some(shape) = self.shapes.get(&one.class) else {
                    continue;
                };
                let mut copy = Copy {
                    shape: shape.number,
                    laden: moment.laden,
                    ..one.copy.clone()
                };
                if let Some(gusts) = &gusts {
                    let at = from.translated(one.copy.at.map(f64::from));
                    let wind = |time| shape.wind(seen, &patch.canopy, at, time);
                    let blows = wind(seen.time);
                    let bend =
                        shape.sways(&mut one.swing, (blows, wind), gusts, at, (seen.time, dt));
                    // Limbs are light, and follow each gust at once.
                    let felt = one.swing.map_or(blows, |s| s.feels(blows, gusts));
                    let breeze = flat(felt);
                    copy.bows = shape.sway.power as f32;
                    // Less towards the edge, or whole tiles would jump there.
                    let [x, _, z] = at.relative_to(moment.eye);
                    let fades = if blasted {
                        1.
                    } else {
                        ((1. - x.hypot(z) / sways.max(1.)) / 0.4).clamp(0., 1.) as f32
                    };
                    (copy.bend, copy.breeze) = (bend.map(|v| v * fades), breeze.map(|v| v * fades));
                } else {
                    one.swing = None;
                }
                copies.push(copy);
            }
            let whole = copies.len() == patch.ones.len();
            let plot = Arc::new(Plot::new(from, copies, vec![]));
            patch.still = (!near && whole).then(|| plot.clone());
            plots.push(plot);
        }
        let mut before = std::mem::take(&mut self.loose);
        for piece in seen.pieces.iter().filter(|p| p.sways > 0.) {
            // Both parts of a tree that broke have one top.
            if self.loose.contains_key(&piece.name) {
                continue;
            }
            let Some(shape) = self
                .shapes
                .get(&Class::of(&piece.tree, piece.looks, moment.winter))
            else {
                continue;
            };
            let canopy = self
                .patches
                .get(&piece.name.tile)
                .map_or(Canopy::default(), |p| p.canopy);
            let at = piece.origin.translated(piece.links[0].at.to_array());
            let mut swing = before.remove(&piece.name).flatten();
            let wind = |time| shape.wind(seen, &canopy, at, time);
            shape.sways(
                &mut swing,
                (wind(seen.time), wind),
                &gusts(&canopy, at),
                at,
                (seen.time, dt),
            );
            self.loose.insert(piece.name, swing);
        }
        self.pieces(gpu, seen, moment, &mut plots);
        plots.extend(
            self.bits
                .show(&mut self.crowd, gpu, &seen.flown, seen.ahead, &seen.places),
        );
        if let Some(line) = &seen.line {
            plots.push(self.cable(gpu, line));
        }
        self.crowd.plots = plots;
    }
    /// A rod from one end to the other, or a slack line that hangs through.
    fn cable(&mut self, gpu: &Gpu, line: &Line) -> Arc<Plot> {
        const PARTS: usize = 12;
        let shape = *self.cable.get_or_insert_with(|| rope(&mut self.crowd, gpu));
        let [a, b] = line.ends;
        let way = DVec3::from_array(b.relative_to(a));
        // The way a steel cable of 14 mm, 0.8 kg/m, hangs under its pull.
        let sag = (0.8 * 9.81 * way.length_squared() / (8. * line.pull.max(60.)))
            .min(0.25 * way.length());
        let at = |t: f64| way * t - DVec3::Y * 4. * sag * t * (1. - t);
        let part = |i: usize| {
            let [from, to] = [i, i + 1].map(|k| at(k as f64 / PARTS as f64));
            let long = (to - from).length();
            Copy {
                shape,
                at: from.as_vec3().to_array(),
                turn: DQuat::from_rotation_arc(DVec3::Y, (to - from) / long.max(1e-6))
                    .as_quat()
                    .to_array(),
                size: [1., long as f32],
                ..Copy::default()
            }
        };
        Arc::new(Plot::new(a, (0..PARTS).map(part).collect(), vec![]))
    }

    /// A tree that moved, or what is left of it.
    fn piece(
        &mut self,
        gpu: &Gpu,
        seen: &Seen,
        moment: &Moment,
        piece: &Drawn,
        section: Option<cuts::Section>,
    ) -> Option<Arc<Plot>> {
        let class = Class::of(&piece.tree, piece.looks, moment.winter);
        let shape = *self.shapes.get(&class)?;
        // Along the stem of the shape that all trees of its class share.
        let stretch = class.stretch(&piece.tree);
        let [across, up] = stretch.map(f64::from);
        let mut laid = piece.clone();
        laid.lay(&shape.bow, [across, up]);
        let piece = &laid;
        let (first, last) = (piece.links.first()?, piece.links.last()?);
        let foot = piece.origin.translated(first.at.to_array());
        let joint = |h: &Held| Joint {
            span: h.span.map(|v| v as f32),
            at: (h.at - first.at).as_vec3().to_array(),
            turn: h.turn.as_quat().to_array(),
            keeps: (h.reach.iter().sum::<f64>() / (h.reach.len() as f64 * h.widest.max(1e-3)))
                .min(1.) as f32,
            bow: h.bow.map(|b| [b.x as f32, b.z as f32]),
            branches_only: false,
            reach: h.widest as f32,
            press: h.press.map(|p| p.as_vec3().to_array()),
            // The sides are those of the world as it grew, the shape has a yaw.
            turned: -piece.yaw as f32,
            leaves: h.leaves as f32,
        };
        let mut parts: (Vec<Copy>, Vec<Joint>) = (vec![], piece.links.iter().map(joint).collect());
        let woods = &moment.picture.woods;
        let home = self.patches.get(&piece.name.tile);
        let (sky, canopy) = home.map_or((1., Canopy::default()), |p| (p.sky, p.canopy));
        let mut copy = Copy {
            shape: shape.number,
            size: stretch,
            laden: moment.laden,
            tint: 0.5,
            sky,
            joints: 0..parts.1.len() as u32,
            ..Copy::default()
        };
        // Only a moving palm has these. Two fronds share one extra
        // record, outside the range of the joints that bend the stem.
        if !piece.fronds.is_empty() {
            for joint in &mut parts.1 {
                joint.reach = -(piece.fronds.len().div_ceil(2) as f32);
                joint.keeps = 1.;
            }
            for group in piece.fronds.chunks(2) {
                let mut extra = Joint::default();
                for (i, tip) in group.iter().enumerate() {
                    let v = &mut extra.press[4 * i..];
                    v[0] = tip.bend.as_vec3().to_array();
                    if let Some(release) = tip.release {
                        let offset = release.at - first.at;
                        v[1] = (offset + tip.travel).as_vec3().to_array();
                        let [x, y, z, w] = release.turn.as_quat().to_array();
                        v[2] = [x, y, z];
                        v[3] = [w, (release.ground + offset.dot(release.up)) as f32, 1.];
                        extra.bow[i] = [release.up.x as f32, release.up.z as f32];
                    }
                }
                parts.1.push(extra);
            }
        }
        // Leaves flutter wherever the crown is now.
        let high = (last.put(dvec3(0., last.span[1], 0.)) - first.at)
            .y
            .max(0.3);
        copy.breeze = flat(
            canopy.wind(&seen.air, foot, high.min(shape.middle), seen.time)
                + blast_wind(seen, foot, high.min(shape.middle)),
        );
        if let Some(Some(swing)) = self.loose.get(&piece.name) {
            copy.bend = flat(swing.top(&shape.sway) * piece.sways);
            copy.bows = shape.sway.power as f32;
        }
        if let Some(cut) = section {
            // A rigid stump needs only its rotation. In particular, it
            // needn't take a place among the 96 bodies bent for rays.
            if !cut.branches
                && piece.links.len() == 1
                && first.span[0] == 0.
                && first.lies == 0.
                && copy.bend == [0.; 2]
            {
                copy.turn = first.turn.as_quat().to_array();
                copy.joints = 0..0;
                parts.1.clear();
            }
            parts.0.push(Copy {
                shape: cut.shape,
                ..copy.clone()
            });
            if cut.branches {
                let offset = parts.1.len();
                parts.1.extend_from_within(..);
                for j in &mut parts.1[offset..] {
                    j.branches_only = true;
                }
                copy.joints = (offset as u32)..(offset as u32 + copy.joints.end);
                parts.0.push(copy);
            }
        } else {
            parts.0.push(copy);
        }

        if let Some(kind) = plate_of(seen, piece, moment)
            && let Some(Some(shape)) = self.plates.get(&kind)
        {
            let (copy, joint) = kind.copy(piece, *shape, sky, woods);
            let start = parts.1.len() as u32;
            parts.1.push(joint);
            parts.0.push(Copy {
                joints: start..start + 1,
                ..copy
            });
            let crowd = &mut self.crowd;
            let roots = *self.roots.get_or_insert_with(|| {
                std::array::from_fn(|look| {
                    let (levels, coats) = torn::single(look);
                    crowd.add(gpu, Model::new(&levels, gpu.rays), &coats)
                })
            });
            torn::strands(piece, roots, first.at, moment.eye, woods, &mut parts);
        }
        let (crowd, known) = (&mut self.crowd, &mut self.ends);
        let broken = |end: torn::End| {
            *known.entry(end).or_insert_with(|| {
                let (levels, coats) = end.draw(piece.tree.kind);
                crowd.add(gpu, Model::new(&levels, gpu.rays), &coats)
            })
        };
        torn::ends(piece, &class, first.at, sky, woods, broken, &mut parts);
        let (copies, joints) = parts;
        let plot = Plot::new(foot, copies, joints).on_tree(
            cuts::tree_id(piece.name),
            shape.number,
            piece.span().map(|z| z as f32),
            self.stood.get(&piece.name).map(|&(at, _)| at),
        );
        Some(Arc::new(plot))
    }
}
/// What the plate of a piece looks like, if some of it is out of the ground.
fn plate_of(seen: &Seen, piece: &Drawn, moment: &Moment) -> Option<torn::Kind> {
    let place = seen.places.get(&piece.name)?;
    torn::Kind::of(
        piece,
        place,
        Class::of(&piece.tree, piece.looks, moment.winter),
    )
}
fn blast_wind(seen: &Seen, at: Location, above: f64) -> DVec3 {
    seen.blasts
        .iter()
        .fold(DVec3::ZERO, |sum, b| sum + b.wind(at, above))
}
impl Shape {
    /// The wind in the crown of one that stands.
    fn wind(&self, seen: &Seen, canopy: &Canopy, at: Location, time: Time) -> DVec3 {
        canopy.wind(&seen.air, at, self.middle, time) + blast_wind(seen, at, self.middle)
    }
    /// Lets the top of one that stands go on to a moment, so many seconds after the last
    /// picture, and says where it is. The wind is that of the moment and of any other.
    fn sways(
        &self,
        swing: &mut Option<Swing>,
        (blows, wind): (DVec3, impl Fn(Time) -> DVec3),
        gusts: &Gusts,
        at: Location,
        (now, dt): (Time, Option<f64>),
    ) -> [f32; 2] {
        /// A film may begin in the middle of a storm. In its first picture all have swung
        /// for so many steps of half a second. Trees that come later begin with the lean
        /// of the moment and swing within a few seconds, since a past for a whole wood
        /// would take 60 ms.
        const BEFORE: i32 = 20;
        let steps = if dt.is_none() { BEFORE } else { 0 };
        let swing = swing.get_or_insert_with(|| {
            let past = |step: i32| wind(now.after(-0.5 * f64::from(step)));
            let mut swing = Swing::new(&self.sway, past(steps), at.phase());
            (0..steps)
                .rev()
                .for_each(|step| swing.go_on(&self.sway, past(step), &Gusts::NONE, 0.5));
            swing
        });
        swing.go_on(&self.sway, blows, gusts, dt.unwrap_or(0.));
        flat(swing.top(&self.sway))
    }
}

/// Along X and Z.
fn flat(v: DVec3) -> [f32; 2] {
    [v.x as f32, v.z as f32]
}
/// Convert a near [`Patch`] leaving the near ring directly into a compact [`StandTile`].
fn stand_from_patch(patch: &Patch) -> StandTile {
    let side = SIDE as f64 * CELL;
    let sky = (patch.sky.clamp(0., 1.) * f32::from(u8::MAX)).round() as u8;
    let trees = patch
        .ones
        .iter()
        .map(|one| {
            let quant =
                |v: f32| ((f64::from(v) / side).clamp(0., 1.) * f64::from(u16::MAX)).round() as u16;
            let own = one.class.tree();
            let height = own.height * f64::from(one.copy.size[1]);
            let dbh = own.dbh * f64::from(one.copy.size[0]);
            let [qx, qy, qz, qw] = one.copy.turn;
            let q = DQuat::from_xyzw(f64::from(qx), f64::from(qy), f64::from(qz), f64::from(qw));
            let fwd = q * DVec3::Z;
            let yaw = fwd.x.atan2(fwd.z).rem_euclid(std::f64::consts::TAU);
            let mut tree = oxel_plants::Tree::new(own.kind, dbh, height);
            tree.open = own.open;
            tree.dead = own.dead;
            let species = oxel_plants::stand::SPECIES
                .iter()
                .position(|s| s.name == tree.kind.name)
                .unwrap_or(0) as u8;
            let open = u8::from(tree.open > 0.5) << 7;
            let look = (one.class.looks() as u8) & 7;
            let dead = if tree.dead <= 0. {
                0
            } else {
                (1..oxel_plants::stand::DEAD_STAGES.len())
                    .min_by(|&a, &b| {
                        (f64::from(oxel_plants::stand::DEAD_STAGES[a]) - tree.dead)
                            .abs()
                            .total_cmp(
                                &(f64::from(oxel_plants::stand::DEAD_STAGES[b]) - tree.dead).abs(),
                            )
                    })
                    .unwrap_or(1) as u8
            };
            let leaves = if tree.dead > 0. { 0 } else { 15 << 4 };
            StandTree {
                x: quant(one.copy.at[0]),
                z: quant(one.copy.at[2]),
                ground_y: one.copy.at[1],
                height_cm: (height * 100.).round().clamp(1., f64::from(u16::MAX)) as u16,
                dbh_tenth_mm: (dbh * 1e4).round().clamp(1., f64::from(u16::MAX)) as u16,
                kind_bits: (species & 15) | (look << 4) | open,
                state_bits: (State::Standing as u8) | (dead << 2) | leaves,
                yaw: (yaw / std::f64::consts::TAU * f64::from(u8::MAX)).round() as u8,
                tint: (one.copy.tint.clamp(0., 1.) * f32::from(u8::MAX)).round() as u8,
            }
        })
        .collect();
    StandTile { sky, trees }
}

/// One metre of cable.
fn rope(crowd: &mut Crowd, gpu: &Gpu) -> usize {
    const SIDES: u32 = 6;
    let coat = crowd.coat(&Coat {
        colours: [[0.32, 0.33, 0.34]; 2],
        turns: None,
        rough: 0.4,
        sheet: None,
        skin: None,
    });
    let corner = |k: u32, y: f32| {
        let (s, c) = (k as f32 / SIDES as f32 * std::f32::consts::TAU).sin_cos();
        let normal = [c, 0., s];
        Corner {
            position: [0.014 * c, y, 0.014 * s],
            normal,
            coat,
            ..Corner::default()
        }
    };
    let corners = (0..2 * SIDES)
        .map(|i| corner(i % SIDES, (i / SIDES) as f32))
        .collect();
    let face = |k: u32| {
        let next = (k + 1) % SIDES;
        [k, k + SIDES, next, next, k + SIDES, next + SIDES]
    };
    let indices = (0..SIDES).flat_map(face).collect();
    crowd.shape(
        gpu,
        &[Level {
            corners,
            indices,
            until: f32::INFINITY,
            whole: f32::INFINITY,
            least: 1.,
        }],
    )
}

#[cfg(test)]
mod tests {
    mod sections;
    use super::*;
    use oxel_ground::{Column, Domain};
    use oxel_plants::{
        Tree,
        floor::Site,
        grove::{Cover, Layer},
        species::*,
    };
    use std::{
        thread::sleep,
        time::{Duration, Instant},
    };

    fn cover(at: Location) -> Option<Cover> {
        let [x, _, z] = at.relative_to(Location::ZERO);
        if x.hypot(z) > 620. {
            return None;
        }
        Some(Cover::of([
            Layer::new(
                vec![(&SPRUCE, 0.45), (&PINE, 0.3), (&BIRCH, 0.25)],
                380.,
                65.,
            ),
            Layer::new(vec![(&BIRCH, 0.5), (&HAZEL, 0.3), (&OAK, 0.2)], 180., 22.),
        ]))
    }
    fn single() -> Vec<(Tree, Location, f64)> {
        vec![(Tree::aged(&BIRCH, 40.), Location::new(10., 0., 10.), 0.)]
    }
    fn flat(_: Location) -> f64 {
        0.
    }
    fn site(_: Location) -> Site {
        Site::of(&Column::default(), 7.)
    }
    const MIXED: Plan = Plan {
        cover: Some(cover),
        holds: None,
        single: Some(single),
        ground: flat,
        far: None,
        site,
    };
    fn lake() -> &'static Plan {
        &MIXED
    }
    /// Its wood in a world where nothing has happened.
    fn empty() -> Seen {
        let world = Domain::new_empty(|_: [f64; 2]| Column::default());
        Seen {
            plan: lake(),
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
        }
    }
    /// A world without anything, and the wood of the lake in it.
    fn alone() -> (Gpu, Seen, Moment) {
        let gpu = Gpu::new(&wgpu::Instance::default(), None)
            .expect("a graphics driver, which may be Mesa's lavapipe");
        let seen = empty();
        let moment = Moment {
            epoch: 0,
            winter: false,
            laden: 0.,
            eye: Location::default(),
            wait: false,
            picture: Picture::default(),
        };
        (gpu, seen, moment)
    }
    /// Goes on from frame to frame until one says so. None takes more than its share.
    fn until(grown: &mut Grown, mut frame: impl FnMut(&mut Grown) -> bool) {
        let most = |g: &Grown| g.shapes.values().filter(|s| s.most).count();
        let mut moved = (Instant::now(), 0);
        loop {
            let had = most(grown);
            let done = frame(grown);
            // One that took all that came stood still for 0.8 s.
            assert!(most(grown) - had <= READY);
            if done {
                return;
            }
            // A busy machine lends its hands late, so only a wood that stands still has failed.
            let come = grown.shapes.len() + most(grown) + grown.patches.len();
            if come != moved.1 {
                moved = (Instant::now(), come);
            }
            assert!(
                moved.0.elapsed() < Duration::from_secs(120),
                "{had} came, and no more"
            );
            sleep(Duration::from_millis(5));
        }
    }
    /// Trees in the picture, and those of them with most of their levels.
    fn trees(grown: &Grown) -> [usize; 2] {
        let ones = || grown.patches.values().flat_map(|p| &p.ones);
        let shapes = || ones().filter_map(|one| grown.shapes.get(&one.class));
        [shapes().count(), shapes().filter(|s| s.most).count()]
    }
    fn ahead(seen: &Seen, moment: &Moment, nursery: &Nursery) -> Ahead {
        let far = moment.picture.woods.far;
        Ahead::new(seen, moment.winter, moment.eye, far, nursery)
    }
    #[test]
    fn the_first_picture_comes_first() {
        let class = |n: u32| Class::of(&lake().single_trees()[0].0, n, false);
        let table = Table {
            open: Mutex::default(),
            turn: Condvar::new(),
            nursery: Nursery::default(),
            sketches: true,
        };
        let mut open = table.open();
        let all = |open: &mut Open| {
            let jobs = std::iter::from_fn(|| open.next());
            let jobs = jobs.map(|(job, later)| match job {
                Job::Class(class, levels) => (Some((class, levels)), later),
                _ => (None, later),
            });
            jobs.collect::<Vec<_>>()
        };
        let shape = |n, levels, later| (Some((class(n), levels)), later);
        // The card has the first one, and nobody makes another one twice.
        table.nursery.drawn().insert(class(0));
        open.tiles.push_back(([0, 0], true, true));
        open.finest.push_back(class(0));
        for (n, close) in [(0, true), (1, false), (2, true), (2, false)] {
            table.ask(&mut open, class(n), close);
        }
        open.later(class(3), Levels::Middle);
        let jobs = [
            shape(1, Levels::Afar, false),
            shape(2, Levels::Afar, false),
            (None, false),
            shape(0, Levels::Finest, true),
            shape(3, Levels::Middle, true),
        ];
        assert_eq!(all(&mut open), jobs);
        assert!(!open.asked[&class(1)] && open.asked[&class(2)]);
        // A tile that is farther away asked first, and one that is close needs it now.
        open.asked.insert(class(4), false);
        open.later(class(4), Levels::Middle);
        table.ask(&mut open, class(4), true);
        assert_eq!(all(&mut open), [shape(4, Levels::Middle, false)]);
        // No more hands for later pictures than a game can spare. Two are at work.
        (5..30).for_each(|n| open.later(class(n), Levels::Middle));
        assert_eq!(all(&mut open).len(), HANDS - 2);
    }
    #[test]
    fn a_wood_grows_frame_by_frame() {
        let (gpu, seen, moment) = alone();
        until(&mut Grown::default(), |g| {
            g.show(&gpu, &seen, &moment);
            trees(g)[1] > 5000
        });
    }
    /// The far shore of the lake was bare for seconds.
    #[test]
    fn a_wood_that_was_begun_before_stands_in_the_first_picture() {
        let (gpu, seen, mut moment) = alone();
        let mut grown = Grown::default();
        moment.wait = true;
        grown.show(&gpu, &seen, &moment);
        let all = trees(&grown)[1];
        assert!(trees(&grown)[0] == all && all > 5000);

        (grown, moment.wait) = (Grown::default(), false);
        let nursery = Nursery::default();
        grown.share(nursery.clone());
        nursery.opens(gpu.rays);
        grown.sow(&gpu, Some(ahead(&seen, &moment, &nursery)));
        // Frames of the old world take a share each, and the first of the new one the rest.
        until(&mut grown, |g| {
            assert!(g.patches.is_empty());
            g.tend(&gpu)
        });
        grown.show(&gpu, &seen, &moment);
        assert!(grown.dressed && trees(&grown)[0] == all);
        let far = reach(moment.picture.woods.far);
        for (tile, ..) in around(tile_of(moment.eye), far).filter(|t| t.2) {
            let ones = &grown.patches[&tile].ones;
            assert!(ones.iter().all(|one| grown.shapes[&one.class].most));
        }
        // The rest of their shapes comes later, and only once.
        until(&mut grown, |g| {
            g.show(&gpu, &seen, &moment);
            trees(g) == [all; 2]
        });
        let shapes = grown.shapes.len();
        moment.epoch = 1;
        grown.clear();
        grown.sow(&gpu, Some(ahead(&seen, &moment, &nursery)));
        until(&mut grown, |g| g.tend(&gpu));
        grown.show(&gpu, &seen, &moment);
        assert_eq!((trees(&grown), grown.shapes.len()), ([all; 2], shapes));
    }
    /// On a machine that is busy with other things the first picture came seconds late.
    #[test]
    fn nobody_waits_for_a_wood_for_ever() {
        let (gpu, mut seen, moment) = alone();
        let mut grown = Grown::default();
        let nursery = Nursery::default();
        grown.share(nursery.clone());
        // No shape gets done, for nobody has said that there is a card.
        grown.sow(&gpu, Some(ahead(&seen, &moment, &nursery)));
        let begun = Instant::now();
        grown.stand(&gpu, begun + Duration::from_millis(50));
        assert!(begun.elapsed() < Duration::from_secs(5) && !grown.tend(&gpu));
        // Somebody turns how much grows. The new world has another wood then.
        seen.lush.trees = 0.5;
        grown.show(&gpu, &seen, &moment);
        assert!(grown.next.is_some());
        // The one that nobody shows is done some time, and those who grow now come too.
        until(&mut grown, |g| {
            g.show(&gpu, &seen, &moment);
            trees(g)[1] > 1000
        });
        until(&mut grown, |g| g.tend(&gpu));
    }
    /// Whoever starts over had to wait again for every tree of the wood.
    #[test]
    fn the_same_wood_stays_when_the_world_starts_over() {
        let (gpu, mut seen, mut moment) = alone();
        moment.wait = true;
        let mut grown = Grown::default();
        // One tile that somebody has touched.
        let touched = tile_of(moment.eye);
        seen.known = Arc::new([(touched, (1, Arc::default()))].into());
        grown.show(&gpu, &seen, &moment);
        let trees = |g: &Grown| {
            let all = g.patches.iter().filter(|p| *p.0 != touched);
            all.map(|(tile, p)| (*tile, p.ones.len()))
                .collect::<Vec<_>>()
        };
        let (before, shapes) = (trees(&grown), grown.shapes.len());
        assert!(before.iter().map(|t| t.1).sum::<usize>() > 1000);
        (moment.epoch, moment.wait, seen.known) = (1, false, Arc::default());
        grown.show(&gpu, &seen, &moment);
        assert_eq!((trees(&grown), grown.shapes.len()), (before, shapes));
        // That one is as new too, once a hand has been there.
        moment.wait = true;
        grown.show(&gpu, &seen, &moment);
        assert_eq!(grown.patches[&touched].count, 0);
        // Another season is another wood.
        (moment.epoch, moment.winter, moment.wait) = (2, true, false);
        grown.show(&gpu, &seen, &moment);
        assert!(trees(&grown).iter().map(|t| t.1).sum::<usize>() < 1000);
    }
    /// Trees beyond 1,100 m come from the same rule and drop immediately when felled.
    #[test]
    fn distant_wood_reaches_three_kilometres_and_reflects_felled_trees() {
        fn wide_cover(at: Location) -> Option<Cover> {
            let [x, _, z] = at.relative_to(Location::ZERO);
            let r = x.hypot(z);
            // One near grove and one distant hillside ring around 1,800..2,200 m.
            if r < 180. || (1800. ..2200.).contains(&r) {
                Some(Cover::of([Layer::new(
                    vec![(&SPRUCE, 0.6), (&PINE, 0.4)],
                    220.,
                    60.,
                )]))
            } else {
                None
            }
        }
        const WIDE: Plan = Plan {
            cover: Some(wide_cover),
            holds: None,
            single: Some(single),
            ground: flat,
            far: None,
            site,
        };
        let (gpu, mut seen, mut moment) = alone();
        seen.plan = &WIDE;
        moment.wait = true;
        moment.picture.woods.far = 1100.;
        moment.picture.woods.horizon = 3000.;
        let mut grown = Grown::default();
        grown.show(&gpu, &seen, &moment);
        assert!(
            grown.crowd.has_far() && grown.far_tiles.len() > 20,
            "expected distant tiles past 1,100 m, got {}",
            grown.far_tiles.len()
        );
        // Every distant tile is strictly outside the near ring (no double-drawn tiles).
        let (&sample_tile, sample_entry) = grown
            .far_tiles
            .iter()
            .next()
            .expect("at least one distant tile");
        assert!(!grown.patches.contains_key(&sample_tile));
        let orig_stand = sample_entry.tile.clone();
        assert!(sample_entry.uploaded && !orig_stand.trees.is_empty());
        // Fell every tree in that distant tile: seen.known removes it from 2 km away too,
        // keeping an empty tombstone so a late worker job cannot resurrect felled trees.
        seen.known = Arc::new([(sample_tile, (1, Arc::default()))].into());
        grown.show(&gpu, &seen, &moment);
        assert!(
            grown
                .far_tiles
                .get(&sample_tile)
                .is_some_and(|e| e.tile.trees.is_empty() && e.count == 1 && e.uploaded),
            "felled distant tile should hold an empty tombstone"
        );
        grown.take(&gpu, Done::FarTile(sample_tile, orig_stand));
        assert!(
            grown.far_tiles[&sample_tile].tile.trees.is_empty(),
            "stale Done::FarTile must not resurrect a felled distant tile"
        );
    }
}
