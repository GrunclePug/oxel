//! The driver runs a second pickup. Its short-term motion between snapshots
//! supplies the prediction. Only presentation is reconciled in this proof.
use crate::host::{Wire, controls, position};
use crate::net::{Drive, Publication, Snapshot, loopback::Datagram};
use crate::strip::{self, COUNT, Strip, bed};
use anyhow::{Context, Result, ensure};
use oxel_chunks::WorldStore;
use oxel_ground::Domain;
use std::collections::VecDeque;
use std::path::Path;

pub enum Coverage {
    Current,
    MissingParent,
}

pub struct Viewer {
    pub strip: Strip,
    pub disk: WorldStore,
    pub frame: oxel_chunks::Commit,
    pub live: WorldStore,
    pub save_lag: u32,
    pending: Option<Publication>,
    batch: Vec<Datagram>,
    pub state: Option<Snapshot>,
    pub echoes: Vec<u32>,
    pub arrivals: u32,
    pub first_rut: Option<u32>,
}

impl Viewer {
    pub fn new(path: &Path) -> Result<Self> {
        let disk = strip::open(path)?;
        let strip = Strip::load(&disk, disk.head()?)?;
        let live = strip.live()?;
        Ok(Self {
            disk,
            frame: live.head()?,
            live,
            save_lag: 0,
            strip,
            pending: None,
            batch: Vec::with_capacity(COUNT),
            state: None,
            echoes: Vec::with_capacity(120),
            arrivals: 0,
            first_rut: None,
        })
    }

    pub fn receive(&mut self, wire: &mut Wire, now: u32) -> Result<Coverage> {
        while let Some(packet) = wire.down.receive(now) {
            let bytes = packet.bytes();
            let s = Snapshot::parse(bytes).context("invalid snapshot")?;
            if self.state.is_none_or(|old| s.time_us > old.time_us) {
                self.state = Some(s);
                self.arrivals += 1;
                if s.applied > 0 {
                    // In the script the sequence is send time in ms plus one.
                    self.echoes.push(now - (s.applied - 1));
                }
            }
        }
        while let Some(packet) = wire.places.receive(now) {
            let Some(header) = self.pending else {
                if let Some(lag) = crate::net::SaveLag::parse(packet.bytes()) {
                    self.save_lag = lag.0;
                    continue;
                }
                let h = Publication::parse(packet.bytes()).context("missing commit")?;
                ensure!(h.slices <= COUNT as u32, "oversized batch");
                if h.slices == 0 {
                    if h.version <= self.frame.version {
                        continue;
                    }
                    if self.frame.root != h.parent
                        || h.version != self.frame.version + 1
                        || h.root != h.parent
                    {
                        return Ok(Coverage::MissingParent);
                    }
                    self.frame = self.live.commit(self.frame, &[], &[])?;
                    if self.frame.version.is_multiple_of(20) {
                        self.live.collect(&[])?;
                    }
                    continue;
                }
                self.pending = Some(h);
                continue;
            };
            self.batch.push(packet);
            if self.batch.len() < header.slices as usize {
                continue;
            }
            let parent = self.frame;
            self.pending = None;
            if header.version <= parent.version {
                self.batch.clear();
                continue;
            }
            if header.parent != parent.root || header.version != parent.version + 1 {
                self.batch.clear();
                return Ok(Coverage::MissingParent);
            }
            let next = self.strip.apply(
                parent.version,
                header.version,
                self.batch.iter().map(Datagram::bytes),
            )?;
            let batch = next.prepare(
                &self.strip,
                &self.live,
                parent,
                self.batch.iter().map(Datagram::bytes),
            )?;
            let head = batch.result();
            ensure!(
                head.root == header.root && head.version == header.version,
                "different height root"
            );
            self.frame = self.live.publish(batch)?;
            if head.version.is_multiple_of(20) {
                self.live.collect(&[])?;
            }
            self.strip = next;
            self.batch.clear();
            if self.first_rut.is_none() && self.strip.ruts().iter().all(|&d| d >= 10) {
                self.first_rut = Some(now);
            }
        }
        Ok(Coverage::Current)
    }

    pub fn estimate(&self, now: u32) -> Option<[f64; 3]> {
        let s = self.state?;
        let dt = age(s, now).min(0.2);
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
