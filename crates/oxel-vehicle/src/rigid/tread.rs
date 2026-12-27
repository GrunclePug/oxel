//! Wheel material coordinates stay attached to the rubber. +X is along
//! the axle. Increasing angle about +X carries the bottom towards -Z.
mod stock;
use super::dynamics::Distribution;
use super::*;
use crate::build::Tyre;
use std::f64::consts::TAU;

const AROUND: usize = 448;
const ACROSS: usize = 32;
const N: usize = AROUND * ACROSS;
const RELIEF: &[u8; 2 * N] = include_bytes!("../../data/tyre/relief_um.bin");

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Default, Debug, PartialEq)]
pub struct TreadCell {
    /// Measured lug height above the carcass on the reference wheel.
    pub relief_m: f32,
    /// Unfilled space below this tyre's effective block crest.
    pub recess_m: f32,
    /// Carried volume per unwrapped bin area, including the recess.
    pub depth_m: f32,
    /// Part of depth_m above the crest, including film on block tops.
    pub film_m: f32,
    /// Fraction of local capacity currently occupied.
    pub coverage: f32,
    /// Gravel, sand, dirt, mud in kg of dry solids.
    pub mineral_kg: [f64; 4],
    /// Mass-weighted intermediate gravel width at pickup, metres.
    pub gravel_d50_m: f32,
    pub snow_kg: f64,
    pub snow_density: f32,
    pub snow_temperature: f32,
    pub moisture: f32,
    /// Free liquid only. Bound moisture is not added a second time.
    pub water_kg: f64,
}

/// Row-major ring. Bin j * across + i has centre angle (j + 0.5) TAU /
/// around, and width coordinate ((i + 0.5) / across - 0.5) width. The
/// negative-X wheels already include the asset's X and Z reflection.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub struct Tread {
    pub around: usize,
    pub across: usize,
    /// Of the tyre that it runs around, m.
    pub radius: f64,
    pub width: f64,
    /// Zero on shared empty wheels. Changes on material edits or reset,
    /// never in response to motion, a read, or elapsed time.
    pub revision: u64,
    /// Last edit to each lug pair. Entry j covers angular rows
    /// 16*j..16*(j+1) and all 32 lateral bins in the physical frame.
    /// A loaded tyre rebind stamps the entire array in one event.
    pub sector_revision: [u64; stock::SECTORS],
    pub cells: Box<[TreadCell]>,
    kind: TyreKind,
    /// See [`Self::front`].
    front: f64,
    bulk: [f64; 4],
    pub(super) distribution: Distribution,
    sectors: [stock::Sector; stock::SECTORS],
}

impl Tread {
    /// Of a bin on the tyre of the pickup.
    pub const BIN_AREA_M2: f64 = TAU * RADIUS * WIDTH / (N as f64);
    /// Of one of its bins in m².
    pub fn bin_area(&self) -> f64 {
        TAU * self.radius * self.width / (N as f64)
    }
    pub(super) fn from_asset(tyre: TyreKind, mirror: bool, size: &Tyre) -> Self {
        let mut cells: Box<[_]> = RELIEF
            .as_chunks::<2>()
            .0
            .iter()
            .map(|v| TreadCell {
                relief_m: f32::from(u16::from_le_bytes(*v)) * 1e-6,
                ..Default::default()
            })
            .collect();
        if mirror {
            cells.reverse();
        }
        // Preserve the measured lug phasing and ordering. Only one GLB
        // pattern exists. Change its cut plane to reproduce the specified
        // void volume of each construction, including the shallow highway.
        let (h, fraction) = tyre.tread();
        let max = cells.iter().map(|c| c.relief_m as f64).fold(0., f64::max);
        let mut lo = 0.;
        let mut hi = 2.;
        for _ in 0..32 {
            let t = (lo + hi) / 2.;
            let void = cells
                .iter()
                .map(|c| (t - c.relief_m as f64 / max).clamp(0., 1.))
                .sum::<f64>();
            if void < fraction * N as f64 {
                lo = t;
            } else {
                hi = t;
            }
        }
        for c in &mut cells {
            c.recess_m = (h * (hi - c.relief_m as f64 / max).clamp(0., 1.)) as f32;
        }
        Self {
            front: front(&cells, size.radius),
            around: AROUND,
            across: ACROSS,
            radius: size.radius,
            width: size.width,
            revision: 0,
            sector_revision: [0; stock::SECTORS],
            kind: tyre,
            bulk: [0.; 4],
            distribution: Distribution::default(),
            sectors: Default::default(),
            cells,
        }
    }
}
/// All steps up from one row to the next over the area of the tread.
fn front(cells: &[TreadCell], radius: f64) -> f64 {
    let row = TAU * radius / AROUND as f64;
    let steps = (0..N).map(|k| {
        let next = &cells[(k + ACROSS) % N];
        f64::from(cells[k].recess_m - next.recess_m).max(0.)
    });
    steps.sum::<f64>() / (N as f64 * row)
}
impl Tread {
    /// What the clean lugs turn against water that runs around the tyre, in m² for
    /// each m² of tread.
    pub fn front(&self) -> f64 {
        self.front
    }
}
impl Vehicle {
    fn clean_tread(&self, wheel: usize) -> &Tread {
        self.moulds[wheel].clean(self.tyre, self.wheels[wheel].right())
    }
    /// Borrow a wheel without copying a texture into the pose stream.
    pub fn tread(&self, wheel: usize) -> &Tread {
        self.treads[wheel]
            .as_deref()
            .unwrap_or_else(|| self.clean_tread(wheel))
    }
}

impl Rolling {
    /// Integrate a loaded patch. Each callback gets (across +axle m,
    /// along +forward m, fraction of the resultant). The caller scatters
    /// each weight onto its own grid. Both first moments are zero because
    /// the point of application already includes the pressure centroid.
    /// Fourth argument is the projected rubber area in m² represented
    /// by this sample. It remains positive even under an unloaded groove.
    /// Scatter it with the same spatial basis as the normal impulse.
    ///
    /// A loaded wheel closes its grooves locally. Above-crest film is
    /// displaced on contact. Without a borrowed grid, integrate the
    /// mean filling fraction as a uniform diagnostic reference.
    pub fn footprint(
        &self,
        load: &Contact,
        cell: f64,
        tread: Option<&Tread>,
        mut sample: impl FnMut(f64, f64, f64, f64),
    ) {
        const LIMIT: usize = 12;
        let bins = |d: f64| (d * 2. / cell).ceil().clamp(1., LIMIT as f64) as usize;
        let (nx, nz) = (bins(load.width), bins(load.length));
        let n = nx * nz;
        let area = load.length * load.width / n as f64;
        let centre = |i: usize, count: usize| (i as f64 + 0.5) / count as f64 - 0.5;
        let Some(wheel) = load.wheel else {
            for j in 0..nz {
                for i in 0..nx {
                    sample(
                        load.width * centre(i, nx),
                        load.length * centre(j, nz),
                        1. / n as f64,
                        area,
                    )
                }
            }
            return;
        };
        let Tyre {
            radius,
            width,
            stiffness,
            ..
        } = self.size;
        let shelf;
        let grid = match tread {
            Some(tread) => tread,
            None => {
                shelf = Mould::of(&self.size);
                shelf.clean(self.tyre, wheel.is_multiple_of(2))
            }
        };
        // A compressed lug bears the full stress. A recessed part carries
        // load in proportion to the compression left after closing its gap.
        // Integrate the relief over each bin so a sparse terrain lattice
        // does not sample only the same small subset of lugs.
        let deflection = load.normal_load.max(0.) / stiffness;
        let unfilled = if tread.is_some() {
            1.
        } else {
            1. - self.coverage.clamp(0., 1.)
        };
        let remaining = |k: usize| {
            let cell = &grid.cells[k];
            (cell.recess_m as f64 - cell.depth_m as f64).max(0.)
        };
        let mut weights = [0.; LIMIT * LIMIT];
        let mut mx = 0.;
        let mut mz = 0.;
        let sx = (load.width / (nx as f64 * width / ACROSS as f64))
            .ceil()
            .clamp(1., 8.) as usize;
        let sz = (load.length / (nz as f64 * TAU * radius / AROUND as f64))
            .ceil()
            .clamp(1., 12.) as usize;
        // The axial sites repeat at every angular row. Resolve the two
        // flanking bins and their weights once, then traverse in row order.
        let mut sites = [(0usize, 0usize, 0.); LIMIT * 8];
        let sites = &mut sites[..nx * sx];
        for (k, site) in sites.iter_mut().enumerate() {
            let x = load.width * centre(k, nx * sx);
            let u = ((0.5 + (x + self.across) / width) * ACROSS as f64 - 0.5)
                .clamp(0., (ACROSS - 1) as f64);
            let i = u as usize;
            *site = (i, (i + 1).min(ACROSS - 1), u.fract());
        }
        // Two steps along the tread lie between the same rows or share one, so a row is
        // read once for both.
        let mut rows = [(usize::MAX, [0.; LIMIT * 8]); 2];
        let mut presses = [0.; LIMIT * 8];
        for j in 0..nz {
            for b in 0..sz {
                let along = load.length * centre(j * sz + b, nz * sz);
                let angle = self.patch_angle - (along / radius).clamp(-1., 1.).asin();
                let v = (angle * (AROUND as f64 / TAU) - 0.5).rem_euclid(AROUND as f64);
                let start = v as usize % AROUND;
                let next = (start + 1) % AROUND;
                let blend = v.fract();
                for (row, other) in [(start, next), (next, start)] {
                    if rows.iter().all(|r| r.0 != row) {
                        let held = &mut rows[usize::from(rows[0].0 == other)];
                        held.0 = row;
                        for (gap, &(l, r, t)) in held.1.iter_mut().zip(&*sites) {
                            let k = row * ACROSS;
                            *gap = remaining(k + l) * (1. - t) + remaining(k + r) * t;
                        }
                    }
                }
                let [first, second] =
                    if rows[0].0 == start { [0, 1] } else { [1, 0] }.map(|i: usize| &rows[i].1);
                for ((press, a), b) in presses.iter_mut().zip(first).zip(second) {
                    let gap = unfilled * (a * (1. - blend) + b * blend);
                    *press = (deflection - gap).max(0.);
                }
                for (i, presses) in presses[..nx * sx].chunks_exact(sx).enumerate() {
                    for press in presses {
                        weights[j * nx + i] += press;
                    }
                }
            }
        }
        // Project away first moments on the orthogonal, centred grid.
        // Add only the minimum uniform pressure to keep every weight
        // non-negative, then normalise. This also covers a fully open
        // groove during the first instant of a grazing contact.
        for (k, &w) in weights[..n].iter().enumerate() {
            mx += w * centre(k % nx, nx);
            mz += w * centre(k / nx, nz);
        }
        let variance = |m: usize| {
            if m > 1 {
                12. * (m * m) as f64 / (n * (m * m - 1)) as f64
            } else {
                0.
            }
        };
        mx *= variance(nx);
        mz *= variance(nz);
        let mut minimum = 0f64;
        for (k, w) in weights[..n].iter_mut().enumerate() {
            *w -= mx * centre(k % nx, nx) + mz * centre(k / nx, nz);
            minimum = minimum.min(*w);
        }
        let sum: f64 = weights[..n].iter().map(|w| w - minimum).sum();
        for (k, w) in weights[..n].iter().enumerate() {
            let fraction = if sum > 0. {
                (w - minimum) / sum
            } else {
                1. / n as f64
            };
            sample(
                load.width * centre(k % nx, nx),
                load.length * centre(k / nx, nz),
                fraction,
                area,
            );
        }
    }
}
