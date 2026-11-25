//! The drainage graph on a square grid: priority-flood depression filling,
//! steepest-descent receivers, a receivers-first ordering and flow
//! accumulation.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, VecDeque};

use crate::par;

/// Converts a grid index or count to f64 exactly.
pub(crate) fn fu(i: usize) -> f64 {
    f64::from(u32::try_from(i).expect("grid indices fit in u32"))
}

/// Converts a grid index to the u32 stored in receivers.
pub(crate) fn u(i: usize) -> u32 {
    u32::try_from(i).expect("grid indices fit in u32")
}

/// A rectangular grid of `nx * nz` cells of side `cell`, centred on the origin.
/// Cell `i = row * nx + col` has its centre at
/// `(-half_x + (col + 0.5) * cell, -half_z + (row + 0.5) * cell)`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Grid {
    pub nx: usize,
    pub nz: usize,
    pub cell: f64,
    pub half_x: f64,
    pub half_z: f64,
}

/// The eight neighbour offsets `(dcol, drow)`, row-major.
pub(crate) const D8: [(isize, isize); 8] = [
    (-1, -1),
    (0, -1),
    (1, -1),
    (-1, 0),
    (1, 0),
    (-1, 1),
    (0, 1),
    (1, 1),
];

/// Lengths of the D8 steps in cells.
pub(crate) const D8_LEN: [f64; 8] = [
    std::f64::consts::SQRT_2,
    1.0,
    std::f64::consts::SQRT_2,
    1.0,
    1.0,
    std::f64::consts::SQRT_2,
    1.0,
    std::f64::consts::SQRT_2,
];

impl Grid {
    pub(crate) fn len(&self) -> usize {
        self.nx * self.nz
    }

    pub(crate) fn centre(&self, i: usize) -> (f64, f64) {
        let (r, c) = (i / self.nx, i % self.nx);
        (
            -self.half_x + (fu(c) + 0.5) * self.cell,
            -self.half_z + (fu(r) + 0.5) * self.cell,
        )
    }

    pub(crate) fn border(&self, i: usize) -> bool {
        let (r, c) = (i / self.nx, i % self.nx);
        r == 0 || c == 0 || r + 1 == self.nz || c + 1 == self.nx
    }

    /// The neighbour of `i` in direction `k`, if inside the grid.
    pub(crate) fn neighbour(&self, i: usize, k: usize) -> Option<usize> {
        let (dc, dr) = D8[k];
        let r = (i / self.nx).checked_add_signed(dr)?;
        let c = (i % self.nx).checked_add_signed(dc)?;
        (r < self.nz && c < self.nx).then_some(r * self.nx + c)
    }

    /// Distance between the centres of two neighbours.
    pub(crate) fn step(&self, a: usize, b: usize) -> f64 {
        if a / self.nx == b / self.nx || a % self.nx == b % self.nx {
            self.cell
        } else {
            self.cell * std::f64::consts::SQRT_2
        }
    }

    /// Bilinear sample of a cell-centred field at `(x, z)`, clamped at the edges.
    pub(crate) fn bilinear(&self, v: &[f64], x: f64, z: f64) -> f64 {
        let max_x = fu(self.nx - 1);
        let max_z = fu(self.nz - 1);
        let gx = ((x + self.half_x) / self.cell - 0.5).clamp(0.0, max_x);
        let gz = ((z + self.half_z) / self.cell - 0.5).clamp(0.0, max_z);
        let (x0, z0) = (gx.floor(), gz.floor());
        let (fx, fz) = (gx - x0, gz - z0);
        let (c0, r0) = (x0 as usize, z0 as usize);
        let c1 = (c0 + 1).min(self.nx - 1);
        let r1 = (r0 + 1).min(self.nz - 1);
        let at = |r: usize, c: usize| v[r * self.nx + c];
        let a = at(r0, c0) + (at(r0, c1) - at(r0, c0)) * fx;
        let b = at(r1, c0) + (at(r1, c1) - at(r1, c0)) * fx;
        a + (b - a) * fz
    }
}

/// Maps an f64 to a u64 with the same total order.
fn key(h: f64) -> u64 {
    let b = h.to_bits();
    if b >> 63 == 1 { !b } else { b | (1 << 63) }
}

/// Priority-flood (Barnes et al. 2014) from the sink cells and the border.
///
/// Raises every depression to its spill height. With `eps`, each flooded
/// cell is raised one ULP above the cell it was reached from, so every
/// non-sink cell keeps a strictly lower neighbour. Sinks keep their heights.
pub(crate) fn flood(h: &mut [f64], g: Grid, sink: &[bool], eps: bool) {
    let n = g.len();
    let mut closed = sink.to_vec();
    let mut heap = BinaryHeap::new();
    let mut pit = VecDeque::new();
    for i in 0..n {
        let seed = if sink[i] {
            (0..8).any(|k| g.neighbour(i, k).is_some_and(|j| !sink[j]))
        } else if g.border(i) {
            closed[i] = true;
            true
        } else {
            false
        };
        if seed {
            heap.push(Reverse((key(h[i]), u(i))));
        }
    }
    loop {
        let c = if let Some(c) = pit.pop_front() {
            c
        } else if let Some(Reverse((_, c))) = heap.pop() {
            c as usize
        } else {
            break;
        };
        let lim = if eps { h[c].next_up() } else { h[c] };
        for k in 0..8 {
            let Some(j) = g.neighbour(c, k) else { continue };
            if closed[j] {
                continue;
            }
            closed[j] = true;
            if h[j] <= lim {
                h[j] = lim;
                pit.push_back(j);
            } else {
                heap.push(Reverse((key(h[j]), u(j))));
            }
        }
    }
}

/// Steepest-descent (D8) receivers. Sinks, and any cell without a lower
/// neighbour, receive into themselves.
pub(crate) fn receivers(h: &[f64], g: Grid, sink: &[bool], threads: usize) -> Vec<u32> {
    par::map(g.nx, g.nz, threads, |i| {
        if sink[i] {
            return u(i);
        }
        let mut best = i;
        let mut best_s = 0.0;
        for (k, len) in D8_LEN.iter().enumerate() {
            if let Some(j) = g.neighbour(i, k) {
                let s = (h[i] - h[j]) / len;
                if s > best_s {
                    best_s = s;
                    best = j;
                }
            }
        }
        u(best)
    })
}

/// Orders cells so every receiver comes before its donors: the sinks in
/// index order, then breadth-first up the donor tree.
pub(crate) fn stack(rec: &[u32]) -> Vec<u32> {
    let n = rec.len();
    let mut count = vec![0u32; n + 1];
    for (i, &r) in rec.iter().enumerate() {
        if r as usize != i {
            count[r as usize + 1] += 1;
        }
    }
    for i in 0..n {
        count[i + 1] += count[i];
    }
    let mut fill = count.clone();
    let mut donors = vec![0u32; n];
    for (i, &r) in rec.iter().enumerate() {
        if r as usize != i {
            let slot = &mut fill[r as usize];
            donors[*slot as usize] = u(i);
            *slot += 1;
        }
    }
    let mut order: Vec<u32> = (0..n).filter(|&i| rec[i] as usize == i).map(u).collect();
    order.reserve(n - order.len());
    let mut p = 0;
    while p < order.len() {
        let c = order[p] as usize;
        order.extend_from_slice(&donors[count[c] as usize..count[c + 1] as usize]);
        p += 1;
    }
    order
}

/// Sums `weight` down the drainage tree: each cell's total includes every
/// cell upstream of it.
pub(crate) fn accumulate(order: &[u32], rec: &[u32], weight: &[f64]) -> Vec<f64> {
    let mut acc = weight.to_vec();
    for &i in order.iter().rev() {
        let r = rec[i as usize];
        if r != i {
            acc[r as usize] += acc[i as usize];
        }
    }
    acc
}

/// Approximate distance (chamfer 1 / sqrt 2, two passes) from every cell to
/// the nearest source cell, in metres. Without sources every distance is
/// `f64::MAX`.
pub(crate) fn distance(g: Grid, source: &[bool]) -> Vec<f64> {
    let (nx, nz) = (g.nx, g.nz);
    let mut d: Vec<f64> = source
        .iter()
        .map(|&s| if s { 0.0 } else { f64::MAX })
        .collect();
    let diag = g.cell * std::f64::consts::SQRT_2;
    let relax = |d: &mut [f64], i: usize, j: usize, w: f64| {
        let v = d[j] + w;
        if v < d[i] {
            d[i] = v;
        }
    };
    for r in 0..nz {
        for c in 0..nx {
            let i = r * nx + c;
            if c > 0 {
                relax(&mut d, i, i - 1, g.cell);
            }
            if r > 0 {
                relax(&mut d, i, i - nx, g.cell);
                if c > 0 {
                    relax(&mut d, i, i - nx - 1, diag);
                }
                if c + 1 < nx {
                    relax(&mut d, i, i - nx + 1, diag);
                }
            }
        }
    }
    for r in (0..nz).rev() {
        for c in (0..nx).rev() {
            let i = r * nx + c;
            if c + 1 < nx {
                relax(&mut d, i, i + 1, g.cell);
            }
            if r + 1 < nz {
                relax(&mut d, i, i + nx, g.cell);
                if c + 1 < nx {
                    relax(&mut d, i, i + nx + 1, diag);
                }
                if c > 0 {
                    relax(&mut d, i, i + nx - 1, diag);
                }
            }
        }
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flood_fills_a_pit_to_its_spill() {
        // A 5x5 bowl: border at 10, a ring at 5 with one gap at 3, centre at 1.
        let g = Grid {
            nx: 5,
            nz: 5,
            cell: 1.0,
            half_x: 2.5,
            half_z: 2.5,
        };
        let mut h = vec![10.0; 25];
        for r in 1..4 {
            for c in 1..4 {
                h[r * 5 + c] = 5.0;
            }
        }
        h[12] = 1.0;
        h[7] = 3.0; // gap toward the border cell 2
        h[2] = 2.0;
        let sink = vec![false; 25];
        let mut filled = h.clone();
        flood(&mut filled, g, &sink, false);
        assert_eq!(filled[12], 3.0, "pit rises to the gap");
        assert_eq!(filled[7], 3.0);
        let mut eps = h.clone();
        flood(&mut eps, g, &sink, true);
        let rec = receivers(&eps, g, &sink, 1);
        // Walk from the pit: strictly down to the border.
        let mut c = 12;
        for _ in 0..25 {
            let r = rec[c] as usize;
            if r == c {
                break;
            }
            assert!(eps[r] < eps[c]);
            c = r;
        }
        assert!(g.border(c), "the pit drains to the edge, ending at {c}");
        let order = stack(&rec);
        assert_eq!(order.len(), 25);
        let mut pos = [0; 25];
        for (p, &i) in order.iter().enumerate() {
            pos[i as usize] = p;
        }
        for i in 0..25 {
            assert!(pos[rec[i] as usize] <= pos[i], "receiver before donor");
        }
        let acc = accumulate(&order, &rec, &[1.0; 25]);
        assert!(acc[2] >= 4.0, "the gap drains the bowl: {}", acc[2]);
    }

    #[test]
    fn distance_is_chamfer() {
        let g = Grid {
            nx: 4,
            nz: 4,
            cell: 2.0,
            half_x: 4.0,
            half_z: 4.0,
        };
        let mut src = vec![false; 16];
        src[0] = true;
        let d = distance(g, &src);
        assert_eq!(d[1], 2.0);
        assert_eq!(d[5], 2.0 * std::f64::consts::SQRT_2);
        assert_eq!(d[15], 6.0 * std::f64::consts::SQRT_2);
    }
}
