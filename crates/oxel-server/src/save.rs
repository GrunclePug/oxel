//! Only the worker sees the save file. The tick hands off complete replacement
//! bands, so overwriting the same tyre track never lengthens the queue.
use anyhow::{Context, Result, ensure};
use oxel_chunks::{Address, Band, Commit, Edit, WorldStore};
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

type Row = Box<dyn Fn() -> Result<Vec<u8>> + Send>;
type Key = (Address, u16, u32);
#[derive(Default)]
struct Dirty {
    bands: BTreeMap<Key, Vec<u8>>,
    rows: BTreeMap<(u16, usize), (usize, Row)>,
    since: Option<u32>,
    time: u32,
}

impl Dirty {
    fn bytes(&self) -> usize {
        self.bands.values().map(Vec::len).sum::<usize>()
            + self.rows.values().map(|(n, _)| n).sum::<usize>()
    }

    fn save(&self, store: &WorldStore) -> Result<(Commit, Written)> {
        let start = crate::measure::clock();
        let head = store.head()?;
        let mut pages = BTreeMap::new();
        for (&(kind, slot), (_, encode)) in &self.rows {
            crate::restart::store::pages(
                store,
                head,
                kind,
                slot,
                &encode()?,
                |address, band, bytes| {
                    pages.insert((address, band.quantity, band.step), bytes);
                },
            )?;
        }
        let mut edits = Vec::new();
        for (&(address, quantity, step), bytes) in self.bands.iter().chain(&pages) {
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
            return Ok((head, Written::default()));
        }
        let prepared = if edits.iter().all(|e| e.band.quantity == 1) {
            crate::strip::Strip::save(store, head, &edits, self.time)?
        } else {
            store.prepare(head, &edits, &[])?
        };
        let staged = prepared.bytes();
        let ready = crate::measure::clock();
        let commit = store.publish(prepared)?;
        let written = Written {
            commits: 1,
            prepare: ready - start,
            publish: ready.elapsed(),
            bands: edits.len(),
            payload: edits.iter().filter_map(|e| e.values).map(<[u8]>::len).sum(),
            staged,
            movers: edits
                .iter()
                .filter(|e| crate::restart::store::mover(e.band.quantity))
                .filter_map(|e| e.values)
                .map(<[u8]>::len)
                .sum(),
        };
        Ok((commit, written))
    }
}

#[derive(Default, Debug)]
pub struct Written {
    pub bands: usize,
    pub payload: usize,
    pub staged: usize,
    pub movers: usize,
    pub commits: usize,
    pub prepare: Duration,
    pub publish: Duration,
}

type Receipt = Result<(Commit, Written), (Dirty, anyhow::Error)>;

pub struct Saves {
    pending: Dirty,
    flight: Option<(u32, usize)>,
    send: mpsc::SyncSender<Dirty>,
    done: mpsc::Receiver<Receipt>,
    worker: JoinHandle<()>,
    next: u32,
    urgent: bool,
    failure: Option<anyhow::Error>,
    history: VecDeque<(Commit, usize)>,
    history_bytes: usize,
    budget: usize,
    pub durable: Commit,
    written: Written,
}

impl Saves {
    pub fn new(store: Arc<WorldStore>) -> Result<Self> {
        let durable = store.head()?;
        let (send, queue) = mpsc::sync_channel::<Dirty>(1);
        let (ack, done) = mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name("world save".into())
            .spawn(move || {
                for batch in queue {
                    // Release the frozen sheets here too. Only a failed write
                    // needs to return its data to the simulation.
                    let result = batch.save(&store).map_err(|error| (batch, error));
                    if ack.send(result).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            send,
            done,
            worker,
            durable,
            written: Written::default(),
            next: 1000,
            urgent: false,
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

    /// Keep only the newest immutable snapshot per row, even if sync stalls.
    /// The worker owns serialization, page compression and the parent comparison.
    pub fn row(
        &mut self,
        now: u32,
        key: (u16, usize),
        bytes: usize,
        encode: impl Fn() -> Result<Vec<u8>> + Send + 'static,
    ) {
        self.pending.since.get_or_insert(now);
        self.pending.time = now;
        self.pending.rows.insert(key, (bytes, Box::new(encode)));
    }

    #[cfg(test)]
    pub(crate) fn await_publication(&mut self) -> Result<Commit> {
        ensure!(self.flight.is_some(), "no save submitted");
        let receipt = self.done.recv_timeout(Duration::from_secs(10))?;
        self.complete(receipt);
        ensure!(self.failure.is_none(), "save failed");
        Ok(self.durable)
    }

    pub fn writer_ready(&mut self) -> bool {
        if let Ok(receipt) = self.done.try_recv() {
            self.complete(receipt);
        }
        self.flight.is_none() && self.failure.is_none()
    }

    pub fn flush_soon(&mut self) {
        self.urgent = true;
    }

    pub fn remember(&mut self, frame: Commit, bytes: usize) {
        self.history.push_back((frame, bytes));
        self.history_bytes += bytes;
    }

    pub fn pins(&self) -> Vec<Commit> {
        self.history.iter().map(|&(head, _)| head).collect()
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
        for (key, row) in old.rows {
            self.pending.rows.entry(key).or_insert(row);
        }
        self.failure = Some(error);
    }

    fn complete(&mut self, result: Receipt) {
        self.flight = None;
        match result {
            Ok((head, n)) => {
                self.durable = head;
                self.written.bands += n.bands;
                self.written.payload += n.payload;
                self.written.staged += n.staged;
                self.written.movers += n.movers;
                self.written.commits += n.commits;
                self.written.prepare += n.prepare;
                self.written.publish += n.publish;
            }
            Err((batch, e)) => self.failed(batch, e),
        }
    }

    fn submit(&mut self, now: u32) {
        if let Some(oldest) = self.pending.since {
            let batch = std::mem::take(&mut self.pending);
            let size = batch.bytes();
            match self.send.try_send(batch) {
                Ok(()) => {
                    self.flight = Some((oldest, size));
                    self.urgent = false;
                    if now >= self.next {
                        self.next = (now / 1000 + 1).saturating_mul(1000);
                    }
                }
                Err(mpsc::TrySendError::Full(batch) | mpsc::TrySendError::Disconnected(batch)) => {
                    self.failed(batch, anyhow::anyhow!("save worker unavailable"))
                }
            }
        }
    }

    /// Return the age of the oldest unacknowledged change for the HUD.
    pub fn tick(&mut self, now: u32) -> u32 {
        if self.writer_ready() && (self.urgent || now >= self.next) {
            self.submit(now);
        }
        let room = self.budget.saturating_sub(self.bytes());
        while self.history_bytes > room || self.history.len() > 200 {
            self.history_bytes -= self.history.pop_front().expect("counted history").1;
        }
        self.flight
            .map(|(at, _)| at)
            .or(self.pending.since)
            .map_or(0, |at| now.saturating_sub(at))
    }

    /// Called after physics stops. A failed save must never look like success.
    pub fn drain(self) -> Result<Commit> {
        Ok(self.finish()?.0)
    }

    pub fn finish(mut self) -> Result<(Commit, Written)> {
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
        Ok((self.durable, self.written))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dig::{address, open};
    use std::time::Duration;
    const BAND: Band = Band {
        quantity: 2,
        step: 1,
    };

    #[test]
    fn an_early_leave_does_not_shift_the_next_ground_save() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut saves = Saves::new(Arc::new(open(&dir.path().join("world"))?))?;
        for now in [1000u32, 1900, 2000] {
            let n = i64::from(now);
            let amounts = [n, -n].into_iter().flat_map(i64::to_le_bytes).collect();
            saves.change(now, address(0), BAND, amounts);
            if now == 1900 {
                saves.flush_soon();
            }
            saves.tick(now);
            saves.await_publication()?;
        }
        assert_eq!(saves.drain()?.version, 3);
        Ok(())
    }

    #[test]
    fn one_hour_without_an_ack_has_bounded_dirty_values() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("store");
        let (store, probe) = crate::dig::instrumented(&path, Duration::ZERO)?;
        let mut saves = Saves::new(Arc::new(store))?;
        saves.budget = 65536;
        // Hold the previous snapshot inside a real sync until the whole hour
        // has run. Any wait on the disk in tick would time out the gate.
        let (entered, wait) = mpsc::channel();
        let (resume, gate) = mpsc::channel();
        *probe.gate.lock().expect("sync gate") = Some((entered, gate));
        probe.arm();
        for player in 0..8 {
            for slot in 0..16 {
                saves.change(0, address(player * 128 + slot), BAND, vec![0; 512]);
            }
        }
        saves.submit(0);
        wait.recv_timeout(Duration::from_secs(10))?;
        for second in 0..3600 {
            assert!(!saves.writer_ready());
            for player in 0..8 {
                let cube = player * 128 + second % 16;
                let mut data = vec![0; 512];
                let n = i64::from(second);
                data[..8].copy_from_slice(&n.to_le_bytes());
                data[8..16].copy_from_slice(&(-n).to_le_bytes());
                saves.change(second * 1000, address(cube), BAND, data);
            }
            saves.remember(saves.durable, 512);
            assert_eq!(saves.tick(second * 1000), second * 1000);
        }
        assert_eq!(saves.pending.bytes(), 65536);
        assert_eq!(saves.bytes(), 131072);
        assert_eq!(saves.history_bytes, 0);
        assert_eq!(saves.durable.version, 0);
        resume.send(())?;
        let head = saves.drain()?;
        assert_eq!(head.version, 2);
        let store = open(&path)?;
        assert_eq!(store.head()?, head);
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
        let mut saves = Saves::new(store.clone())?;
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

    #[test]
    fn a_sync_error_keeps_the_latest_band_and_fails_shutdown() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (disk, probe) = crate::dig::instrumented(&dir.path().join("file"), Duration::ZERO)?;
        let mut saves = Saves::new(Arc::new(disk))?;
        probe.arm();
        probe.fail.store(true, std::sync::atomic::Ordering::SeqCst);
        saves.change(10, address(0), BAND, vec![0; 16]);
        saves.tick(1000);
        let bytes = [2_i64, -2].map(i64::to_le_bytes).as_flattened().to_vec();
        saves.change(1050, address(0), BAND, bytes.clone());
        let ack = saves.done.recv_timeout(Duration::from_secs(10))?;
        saves.complete(ack);
        assert!(saves.failure.is_some());
        assert_eq!(saves.tick(6500), 6490);
        assert_eq!(saves.pending.bands[&(address(0), 2, 1)], bytes);
        assert_eq!(saves.durable.version, 0);
        assert!(probe.finish() > 0);
        assert!(saves.drain().is_err());
        Ok(())
    }
}
