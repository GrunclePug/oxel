//! The lab still integrates the local pickup each tick. Quinn and decoding
//! run beside it. Never drop a ground delta or wait for a slow peer to draw.
use crate::truck;
use anyhow::{Result, ensure};
use glam::{DQuat, DVec3};
use oxel_ground::{Controls, Domain, Location, Tool};
use oxel_ground_render::{Gpu, Part, Solids};
use oxel_server::{Client, Input, Pickup, Player};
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

pub struct Game {
    ground: GroundView,
    input: Input,
    live: Option<Player>,
    film: Option<Client>,
    correction: f64,
    failed: Option<String>,
    target: Pickup,
    remote: [Pickup; 2],
    received: Instant,
    interval: f64,
    lagging: bool,
    tick: u64,
    dug: [u32; 2],
}

impl Game {
    pub fn connect(
        at: SocketAddrV4,
        seat: Option<u8>,
        film: u8,
        world: &mut Domain,
    ) -> Result<Self> {
        ensure!(world.has_pickup(), "join needs a pickup");
        let mut input = Input {
            seat,
            film,
            ..Default::default()
        };
        input.drive.brake = true;
        let (live, film, view) = if film == 0 {
            let (player, view) = Player::connect(at, input)?;
            (Some(player), None, view)
        } else {
            let mut client = Client::connect(at)?;
            let view = client.exchange(input)?;
            (None, Some(client), view)
        };
        input.seat = Some(view.seat);
        let i = usize::from(view.seat);
        let target = view.cars[i];
        let mut ground = GroundView::default();
        ensure!(
            ground.install(world, view.cells, view.area),
            "bad initial ground"
        );
        world.relocate(target.at, 0.);
        correct(world, target, 0., 1.);
        let remote = [view.cars[1 - i]; 2];
        Ok(Self {
            ground,
            input,
            live,
            film,
            correction: 0.,
            failed: None,
            target,
            remote,
            received: Instant::now(),
            interval: std::time::Duration::from_millis(50).as_secs_f64(),
            tick: view.tick,
            dug: view.dug,
            lagging: false,
        })
    }

    pub fn initial(&self) -> Option<Pickup> {
        self.remote[1].occupied.then_some(self.remote[1])
    }

    pub fn trace(&self, shown: Option<Pickup>) -> serde_json::Value {
        serde_json::json!({
            "tick": self.tick, "correction_m":self.correction, "seat":self.input.seat, "digs": self.dug, "cells": self.ground.known.len(),
            "own": self.target.at.relative_to(Location::ZERO),
            "other": self.remote[1].at.relative_to(Location::ZERO),
            "shown": shown.map(|p|p.at.relative_to(Location::ZERO)),
        })
    }

    pub fn stroke(&mut self, at: Location, tool: Tool) {
        if tool == Tool::Excavate {
            let [x, _, z] = at.relative_to(Location::ZERO);
            self.input.dig = Some([x, z]);
        }
    }

    pub fn pause(&mut self, world: &mut Domain, dt: f64) -> Pickup {
        self.input.dig = None;
        self.step(
            world,
            Controls {
                brake: true,
                ..Controls::default()
            },
            dt,
        )
    }

    pub fn step(&mut self, world: &mut Domain, controls: Controls, dt: f64) -> Pickup {
        self.input.drive = controls.into();
        let sample = self.input;
        self.input.dig = None;
        let next = if let Some(client) = &mut self.film {
            match client.exchange(sample) {
                Ok(view) if view.tick == self.tick + 1 => Some((view, false)),
                Ok(view) => {
                    self.failed = Some(format!("Film jumped from {} to {}", self.tick, view.tick));
                    None
                }
                Err(err) => {
                    self.failed = Some(format!("Film lost its host: {err}"));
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
            }
            let i = usize::from(view.seat);
            if !self.ground.install(world, view.cells, view.area) {
                eprintln!("Rejected invalid ground batch");
            }
            self.tick = view.tick;
            self.dug = view.dug;
            self.target = view.cars[i];
            self.remote = [self.remote[1], view.cars[1 - i]];
            self.interval = self.received.elapsed().as_secs_f64().clamp(0.01, 0.25);
            self.received = Instant::now();
            if self.lagging != (view.lag_ms > 5000) {
                self.lagging = !self.lagging;
                if self.lagging {
                    eprintln!("World saves are over five seconds behind. Play continues.");
                } else {
                    eprintln!("World saves have caught up.");
                }
            }
        }
        self.correction = 0.;
        if self.film.is_some() {
            // Every participant renders exactly the host pose at this tick.
            self.correction = correct(world, self.target, 0., 1.);
            return self.remote[1];
        }
        let age = self.received.elapsed().as_secs_f64();
        if age < 0.25 {
            self.correction = correct(world, self.target, age, 1. - (-dt / 0.1).exp());
        }
        between(self.remote, (age / self.interval).min(1.))
    }

    pub fn offline(&self) -> bool {
        self.failed.is_some() || self.live.as_ref().is_some_and(|net| !net.connected())
    }

    pub fn check(&self) -> Result<()> {
        if let Some(message) = &self.failed {
            anyhow::bail!("{message}");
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

fn correct(world: &mut Domain, target: Pickup, age: f64, amount: f64) -> f64 {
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

fn between([a, b]: [Pickup; 2], t: f64) -> Pickup {
    let at = |p: Location, q: Location| p.translated(q.relative_to(p).map(|x| x * t));
    Pickup {
        at: at(a.at, b.at),
        turn: turn(a.turn, b.turn, t),
        hubs: std::array::from_fn(|i| {
            (
                at(a.hubs[i].0, b.hubs[i].0),
                turn(a.hubs[i].1, b.hubs[i].1, t),
            )
        }),
        ..b
    }
}

/// The local pickup has a dedicated renderer. Draw the other truck as
/// separate rigid parts, using the same mesh and wheel axes.
#[derive(Default)]
pub struct Model(Option<[usize; 2]>);
impl Model {
    pub fn parts(&mut self, gpu: &Gpu, solids: &mut Solids, car: Pickup) -> [Part; 5] {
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
                key: u64::MAX - part as u64,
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
                hubs: [(at, turn); 4],
                velocity: [0.; 3],
                asleep: false,
                occupied: true,
            }
        };
        let mid = between([car(-1., 0.), car(3., 1.)], 0.5);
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
            hubs: start.wheels.map(|w| (w.position, w.orientation)),
            occupied: true,
            asleep: false,
        };
        let mut error = 1.;
        for _ in 0..60 {
            correct(&mut world, target, 0., 1. - (-1_f64 / 6.).exp());
            let next = target.at.relative_to(world.pose().position)[0];
            assert!(next > 0. && next < error);
            error = next;
        }
        assert!(error < 0.001);
    }
}
