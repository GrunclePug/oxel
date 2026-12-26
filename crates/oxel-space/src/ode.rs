//! Dormand-Prince 8(5,3) with a curve of 7th order between steps, the only
//! integrator of whatever touches nothing. Coefficients from SciPy
//! (BSD-3-Clause, copyright 2001-2002 Enthought, 2003 SciPy Developers, whole
//! notice in `LICENSE-SCIPY.txt`), after Hairer, Norsett and Wanner.
include!("dop853.rs");

/// The way through one step.
#[derive(Clone, Copy, Debug)]
pub struct Segment<const N: usize> {
    pub t: f64,
    pub h: f64,
    start: [f64; N],
    f: [[f64; N]; 7],
}

impl<const N: usize> Segment<N> {
    pub fn at(&self, t: f64) -> [f64; N] {
        let x = (t - self.t) / self.h;
        std::array::from_fn(|i| {
            let mut y = 0.;
            for (k, f) in self.f.iter().rev().enumerate() {
                y = (y + f[i]) * if k % 2 == 0 { x } else { 1. - x };
            }
            y + self.start[i]
        })
    }
    pub fn end(&self) -> f64 {
        self.t + self.h
    }
}

/// A state on its way. `rate` and `scale`, the allowed error of each lane in
/// one step, are passed in so that the state can be kept, copied and saved.
#[derive(Clone, Copy, Debug)]
pub struct Ode<const N: usize> {
    pub t: f64,
    pub y: [f64; N],
    /// The next step to try.
    pub h: f64,
    pub calls: u64,
}

impl<const N: usize> Ode<N> {
    pub fn new(t: f64, y: [f64; N], h: f64) -> Self {
        Self { t, y, h, calls: 0 }
    }
    /// One accepted step, never past `end`. It depends on the state, the time
    /// and the last step only, so a coast is the same at every warp.
    pub fn step(
        &mut self,
        rate: &impl Fn(f64, &[f64; N]) -> [f64; N],
        scale: &impl Fn(&[f64; N]) -> [f64; N],
        end: f64,
        dense: bool,
    ) -> Option<Segment<N>> {
        let mut k = [[0.; N]; 16];
        k[0] = rate(self.t, &self.y);
        self.calls += 1;
        let mix = |k: &[[f64; N]; 16], w: Row, h: f64, y: &[f64; N]| -> [f64; N] {
            std::array::from_fn(|i| y[i] + h * w.iter().map(|&(j, a)| a * k[j][i]).sum::<f64>())
        };
        loop {
            let last = self.h.abs() >= (end - self.t).abs();
            let h = if last {
                end - self.t
            } else {
                self.h.copysign(end - self.t)
            };
            for s in 1..12 {
                let y = mix(&k, A[s], h, &self.y);
                k[s] = rate(self.t + C[s] * h, &y);
            }
            let y = mix(&k, A[12], h, &self.y);
            k[12] = rate(self.t + h, &y);
            self.calls += 12;
            let (a, b) = (scale(&self.y), scale(&y));
            let norm = |e: Row| -> f64 {
                (0..N)
                    .map(|i| {
                        (e.iter().map(|&(j, w)| w * k[j][i]).sum::<f64>() / a[i].max(b[i])).powi(2)
                    })
                    .sum()
            };
            let (e5, e3) = (norm(E5), norm(E3));
            let err = if e5 == 0. {
                0.
            } else {
                h.abs() * e5 / ((e5 + 0.01 * e3) * N as f64).sqrt()
            };
            assert!(
                err.is_finite(),
                "a path left the numbers at t = {} s",
                self.t
            );
            let grow = (0.9 * err.max(1e-20).powf(-0.125)).clamp(0.2, 10.);
            if err > 1. {
                self.h = h.abs() * grow;
                continue;
            }
            let segment = dense.then(|| {
                for s in 13..16 {
                    let y = mix(&k, A[s], h, &self.y);
                    k[s] = rate(self.t + C[s] * h, &y);
                }
                self.calls += 3;
                let mut f = [[0.; N]; 7];
                for i in 0..N {
                    let d = y[i] - self.y[i];
                    f[0][i] = d;
                    f[1][i] = h * k[0][i] - d;
                    f[2][i] = 2. * d - h * (k[12][i] + k[0][i]);
                    for (r, w) in D.iter().enumerate() {
                        f[3 + r][i] = h * w.iter().map(|&(j, a)| a * k[j][i]).sum::<f64>();
                    }
                }
                Segment {
                    t: self.t,
                    h,
                    start: self.y,
                    f,
                }
            });
            self.t = if last { end } else { self.t + h };
            self.y = y;
            // A cut last step says nothing about the next one.
            self.h = if last {
                self.h.abs().max(h.abs() * grow)
            } else {
                h.abs() * grow
            };
            return segment;
        }
    }
    pub fn run(
        &mut self,
        rate: &impl Fn(f64, &[f64; N]) -> [f64; N],
        scale: &impl Fn(&[f64; N]) -> [f64; N],
        end: f64,
    ) {
        while self.t != end {
            self.step(rate, scale, end, false);
        }
    }
    pub fn record(
        &mut self,
        rate: &impl Fn(f64, &[f64; N]) -> [f64; N],
        scale: &impl Fn(&[f64; N]) -> [f64; N],
        end: f64,
    ) -> Vec<Segment<N>> {
        let mut path = vec![];
        while self.t != end {
            path.extend(self.step(rate, scale, end, true));
        }
        path
    }
}

/// The state at a time that the path covers. Before and after it, the first
/// and the last step go on.
pub fn read<const N: usize>(path: &[Segment<N>], t: f64) -> [f64; N] {
    let i = path.partition_point(|s| s.end() < t).min(path.len() - 1);
    path[i].at(t)
}
