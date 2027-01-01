//! The lab still integrates the local pickup each tick. Quinn and decoding
//! run beside it. Never drop a ground delta or wait for a slow peer to draw.
use anyhow::{Context, Result, ensure};
use glam::{DQuat, DVec3};
use oxel_ground::{Controls, Domain, Location, Tool};
use oxel_server::presentation::{Neighbours, between, blend, correct};
use oxel_server::{Client, Input, Player};
use std::{net::SocketAddrV4, time::Instant};

#[derive(Default)]
struct GroundView {
    known: std::collections::BTreeMap<[i128; 2], oxel_ground::GroundCell>,
    cursor: u64,
}

impl GroundView {
    /// Discard the local tyre's speculative edits, including cells which
    /// stayed completely untouched on the host and will never get a delta.
    fn install(
        &mut self,
        world: &mut Domain,
        changes: Vec<oxel_server::Cell>,
        area: oxel_server::Window,
    ) -> bool {
        let mut pending = std::collections::BTreeMap::new();
        self.known.retain(|&k, _| {
            if area.contains(oxel_server::tile(k)) {
                return true;
            }
            pending.insert(k, world.generated_cell(k));
            false
        });
        for (k, p) in changes {
            let base = world.generated_cell(k);
            let cell = if let Some(p) = p {
                let c = p.apply(base);
                self.known.insert(k, c);
                c
            } else {
                self.known.remove(&k);
                base
            };
            pending.insert(k, cell);
        }
        let mut cursor = world.visit_edits(self.cursor, |key, local| {
            let authoritative = self
                .known
                .get(&key)
                .copied()
                .unwrap_or_else(|| world.generated_cell(key));
            if authoritative != local {
                pending.insert(key, authoritative);
            }
        });
        let rows: Vec<_> = pending.into_iter().collect();
        if !world.replace_cells(&rows) {
            return false;
        }
        if !rows.is_empty() {
            // Advance past our own authoritative writes so the next exchange does
            // not rescan quiet tiles as if they were local predictions.
            cursor = world.visit_edits(u64::MAX, |_, _| {});
        }
        self.cursor = cursor;
        true
    }
}

pub mod menu;
use crate::craft::{Card, Craft, Helm, Shown, poles};
use oxel_server::{Action, GuestRow, Kind, Map, Pose as Pickup, SEATS};
use oxel_walker::motorcycle::{READS, Why};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone)]
pub struct Visitor {
    pub id: usize,
    pub pose: oxel_ground::TruckPose,
    pub brake: bool,
    pub owner: Option<u8>,
}

#[derive(Clone, Default)]
pub struct Remote {
    pub seat: Option<u8>,
    pub pickups: Vec<Visitor>,
    pub guests: Vec<Shown>,
    pub timber: Vec<poles::Seen>,
    pub parked: Vec<(&'static Card, Location)>,
    /// Theirs lies on its side.
    pub down: bool,
    leader: Option<Location>,
}

pub struct Game {
    ground: GroundView,
    input: Input,
    next_coat: u64,
    live: Option<Player>,
    film: Option<Client>,
    correction: f64,
    failed: Option<String>,
    pub target: GuestRow,
    previous: Vec<GuestRow>,
    neighbours: Neighbours,
    latest: Vec<GuestRow>,
    models: BTreeMap<usize, Box<dyn Craft>>,
    received: Instant,
    interval: f64,
    pub lagging: bool,
    /// Why the host does not do what they want of their motorcycle.
    pub says: Option<Why>,
    /// When that came last.
    said: Instant,
    tick: u64,
    dug: [u32; SEATS],
    prints: Option<Arc<oxel_ground::Imprints>>,
    area: oxel_server::Window,
    tracks: Option<oxel_ground::LocalTracks>,
    initial: Option<(Vec<oxel_server::Cell>, oxel_server::Window)>,
}

impl Game {
    pub fn connect(
        at: SocketAddrV4,
        seat: Option<u8>,
        film: u8,
        map: Map,
        kind: Kind,
        local: bool,
    ) -> Result<Self> {
        let mut input = Input {
            seat,
            film,
            map,
            craft: Some(kind),
            ..Default::default()
        };
        input.drive.brake = true;
        let (live, film, view) = if film == 0 {
            let (player, view) = if local {
                let key = match map {
                    Map::Lake => "lake",
                    Map::Grounds => "grounds",
                };
                Player::with_address(at, input, move || menu::address(key))?
            } else {
                Player::connect(at, input)?
            };
            (Some(player), None, view)
        } else {
            let mut client = Client::connect(at)?;
            let view = client.exchange(input)?;
            (None, Some(client), view)
        };
        input.seat = Some(view.seat);
        let target = view.mine().context("no assigned craft")?.clone();
        ensure!(target.kind == kind, "wrong craft");
        Ok(Self {
            input,
            next_coat: 0,
            live,
            film,
            target,
            previous: vec![],
            neighbours: Neighbours::default(),
            latest: view.guests,
            models: BTreeMap::new(),
            ground: GroundView::default(),
            prints: view.prints,
            area: view.area,
            tracks: None,
            initial: Some((view.cells, view.area)),
            correction: 0.,
            failed: None,
            received: Instant::now(),
            interval: std::time::Duration::from_millis(50).as_secs_f64(),
            lagging: false,
            says: view.says,
            said: Instant::now(),
            tick: view.tick,
            dug: view.dug,
        })
    }

    pub fn select(&mut self, card: &Card, own: &Shown) {
        if let Ok(kind) = menu::craft(card.key, self.input.map) {
            if self.target.aboard.is_some() {
                self.input.action = Some(Action::Exit);
                return;
            }
            if self.target.kind == Kind::Person && kind == Kind::Skiff {
                let mine = self
                    .latest
                    .iter()
                    .filter(|r| r.kind == Kind::Skiff)
                    .min_by(|a, b| {
                        let distance = |r: &GuestRow| {
                            DVec3::from(r.pose.at.relative_to(self.target.pose.at)).length_squared()
                        };
                        distance(a).total_cmp(&distance(b))
                    })
                    .is_some_and(|r| r.owner == self.input.seat && r.driver.is_none());
                if !mine {
                    self.input.action = Some(Action::Enter);
                    return;
                }
            }
            self.input.craft = Some(kind);
            if own.coats.is_some() && own.card.key == self.target.kind.key() {
                self.input.finish = Some((self.target.kind, crate::craft::coats::finish(own)));
            }
        }
    }

    /// The host looks for what of theirs is lost.
    pub fn rescue(&mut self) {
        self.input.action = Some(Action::Rescue);
    }

    pub fn clean(&mut self) {
        self.input.finish = Some((self.target.kind, Default::default()));
    }

    /// The same 60 Hz clock in a film and in interactive play. A stopped
    /// picture cannot create new material while the network keeps running.
    pub fn dress(
        &mut self,
        own: &Shown,
        wardrobe: &mut crate::craft::coats::Wardrobe,
        remote: &mut Remote,
        wait: bool,
    ) {
        if self.tick >= self.next_coat
            && self.input.craft == Some(self.target.kind)
            && own.coats.is_some()
        {
            self.input.finish = Some((self.target.kind, crate::craft::coats::finish(own)));
            self.next_coat = self.tick + oxel_server::FINISH_TICKS;
        }
        for craft in &mut remote.guests {
            if let Some(row) = self.latest.iter().find(|g| placed(g.id) == craft.placed)
                && let Some(f) = row.finish
            {
                wardrobe.visit(craft, f, wait);
            }
        }
    }

    pub fn world(&self) -> Domain {
        let pickup = self.target.kind == Kind::Pickup;
        match (self.input.map, pickup) {
            (Map::Grounds, true) => Domain::new_with_pickup(oxel_server::grounds::Grounds),
            (Map::Grounds, false) => Domain::new_empty(oxel_server::grounds::Grounds),
            (Map::Lake, true) => Domain::new_with_pickup(crate::maps::lake::Lake),
            (Map::Lake, false) => Domain::new_empty(crate::maps::lake::Lake),
        }
    }

    pub fn install(&mut self, world: &mut Domain, craft: &mut dyn Craft) -> Result<Arc<Remote>> {
        // A film uses only host samples. In interactive play connect
        // the last reply to locally predicted contacts until the next.
        if self.film.is_some() {
            world.set_imprints_enabled(false);
        } else {
            world.observe_print_contacts();
            self.tracks = None;
        }
        world.show_prints(self.prints.clone());
        if let Some((cells, area)) = self.initial.take() {
            ensure!(
                self.ground.install(world, cells, area),
                "bad initial ground"
            );
        } else {
            let rows: Vec<_> = self.ground.known.iter().map(|(&k, &v)| (k, v)).collect();
            ensure!(world.replace_cells(&rows), "bad ground on transfer");
            self.ground.cursor = world.visit_edits(u64::MAX, |_, _| {});
        }
        craft.place(world, self.target.pose.at, 0.);
        self.correct(world, craft, 0., 1.);
        self.neighbours = Neighbours::default();
        Ok(self.draw(world, 1., 0.))
    }
    pub fn trace(&self, shown: Option<&Remote>) -> serde_json::Value {
        // Numeric telemetry reserves JSON null for non-finite samples.
        let mut row = serde_json::json!({
            "tick":self.tick,"seat":self.input.seat,"correction_m":self.correction,
            "digs":self.dug,"cells":self.ground.known.len(),"kind":self.target.kind.key(),
            "own":self.target.pose.at.relative_to(Location::ZERO),
            "aboard":self.latest.iter().filter_map(|g| Some((g.id,g.aboard?.boat,g.aboard?.place))).collect::<Vec<_>>(),
            "guests":self.latest.iter().map(|g|(g.id,g.kind.key(),g.driver.map_or(-1,i16::from),g.length)).collect::<Vec<_>>(),
        });
        if let Some(other) = self
            .latest
            .iter()
            .find(|g| g.driver.is_some() && g.driver != self.input.seat && g.kind != Kind::Wood)
        {
            row["other"] = serde_json::json!(other.pose.at.relative_to(Location::ZERO));
        }
        if let Some(p) = shown.and_then(|s| s.leader) {
            row["shown"] = serde_json::json!(p.relative_to(Location::ZERO));
            if let Some(r) = shown {
                row["drivers"] =
                    serde_json::json!(r.guests.iter().map(|g| g.seated.len()).sum::<usize>());
                row["coated"] =
                    serde_json::json!(r.guests.iter().filter(|g| g.coats.is_some()).count());
            }
        }
        row
    }

    pub fn stroke(&mut self, at: Location, tool: Tool) {
        if tool == Tool::Excavate {
            let [x, _, z] = at.relative_to(Location::ZERO);
            self.input.dig = Some([x, z]);
        }
    }

    pub fn step(
        &mut self,
        world: &mut Domain,
        craft: &mut dyn Craft,
        helm: Option<Helm>,
        dt: f64,
    ) -> Arc<Remote> {
        use egui::Key;
        if helm.is_none() {
            self.input.dig = None;
        }
        let h = helm.unwrap_or(Helm {
            controls: Controls {
                brake: true,
                ..Default::default()
            },
            ..Default::default()
        });
        let action = if self.input.action.is_some() {
            self.input.action.take()
        } else if h.tapped.has(Key::F) {
            Some(Action::Grab)
        } else if h.tapped.has(Key::T) {
            Some(Action::Cut)
        } else {
            None
        };
        let mut drive = h.controls;
        if self.target.crew.is_some_and(|c| c.recovery.is_none()) && h.lean != 0. {
            drive.steer = 0.;
        }
        // Sample the pace separately from the unscaled stick. The host
        // can miss either edge of a second press between two pictures.
        let run = if h.held.has(Key::ShiftLeft) {
            craft
                .walker()
                .map_or(oxel_server::Run::Walk, |p| p.run_mode())
        } else {
            oxel_server::Run::Walk
        };
        let sample = Input {
            drive: drive.into(),
            look: h.look,
            run,
            crouch: h.held.has(Key::Q),
            jump: helm.is_some() && h.controls.brake,
            crew: oxel_boat::skiff::Orders {
                row: [h.held.has(Key::J), h.held.has(Key::K)],
                stand: h.held.has(Key::I),
                side: if h.held.has(Key::U) || h.held.has(Key::O) {
                    f64::from(h.held.has(Key::U)) - f64::from(h.held.has(Key::O))
                } else {
                    h.lean
                },
                right: h.held.has(Key::B),
            },
            action,
            lift: i8::from(h.held.has(Key::Q)) - i8::from(h.held.has(Key::Z)),
            ..self.input
        };
        self.input.dig = None;
        let next = if let Some(client) = &mut self.film {
            match client.exchange(sample) {
                Ok(view) if view.tick == self.tick + 1 => Some((view, false)),
                Ok(view) => {
                    self.failed = Some(format!("Film jumped from {} to {}", self.tick, view.tick));
                    None
                }
                Err(e) => {
                    self.failed = Some(format!("Film lost its host: {e}"));
                    None
                }
            }
        } else {
            self.live.as_ref().and_then(|player| player.sample(sample))
        };
        let received = next.is_some();
        if let Some((view, reset)) = next {
            if reset {
                let old: Vec<_> = self
                    .ground
                    .known
                    .keys()
                    .map(|&k| (k, world.generated_cell(k)))
                    .collect();
                world.replace_cells(&old);
                self.ground = GroundView::default();
                self.latest.clear();
                self.neighbours = Neighbours::default();
                self.next_coat = 0;
                self.models.clear();
            }
            let Some(mine) = view.mine().cloned() else {
                self.failed = Some("Lost the assigned seat".into());
                return Default::default();
            };
            if !self.ground.install(world, view.cells, view.area) {
                self.failed = Some("Rejected invalid ground batch".into());
            }
            self.prints = view.prints;
            self.area = view.area;
            self.tick = view.tick;
            self.dug = view.dug;
            let switched = mine.kind != self.target.kind;
            // The host can remove a rider after impact. A stale request
            // to drive that same bike must not put them straight back on.
            if mine.kind == Kind::Person
                && self.target.kind == Kind::Motorcycle
                && self.input.craft == Some(Kind::Motorcycle)
            {
                self.input.craft = Some(Kind::Person);
            }
            // Nobody mounts it where it lies. Once they have picked it up they may not want to.
            self.input.craft = still_wants(self.input.craft, view.says, mine.kind);
            // The host takes back that there is no room as soon as they ride on. They still get
            // the time to read it.
            let reads = self.says == Some(Why::NoRoom) && self.said.elapsed().as_secs_f64() < READS;
            if view.says.is_some() || !reads {
                (self.says, self.said) = (view.says, Instant::now());
            }
            self.target = mine;
            self.previous = std::mem::replace(&mut self.latest, view.guests);
            self.interval = self.received.elapsed().as_secs_f64().clamp(0.01, 0.25);
            self.received = Instant::now();
            self.lagging = view.lag_ms > 5000;
            if switched || reset {
                self.tracks = None;
            }
            if switched {
                world.show_prints(self.prints.clone());
                return Default::default();
            }
        }
        self.correction = 0.;
        if self.film.is_some() {
            world.show_prints(self.prints.clone());
            self.correct(world, craft, 0., 1.);
            return self.draw(world, 1., dt);
        }
        let age = self.received.elapsed().as_secs_f64();
        if age < 0.25 {
            self.correct(world, craft, age, blend(dt));
            if let Some(host) = &self.prints
                && let Err(error) =
                    self.tracks
                        .get_or_insert_default()
                        .show(world, host, received, |key| self.area.contains(key))
            {
                self.failed = Some(format!("Invalid local contact: {error}"));
                world.show_prints(self.prints.clone());
            }
        } else {
            if let Some(p) = craft.walker() {
                p.predict_alone();
            }
            world.show_prints(self.prints.clone());
            self.tracks = None;
        }
        self.draw(world, (age / self.interval).min(1.), dt)
    }

    fn correct(&mut self, world: &mut Domain, craft: &mut dyn Craft, age: f64, amount: f64) {
        let p = &self.target.pose;
        let (age, amount) = if self.target.aboard.is_some() || self.target.crew.is_some() {
            (0., 1.)
        } else {
            (age, amount)
        };
        self.correction = if self.target.kind == Kind::Pickup {
            correct(world, p, age, amount)
        } else {
            let distance = craft.follow(p, age, amount);
            seats(craft, &self.target, &self.latest);
            distance
        };
    }

    fn draw(&mut self, world: &Domain, t: f64, dt: f64) -> Arc<Remote> {
        let mut picture = Remote {
            seat: self.input.seat,
            ..Default::default()
        };
        let reference = (self.target.kind == Kind::Pickup
            && self.film.is_none()
            && world.has_pickup())
        .then(|| {
            let previous = self.previous.iter().find(|row| row.id == self.target.id);
            let from = previous.map_or(self.target.pose.at, |p| p.pose.at);
            let at = from.translated(self.target.pose.at.relative_to(from).map(|x| x * t));
            (at, world.pose().position)
        });
        for row in &self.latest {
            let swimming = row.kind == Kind::Person
                && self.latest.iter().any(|b| {
                    b.driver == row.owner
                        && b.crew
                            .and_then(|c| c.recovery)
                            .is_some_and(|g| g.side.is_none())
                });
            if row.id == self.target.id
                || row.aboard.is_some()
                || (row.kind == Kind::Person && row.driver.is_none() && !swimming)
            {
                continue;
            }
            let previous = self
                .previous
                .iter()
                .find(|p| p.id == row.id && row.crew.is_none() && p.aboard.is_none());
            let mut pose =
                previous.map_or_else(|| row.pose.clone(), |p| between(&p.pose, &row.pose, t));
            if let Some((at, local)) = reference
                && row.trim.is_some()
            {
                self.neighbours.show(row.id, &mut pose, at, local, dt);
            }
            if row.kind != Kind::Wood && row.driver.is_some() {
                picture.leader.get_or_insert(pose.at);
            }
            let skiff = self.target.kind == Kind::Person
                && row.kind == Kind::Skiff
                && self.target.aboard.map_or_else(
                    || {
                        self.latest
                            .iter()
                            .filter(|g| g.aboard.is_some_and(|a| a.boat == row.id && a.place > 0))
                            .count()
                            < 2
                    },
                    |a| a.boat == row.id,
                );
            let parked = row.driver.is_none()
                && row.owner == self.input.seat
                && row.kind != Kind::Person
                && self.target.aboard.is_none()
                && DVec3::from(pose.velocity).length() <= crate::craft::STEP_OUT;
            if (parked || skiff)
                && let Some(card) = Card::find(row.kind.key())
            {
                picture.parked.push((card, pose.at));
                let up = DQuat::from_array(pose.turn) * DVec3::Y;
                picture.down |= row.kind == Kind::Motorcycle && up.y < 0.8;
            }
            match row.kind {
                Kind::Pickup => {
                    let trim = row.trim.unwrap_or_default();
                    let Some(truck) = visitor(&pose, trim) else {
                        continue;
                    };
                    picture.guests.push(crate::craft::pickup::show(
                        &truck,
                        f64::from(trim.gaze) / f64::from(i8::MAX),
                        row.driver.is_some(),
                        placed(row.id),
                    ));
                    picture.pickups.push(Visitor {
                        id: row.id,
                        pose: truck,
                        brake: trim.brake,
                        owner: row.owner,
                    });
                }
                Kind::Wood => picture
                    .timber
                    .push(poles::Seen::board(row.id, &pose, row.length)),
                kind => {
                    let Some(card) = Card::find(kind.key()) else {
                        continue;
                    };
                    let craft = self.models.entry(row.id).or_insert_with(|| (card.build)());
                    let mut shown = if kind == Kind::Person
                        && let Some(was) = previous
                        && was.pose.hubs.len() != row.pose.hubs.len()
                    {
                        // The points can mean either grips or joint pivots.
                        // Fit each picture separately before moving the bones.
                        neighbour(craft.as_mut(), world, &was.pose, &row.pose, t)
                    } else if row.crew.is_some() {
                        craft.follow(&pose, 0., 1.);
                        seats(craft.as_mut(), row, &self.latest);
                        craft.show(world)
                    } else {
                        guest(
                            craft.as_mut(),
                            world,
                            &pose,
                            row.driver.is_some() || swimming,
                            dt,
                        )
                    };
                    shown.placed = placed(row.id);
                    picture.guests.push(shown);
                }
            }
        }
        Arc::new(picture)
    }
    pub fn offline(&self) -> bool {
        self.failed.is_some() || self.live.as_ref().is_some_and(|n| !n.connected())
    }
    pub fn check(&self) -> Result<()> {
        if let Some(e) = &self.failed {
            anyhow::bail!("{e}");
        }
        Ok(())
    }
}

/// What they ask for after the host has answered. Who is told to lift the motorcycle stays what
/// they are, and so does a rider with no room to get off. Any other vehicle that they ask for
/// meanwhile has nothing to do with that.
fn still_wants(asked: Option<Kind>, says: Option<Why>, now: Kind) -> Option<Kind> {
    let refused = match says {
        Some(Why::LiftIt) => Some(Kind::Motorcycle),
        Some(Why::NoRoom) => Some(Kind::Person),
        _ => None,
    };
    if refused.is_some() && asked == refused {
        Some(now)
    } else {
        asked
    }
}
#[test]
fn a_rider_with_no_room_to_get_off_rides_on() {
    let (says, now) = (Some(Why::NoRoom), Kind::Motorcycle);
    assert_eq!(still_wants(Some(Kind::Person), says, now), Some(now));
    assert_eq!(still_wants(Some(Kind::Buggy), says, now), Some(Kind::Buggy));
}
#[test]
fn a_motorcycle_on_its_side_keeps_nobody_out_of_the_pickup() {
    let lift = Some(Why::LiftIt);
    for now in [Kind::Person, Kind::Pickup] {
        assert_eq!(still_wants(Some(Kind::Motorcycle), lift, now), Some(now));
        assert_eq!(still_wants(Some(Kind::Buggy), lift, now), Some(Kind::Buggy));
        let asked = Some(Kind::Motorcycle);
        assert_eq!(still_wants(asked, None, now), asked);
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        if let Some(client) = &mut self.film {
            eprintln!("Grounds received {} bytes", client.received);
            let _ = client.exchange(Input {
                leave: true,
                ..self.input
            });
        }
    }
}

fn seats(craft: &mut dyn Craft, hull: &GuestRow, rows: &[GuestRow]) {
    let Some(crew) = hull.crew else { return };
    let mut places = [false; 3];
    let mut swimmer = None;
    for row in rows {
        if let Some(a) = row.aboard
            && a.boat == hull.id
            && let Some(taken) = places.get_mut(usize::from(a.place))
        {
            *taken = true;
        }
        if row.kind == Kind::Person && row.owner == hull.driver && crew.recovery.is_some() {
            swimmer = Some(row.pose.at.translated([0., 0.95, 0.]));
        }
    }
    craft.aboard(crew, places, swimmer);
}

fn neighbour(craft: &mut dyn Craft, world: &Domain, from: &Pickup, to: &Pickup, t: f64) -> Shown {
    let first = guest(craft, world, from, true, 0.);
    let last = guest(craft, world, to, true, 0.);
    first.towards(&last, t)
}

fn guest(craft: &mut dyn Craft, world: &Domain, pose: &Pickup, manned: bool, dt: f64) -> Shown {
    // A spectator can visit both sides of an impact for every draw.
    // It has no predicted fall to start or finish. Fit the bones below.
    if pose.hubs.len() == oxel_walker::skeleton::MAJOR_JOINTS
        && let Some(p) = craft.walker()
    {
        let f = DQuat::from_array(pose.turn) * DVec3::Z;
        p.correct_pose(pose.at.relative_to(p.at()), f.x.atan2(f.z), pose.velocity);
    } else {
        craft.follow(pose, 0., 1.);
    }
    if manned {
        craft.seat_rider(world, dt);
    } else {
        craft.steer(None, 0.);
    }
    let mut shown = craft.show(world);
    if let Some(person) = &mut shown.person
        && pose.hubs.len() == oxel_walker::skeleton::MAJOR_JOINTS
    {
        person.remote_fall(&pose.hubs);
    }
    if !manned {
        shown.seated.clear();
    }
    shown
}

fn placed(id: usize) -> u64 {
    (1 << 29) + id as u64
}

/// Only the sheet metal takes this tint. Pick from the lab's existing paints,
/// with the same owner colour in the driver's window and every other one.
pub fn paint(owner: Option<u8>, map: &crate::maps::Map) -> [f32; 3] {
    let Some(n) = owner.filter(|&n| n != 0) else {
        return map.paint;
    };
    // Four existing finishes, followed by darker versions of the same
    // four. Use the map's own paint first, whichever map the players chose.
    let mut palette = [[0.; 3]; 4];
    palette[0] = map.paint;
    let mut next = 1;
    for m in crate::maps::MAPS.iter() {
        if !palette[..next].contains(&m.paint) {
            palette[next] = m.paint;
            next += 1;
            if next == palette.len() {
                break;
            }
        }
    }
    let i = usize::from(n);
    let paint = palette[i % next];
    if i < next {
        paint
    } else {
        paint.map(|v| v * 0.5)
    }
}

fn visitor(p: &Pickup, trim: oxel_server::Trim) -> Option<oxel_ground::TruckPose> {
    let hubs: &[_; 4] = p.hubs.as_slice().try_into().ok()?;
    let tyre = oxel_vehicle::fleet::pickup::TYRE;
    Some(oxel_ground::TruckPose {
        position: p.at,
        orientation: p.turn,
        velocity: p.velocity,
        wheels: std::array::from_fn(|i| oxel_ground::WheelPose {
            position: hubs[i].0,
            orientation: hubs[i].1,
            radius: tyre.radius,
            width: tyre.width,
            travel: f64::from(trim.travel[i]) * 1e-3,
            grounded: trim.squash[i] > 0,
            compression: f64::from(trim.squash[i]) * 1e-3,
            normal: DVec3::Y.to_array(),
            ..Default::default()
        }),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_parked_sedan_has_no_lamps_or_driver() {
        let mut sedan = (Card::find("sedan").unwrap().build)();
        let world = Domain::new_empty(oxel_server::grounds::Grounds);
        let pose = Pickup {
            at: Location::ZERO,
            turn: DQuat::IDENTITY.to_array(),
            velocity: [0.; 3],
            hubs: vec![],
            stand: 0,
            squat: [0; 2],
            asleep: false,
        };
        let driving = guest(sedan.as_mut(), &world, &pose, true, 0.);
        assert!(!driving.seated.is_empty() && !driving.lights.is_empty());
        let parked = guest(sedan.as_mut(), &world, &pose, false, 0.);
        assert!(parked.seated.is_empty() && parked.lights.is_empty());
    }

    #[test]
    fn a_remote_bike_shows_the_stand_moving_before_the_seat_empties() {
        let world = Domain::new_empty(|_: [f64; 2]| oxel_ground::Column::default());
        let mut bike = (Card::find("motorcycle").unwrap().build)();
        let mut pose = Pickup {
            at: Location::new(0., oxel_vehicle::fleet::MOTORCYCLE_MIDDLE[1], 0.),
            turn: DQuat::IDENTITY.to_array(),
            velocity: [0.; 3],
            hubs: vec![],
            stand: 0,
            squat: [0; 2],
            asleep: false,
        };
        let folded = guest(bike.as_mut(), &world, &pose, true, 0.);
        for travel in [128, 255, 0] {
            pose.stand = travel;
            let seated = travel != 255;
            let now = guest(bike.as_mut(), &world, &pose, seated, 1. / 60.);
            assert_eq!(!now.seated.is_empty(), seated);
            let angle = folded
                .parts
                .iter()
                .zip(&now.parts)
                .map(|(a, b)| DQuat::from_array(a.turn).angle_between(DQuat::from_array(b.turn)))
                .fold(0_f64, f64::max);
            assert!((angle - 0.94 * f64::from(travel) / 255.).abs() < 1e-5);
        }
    }

    #[test]
    fn a_visitor_sees_the_boot_strokes_and_the_turn_of_the_bar_in_reverse() {
        use oxel_walker::skeleton::Joint;
        for hz in [30, 60, 144] {
            let dt = 1. / f64::from(hz);
            let world = Domain::new_empty(|_| oxel_ground::Column::default());
            let mut bike = (Card::find("motorcycle").unwrap().build)();
            let mut v = oxel_vehicle::Vehicle::new(oxel_vehicle::fleet::motorcycle());
            let mut pose = Pickup {
                at: Location::new(0., 0., 0.),
                turn: v.orientation,
                velocity: [0., 0., -0.62],
                hubs: vec![],
                stand: 0,
                squat: [0; 2],
                asleep: false,
            };
            let mut low = [1_f64; 2];
            let mut high = [0_f64; 2];
            let mut bar = 0.;
            for k in 1..=hz * 3 {
                v.position[2] -= 0.62 * dt;
                v.wheels[0].steer = 0.32;
                for w in &mut v.wheels {
                    w.spin -= 0.62 * dt / w.mount.tyre.radius;
                }
                v.sync_wheels();
                pose.at = Location::ZERO.translated(v.position);
                pose.hubs = v
                    .wheels
                    .iter()
                    .map(|w| (Location::ZERO.translated(w.position), w.orientation))
                    .collect();
                let shown = guest(bike.as_mut(), &world, &pose, true, dt);
                if k < hz {
                    continue;
                }
                let seat = &shown.seated[0];
                for (i, joint) in [Joint::ToesL, Joint::ToesR].into_iter().enumerate() {
                    let h = seat.place.translated(seat.joints[joint as usize].at).local[1];
                    low[i] = low[i].min(h);
                    high[i] = high[i].max(h);
                }
                let left = seat.joints[Joint::HandL as usize].at;
                let right = seat.joints[Joint::HandR as usize].at;
                bar = left[2] - right[2];
            }
            assert!(
                low.iter().all(|h| *h < 0.08) && high.iter().all(|h| (0.095..0.2).contains(h)),
                "{hz} Hz from {low:?} m to {high:?} m, bar {bar} m"
            );
            assert!(bar.abs() > 0.12, "{hz} Hz bar {bar} m");
            assert!(world.imprints().is_empty());
        }
    }

    #[test]
    fn a_remote_bike_sets_the_lower_boot_on_the_ground_without_digging() {
        use oxel_walker::skeleton::Joint;
        for hz in [30, 60, 144] {
            for side in [-1., 1.] {
                let mut bike = (Card::find("motorcycle").unwrap().build)();
                let world = Domain::new_empty(|_: [f64; 2]| oxel_ground::Column::default());
                let pose = Pickup {
                    at: Location::new(0., oxel_vehicle::fleet::MOTORCYCLE_MIDDLE[1], 0.),
                    turn: DQuat::from_rotation_z(-side * 0.06).to_array(),
                    velocity: [0.; 3],
                    hubs: vec![],
                    stand: 0,
                    squat: [0; 2],
                    asleep: false,
                };
                for _ in 0..hz / 2 {
                    guest(bike.as_mut(), &world, &pose, true, 1. / f64::from(hz));
                }
                let shown = guest(bike.as_mut(), &world, &pose, true, 1. / f64::from(hz));
                let who = &shown.seated[0];
                let toes = [Joint::ToesL, Joint::ToesR].map(|j| {
                    let at = who.place.translated(who.joints[j as usize].at);
                    at.local[1] - world.sample(at).height
                });
                let foot = usize::from(side < 0.);
                assert!(
                    (toes[foot] - 0.045).abs() < 0.02 && toes[1 - foot] > 0.25,
                    "{hz} Hz, side {side}, heights {toes:?}"
                );
                assert!(world.imprints().is_empty());
            }
        }
    }

    #[test]
    fn pickup_uses_the_same_driver_and_wheels_from_either_seat() {
        let world = Domain::new_with_pickup(oxel_server::grounds::Grounds);
        let pose = world.pose();
        let wheels = pose.wheels;
        let p = Pickup {
            at: pose.position,
            turn: pose.orientation,
            velocity: pose.velocity,
            hubs: wheels.iter().map(|w| (w.position, w.orientation)).collect(),
            stand: 0,
            squat: [0; 2],
            asleep: false,
        };
        let trim = oxel_server::Trim {
            brake: true,
            gaze: 0,
            travel: wheels.map(|w| (w.travel * 1e3).round() as i16),
            squash: [0; 4],
        };
        let remote = visitor(&p, trim).unwrap();
        let show = crate::craft::pickup::show;
        let own = show(&pose, 0., true, 0);
        let other = show(&remote, 0., true, placed(1));
        assert_eq!(own.hubs, other.hubs);
        assert!(remote.wheels.iter().all(|w| w.radius > 0.));
        assert_eq!(other.seated.len(), 1);
        assert!(show(&remote, 0., false, placed(1)).seated.is_empty());
        let map = crate::maps::find("grounds").unwrap();
        assert_eq!(paint(None, map), paint(Some(0), map));
        for key in ["grounds", "lake"] {
            let map = crate::maps::find(key).unwrap();
            for i in 0..SEATS as u8 {
                for j in 0..i {
                    assert_ne!(paint(Some(i), map), paint(Some(j), map));
                }
            }
        }
    }

    /// Use a dedicated, fresh --serve process. A film pins its own pose to
    /// the host each tick and therefore cannot measure live reconciliation.
    #[test]
    #[ignore = "wall-clock measurement with two interactive loopback drivers"]
    fn live_correction() -> Result<()> {
        use std::time::Duration;
        let at = std::env::var("OXEL_TEST_SERVER")?.parse()?;
        let mut players = vec![];
        for i in 0..2 {
            let mut game = Game::connect(at, Some(i), 0, Map::Grounds, Kind::Pickup, false)?;
            let mut world = game.world();
            let mut car = (Card::find("pickup").context("pickup card")?.build)();
            game.install(&mut world, car.as_mut())?;
            let start = game.target.pose.at;
            players.push((game, world, car, start, [0.; 8]));
        }
        let mut helm = Helm::default();
        helm.controls.throttle = 0.65;
        helm.controls.brake = false;
        let dt = 1. / 60.;
        let start = Instant::now();
        let mut frames = 0;
        while start.elapsed() < Duration::from_secs(8) {
            let second = start.elapsed().as_secs() as usize;
            if second >= 8 {
                break;
            }
            for (game, world, car, _, totals) in &mut players {
                world.step(dt, helm.controls);
                game.step(world, car.as_mut(), Some(helm), dt);
                game.check()?;
                ensure!(!game.offline(), "lost driver");
                totals[second] += game.correction;
            }
            frames += 1;
            let due = start + Duration::from_secs_f64(f64::from(frames) * dt);
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
        }
        for (game, _, _, at, mut totals) in players {
            let metres = game.target.pose.at.relative_to(at)[2];
            println!(
                "seat {:?}, {frames} frames, host tick {}, {metres:.2} m, correction m/s {totals:.3?}",
                game.input.seat, game.tick
            );
            ensure!(metres > 0.5, "stationary driver");
            totals.sort_by(f64::total_cmp);
            println!(
                "median {:.3}, worst {:.3} m/s",
                (totals[3] + totals[4]) * 0.5,
                totals[7]
            );
        }
        Ok(())
    }

    #[test]
    fn prediction_cannot_leave_a_rut_the_host_never_saw() {
        let mut world = Domain::new_empty(oxel_server::grounds::Grounds);
        let mut remote = GroundView::default();
        let keys = [[-162, 180], [-161, 180]];
        let mut authoritative = world.physics_cell(keys[0]);
        let area = oxel_server::Window::new(Location::at_cell(-162, 180), [0; 32]);
        authoritative.layer.bed += 0.5;
        authoritative.sync();
        let p = oxel_server::Surface::between(&world.generated_cell(keys[0]), &authoritative);
        let authoritative = p.unwrap().apply(world.generated_cell(keys[0]));
        assert!(remote.install(&mut world, vec![(keys[0], p)], area));
        let original = world.physics_cell(keys[1]);
        let mut local = original;
        local.asphalt = 1.;
        assert!(world.replace_cells(&keys.map(|k| (k, local))));
        assert!(remote.install(&mut world, vec![], area));
        assert_eq!(world.physics_cell(keys[0]), authoritative);
        assert_eq!(world.physics_cell(keys[1]), original);
    }

    #[test]
    fn host_install_leaves_no_pending_prediction_scan() {
        let mut world = Domain::new_empty(oxel_server::grounds::Grounds);
        let mut remote = GroundView::default();
        let keys = [[-162, 180], [-161, 180]];
        let area = oxel_server::Window::new(Location::at_cell(-162, 180), [0; 32]);
        let mut host = world.generated_cell(keys[0]);
        host.layer.bed += 0.25;
        host.sync();
        let surface = oxel_server::Surface::between(&world.generated_cell(keys[0]), &host);
        let expected = surface.unwrap().apply(world.generated_cell(keys[0]));
        let original = world.generated_cell(keys[1]);

        assert!(remote.install(&mut world, vec![(keys[0], surface)], area));
        let mut visited = 0usize;
        world.visit_edits(remote.cursor, |_, _| visited += 1);
        assert_eq!(visited, 0, "host install must not arm a 256-cell rescan");

        // An empty delta leaves the authoritative cell intact and scans nothing.
        assert!(remote.install(&mut world, vec![], area));
        assert_eq!(world.physics_cell(keys[0]), expected);
        world.visit_edits(remote.cursor, |_, _| visited += 1);
        assert_eq!(visited, 0);

        // A real local prediction after the install still gets reverted on an empty delta,
        // and reverting it does not arm another scan on the following exchange.
        let mut local = original;
        local.asphalt = 1.;
        assert!(world.replace_cells(&keys.map(|k| (k, local))));
        assert!(remote.install(&mut world, vec![], area));
        assert_eq!(world.physics_cell(keys[0]), expected);
        assert_eq!(world.physics_cell(keys[1]), original);
        world.visit_edits(remote.cursor, |_, _| visited += 1);
        assert_eq!(visited, 0);

        // Window exit reverts evicted cells and leaves no pending scan; re-entry restores them.
        let far = oxel_server::Window::new(Location::at_cell(-162 + 1024, 180), [0; 32]);
        assert!(remote.install(&mut world, vec![], far));
        assert_eq!(world.physics_cell(keys[0]), world.generated_cell(keys[0]));
        world.visit_edits(remote.cursor, |_, _| visited += 1);
        assert_eq!(visited, 0);

        assert!(remote.install(&mut world, vec![(keys[0], surface)], area));
        assert_eq!(world.physics_cell(keys[0]), expected);
        world.visit_edits(remote.cursor, |_, _| visited += 1);
        assert_eq!(visited, 0);
    }

    #[test]
    fn moving_host_install_matches_unadvanced_cursor_and_avoids_rescans() {
        fn old_install(
            view: &mut GroundView,
            world: &mut Domain,
            changes: Vec<oxel_server::Cell>,
            area: oxel_server::Window,
        ) -> (bool, usize) {
            let mut pending = std::collections::BTreeMap::new();
            view.known.retain(|&k, _| {
                if area.contains(oxel_server::tile(k)) {
                    return true;
                }
                pending.insert(k, world.generated_cell(k));
                false
            });
            for (k, p) in changes {
                let base = world.generated_cell(k);
                let cell = if let Some(p) = p {
                    let c = p.apply(base);
                    view.known.insert(k, c);
                    c
                } else {
                    view.known.remove(&k);
                    base
                };
                pending.insert(k, cell);
            }
            let mut visited = 0usize;
            view.cursor = world.visit_edits(view.cursor, |key, local| {
                visited += 1;
                let authoritative = view
                    .known
                    .get(&key)
                    .copied()
                    .unwrap_or_else(|| world.generated_cell(key));
                if authoritative != local {
                    pending.insert(key, authoritative);
                }
            });
            let ok = world.replace_cells(&pending.into_iter().collect::<Vec<_>>());
            (ok, visited)
        }

        let mut old_world = Domain::new_empty(oxel_server::grounds::Grounds);
        let mut new_world = Domain::new_empty(oxel_server::grounds::Grounds);
        let mut old_view = GroundView::default();
        let mut new_view = GroundView::default();
        let (mut old_visits, mut new_visits) = (0usize, 0usize);
        let (mut old_us, mut new_us) = (0u128, 0u128);

        for step in 0..40_i128 {
            let centre = Location::at_cell(step * 16, 0);
            let area = oxel_server::Window::new(centre, [0; 32]);
            let mut changes = Vec::new();
            if step % 2 == 0 {
                for dz in -2..=2 {
                    let key = [step * 16 + 3, dz * 16 + 5];
                    let mut c = old_world.generated_cell(key);
                    c.layer.bed += 0.05;
                    c.sync();
                    let p = oxel_server::Surface::between(&old_world.generated_cell(key), &c);
                    changes.push((key, p));
                }
            }
            if step % 5 == 3 {
                let pred_key = [step * 16 - 1, 2];
                let mut pred = old_world.physics_cell(pred_key);
                pred.asphalt = 1.;
                assert!(old_world.replace_cells(&[(pred_key, pred)]));
                assert!(new_world.replace_cells(&[(pred_key, pred)]));
            }

            let t0 = Instant::now();
            let (ok_old, v_old) = old_install(&mut old_view, &mut old_world, changes.clone(), area);
            old_us += t0.elapsed().as_micros();
            old_visits += v_old;
            assert!(ok_old);

            new_world.visit_edits(new_view.cursor, |_, _| new_visits += 1);
            let t1 = Instant::now();
            let ok_new = new_view.install(&mut new_world, changes, area);
            new_us += t1.elapsed().as_micros();
            assert!(ok_new);

            assert_eq!(old_view.known, new_view.known);
            for &k in new_view.known.keys() {
                assert_eq!(old_world.physics_cell(k), new_world.physics_cell(k));
            }
            if step % 5 == 3 {
                let pred_key = [step * 16 - 1, 2];
                assert_eq!(
                    old_world.physics_cell(pred_key),
                    new_world.physics_cell(pred_key)
                );
            }
        }
        eprintln!(
            "join_cursor_bench old_visits={old_visits} new_visits={new_visits} old_us={old_us} new_us={new_us}"
        );
        assert!(
            new_visits * 4 < old_visits,
            "old={old_visits} new={new_visits}"
        );
    }

    #[test]
    fn middle_picture_moves_chassis_and_all_four_hubs() {
        let car = |x, angle| {
            let at = Location::new(x, 1., -2.);
            let turn = DQuat::from_rotation_y(angle).to_array();
            Pickup {
                at,
                turn,
                hubs: vec![(at, turn); 4],
                velocity: [0.; 3],
                stand: 0,
                squat: [0; 2],
                asleep: false,
            }
        };
        let mid = between(&car(-1., 0.), &car(3., 1.), 0.5);
        let want = car(1., 0.5);
        assert!(
            mid.at
                .relative_to(want.at)
                .into_iter()
                .all(|x| x.abs() < 1e-12)
        );
        for (point, rotation) in mid.hubs {
            assert_eq!(point, mid.at);
            assert_eq!(rotation, mid.turn);
        }
        assert!(DQuat::from_array(mid.turn).abs_diff_eq(DQuat::from_array(want.turn), 1e-12));
    }

    #[test]
    fn correction_removes_error_without_teleporting() {
        let mut world = Domain::new_with_pickup(oxel_server::grounds::Grounds);
        world.relocate(Location::new(-22.5, 0., 24.), 0.);
        let start = world.pose();
        let target = Pickup {
            at: start.position.translated([1., 0., 0.]),
            turn: start.orientation,
            velocity: start.velocity,
            hubs: start.wheels.map(|w| (w.position, w.orientation)).to_vec(),
            stand: 0,
            squat: [0; 2],
            asleep: false,
        };
        let mut error = 1.;
        for _ in 0..60 {
            correct(&mut world, &target, 0., blend(1. / 60.));
            let next = target.at.relative_to(world.pose().position)[0];
            assert!(next > 0. && next < error);
            error = next;
        }
        assert!(error < 0.001);
    }
}

#[test]
fn a_falling_neighbour_keeps_their_hips_and_shoulders_above_the_floor() {
    use oxel_walker::{Person, skeleton::Joint::*};
    let world = Domain::new_empty(oxel_server::grounds::Grounds);
    let mut peer = (Card::find("person").unwrap().build)();
    let mut p = Person::new(Location::ZERO, 0.);
    p.release(
        Location::new(0., 0.23, 0.),
        0.,
        [0.; 3],
        DQuat::from_rotation_x(1.50).to_array(),
        [0.; 3],
    );
    let pose = p.shown().pose();
    let down = Pickup {
        at: p.at(),
        turn: DQuat::IDENTITY.to_array(),
        velocity: [0.; 3],
        hubs: pose.joints[..ToesL as usize]
            .iter()
            .map(|j| (pose.place.translated(j.at), j.turn))
            .collect(),
        stand: 0,
        squat: [0; 2],
        asleep: false,
    };
    let seen = guest(peer.as_mut(), &world, &down, true, 0.)
        .person
        .unwrap()
        .pose();
    for j in [Pelvis, Chest, Head, FootL, FootR] {
        let at = seen.place.translated(seen.joints[j as usize].at);
        let expect = pose.place.translated(pose.joints[j as usize].at);
        let gap = DVec3::from(at.relative_to(expect)).length();
        assert!(gap < 0.003, "{j:?} is displaced by {gap} m");
    }
}

#[test]
fn a_falling_neighbour_or_owner_is_released_only_once() {
    use oxel_walker::{Person, skeleton::Joint::*};
    let mut peer = (Card::find("person").unwrap().build)();
    let mut actor = Person::new(Location::new(3., 0., 2.), 0.);
    let up = Pickup {
        at: actor.at(),
        turn: DQuat::IDENTITY.to_array(),
        velocity: [0.; 3],
        hubs: vec![],
        stand: 0,
        squat: [0; 2],
        asleep: false,
    };
    actor.release(
        Location::new(2.7, 1.25, 2.5),
        0.,
        [1.2, 0., 2.],
        DQuat::from_rotation_x(1.36).to_array(),
        [1., 0., 1.],
    );
    let seen = actor.shown().pose();
    let down = Pickup {
        at: actor.at(),
        velocity: actor.velocity(),
        hubs: seen.joints[..ToesL as usize]
            .iter()
            .map(|j| (seen.place.translated(j.at), j.turn))
            .collect(),
        ..up.clone()
    };
    for _ in 0..4 {
        peer.follow(&down, 0., 0.15);
        let person = peer.walker().unwrap();
        assert!(person.lies() && person.books().falls == 1);
        let pose = person.shown().pose();
        for j in [Pelvis, Head, HandL, FootR] {
            let a = pose.place.translated(pose.joints[j as usize].at);
            let b = seen.place.translated(seen.joints[j as usize].at);
            assert!(DVec3::from(a.relative_to(b)).length() < 0.003);
        }
    }
    peer.follow(&up, 0., 0.15);
    let person = peer.walker().unwrap();
    assert!(person.grounded() && !person.lies());
    assert!(DVec3::from(person.at().relative_to(up.at)).length() < 0.003);
    peer.follow(&down, 0., 1.);
    assert_eq!(peer.walker().unwrap().books().falls, 2);
}

#[test]
fn a_neighbour_moves_continuously_into_and_out_of_a_fall() {
    use oxel_walker::{Person, skeleton::Joint::*};
    let world = Domain::new_empty(oxel_server::grounds::Grounds);
    let mut peer = (Card::find("person").unwrap().build)();
    let mut p = Person::new(Location::ZERO, 0.);
    let up = Pickup {
        at: p.at(),
        turn: DQuat::IDENTITY.to_array(),
        velocity: [0.; 3],
        hubs: vec![],
        stand: 0,
        squat: [0; 2],
        asleep: false,
    };
    let pose = p.shown().pose();
    p.release_pose(&pose, [0.; 3], [0.; 3]);
    let down = Pickup {
        at: p.at(),
        hubs: p.falling_joints(),
        ..up.clone()
    };
    let point = |s: Shown| {
        let pose = s.person.unwrap().pose();
        [Pelvis, Head, HandR, FootL].map(|j| pose.place.translated(pose.joints[j as usize].at))
    };
    let reference = point(guest(peer.as_mut(), &world, &up, true, 0.));
    for (a, b) in [(&up, &down), (&down, &up)] {
        for t in [0., 0.01, 0.5, 0.99, 1.] {
            let picture = neighbour(peer.as_mut(), &world, a, b, t);
            for (was, now) in reference.into_iter().zip(point(picture)) {
                let shift = DVec3::from(now.relative_to(was)).length();
                assert!(shift < 1e-5, "jump by {shift} m at {t}");
            }
        }
    }
    let actor = peer.walker().unwrap();
    assert_eq!(
        actor.books().falls,
        0,
        "drawing another seat must not eject ours"
    );
    assert!(!actor.lies());
}
