//! Two seats in one patch. Only the first can drive. The proof preassigns
//! the strip's address handles on both sides, and starts fresh links on join.
use crate::join::publication;
use crate::save::Saves;
use crate::strip::{self, Strip};
use anyhow::{Context, Result, ensure};
use oxel_chunks::WorldStore;
use oxel_ground::{Controls, Domain, Location, TruckPose, TyreKind};
use oxel_net::loopback::{Conditions, Link};
use oxel_net::transport::{Direction, LocalIssuer, Quinn};
use oxel_net::{Drive, Mover, Request, Snapshot};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

/// Charge before decoding, including invalid input. Each seat has its own budget.
#[derive(Default)]
struct Intake {
    second: u32,
    used: u32,
}

impl Intake {
    fn accept(&mut self, now: u32, bytes: &[u8]) -> Option<Request> {
        if now / 1000 > self.second {
            self.second = now / 1000;
            self.used = 0;
        }
        if self.used >= 120 {
            return None;
        }
        self.used += 1;
        Request::parse(bytes)
    }
}

pub struct Wire {
    intake: Intake,
    pub seat: u8,
    pub up: Link,
    pub down: Link,
    pub places: Link,
}

impl Wire {
    pub fn new(conditions: Conditions) -> Result<Self> {
        Self::admit(conditions, 0)
    }

    pub fn admit(conditions: Conditions, seat: u8) -> Result<Self> {
        let issuer = LocalIssuer(seat);
        let (seat, peer) = Quinn::connect(&issuer, &issuer.ticket())?;
        let peer = Rc::new(peer);
        let mut up = Link::over(peer.clone(), Direction::ToHost, conditions);
        let mut down = Link::over(peer.clone(), Direction::ToPlayer, conditions);
        if conditions.lose_every.is_some() {
            up.reorder();
            down.reorder();
        }
        Ok(Self {
            seat,
            intake: Intake::default(),
            up,
            down,
            places: Link::over(peer, Direction::ToPlayer, conditions),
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
    pub disk: Arc<WorldStore>,
    pub frame: oxel_chunks::Commit,
    pub live: WorldStore,
    pub saves: Saves,
    warned: bool,
    drive: Drive,
    received: u32,
}

impl Host {
    pub fn new(path: &Path) -> Result<Self> {
        let disk = Arc::new(strip::open(path)?);
        let strip = Strip::load(&disk, disk.head()?)?;
        let live = strip.live()?;
        Ok(Self {
            world: Domain::new_with_pickup(strip.clone()),
            frame: live.head()?,
            live,
            saves: Saves::new(disk.clone())?,
            warned: false,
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
                match wire.intake.accept(now, packet.bytes()) {
                    Some(Request::Drive(d))
                        if wire.seat == 0 && id == 0 && d.seq > self.drive.seq =>
                    {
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
        let base = self.frame;
        let next = Strip::sample(&self.world)?;
        let version = base.version.checked_add(1).context("version full")?;
        let mut changes = next.changes(&self.strip, base.version, version, now)?;
        let records = || changes.iter().map(|(_, bytes)| bytes.as_slice());
        ensure!(
            self.strip.apply(base.version, version, records())? == next,
            "live heights differ from bands"
        );
        let batch = next.prepare(&self.strip, &self.live, base, records())?;
        let size = batch.bytes();
        let head = self.live.publish(batch)?;
        next.queue(&self.strip, now, &mut self.saves);
        self.frame = head;
        self.saves.remember(head, size);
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
            changes
                .sort_unstable_by_key(|(slot, _)| (row.abs_diff((*slot / 2) as i128 - 1), *slot));
            wire.places.ordered(now, &header)?;
            for (_, bytes) in &changes {
                wire.places.ordered(now, bytes)?;
            }
        }
        self.strip = next;
        let lag = self.saves.tick(now);
        if head.version.is_multiple_of(20) {
            self.live.collect(&self.saves.pins())?;
        }
        if (lag > 5000) != self.warned {
            self.warned = lag > 5000;
            for (i, wire) in wires.iter_mut().enumerate() {
                if !self.left[i] {
                    wire.places.ordered(
                        now,
                        &oxel_net::SaveLag(if self.warned { lag } else { 0 }).encode(),
                    )?;
                }
            }
        }
        Ok(())
    }

    pub fn empty(&self) -> bool {
        self.left == [true; 2]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn per_seat_budget_counts_malformed_frames_before_decoding() -> Result<()> {
        let mut wire = crate::join::connection()?;
        for bytes in [&[0xff][..], &[1, 0], &[1, 0, 0, 0, 0, 0, 0, 2]] {
            let packet = crate::join::exchange(&mut wire.up, bytes)?;
            assert!(wire.intake.accept(0, packet.bytes()).is_none());
        }
        let msg = Request::Drive(Drive::default());
        let mut accepted = 0;
        for _ in 0..240 {
            wire.up.send(50, msg.encode(&mut [0; 8]))?;
            let packet = wire.up.receive(50).context("missing test command")?;
            accepted += usize::from(wire.intake.accept(50, packet.bytes()).is_some());
        }
        assert_eq!(accepted, 117);
        assert_eq!(Intake::default().accept(50, &[3]), Some(Request::Leave));
        assert_eq!(wire.intake.accept(1000, &[3]), Some(Request::Leave));
        Ok(())
    }
}
