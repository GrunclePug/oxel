//! What stays of a globe: 36 bytes a cell, in memory as on disk, so that a
//! planet that was read is the planet that was made, bit for bit. The disk only
//! saves time: where it fails, the planet is made again and lives in memory.
use crate::terrain::globe::*;
use crate::terrain::law;
use crate::terrain::noise::hash;
use crate::terrain::sphere::*;
use half::f16;
use rayon::prelude::*;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// Count up when any change makes another globe from the same seed, or another
/// file of the same globe.
const VERSION: u32 = 5;
const MAGIC: [u8; 8] = *b"terrain\n";

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Cell {
    z: f32,
    pool: f32,
    mean: f32,
    /// All but the seasonal swing, then catchment, water and rock in units that suit
    /// half floats.
    cause: [u16; CAUSES - 1],
    flow: [u16; 3],
    to: u8,
    /// Seasonal range in what used to be the high byte of the outlet.
    swing: u8,
}
// Eighths of a kelvin through 24 K, eighths of an octave beyond, so
// that a more eccentric orbit does not clip at the limit of Earth's seasons.
const SCALE: f32 = 8.;
const KNEE: f32 = 24.;
fn pack_swing(k: f32) -> u8 {
    let value = if k <= KNEE {
        k
    } else {
        KNEE + (k / KNEE).log2()
    };
    (value * SCALE).round() as u8
}
fn unpack_swing(code: u8) -> f32 {
    let value = f32::from(code) / SCALE;
    if value <= KNEE {
        value
    } else {
        KNEE * (value - KNEE).exp2()
    }
}
const UNITS: [f32; 3] = [1e9, 1e9, 1e6];

/// What is being done for a globe, in the order in which it is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Step {
    /// Nobody has asked for it yet.
    Idle,
    Reading,
    /// Another game on this machine makes the same one.
    Waiting,
    Plates,
    Climate,
    Rivers,
    Saving,
    Done,
}
impl Step {
    const ALL: [Self; 8] = [
        Self::Idle,
        Self::Reading,
        Self::Waiting,
        Self::Plates,
        Self::Climate,
        Self::Rivers,
        Self::Saving,
        Self::Done,
    ];
    /// For a player who waits.
    pub fn words(self) -> &'static str {
        match self {
            Self::Idle => "Looking for the planet",
            Self::Reading => "Reading the planet",
            Self::Waiting => "Another game is making the planet",
            Self::Plates => "Moving the plates",
            Self::Climate => "Letting it rain",
            Self::Rivers => "Leading the rivers to the sea",
            Self::Saving => "Keeping the planet for the next time",
            Self::Done => "The planet is there",
        }
    }
}
/// How far the work on a globe is. Others may look at it at any time.
#[derive(Default)]
pub struct Progress(AtomicU32);
impl Progress {
    /// Bits of the share, beside which the step fits into one number, so that both
    /// always belong together.
    const BITS: u32 = 24;
    pub const fn new() -> Self {
        Self(AtomicU32::new(0))
    }
    /// The step, and the share of all work that is done, from 0 to 1.
    pub fn now(&self) -> (Step, f32) {
        let v = self.0.load(Relaxed);
        let whole = 1 << Self::BITS;
        let share = (v % whole) as f32 / (whole - 1) as f32;
        (Step::ALL[(v >> Self::BITS) as usize], share)
    }
    pub(crate) fn set(&self, step: Step, percent: f32) {
        let most = (1 << Self::BITS) - 1;
        let share = (f64::from(percent) / 100. * f64::from(most)) as u32;
        self.0
            .store((step as u32) << Self::BITS | share.min(most), Relaxed);
    }
}

pub struct Globe {
    pub seed: u64,
    pub level: u8,
    pub sphere: Sphere,
    cells: Vec<Cell>,
}

impl From<Draft> for Globe {
    fn from(d: Draft) -> Self {
        let small = |v: f32| f16::from_f32(v).to_bits();
        let cells = d
            .cause
            .par_iter()
            .zip(&d.flow)
            .map(|(c, f)| Cell {
                z: f.z,
                pool: f.pool,
                mean: 0.,
                cause: std::array::from_fn(|i| small(c.array()[i])),
                flow: [f.area / UNITS[0], f.water / UNITS[1], f.load / UNITS[2]].map(small),
                to: f.to,
                swing: pack_swing(c.swing),
            })
            .collect();
        let mut g = Self {
            seed: d.seed,
            level: d.level,
            sphere: d.sphere,
            cells,
        };
        let mean: Vec<f32> = (0..g.len())
            .into_par_iter()
            .map(|k| g.land(k, &d.noise[k]))
            .collect();
        g.cells
            .par_iter_mut()
            .zip(mean)
            .for_each(|(c, z)| c.mean = z);
        g
    }
}

impl Globe {
    /// Takes seconds. [`Self::open`] does it once.
    pub fn new(seed: u64, level: u8) -> Self {
        Draft::new(seed, level).into()
    }
    #[expect(clippy::len_without_is_empty, reason = "a globe always has cells")]
    pub fn len(&self) -> usize {
        self.cells.len()
    }
    pub fn cause(&self, k: usize) -> Cause {
        let cell = &self.cells[k];
        let mut a = [0.; CAUSES];
        a[..CAUSES - 1].copy_from_slice(&cell.cause.map(|v| f16::from_bits(v).to_f32()));
        a[CAUSES - 1] = unpack_swing(cell.swing);
        Cause::from(a)
    }
    pub fn flow(&self, k: usize) -> Flow {
        let c = &self.cells[k];
        let [area, water, load] =
            std::array::from_fn(|i| f16::from_bits(c.flow[i]).to_f32() * UNITS[i]);
        Flow {
            z: c.z,
            pool: c.pool,
            area,
            water,
            load,
            to: c.to,
            ..Flow::default()
        }
    }
    /// Mean height of a cell: the bed of its river and the land above it.
    pub fn mean(&self, k: usize) -> f32 {
        self.cells[k].mean
    }
    fn land(&self, k: usize, noise: &[f32; law::SLOW - CAUSES]) -> f32 {
        let f = self.flow(k);
        if f.to == DEEP {
            return f.z;
        }
        let p = self.sphere.centre(id_of(self.level, k));
        let h = pitch(self.level);
        let g = law::ground(self.seed, p, &law::with(&self.cause(k), noise), 0., h);
        f.z + law::rise(&g, &f, h)
    }
    /// Causes at fractional cell coordinates of a face.
    pub fn sample(&self, p: (u8, f64, f64)) -> Cause {
        Cause::from(blend(&self.sphere, self.level, p, |k| {
            self.cause(k).array()
        }))
    }

    /// The globe of a seed out of a folder, made and put there the first time.
    pub fn open(seed: u64, level: u8, folder: &Path) -> io::Result<Self> {
        Self::open_and_tell(seed, level, folder, &Progress::new())
    }
    /// The same for somebody who shows how far it is. Nothing that is wrong with
    /// the folder is an error: then the globe is made and stays in memory.
    pub fn open_and_tell(
        seed: u64,
        level: u8,
        folder: &Path,
        progress: &Progress,
    ) -> io::Result<Self> {
        Ok(Self::find(seed, level, folder, progress, || {
            Draft::tell(seed, level, progress).into()
        }))
    }
    /// The globe that lies whole in the folder. This never makes one.
    pub fn kept(seed: u64, level: u8, folder: &Path) -> Option<Self> {
        Self::read(&folder.join(name(seed, level)), seed, level).ok()
    }
    /// The globe in the folder, or the one that `make` makes.
    fn find(
        seed: u64,
        level: u8,
        folder: &Path,
        progress: &Progress,
        make: impl FnOnce() -> Self,
    ) -> Self {
        progress.set(Step::Reading, 0.);
        let file = folder.join(name(seed, level));
        let read = || Self::kept(seed, level, folder);
        let globe = read().unwrap_or_else(|| {
            // Two games at once make it once: the second waits here and reads it.
            // The system opens the lock when a game ends, however it ends.
            let lock = fs::create_dir_all(folder)
                .and_then(|()| {
                    // Windows lets nobody shorten a file that another one has locked.
                    let mut open = File::options();
                    open.create(true).write(true).truncate(false);
                    open.open(file.with_extension("lock"))
                })
                .and_then(|lock| {
                    if lock.try_lock().is_err() {
                        progress.set(Step::Waiting, 0.);
                        lock.lock()?;
                    }
                    Ok(lock)
                });
            if lock.is_ok()
                && let Some(g) = read()
            {
                return g;
            }
            let g = make();
            progress.set(Step::Saving, SAVING as f32);
            if let Err(e) = lock.and_then(|_lock| g.keep(&file)) {
                eprintln!("The planet cannot be kept for the next start: {e}");
            }
            g
        });
        progress.set(Step::Done, 100.);
        globe
    }
    /// Puts it into a file. Whoever looks meanwhile finds the whole file or none.
    /// Only who has the lock may call it, so that one name for the part is enough.
    fn keep(&self, file: &Path) -> io::Result<()> {
        let part = file.with_extension("part");
        self.write(&part)
            .and_then(|()| fs::rename(&part, file))
            .inspect_err(|_| {
                let _ = fs::remove_file(&part);
            })
    }
    fn write(&self, file: &Path) -> io::Result<()> {
        let cells: &[u8] = bytemuck::cast_slice(&self.cells);
        let mut f = File::create(file)?;
        f.write_all(&MAGIC)?;
        f.write_all(&VERSION.to_le_bytes())?;
        f.write_all(&(self.level as u32).to_le_bytes())?;
        f.write_all(&self.seed.to_le_bytes())?;
        let axes = self.sphere.axes();
        f.write_all(bytemuck::cast_slice(&axes))?;
        // The sum finds what a full disk or a loss of power left behind, so
        // nobody has to wait until the disk has it all.
        f.write_all(&sum(&axes, cells).to_le_bytes())?;
        f.write_all(cells)
    }
    fn read(file: &Path, seed: u64, level: u8) -> io::Result<Self> {
        let wrong = || io::Error::new(io::ErrorKind::InvalidData, "not a globe of this version");
        let mut f = File::open(file)?;
        // A broken file asks for no memory.
        let (cells, axes) = (count(level) * size_of::<Cell>(), size_of::<[[f64; 3]; 3]>());
        let mut head = [0u8; 24];
        if f.metadata()?.len() != (head.len() + axes + 8 + cells) as u64 {
            return Err(wrong());
        }
        f.read_exact(&mut head)?;
        let mut want = MAGIC.to_vec();
        want.extend(VERSION.to_le_bytes());
        want.extend((level as u32).to_le_bytes());
        want.extend(seed.to_le_bytes());
        if head[..] != want {
            return Err(wrong());
        }
        let mut axes = [[0f64; 3]; 3];
        f.read_exact(bytemuck::cast_slice_mut(&mut axes))?;
        let mut known = [0u8; 8];
        f.read_exact(&mut known)?;
        let mut cells = vec![bytemuck::Zeroable::zeroed(); count(level)];
        let bytes = bytemuck::cast_slice_mut::<Cell, u8>(&mut cells);
        f.read_exact(bytes)?;
        if sum(&axes, bytes) != u64::from_le_bytes(known) {
            return Err(wrong());
        }
        Ok(Self {
            seed,
            level,
            sphere: Sphere::new(axes),
            cells,
        })
    }
}
/// Percent of the work that are done when only the file is missing. Measured.
const SAVING: u32 = 97;

/// One number for all that a file holds, the same however many threads add it up.
fn sum(axes: &[[f64; 3]; 3], cells: &[u8]) -> u64 {
    let turn = axes.iter().flatten().fold(0, |h, v| hash(h, v.to_bits()));
    cells
        .par_chunks(1 << 20)
        .map(|part| {
            part.chunks(8).fold(0, |h, v| {
                let mut word = [0; 8];
                word[..v.len()].copy_from_slice(v);
                hash(h, u64::from_le_bytes(word))
            })
        })
        .collect::<Vec<_>>()
        .into_iter()
        .fold(turn, hash)
}

fn name(seed: u64, level: u8) -> String {
    format!("globe-{seed}-{level}-{VERSION}.bin")
}
/// Where this machine keeps what can be made again.
pub fn folder() -> PathBuf {
    let var = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    var("XDG_CACHE_HOME")
        .or_else(|| var("LOCALAPPDATA"))
        .or_else(|| {
            var("HOME").map(|h| {
                h.join(if cfg!(target_os = "macos") {
                    "Library/Caches"
                } else {
                    ".cache"
                })
            })
        })
        .unwrap_or_else(std::env::temp_dir)
        .join("oxel/planets")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::thread;
    use std::time::Duration;

    const SEED: u64 = 5;
    const LEVEL: u8 = 4;
    /// Something to keep, without the work for a planet.
    fn small() -> Globe {
        let cells = (0..count(LEVEL))
            .map(|k| Cell {
                z: k as f32,
                pool: 0.,
                mean: 0.,
                cause: [k as u16; CAUSES - 1],
                swing: 80,
                flow: [0; 3],
                to: 1,
            })
            .collect();
        Globe {
            seed: SEED,
            level: LEVEL,
            sphere: Sphere::new([[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]]),
            cells,
        }
    }
    /// A folder of its own for a test, gone at the end.
    struct Folder(PathBuf);
    impl Folder {
        fn new(test: &str) -> Self {
            let at = std::env::temp_dir().join(format!("oxel-{test}-{}", std::process::id()));
            fs::create_dir_all(&at).unwrap();
            Self(at)
        }
        fn file(&self) -> PathBuf {
            self.0.join(name(SEED, LEVEL))
        }
        /// Opens the globe, and says whether it had to be made.
        fn open(&self) -> bool {
            let mut made = false;
            let progress = Progress::new();
            let g = Globe::find(SEED, LEVEL, &self.0, &progress, || {
                made = true;
                small()
            });
            assert!(
                bytemuck::cast_slice::<_, u8>(&g.cells)
                    == bytemuck::cast_slice::<_, u8>(&small().cells)
            );
            assert_eq!(progress.now(), (Step::Done, 1.));
            made
        }
        fn has_parts(&self) -> bool {
            let mut all = fs::read_dir(&self.0).unwrap();
            all.any(|f| f.unwrap().path().extension().is_some_and(|e| e == "part"))
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_year_fits_in_the_unused_byte() {
        assert_eq!(size_of::<Cell>(), 36);
        for k in [0., 0.2, 7.42, 23.99, 24., 38., 107., 333.] {
            assert!((unpack_swing(pack_swing(k)) - k).abs() <= 0.0625_f32.max(k * 0.05));
        }
    }

    #[test]
    fn a_broken_file_is_made_again() {
        let folder = Folder::new("broken");
        assert!(folder.open() && !folder.open());
        let good = fs::read(folder.file()).unwrap();
        let mut wrong = good.clone();
        wrong[good.len() / 2] ^= 1;
        let mut version = good.clone();
        version[8] ^= 1;
        let mut turned = good.clone();
        turned[30] ^= 1;
        let half = good[..good.len() / 2].to_vec();
        // As long as it should be, but the end never reached the disk.
        let mut holes = half.clone();
        holes.resize(good.len(), 0);
        for broken in [
            wrong,
            version,
            turned,
            half,
            holes,
            vec![],
            [&good[..], &[0]].concat(),
        ] {
            fs::write(folder.file(), broken).unwrap();
            assert!(Globe::kept(SEED, LEVEL, &folder.0).is_none());
            assert!(folder.open(), "a broken file was taken for a planet");
            assert!(!folder.open() && fs::read(folder.file()).unwrap() == good);
        }
        // What a game left that ended while it wrote.
        fs::remove_file(folder.file()).unwrap();
        fs::write(folder.file().with_extension("part"), &good[..99]).unwrap();
        assert!(folder.open() && !folder.has_parts());
    }

    #[test]
    fn a_folder_that_takes_nothing_does_not_end_the_game() {
        let folder = Folder::new("closed");
        // Something else has the name of the globe.
        fs::create_dir(folder.file()).unwrap();
        assert!(folder.open() && folder.open() && !folder.has_parts());
        // Something else has the name of the part, as on a disk that takes no file.
        fs::remove_dir(folder.file()).unwrap();
        fs::create_dir(folder.file().with_extension("part")).unwrap();
        assert!(folder.open() && !folder.file().exists());
        // The folder is no folder.
        let file = folder.0.join("file");
        fs::write(&file, "").unwrap();
        assert!(Folder(file).open());
    }

    #[test]
    fn games_at_once_make_it_once() {
        let folder = Folder::new("twice");
        let made = AtomicUsize::new(0);
        thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    let g = Globe::find(SEED, LEVEL, &folder.0, &Progress::new(), || {
                        made.fetch_add(1, Relaxed);
                        thread::sleep(Duration::from_millis(50));
                        small()
                    });
                    assert_eq!(g.len(), count(LEVEL));
                });
            }
        });
        assert_eq!(made.load(Relaxed), 1);
    }

    #[test]
    fn progress_keeps_the_step_and_its_share_together() {
        let progress = Progress::new();
        assert_eq!(progress.now(), (Step::Idle, 0.));
        for (step, percent) in [
            (Step::Climate, 30.),
            (Step::Rivers, 99.9),
            (Step::Done, 100.),
        ] {
            progress.set(step, percent);
            let (now, share) = progress.now();
            assert!(
                now == step && (share - percent / 100.).abs() < 1e-5,
                "{now:?} {share}"
            );
        }
    }
}
