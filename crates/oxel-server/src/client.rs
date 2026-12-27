//! The driver runs a second pickup. Its short-term motion between snapshots
//! supplies the prediction. Only presentation is reconciled in this proof.
use crate::host::{Wire, controls, position};
use crate::strip::{Strip, bed};
use anyhow::{Result, ensure};
use oxel_ground::Domain;
use oxel_net::{Drive, Request, Snapshot};
use std::collections::VecDeque;

#[derive(Default)]
pub struct Viewer {
    pub strip: Strip,
    pub state: Option<Snapshot>,
    pub echoes: Vec<u32>,
    pub arrivals: u32,
    pub first_rut: Option<u32>,
}

impl Viewer {
    pub fn receive(&mut self, wire: &mut Wire, now: u32) -> Result<()> {
        while let Some(packet) = wire.down.receive(now) {
            let bytes = packet.bytes();
            if let Some(s) = Snapshot::parse(bytes) {
                if self.state.is_none_or(|old| s.time_us > old.time_us) {
                    self.state = Some(s);
                    self.arrivals += 1;
                    if s.applied > 0 {
                        // In the script the sequence is send time in ms plus one.
                        self.echoes.push(now - (s.applied - 1));
                    }
                }
                continue;
            }
            let slot = self.strip.install(bytes)?;
            if self.first_rut.is_none() && self.strip.ruts().iter().all(|&d| d >= 10) {
                self.first_rut = Some(now);
            }
            let have = Request::Have {
                handle: slot as u32,
                version: self.strip.cubes[slot].version,
            };
            wire.up.send(now, have.encode(&mut [0; 13]))?;
        }
        Ok(())
    }

    pub fn estimate(&self, now: u32) -> Option<[f64; 3]> {
        let s = self.state?;
        let dt = age(s, now).min(0.1);
        Some(std::array::from_fn(|i| {
            f64::from(s.mover.position_mm[i]) / 1000.
                + f64::from(s.mover.velocity_cm_s[i]) * dt / 100.
        }))
    }
}

fn age(s: Snapshot, now: u32) -> f64 {
    (u64::from(now) * 1000 - s.time_us) as f64 / 1e6
}

struct Motion {
    at: u64,
    position: [f64; 3],
    velocity: [f64; 3],
}

pub struct Driver {
    world: Domain,
    history: VecDeque<Motion>,
}

impl Driver {
    pub fn new() -> Self {
        Self {
            world: Domain::on_test_bed(bed()),
            history: VecDeque::with_capacity(32),
        }
    }

    pub fn step(&mut self, now: u32, dt: f64, drive: Drive) {
        self.world.step(dt, controls(drive));
        let pose = self.world.pose();
        if self.history.len() == 32 {
            self.history.pop_front();
        }
        self.history.push_back(Motion {
            at: u64::from(now) * 1000,
            position: position(&pose),
            velocity: pose.velocity,
        });
    }

    pub fn estimate(&self, now: u32, s: Snapshot) -> Result<[f64; 3]> {
        ensure!(s.time_us <= u64::from(now) * 1000, "future snapshot");
        let from = self.history.iter().find(|m| m.at == s.time_us);
        let Some((from, to)) = from.zip(self.history.back()) else {
            return Ok(s.mover.position_mm.map(|v| f64::from(v) / 1000.));
        };
        // Anchor local displacement to the received pose and velocity at
        // the same instant. No access to the server's current simulation.
        Ok(std::array::from_fn(|i| {
            let dv = f64::from(s.mover.velocity_cm_s[i]) / 100. - from.velocity[i];
            f64::from(s.mover.position_mm[i]) / 1000. + to.position[i] - from.position[i]
                + dv * age(s, now)
        }))
    }
}
