//! A read-only open cannot rebuild an allocator after an interrupted write.
//! Let redb run its recovery against a private overlay until the identity can
//! be checked. Only the subsequent, matching open may repair the actual file.
use super::*;
use std::sync::Mutex;

#[derive(Debug)]
struct Preview {
    source: FileBackend,
    changes: Mutex<Changes>,
}

#[derive(Debug)]
struct Changes {
    original: u64,
    len: u64,
    writes: Vec<(u64, Vec<u8>)>,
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
        let view = self.changes.lock().expect("recovery");
        let end = at
            .checked_add(out.len() as u64)
            .filter(|end| *end <= view.len)
            .ok_or(io::Error::from(io::ErrorKind::UnexpectedEof))?;
        let n = end.min(view.original).saturating_sub(at) as usize;
        if n > 0 {
            self.source.read(at, &mut out[..n])?;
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

pub(super) fn probe(file: &File, root: Digest, cache: usize) -> io::Result<bool> {
    let source = exclusive(file.try_clone()?)?;
    let len = source.len()?;
    let changes = Mutex::new(Changes {
        original: len,
        len,
        writes: Vec::new(),
    });
    let db = Database::builder()
        .set_cache_size(cache)
        .set_check_integrity_on_open(true)
        .create_with_backend(Preview { source, changes })
        .map_err(io::Error::other)?;
    matches(&db, root)
}
