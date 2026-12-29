//! A read-only open cannot rebuild an allocator after an interrupted write.
//! Let redb run its recovery against a private overlay until the identity can
//! be checked. Only the subsequent, matching open may repair the actual file.
use super::*;
use std::sync::Mutex;

#[derive(Debug)]
pub(super) struct Preview {
    stop: Arc<AtomicBool>,
    source: FileBackend,
    changes: Mutex<Changes>,
    #[cfg(test)]
    reads: Arc<AtomicU64>,
}

#[derive(Debug)]
struct Changes {
    original: u64,
    len: u64,
    writes: Vec<(u64, Vec<u8>)>,
}

impl Preview {
    pub(super) fn new(file: &File, stop: &Arc<AtomicBool>) -> io::Result<Self> {
        #[cfg(test)]
        {
            Self::counting(file, stop, Arc::default())
        }
        #[cfg(not(test))]
        {
            let source = exclusive(file.try_clone()?)?;
            let len = source.len()?;
            let changes = Mutex::new(Changes {
                original: len,
                len,
                writes: Vec::new(),
            });
            Ok(Self {
                source,
                changes,
                stop: stop.clone(),
            })
        }
    }

    #[cfg(test)]
    pub(super) fn counting(
        file: &File,
        stop: &Arc<AtomicBool>,
        reads: Arc<AtomicU64>,
    ) -> io::Result<Self> {
        let source = exclusive(file.try_clone()?)?;
        let len = source.len()?;
        let changes = Mutex::new(Changes {
            original: len,
            len,
            writes: Vec::new(),
        });
        Ok(Self {
            source,
            changes,
            stop: stop.clone(),
            reads,
        })
    }
}

impl StorageBackend for Preview {
    fn len(&self) -> Result<u64, BackendError> {
        Ok(self.changes.lock().expect("recovery").len)
    }
    fn set_len(&self, n: u64) -> Result<(), BackendError> {
        let mut view = self.changes.lock().expect("recovery");
        if n < view.len {
            view.original = view.original.min(n);
            for (off, data) in &mut view.writes {
                if *off + data.len() as u64 > n {
                    data.truncate(n.saturating_sub(*off) as usize);
                }
            }
        }
        view.len = n;
        Ok(())
    }
    fn read(&self, at: u64, out: &mut [u8]) -> Result<(), BackendError> {
        if self.stop.load(Relaxed) {
            // A backend error must unwind the verifier rather than retry.
            return Err(io::Error::other("slot verification cancelled").into());
        }
        let view = self.changes.lock().expect("recovery");
        let end = at
            .checked_add(out.len() as u64)
            .filter(|end| *end <= view.len)
            .ok_or(io::Error::from(io::ErrorKind::UnexpectedEof))?;
        let n = end.min(view.original).saturating_sub(at) as usize;
        if n > 0 {
            self.source.read(at, &mut out[..n])?;
            #[cfg(test)]
            self.reads.fetch_add(n as u64, Relaxed);
        }
        out[n..].fill(0);
        for (off, data) in &view.writes {
            let lo = at.max(*off);
            let hi = end.min(*off + data.len() as u64);
            if lo < hi {
                out[(lo - at) as usize..(hi - at) as usize]
                    .copy_from_slice(&data[(lo - off) as usize..(hi - off) as usize]);
            }
        }
        Ok(())
    }
    fn write(&self, at: u64, data: &[u8]) -> Result<(), BackendError> {
        let mut view = self.changes.lock().expect("recovery");
        if at
            .checked_add(data.len() as u64)
            .is_none_or(|end| end > view.len)
        {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
        }
        view.writes.push((at, data.to_vec()));
        Ok(())
    }
    fn sync_data(&self) -> Result<(), BackendError> {
        Ok(())
    }
}

pub(super) fn probe_on(preview: Preview, root: Digest, cache: usize) -> io::Result<bool> {
    let db = Database::builder()
        .set_cache_size(cache)
        .set_check_integrity_on_open(true)
        .create_with_backend(preview)
        .map_err(io::Error::other)?;
    matches(&db, root)
}

#[test]
fn closing_during_verification_stops_between_pages() -> io::Result<()> {
    let file = tempfile::tempfile()?;
    file.set_len(8192)?;
    let stop = Arc::default();
    let scan = Preview::new(&file, &stop)?;
    let mut page = [0; 4096];
    scan.read(0, &mut page)?;
    stop.store(true, Relaxed);
    assert!(scan.read(4096, &mut page).is_err());
    Ok(())
}
