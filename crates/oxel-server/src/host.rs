//! Two seats in one patch. Only the first can drive. The proof preassigns
//! the strip's address handles on both sides, and starts fresh links on join.
use crate::strip::{COUNT, Strip, bed};
use anyhow::Result;
use oxel_ground::{Controls, Domain, Location, TruckPose, TyreKind};
use oxel_net::loopback::{Conditions, Link};
use oxel_net::{Drive, Mover, Request, Snapshot};
use std::cmp::Reverse;

pub struct Wire {
    pub up: Link,
    pub down: Link,
}

impl Wire {
    pub fn new(conditions: Conditions) -> Result<Self> {
        Ok(Self {
            up: Link::new(conditions)?,
            down: Link::new(conditions)?,
        })
    }
}

#[derive(Default)]
struct Peer {
    installed: [u64; COUNT],
    sent: [(u64, u32); COUNT],
    left: bool,
}

impl Peer {
    fn send(&mut self, link: &mut Link, strip: &Strip, now: u32, row: i128) -> Result<()> {
        let mut order = std::array::from_fn::<_, COUNT, _>(|s| s);
        order.sort_unstable_by_key(|&s| {
            (
                row.abs_diff((s / 2) as i128 - 1),
                Reverse(strip.cubes[s].version),
                s,
            )
        });
        let mut budget = 8;
        for s in order {
            let cube = &strip.cubes[s];
            if self.installed[s] >= cube.version {
                continue;
            }
            let (version, time) = self.sent[s];
            if version == cube.version && now - time < 200 {
                continue;
            }
            link.send(now, &cube.bytes)?;
            self.sent[s] = (cube.version, now);
            budget -= 1;
            if budget == 0 {
                break;
            }
        }
        Ok(())
    }

    fn caught_up(&self, strip: &Strip) -> bool {
        strip
            .cubes
            .iter()
            .zip(self.installed)
            .all(|(cube, v)| cube.version == v)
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
    peers: [Peer; 2],
    drive: Drive,
    received: u32,
}

impl Host {
    pub fn new() -> Self {
        Self {
            world: Domain::on_test_bed(bed()),
            strip: Strip::default(),
            peers: Default::default(),
            drive: Drive {
                brake: true,
                ..Drive::default()
            },
            received: 0,
        }
    }

    pub fn restored(strip: Strip) -> Result<Self> {
        Ok(Self {
            world: strip.restored_ground()?,
            strip,
            peers: Default::default(),
            drive: Drive::default(),
            received: 0,
        })
    }

    pub fn receive(&mut self, wires: &mut [Wire; 2], now: u32) -> Result<()> {
        for (id, wire) in wires.iter_mut().enumerate() {
            let peer = &mut self.peers[id];
            while let Some(packet) = wire.up.receive(now) {
                if peer.left {
                    continue;
                }
                match Request::parse(packet.bytes()) {
                    Some(Request::Drive(d)) if id == 0 && d.seq > self.drive.seq => {
                        self.drive = d;
                        self.received = now;
                    }
                    Some(Request::Have { handle, version }) => {
                        let s = handle as usize;
                        if s < COUNT && version == peer.sent[s].0 {
                            peer.installed[s] = version;
                        }
                    }
                    Some(Request::Leave) => peer.left = true,
                    _ => {}
                }
            }
        }
        Ok(())
    }

    pub fn step(&mut self, wires: &mut [Wire; 2], now: u32, dt: f64) -> Result<()> {
        self.receive(wires, now)?;
        let mut drive = self.drive;
        if self.peers[0].left || now - self.received >= 250 {
            drive.throttle = 0;
            drive.brake = true;
        }
        self.world.step(dt, controls(drive));
        Ok(())
    }

    pub fn publish(&mut self, wires: &mut [Wire; 2], now: u32, driving: bool) -> Result<()> {
        if driving && now.is_multiple_of(100) {
            self.strip.sample(&self.world, now)?;
        }
        let pose = self.world.pose();
        for (id, wire) in wires.iter_mut().enumerate() {
            let peer = &mut self.peers[id];
            if peer.left {
                continue;
            }
            if driving {
                let state = Snapshot {
                    time_us: u64::from(now) * 1000,
                    applied: if id == 0 { self.drive.seq } else { 0 },
                    mover: mover(&pose),
                };
                wire.down.send(now, &state.encode())?;
            }
            let row = if id == 0 {
                pose.position.cell[1].div_euclid(16)
            } else {
                2
            };
            peer.send(&mut wire.down, &self.strip, now, row)?;
        }
        Ok(())
    }

    pub fn caught_up(&self) -> bool {
        self.peers.iter().all(|p| p.caught_up(&self.strip))
    }

    pub fn empty(&self) -> bool {
        self.peers.iter().all(|p| p.left)
    }
}
