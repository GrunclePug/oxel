//! What stays of a globe: 36 bytes a cell, in memory as on disk, so that a
//! planet that was read is the planet that was made, bit for bit.
use crate::globe::*;
use crate::law;
use crate::sphere::*;
use half::f16;
use rayon::prelude::*;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// Count up when any change makes another globe from the same seed.
const VERSION: u32 = 3;
const MAGIC: [u8; 8] = *b"terrain\n";

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Cell {
    z: f32,
    pool: f32,
    mean: f32,
    /// The eight causes, then catchment, water and rock in units that suit
    /// half floats.
    cause: [u16; CAUSES],
    flow: [u16; 3],
    to: u16,
}
const UNITS: [f32; 3] = [1e9, 1e9, 1e6];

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
                cause: c.array().map(small),
                flow: [f.area / UNITS[0], f.water / UNITS[1], f.load / UNITS[2]].map(small),
                to: f.to as u16,
            })
            .collect();
        let mut g = Self {
            seed: d.seed,
            level: d.level,
            sphere: d.sphere,
            cells,
        };
        let mean: Vec<f32> = (0..g.len()).into_par_iter().map(|k| g.land(k)).collect();
        g.cells
            .par_iter_mut()
            .zip(mean)
            .for_each(|(c, z)| c.mean = z);
        g
    }
}

impl Globe {
    /// Takes minutes. [`Self::open`] does it once.
    pub fn new(seed: u64, level: u8) -> Self {
        Draft::new(seed, level).into()
    }
    #[expect(clippy::len_without_is_empty, reason = "a globe always has cells")]
    pub fn len(&self) -> usize {
        self.cells.len()
    }
    pub fn cause(&self, k: usize) -> Cause {
        Cause::from(self.cells[k].cause.map(|v| f16::from_bits(v).to_f32()))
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
            to: c.to as u8,
            ..Flow::default()
        }
    }
    /// Mean height of a cell: the bed of its river and the land above it.
    pub fn mean(&self, k: usize) -> f32 {
        self.cells[k].mean
    }
    fn land(&self, k: usize) -> f32 {
        let f = self.flow(k);
        if f.to == DEEP {
            return f.z;
        }
        let p = self.sphere.centre(id_of(self.level, k));
        let h = pitch(self.level);
        let g = law::ground(
            self.seed,
            p,
            &law::slow(self.seed, p, &self.cause(k), 0.),
            0.,
            h,
        );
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
        let file = folder.join(name(seed, level));
        match Self::read(&file) {
            Ok(g) if (g.seed, g.level) == (seed, level) => return Ok(g),
            Err(e)
                if e.kind() != io::ErrorKind::NotFound
                    && e.kind() != io::ErrorKind::InvalidData
                    && e.kind() != io::ErrorKind::UnexpectedEof =>
            {
                return Err(e);
            }
            _ => {}
        }
        let g = Self::new(seed, level);
        std::fs::create_dir_all(folder)?;
        // Whoever looks meanwhile finds the whole file or none.
        let part = file.with_extension(format!("{}.part", std::process::id()));
        g.write(&part)?;
        std::fs::rename(&part, &file)?;
        Ok(g)
    }
    fn write(&self, file: &Path) -> io::Result<()> {
        let mut f = std::fs::File::create(file)?;
        f.write_all(&MAGIC)?;
        f.write_all(&VERSION.to_le_bytes())?;
        f.write_all(&(self.level as u32).to_le_bytes())?;
        f.write_all(&self.seed.to_le_bytes())?;
        f.write_all(bytemuck::cast_slice(&self.sphere.axes()))?;
        f.write_all(bytemuck::cast_slice(&self.cells))?;
        f.sync_all()
    }
    fn read(file: &Path) -> io::Result<Self> {
        let wrong = || io::Error::new(io::ErrorKind::InvalidData, "not a globe of this version");
        let mut f = std::fs::File::open(file)?;
        let mut head = [0u8; 24];
        f.read_exact(&mut head)?;
        let word = |at: usize| {
            u32::from_le_bytes(head[at..at + 4].try_into().expect("a slice of four bytes"))
        };
        let level = word(12);
        if head[..8] != MAGIC || word(8) != VERSION || level > 12 {
            return Err(wrong());
        }
        let mut axes = [[0f64; 3]; 3];
        f.read_exact(bytemuck::cast_slice_mut(&mut axes))?;
        let mut cells = vec![bytemuck::Zeroable::zeroed(); count(level as u8)];
        f.read_exact(bytemuck::cast_slice_mut::<Cell, u8>(&mut cells))?;
        if f.read(&mut [0])? != 0 {
            return Err(wrong());
        }
        Ok(Self {
            seed: u64::from_le_bytes(
                head[16..]
                    .try_into()
                    .expect("the last eight bytes of the head"),
            ),
            level: level as u8,
            sphere: Sphere::new(axes),
            cells,
        })
    }
}

fn name(seed: u64, level: u8) -> String {
    format!("globe-{seed}-{level}-{VERSION}.bin")
}
/// Whether somebody made the globe of a seed before, so that it opens in a moment.
pub fn ready(seed: u64, level: u8) -> bool {
    folder().join(name(seed, level)).is_file()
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
