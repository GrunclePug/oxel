//! One worker owns both ends of each loopback Quinn connection. The tick
//! swaps plain inputs and immutable publications. The worker never holds
//! the mailbox lock while encoding, delivering or checking a frame.
use super::{N, lane};
use crate::net::{Drive, Pace, Request, Snapshot, loopback::Conditions};
use crate::{
    host::Wire,
    join::{exchange, publication, read_head},
    strip::Strip,
};
use anyhow::{Context, Result, ensure};
use oxel_chunks::{Commit, Digest, digest};
use std::{
    sync::{Arc, Condvar, Mutex},
    thread::{self, JoinHandle},
};

pub struct Frame {
    pub number: u64,
    pub pace: Pace,
    pub poses: [Snapshot; N],
    pub strips: Vec<Strip>,
    pub roots: [Digest; N],
}

fn checksum(strips: &[Strip]) -> Digest {
    digest(&strips.iter().flat_map(Strip::bytes).collect::<Vec<_>>())
}

impl Frame {
    pub fn new(
        number: u64,
        pace: Pace,
        poses: [Snapshot; N],
        strips: Vec<Strip>,
        together: bool,
    ) -> Self {
        let roots = if together {
            [checksum(&strips); N]
        } else {
            std::array::from_fn(|i| checksum(&strips[i..=i]))
        };
        Self {
            number,
            pace,
            poses,
            strips,
            roots,
        }
    }
}

#[derive(Default)]
struct Mail {
    ask: Option<u32>,
    control: Option<Drive>,
    frame: Option<Arc<Frame>>,
    paused: bool,
    stop: bool,
}

#[derive(Default)]
struct Slot {
    mail: Mutex<Mail>,
    ready: Condvar,
}

pub struct Peer {
    slot: Arc<Slot>,
    job: Option<JoinHandle<Result<Stats>>>,
    command: Drive,
    received: u32,
    pub brakes: usize,
}

#[derive(Default)]
pub struct Stats {
    pub version: u64,
    pub checked: usize,
    pub slow: usize,
    pub up: u64,
    pub down: u64,
    pub slices: usize,
    pub network_ms: f64,
    pub gaps: usize,
}

impl Peer {
    pub fn start(seat: usize, together: bool) -> Result<Self> {
        let slot = Arc::new(Slot::default());
        let shared = slot.clone();
        let (send, recv) = std::sync::mpsc::sync_channel(1);
        let job = thread::Builder::new()
            .name(format!("client {seat}"))
            .spawn(move || {
                let mut wire = Wire::admit(
                    Conditions {
                        one_way_ms: 0,
                        lose_every: None,
                    },
                    seat as u8,
                )?;
                ensure!(wire.seat as usize == seat, "wrong driver");
                let first = input(&mut wire, 0)?;
                send.send(first)?;
                run(wire, &shared, seat, together)
            })?;
        let command = recv.recv().context("client startup")?;
        Ok(Self {
            slot,
            command,
            job: Some(job),
            received: 0,
            brakes: 0,
        })
    }

    /// Ask for the following sample while physics runs. An overdue seat
    /// holds its last control briefly and then brakes independently.
    pub fn control(&mut self, now: u32, next: u32, paused: bool) -> Drive {
        let mut mail = self.slot.mail.lock().expect("input slot");
        if let Some(d) = mail.control.take()
            && d.seq > self.command.seq
            && d.seq <= now + 1
        {
            self.received = d.seq - 1;
            self.command = d;
        }
        mail.paused = paused;
        mail.ask = Some(next);
        self.slot.ready.notify_one();
        let mut drive = self.command;
        if now.saturating_sub(self.received) >= 250 {
            drive.throttle = 0;
            drive.brake = true;
            self.brakes += 1;
        }
        drive
    }

    pub fn post(&self, frame: Arc<Frame>) {
        self.slot.mail.lock().expect("frame slot").frame = Some(frame);
        self.slot.ready.notify_one();
    }

    fn close(&self) {
        let mut mail = self.slot.mail.lock().expect("close slot");
        mail.stop = true;
        mail.paused = false;
        self.slot.ready.notify_one();
    }

    pub fn finish(mut self) -> Result<Stats> {
        self.close();
        self.job
            .take()
            .expect("live peer")
            .join()
            .map_err(|_| anyhow::anyhow!("client panicked"))?
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        if let Some(job) = self.job.take() {
            self.close();
            let _ = job.join();
        }
    }
}

fn input(wire: &mut Wire, now: u32) -> Result<Drive> {
    let d = Drive {
        seq: now + 1,
        ..crate::script(now % 4700 + 400)
    };
    wire.up.send(0, Request::Drive(d).encode(&mut [0; 8]))?;
    let packet = wire.up.receive(0).context("lost control")?;
    let Some(Request::Drive(d)) = Request::parse(packet.bytes()) else {
        anyhow::bail!("bad control")
    };
    Ok(d)
}

fn run(mut wire: Wire, slot: &Slot, seat: usize, together: bool) -> Result<Stats> {
    let range = if together { 0..N } else { seat..seat + 1 };
    let mut client = vec![Strip::default(); range.len()];
    let mut root = checksum(&client);
    let mut stats = Stats::default();
    loop {
        let (ask, frame, stop) = {
            let mail = slot.mail.lock().expect("worker slot");
            let mut mail = slot
                .ready
                .wait_while(mail, |m| {
                    !m.stop && (m.paused || (m.ask.is_none() && m.frame.is_none()))
                })
                .expect("worker wake");
            (mail.ask.take(), mail.frame.take(), mail.stop)
        };
        let start = crate::measure::clock();
        if let Some(now) = ask
            && !stop
        {
            let command = input(&mut wire, now)?;
            slot.mail.lock().expect("control slot").control = Some(command);
        }
        if let Some(frame) = frame {
            // This worker knows which root the receiver has installed.
            // Coalesce directly against that base after a skipped publication.
            let pace = exchange(&mut wire.places, &frame.pace.encode())?;
            let pace = Pace::parse(pace.bytes()).context("bad pace")?;
            ensure!(pace == frame.pace, "clocks differ");
            stats.slow += usize::from(pace.slow());
            let mut batches = Vec::new();
            let mut count = 0;
            for (old, i) in client.iter().zip(range.clone()) {
                let pose = frame.poses[i];
                ensure!(pose.time_us == pace.time_us, "pose from another tick");
                wire.down.send(0, &pose.encode())?;
                let msg = wire.down.receive(0).context("lost pose")?;
                ensure!(Snapshot::parse(msg.bytes()) == Some(pose), "bad pose");
                let delta = frame.strips[i].changes_at(
                    old,
                    stats.version,
                    frame.number,
                    pace.time_us,
                    lane(i, together),
                )?;
                count += delta.len();
                batches.push(delta);
            }
            let current = Commit {
                version: frame.number,
                parent: root,
                root: frame.roots[seat],
            };
            let packet = exchange(&mut wire.places, &publication(current, count).encode())?;
            let head = read_head(&packet, count as u32)?;
            ensure!(
                head.parent == root && head.version > stats.version,
                "bad parent"
            );
            let mut next = Vec::new();
            for ((old, i), batch) in client.iter().zip(range.clone()).zip(batches) {
                let packets = batch
                    .iter()
                    .map(|(_, bytes)| exchange(&mut wire.places, bytes))
                    .collect::<Result<Vec<_>>>()?;
                next.push(old.apply_at(
                    stats.version,
                    head.version,
                    packets.iter().map(|p| p.bytes()),
                    lane(i, together),
                )?);
            }
            ensure!(checksum(&next) == head.root, "incomplete client view");
            client = next;
            root = head.root;
            stats.gaps += usize::from(head.version > stats.version + 1);
            stats.version = head.version;
            stats.checked += 1;
            stats.slices += count;
        }
        stats.network_ms += start.elapsed().as_secs_f64() * 1000.;
        if stop {
            break;
        }
    }
    stats.up = wire.up.traffic().bytes;
    stats.down = wire.down.traffic().bytes + wire.places.traffic().bytes;
    Ok(stats)
}
