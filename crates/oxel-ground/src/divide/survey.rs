//! The physical surface uses overlapping USGS 3DEP surveys independent
//! of viewer and solver pitch. See data/README.md.
use super::lattice::{Point, mix, smooth};
use crate::CELL;

#[derive(Clone, Copy)]
struct Grid {
    at: usize,
    n: usize,
    dx: f64,
    dz: f64,
}

impl Grid {
    const fn next(self, n: usize, dx: f64, dz: f64) -> Grid {
        Grid {
            at: self.at + 3 * self.n * self.n,
            n,
            dx,
            dz,
        }
    }

    #[inline]
    fn read(self, x: f64, z: f64) -> Relief {
        let u = (x / self.dx) + (self.n / 2) as f64;
        let v = (z / self.dx) + (self.n / 2) as f64;
        let (i, j) = (u as usize, v as usize);
        let (s, t) = (u - i as f64, v - j as f64);
        debug_assert!(i > 0 && j > 0 && i + 2 < self.n && j + 2 < self.n);
        let idx = i + j * self.n;
        let slice = &DATA[self.at..self.at + 3 * self.n * self.n];
        let (ym, wet) = slice.split_at(2 * self.n * self.n);
        // Catmull-Rom interpolation has shared slopes at the surveyed
        // centres. Bilinear bed height would give the wheel a new slope
        // at every metre even on an otherwise smooth concave hillside.
        let mut y = [0.; 4];
        let mut ddx = [0.; 4];
        let mut cross = [0.; 4];
        for k in 0..4 {
            let a = 2 * (idx - self.n - 1 + k * self.n);
            let row = &ym[a..a + 8];
            let h = std::array::from_fn(|l| {
                i16::from_le_bytes([row[2 * l], row[2 * l + 1]]) as f64 * self.dz
            });
            (y[k], ddx[k]) = cubic(h, s);
            // Height above the chord between the two adjacent posts.
            cross[k] = mix(h[1] - 0.5 * (h[0] + h[2]), h[2] - 0.5 * (h[1] + h[3]), s);
        }
        let (elevation, slope_z) = cubic(y, t);
        let a = |q: usize| mix(wet[q] as f64, wet[q + 1] as f64, s);
        Relief {
            elevation,
            rib: (mix(cross[1], cross[2], t)
                + mix(y[1] - 0.5 * (y[0] + y[2]), y[2] - 0.5 * (y[1] + y[3]), t))
                / (0.1 * self.dx),
            slope: [cubic(ddx, t).0 / self.dx, slope_z / self.dx],
            convergence: mix(a(idx), a(idx + self.n), t) * (16. / 255.),
            near: self.near([x, z], [s, t], elevation, |k| {
                std::array::from_fn(|l| {
                    let a = 2 * (idx + k * self.n + l - self.n - 1);
                    i16::from_le_bytes([ym[a], ym[a + 1]]) as f64 * self.dz
                })
            }),
        }
    }
    /// How far the elevation one cell further along X and Z is from this one at most.
    fn near(
        self,
        [x, z]: [f64; 2],
        [s, t]: [f64; 2],
        here: f64,
        row: impl Fn(usize) -> [f64; 4],
    ) -> [f64; 2] {
        let step = CELL / self.dx;
        let rows: [[f64; 4]; 4] = std::array::from_fn(row);
        let inside = |t: f64| t >= step && t <= 1. - step;
        // Within one panel the four rows are at hand.
        let there = |s: f64, t: f64| cubic(rows.map(|r| cubic(r, s).0), t).0;
        let far = |a: f64, b: f64| (a - here).abs().max((b - here).abs());
        [
            if inside(s) {
                far(there(s - step, t), there(s + step, t))
            } else {
                far(self.height(x - CELL, z), self.height(x + CELL, z))
            },
            if inside(t) {
                far(there(s, t - step), there(s, t + step))
            } else {
                far(self.height(x, z - CELL), self.height(x, z + CELL))
            },
        ]
    }
    /// The elevation alone.
    fn height(self, x: f64, z: f64) -> f64 {
        let u = (x / self.dx) + (self.n / 2) as f64;
        let v = (z / self.dx) + (self.n / 2) as f64;
        let (i, j) = (u as usize, v as usize);
        let post = |a: usize| {
            let b = self.at + 2 * a;
            i16::from_le_bytes([DATA[b], DATA[b + 1]]) as f64 * self.dz
        };
        let rows = std::array::from_fn(|k| {
            let a = i - 1 + (j - 1 + k) * self.n;
            cubic(std::array::from_fn(|l| post(a + l)), u - i as f64).0
        });
        cubic(rows, v - j as f64).0
    }
}

const fn scales([a, b, c, d, e]: [f64; 5]) -> [Grid; 5] {
    let local = Grid {
        at: 0,
        n: 769,
        dx: 1.,
        dz: a,
    };
    let reach = local.next(641, 4., b);
    let basin = reach.next(513, 16., c);
    let region = basin.next(513, 64., d);
    let distant = region.next(513, 256., e);
    [local, reach, basin, region, distant]
}

const GRIDS: [Grid; 5] = scales([0.005, 0.0125, 0.05, 0.075, 0.125]);
const BYTES: usize = GRIDS[4].at + 3 * GRIDS[4].n * GRIDS[4].n;
const DATA: &[u8; BYTES] = include_bytes!("../../data/divide/relief.bin");
/// World location of the central survey post.
const CENTRE: [f64; 2] = [0., 16.2];

/// Elevations in the local metric datum, gradients dh/d(x,z).
/// Convergence is ln(contributing cells / max(0.01, gradient)).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Relief {
    pub elevation: f64,
    /// Relative height above the surrounding ground, positive on a ridge.
    pub rib: f64,
    pub slope: [f64; 2],
    pub convergence: f64,
    /// How far the elevation one cell further along X and along Z is from this one at
    /// most, to either side. Infinite where nothing sure is known.
    pub near: [f64; 2],
}

#[inline]
pub(crate) fn cubic([a, b, c, d]: [f64; 4], t: f64) -> (f64, f64) {
    let v = 0.5 * (c - a);
    let u = 0.5 * (d - b);
    let q = 3. * (c - b) - 2. * v - u;
    let r = 2. * (b - c) + u + v;
    (
        b + t * (v + t * (q + t * r)),
        v + t * (2. * q + t * (3. * r)),
    )
}

/// Beyond the surveyed district the same addressable geology continues
/// without wrapping the maps. A broad divide and its valley walls set the
/// local grade. Derivatives are in metres per metre at 18 m support.
fn unsurveyed(p: Point, seed: u32) -> Relief {
    let land = |p: Point| {
        let n = |l, k| p.noise(l, seed ^ k);
        let fold = 0.54 * n(17, 0x431) + 0.31 * n(15, 0x670a) + 0.15 * n(13, 0x7379);
        let rock = 0.42 * n(12, 0xf452) + 0.34 * n(10, 0xa476) + 0.24 * n(9, 0xb2a0);
        let escarpment = (fold + 0.025 * rock).abs();
        let height = 320.
            + 640. * n(18, 0x408)
            + 1380. * escarpment
            + 52. * n(12, 0xf452)
            + 21. * rock
            + 1.1 * n(7, 0x556);
        (
            height,
            3.5 + 4.1 * (1. - smooth(0., 0.19, escarpment)) - 1.6 * rock,
        )
    };
    let (elevation, convergence) = land(p);
    let mut rib = 0.;
    let slope = [[64_i128, 0], [0, 64]].map(|[x, z]| {
        let f = |s: i128| {
            land(Point {
                x: p.x + s * x,
                z: p.z + s * z,
                ..p
            })
            .0
        };
        let (a, b) = (f(1), f(-1));
        rib += elevation - 0.5 * (a + b);
        (a - b) / (128. * CELL)
    });
    Relief {
        elevation,
        rib,
        slope,
        convergence,
        near: [f64::INFINITY; 2],
    }
}

/// Fixed resolution rings overlap by 13% of their radius, leaving two
/// border posts for the interpolant. The normal includes the derivative
/// of the crossfade itself. Never cast a galaxy-scale address to f64.
fn sample(p: Point, x: f64, z: f64, seed: u32) -> Relief {
    let d2 = x * x + z * z;
    // Both neighbours of a cell just outside a ring lie outside it too, or nothing is sure.
    let mut sure = true;
    for (i, grid) in GRIDS.iter().enumerate() {
        let radius = (grid.n / 2) as f64 * grid.dx;
        let r1 = radius * 0.985;
        if d2 >= r1 * r1 {
            sure = d2 >= (r1 + CELL) * (r1 + CELL);
            continue;
        }
        let mut fine = grid.read(x, z);
        if !sure {
            fine.near = [f64::INFINITY; 2];
        }
        let r0 = radius * 0.855;
        if d2 <= r0 * r0 {
            if d2 > (r0 - CELL) * (r0 - CELL) {
                fine.near = [f64::INFINITY; 2];
            }
            return fine;
        }
        let coarse = GRIDS
            .get(i + 1)
            .map_or_else(|| unsurveyed(p, seed), |next| next.read(x, z));
        // How fast the weight of the smooth join changes, most of all half way.
        let turns = |t: f64| 6. * t * (1. - t);
        let turn = turns(0.5) * CELL / (r1 - r0) * (coarse.elevation - fine.elevation).abs();
        let dist = d2.sqrt();
        let t = (dist - r0) / (r1 - r0);
        let w = t * t * (3. - 2. * t);
        let k = turns(t) * (coarse.elevation - fine.elevation) / ((r1 - r0) * dist);
        return Relief {
            elevation: mix(fine.elevation, coarse.elevation, w),
            rib: mix(fine.rib, coarse.rib, w),
            slope: std::array::from_fn(|j| mix(fine.slope[j], coarse.slope[j], w) + k * [x, z][j]),
            convergence: mix(fine.convergence, coarse.convergence, w),
            near: std::array::from_fn(|j| fine.near[j].max(coarse.near[j]) + turn),
        };
    }
    unsurveyed(p, seed)
}

pub(crate) fn ground(c: [i128; 2], seed: u32) -> Relief {
    let p = Point::new(c[0], c[1], 0.5, 0.5);
    if c[0].unsigned_abs() > 500_000 || c[1].unsigned_abs() > 500_000 {
        return unsurveyed(p, seed);
    }
    let [x, z] = c.map(|k| (k as f64 + 0.5) * CELL);
    sample(p, x - CENTRE[0], z - CENTRE[1], seed)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relief_rings_share_elevations_and_surface_gradients() {
        let p = Point::new(0, 0, 0.5, 0.5);
        // Hold the synthetic exterior fixed to isolate the derivative
        // of each smooth join in the measurement hierarchy. Its own
        // slope is a finite difference in the full-address chart.
        for grid in &GRIDS[..4] {
            let radius = (grid.n / 2) as f64 * grid.dx;
            for step in [0.85499, 0.855, 0.879, 0.921, 0.973, 0.985, 0.98501] {
                for a in [0.11_f64, 1.72, 2.88, -2.76, -0.39] {
                    let (sin, cos) = a.sin_cos();
                    let (x, z) = (step * radius * cos, step * radius * sin);
                    let eps = grid.dx * 1e-5;
                    let h = |dx, dz| sample(p, x + dx, z + dz, 42).elevation;
                    let exact = sample(p, x, z, 42);
                    let finite = [
                        (h(eps, 0.) - h(-eps, 0.)) / (2. * eps),
                        (h(0., eps) - h(0., -eps)) / (2. * eps),
                    ];
                    for (a, b) in exact.slope.into_iter().zip(finite) {
                        assert!((a - b).abs() < 2e-5, "r={radius} w={step}: {a} vs {b}");
                    }
                }
            }
        }
    }

    #[test]
    fn remote_land_never_repeats_a_survey() {
        let k = 1_i128 << 112;
        for axis in [[k, 115], [-k, 115], [0, k], [0, -k]] {
            let h = ground(axis, 42);
            assert!(h.elevation.is_finite() && h.slope.iter().all(|q| q.is_finite()));
            assert_ne!(h.elevation, ground([0, 115], 42).elevation);
        }
    }
}
