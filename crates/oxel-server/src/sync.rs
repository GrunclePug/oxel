//! Delay the storage backend's actual sync calls. Keep file creation,
//! initialisation and reopening outside the timed interval.
use redb::{BackendError, StorageBackend, backends::FileBackend};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
};
use std::time::Duration;

#[cfg(test)]
type Gate = (std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>);

#[derive(Debug, Default)]
pub struct Probe {
    armed: AtomicBool,
    count: AtomicUsize,
    pub fail: AtomicBool,
    #[cfg(test)]
    pub gate: std::sync::Mutex<Option<Gate>>,
}

impl Probe {
    pub fn arm(&self) {
        self.armed.store(true, SeqCst);
    }
    pub fn finish(&self) -> usize {
        self.armed.store(false, SeqCst);
        self.count.load(SeqCst)
    }
}

#[derive(Debug)]
pub struct Slow {
    pub file: FileBackend,
    pub delay: Duration,
    pub probe: Arc<Probe>,
}

impl StorageBackend for Slow {
    fn len(&self) -> Result<u64, BackendError> {
        self.file.len()
    }
    fn read(&self, offset: u64, out: &mut [u8]) -> Result<(), BackendError> {
        self.file.read(offset, out)
    }
    fn set_len(&self, len: u64) -> Result<(), BackendError> {
        self.file.set_len(len)
    }
    fn write(&self, offset: u64, data: &[u8]) -> Result<(), BackendError> {
        self.file.write(offset, data)
    }
    fn sync_data(&self) -> Result<(), BackendError> {
        if self.probe.armed.load(SeqCst) {
            self.probe.count.fetch_add(1, SeqCst);
            #[cfg(test)]
            if let Some((entered, resume)) = self.probe.gate.lock().expect("sync gate").take() {
                let _ = entered.send(());
                resume
                    .recv_timeout(Duration::from_secs(10))
                    .map_err(std::io::Error::other)?;
            }
            if self.probe.fail.swap(false, SeqCst) {
                return Err(std::io::Error::other("injected sync error").into());
            }
            if !self.delay.is_zero() {
                std::thread::sleep(self.delay);
            }
        }
        self.file.sync_data()
    }
}
