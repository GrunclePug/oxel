//! Only this module reads driver data. The player owns the settings folder,
//! including the private key beside the disposable pipeline-cache directory.
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, SystemTime},
};

use blake3::{Hash, Hasher};
use tempfile::NamedTempFile;
use wgpu::{Device, ErrorFilter, Features, PipelineCache, PipelineCacheDescriptor};

const BUDGET: u64 = 256 << 20;
const MAX_FILE: u64 = 32 << 20;
const EXPIRE: Duration = Duration::from_secs(30 * 24 * 3600);
const TAG: usize = blake3::OUT_LEN;

/// A cache for one device. Use only the player's private settings directory.
/// Never import a key or settings directory from an untrusted source.
pub struct PipelineCaches {
    disk: Disk,
    driver: Hash,
}

impl PipelineCaches {
    pub fn open(device: &Device, settings: &Path) -> Option<Self> {
        if !device.features().contains(Features::PIPELINE_CACHE) {
            return None;
        }
        let info = device.adapter_info();
        let adapter = wgpu::util::pipeline_cache_key(&info)?;
        Some(Self {
            driver: driver_key(&adapter, &info.driver, &info.driver_info),
            disk: Disk::open(settings).ok()?,
        })
    }

    /// Hash the final source once, after all imports and substitutions.
    pub fn shader(source: &str) -> [u8; 32] {
        blake3::hash(source.as_bytes()).into()
    }

    /// Each variant gets a separate cache so parallel compiles can publish
    /// independently. A warm hit usually needs no new file.
    pub fn build<T>(
        &self,
        device: &Device,
        shader: [u8; 32],
        variant: &str,
        make: impl FnOnce(Option<&PipelineCache>) -> T,
    ) -> T {
        let key = pipeline_key(self.driver, shader, variant);
        let data = self.disk.read(key);
        // A cache error must not reach the enclosing shader validation scope.
        let memory = device.push_error_scope(ErrorFilter::OutOfMemory);
        let internal = device.push_error_scope(ErrorFilter::Internal);
        let validation = device.push_error_scope(ErrorFilter::Validation);
        #[expect(
            unsafe_code,
            reason = "wgpu requires provenance for persisted driver data"
        )]
        // SAFETY: The sole writer below takes bytes directly from get_data.
        // Disk::read authenticates the entire payload and its key with a
        // per-installation secret in the trusted settings folder. wgpu checks
        // its own ABI, adapter and driver header and can fall back to empty.
        let cache = unsafe {
            device.create_pipeline_cache(&PipelineCacheDescriptor {
                label: Some("Oxel pipeline"),
                data: data.as_deref(),
                fallback: true,
            })
        };
        let errors = [validation, internal, memory].map(|s| pollster::block_on(s.pop()));
        if errors.iter().any(Option::is_some) {
            if data.is_some() {
                self.disk.remove(key);
            }
            return make(None);
        }
        let result = make(Some(&cache));
        if let Some(bytes) = cache.get_data()
            && data.as_deref() != Some(&bytes)
        {
            let _ = self.disk.write(key, &bytes);
        }
        result
    }
}

fn driver_key(adapter: &str, name: &str, version: &str) -> Hash {
    // Independent of the game build. wgpu versions its own opaque format.
    blake3::hash(format!("oxel-pipelines-v1/{adapter:?}/{name:?}/{version:?}").as_bytes())
}

fn pipeline_key(driver: Hash, shader: [u8; 32], variant: &str) -> Hash {
    Hasher::new()
        .update(driver.as_bytes())
        .update(&shader)
        .update(variant.as_bytes())
        .finalize()
}

struct Disk {
    dir: PathBuf,
    secret: [u8; 32],
    // Serialise publication and eviction only. A second process goes uncached.
    _lock: File,
    used: Mutex<u64>,
}

impl Disk {
    fn open(settings: &Path) -> io::Result<Self> {
        let dir = settings.join("pipeline-cache");
        fs::create_dir_all(&dir)?;
        if !dir.symlink_metadata()?.is_dir() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let lock = File::options()
            .create(true)
            .append(true)
            .open(dir.join(".lock"))?;
        lock.try_lock()?;
        let path = settings.join("pipeline-cache.key");
        let mut secret = [0; 32];
        if path.try_exists()? {
            if path.symlink_metadata()?.file_type().is_symlink() {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let mut file = File::open(path)?;
            let meta = file.metadata()?;
            if !meta.is_file() || meta.len() != secret.len() as u64 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            #[cfg(unix)]
            if std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o077 != 0 {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            file.read_exact(&mut secret)?;
        } else {
            getrandom::fill(&mut secret).map_err(|_| io::ErrorKind::Other)?;
            let mut tmp = NamedTempFile::new_in(settings)?;
            tmp.write_all(&secret)?;
            tmp.persist_noclobber(path)?;
        }
        // No other writer has the lock, so any temporary files left here
        // came from an interrupted save.
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            if entry.file_name().as_encoded_bytes().starts_with(b".tmp")
                && entry.file_type()?.is_file()
            {
                fs::remove_file(entry.path())?;
            }
        }
        let used = prune(&dir, BUDGET)?;
        Ok(Self {
            dir,
            secret,
            _lock: lock,
            used: Mutex::new(used),
        })
    }

    fn path(&self, key: Hash) -> PathBuf {
        self.dir.join(format!("{key}.bin"))
    }

    fn tag(&self, key: Hash, data: &[u8]) -> Hash {
        Hasher::new_keyed(&self.secret)
            .update(key.as_bytes())
            .update(data)
            .finalize()
    }

    fn read(&self, key: Hash) -> Option<Vec<u8>> {
        let path = self.path(key);
        if path.symlink_metadata().ok()?.file_type().is_symlink() {
            return None;
        }
        let mut file = File::options().read(true).write(true).open(path).ok()?;
        let meta = file.metadata().ok()?;
        if !usable(&meta) {
            return None;
        }
        let mut tag = [0; TAG];
        file.read_exact(&mut tag).ok()?;
        let mut data = vec![0; meta.len() as usize - TAG];
        file.read_exact(&mut data).ok()?;
        if file.read(&mut [0]).ok()? != 0 || self.tag(key, &data) != Hash::from(tag) {
            return None;
        }
        let _ = file.set_modified(now());
        Some(data)
    }

    fn remove(&self, key: Hash) {
        let _ = fs::remove_file(self.path(key));
    }

    fn write(&self, key: Hash, data: &[u8]) -> io::Result<()> {
        let size = data.len() as u64 + TAG as u64;
        if data.is_empty() || size > MAX_FILE {
            return Ok(());
        }
        let mut tmp = NamedTempFile::new_in(&self.dir)?;
        tmp.write_all(self.tag(key, data).as_bytes())?;
        tmp.write_all(data)?;
        let mut used = self.used.lock().map_err(|_| io::ErrorKind::Other)?;
        // Count replacements twice until the next sweep. Rescan only when
        // necessary, keeping a conservative upper bound between sweeps.
        if *used + size > BUDGET {
            *used = prune(&self.dir, BUDGET - size)?;
        }
        tmp.persist(self.path(key))?;
        *used += size;
        Ok(())
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "cache expiry across runs uses file time and never affects the simulation"
)]
fn now() -> SystemTime {
    SystemTime::now()
}

fn usable(meta: &fs::Metadata) -> bool {
    meta.is_file()
        && (TAG as u64 + 1..=MAX_FILE).contains(&meta.len())
        && meta
            .modified()
            .ok()
            .and_then(|t| now().duration_since(t).ok())
            .is_some_and(|age| age < EXPIRE)
}

fn prune(dir: &Path, budget: u64) -> io::Result<u64> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != "bin") {
            continue;
        }
        let meta = entry.metadata()?;
        if usable(&meta) {
            files.push((meta.modified()?, path, meta.len()));
        } else if !meta.is_dir() {
            fs::remove_file(path)?;
        }
    }
    files.sort_unstable();
    let mut used = 0;
    for (_, path, size) in files.into_iter().rev() {
        if used + size <= budget {
            used += size;
        } else {
            fs::remove_file(path)?;
        }
    }
    Ok(used)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_follow_the_driver_source_and_variant() {
        let key = |adapter, version, source, variant| {
            pipeline_key(
                driver_key(adapter, "driver", version),
                PipelineCaches::shader(source),
                variant,
            )
        };
        let original = key("a", "v1", "shader", "main");
        assert_eq!(original, key("a", "v1", "shader", "main"));
        assert_ne!(original, key("b", "v1", "shader", "main"));
        assert_ne!(original, key("a", "v2", "shader", "main"));
        assert_ne!(original, key("a", "v1", "changed", "main"));
        assert_ne!(original, key("a", "v1", "shader", "other"));
    }

    #[test]
    fn broken_or_substituted_bytes_never_reach_the_driver() -> io::Result<()> {
        let home = tempfile::tempdir()?;
        let disk = Disk::open(home.path())?;
        let a = blake3::hash(b"a");
        let b = blake3::hash(b"b");
        disk.write(a, b"original")?;
        let bytes = fs::read(disk.path(a))?;
        fs::write(disk.path(b), &bytes)?;
        assert_eq!(disk.read(b), None);
        for n in 0..bytes.len() {
            fs::write(disk.path(a), &bytes[..n])?;
            assert_eq!(disk.read(a), None);
            let mut changed = bytes.clone();
            changed[n] ^= 1;
            fs::write(disk.path(a), changed)?;
            assert_eq!(disk.read(a), None);
        }
        fs::write(disk.path(a), [bytes, vec![0]].concat())?;
        assert_eq!(disk.read(a), None);
        disk.write(a, b"replacement")?;
        assert!(Disk::open(home.path()).is_err());
        drop(disk);
        let disk = Disk::open(home.path())?;
        assert_eq!(disk.read(a).as_deref(), Some(b"replacement".as_slice()));
        let other = tempfile::tempdir()?;
        let other = Disk::open(other.path())?;
        fs::copy(disk.path(a), other.path(a))?;
        assert_eq!(other.read(a), None);
        Ok(())
    }

    #[test]
    fn an_interrupted_save_keeps_the_last_good_file() -> io::Result<()> {
        let home = tempfile::tempdir()?;
        let disk = Disk::open(home.path())?;
        let key = blake3::hash(b"shader");
        disk.write(key, b"good")?;
        let pending = disk.dir.join(".tmpABC123");
        fs::write(&pending, b"partial")?;
        drop(disk);
        let disk = Disk::open(home.path())?;
        assert_eq!(disk.read(key).as_deref(), Some(b"good".as_slice()));
        assert!(!pending.exists());
        drop(disk);
        fs::write(home.path().join("pipeline-cache.key"), b"broken")?;
        assert!(Disk::open(home.path()).is_err());
        Ok(())
    }

    #[test]
    fn discard_old_and_oversize_entries_and_keep_recent_hits() -> io::Result<()> {
        let home = tempfile::tempdir()?;
        let disk = Disk::open(home.path())?;
        let [old, big, cold, hit] = [1, 2, 3, 4].map(|i| blake3::hash(&[i]));
        for key in [old, big, cold, hit] {
            disk.write(key, &[7])?;
        }
        let now = now();
        let date = |key, age| File::open(disk.path(key))?.set_modified(now - age);
        date(old, EXPIRE + Duration::from_secs(3))?;
        date(cold, Duration::from_secs(100))?;
        date(hit, Duration::from_secs(200))?;
        File::options()
            .write(true)
            .open(disk.path(big))?
            .set_len(MAX_FILE + 1)?;
        assert_eq!(disk.read(old), None);
        assert_eq!(disk.read(big), None);
        assert_eq!(disk.read(hit), Some(vec![7]));
        let budget = TAG as u64 + 1;
        assert_eq!(prune(&disk.dir, budget)?, budget);
        for key in [old, big, cold] {
            assert!(!disk.path(key).exists());
        }
        assert_eq!(disk.read(hit), Some(vec![7]));
        Ok(())
    }
}
