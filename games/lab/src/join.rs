//! The lab still integrates the local pickup each tick. Quinn and decoding
//! run beside it. Never drop a ground delta or wait for a slow peer to draw.
use crate::truck;
use anyhow::{Context, Result, ensure};
use glam::{DQuat, DVec3};
use oxel_ground::{Controls, Domain, Location, Tool};
use oxel_ground_render::{Gpu, Part, Solids};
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
        self.cursor = world.visit_edits(self.cursor, |key, local| {
            let authoritative = self
                .known
                .get(&key)
                .copied()
                .unwrap_or_else(|| world.generated_cell(key));
            if authoritative != local {
                pending.insert(key, authoritative);
            }
        });
        world.replace_cells(&pending.into_iter().collect::<Vec<_>>())
    }
}

pub mod menu;
use crate::craft::{Card, Craft, Helm, Shown, poles};
use oxel_server::{Action, GuestRow, Kind, Map, Pose as Pickup, SEATS};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Default)]
pub struct Remote {
    pub pickups: Vec<(usize, Pickup)>,
    pub guests: Vec<Shown>,
    pub timber: Vec<poles::Seen>,
    pub parked: Vec<(&'static Card, Location)>,
    leader: Option<Location>,
}

pub struct Game {
    ground: GroundView,
    input: Input,
    live: Option<Player>,
    film: Option<Client>,
    correction: f64,
    failed: Option<String>,
    pub target: GuestRow,
    previous: Vec<GuestRow>,
    latest: Vec<GuestRow>,
    models: BTreeMap<usize, Box<dyn Craft>>,
    received: Instant,
    interval: f64,
    pub lagging: bool,
    tick: u64,
    dug: [u32; SEATS],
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
            live,
            film,
            target,
            previous: vec![],
            latest: view.guests,
            models: BTreeMap::new(),
            ground: GroundView::default(),
            initial: Some((view.cells, view.area)),
            correction: 0.,
            failed: None,
            received: Instant::now(),
            interval: 0.05,
            lagging: false,
            tick: view.tick,
            dug: view.dug,
        })
    }

    pub fn select(&mut self, card: &Card) {
        if let Ok(kind) = menu::craft(card.key, self.input.map) {
            self.input.craft = Some(kind);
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
        if let Some((cells, area)) = self.initial.take() {
            ensure!(
                self.ground.install(world, cells, area),
                "bad initial ground"
            );
        } else {
            let rows: Vec<_> = self.ground.known.iter().map(|(&k, &v)| (k, v)).collect();
            ensure!(world.replace_cells(&rows), "bad ground on transfer");
            self.ground.cursor = 0;
        }
        craft.place(world, self.target.pose.at, 0.);
        self.correct(world, craft, 0., 1.);
        Ok(self.draw(world, 1.))
    }
    pub fn trace(&self, shown: Option<&Remote>) -> serde_json::Value {
        // Numeric telemetry reserves JSON null for non-finite samples.
        let mut row = serde_json::json!({
            "tick":self.tick,"seat":self.input.seat,"correction_m":self.correction,
            "digs":self.dug,"cells":self.ground.known.len(),"kind":self.target.kind.key(),
            "own":self.target.pose.at.relative_to(Location::ZERO),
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
        let action = if h.tapped.has(Key::F) {
            Some(Action::Grab)
        } else if h.tapped.has(Key::T) {
            Some(Action::Cut)
        } else {
            None
        };
        let sample = Input {
            drive: h.controls.into(),
            look: h.look,
            run: h.held.has(Key::ShiftLeft),
            crouch: h.held.has(Key::Q),
            jump: helm.is_some() && h.controls.brake,
            crew: oxel_boat::skiff::Orders {
                row: [h.held.has(Key::J), h.held.has(Key::K)],
                stand: h.held.has(Key::I),
                side: f64::from(h.held.has(Key::U)) - f64::from(h.held.has(Key::O)),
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
                self.models.clear();
            }
            let Some(mine) = view.mine().cloned() else {
                self.failed = Some("Lost the assigned seat".into());
                return Default::default();
            };
            if !self.ground.install(world, view.cells, view.area) {
                self.failed = Some("Rejected invalid ground batch".into());
            }
            self.tick = view.tick;
            self.dug = view.dug;
            let switched = mine.kind != self.target.kind;
            self.target = mine;
            self.previous = std::mem::replace(&mut self.latest, view.guests);
            self.interval = self.received.elapsed().as_secs_f64().clamp(0.01, 0.25);
            self.received = Instant::now();
            self.lagging = view.lag_ms > 5000;
            if switched {
                return Default::default();
            }
        }
        self.correction = 0.;
        if self.film.is_some() {
            self.correct(world, craft, 0., 1.);
            return self.draw(world, 1.);
        }
        let age = self.received.elapsed().as_secs_f64();
        if age < 0.25 {
            self.correct(world, craft, age, 1. - (-dt / 0.1).exp());
        }
        self.draw(world, (age / self.interval).min(1.))
    }

    fn correct(&mut self, world: &mut Domain, craft: &mut dyn Craft, age: f64, amount: f64) {
        let p = &self.target.pose;
        self.correction = if self.target.kind == Kind::Pickup {
            correct(world, p, age, amount)
        } else {
            craft.follow(p, age, amount)
        };
    }

    fn draw(&mut self, world: &Domain, t: f64) -> Arc<Remote> {
        let mut picture = Remote::default();
        for row in &self.latest {
            if row.id == self.target.id
                || (row.kind == Kind::Person && row.driver.is_none())
                || row.kind != Kind::Wood && row.driver.is_none() && row.owner != self.input.seat
            {
                continue;
            }
            let pose = self
                .previous
                .iter()
                .find(|p| p.id == row.id)
                .map_or_else(|| row.pose.clone(), |p| between(&p.pose, &row.pose, t));
            if row.kind != Kind::Wood && row.driver.is_some() {
                picture.leader.get_or_insert(pose.at);
            }
            if row.driver.is_none()
                && row.owner == self.input.seat
                && row.kind != Kind::Person
                && DVec3::from(pose.velocity).length() <= 3.
                && let Some(card) = Card::find(row.kind.key())
            {
                picture.parked.push((card, pose.at));
            }
            match row.kind {
                Kind::Pickup => picture.pickups.push((row.id, pose)),
                Kind::Wood => picture
                    .timber
                    .push(poles::Seen::board(row.id, &pose, row.length)),
                kind => {
                    let Some(card) = Card::find(kind.key()) else {
                        continue;
                    };
                    let craft = self.models.entry(row.id).or_insert_with(|| (card.build)());
                    craft.follow(&pose, 0., 1.);
                    let mut shown = craft.show(world);
                    shown.placed = (1 << 29) + row.id as u64;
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

fn correct(world: &mut Domain, target: &Pickup, age: f64, amount: f64) -> f64 {
    let mut distance = 0.;
    world.correct_pickup(|origin, car| {
        let velocity = DVec3::from(target.velocity);
        let offset =
            DVec3::from(target.at.relative_to(origin)) + velocity * age - DVec3::from(car.position);
        distance = offset.length() * amount;
        car.translate((offset * amount).to_array());
        car.velocity = DVec3::from(car.velocity).lerp(velocity, amount).to_array();
        car.orientation = turn(car.orientation, target.turn, amount);
        car.sync_wheels();
    });
    distance
}

fn turn(a: [f64; 4], b: [f64; 4], t: f64) -> [f64; 4] {
    DQuat::from_array(a)
        .slerp(DQuat::from_array(b), t)
        .to_array()
}

fn between(a: &Pickup, b: &Pickup, t: f64) -> Pickup {
    let at = |p: Location, q: Location| p.translated(q.relative_to(p).map(|x| x * t));
    Pickup {
        at: at(a.at, b.at),
        turn: turn(a.turn, b.turn, t),
        hubs: (0..b.hubs.len())
            .map(|i| {
                (
                    at(a.hubs[i].0, b.hubs[i].0),
                    turn(a.hubs[i].1, b.hubs[i].1, t),
                )
            })
            .collect(),
        ..b.clone()
    }
}

/// The local pickup has a dedicated renderer. Draw the other truck as
/// separate rigid parts, using the same mesh and wheel axes.
#[derive(Default)]
pub struct Model(Option<[usize; 2]>);
impl Model {
    pub fn parts(&mut self, gpu: &Gpu, solids: &mut Solids, id: usize, car: &Pickup) -> [Part; 5] {
        let [body, wheel] = *self.0.get_or_insert_with(|| {
            let (mut shell, windows) = truck::body().expect("pickup mesh");
            let mut tyre = truck::wheel().expect("wheel mesh");
            for p in &mut shell.corners {
                p.colour = [0.5, 0.1, 0.01];
                p.rough = 0.5;
                p.coat = 1.;
            }
            for &i in &shell.indices[3 * windows..] {
                shell.corners[i as usize].colour = [0.01, 0.01, 0.01];
            }
            for p in &mut tyre.corners {
                p.colour = [0.01; 3];
                p.rough = 1.;
            }
            [shell, tyre].map(|s| solids.shape(gpu, &s.corners, &s.indices))
        });
        std::array::from_fn(|part| {
            let (shape, at, turn) = if part == 0 {
                (body, car.at, car.turn)
            } else {
                let i = part - 1;
                (wheel, car.hubs[i].0, truck::wheel_turn(i, car.hubs[i].1))
            };
            Part {
                key: u64::MAX - 8 * id as u64 - part as u64,
                shape,
                at,
                turn,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn middle_picture_moves_chassis_and_all_four_hubs() {
        let car = |x, angle| {
            let at = Location::new(x, 1., -2.);
            let turn = DQuat::from_rotation_y(angle).to_array();
            Pickup {
                at,
                turn,
                hubs: vec![(at, turn); 4],
                velocity: [0.; 3],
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

            asleep: false,
        };
        let mut error = 1.;
        for _ in 0..60 {
            correct(&mut world, &target, 0., 1. - (-1_f64 / 6.).exp());
            let next = target.at.relative_to(world.pose().position)[0];
            assert!(next > 0. && next < error);
            error = next;
        }
        assert!(error < 0.001);
    }
}
