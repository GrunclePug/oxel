use crate::air::{Air, Blow};
use crate::near::Near;
use crate::touch::{Form, NONE, Solid, Touch, solve};
use crate::weave::{Tie, Weave, scale, without};
use crate::wide::{Job, N, Trio, Way, Wide, with};
use glam::{DQuat, DVec3, Quat, Vec3A};
use terrain_systems::GRAVITY;

/// A cloth on its way: places in f64, all that changes within a tick in f32.
#[derive(Clone, Debug)]
pub struct Cloth {
    pub weave: Weave,
    pub x: Vec<DVec3>,
    pub near: Near,
    pub air: Air,
    /// Points that something else leads, and where they go in this tick.
    pub held: Vec<(usize, Vec3A)>,
    /// Points that are tied to a body.
    pub pins: Vec<Pin>,
    /// From the middle of the cloth to each point when the tick began, and now.
    start: Trio,
    pub place: Trio,
    /// And when the step began.
    from: Trio,
    mid: DVec3,
    /// How far contacts moved each point in the last step.
    pushed: Trio,
    /// Loads on points and triangles from each body, to go on with.
    rests: Vec<Rest>,
    /// Triangles of three points, and all their sides.
    pub(crate) sides: Vec<[u32; 3]>,
    edges: Vec<[u32; 2]>,
    touches: Vec<Touch>,
    /// What of the cloth leans on a body, or is about to.
    leans: Vec<Lean>,
    first: bool,
    odd: bool,
    /// Into how many its steps are split for a load that comes quickly, and how long
    /// the last one was, s.
    split: usize,
    step: f32,
    /// For how long fewer would do, s.
    calm: f32,
    /// Seconds of the last tick.
    pub last: f32,
    rest: Rests,
}
/// What holds a point of a cloth to a body: a hook in an eyelet, or a cord from it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pin {
    pub point: usize,
    /// Which of the bodies, and where on it, in its own axes from its middle.
    pub solid: usize,
    pub arm: Vec3A,
    /// How far the point may go from there, m.
    pub cord: f32,
    /// N/m. Eyelets give way by a millimetre under 20 kg.
    pub firm: f32,
    /// N at which the cloth tears there or the cord does.
    pub strength: f32,
    /// N with which it pulls at the cloth, on the mean of the last hundredths of a
    /// second.
    pub load: Vec3A,
    /// It holds no longer. [`Clothes::hang`](crate::Clothes::hang) leaves its cord there.
    pub torn: bool,
    /// What of the cloth is on the end of the cord since then.
    pub scrap: Option<Scrap>,
}
/// Cloth around an eyelet that tore out, at the moment when it did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scrap {
    /// kg.
    pub mass: f32,
    /// From where the cord is tied, m, and how it went, m/s.
    pub at: Vec3A,
    pub speed: Vec3A,
}
/// How much of what its point weighs goes with an eyelet. By assumption: a few cm².
const SCRAP: f32 = 0.25;
impl Pin {
    pub fn new(point: usize, solid: usize, arm: Vec3A) -> Self {
        Self {
            point,
            solid,
            arm,
            cord: 0.,
            strength: f32::INFINITY,
            load: Vec3A::ZERO,
            torn: false,
            scrap: None,
            firm: 2e5,
        }
    }
    /// On a cord of so many metres instead of a hook.
    pub fn cord(self, cord: f32) -> Self {
        Self { cord, ..self }
    }
    /// Tears at so many newtons.
    pub fn tears(self, strength: f32) -> Self {
        Self { strength, ..self }
    }
}
/// How firmly one of `count` places on a body can be held in a step, N/m: what is
/// light gives way within it.
fn firm(most: f32, s: &Solid, arm: Vec3A, h: f32, count: f32) -> f32 {
    1. / (1. / most.min(s.firm / count) + s.gives(arm) * h * h * count)
}
/// How often a cloth looks what of it can meet a body, s. A point that stands may be
/// 10 cm away after 1/15 s.
const MEET: f32 = 1. / 120.;
/// No step gets shorter than this for a load that comes quickly, s.
const SHORTEST: f32 = 1.5 / 960.;
/// Instead of a number in a list, for a point that a hook or a cord holds.
const TIED: usize = NONE - 1;
/// How long the cord is that stands for the side of a body, m.
const FAR: f32 = 1.;
/// Seconds over which a load has to last to tear something.
const TEARS: f32 = 0.02;

/// How long nothing has moved, and what it was like when it fell asleep.
#[derive(Clone, Debug, Default)]
struct Rests {
    /// Where the points were at the last look, and how long ago that was, s.
    mark: Vec<DVec3>,
    since: f32,
    /// How many looks in a row found them there.
    looks: usize,
    asleep: bool,
    /// Where bodies were then, and what the cloth gave them since the last look:
    /// N s and N m s, in their own axes.
    poses: Vec<(DVec3, DQuat)>,
    gave: Vec<(Vec3A, Vec3A)>,
    wind: Vec3A,
}
/// Seconds between two looks at whether it moved, and looks until it sleeps.
const LOOK: f32 = 0.5;
const LOOKS: usize = 2;

/// What of the cloth is near a body.
#[derive(Clone, Copy, Debug)]
struct Rest {
    body: u32,
    part: Part,
    at: [u32; 3],
    /// Shares of these points when it last touched.
    by: Vec3A,
    normal: Vec3A,
    load: f32,
    rub: Vec3A,
    /// N that threads and body hold against each other here, beyond that.
    firm: f32,
    beside: Option<Beside>,
}
/// Where something of a cloth and a body were nearest when the last step began.
#[derive(Clone, Copy, Debug)]
struct Beside {
    gap: f32,
    /// Away from the body, and the shares of the points.
    out: Vec3A,
    by: Vec3A,
    /// How far it would have gone since the tick began if it had kept to the body.
    was: Vec3A,
}

impl Rest {
    fn new(body: usize, part: Part, at: [u32; 3]) -> Self {
        Self {
            body: body as u32,
            part,
            at,
            by: Vec3A::ZERO,
            normal: Vec3A::ZERO,
            load: 0.,
            rub: Vec3A::ZERO,
            firm: 0.,
            beside: None,
        }
    }
}
/// A point of the cloth at the side of a body.
#[derive(Clone, Copy, Debug)]
struct Lean {
    /// Which of the rests, and the body.
    from: u32,
    body: usize,
    normal: Vec3A,
    /// How far it is from the body, and what beside it bridges the body.
    gap: f32,
    over: f32,
    /// Where it would be if it only went along with the body, from where it was when
    /// the tick began, and the way to it from the middle of the body.
    was: Vec3A,
    arm: Vec3A,
    /// N with which the body held it in the last step.
    held: f32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Point,
    Edge,
    /// A triangle over a corner of the body.
    Corner(u32),
}

struct Predict<'a>(&'a mut Weave, &'a Trio, f32, Vec3A);

impl Job for Predict<'_> {
    type Out = ();
    #[inline(always)]
    fn run<W: Wide>(self) {
        let Self(w, pushed, h, g) = self;
        let fall = Way(W::all(g.x * h), W::all(g.y * h), W::all(g.z * h));
        w.gather::<W>(h);
        let (h, zero, one) = (W::all(h), W::all(0.), W::all(1.));
        for at in (0..w.len()).step_by(N) {
            let go = Way::<W>::read(&w.go, at);
            // What is not there does not fall.
            let there = zero.below(W::read(&w.light, at), one, zero);
            let speed = Way::read(&w.speed, at) + fall * there;
            go.write(&mut w.gone, at);
            let pushed = Way::read(&w.pushed, at) + Way::read(pushed, at);
            (go + speed * h + pushed).write(&mut w.go, at);
        }
    }
}
/// The first two together.
struct Add<'a>(&'a Trio, &'a Trio, &'a mut Trio);
impl Job for Add<'_> {
    type Out = ();
    #[inline(always)]
    fn run<W: Wide>(self) {
        for at in (0..self.2.len()).step_by(N) {
            (Way::<W>::read(self.0, at) + Way::read(self.1, at)).write(self.2, at);
        }
    }
}
struct Without<'a>(&'a Trio, &'a mut Trio);
impl Job for Without<'_> {
    type Out = ();
    #[inline(always)]
    fn run<W: Wide>(self) {
        without::<W>(self.0, self.1);
    }
}
struct Relax<'a>(&'a mut Weave, f32, bool);
impl Job for Relax<'_> {
    type Out = ();
    #[inline(always)]
    fn run<W: Wide>(self) {
        self.0.relax::<W>(self.1, self.2);
    }
}
struct Settle<'a>(&'a mut Weave, f32, bool);
impl Job for Settle<'_> {
    type Out = ();
    #[inline(always)]
    fn run<W: Wide>(self) {
        let Self(w, h, calm) = self;
        let (zero, one, over) = (W::all(0.), W::all(1.), W::all(1. / h));
        let calm = W::all(if calm { h / 0.1 } else { 0. });
        let slow = W::all(1. / (0.1 * 0.1));
        for at in (0..w.len()).step_by(N) {
            let moved = Way::<W>::read(&w.go, at) - Way::read(&w.gone, at);
            let speed = moved * over;
            let calm = calm * (one - speed.dot(speed) * slow).max(zero);
            (speed * (one / (one + calm))).write(&mut w.speed, at);
        }
    }
}
struct End<'a>(&'a mut Weave, f32);
impl Job for End<'_> {
    type Out = f32;
    #[inline(always)]
    fn run<W: Wide>(self) -> f32 {
        self.0.end::<W>(self.1)
    }
}
struct Turn<'a>(&'a mut Weave);
impl Job for Turn<'_> {
    type Out = ();
    #[inline(always)]
    fn run<W: Wide>(self) {
        self.0.turn_normals::<W>();
    }
}

impl Cloth {
    pub fn new(weave: Weave, at: impl Fn(glam::DVec2) -> DVec3) -> Self {
        let x = (0..weave.len())
            .map(|k| weave.flat(k).map_or(DVec3::ZERO, &at))
            .collect();
        let thick = weave.fabric.thick as f32;
        let near = Near::new(
            &weave.sheet,
            weave.wide,
            weave.rows,
            thick,
            weave.fabric.grip[0] as f32,
        );
        let n = weave.go.len();
        let air = Air::new(&weave.sheet, weave.wide, weave.rows, &weave.area);
        let nu = weave.sheet.size[0];
        let sides = weave.sheet.triangles();
        let sides: Vec<_> = sides
            .iter()
            .map(|t| t.map(|k| weave.at(k % nu, k / nu) as u32))
            .collect();
        let mut edges: Vec<_> = sides
            .iter()
            .flat_map(|t| (0..3).map(|i| [t[i].min(t[(i + 1) % 3]), t[i].max(t[(i + 1) % 3])]))
            .collect();
        edges.sort_unstable();
        edges.dedup();
        Self {
            sides,
            edges,
            weave,
            x,
            near,
            air,
            start: Trio::new(n),
            place: Trio::new(n),
            from: Trio::new(n),
            mid: DVec3::ZERO,
            pushed: Trio::new(n),
            rests: vec![],
            touches: vec![],
            leans: vec![],
            held: vec![],
            pins: vec![],
            first: true,
            last: 0.,
            rest: Rests::default(),
            odd: false,
            split: 1,
            step: 0.,
            calm: 0.,
        }
    }
    /// The mean place of all points.
    pub fn middle(&self) -> DVec3 {
        let there = (0..self.x.len()).filter(|k| self.weave.area[*k] > 0.);
        there.map(|k| self.x[k]).sum::<DVec3>() / self.weave.sheet.count() as f64
    }
    /// `dt` seconds in steps of at most `most`, with gravity `g`, among `solids`.
    ///
    /// Cloth that rests costs nothing until a body near it, a hand or the wind
    /// moves, or [`Cloth::wake`] is called. The bodies feel it all the same.
    pub fn tick(&mut self, dt: f32, most: f32, g: Vec3A, solids: &mut [Solid]) {
        self.last = dt;
        if self.rest.asleep {
            if !self.disturbed(dt, solids) {
                for (s, (push, twist)) in solids.iter_mut().zip(&self.rest.gave) {
                    let turn = s.turn.as_quat();
                    (s.push, s.twist) = (turn * *push * dt, turn * *twist * dt);
                }
                return;
            }
            self.wake();
        }
        self.run(dt, most, g, solids);
        self.settle(dt, solids);
    }
    /// The same cloth with its places told from somewhere else.
    pub fn shift(&mut self, by: DVec3) {
        self.x.iter_mut().for_each(|x| *x += by);
        self.mid += by;
        self.wake();
    }
    /// The bodies come in another order from now on: `to` tells for each of the last tick
    /// which it is.
    pub(crate) fn renumber(&mut self, to: &[Option<usize>]) {
        if self.rest.asleep {
            self.wake();
        }
        self.rests.retain_mut(|r| {
            let now = to[r.body as usize];
            now.inspect(|k| r.body = *k as u32).is_some()
        });
        let old = std::mem::take(&mut self.rest.gave);
        for (gave, k) in old.iter().zip(to).filter_map(|(g, k)| Some((*g, (*k)?))) {
            let all = &mut self.rest.gave;
            all.resize(all.len().max(k + 1), Default::default());
            all[k] = gave;
        }
    }
    /// How far some points could go against a direction before they touch a body or
    /// another part of the cloth, m.
    pub(crate) fn rooms(&self) -> impl Iterator<Item = (usize, Vec3A, f32)> {
        let thick = self.weave.fabric.thick as f32;
        let bodies = self.rests.iter().filter_map(|r| Some((r.at, r.beside?)));
        let bodies = bodies.flat_map(|(at, b)| {
            let went = |i: usize| self.weave.go.get(at[i] as usize) * b.by[i];
            let gap = b.gap + b.out.dot(went(0) + went(1) + went(2) - b.was);
            at.map(|k| (k as usize, b.out, gap))
        });
        let all = bodies.chain(self.near.rooms(&self.x));
        all.map(move |(k, out, gap)| (k, out, (gap - thick).max(0.)))
    }
    /// Whether it sleeps.
    pub fn rests(&self) -> bool {
        self.rest.asleep
    }
    pub fn wake(&mut self) {
        self.rest = Rests::default();
    }
    /// Mean wind over the cloth, m/s.
    fn gust(&self) -> Vec3A {
        (0..self.x.len())
            .map(|k| self.air.wind.get(k) * self.weave.area[k])
            .sum::<Vec3A>()
            / self.weave.area.iter().sum::<f32>()
    }
    fn disturbed(&self, dt: f32, solids: &[Solid]) -> bool {
        let thick = self.weave.fabric.thick;
        let gust = self.gust();
        // Pa, against what the cloth weighs.
        let change = (gust * gust.length() - self.rest.wind * self.rest.wind.length()).length()
            * self.air.density;
        if solids.len() != self.rest.poses.len()
            || change > 0.1 * self.weave.fabric.weight as f32 * GRAVITY as f32
            || self
                .held
                .iter()
                .any(|(_, to)| to.length() > 0.5 * thick as f32)
        {
            return true;
        }
        let (mid, wide) = (
            self.mid,
            self.weave.sheet.size.iter().sum::<usize>() as f32 * self.near.cell,
        );
        solids.iter().zip(&self.rest.poses).any(|(s, (at, turn))| {
            let round = s.form.reach().min(wide);
            let away =
                (s.at - mid).length() as f32 - s.form.reach() - 0.5 * wide - s.speed.length() * dt;
            let moved = s.at.distance(*at) + s.turn.angle_between(*turn) * round as f64;
            away < 0. && moved > 0.25 * thick
        })
    }
    /// Looks from time to time whether anything moved.
    fn settle(&mut self, dt: f32, solids: &[Solid]) {
        let r = &mut self.rest;
        r.since += dt;
        r.gave.resize(solids.len(), Default::default());
        for (gave, s) in r.gave.iter_mut().zip(solids) {
            let back = s.turn.as_quat().inverse();
            *gave = (gave.0 + back * s.push, gave.1 + back * s.twist);
        }
        if r.since < LOOK * 0.999 {
            return;
        }
        // Less than what anybody sees in the time between two looks, but for a few
        // points that still tremble. At corners of a body that never quite ends.
        let least = 0.5 * self.weave.fabric.thick + 0.01 * self.near.cell as f64;
        let went = |of: f64| {
            self.x
                .iter()
                .zip(&r.mark)
                .filter(|(a, b)| a.distance(**b) > of * least)
                .count()
        };
        let count = self.weave.sheet.count();
        let still =
            r.mark.len() == self.x.len() && went(10.) * 100 <= count && went(2.) * 5 < count;
        r.looks = if still { r.looks + 1 } else { 0 };
        if r.looks >= LOOKS {
            r.asleep = true;
            r.poses = solids.iter().map(|s| (s.at, s.turn)).collect();
            r.gave
                .iter_mut()
                .for_each(|g| *g = (g.0 / r.since, g.1 / r.since));
            r.mark.clear();
            self.weave.speed.fill(0.);
            self.rest.wind = self.gust();
            return;
        }
        r.mark.clone_from(&self.x);
        r.since = 0.;
        r.gave.fill(Default::default());
    }
    fn run(&mut self, dt: f32, most: f32, g: Vec3A, solids: &mut [Solid]) {
        let most = most.min(self.weave.longest());
        // What is longer by a rounding is not longer.
        let steps = (dt / most * 0.9999).ceil().max(1.) as usize * self.split;
        let h = dt / steps as f32;
        if self.step > 0. && self.step != h {
            self.weave.stretch_time(h / self.step);
            scale(&mut self.pushed, (h / self.step).powi(2));
        }
        self.step = h;
        self.weave.begin(&self.x, std::mem::take(&mut self.first));
        with(Turn(&mut self.weave));
        self.weave.go.fill(0.);
        self.air.push = Vec3A::ZERO;
        let mid = self.middle();
        for (k, x) in self.x.iter().enumerate() {
            if self.weave.area[k] > 0. {
                self.start.set(k, (*x - mid).as_vec3a());
            }
        }
        self.place.clone_from(&self.start);
        self.from.clone_from(&self.start);
        self.near.moved(mid - self.mid);
        self.mid = mid;
        for s in solids.iter_mut() {
            (s.push, s.twist) = (Vec3A::ZERO, Vec3A::ZERO);
            (s.gone, s.turned) = (Vec3A::ZERO, Quat::IDENTITY);
        }
        let often = ((MEET / h).round() as usize).max(1);
        for s in 0..steps {
            if s % often == 0 {
                self.meet(solids, mid, h * often.min(steps - s) as f32);
            }
            with(Predict(&mut self.weave, &self.pushed, h, g));
            if self.air.density > 0. {
                let w = &mut self.weave;
                let (air, place) = (&mut self.air, &self.from);
                with(Blow {
                    air,
                    place,
                    speed: &w.speed,
                    light: &w.light,
                    gone: &w.gone,
                    go: &mut w.go,
                    h,
                });
            }
            for &(k, to) in &self.held {
                self.weave.go.set(k, to * ((s + 1) as f32 / steps as f32));
            }
            self.odd = !self.odd;
            solids.iter_mut().for_each(|s| s.speed += s.fall * h);
            let count = self.reach(solids, mid, h);
            self.tie(solids, mid, h);
            with(Relax(&mut self.weave, h, self.odd));
            self.pull(solids, h);
            self.press(solids, count, h);
            solids.iter_mut().for_each(|s| s.go(h));
            let w = &mut self.weave;
            with(Add(&self.start, &w.go, &mut self.place));
            self.near.gate(
                &self.start,
                &mut self.place,
                &mut w.go,
                &w.light,
                &self.from,
            );
            self.from.clone_from(&self.place);
            // Contacts keep a cloth that lies trembling, and so it would creep for
            // ever. What is slower than 0.1 m/s dies away in as many seconds.
            let lies = self.touches.iter().any(|t| t.body != NONE && t.load > 0.)
                || self.rests.iter().any(|r| r.firm > 0.);
            with(Settle(&mut self.weave, h, lies || self.rest.looks > 0));
        }
        // A load that comes too quickly for these steps stretches more than threads
        // do. They answer it too late then, and that feeds a swing. With 4 % allowed a
        // chest of 11 kg in a sheet went up and down by 10 cm for ever, with 1 % a sheet
        // on a crate waved its corners for a minute.
        let over = with(End(&mut self.weave, h * self.split as f32));
        // Every change disturbs what lies, and so it goes back late.
        self.calm = if over < 0.0015 { self.calm + dt } else { 0. };
        if over > 0.003 && h > SHORTEST {
            self.split *= 2;
        } else if self.calm > 0.5 && self.split > 1 {
            (self.split, self.calm) = (self.split / 2, 0.);
        }
        for k in 0..self.x.len() {
            self.x[k] += self.weave.go.get(k).as_dvec3();
        }
    }
    /// Finds what of the cloth can meet a body within `dt` seconds.
    fn meet(&mut self, solids: &[Solid], mid: DVec3, dt: f32) {
        let mut old = std::mem::take(&mut self.rests);
        old.retain(|r| r.load + r.firm > 0.);
        let key = |r: &Rest| (r.body, r.part, r.at);
        old.sort_unstable_by_key(key);
        let thick = self.weave.fabric.thick as f32;
        // A thread that snaps tight makes what stood as quick as what is around it, within
        // a step.
        let mut quickest: Vec<f32> = (0..self.x.len())
            .map(|k| self.weave.speed.get(k).length())
            .collect();
        for _ in 0..3 {
            for [a, c] in self.edges.iter().map(|e| e.map(|k| k as usize)) {
                let most = quickest[a].max(quickest[c]);
                (quickest[a], quickest[c]) = (most, most);
            }
        }
        let quick =
            |k: usize, s: &Solid, arm: Vec3A| quickest[k] + (s.speed + s.spin.cross(arm)).length();
        let mut far = vec![0f32; self.x.len()];
        // As long as a side across a cell. Its ends are as far as that from what it meets.
        let side = 1.5 * self.near.cell;
        for (b, s) in solids.iter().enumerate() {
            let (at, turn) = s.pose(mid);
            let back = turn.inverse();
            let reach = s.form.reach();
            let first = self.rests.len();
            // What is hooked to it lies on it as it is hooked.
            let tied = |k: usize| {
                self.pins
                    .iter()
                    .any(|p| p.point == k && p.solid == b && p.cord <= 0. && !p.torn)
            };
            for (k, far) in far.iter_mut().enumerate() {
                *far = f32::INFINITY;
                if self.weave.area[k] == 0. {
                    continue;
                }
                let arm = self.from.get(k) - at;
                // How far it may come nearer, with room for what speeds it up, and
                // whatever beside something that leans may lean as well.
                let room = thick + (quick(k, s, arm) * 1.5 + 10. * dt) * dt;
                let room = room.max(2. * thick + NEAR * self.near.cell);
                if arm.length() > reach + room + side {
                    continue;
                }
                let gap = s.form.gap(back * arm, thick).0;
                *far = gap - room;
                if gap < room && !tied(k) {
                    self.rests.push(Rest::new(b, Part::Point, [k as u32; 3]));
                }
            }
            // Cloth hangs over edges and corners that none of its points meets.
            if !matches!(
                s.form,
                Form::None | Form::Floor | Form::Relief(_) | Form::Ball(_)
            ) {
                let near = |k: &u32| far[*k as usize] < side;
                for &[a, c] in self.edges.iter().filter(|e| e.iter().all(near)) {
                    self.rests.push(Rest::new(b, Part::Edge, [a, c, c]));
                }
                for i in 0..s.form.corners() {
                    let corner = at + turn * s.form.corner(i);
                    let close = |k: &u32| {
                        let off = self.from.get(*k as usize) - corner;
                        off.length()
                            < 2. * self.near.cell
                                + thick
                                + quick(*k as usize, s, corner - at) * 1.5 * dt
                    };
                    for t in self
                        .sides
                        .iter()
                        .filter(|t| t.iter().all(|k| near(k) && close(k)))
                    {
                        self.rests.push(Rest::new(b, Part::Corner(i as u32), *t));
                    }
                }
            }
            for r in &mut self.rests[first..] {
                if let Ok(k) = old.binary_search_by_key(&key(r), key) {
                    *r = old[k];
                }
            }
        }
    }
    /// Where all that is tied is held in a step.
    fn tie(&mut self, solids: &[Solid], mid: DVec3, h: f32) {
        let ends = solids.iter().map(|s| {
            let mut s = s.clone();
            s.go(h);
            s.pose(mid)
        });
        let ends: Vec<_> = ends.collect();
        let tie = |p: &Pin| {
            let (at, turn) = ends[p.solid];
            let arm = turn * p.arm;
            let firm = firm(p.firm, &solids[p.solid], arm, h, 1.);
            let to = at + arm - self.start.get(p.point);
            Tie {
                at: p.point,
                to,
                cord: p.cord,
                firm,
                rub: 0.,
                from: Vec3A::ZERO,
                pull: Vec3A::ZERO,
            }
        };
        let mut ties: Vec<Tie> = self.pins.iter().filter(|p| !p.torn).map(tie).collect();
        // Something heavy in the cloth pushes its threads as firmly as they pull. The
        // side of a body is a cord from far outside.
        let mut count = vec![0f32; solids.len()];
        self.leans.iter().for_each(|l| count[l.body] += 1.);
        ties.extend(self.leans.iter().map(|l| {
            let (s, thick) = (&solids[l.body], self.weave.fabric.thick as f32);
            // How far it may still go. What leans already stays where it is and comes
            // out slowly, and so does what is too deep, at a walk.
            let deep = if l.held > 0. {
                (l.over - thick).max((l.over - thick) * EASE)
            } else {
                l.over - 0.5 * thick
            };
            let deep = deep.max(-h);
            let rest = &self.rests[l.from as usize];
            Tie {
                at: rest.at[0] as usize,
                to: l.was + l.normal * (FAR - deep),
                cord: FAR,
                firm: firm(2e5, s, l.arm, h, count[l.body]),
                rub: s.grip * l.held,
                from: l.was,
                pull: Vec3A::ZERO,
            }
        }));
        self.weave.tie(ties, h);
    }
    /// What the ties pulled at the bodies, and which of them tear.
    fn pull(&mut self, solids: &mut [Solid], h: f32) {
        let w = &mut self.weave;
        for (i, p) in self.pins.iter_mut().filter(|p| !p.torn).enumerate() {
            let tie = w.ties[i];
            p.load += (tie.pull - p.load) * (h / (h + TEARS));
            p.torn = p.load.length() > p.strength;
            if p.torn && p.cord > 0. {
                let (k, go) = (p.point, w.go.get(p.point));
                // It leaves with the speed of its point, and that keeps its own.
                let mass = w.tear(k, SCRAP);
                let speed = (go - w.gone.get(k)) / h;
                let at = go - tie.to;
                p.scrap = Some(Scrap { mass, at, speed });
            }
            let s = &mut solids[p.solid];
            let (arm, push) = (s.turned * (s.turn.as_quat() * p.arm), tie.pull * -h);
            s.push += push;
            s.twist += arm.cross(push);
            s.speed += push * s.light;
            s.spin += s.loose * arm.cross(push);
        }
        let ties = &self.weave.ties[self.weave.ties.len() - self.leans.len()..];
        for (l, tie) in self.leans.iter().zip(ties) {
            self.rests[l.from as usize].firm = l.normal.dot(tie.pull).max(0.);
            let (s, push) = (&mut solids[l.body], tie.pull * -h);
            s.push += push;
            s.twist += l.arm.cross(push);
            s.speed += push * s.light;
            s.spin += s.loose * l.arm.cross(push);
        }
    }
    /// All contacts with bodies in a step, from where each point is when it begins.
    /// How many there are.
    fn reach(&mut self, solids: &[Solid], mid: DVec3, h: f32) -> usize {
        let w = &mut self.weave;
        let thick = w.fabric.thick as f32;
        let near = NEAR * self.near.cell;
        self.touches.clear();
        self.leans.clear();
        // Which of these each point has. Something holds a point in one way only: what
        // is tied leans on nothing, and what is between two bodies on one of them.
        let mut lean = vec![NONE; self.x.len()];
        for p in self.pins.iter().filter(|p| !p.torn) {
            lean[p.point] = TIED;
        }
        let poses: Vec<_> = solids.iter().map(|s| s.pose(mid)).collect();
        // Threads count on what contacts pushed in the last step. One that ends pushes
        // no more, and what holds the point from now on has to find that load at once.
        let ends = |r: &Rest, w: &mut Weave, pushed: &mut Trio| {
            let push = (r.normal * r.load + r.rub) * h * h;
            for (i, k) in r.at.into_iter().enumerate() {
                let (k, by) = (k as usize, r.by[i]);
                let more = push * (by * w.light[k]);
                w.go.set(k, w.go.get(k) - more);
                pushed.set(k, pushed.get(k) - more);
            }
        };
        for (i, r) in self.rests.iter_mut().enumerate() {
            let (s, (at, turn)) = (&solids[r.body as usize], poses[r.body as usize]);
            let ks = r.at.map(|k| k as usize);
            let from = |k: usize| self.start.get(k) + w.gone.get(k);
            let back = turn.inverse();
            let own = ks.map(|k| back * (from(k) - at));
            let found = match r.part {
                Part::Point => {
                    let (gap, n) = s.form.gap(own[0], thick);
                    Some((Vec3A::X, gap, n))
                }
                Part::Edge => s.form.over([own[0], own[1]], thick).map(|(share, gap, n)| {
                    // Where it touches moves gently: along an edge all is as deep.
                    let share = if r.load > 0. {
                        0.5 * (share + r.by.y)
                    } else {
                        share
                    };
                    (Vec3A::new(1. - share, share, 0.), gap, n)
                }),
                Part::Corner(i) => s.form.through(i as usize, own, thick),
            };
            let Some((by, gap, n)) = found else {
                ends(r, w, &mut self.pushed);
                (r.load, r.rub, r.firm) = (0., Vec3A::ZERO, 0.);
                r.beside = None;
                continue;
            };
            let normal = turn * n;
            let arm = turn * (own[0] * by.x + own[1] * by.y + own[2] * by.z - n * gap);
            let goes = s.goes(arm, h);
            let sum = |of: &Trio| (0..3).map(|i| of.get(ks[i]) * by[i]).sum::<Vec3A>();
            let (gone, go) = (sum(&w.gone), sum(&w.go) - sum(&self.pushed));
            let was = gone + goes;
            r.beside = Some(Beside {
                gap,
                out: normal,
                by,
                was,
            });
            let base = gap - gap.min(thick) - normal.dot(was);
            // What is light enough for that is better off with contacts that know of
            // each other than with ties that only threads know of.
            let mut held = std::mem::take(&mut r.firm);
            if held * w.light[ks[0]] * h * h < LIGHT * thick {
                r.load += std::mem::take(&mut held);
            }
            let body = r.body as usize;
            let close = held > 0. || gap + normal.dot(go - was) < 2. * thick + near;
            if r.part == Part::Point && close && lean[ks[0]] == NONE {
                lean[ks[0]] = self.leans.len();
                let from = i as u32;
                self.leans.push(Lean {
                    from,
                    body,
                    normal,
                    gap,
                    over: gap,
                    was,
                    arm,
                    held,
                });
            } else if r.part == Part::Point {
                r.load += std::mem::take(&mut held);
            }
            let mut firm = held > 0.;
            if r.part == Part::Edge {
                // Where it only bridges a round body its points ride higher by as much
                // as it sinks in between them, and need no other push.
                let ends = [ks[0], ks[1]].map(|k| {
                    let l = self.leans.get(lean[k])?;
                    let lies = l.body == body && l.gap < 2. * thick + 0.5 * near;
                    (lies && l.normal.dot(normal) > 0.8).then_some(lean[k])
                });
                if let [Some(a), Some(c)] = ends {
                    let sinks = self.leans[a].gap * by.x + self.leans[c].gap * by.y - gap;
                    for l in [a, c] {
                        let l = &mut self.leans[l];
                        l.over = l.over.min(l.gap - sinks);
                    }
                    firm = true;
                } else {
                    let mut ends = ends.into_iter().flatten();
                    firm = ends.any(|l| self.leans[l].gap < gap + 0.2 * thick);
                }
            }
            if firm {
                ends(r, w, &mut self.pushed);
                (r.load, r.rub) = (0., Vec3A::ZERO);
                continue;
            }
            (r.by, r.normal) = (by, normal);
            // What is too deep comes out slowly, and at a walk at most.
            let base = base - ((thick - gap).max(0.) * EASE).min(h);
            let load = std::mem::take(&mut r.load) * KEPT;
            let off = base + normal.dot(go);
            if load == 0. && off > thick {
                continue;
            }
            let rub = r.rub - normal * normal.dot(r.rub);
            self.touches.push(Touch {
                at: [ks[0], ks[1], ks[2], ks[0]],
                by: [by.x, by.y, by.z, 0.],
                normal,
                base,
                was,
                grip: s.grip,
                body: r.body as usize,
                arm,
                load,
                rub: (rub * KEPT).clamp_length_max(s.grip * load),
                from: i as u32,
            });
        }
        let rests = &self.rests;
        self.leans.retain(|l| {
            let k = rests[l.from as usize].at[0] as usize;
            let go = w.go.get(k) - self.pushed.get(k);
            l.held > 0. || l.over + l.normal.dot(go - l.was) < 2. * thick
        });
        self.touches.len()
    }
    /// Solves these and those of layers with each other.
    fn press(&mut self, solids: &mut [Solid], bodies: usize, h: f32) {
        let w = &mut self.weave;
        with(Add(&self.start, &w.go, &mut self.place));
        self.near.look(&self.from, &self.place);
        self.near.touches(&self.start, &w.gone, &mut self.touches);
        if self.touches.is_empty() {
            self.pushed.fill(0.);
            return;
        }
        // Without the pushes of the last step.
        with(Without(&w.go, &mut self.pushed));
        w.go.clone_from(&self.pushed);
        for s in solids.iter_mut() {
            (s.slide, s.roll) = (Vec3A::ZERO, Vec3A::ZERO);
        }
        solve(&mut self.touches, &mut w.go, &w.light, solids, h);
        with(Without(&w.go, &mut self.pushed));
        self.near.keep(&self.touches[bodies..]);
        for t in &self.touches[..bodies] {
            let r = &mut self.rests[t.from as usize];
            (r.load, r.rub) = (t.load, t.rub);
            let s = &mut solids[t.body];
            let push = -(t.normal * t.load + t.rub) * h;
            s.push += push;
            s.twist += t.arm.cross(push);
        }
        for s in solids {
            s.speed += s.slide / h;
            s.spin += s.roll / h;
        }
    }
}
/// How far from a body a point may be and still lean on it soon, by the length of a
/// cell.
const NEAR: f32 = 0.2;
/// How much of what it lacks in distance a layer gets back in a step.
const EASE: f32 = 0.2;
/// How far a load moves a point in a step at most, by the thickness of the cloth, for
/// contacts to carry it.
const LIGHT: f32 = 0.2;
/// How much of a push is a good guess of the next one.
const KEPT: f32 = 0.5;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Fabric, Sheet};

    /// Something passes far away and is told before the ball that a cloth lies on. The cloth
    /// keeps its loads on the ball, and does not feel it.
    #[test]
    fn who_passes_does_not_take_the_loads_of_others() {
        let falls = |passes: bool| {
            let f = Fabric::canvas();
            let cut = Weave::new(Sheet::rectangle([13, 13], 0.1, &f), f);
            let mut cloth = Cloth::new(cut, |p| DVec3::new(p.x, 0.52, p.y));
            let ball = Solid::fixed(Form::Ball(0.5), DVec3::ZERO);
            let far = Solid::fixed(Form::None, DVec3::X * 50.);
            let mut push = vec![];
            for tick in 0..90 {
                let there = passes && (30..60).contains(&tick);
                match tick {
                    30 if passes => cloth.renumber(&[Some(1)]),
                    60 if passes => cloth.renumber(&[None, Some(0)]),
                    _ => {}
                }
                let all = if there { &[&far, &ball][..] } else { &[&ball] };
                let mut all: Vec<Solid> = all.iter().map(|s| (*s).clone()).collect();
                cloth.tick(1. / 60., 1. / 240., Vec3A::Y * -9.81, &mut all);
                push.push(all.last().unwrap().push);
            }
            (cloth.x, push)
        };
        assert!(falls(true) == falls(false));
    }
}
