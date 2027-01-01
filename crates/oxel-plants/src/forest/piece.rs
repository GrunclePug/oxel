//! A tree that something moved, or a part of one, between its body and the
//! ground.
use super::{
    Cuts,
    drawn::{Bow, Break, Edge},
    saw::Sawing,
    site::{self, FILM},
};
use crate::{
    around::{Around, Bed, Form, Shape},
    grove::{Name, Stem},
    math::*,
    moving::{Books, Link, Moving, Touch},
    species::Tree,
};
use oxel_ground::{CELL, Clod, Contact, Land, Location, Plate};
use oxel_systems::{Air, Field, Slot, Time};

/// The edge of a plate has risen by this share of its radius once its soil begins to come
/// out of the ground for good.
const LIFTS: f64 = 0.12;
/// Soil that a plate has raised by this has come loose from the ground below, m. It cracks at
/// 5 mm at the edge (Coutts 1986), and until here it falls back.
const LOOSE: f64 = 0.08;
/// And this long, s. A stump that a wheel or an axle tips over sinks back as soon as that has
/// passed, with all of its soil.
const HANGS: f64 = 0.3;
/// Of the plate at least this much more comes out at a time, m, which is a cell of the ground.
const SLICE: f64 = CELL;
/// What sinks into the ground by less leaves no mark on it, m.
const MARKS: f64 = 0.002;
/// A stem that is no higher above the ground than this asks for its finest cells, m. Its limbs
/// do not need them.
const NEARS: f64 = 1.;
/// Longest time for which a contact waits until it presses the ground, s.
const WAITS: f64 = 0.25;
/// Way on the ground, and through water, on which a plate loses 63 % of its
/// soil, m. Guesses: nobody has measured either.
const RUBS_OFF: f64 = 8.;
const WASHES_OFF: f64 = 60.;
/// A sleeper wakes where the ground, the water or its flow differ by this from the
/// middle of what it has lain through, m and m/s.
const STIR: f64 = 0.03;
const FLOWS: f64 = 0.15;
/// Time in which the wind gets hold of a tree that was only a stem, s.
const RAMP: f64 = 3.;
/// The same for one that a gust woke, and has bent already, and its damping meanwhile over
/// its own: 0.7 of the critical one, with which nothing swings past its place.
const SEIZES: f64 = 1.;
const SEIZED: f64 = 23.;
/// Time in which the drawn sway of a stem leaves a tree that no longer stands, s.
const FADES: f64 = 0.5;
/// A tree that still stands this long after the last touch is left alone, s.
const HOLDS: f64 = 12.;
/// Damping of a tree that has stood through, over its own. It brings the tree to
/// rest in a few seconds, so that it can be a stem again. What it did before
/// that is untouched.
const CALM: f64 = 8.;
/// What lies and is slower than this for so long has come to rest, m/s and s: a crown that
/// only trembles in the wind. A jolt sets that time back, not to its beginning.
const LIES: [f64; 2] = [0.05, 1.5];
const JOLTS: f64 = 4.;
/// So has what trembles in place: none of its joints has gone farther than this for so long,
/// m and s.
const DRIFTS: [f64; 2] = [0.06, 2.];

/// A place under a sleeper, and the least and the most of what it has lain through
/// there: height of the ground, depth of the water and its flow. A pond swings for
/// minutes. A trunk that fell asleep on a crest woke in each trough.
struct Seen {
    at: Location,
    past: [[f64; 4]; 2],
}
impl Seen {
    fn new(at: Location, land: &Land) -> Self {
        Self {
            at,
            past: [state(land, at); 2],
        }
    }
    /// It lies through this too. A past too wide for its own middle begins again.
    fn see(&mut self, is: [f64; 4]) {
        let [least, most] = &mut self.past;
        for (k, is) in is.into_iter().enumerate() {
            (least[k], most[k]) = (least[k].min(is), most[k].max(is));
        }
        if self.differs(self.past[1]) {
            self.past = [is; 2];
        }
    }
    /// Whether what is now lies too far from the middle of the past.
    fn differs(&self, is: [f64; 4]) -> bool {
        let [least, most] = self.past;
        beyond(std::array::from_fn(|k| is[k] - 0.5 * (least[k] + most[k])))
    }
}
fn beyond([ground, water, x, z]: [f64; 4]) -> bool {
    ground.abs() > STIR || water.abs() > STIR || x.hypot(z) > FLOWS
}

/// What a stand does to the wind between its trees.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default)]
pub struct Canopy {
    /// Height of its tallest trees, m.
    pub(super) top: f64,
    /// How fast the wind falls below that: by a factor of e over the height of
    /// the canopy at 1. A lone tree has 0.
    pub(super) thick: f64,
}
impl Canopy {
    /// All trees of an area in m².
    pub fn of<'a>(trees: impl Iterator<Item = &'a Tree>, area: f64) -> Self {
        // The crowns take the wind's push out of it layer by layer, which leaves
        // an exponential profile (Inoue 1963). Friction speed over the speed at
        // the top is 0.3 in dense stands of any kind (Raupach 1996). That is the
        // mean. Gusts sweep deeper: the largest moment on a stem within a forest
        // is 5 times its mean (Gardiner 1997), where the gusts of open land make
        // 2 of it. Half the exponent leaves that much more.
        const RUBS: f64 = 0.3;
        const SWEEPS: f64 = 0.5;
        let mut stand = Self::default();
        for tree in trees {
            let side = 0.5 * tree.crown_length() * tree.crown_width() / area;
            stand.thick += SWEEPS * side * tree.drag(20., AIR) / (2. * RUBS * RUBS);
            stand.top = stand.top.max(tree.height);
        }
        stand
    }
    /// Height of its tallest trees, m.
    pub fn top(&self) -> f64 {
        self.top
    }
    /// Share of the wind over the crowns that is left at a height.
    pub fn lets(&self, above: f64) -> f64 {
        (-self.thick * (1. - above / self.top.max(1e-3)).max(0.)).exp()
    }
    /// Velocity of the air at a height among the trees, m/s.
    pub fn wind(&self, air: &Field<Air>, at: Location, above: f64, t: Time) -> DVec3 {
        let blows = |h: f64| DVec3::from_array(air.at(at, h, t).wind);
        if above >= self.top {
            return blows(above);
        }
        // Few trees leave the wind over open land as it is.
        let below = blows(self.top) * self.lets(above);
        let open = blows(above);
        if below.length_squared() < open.length_squared() {
            below
        } else {
            open
        }
    }
}

pub struct Piece {
    pub name: Name,
    pub seed: u64,
    pub yaw: f64,
    /// As in [`Stem`]. The body stands upright, only its picture leans.
    pub leans: [f64; 2],
    pub body: Moving,
    /// Its metres count from here. Heights are elevations.
    pub origin: Location,
    /// What it took out of its pit, which began on this side and has come so far, m from the
    /// middle against that way, and the volume of all that came out.
    pub clod: Option<Clod>,
    pub(super) pit: (DVec3, f64),
    /// Time for which its plate has been up, s.
    pub(super) up: f64,
    pub(super) dug: f64,
    /// What [`crate::Roots::gave`] said last, while it had roots in the ground.
    pub(super) gave: [f64; 2],
    /// What the stem had stored as it broke last, J.
    pub tears: f64,
    /// Share of the clod that is due to fall off.
    pub(super) loose: f64,
    /// The piece on whose end this one still stands.
    pub perch: Option<Slot>,
    /// Pieces of other trees that it touched when it moved last, and the largest push of others
    /// that it slept under, N.
    pub mates: Vec<Slot>,
    pub bears: f64,
    /// The stand in which it grew.
    pub canopy: Canopy,
    /// Share of the wind that it feels, and of the sway of a stem that pictures
    /// add to what it does itself.
    pub gust: f64,
    pub(super) sways: f64,
    /// Seconds since anything but wind and water touched it, and since it was
    /// last seen moving.
    pub alone: f64,
    /// Where its joints were when it last went on, and the time since, s.
    stays: (Vec<DVec3>, f64),
    pub still: f64,
    /// Fastest wind that it has stood, m/s.
    pub stood: f64,
    /// The bed below each of its spots that was close to the ground.
    under: Vec<Option<Felt>>,
    pub asleep: bool,
    /// What a sleeper has to know of the ground, or the last one had.
    seen: Vec<Seen>,
    /// Time for which it owes the ground its loads, s.
    pub due: f64,
    /// Time by which it lags behind the world, s.
    pub owes: f64,
    /// What it will be at the end of a step that is longer than a tick, and how
    /// long that is, s. Pictures show it on its way there.
    pub next: Option<(Box<Moving>, f64)>,
    /// Ground below its roots when they last looked, and the time since, s.
    pub stamp: u64,
    looked: f64,
    roots_dirty: bool,
    pub draw: Draw,
    /// Its lower and its upper end.
    pub ends: [Edge; 2],
    /// Only a stem that has met a saw pays for keeping its profile.
    pub sawing: Option<Box<Sawing>>,
    pub end_cuts: [Option<Box<Cuts>>; 2],
    pub worked: Option<Time>,
    pub breaks: [Option<Break>; 2],
    pub bow: Bow,
    /// The wind woke it.
    pub blown: bool,
}
impl Piece {
    pub fn new(stem: &Stem, body: Moving, origin: Location) -> Self {
        let (tree, seed) = (body.tree, stem.seed);
        Self {
            name: stem.name,
            seed,
            yaw: stem.yaw,
            leans: stem.leans,
            body,
            origin,
            clod: None,
            pit: (DVec3::X, f64::INFINITY),
            up: 0.,
            dug: 0.,
            gave: [0.; 2],
            tears: 0.,
            loose: 0.,
            perch: None,
            mates: vec![],
            bears: 0.,
            canopy: Canopy::default(),
            gust: 0.,
            sways: 1.,
            alone: 0.,
            stays: (vec![], 0.),
            still: 0.,
            stood: 0.,
            under: vec![],
            asleep: false,
            seen: vec![],
            due: 0.,
            owes: 0.,
            next: None,
            stamp: 0,
            looked: 0.,
            roots_dirty: false,
            draw: Draw(seed),
            ends: Default::default(),
            sawing: None,
            end_cuts: Default::default(),
            worked: None,
            breaks: [None; 2],
            blown: false,
            bow: Bow::new(&tree, super::looks(seed)),
        }
    }
    pub fn place(&self, p: DVec3) -> Location {
        self.origin.translated(p.to_array())
    }
    /// The middle between its ends, and half its length.
    pub fn middle(&self) -> (DVec3, f64) {
        let ends = self.body.joints();
        let (a, b) = (ends[0], ends[ends.len() - 1]);
        (0.5 * (a + b), 0.5 * (a - b).length())
    }
    /// It carries on as a new piece above a cut.
    pub fn parted(&mut self, own: Slot, top: Moving, cut: Edge) -> Self {
        self.wake();
        self.next = None;
        let last = std::mem::replace(&mut self.ends[1], cut);
        let broke = (cut == Edge::Torn).then(|| Break {
            energy: self.tears,
            long: self.body.splits[1],
            age: 0.,
        });
        let breaks = [broke, std::mem::replace(&mut self.breaks[1], broke)];
        let high = top.span()[0];
        let profile = self
            .sawing
            .take_if(|w| (w.height() - high).abs() < 1e-5)
            .map(|w| Box::new(w.cuts));
        let sawing = self.sawing.take_if(|w| w.height() > high);
        let end_cuts = [
            profile.clone(),
            std::mem::replace(&mut self.end_cuts[1], profile),
        ];
        let seed = self.draw.next().to_bits();
        Self {
            perch: Some(own),
            canopy: self.canopy,
            gust: self.gust,
            sways: self.sways,
            stood: self.stood,
            owes: self.owes,
            draw: Draw(seed),
            ends: [cut, last],
            sawing,
            end_cuts,
            breaks,
            blown: self.blown,
            ..Self::new(&self.grew(), top, self.origin)
        }
    }
    /// The tree that it was before anything happened to it.
    pub(super) fn grew(&self) -> Stem {
        Stem {
            name: self.name,
            tree: self.body.tree,
            at: self.origin,
            yaw: self.yaw,
            leans: self.leans,
            seed: self.seed,
        }
    }
    pub fn wake(&mut self) {
        (self.asleep, self.still, self.alone) = (false, 0., 0.);
        self.stays = (vec![], 0.);
        self.blown = false;
        self.body.calm(1.);
    }
    /// Stands on its own roots, however crooked.
    pub fn stands(&self) -> bool {
        self.body.is_rooted() && self.body.strayed() < 0.25 && self.body.lean() < 0.5
    }

    /// Everything around it at the start of a tick. `perch` is the end on which
    /// it stands and the radius of that.
    pub fn look(
        &mut self,
        land: &mut Land,
        air: &Field<Air>,
        t: Time,
        perch: Option<(DVec3, f64)>,
    ) -> Around {
        let [spots, _] = self.body.spots();
        let links = self.body.links.len();
        let rim = 2 * links + 1;
        let held = self.body.is_rooted() && self.body.strayed() < 0.2;
        let (middle, _) = self.middle();
        let (origin, gust) = (self.origin, self.gust);
        let mut stood = self.stood;
        let mut on_perch = false;
        let body = &self.body;
        let mut beds: Vec<Bed> = Vec::with_capacity(spots.len());
        let (mut water, mut wind, mut close) = (vec![], vec![], vec![]);
        for (i, &p) in spots.iter().enumerate() {
            if i >= rim && held {
                beds.push(Bed::flat(-1e6));
                continue;
            }
            let link = &body.links[(i / 2).min(links - 1)];
            let there = origin.translated(p.to_array());
            // What flies over the ground needs no more than the lie of the land, and what lies
            // on it has looked at its bed before.
            let mut seen = land.glance(there);
            let low = p.y - seen.height < NEARS;
            let stamp = land.stamp(there.cell.map(|c| c >> 4));
            let known = self.under.get(i).copied().flatten();
            let known = known.filter(|f| seen.water <= FILM && f.holds(p, stamp));
            if low && known.is_none() {
                seen = land.sample(there);
            }
            let (mut bed, flow) = site::bed(&seen, p);
            if let Some(known) = known {
                bed = known.bed;
            }
            if let Some((end, radius)) = perch.filter(|_| i == 0)
                && (p - end).with_y(0.).length() < radius
            {
                let thick = 0.5 * body.tree.diameter(link.from);
                bed = Bed {
                    at: end - thick * DVec3::Y,
                    soft: Plate::through(1e5, 0.001),
                    ..Bed::flat(0.)
                };
                on_perch = true;
            } else if low && known.is_none() {
                close.push((i, stamp));
            }
            if i < rim && i % 2 == 1 {
                water.push(flow);
                let blows = self.canopy.wind(air, there, (p.y - bed.at.y).max(0.1), t);
                if gust >= 1. && 2 * i > rim {
                    stood = stood.max(blows.length());
                }
                wind.push(gust * blows);
            }
            beds.push(bed);
        }
        if !close.is_empty() {
            let middle = self.place(middle);
            let (felt, body) = (&mut self.under, &mut self.body);
            felt.resize(spots.len(), None);
            land.meet(middle, |ground, chart| {
                let shift = DVec3::from_array(origin.relative_to(chart));
                for (i, stamp) in close {
                    let (at, bed) = (spots[i], &mut beds[i]);
                    site::soften(bed, &*ground, at + shift);
                    if let Some(rose) = felt[i].and_then(|f| f.rose(at, bed)) {
                        body.lies_on(i, rose);
                    }
                    felt[i] = Some(Felt {
                        at,
                        stamp,
                        bed: *bed,
                    });
                }
            });
        }
        self.stood = stood;
        if !on_perch {
            self.perch = None;
        }
        Around::from(beds, water, wind)
    }

    /// Give the ground and the water what they gave to it since the last time, the other way
    /// round. Returns what the ground had given. Of the contacts that leave a mark only as many
    /// as there is `room` for go into the ground now, and the others when they have waited for
    /// a while.
    pub fn hand(&mut self, land: &mut Land, room: &mut usize) -> DVec3 {
        if std::mem::take(&mut self.due) == 0. {
            return DVec3::ZERO;
        }
        let (middle, _) = self.middle();
        let (origin, middle) = (self.origin, self.place(middle));
        let ends = self.body.joints();
        // Roots pull at soil that they do not leave a mark on.
        let mut borne = self.body.books.roots;
        let mut held = -borne;
        let mut left = DVec3::ZERO;
        self.body.books = Books::default();
        land.meet(middle, |ground, chart| {
            let shift = DVec3::from_array(origin.relative_to(chart));
            for touch in self.body.touches_mut() {
                if *room == 0 && touch.long < WAITS {
                    continue;
                }
                match load(touch, shift, &*ground) {
                    Some(contact) => {
                        ground.apply(contact);
                        *room = room.saturating_sub(1);
                    }
                    None => held -= touch.gave,
                }
                borne += touch.gave;
                (touch.gave, touch.long) = (DVec3::ZERO, 0.);
            }
            for (link, ends) in self.body.links.iter_mut().zip(ends.windows(2)) {
                let wet = std::mem::take(&mut link.wet);
                if wet == DVec3::ZERO {
                    continue;
                }
                // One cell of water takes only so much, so all along the stem
                // get their share.
                let parts = ((link.long / CELL).ceil()).clamp(1., 16.);
                let give = -wet.with_y(0.) / parts;
                for k in 0..parts as usize {
                    let at = ends[0].lerp(ends[1], (k as f64 + 0.5) / parts) + shift;
                    left += give - DVec3::from_array(ground.stir(at.to_array(), give.to_array()));
                }
                held -= wet * DVec3::Y;
            }
        });
        land.anchor(held.to_array());
        self.body.push(left);
        borne
    }

    /// Take the soil between the roots out of the ground as the plate rises, lay
    /// it back where the tree sinks back, and lose it on the way.
    pub fn carry(&mut self, land: &mut Land, dt: f64) {
        let Some(plate) = &self.body.plate else {
            return;
        };
        let (radius, depth, home) = (plate.radius, plate.depth, self.place(plate.home));
        let rooted = plate.roots.is_some();
        if let Some(roots) = &plate.roots {
            self.gave = roots.gave();
        }
        // It springs back as long as most of its roots hold.
        let gave = self.gave[0] + self.gave[1] > 0.5;
        let lifts = self.body.plate_lift() / radius;
        self.up = if lifts > LIFTS { self.up + dt } else { 0. };
        if self.pit.1 > -radius && self.body.tree.dbh > 0. {
            let raised = self.body.raised(LOOSE);
            if self.clod.is_none()
                && let Some((way, _)) = raised
            {
                self.pit.0 = way;
            }
            // All of it once it has left, and else from the side that rises to where it still
            // lies in the ground. It never goes back, or a plate that rocks would close and
            // open the pit with each swing.
            let way = self.pit.0;
            let to = match raised {
                _ if !rooted => -radius,
                Some((up, from)) if up.dot(way) > 0.5 => from.max(-radius),
                _ => f64::INFINITY,
            };
            let begins = !rooted || self.clod.is_some() || (self.up > HANGS && gave);
            let from = self.pit.1.min(radius);
            if begins && (to < from - SLICE || (to <= -radius && from > to)) {
                let part = land.lift_where(home, radius, depth, |x, z| {
                    let at = dvec3(x, 0., z).dot(way);
                    // The last slice has no end, for cells at the edge lie a little beyond.
                    (at < from || from >= radius) && (at >= to || to <= -radius)
                });
                self.pit.1 = to;
                self.dug += part.soil.iter().sum::<f64>();
                let clod = match self.clod.take() {
                    Some(clod) => joined(clod, part),
                    None => part,
                };
                if to <= -radius {
                    self.body.weigh(clod.mass());
                }
                self.clod = Some(clod);
            }
        }
        let Some(clod) = &mut self.clod else { return };
        if rooted || clod.mass() < 1. {
            return;
        }
        let foot = self.body.at;
        let speed = self.body.speed.length();
        let at = self.origin.translated(foot.to_array());
        let s = land.sample(at);
        let past = if s.water > 0.5 * radius {
            let [x, z] = s.flow;
            (dvec3(x, 0., z) - self.body.speed).length() / WASHES_OFF
        } else if foot.y - s.height < 1.2 * radius {
            speed / RUBS_OFF
        } else {
            0.
        };
        if past * dt > 1e-5 {
            self.loose += past * dt;
        }
        if self.loose > 0.05 {
            let part = clod.split(1. - (-self.loose).exp());
            self.loose = 0.;
            land.lay(part, at, radius);
            let rest = clod.mass();
            self.body.weigh(rest);
        }
    }

    /// Its plate has come to rest where it grew, so its soil fills the pit again. Not before,
    /// or a plate that rocks would close and open the ground with each swing.
    pub fn fill(&mut self, land: &mut Land) {
        let back = |r: f64| self.body.plate_lift() / r < 0.3 * LIFTS;
        if let Some(plate) = &self.body.plate
            && plate.roots.is_some()
            && back(plate.radius)
            && let Some(clod) = self.clod.take()
        {
            land.lay_back(clod, self.place(plate.home), plate.radius);
            (self.pit.1, self.dug) = (f64::INFINITY, 0.);
        }
    }

    /// Force a root-grip recomputation on the next step (e.g. after `set_hold`).
    pub fn mark_roots_dirty(&mut self) {
        self.roots_dirty = true;
        self.looked = f64::INFINITY;
    }

    /// Somebody digs at its roots, or water comes to them. Twice a second is
    /// enough.
    pub fn regrow(&mut self, land: &Land, dt: f64, grip: f64) {
        self.looked += dt;
        if (!self.roots_dirty && self.looked < 0.5) || self.clod.is_some() || !self.body.is_rooted()
        {
            return;
        }
        self.looked = 0.;
        let home = self.body.plate.as_ref().expect("roots").home;
        let at = self.place(home);
        if self.roots_dirty || land.stamp(at.cell.map(|c| c >> 4)) > self.stamp {
            self.roots_dirty = false;
            self.stamp = land.serial();
            let gravity = self.body.gravity();
            self.body
                .regrow(site::roots(land, &self.body.tree, at, gravity, grip));
        }
    }
    /// A stretch of a stem as another tree finds it, half as long as this, m. Wood that is
    /// pressed across its grain gives 10 N/mm² times its thickness (Lundström 2009), and two of
    /// them half of that.
    pub fn bar(half: f64, radius: f64, crushes: f64, springs: f64, grip: f64) -> Shape {
        let inner = (half - radius).max(0.);
        Shape {
            form: Form::Round {
                low: -inner * DVec3::Y,
                high: inner * DVec3::Y,
                radius,
            },
            turn: DQuat::IDENTITY,
            stiff: 0.5 * crushes * 2. * radius,
            springs,
            grip,
        }
    }
    /// Something else pulls at it from now on, m/s².
    pub fn weighs(&mut self, land: &Land, gravity: f64, grip: f64) {
        (self.next, self.stood) = (None, 0.);
        self.body.feel(gravity);
        if let Some(plate) = self.body.plate.as_ref().filter(|p| p.roots.is_some()) {
            let roots = site::roots(land, &self.body.tree, self.place(plate.home), gravity, grip);
            self.body.regrow(roots);
        }
    }

    /// Whether it has stood through, and is left alone from now on.
    fn is_calm(&self) -> bool {
        self.sawing.is_none() && self.stands() && self.alone > HOLDS
    }
    /// Whether it has nothing left on it that the wind could seize.
    fn is_stump(&self) -> bool {
        let bare = |l: &Link| l.limbs.count == 0.;
        self.body.span()[1] < self.body.tree.height && self.body.links.iter().all(bare)
    }
    /// What `gust` and `sways` are after a time.
    pub(super) fn felt(&self, dt: f64) -> [f64; 2] {
        let to = if self.is_calm() { 0. } else { 1. };
        let ramp = if self.blown { SEIZES } else { RAMP };
        let gust = self.gust + (to - self.gust).clamp(-dt / RAMP, dt / ramp);
        let to = if self.stands() { 1. - gust } else { 0. };
        let sways = self.sways + (to - self.sways).clamp(-dt / FADES, dt / FADES);
        [gust, sways]
    }
    /// Note how the tick went. True once it has lain or stood still for a second.
    pub fn rest(&mut self, dt: f64, held: bool) -> bool {
        // One that lies has nothing that could bring it down any more.
        let lies = !self.stands() && self.body.lean() > 1.;
        // Where little pulls at it, it stops for longer before it goes on.
        let slower = (STANDARD_GRAVITY / self.body.gravity()).sqrt().max(1.);
        let (slow, long) = if lies { (LIES[0], LIES[1]) } else { (0.01, 1.) };
        let long = slower * long;
        self.still = match (self.body.slower(slow) && !held, lies) {
            (true, _) => self.still + dt,
            (_, true) if !held => (self.still - JOLTS * dt).max(0.),
            _ => 0.,
        };
        self.alone = if held { 0. } else { self.alone + dt };
        [self.gust, self.sways] = self.felt(dt);
        for broke in self.breaks.iter_mut().flatten() {
            broke.age += dt;
        }
        let calm = self.is_calm() && self.gust == 0.;
        let seized = self.blown && self.gust < 1. && self.stands();
        self.body.calm(match (calm, seized) {
            (true, _) => CALM,
            (_, true) => SEIZED,
            _ => 1.,
        });
        let settles = !self.stands() || !self.mates.is_empty() || self.gust == 0.;
        let now = self.body.joints();
        let (was, stays) = &mut self.stays;
        let far = |(a, b): (&DVec3, &DVec3)| a.distance(*b) > DRIFTS[0];
        if held || !settles || was.len() != now.len() || was.iter().zip(&now).any(far) {
            (*was, *stays) = (now, 0.);
        } else {
            *stays += dt;
        }
        let trembles = settles && *stays > slower * DRIFTS[1];
        let bare = self.is_stump();
        trembles || (self.still > long && (!self.stands() || bare || self.gust == 0.))
    }
    /// From now on only what changes around it wakes it.
    pub fn sleep(&mut self, land: &Land) {
        let around = match &self.body.plate {
            Some(p) if p.roots.is_some() => {
                let r = 0.6 * p.radius;
                let ways = [DVec3::X, -DVec3::X, DVec3::Z, -DVec3::Z];
                ways.map(|w| p.home + r * w).to_vec()
            }
            _ => {
                let ends = self.body.joints();
                vec![ends[0], ends[ends.len() / 2], ends[ends.len() - 1]]
            }
        };
        let around: Vec<_> = around.into_iter().map(|p| self.place(p)).collect();
        // It has lain here before, and what came since did not move it.
        let near =
            |(s, at): (&Seen, &Location)| DVec3::from_array(at.relative_to(s.at)).length() < STIR;
        let again = self.seen.len() == around.len() && self.seen.iter().zip(&around).all(near);
        if again {
            self.seen.iter_mut().for_each(|s| s.see(state(land, s.at)));
        } else {
            self.seen = around.into_iter().map(|at| Seen::new(at, land)).collect();
        }
        self.asleep = true;
    }
    /// Whether the ground or the water around a sleeper have changed.
    pub fn stirs(&mut self, land: &Land) -> bool {
        let stirs = self.seen.iter().any(|s| s.differs(state(land, s.at)));
        if stirs {
            self.seen.iter_mut().for_each(|s| s.see(state(land, s.at)));
        }
        stirs
    }
}
/// The bed below a spot, for as long as neither has moved.
#[derive(Clone, Copy)]
struct Felt {
    at: DVec3,
    /// The last change of the ground there that it knows of.
    stamp: u64,
    bed: Bed,
}
impl Felt {
    /// How far a spot may move over its bed, m.
    const MOVES: f64 = 0.02;
    /// How much deeper a spot that has not moved is in the bed that it has now, m.
    fn rose(&self, at: DVec3, now: &Bed) -> Option<f64> {
        let deep = |bed: &Bed| (bed.at - at).dot(bed.normal);
        ((at - self.at).with_y(0.).length() < Self::MOVES).then(|| deep(now) - deep(&self.bed))
    }
    fn holds(&self, at: DVec3, stamp: u64) -> bool {
        self.stamp == stamp && (at - self.at).with_y(0.).length() < Self::MOVES
    }
}
/// Two clods as one.
fn joined(a: Clod, b: Clod) -> Clod {
    let volume = |c: &Clod| c.soil.iter().sum::<f64>();
    let (own, more) = (volume(&a), volume(&b));
    let mean = |x: f64, y: f64| (own * x + more * y) / (own + more).max(1e-12);
    Clod {
        soil: std::array::from_fn(|k| a.soil[k] + b.soil[k]),
        water: a.water + b.water,
        moisture: mean(a.moisture, b.moisture),
        turf: std::array::from_fn(|k| mean(a.turf[k], b.turf[k])),
    }
}
fn state(land: &Land, at: Location) -> [f64; 4] {
    let s = land.glance(at);
    let [x, z] = if s.water > FILM { s.flow } else { [0.; 2] };
    [s.height, s.water, x, z]
}
/// What a contact does to the ground. None where it stands on something else.
fn load(touch: &Touch, shift: DVec3, ground: &dyn oxel_systems::ground::Ground) -> Option<Contact> {
    let at = touch.at + shift;
    let bed = ground.sample(at.x, at.z);
    let normal = DVec3::from_array(bed.normal);
    let force = touch.gave.dot(normal) / touch.long;
    if force <= 0. || at.y - bed.height > 0.1 + touch.size[1] {
        return None;
    }
    // Twigs and leaves that press no mark into the soil only lean on it.
    let [length, width] = touch.size;
    let pressure = force / (length * width);
    let sinks = || ground.strength(at.x, at.z, pressure, width);
    if bed.snow_depth < FILM && sinks().is_some_and(|s| s.sinkage < MARKS) {
        return None;
    }
    let flat = |v: DVec3| v - v.dot(normal) * normal;
    let slip = flat(touch.speed);
    let across = flat(DVec3::X).normalize();
    let forward = flat(touch.along).normalize_or(slip.normalize_or(across));
    Some(Contact {
        point: at.to_array(),
        normal: bed.normal,
        forward: forward.to_array(),
        impulse: (-touch.gave).to_array(),
        normal_load: force,
        pressure,
        slip_speed: slip.dot(forward),
        lateral_speed: slip.dot(normal.cross(forward)),
        hub_speed: slip.length(),
        length,
        width,
        dt: touch.long,
        ..Contact::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How often water of such a depth wakes a sleeper, that then lies as before.
    fn wakes(depth: impl Fn(f64) -> f64) -> usize {
        let is = |i: i32| [0., depth(f64::from(i)), 0., 0.];
        let mut seen = Seen {
            at: Location::default(),
            past: [is(0); 2],
        };
        let woke = |i: &i32| {
            let woke = seen.differs(is(*i));
            if woke {
                seen.see(is(*i));
            }
            woke
        };
        (0..1000).filter(woke).count()
    }
    /// A trunk in a pond woke in every trough, a second in five, for as long as the
    /// water swung.
    #[test]
    fn a_swing_wakes_a_sleeper_once_and_a_flood_again_and_again() {
        assert_eq!(wakes(|t| 1.3 + 0.018 * (0.3 * t).cos()), 1);
        assert!(wakes(|t| 1.3 + 0.001 * t) >= 16);
        // It bobs in such waves.
        assert!(wakes(|t| 1.3 + 0.05 * (0.3 * t).cos()) > 50);
    }
}
