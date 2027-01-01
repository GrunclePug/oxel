//! A row keeps its number across parking, changing craft and reconnecting.
//! Solver slots and connections only mean something in the current process.
mod boarding;
mod bumps;
#[cfg(test)]
mod distance;
pub mod impact;
#[cfg(test)]
mod lone;
mod motorcycle;
mod passenger;
mod timber;
use super::*;
use crate::{GuestRow, Kind, Map, Pose, SEATS};
use glam::DQuat;
use oxel_boat::Boat;
use oxel_bodies::{
    Bodies,
    bumps::{Bumps, Mover},
};
use oxel_ground::systems::{Push, Span, Time, state};
use oxel_vehicle::traffic::Traffic;
use oxel_walker::{Intent, Person};
use serde::{Deserialize, Serialize};
use timber::Wood;

#[derive(Clone, Copy, Serialize, Deserialize)]
struct Tag {
    kind: Kind,
    owner: Option<u8>,
}

struct Entry {
    tag: Tag,
    driver: Option<u8>,
    actor: Actor,
    shapes: bumps::Shapes,
    aboard: Option<passenger::Place>,
    motion: boarding::Motion,
    finish: Option<crate::Finish>,
    asleep: bool,
}

enum Actor {
    Rig(Box<Rig>),
    Boat(Box<Boat>),
    Feet(Box<Person>),
    Wood(Box<Wood>),
}

impl Actor {
    fn guest(&mut self) -> Option<&mut (dyn Guest + Send)> {
        match self {
            Self::Rig(v) => Some(v.as_mut()),
            Self::Boat(v) => Some(v.as_mut()),
            Self::Feet(v) => Some(v.as_mut()),
            Self::Wood(_) => None, // Bodies already advances it in this Domain.
        }
    }
    fn pose(&self, bodies: &Bodies, world: &Domain) -> Pose {
        let mut hubs = Vec::new();
        let mut squat = [0; 2];
        let (at, turn, velocity, asleep) = match self {
            Self::Rig(v) => return v.picture(),
            Self::Boat(b) => {
                let p = b.pose();
                (p.at, p.turn, p.velocity.to_array(), b.rests())
            }
            Self::Feet(p) => {
                hubs = p.falling_joints();
                squat = p
                    .heaving()
                    .map_or(squat, |v| v.map(|x| (100. * x).round() as u8));
                (p.at(), DQuat::from_rotation_y(p.yaw()), p.velocity(), false)
            }
            Self::Wood(w) => return w.pose(bodies, world),
        };
        Pose {
            at,
            turn: turn.to_array(),
            velocity,
            stand: 0,
            hubs,
            squat,
            asleep,
        }
    }

    fn brake(&mut self) {
        match self {
            Self::Rig(v) => v.brake(),
            Self::Boat(b) => {
                b.crew(Default::default());
                b.controls.throttle = 0.;
                b.controls.wheel = 0.;
            }
            Self::Feet(p) => p.intent = Intent::default(),
            Self::Wood(_) => {}
        }
    }

    fn steer(&mut self, seat: u8, input: Input) -> Result<()> {
        let c = input.drive;
        match self {
            Self::Rig(v) => v.drive(seat.into(), c)?,
            Self::Boat(b) => {
                b.controls.throttle = if c.brake {
                    let speed = b.gauges().speed;
                    if speed.abs() > 0.4 {
                        (-0.6 * speed).clamp(-1., 1.)
                    } else {
                        0.
                    }
                } else {
                    c.throttle
                };
                b.controls.wheel = c.steer;
                b.controls.tilt = (b.controls.tilt
                    + f64::from(input.lift) * DT * f64::from(steps(input.film)) / 3.)
                    .clamp(0., 1.);
            }
            Self::Feet(p) => {
                let [yaw, down] = input.look;
                p.intent = Intent {
                    jump: input.jump,
                    crouch: input.crouch,
                    ..Intent::from_view(c.throttle, c.steer, [yaw, -down])
                };
                p.request_run(input.run);
            }
            Self::Wood(_) => anyhow::bail!("a prop has no controls"),
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
struct List {
    map: Map,
    tags: Vec<Tag>,
}

pub(super) struct Roster {
    map: Map,
    entries: Vec<Entry>,
    bodies: Bodies,
    collisions: Bumps<usize>,
    decks: Vec<oxel_walker::Deck>,
    fixtures: Vec<oxel_ground::systems::Slot>,
    dirty: bool,
    traffic: Traffic,
    guides: [Option<motorcycle::Lead>; SEATS],
    impacts: [oxel_walker::motorcycle::Impact; SEATS],
}

impl Roster {
    pub fn new(map: Map, world: &mut Domain) -> Self {
        Self {
            map,
            entries: vec![],
            bodies: Bodies::join(world),
            collisions: Bumps::default(),
            decks: vec![],
            fixtures: vec![],
            dirty: true,
            traffic: Traffic::default(),
            guides: [None; SEATS],
            impacts: [Default::default(); SEATS],
        }
    }

    fn add(&mut self, tag: Tag, actor: Actor) -> usize {
        let id = self.entries.len();
        self.entries.push(Entry {
            tag,
            driver: None,
            finish: None,
            shapes: bumps::Shapes::default(),
            aboard: None,
            motion: Default::default(),
            actor,
            asleep: false,
        });
        self.dirty = true;
        id
    }

    pub(super) fn line_up(&mut self, world: &Domain, seat: u8, kind: Kind, [x, z]: [f64; 2]) {
        let id = self.entries.len();
        let mut at = Location::new(x, 0., z);
        at.local[1] = world.sample(at).height;
        let actor = Rig::on_map(seat.into(), at, first(id), kind.build().expect("road test"));
        self.add(
            Tag {
                owner: Some(seat),
                kind,
            },
            Actor::Rig(Box::new(actor)),
        );
    }

    pub(super) fn rolling_start(&mut self, speed: f64) {
        for e in &mut self.entries {
            if let Actor::Rig(v) = &mut e.actor {
                v.body.velocity[2] = speed;
                for w in &mut v.body.wheels {
                    w.velocity[2] = speed;
                    w.omega = speed / (w.mount.tyre.radius - w.deflection);
                }
            }
        }
    }

    fn spawn(&mut self, world: &mut Domain, seat: u8, kind: Kind) -> Result<usize> {
        let id = self.entries.len();
        let x = if seat.is_multiple_of(2) { -1.8 } else { 1.8 };
        let line = f64::from(seat / 2);
        let mut at = match (self.map, kind) {
            (Map::Lake, Kind::Boat) => Location::new(2. * x, 0., 22. + line * 14.),
            (Map::Lake, Kind::Skiff) => Location::new(5. * x, 0., 22. + line * 14.),
            (Map::Lake, _) => Location::new(x, 0., -4. - line * 6.),
            (Map::Grounds, _) => mud(x, 24. + line * 8.),
        };
        if let Some(previous) = self.current(seat)
            && !kind.boat()
        {
            let old = &self.entries[previous];
            if !old.tag.kind.boat() {
                at = old.actor.pose(&self.bodies, world).at.translated([
                    if x < 0. { -3. } else { 3. },
                    0.,
                    0.,
                ]);
            }
        }
        // Start by the last section of the Lake jetty. Other skiffs
        // keep clear on alternate sides and farther down the lake.
        if let Some(end) = self.decks.last() {
            if kind == Kind::Skiff {
                at = end
                    .at
                    .translated([-x.signum() * 3.15, 0., 1.85 + line * 7.]);
            } else if kind == Kind::Person {
                at = end.at.translated([x.signum() * 0.4, 0., -4.5 - line * 1.1]);
            }
        }
        let surface = world.sample(at);
        at.local[1] = surface.height;
        let actor = match kind {
            Kind::Boat | Kind::Skiff => {
                ensure!(
                    self.map == Map::Lake && surface.water > 1.,
                    "no water at berth"
                );
                at.local[1] += surface.water;
                Actor::Boat(Box::new(if kind == Kind::Skiff {
                    oxel_boat::skiff::Design::example().launch(at, 0.)
                } else {
                    Boat::landing_craft(at, 0.)
                }))
            }
            Kind::Person => {
                if let Some(y) = self
                    .decks
                    .iter()
                    .find_map(|deck| deck.top([0., 10., 0.], at, 0.))
                {
                    at = at.translated([0., y.0, 0.]);
                }
                let mut p = Person::new(at, 0.);
                p.prints = first(id);
                p.decks.clone_from(&self.decks);
                Actor::Feet(Box::new(p))
            }
            _ => {
                let build = kind.build().context("unknown craft")?;
                Actor::Rig(Box::new(Rig::on_map(
                    usize::from(seat),
                    at,
                    first(id),
                    build,
                )))
            }
        };
        self.add(
            Tag {
                kind,
                owner: Some(seat),
            },
            actor,
        );

        if kind == Kind::Skiff && !self.decks.is_empty() {
            self.place_wood(world, at.translated([0., 0., 4.]));
        }
        Ok(id)
    }

    fn current(&self, seat: u8) -> Option<usize> {
        self.entries.iter().position(|e| e.driver == Some(seat))
    }

    pub fn release(&mut self, seat: u8, world: &mut Domain) {
        if let Some(i) = self.current(seat) {
            self.impacts[usize::from(seat)] = Default::default();
            self.let_go(seat);
            self.drop_wood(seat, world, false);
            if let Some(person) = self.person(seat) {
                self.entries[person].motion = Default::default();
            }
            let e = &mut self.entries[i];
            e.driver = None;
            e.motion = Default::default();
            e.actor.brake();
            if let Actor::Rig(v) = &mut e.actor {
                v.abandon();
            }
            self.dirty = true;
        }
    }

    pub fn brake(&mut self, seat: u8) {
        if let Some(i) = self.current(seat) {
            self.let_go(seat);
            self.entries[i].actor.brake();
            self.entries[i].motion.orders = Default::default();
            if let Some(person) = self.person(seat)
                && self.entries[person].motion.recovery.is_some()
            {
                self.entries[person].actor.brake();
            }
        }
    }

    pub fn apply(&mut self, world: &mut Domain, seat: u8, input: Input) -> Result<Location> {
        let previous = self.current(seat);
        let mut kind = input
            .craft
            .or_else(|| previous.map(|i| self.entries[i].tag.kind))
            .unwrap_or(Kind::Pickup);
        if let Some(on) = previous
            && kind != self.entries[on].tag.kind
            && self.lies_down(seat, kind)
        {
            // It comes out of where nobody can pick it up. Elsewhere they have to, so they
            // go on as what they are.
            self.rescue(seat, world);
            if self.lies_down(seat, kind) {
                kind = self.entries[on].tag.kind;
            }
        }
        if kind == Kind::Motorcycle
            && let Some(id) = previous
            && let Actor::Feet(who) = &self.entries[id].actor
            && who.lies()
        {
            let at = who.at();
            // They still ask for the saddle when they press the key that gets them out.
            if matches!(input.action, Some(crate::Action::Rescue)) {
                self.gets_up(seat, world);
                self.rescue(seat, world);
                return Ok(self.location(id, world).at);
            }
            return Ok(at);
        }
        // A client keeps requesting the new craft until the host has
        // transferred the seat. Keep the two feet on the bike while braking
        // and lowering the stand. A dropped machine cannot use its stand.
        if let Some(i) = previous
            && kind != self.entries[i].tag.kind
            && let Actor::Rig(bike) = &mut self.entries[i].actor
            && !bike.ready_to_leave()
        {
            if let Some((on, finish)) = input.finish
                && on == self.entries[i].tag.kind
            {
                self.entries[i].finish = Some(finish);
            }
            return Ok(self.location(i, world).at);
        }
        let new_id = self.entries.len();
        let id = match self
            .entries
            .iter()
            .position(|e| e.tag.owner == Some(seat) && e.tag.kind == kind)
        {
            Some(i) => i,
            None => self.spawn(world, seat, kind)?,
        };
        if previous != Some(id) {
            let mut off = None;
            let from_skiff = previous.is_some_and(|i| self.entries[i].tag.kind == Kind::Skiff);
            if let Some(person) = self.person(seat)
                && self.entries[person]
                    .aboard
                    .is_none_or(|(boat, _)| boat != id)
                && (previous.is_some()
                    || kind != Kind::Person
                    || self.entries[person]
                        .aboard
                        .is_some_and(|(_, place)| place == 0))
            {
                self.disembark(person, false);
                self.entries[person].motion = Default::default();
            }
            if kind == Kind::Skiff {
                let person = match self.person(seat) {
                    Some(i) => i,
                    None => self.spawn(world, seat, Kind::Person)?,
                };
                self.entries[person].aboard = Some((id, 0));
                self.dirty = true;
            }
            // A passenger's inactive pedestrian row is parked off the
            // solver. On dismount reuse the row beside the current vehicle.
            if kind == Kind::Person
                && self.entries[id].aboard.is_none()
                && !from_skiff
                && let Some(was) = previous
            {
                let origin = self.entries[was].actor.pose(&self.bodies, world);
                let stands = self.stands(was);
                let mut yaw = 0.;
                let turn = DQuat::from_array(origin.turn);
                let step = if let Some(side) = stands {
                    // They stand there with their hands on it, on the other side where there is
                    // no room on this one.
                    let way = turn * glam::DVec3::Z;
                    let heading = libm::atan2(way.x, way.z);
                    let room = self.room_beside(world, id, origin.at, heading, side);
                    off = room.map(|(side, _)| side);
                    let side = off.unwrap_or(side);
                    yaw = heading - side * std::f64::consts::FRAC_PI_2;
                    let left = glam::DVec3::Y.cross(way);
                    let near = left.normalize_or(glam::DVec3::X) * (0.75 * side);
                    room.map_or(near, |(_, at)| at.relative_to(origin.at).into())
                } else if self.entries[was].tag.kind == Kind::Motorcycle {
                    // A bar can be on the ground. Step out horizontally
                    // on that side to get the lower hand under it.
                    let left = turn * glam::DVec3::X;
                    let forward = turn * glam::DVec3::Z;
                    let out = glam::DVec3::Y
                        .cross(forward)
                        .try_normalize()
                        .unwrap_or(glam::DVec3::X);
                    out * if left.y > 0.5 { -1.1 } else { 1.1 }
                } else {
                    turn * glam::DVec3::X * if seat.is_multiple_of(2) { -1.8 } else { 1.8 }
                };
                let mut at = origin.at.translated(step.to_array());
                let bed = world.sample(at);
                at.local[1] = bed.height + bed.water;
                if let Actor::Feet(person) = &mut self.entries[id].actor {
                    person.relocate(at, yaw);
                }
            }
            if kind == Kind::Person && id == new_id && self.decks.is_empty() {
                let feet = self.entries[id].actor.pose(&self.bodies, world).at;
                self.place_wood(world, feet);
            }
            self.release(seat, world);
            let e = &mut self.entries[id];
            if let Actor::Rig(v) = &mut e.actor {
                v.take(seat.into(), Keys::Owner)?;
            }
            e.driver = Some(seat);
            if let Some(was) = previous
                && self.stands(was).is_some()
            {
                if kind == Kind::Person {
                    self.parts(seat, was, id, off);
                } else {
                    self.drops(was);
                }
            }
        }
        if let Some((on, f)) = input.finish {
            // Only the guest driven before or after this command belongs
            // to the sender. A repeated dismount cannot stain the person.
            if on == kind {
                self.entries[id].finish = Some(f);
            } else if let Some(old) = previous
                && self.entries[old].tag.kind == on
            {
                self.entries[old].finish = Some(f);
            }
        }
        if kind == Kind::Person
            && let Some(was) = previous
            && self.entries[was].tag.kind == Kind::Motorcycle
        {
            self.entries[id].finish = self.entries[was].finish.map(crate::Finish::dismounted);
        }
        if matches!(input.action, Some(crate::Action::Rescue)) {
            self.gets_up(seat, world);
            self.rescue(seat, world);
        } else if kind == Kind::Person
            && let Some(action) = input.action
        {
            match action {
                crate::Action::Grab
                    if self.entries[id].aboard.is_none() && self.grasp(seat, id) => {}
                crate::Action::Enter => self.embark(world, id, seat),
                crate::Action::Exit => self.disembark(id, false),
                _ if self.entries[id].aboard.is_none() => {
                    let at = self.location(id, world).at;
                    self.handle(world, seat, at, action);
                }
                _ => {}
            }
        }
        if kind == Kind::Skiff
            && let Some(i) = self.person(seat)
            && self.entries[i].motion.recovery.is_some()
        {
            self.entries[i].actor.steer(seat, input)?;
        }
        self.direct(seat, input.drive);
        let e = &mut self.entries[id];
        e.motion.orders = input.crew;
        if e.aboard.is_none() {
            e.actor.steer(seat, input)?;
        }
        Ok(self.location(id, world).at)
    }

    pub fn attach(&mut self, world: &mut Domain) {
        self.collisions.attach(world);
    }

    fn register(&mut self, world: &mut Domain) {
        self.collisions.meet(
            world,
            self.entries
                .iter_mut()
                .enumerate()
                .filter(|(_, e)| e.present())
                .map(|(id, e)| (id, e as &mut (dyn Mover + Send))),
        );
    }

    // Plan before Domain asks for wheel supports. A player is always
    // served at full detail, even when every other driver is far away.
    fn plan(&mut self) -> Option<Location> {
        let mut players = [(Location::ZERO, [0.; 3]); SEATS];
        let mut n = 0;
        for entry in &self.entries {
            if entry.driver.is_none() {
                continue;
            }
            // The walker itself stays parked at the jetty until dismount.
            let actor = entry
                .aboard
                .map_or(&entry.actor, |(boat, _)| &self.entries[boat].actor);
            players[n] = match actor {
                Actor::Rig(r) => (r.at(), r.body.velocity),
                Actor::Feet(p) => (p.at(), p.velocity()),
                Actor::Boat(b) => {
                    let pose = b.pose();
                    (pose.at, pose.velocity.to_array())
                }
                Actor::Wood(_) => continue,
            };
            n += 1;
        }
        let mut candidates = self.entries.iter_mut().filter_map(|e| match &mut e.actor {
            Actor::Rig(r) => r.candidate(),
            _ => None,
        });
        // The list has at most one of each road build per seat. Use a
        // small stack buffer to avoid a new allocation every tick.
        let mut candidates: [_; SEATS * Kind::ROAD_BUILDS] =
            std::array::from_fn(|_| candidates.next());
        self.traffic.choose(&players[..n], &mut candidates);
        players[..n].first().map(|&(at, _)| at)
    }

    pub fn install(&mut self, world: &mut Domain, scene: Scene) {
        let ports = world.ports();
        let graph = world.graph_mut();
        for (deck, pieces) in (scene.fittings)() {
            let slot = graph
                .edit(&ports.bodies)
                .enter(vec![oxel_ground::systems::Body {
                    at: deck.at,
                    turn: deck.turn,
                    ..Default::default()
                }]);
            graph.edit(&ports.pieces).set(slot, pieces);
            self.fixtures.push(slot);
            self.decks.push(deck);
        }
    }

    fn moving(&mut self) -> impl Iterator<Item = &mut Rig> {
        self.entries.iter_mut().filter_map(|e| match &mut e.actor {
            Actor::Rig(v) if v.wears() => Some(v.as_mut()),
            _ => None,
        })
    }

    pub fn coats(&mut self, world: &mut Domain) {
        for v in self.moving() {
            v.wear(world);
        }
    }

    pub fn after_contact(&mut self, world: &mut Domain) {
        for v in self.moving() {
            crate::rig::weigh_wheels(&mut v.body, &mut v.coats);
        }
        self.follow(world);
    }

    pub fn focus(&self, world: &Domain, seat: u8) -> Option<Location> {
        let i = self
            .current(seat)
            .or_else(|| self.entries.iter().position(|e| e.tag.owner == Some(seat)))?;
        Some(self.location(i, world).at)
    }
    pub fn view(&self, world: &Domain) -> Vec<GuestRow> {
        self.entries
            .iter()
            .enumerate()
            .map(|(id, e)| {
                let mut driver = e.driver;
                let mut length = 0.;
                if let Actor::Wood(w) = &e.actor {
                    driver = w.holder();
                    length = w.length();
                }
                let mut pose = self.location(id, world);
                self.handlebars(id, &mut pose);
                GuestRow {
                    id,
                    driver,
                    kind: e.tag.kind,
                    owner: e.tag.owner,
                    length,
                    trim: match &e.actor {
                        Actor::Rig(v) if e.tag.kind == Kind::Pickup => Some(v.trim()),
                        _ => None,
                    },
                    finish: e.finish,
                    aboard: self.occupied(e),
                    crew: self.crew(e),
                    pose,
                }
            })
            .collect()
    }

    pub fn save(
        &mut self,
        world: &Domain,
        saves: &mut Saves,
        tick: u64,
        moving: bool,
        stop: bool,
    ) -> Result<bool> {
        let now = millis(tick);
        let changed = std::mem::take(&mut self.dirty);
        let force = stop || changed;
        if force || moving {
            self.check_places()?;
        }
        let mut props = force;
        let mut captured = force;
        for (id, e) in self.entries.iter_mut().enumerate() {
            let asleep = match &e.actor {
                Actor::Rig(v) => v.park.asleep(),
                Actor::Feet(_) => false,
                Actor::Boat(v) => v.rests(),
                Actor::Wood(w) => w.rests(&self.bodies, world),
            };
            let settled = asleep && !e.asleep;
            e.asleep = asleep;
            if !(force || settled || !asleep && moving) {
                continue;
            }
            captured = true;
            match &mut e.actor {
                Actor::Rig(v) => {
                    // Giving::blow spreads the rest of the impulse over
                    // one clock unit after the cut. Slots are ephemeral.
                    let pending = self
                        .collisions
                        .slots(id)
                        .next()
                        .map_or_else(Push::default, |(_, slot)| {
                            oxel_bodies::state::pending(&self.bodies, world, slot, v.at())
                        });
                    Cadence::stage(saves, tick, id, v, pending);
                }
                Actor::Feet(p) => {
                    let p = p.clone();
                    let place = e.aboard;
                    saves.row(now, (PERSON, id), size_of_val(&*p), move || {
                        passenger::encode(&p, place)
                    });
                }
                Actor::Boat(b) => {
                    let b = b.clone();
                    saves.row(now, (BOAT, id), size_of_val(&*b), move || {
                        Ok(oxel_boat::state::encode(&b)?)
                    });
                }
                Actor::Wood(_) => props = true,
            }
        }
        if props {
            self.save_wood(world, saves, now)?;
        }
        if force {
            let list = List {
                map: self.map,
                tags: self.entries.iter().map(|e| e.tag).collect(),
            };
            saves.row(
                now,
                (CLOCK, 1),
                size_of_val(list.tags.as_slice()),
                move || Ok(state::encode(*b"LIST", 1, &list)?),
            );
        }
        Ok(captured)
    }

    pub fn read(
        &mut self,
        world: &mut Domain,
        db: &oxel_chunks::WorldStore,
        head: oxel_chunks::Commit,
    ) -> Result<()> {
        let list: List = state::decode(*b"LIST", 1, &read(db, head, CLOCK, 1)?)?;
        ensure!(list.map == self.map, "save belongs to a different map");
        let mut wood = self.read_wood(world, db, head, &list)?;
        for (i, tag) in list.tags.into_iter().enumerate() {
            let owner = tag.owner;
            ensure!(
                owner.is_none_or(|s| usize::from(s) < SEATS)
                    && (tag.kind == Kind::Wood) == owner.is_none()
                    && (owner.is_none()
                        || !self
                            .entries
                            .iter()
                            .any(|e| e.tag.owner == owner && e.tag.kind == tag.kind)),
                "bad guest owner"
            );
            let mut aboard = None;
            let mut actor = match tag.kind {
                Kind::Person => {
                    let (mut p, place) = passenger::decode(&read(db, head, PERSON, i)?)?;
                    p.decks.clone_from(&self.decks);
                    aboard = place;
                    ensure!(p.prints == first(i), "wrong footprint identity");
                    Actor::Feet(Box::new(p))
                }
                Kind::Boat | Kind::Skiff => {
                    ensure!(self.map == Map::Lake, "boat on land");
                    let boat = oxel_boat::state::decode(&read(db, head, BOAT, i)?)?;
                    ensure!(
                        boat.skiff().is_some() == (tag.kind == Kind::Skiff),
                        "wrong stored boat"
                    );
                    Actor::Boat(Box::new(boat))
                }
                Kind::Wood => Actor::Wood(Box::new(wood.remove(&i).context("missing timber")?)),
                _ => {
                    let mut r = Rig::decode(&read(db, head, RIG, i)?)?;
                    ensure!(
                        Some(r.owner()) == owner.map(u64::from)
                            && r.body.first == first(i)
                            && tag
                                .kind
                                .build()
                                .is_some_and(|b| b.name == r.body.build.name),
                        "bad vehicle identity"
                    );
                    r.abandon();
                    Actor::Rig(Box::new(r))
                }
            };
            actor.brake();
            let id = self.add(tag, actor);
            self.entries[id].aboard = aboard;
        }
        self.check_places()?;
        ensure!(wood.is_empty(), "unexpected timber");
        // Register only after the old timeline and every loose body
        // have been restored. Remap pending blows to the fresh slots.
        self.register(world);
        let from = world.graph().now();
        let over = Span {
            from,
            to: Time(from.0 + 1),
        };
        let port = world.ports().pushes;
        for (id, e) in self.entries.iter_mut().enumerate() {
            if let Actor::Rig(v) = &mut e.actor
                && v.pending != Push::default()
            {
                let (_, slot) = self
                    .collisions
                    .slots(id)
                    .next()
                    .context("missing chassis")?;
                world
                    .graph_mut()
                    .edit(&port)
                    .give(slot, 0, std::mem::take(&mut v.pending), over);
            }
        }
        self.dirty = false;
        Ok(())
    }
}

// A ceiling of eight wheels per build. The first four belong to Domain.
fn first(id: usize) -> usize {
    4 + 8 * id
}

#[test]
fn a_server_dismount_waits_for_the_stop_and_the_stand() -> Result<()> {
    let mut world = (Scene::GROUNDS.create)();
    let mut guests = Roster::new(Map::Grounds, &mut world);
    let choose = |kind| Input {
        craft: Some(kind),
        ..Default::default()
    };
    guests.apply(&mut world, 0, choose(Kind::Motorcycle))?;
    let id = guests.current(0).context("no motorcycle")?;
    let Actor::Rig(mounted) = &mut guests.entries[id].actor else {
        unreachable!()
    };
    mounted.body.velocity[2] = 1.4;
    guests.apply(&mut world, 0, choose(Kind::Person))?;
    assert_eq!(guests.current(0), Some(id));
    for _ in 0..240 {
        let Actor::Rig(bike) = &mut guests.entries[id].actor else {
            unreachable!()
        };
        bike.step(&mut crate::restart::Concrete);
        let ready = bike.body.stand_shoe().is_some();
        guests.apply(&mut world, 0, choose(Kind::Person))?;
        if guests.current(0) != Some(id) {
            assert!(ready, "rider left before the hinge locked");
            assert_eq!(guests.current(0), guests.person(0));
            return Ok(());
        }
    }
    anyhow::bail!("never got off")
}

#[test]
fn dismount_reuses_the_person_beside_the_current_vehicle() -> Result<()> {
    let mut world = (Scene::GROUNDS.create)();
    let mut guests = Roster::new(Map::Grounds, &mut world);
    let choose = |kind| Input {
        craft: Some(kind),
        ..Default::default()
    };
    let truck = guests.apply(&mut world, 0, choose(Kind::Pickup))?;
    let first = guests.apply(&mut world, 0, choose(Kind::Person))?;
    let id = guests.current(0).context("no walker")?;
    guests.apply(
        &mut world,
        0,
        Input {
            action: Some(crate::Action::Grab),
            ..Default::default()
        },
    )?;
    let holding = |roster: &Roster| {
        roster
            .entries
            .iter()
            .any(|e| matches!(&e.actor, Actor::Wood(w) if w.holder()==Some(0)))
    };
    assert!(holding(&guests));
    let sedan = guests.apply(&mut world, 0, choose(Kind::Sedan))?;
    assert!(!holding(&guests));
    assert!(sedan.relative_to(truck)[0].abs() > 4.);
    let now = guests.apply(&mut world, 0, choose(Kind::Person))?;
    assert_eq!(guests.current(0), Some(id));
    assert!((now.relative_to(sedan)[0].abs() - 1.8).abs() < 1e-8);
    assert!(now.relative_to(first)[0].abs() > 4.);
    assert_eq!(guests.entries.len(), 4);
    Ok(())
}

#[test]
fn two_pickups_exchange_a_blow_before_their_wheels_step() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("bump");
    let mut game = Game::open(&path, 5, Scene::GROUNDS)?;
    for seat in 0..2 {
        game.apply(seat, Input::default())?;
    }
    game.leave(1);
    let lane = game.focus(0);
    let Actor::Rig(front) = &mut game.guests.entries[1].actor else {
        unreachable!()
    };
    let shift = lane.translated([0., 0., 4.9]).relative_to(front.at());
    front.body.translate(shift);
    let Actor::Rig(rear) = &mut game.guests.entries[0].actor else {
        unreachable!()
    };
    rear.body.velocity[2] = 5.;
    let start = game.focus(1);
    for _ in 0..12 {
        game.step();
    }
    let after = game.guests.view(&game.domain);
    assert!(after[1].pose.at.relative_to(start)[2] > 0.05, "{after:?}");
    assert!(after[0].pose.velocity[2] < 4.5);
    assert!(after[1].pose.velocity[2] > 0.2);
    game.save(true)?;
    game.saves.finish()?;
    let mut back = Game::open(&path, 5, Scene::GROUNDS)?;
    for (saved, current) in after.iter().zip(back.guests.view(&back.domain)) {
        assert_eq!(saved.pose, current.pose);
    }
    back.step();
    assert_eq!(back.guests.collisions.slots(0).count(), 1);
    assert_eq!(back.guests.collisions.slots(1).count(), 1);
    back.saves.finish()?;
    Ok(())
}

#[test]
fn first_contact_after_an_older_save_installs_the_collector_once() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("before-contacts");
    let mut domain = Domain::new_empty(Grounds);
    let mut guests = Roster::new(Map::Grounds, &mut domain);
    let mut saves = Saves::new(Arc::new(open(&path)?))?;
    guests.save(&domain, &mut saves, 0, false, true)?;
    let plain = domain.checkpoint_with_body_rows()?;
    saves.row(0, (SOIL, 0), plain.len(), move || Ok(plain.clone()));
    let old = (0_u64, Cadence::new(5)?, [0_u32; SEATS]);
    saves.row(0, (CLOCK, 0), size_of_val(&old), move || {
        Ok(state::encode(*b"MAPS", 4, &old)?)
    });
    saves.finish()?;
    for _ in 0..2 {
        let mut game = Game::open(&path, 5, Scene::GROUNDS)?;
        game.apply(0, Input::default())?;
        game.step();
        assert_eq!(
            game.domain
                .graph()
                .systems()
                .into_iter()
                .filter(|pass| pass.name == "crafts")
                .count(),
            1
        );
        game.save(true)?;
        game.saves.finish()?;
    }
    Ok(())
}

#[test]
fn the_rest_of_a_blow_survives_one_restart_and_arrives_once() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("between-blows");
    let mut g = Game::open(&path, 5, Scene::GROUNDS)?;
    g.apply(0, Input::default())?;
    g.step();
    let (_, slot) = g.guests.collisions.slots(0).next().context("no mover")?;
    let from = g.domain.graph().now();
    let span = Span {
        from,
        to: Time(from.0 + 1),
    };
    let push = Push {
        six: [1000., 0., 0., 0., 0., 0.],
        ..Push::default()
    };
    let port = g.domain.ports().pushes;
    g.domain.graph_mut().edit(&port).give(slot, 0, push, span);
    g.save(true)?;
    g.saves.finish()?;
    let mut back = Game::open(&path, 5, Scene::GROUNDS)?;
    let queued = |g: &Game| {
        let port = g.domain.ports().pushes;
        let at = Time(g.domain.graph().now().0 + 1);
        g.guests
            .collisions
            .slots(0)
            .next()
            .map(|(_, s)| g.domain.graph().look(&port).due(s, 0, at))
            .unwrap_or_default()
    };
    assert_eq!(queued(&back), push);
    back.step();
    assert_eq!(queued(&back), Push::default());
    assert!(back.guests.view(&back.domain)[0].pose.velocity[0] > 0.1);
    back.saves.finish()?;
    Ok(())
}

#[test]
fn a_nearby_rider_keeps_the_pose_that_left_the_seat() {
    use oxel_walker::skeleton::Joint::*;
    let mut world = Domain::new_empty(crate::grounds::Grounds);
    let bodies = Bodies::join(&mut world);
    let mut p = Person::new(Location::new(4., 0., 5.), 0.45);
    let mut seat = p.shown().pose();
    seat.place = seat.place.translated([0., 0.45, 0.]);
    let arm = DQuat::from_rotation_x(-1.1);
    for j in [UpperArmL, UpperArmR] {
        let pivot = &mut seat.joints[j as usize];
        pivot.turn = (DQuat::from_array(pivot.turn) * arm).to_array();
    }
    p.release_pose(&seat, [0.2, 0., 5.], [1., 0., 0.]);
    let released = p.shown().pose();
    let actor = Actor::Feet(Box::new(p));
    let view = actor.pose(&bodies, &world);
    assert_eq!(view.hubs.len(), ToesL as usize);
    for ((at, turn), j) in view.hubs.iter().zip(released.joints) {
        assert_eq!(*at, released.place.translated(j.at));
        assert_eq!(*turn, j.turn);
    }
}

#[test]
fn the_host_and_prediction_agree_on_the_first_wading_step() {
    use oxel_ground::{
        Contact, Ground,
        systems::ground::{Strength, Surface},
    };
    struct Mud(bool);
    impl Ground for Mud {
        fn sample(&self, _: f64, _: f64) -> Surface {
            Surface {
                soil_depth: if self.0 { 0.55 } else { 0. },
                water_depth: if self.0 { 0.14 } else { 0. },
                ..Surface::default()
            }
        }
        fn strength(&self, _: f64, _: f64, pressure: f64, _: f64) -> Option<Strength> {
            Some(Strength {
                sinkage: if self.0 { 0.39 } else { 0. },
                shear_pa: pressure * 0.63,
                ..Strength::default()
            })
        }
        fn apply(&mut self, _: Contact) {}
    }
    for hz in [30, 60, 144] {
        let dt = 1. / f64::from(hz);
        let at = Location::ZERO;
        let mut p = Person::new(at, 0.);
        p.run_button(true, true);
        let mut actor = Actor::Feet(Box::new(Person::new(at, 0.)));
        for tick in 0..2 * hz {
            let deep = (hz / 2..hz).contains(&tick);
            if tick == hz + hz / 4 || tick == hz + hz / 3 {
                p.run_button(true, true);
            }
            p.intent = Intent {
                run: true,
                go: [0., 1.],
                ..Default::default()
            };
            p.meet(&mut Mud(deep), at, dt);
            // Input is submitted after the prediction has seen the new
            // ground, possibly skipping button edges in the mailbox.
            let mut input = Input {
                run: p.run_mode(),
                ..Input::default()
            };
            input.drive.throttle = 1.;
            actor.steer(0, input).unwrap();
            let Actor::Feet(q) = &mut actor else {
                unreachable!()
            };
            q.meet(&mut Mud(deep), at, dt);
            let requested = if tick >= hz + hz / 3 {
                crate::Run::Sprint
            } else {
                crate::Run::Distance
            };
            assert_eq!(p.run_mode(), requested);
            assert_eq!(q.run_mode(), requested);
            assert_eq!(
                p.intent.go, q.intent.go,
                "{hz} Hz, tick {tick}, deep={deep}"
            );
            assert_eq!(
                p.velocity(),
                q.velocity(),
                "{hz} Hz, tick {tick}, deep={deep}"
            );
            assert_eq!(p.hips(), q.hips());
        }
    }
}
