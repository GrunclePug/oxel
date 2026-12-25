//! A tree that something moved, or a part of one, between its body and the
//! ground.
use super::{
    drawn::{Bow, Edge},
    site::{self, FILM},
};
use crate::{
    around::{Around, Bed},
    grove::Name,
    math::*,
    moving::{Moving, Touch},
    species::Tree,
};
use terrain::{CELL, Clod, Contact, Land, Location, Plate};
use terrain_systems::{Air, Field, Slot, Time};

/// The edge of a plate has risen by this share of its radius once its soil has
/// come out of the ground for good.
const LIFTS: f64 = 0.25;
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
/// Time in which the drawn sway of a stem leaves a tree that no longer stands, s.
const FADES: f64 = 0.5;
/// A tree that still stands this long after the last touch is left alone, s.
const HOLDS: f64 = 12.;
/// Damping of a tree that has stood through, over its own. It brings the tree to
/// rest in a few seconds, so that it can be a stem again. What it did before
/// that is untouched.
const CALM: f64 = 8.;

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
#[derive(Clone, Copy, Debug, Default)]
pub struct Canopy {
    /// Height of its tallest trees, m.
    top: f64,
    /// How fast the wind falls below that: by a factor of e over the height of
    /// the canopy at 1. A lone tree has 0.
    thick: f64,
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
    pub body: Moving,
    /// Its metres count from here. Heights are elevations.
    pub origin: Location,
    /// What it took out of its pit.
    pub clod: Option<Clod>,
    /// What [`crate::Roots::gave`] said last, while it had roots in the ground.
    pub(super) gave: [f64; 2],
    /// Share of the clod that is due to fall off.
    loose: f64,
    /// The piece on whose end this one still stands.
    pub perch: Option<Slot>,
    /// The stand in which it grew.
    pub canopy: Canopy,
    /// Share of the wind that it feels, and of the sway of a stem that pictures
    /// add to what it does itself.
    pub gust: f64,
    sways: f64,
    /// Seconds since anything but wind and water touched it, and since it was
    /// last seen moving.
    pub alone: f64,
    pub still: f64,
    /// Fastest wind that it has stood, m/s.
    pub stood: f64,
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
    pub draw: Draw,
    /// Its lower and its upper end.
    pub ends: [Edge; 2],
    pub bow: Bow,
}
impl Piece {
    pub fn new(name: Name, seed: u64, yaw: f64, body: Moving, origin: Location) -> Self {
        let tree = body.tree;
        Self {
            name,
            seed,
            yaw,
            body,
            origin,
            clod: None,
            gave: [0.; 2],
            loose: 0.,
            perch: None,
            canopy: Canopy::default(),
            gust: 0.,
            sways: 1.,
            alone: 0.,
            still: 0.,
            stood: 0.,
            asleep: false,
            seen: vec![],
            due: 0.,
            owes: 0.,
            next: None,
            stamp: 0,
            looked: 0.,
            draw: Draw(seed),
            ends: Default::default(),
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
            ..Self::new(self.name, self.seed, self.yaw, top, self.origin)
        }
    }
    pub fn wake(&mut self) {
        (self.asleep, self.still, self.alone) = (false, 0., 0.);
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
            let (mut bed, flow) = site::bed(&land.sample(there), p);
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
            } else if p.y - bed.at.y < 1. + link.limbs.longest() {
                close.push(i);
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
            land.meet(self.place(middle), |ground, chart| {
                let shift = DVec3::from_array(origin.relative_to(chart));
                for i in close {
                    site::soften(&mut beds[i], &*ground, spots[i] + shift);
                }
            });
        }
        self.stood = stood;
        if !on_perch {
            self.perch = None;
        }
        Around::from(beds, water, wind)
    }

    /// Give the ground and the water what they gave to it since the last time,
    /// the other way round. Returns what the ground had given.
    pub fn hand(&mut self, land: &mut Land) -> DVec3 {
        let dt = std::mem::take(&mut self.due);
        if dt == 0. {
            return DVec3::ZERO;
        }
        let (middle, _) = self.middle();
        let origin = self.origin;
        let body = &self.body;
        // Roots pull at soil that they do not leave a mark on.
        let borne = body.books.roots + body.books.ground;
        let mut held = -body.books.roots;
        let mut left = DVec3::ZERO;
        let ends = body.joints();
        land.meet(self.place(middle), |ground, chart| {
            let shift = DVec3::from_array(origin.relative_to(chart));
            for touch in body.touches() {
                match load(touch, shift, &*ground, dt) {
                    Some(contact) => ground.apply(contact),
                    None => held -= touch.gave,
                }
            }
            for (link, ends) in body.links.iter().zip(ends.windows(2)) {
                if link.wet == DVec3::ZERO {
                    continue;
                }
                // One cell of water takes only so much, so all along the stem
                // get their share.
                let parts = ((link.long / CELL).ceil()).clamp(1., 16.);
                let give = -link.wet.with_y(0.) / parts;
                for k in 0..parts as usize {
                    let at = ends[0].lerp(ends[1], (k as f64 + 0.5) / parts) + shift;
                    left += give - DVec3::from_array(ground.stir(at.to_array(), give.to_array()));
                }
                held -= link.wet * DVec3::Y;
            }
        });
        land.anchor(held.to_array());
        self.body.push(left);
        self.body.begin();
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
        let lifts = self.body.plate_lift() / radius;
        let Some(clod) = &mut self.clod else {
            if self.body.tree.dbh > 0. && (lifts > LIFTS || !rooted) {
                let clod = land.lift(home, radius, depth);
                self.body.weigh(clod.mass());
                self.clod = Some(clod);
            }
            return;
        };
        if rooted {
            if lifts < 0.3 * LIFTS {
                land.lay(*clod, home, radius);
                self.clod = None;
            }
            return;
        }
        if clod.mass() < 1. {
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

    /// Somebody digs at its roots, or water comes to them. Twice a second is
    /// enough.
    pub fn regrow(&mut self, land: &Land, dt: f64) {
        self.looked += dt;
        if self.looked < 0.5 || self.clod.is_some() || !self.body.is_rooted() {
            return;
        }
        self.looked = 0.;
        let home = self.body.plate.as_ref().expect("roots").home;
        let at = self.place(home);
        if land.stamp(at.cell.map(|c| c >> 4)) > self.stamp {
            self.stamp = land.serial();
            self.body.regrow(site::roots(land, &self.body.tree, at));
        }
    }

    /// Whether it has stood through, and is left alone from now on.
    fn is_calm(&self) -> bool {
        self.stands() && self.alone > HOLDS
    }
    /// What `gust` and `sways` are after a time.
    pub(super) fn felt(&self, dt: f64) -> [f64; 2] {
        let to = if self.is_calm() { 0. } else { 1. };
        let gust = self.gust + (to - self.gust).clamp(-dt / RAMP, dt / RAMP);
        let to = if self.stands() { 1. - gust } else { 0. };
        let sways = self.sways + (to - self.sways).clamp(-dt / FADES, dt / FADES);
        [gust, sways]
    }
    /// Note how the tick went. True once it has lain or stood still for a second.
    pub fn rest(&mut self, dt: f64, held: bool) -> bool {
        let still = self.body.still() && !held;
        self.still = if still { self.still + dt } else { 0. };
        self.alone = if held { 0. } else { self.alone + dt };
        [self.gust, self.sways] = self.felt(dt);
        let calm = self.is_calm() && self.gust == 0.;
        self.body.calm(if calm { CALM } else { 1. });
        self.still > 1. && (!self.stands() || self.gust == 0.)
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
fn state(land: &Land, at: Location) -> [f64; 4] {
    let s = land.sample(at);
    let [x, z] = if s.water > FILM { s.flow } else { [0.; 2] };
    [s.height, s.water, x, z]
}
/// What a contact does to the ground. None where it stands on something else.
fn load(
    touch: &Touch,
    shift: DVec3,
    ground: &dyn terrain_systems::ground::Ground,
    dt: f64,
) -> Option<Contact> {
    let at = touch.at + shift;
    let bed = ground.sample(at.x, at.z);
    let normal = DVec3::from_array(bed.normal);
    let force = touch.gave.dot(normal) / dt;
    if force <= 0. || at.y - bed.height > 0.1 + touch.size[1] {
        return None;
    }
    let flat = |v: DVec3| v - v.dot(normal) * normal;
    let slip = flat(touch.speed);
    let across = flat(DVec3::X).normalize();
    let forward = flat(touch.along).normalize_or(slip.normalize_or(across));
    let [length, width] = touch.size;
    Some(Contact {
        point: at.to_array(),
        normal: bed.normal,
        forward: forward.to_array(),
        impulse: (-touch.gave).to_array(),
        normal_load: force,
        pressure: force / (length * width),
        slip_speed: slip.dot(forward),
        lateral_speed: slip.dot(normal.cross(forward)),
        hub_speed: slip.length(),
        length,
        width,
        dt,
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
