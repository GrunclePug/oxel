//! Only the worker sees the save file. The tick hands off complete replacement
//! bands, so overwriting the same tyre track never lengthens the queue.
use anyhow::{Context, Result, ensure};
use oxel_chunks::{Address, Band, Commit, Edit, WorldStore};
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

type Key = (Address, u16, u32);
#[derive(Default)]
struct Dirty {
    bands: BTreeMap<Key, Vec<u8>>,
    since: Option<u32>,
    time: u32,
}

impl Dirty {
    fn bytes(&self) -> usize {
        self.bands.values().map(Vec::len).sum()
    }

    fn save(&self, store: &WorldStore, delay: Duration) -> Result<Commit> {
        let head = store.head()?;
        let mut edits = Vec::new();
        for (&(address, quantity, step), bytes) in &self.bands {
            let band = Band { quantity, step };
            let values = (!bytes.is_empty()).then_some(bytes.as_slice());
            if store.read(head.root, address, band)?.as_deref() != values {
                edits.push(Edit {
                    address,
                    band,
                    values,
                });
            }
        }
        if edits.is_empty() {
            return Ok(head);
        }
        let prepared = if edits[0].band.quantity == 1 {
            crate::strip::Strip::save(store, head, &edits, self.time)?
        } else {
            store.prepare(head, &edits, &[])?
        };
        // Inject one delay per durable publication. Real filesystem syncs
        // still run inside publish, and their cost is additional.
        if !delay.is_zero() {
            thread::sleep(delay);
        }
        Ok(store.publish(prepared)?)
    }
}

type Receipt = (Dirty, Result<Commit>);

pub struct Saves {
    pending: Dirty,
    flight: Option<(u32, usize)>,
    send: mpsc::SyncSender<Dirty>,
    done: mpsc::Receiver<Receipt>,
    worker: JoinHandle<()>,
    next: u32,
    failure: Option<anyhow::Error>,
    history: VecDeque<Vec<u8>>,
    history_bytes: usize,
    budget: usize,
    pub durable: Commit,
}

impl Saves {
    pub fn new(store: Arc<WorldStore>, delay: Duration) -> Result<Self> {
        let durable = store.head()?;
        let (send, queue) = mpsc::sync_channel::<Dirty>(1);
        let (ack, done) = mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name("world save".into())
            .spawn(move || {
                for batch in queue {
                    let result = batch.save(&store, delay);
                    if ack.send((batch, result)).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            send,
            done,
            worker,
            durable,
            next: 1000,
            flight: None,
            failure: None,
            pending: Dirty::default(),
            history: VecDeque::new(),
            history_bytes: 0,
            budget: 1 << 20,
        })
    }

    /// Empty bytes restore the generator. Amount bands are final signed
    /// offsets, never a queue of increments. This proof has no outside supply.
    pub fn change(&mut self, now: u32, address: Address, band: Band, bytes: Vec<u8>) {
        self.pending.since.get_or_insert(now);
        self.pending.time = now;
        self.pending
            .bands
            .insert((address, band.quantity, band.step), bytes);
    }

    pub fn remember(&mut self, bytes: &[u8]) {
        self.history.push_back(bytes.to_vec());
        self.history_bytes += bytes.len();
    }

    fn bytes(&self) -> usize {
        self.pending.bytes() + self.flight.map_or(0, |(_, n)| n)
    }

    fn failed(&mut self, old: Dirty, error: anyhow::Error) {
        // Do not retry an uncertain publication against a guessed parent.
        // Keep the latest value of every band for recovery off the tick.
        self.pending.since = old.since;
        for (key, value) in old.bands {
            self.pending.bands.entry(key).or_insert(value);
        }
        self.failure = Some(error);
    }

    fn complete(&mut self, (batch, result): Receipt) {
        self.flight = None;
        match result {
            Ok(head) => self.durable = head,
            Err(e) => self.failed(batch, e),
        }
    }

    fn submit(&mut self, now: u32) {
        if let Some(oldest) = self.pending.since {
            let batch = std::mem::take(&mut self.pending);
            let size = batch.bytes();
            match self.send.try_send(batch) {
                Ok(()) => {
                    self.flight = Some((oldest, size));
                    self.next = now.saturating_add(1000);
                }
                Err(mpsc::TrySendError::Full(batch) | mpsc::TrySendError::Disconnected(batch)) => {
                    self.failed(batch, anyhow::anyhow!("save worker unavailable"))
                }
            }
        }
    }

    /// Return the age of the oldest unacknowledged change for the HUD.
    pub fn tick(&mut self, now: u32) -> u32 {
        if let Ok(receipt) = self.done.try_recv() {
            self.complete(receipt);
        }
        if now >= self.next && self.flight.is_none() && self.failure.is_none() {
            self.submit(now);
        }
        let room = self.budget.saturating_sub(self.bytes());
        while self.history_bytes > room {
            self.history_bytes -= self.history.pop_front().expect("counted history").len();
        }
        self.flight
            .map(|(at, _)| at)
            .or(self.pending.since)
            .map_or(0, |at| now.saturating_sub(at))
    }

    /// Called after physics stops. A failed save must never look like success.
    pub fn drain(mut self) -> Result<Commit> {
        if self.flight.is_some() {
            let receipt = self.done.recv().context("lost save worker")?;
            self.complete(receipt);
        }
        if self.failure.is_none() && self.pending.since.is_some() {
            self.submit(self.pending.time);
            if self.flight.is_some() {
                let receipt = self.done.recv().context("lost final save")?;
                self.complete(receipt);
            }
        }
        drop(self.send);
        ensure!(self.worker.join().is_ok(), "save worker panicked");
        if let Some(error) = self.failure {
            return Err(error);
        }
        Ok(self.durable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dig::{address, open};
    const BAND: Band = Band {
        quantity: 2,
        step: 1,
    };

    #[test]
    fn one_hour_without_an_ack_has_bounded_dirty_values() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Arc::new(open(&dir.path().join("store"))?);
        let mut saves = Saves::new(store.clone(), Duration::ZERO)?;
        saves.budget = 65536;
        // Prevent submission to model a stopped disk independently of wall time.
        saves.next = u32::MAX;
        for second in 0..3600 {
            for player in 0..8 {
                let cube = player * 128 + second % 16;
                let mut data = vec![0; 512];
                let n = i64::from(second);
                data[..8].copy_from_slice(&n.to_le_bytes());
                data[8..16].copy_from_slice(&(-n).to_le_bytes());
                saves.change(second * 1000, address(cube), BAND, data);
            }
            saves.remember(&[1; 512]);
            assert_eq!(saves.tick(second * 1000), second * 1000);
        }
        assert_eq!(saves.bytes(), 65536);
        assert_eq!(saves.history_bytes, 0);
        let head = saves.drain()?;
        assert_eq!(head.version, 1);
        for player in 0..8 {
            for slot in 0..16 {
                let bytes = store
                    .read(head.root, address(player * 128 + slot), BAND)?
                    .unwrap();
                assert_eq!(bytes[..8], i64::from(3584 + slot).to_le_bytes());
            }
        }
        Ok(())
    }

    #[test]
    fn a_late_ack_cannot_erase_a_newer_value() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Arc::new(open(&dir.path().join("store"))?);
        let mut saves = Saves::new(store.clone(), Duration::from_millis(5))?;
        saves.change(10, address(1), BAND, vec![0; 16]);
        saves.tick(1000);
        let bytes = [1_i64, -1].map(i64::to_le_bytes).as_flattened().to_vec();
        saves.change(1010, address(1), BAND, bytes.clone());
        assert_eq!(saves.bytes(), 32);
        let head = saves.drain()?;
        assert_eq!(head.version, 2);
        assert_eq!(store.read(head.root, address(1), BAND)?, Some(bytes));
        Ok(())
    }

    #[test]
    fn both_seats_see_lag_and_can_still_excavate() -> Result<()> {
        use oxel_ground::{Brush, Location, Tool};
        let dir = tempfile::tempdir()?;
        let mut rig = crate::Session::new(dir.path(), 30)?;
        rig.host.saves.next = u32::MAX;
        let point = Location::ZERO;
        let shovel = Brush {
            tool: Tool::Excavate,
            ..Brush::default()
        };
        rig.host.world.brush(point, shovel, 0.1);
        for now in [50, 5050, 5100] {
            rig.host.publish(&mut rig.wires, now)?;
            rig.receive_updates(now + 15)?;
            for viewer in &rig.viewers {
                assert_eq!(viewer.save_lag, if now > 5050 { 5050 } else { 0 });
            }
        }
        let first = rig.host.strip.clone();
        rig.host.world.brush(point, shovel, 0.1);
        rig.host.saves.next = 0;
        rig.host.publish(&mut rig.wires, 5150)?;
        assert!(first != rig.host.strip);
        assert_eq!(rig.host.frame.version, 4);
        assert_eq!(rig.host.saves.durable.version, 0);
        let ack = rig.host.saves.done.recv_timeout(Duration::from_secs(10))?;
        rig.host.saves.complete(ack);
        rig.host.publish(&mut rig.wires, 5200)?;
        rig.receive_updates(5500)?;
        for viewer in &rig.viewers {
            assert_eq!(viewer.save_lag, 0);
            assert_eq!(viewer.frame.version, 5);
            assert!(viewer.strip == rig.host.strip);
        }
        assert_eq!(rig.host.saves.drain()?.version, 1);
        Ok(())
    }
}
