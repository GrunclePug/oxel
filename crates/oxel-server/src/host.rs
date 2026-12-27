//! Two seats in one patch. Only the first can drive. The proof preassigns
//! the strip's address handles on both sides, and starts fresh links on join.
use crate::join::publication;
use crate::strip::{self, Strip};
use anyhow::{Context, Result, ensure};
use oxel_chunks::WorldStore;
use oxel_ground::{Controls, Domain, Location, TruckPose, TyreKind};
use oxel_net::loopback::{Conditions, Link};
use oxel_net::{Drive, Mover, Request, Snapshot};
use std::path::Path;

pub struct Wire {
    pub up: Link,
    pub down: Link,
    pub places: Link,
}

impl Wire {
    pub fn new(conditions: Conditions) -> Result<Self> {
        Ok(Self {
            up: Link::new(conditions)?,
            down: Link::new(conditions)?,
            places: Link::new(conditions)?,
        })
    }
}

pub fn controls(d: Drive) -> Controls {
    Controls {
        throttle: f64::from(d.throttle) / 255.,
        steer: (f64::from(d.steer) / 127.).max(-1.),
        brake: d.brake,
        tyre: TyreKind::Mud,
        ..Controls::default()
    }
}

pub fn position(p: &TruckPose) -> [f64; 3] {
    p.position.relative_to(Location::ZERO)
}

fn mover(p: &TruckPose) -> Mover {
    Mover {
        id: 1,
        position_mm: position(p).map(|v| (v * 1000.).round() as i32),
        orientation: p.orientation.map(|v| (v * 32767.).round() as i16),
        velocity_cm_s: p.velocity.map(|v| (v * 100.).round() as i16),
        angular_mrad_s: p.angular_velocity.map(|v| (v * 1000.).round() as i16),
    }
}

pub struct Host {
    pub world: Domain,
    pub strip: Strip,
    left: [bool; 2],
    pub disk: WorldStore,
    drive: Drive,
    received: u32,
}

impl Host {
    pub fn new(path: &Path) -> Result<Self> {
        let disk = strip::open(path)?;
        let strip = Strip::load(&disk, disk.head()?)?;
        Ok(Self {
            world: Domain::new_with_pickup(strip.clone()),
            strip,
            left: [false; 2],
            disk,
            drive: Drive {
                brake: true,
                ..Drive::default()
            },
            received: 0,
        })
    }

    pub fn receive(&mut self, wires: &mut [Wire; 2], now: u32) {
        for (id, wire) in wires.iter_mut().enumerate() {
            let left = &mut self.left[id];
            while let Some(packet) = wire.up.receive(now) {
                if *left {
                    continue;
                }
                match Request::parse(packet.bytes()) {
                    Some(Request::Drive(d)) if id == 0 && d.seq > self.drive.seq => {
                        self.drive = d;
                        self.received = now;
                    }
                    Some(Request::Leave) => *left = true,
                    _ => {}
                }
            }
        }
    }

    pub fn step(&mut self, wires: &mut [Wire; 2], now: u32, dt: f64) {
        self.receive(wires, now);
        let mut drive = self.drive;
        if self.left[0] || now - self.received >= 250 {
            drive.throttle = 0;
            drive.brake = true;
        }
        self.world.step(dt, controls(drive));
    }

    pub fn publish(&mut self, wires: &mut [Wire; 2], now: u32) -> Result<()> {
        let pose = self.world.pose();
        for (id, wire) in wires.iter_mut().enumerate() {
            if !self.left[id] {
                let state = Snapshot {
                    time_us: u64::from(now) * 1000,
                    applied: if id == 0 { self.drive.seq } else { 0 },
                    mover: mover(&pose),
                };
                wire.down.send(now, &state.encode())?;
            }
        }
        if now.is_multiple_of(100) {
            let base = self.disk.head()?;
            let next = Strip::sample(&self.world)?;
            if next != self.strip {
                let version = base.version.checked_add(1).context("version full")?;
                let mut changes = next.changes(&self.strip, base.version, version, now)?;
                let records = || changes.iter().map(|(_, bytes)| bytes.as_slice());
                ensure!(
                    self.strip.apply(base.version, version, records())? == next,
                    "live heights differ from bands"
                );
                let batch = next.prepare(&self.strip, &self.disk, base, records())?;
                let head = self.disk.publish(batch)?;
                let header = publication(head, changes.len()).encode();
                for (id, wire) in wires.iter_mut().enumerate() {
                    if self.left[id] {
                        continue;
                    }
                    let row = if id == 0 {
                        pose.position.cell[1].div_euclid(16)
                    } else {
                        2
                    };
                    changes.sort_unstable_by_key(|(slot, _)| {
                        (row.abs_diff((*slot / 2) as i128 - 1), *slot)
                    });
                    wire.places.ordered(now, &header)?;
                    for (_, bytes) in &changes {
                        wire.places.ordered(now, bytes)?;
                    }
                }
                self.strip = next;
            }
        }
        Ok(())
    }

    pub fn empty(&self) -> bool {
        self.left == [true; 2]
    }
}
