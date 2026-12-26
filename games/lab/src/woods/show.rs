//! Puts trees into the picture. Those that stand come from the same rule as in
//! the world, worked out beside the frames, so far ones cost the world
//! nothing. Those that moved come from the world piece by piece.
use super::{
    Line, Plan, Seen,
    class::{Class, Drawing, corners, pictures},
};
use oxel_ground::{CELL, Location, systems::Time};
use oxel_ground_render::{
    Crowd, Gpu, Picture,
    crowd::{Coat, Copy, Corner, Joint, Level, Model, Pictures, Plot},
};
use oxel_plants::{
    forest::{Canopy, Drawn, Edge, Held, looks},
    grove::{Lush, Name, SIDE, Stem, Tile, corner, tile_of},
    math::{DQuat, DVec3, dvec3},
    shape::{Detail, Part, plate, sawn, wound},
    sway::{Gusts, Sway, Swing},
};
use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    f64::consts::PI,
    sync::{Arc, Condvar, Mutex, mpsc},
    thread::JoinHandle,
};

/// From how near on trees need their finest shapes, m, unless somebody wants them finer. Those
/// begin to show at half of that, on the finest screen.
const FINE: f64 = 100.;
/// Within this distance tiles are whole, m. Those beyond lack trees lower than so much, m,
/// which are as small there as a grass blade at one's feet.
const WHOLE: f64 = 330.;
const LOW: f64 = 3.5;
const HANDS: usize = 4;
/// So many tiles and shapes at most wait for a frame, and it takes no more shapes. The hands
/// are faster than a frame. All shapes of a wood at once are most of a gigabyte, which stays
/// with their threads, and a frame that takes one after another as they come never ends.
const READY: usize = 8;
/// The plate that all others are stretched from, m.
const PLATE: [f64; 2] = [1., 0.5];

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
enum Job {
    Pictures,
    /// With the low trees or without them.
    Tile(Tile, bool),
    /// Its shape, or the finest level of that.
    Class(Class, bool),
}
enum Done {
    Pictures(Box<Pictures>),
    Tile(Tile, Patch),
    Class(Class, bool, Box<Made>),
}
struct Made {
    model: Model,
    coats: Vec<Coat>,
    sway: Sway,
    middle: f64,
}
/// What the hands still have to do. Pictures go first and then shapes: the nearest tiles asked
/// for them, and their trees do not show before. Then come the finest levels.
#[derive(Default)]
struct Open {
    pictures: bool,
    shapes: VecDeque<Class>,
    finest: VecDeque<Class>,
    tiles: VecDeque<(Tile, bool)>,
    over: bool,
}
impl Open {
    fn next(&mut self) -> Option<Job> {
        if std::mem::take(&mut self.pictures) {
            return Some(Job::Pictures);
        }
        let shape = self.shapes.pop_front().map(|c| Job::Class(c, false));
        shape
            .or_else(|| self.finest.pop_front().map(|c| Job::Class(c, true)))
            .or_else(|| self.tiles.pop_front().map(|(t, whole)| Job::Tile(t, whole)))
    }
}
/// Threads that work out tiles and shapes beside the frames.
struct Hands {
    open: Arc<(Mutex<Open>, Condvar)>,
    done: mpsc::Receiver<Done>,
    waiting: usize,
    threads: Vec<JoinHandle<()>>,
}
impl Hands {
    fn new(gpu: &Gpu, seen: &Seen, winter: bool) -> Self {
        let (plan, lush) = (seen.plan, seen.lush);
        let open = Arc::<(Mutex<Open>, Condvar)>::default();
        let (finished, done) = mpsc::sync_channel(READY);
        let hand = |_| {
            let (open, finished, gpu) = (open.clone(), finished.clone(), gpu.clone());
            std::thread::spawn(move || {
                let grove = plan.grove(lush);
                loop {
                    let (jobs, asked) = &*open;
                    let idle = |o: &mut Open| {
                        let some = !o.shapes.is_empty() || !o.finest.is_empty();
                        !o.over && !o.pictures && !some && o.tiles.is_empty()
                    };
                    let mut jobs = asked
                        .wait_while(jobs.lock().expect("no other hand has failed"), idle)
                        .expect("nor now");
                    let job = if jobs.over { None } else { jobs.next() };
                    drop(jobs);
                    let out = match job {
                        None => return,
                        Some(Job::Pictures) => {
                            let pictures = pictures(&gpu);
                            let pictures = pictures.expect("the embedded pictures are whole");
                            Done::Pictures(Box::new(pictures))
                        }
                        Some(Job::Tile(tile, whole)) => {
                            let stems = if whole {
                                grove.stand(tile)
                            } else {
                                grove.stand_far(tile, LOW)
                            };
                            let rough = if whole { None } else { plan.far };
                            let ground = rough.unwrap_or(plan.ground);
                            let patch = patch(ground, tile, 0, &stems, winter);
                            Done::Tile(tile, Patch { whole, ..patch })
                        }
                        Some(Job::Class(class, finest)) => {
                            let Drawing {
                                levels,
                                coats,
                                sway,
                                middle,
                            } = class.draw(finest);
                            Done::Class(
                                class,
                                finest,
                                Box::new(Made {
                                    model: Model::new(&levels, gpu.rays),
                                    coats,
                                    sway,
                                    middle,
                                }),
                            )
                        }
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
    fn ask(&mut self, job: Job) {
        let (jobs, asked) = &*self.open;
        let mut jobs = jobs.lock().expect("no hand has failed");
        match job {
            Job::Tile(tile, whole) => jobs.tiles.push_back((tile, whole)),
            Job::Class(class, false) => jobs.shapes.push_back(class),
            Job::Class(class, true) => jobs.finest.push_back(class),
            Job::Pictures => jobs.pictures = true,
        }
        asked.notify_one();
        self.waiting += 1;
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
        // Nobody takes what they have finished, so none waits for that. One that still sent
        // pictures to the graphics card as the game ended would take the driver down.
        self.done = mpsc::channel().1;
        for thread in self.threads.drain(..) {
            // One that has failed said so by itself.
            let _ = thread.join();
        }
    }
}
/// How many tiles away trees show that do so for so many metres.
fn reach(far: f64) -> i128 {
    (far / (SIDE as f64 * CELL)) as i128
}
fn within([x, z]: [i128; 2], reach: i128) -> bool {
    x * x + z * z <= reach * reach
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
            turn: DQuat::from_rotation_y(stem.yaw).as_quat().to_array(),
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

#[derive(Clone, Copy)]
struct Shape {
    number: usize,
    finest: bool,
    sway: Sway,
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
    /// The tile of the eye and how many tiles away trees show, when somebody last looked for
    /// missing ones.
    around: Option<(Tile, i128)>,
    /// Tops of those that are bodies, and show the sway of a stem as well.
    loose: BTreeMap<Name, Option<Swing>>,
    /// When and how far around the eye trees swayed in the last frame, m.
    last: Option<(Time, f64)>,
    shapes: HashMap<Class, Shape>,
    asked: HashSet<Class>,
    /// Those whose finest level is there or on its way.
    finest: HashSet<Class>,
    plate: Option<usize>,
    wounds: [Option<usize>; 2],
    cable: Option<usize>,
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
    /// Forget everything, for a map without trees.
    pub fn clear(&mut self) {
        self.crowd.plots.clear();
        self.patches.clear();
        self.loose.clear();
        (self.around, self.last) = (None, None);
        (self.hands, self.now) = (None, None);
    }
    /// The same wood in a new world, where nobody has touched it. What grew by the rule
    /// alone and the hands that go on with it stay.
    fn regrow(&mut self, eye: Location, far: f64) {
        let here = tile_of(eye);
        // As far as a new wood would reach, so that both give the same picture.
        self.patches
            .retain(|t, p| p.count == 0 && within([t[0] - here[0], t[1] - here[1]], reach(far)));
        let all = self.patches.values_mut().flat_map(|p| &mut p.ones);
        all.for_each(|one| one.swing = None);
        self.loose.clear();
        (self.around, self.last) = (None, None);
    }
    /// What the next frame shows.
    pub fn show(&mut self, gpu: &Gpu, seen: &Seen, moment: &Moment) {
        let now = Some((moment.epoch, moment.winter, seen.lush));
        if self.now != now {
            let same = self.plan.is_some_and(|plan| std::ptr::eq(plan, seen.plan))
                && self
                    .now
                    .is_some_and(|n| (n.1, n.2) == (moment.winter, seen.lush));
            if same {
                self.regrow(moment.eye, moment.picture.woods.far);
            } else {
                self.clear();
                // Those that were asked for may be lost with the hands that made them.
                self.asked.retain(|c| self.shapes.contains_key(c));
                let done = |c: &Class| self.shapes.get(c).is_some_and(|s| s.finest);
                self.finest.retain(done);
            }
            (self.now, self.plan) = (now, Some(seen.plan));
        }
        let mut hands = self.hands.take().unwrap_or_else(|| {
            let mut hands = Hands::new(gpu, seen, moment.winter);
            if !self.dressed {
                hands.ask(Job::Pictures);
            }
            hands
        });
        self.ask_tiles(&mut hands, seen, moment.eye, moment.picture.woods.far);
        loop {
            let mut room = if moment.wait { usize::MAX } else { READY };
            while room > 0
                && let Ok(done) = if moment.wait && hands.waiting > 0 {
                    hands
                        .done
                        .recv()
                        .map_err(|_| mpsc::TryRecvError::Disconnected)
                } else {
                    hands.done.try_recv()
                }
            {
                hands.waiting -= 1;
                room -= usize::from(matches!(done, Done::Class(..)));
                // One of them has as many triangles as all of the others.
                if matches!(done, Done::Class(_, true, _)) && !moment.wait {
                    room = 0;
                }
                self.take(gpu, &mut hands, done);
            }
            for piece in &*seen.pieces {
                self.ask_class(
                    &mut hands,
                    Class::of(&piece.tree, piece.looks, moment.winter),
                );
            }
            self.ask_finest(&mut hands, seen, moment);
            if !moment.wait || hands.waiting == 0 {
                break;
            }
        }
        self.hands = Some(hands);
        self.place(gpu, seen, moment);
    }
    fn ask_class(&mut self, hands: &mut Hands, class: Class) {
        if self.asked.insert(class) {
            hands.ask(Job::Class(class, false));
        }
    }
    /// The finest levels of what stands or lies near the eye.
    fn ask_finest(&mut self, hands: &mut Hands, seen: &Seen, moment: &Moment) {
        let (shapes, finest) = (&self.shapes, &mut self.finest);
        let mut ask = |class: Class| {
            if shapes.contains_key(&class) && finest.insert(class) {
                hands.ask(Job::Class(class, true));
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
    fn ask_tiles(&mut self, hands: &mut Hands, seen: &Seen, eye: Location, far: f64) {
        let here = tile_of(eye);
        let [reach, all] = [far, WHOLE].map(reach);
        let around = Some((here, reach));
        let moved = std::mem::replace(&mut self.around, around) != around;
        if moved {
            self.patches
                .retain(|t, _| (0..2).all(|k| (t[k] - here[k]).abs() <= reach + 2));
        }
        for (tile, (count, stems)) in &*seen.known {
            let near = (0..2).all(|k| (tile[k] - here[k]).abs() <= reach);
            if near && self.patches.get(tile).is_none_or(|p| p.count != *count) {
                // At once: a tree that starts to move must not stand there twice.
                let patch = patch(
                    seen.plan.ground,
                    *tile,
                    *count,
                    stems,
                    self.now.is_some_and(|n| n.1),
                );
                patch
                    .ones
                    .iter()
                    .for_each(|one| self.ask_class(hands, one.class));
                self.settle(*tile, patch);
            }
        }
        if !moved {
            return;
        }
        let mut missing: Vec<(i128, Tile)> = vec![];
        for z in -reach..=reach {
            for x in -reach..=reach {
                let tile = [here[0] + x, here[1] + z];
                let lacks = |p: &Patch| !p.whole && within([x, z], all);
                if within([x, z], reach) && self.patches.get(&tile).is_none_or(lacks) {
                    missing.push((x * x + z * z, tile));
                }
            }
        }
        missing.sort_unstable();
        for (far, tile) in missing {
            let whole = far <= all * all;
            // Holds the place until it is there. One that was seen from afar stays until then.
            let held = self.patches.entry(tile).or_insert(Patch {
                count: 0,
                whole,
                ones: vec![],
                canopy: Canopy::default(),
                sky: 1.,
                still: None,
            });
            held.whole = whole;
            hands.ask(Job::Tile(tile, whole));
        }
    }
    /// Puts a tile in the place of what it was before. Whoever stands on both goes on
    /// to sway, and so does whoever became a body or stands again.
    fn settle(&mut self, tile: Tile, mut patch: Patch) {
        let old = self.patches.remove(&tile).into_iter().flat_map(|p| p.ones);
        let mut swings: BTreeMap<Name, Option<Swing>> =
            old.map(|one| (one.name, one.swing)).collect();
        for one in &mut patch.ones {
            one.swing = swings
                .remove(&one.name)
                .or_else(|| self.loose.remove(&one.name))
                .flatten();
        }
        self.loose.append(&mut swings);
        self.patches.insert(tile, patch);
    }
    fn take(&mut self, gpu: &Gpu, hands: &mut Hands, done: Done) {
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
                    patch
                        .ones
                        .iter()
                        .for_each(|one| self.ask_class(hands, one.class));
                    self.settle(tile, patch);
                }
            }
            Done::Class(class, finest, made) => {
                let Made {
                    model,
                    coats,
                    sway,
                    middle,
                } = *made;
                if finest {
                    let shape = self.shapes.get_mut(&class);
                    let shape = shape.expect("the finest level is asked for after the others");
                    self.crowd.refine(gpu, shape.number, model, &coats);
                    shape.finest = true;
                    return;
                }
                self.shapes.insert(
                    class,
                    Shape {
                        number: self.crowd.add(gpu, model, &coats),
                        finest: false,
                        sway,
                        middle,
                    },
                );
            }
        }
    }

    fn place(&mut self, gpu: &Gpu, seen: &Seen, moment: &Moment) {
        let side = SIDE as f64 * CELL;
        let mut plots = vec![];
        // In a light wind nobody sees trees sway from far away. The circle grows no
        // faster than anybody could see.
        let blows = DVec3::from_array(seen.air.at(moment.eye, 10., seen.time).wind).length();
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
            let [x, _, z] = moment
                .eye
                .relative_to(from.translated([0.5 * side, 0., 0.5 * side]));
            let near = x.abs().max(z.abs()) < sways + 0.5 * side;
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
                    let fades = ((1. - x.hypot(z) / sways) / 0.4).clamp(0., 1.) as f32;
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
        for piece in &*seen.pieces {
            plots.extend(self.piece(gpu, seen, moment, piece));
        }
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
    ) -> Option<Arc<Plot>> {
        let class = Class::of(&piece.tree, piece.looks, moment.winter);
        let (first, last) = (piece.links.first()?, piece.links.last()?);
        let shape = *self.shapes.get(&class)?;
        let foot = piece.origin.translated(first.at.to_array());
        let joint = |h: &Held| Joint {
            span: h.span.map(|v| v as f32),
            at: (h.at - first.at).as_vec3().to_array(),
            turn: h.turn.as_quat().to_array(),
            keeps: (h.reach.iter().sum::<f64>() / (h.reach.len() as f64 * h.widest.max(1e-3)))
                .min(1.) as f32,
            bow: h.bow.map(|b| [b.x as f32, b.z as f32]),
        };
        let mut joints: Vec<Joint> = piece.links.iter().map(joint).collect();
        let home = self.patches.get(&piece.name.tile);
        let (sky, canopy) = home.map_or((1., Canopy::default()), |p| (p.sky, p.canopy));
        let mut copy = Copy {
            shape: shape.number,
            size: class.stretch(&piece.tree),
            laden: moment.laden,
            tint: 0.5,
            sky,
            joints: 0..joints.len() as u32,
            ..Copy::default()
        };
        // Leaves flutter wherever the crown is now.
        let high = (last.put(dvec3(0., last.span[1], 0.)) - first.at)
            .y
            .max(0.3);
        copy.breeze = flat(canopy.wind(&seen.air, foot, high.min(shape.middle), seen.time));
        if let Some(Some(swing)) = self.loose.get(&piece.name) {
            copy.bend = flat(swing.top(&shape.sway) * piece.sways);
            copy.bows = shape.sway.power as f32;
        }
        let mut copies = vec![copy];

        let whole = |shape, scale: f64, up: f64| Copy {
            shape,
            size: [scale as f32, up as f32],
            sky,
            laden: 1.,
            ..Copy::default()
        };
        let mut add = |copy: Copy, at: DVec3, turn: DQuat| {
            let start = joints.len() as u32;
            joints.push(Joint {
                span: [0., 1.],
                at: [0.; 3],
                turn: turn.as_quat().to_array(),
                keeps: 1.,
                bow: [[0.; 2]; 2],
            });
            copies.push(Copy {
                at: (at - first.at).as_vec3().to_array(),
                joints: start..start + 1,
                ..copy
            });
        };
        if let Some([radius, depth, kept]) = piece.plate {
            // It comes up out of the ground as it leans over.
            let tilt = (first.turn * DVec3::Y).y.clamp(-1., 1.).acos();
            let sunk = 0.25 * depth * (1. - ((tilt - 0.03) / 0.12).clamp(0., 1.));
            let shape = *self
                .plate
                .get_or_insert_with(|| plates(&mut self.crowd, gpu));
            let copy = Copy {
                laden: (0.3 + 0.7 * kept) as f32,
                ..whole(shape, radius / PLATE[0], depth / PLATE[1])
            };
            add(copy, first.at - sunk * DVec3::Y, first.turn);
        }
        let ends = [
            (
                first.at,
                first.turn * DQuat::from_rotation_x(PI),
                first.span[0],
            ),
            (
                last.put(dvec3(0., last.span[1], 0.)),
                last.turn,
                last.span[1],
            ),
        ];
        for (edge, (at, turn, height)) in piece.ends.into_iter().zip(ends) {
            let (slot, face): (_, fn(f64) -> Part) = match edge {
                Edge::Grown => continue,
                Edge::Torn => (0, |thick| wound(thick, 5)),
                Edge::Sawn => (1, sawn),
            };
            let shape = *self.wounds[slot].get_or_insert_with(|| {
                solid(&mut self.crowd, gpu, vec![(vec![face(1.)], f32::INFINITY)])
            });
            let thick = piece.tree.diameter(height);
            add(whole(shape, thick, thick), at, turn);
        }
        Some(Arc::new(Plot::new(foot, copies, joints)))
    }
}
impl Shape {
    /// The wind in the crown of one that stands.
    fn wind(&self, seen: &Seen, canopy: &Canopy, at: Location, time: Time) -> DVec3 {
        canopy.wind(&seen.air, at, self.middle, time)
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

/// Uploads shapes that keep all of their triangles.
fn solid(crowd: &mut Crowd, gpu: &Gpu, levels: Vec<(Vec<Part>, f32)>) -> usize {
    let mut coats = vec![];
    let mut levels: Vec<Level> = levels
        .into_iter()
        .map(|(parts, until)| {
            let (corners, indices) = corners(&parts, &mut coats, false);
            Level {
                corners,
                indices,
                until,
                whole: f32::INFINITY,
                least: 1.,
            }
        })
        .collect();
    let numbers: Vec<u8> = coats.iter().map(|c| crowd.coat(c)).collect();
    levels
        .iter_mut()
        .flat_map(|l| &mut l.corners)
        .for_each(|c| c.coat = numbers[usize::from(c.coat)]);
    crowd.shape(gpu, &levels)
}
fn plates(crowd: &mut Crowd, gpu: &Gpu) -> usize {
    let level = |detail, until| (plate(PLATE[0], PLATE[1], 3, detail), until);
    solid(
        crowd,
        gpu,
        vec![
            level(Detail::Near, 0.012),
            level(Detail::Middle, 0.05),
            level(Detail::Far, f32::INFINITY),
        ],
    )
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
    use super::*;
    use crate::maps;
    use oxel_ground::{Column, Domain};
    use std::{
        thread::sleep,
        time::{Duration, Instant},
    };

    fn lake() -> &'static Plan {
        maps::find("lake").unwrap().woods.unwrap()
    }
    #[test]
    fn shapes_are_made_before_farther_tiles() {
        let class = Class::of(&(lake().single)()[0].0, 0, false);
        let mut open = Open {
            tiles: [([0, 0], true), ([0, 1], false)].into(),
            ..Open::default()
        };
        assert!(matches!(open.next(), Some(Job::Tile([0, 0], true))));
        open.finest.push_back(class);
        open.shapes.push_back(class);
        assert!(matches!(open.next(), Some(Job::Class(_, false))));
        assert!(matches!(open.next(), Some(Job::Class(_, true))));
        assert!(matches!(open.next(), Some(Job::Tile([0, 1], false))) && open.next().is_none());
    }
    /// Shapes take room on the graphics card and time before a wood is whole. There were 692 of
    /// them once, most of a gigabyte.
    #[test]
    fn a_whole_wood_shares_few_shapes() {
        for map in ["lake", "snow"] {
            let plan = maps::find(map).unwrap().woods.unwrap();
            let grove = plan.grove(Lush::default());
            let far = (Picture::default().woods.far / (SIDE as f64 * CELL)).ceil() as i128;
            let tiles = (-far..=far).flat_map(|x| (-far..=far).map(move |z| [x, z]));
            let (mut stems, mut classes) = (0, HashSet::new());
            for stem in tiles.flat_map(|tile| grove.stand(tile)) {
                stems += 1;
                classes.insert(Class::of(&stem.tree, looks(stem.seed), false));
            }
            let levels = classes.iter().flat_map(|c| {
                [true, false]
                    .into_iter()
                    .flat_map(|finest| c.draw(finest).levels)
            });
            // As `Crowd` packs them.
            let bytes: usize = levels
                .map(|l| 44 * l.corners.len() + 4 * l.indices.len())
                .sum();
            let (shapes, megabytes) = (classes.len(), bytes / 1_000_000);
            println!("{stems} trees on {map} have {shapes} shapes of {megabytes} MB");
            assert!(stems > 5000 && shapes < 400 && megabytes < 256);
        }
    }
    /// The hands make shapes while a frame takes some. One that took all that came stood
    /// still for 0.8 s.
    #[test]
    fn a_frame_takes_no_more_than_its_share_of_a_wood() {
        let gpu = Gpu::new(&wgpu::Instance::default(), None)
            .expect("a graphics driver, which may be Mesa's lavapipe");
        let world = Domain::new_empty(|_: [f64; 2]| Column::default());
        let seen = Seen {
            plan: lake(),
            lush: Lush::default(),
            known: Arc::default(),
            pieces: Arc::default(),
            line: None,
            air: world.graph().look(&world.ports().air).clone(),
            time: world.graph().now(),
        };
        let moment = Moment {
            epoch: 0,
            winter: false,
            laden: 0.,
            eye: Location::default(),
            wait: false,
            picture: Picture::default(),
        };
        let mut grown = Grown::default();
        let begun = Instant::now();
        while grown.shapes.len() <= 3 * READY {
            let had = grown.shapes.len();
            grown.show(&gpu, &seen, &moment);
            assert!(grown.shapes.len() - had <= READY);
            // A busy machine lends its hands late.
            assert!(
                begun.elapsed() < Duration::from_secs(60),
                "only {} shapes came",
                grown.shapes.len()
            );
            sleep(Duration::from_millis(40));
        }
    }
    /// Whoever starts over had to wait again for every tree of the wood.
    #[test]
    fn the_same_wood_stays_when_the_world_starts_over() {
        let gpu = Gpu::new(&wgpu::Instance::default(), None)
            .expect("a graphics driver, which may be Mesa's lavapipe");
        let world = Domain::new_empty(|_: [f64; 2]| Column::default());
        let mut seen = Seen {
            plan: lake(),
            lush: Lush::default(),
            known: Arc::default(),
            pieces: Arc::default(),
            line: None,
            air: world.graph().look(&world.ports().air).clone(),
            time: world.graph().now(),
        };
        let mut moment = Moment {
            epoch: 0,
            winter: false,
            laden: 0.,
            eye: Location::default(),
            wait: true,
            picture: Picture::default(),
        };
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
}
