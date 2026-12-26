//! What a cloth is made of and how it is cut: warp along u, weft along v.
use crate::params::{KnitFabric, SailclothFabric, ShellFabric};
use glam::DVec2;

/// What a tailor or a test lab knows about a cloth. Index 0 is warp, 1 weft.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fabric {
    /// kg/m².
    pub weight: f64,
    /// Tension per width and strain, N/m, once the waves of the weave are pulled
    /// out, and the strain that takes. Until then the cloth is softer.
    pub stretch: [f64; 2],
    pub crimp: f64,
    /// Shear force per width and radian, N/m.
    pub shear: f64,
    /// Bending rigidity per width at small curvatures, N m.
    pub bend: [f64; 2],
    /// Part of that which is friction between yarns, and the curvature, 1/m,
    /// over which they stick.
    pub dry: [f64; 2],
    /// Bending rigidity on the bias over the mean of warp and weft.
    pub bias: f64,
    /// Seconds: damping over stiffness, for stretch and shear and for bending.
    pub loss: [f64; 2],
    /// Distance at which two layers touch, m.
    pub thick: f64,
    /// Coulomb friction, cloth on cloth and cloth on bodies.
    pub grip: [f64; 2],
    /// Load per width at which it tears, N/m, warp and weft.
    pub strength: [f64; 2],
}

impl Fabric {
    /// Cloth of which weight, thickness, bending in warp, weft and on the bias
    /// and shear were measured. The rest is what woven cloth has in common.
    pub fn woven(weight: f64, thick: f64, bend: [f64; 3], shear: f64) -> Self {
        Self {
            weight,
            thick,
            shear,
            stretch: [1e4; 2],
            crimp: 0.01,
            bend: [bend[0], bend[1]],
            bias: 2. * bend[2] / (bend[0] + bend[1]),
            dry: [0.45, 50.],
            loss: [0.01, 0.003],
            grip: [0.4, 0.3],
            strength: [f64::INFINITY; 2],
        }
    }
    /// A sheet of one rubber: stretches and shears like it bends.
    pub fn rubber(weight: f64, thick: f64, young: f64, bend: f64) -> Self {
        let s = young * thick;
        Self {
            stretch: [s, s],
            crimp: 0.,
            dry: [0., 1.],
            grip: [0.8, 0.6],
            ..Self::woven(weight, thick, [bend; 3], s / 3.)
        }
    }
    /// Bed sheet, cotton plain weave.
    pub fn cotton() -> Self {
        Self {
            stretch: [1.2e4, 8e3],
            ..Self::woven(0.135, 0.8e-3, [10.1e-6, 8.2e-6, 8.2e-6], 107.)
        }
    }
    /// Truck tarpaulin of heavy cotton canvas.
    pub fn canvas() -> Self {
        Self {
            stretch: [1.5e5, 1.2e5],
            strength: [5e4, 5e4],
            ..Self::woven(0.48, 2e-3, [271e-6, 90e-6, 130e-6], 800.)
        }
    }
    /// Ripstop nylon as in parachutes.
    pub fn nylon() -> Self {
        Self {
            stretch: [4e4; 2],
            strength: [8.8e3; 2],
            ..Self::woven(0.041, 0.5e-3, [0.7e-6, 0.7e-6, 0.6e-6], 50.)
        }
    }
    /// Waterproof outdoor jacket shell, ~180 g/m².
    pub fn shell() -> Self {
        let p = ShellFabric::default();
        Self {
            stretch: [p.stretch_warp, p.stretch_weft],
            strength: [p.strength; 2],
            grip: [p.grip_self, p.grip_body],
            ..Self::woven(
                p.weight,
                p.thick,
                [p.bend_warp, p.bend_weft, p.bend_bias],
                p.shear,
            )
        }
    }
    /// Midweight jersey or fleece knit, lower stretch and shear stiffness.
    pub fn knit() -> Self {
        let p = KnitFabric::default();
        Self {
            stretch: [p.stretch_warp, p.stretch_weft],
            crimp: p.crimp,
            strength: [p.strength; 2],
            grip: [p.grip_self, p.grip_body],
            ..Self::woven(
                p.weight,
                p.thick,
                [p.bend_warp, p.bend_weft, p.bend_bias],
                p.shear,
            )
        }
    }
    /// Woven Dacron sailcloth, ~240 g/m², stiffer warp, weft and shear.
    pub fn sailcloth() -> Self {
        let p = SailclothFabric::default();
        Self {
            stretch: [p.stretch_warp, p.stretch_weft],
            crimp: p.crimp,
            strength: [p.strength; 2],
            grip: [p.grip_self, p.grip_body],
            ..Self::woven(
                p.weight,
                p.thick,
                [p.bend_warp, p.bend_weft, p.bend_bias],
                p.shear,
            )
        }
    }
}

/// The cut cloth, flat, on a grid of threads. Nothing in here changes while it
/// moves. Point `(i, j)` has the index `j * size[0] + i`.
#[derive(Clone, Debug)]
pub struct Sheet {
    pub size: [usize; 2],
    /// Whether the grid wraps seamlessly from its last column or row back to 0.
    pub wrap: [bool; 2],
    /// Circumference in flat coordinates along any wrapped axis, m.
    pub(crate) period: [f64; 2],
    /// Place in the flat cloth, m. `None` where the pattern has a hole or ends.
    pub flat: Vec<Option<DVec2>>,
    /// kg.
    pub mass: Vec<f64>,
}

impl Sheet {
    /// `size` points at a distance of `cell`, where `keep` says so. It may move a
    /// point in the flat cloth, onto the edge of the pattern.
    pub fn cut(
        size: [usize; 2],
        cell: f64,
        f: &Fabric,
        keep: impl Fn(DVec2) -> Option<DVec2>,
    ) -> Self {
        Self::cut_wrapped(size, cell, [false, false], f, keep)
    }
    /// Like [`Sheet::cut`], with optional periodic wrapping along warp (`wrap[0]`)
    /// or weft (`wrap[1]`).
    pub fn cut_wrapped(
        size: [usize; 2],
        cell: f64,
        wrap: [bool; 2],
        f: &Fabric,
        keep: impl Fn(DVec2) -> Option<DVec2>,
    ) -> Self {
        let min_u = if wrap[0] { 3 } else { 2 };
        let min_v = if wrap[1] { 3 } else { 2 };
        assert!(
            size[0] >= min_u && size[1] >= min_v && cell > 0. && cell.is_finite(),
            "a cloth of {size:?} points at {cell} m (wrap {wrap:?})"
        );
        let mid = DVec2::new(size[0] as f64 - 1., size[1] as f64 - 1.) * 0.5;
        let at = |k: usize| DVec2::new((k % size[0]) as f64, (k / size[0]) as f64);
        let flat = (0..size[0] * size[1])
            .map(|k| keep((at(k) - mid) * cell))
            .collect();
        let period = [
            if wrap[0] { size[0] as f64 * cell } else { 0. },
            if wrap[1] { size[1] as f64 * cell } else { 0. },
        ];
        let mut s = Self {
            size,
            wrap,
            period,
            flat,
            mass: vec![],
        };
        let mut mass = vec![0.; s.flat.len()];
        let [cu, cv] = s.cell_count();
        for j in 0..cv {
            for i in 0..cu {
                let (_, halves) = s.halves(i, j);
                let local = [
                    (i as isize, j as isize),
                    (i as isize + 1, j as isize),
                    (i as isize + 1, j as isize + 1),
                    (i as isize, j as isize + 1),
                ];
                let pts = local.map(|(a, b)| s.flat_at(a, b));
                let ids = s.corners(i, j);
                for t in halves.into_iter().flatten() {
                    let pos = t.map(|k| {
                        let slot = ids
                            .iter()
                            .position(|c| *c == Some(k))
                            .expect("triangle corner belongs to cell");
                        pts[slot].expect("a triangle has all of its corners")
                    });
                    let m = 0.5 * (pos[1] - pos[0]).perp_dot(pos[2] - pos[0]).abs() * f.weight / 3.;
                    t.iter().for_each(|&k| mass[k] += m);
                }
            }
        }
        // What hangs on nothing is not there.
        for (p, m) in s.flat.iter_mut().zip(&mass) {
            if *m == 0. {
                *p = None;
            }
        }
        s.mass = mass;
        s
    }
    pub fn rectangle(size: [usize; 2], cell: f64, f: &Fabric) -> Self {
        Self::cut(size, cell, f, Some)
    }
    /// A closed cylinder of `around` columns by `along` rows, wrapping seamlessly
    /// from column `around - 1` back to column `0` with rest length `cell`.
    pub fn tube(around: usize, along: usize, cell: f64, f: &Fabric) -> Self {
        Self::cut_wrapped([around, along], cell, [true, false], f, Some)
    }
    /// A round cloth. Points near the edge are moved onto it.
    pub fn disc(radius: f64, cell: f64, f: &Fabric) -> Self {
        assert!(
            radius > 0. && cell > 0. && radius.is_finite() && cell.is_finite(),
            "a disc of radius {radius} m at {cell} m"
        );
        let step = cell.min(radius);
        let n = 2 * (radius / step).ceil() as usize + 1;
        Self::cut([n, n], step, f, |p| {
            let r = p.length();
            let on = r > radius - 0.35 * step;
            (r < radius + 0.35 * step).then(|| if on { p * (radius / r) } else { p })
        })
    }
    /// Number of cells along warp and weft.
    pub fn cell_count(&self) -> [usize; 2] {
        [
            if self.wrap[0] {
                self.size[0]
            } else {
                self.size[0] - 1
            },
            if self.wrap[1] {
                self.size[1]
            } else {
                self.size[1] - 1
            },
        ]
    }
    pub fn index(&self, i: usize, j: usize) -> usize {
        debug_assert!(i < self.size[0] && j < self.size[1]);
        j * self.size[0] + i
    }
    /// Resolves `(i, j)` with periodic wrapping on wrapped axes, returning
    /// `(grid_i, grid_j, wrap_turns_u, wrap_turns_v)`.
    pub(crate) fn resolve(&self, i: isize, j: isize) -> Option<(usize, usize, i32, i32)> {
        let axis = |x: isize, n: usize, wraps: bool| {
            let n = n as isize;
            if wraps {
                Some((x.rem_euclid(n) as usize, x.div_euclid(n) as i32))
            } else if (0..n).contains(&x) {
                Some((x as usize, 0))
            } else {
                None
            }
        };
        let (ii, wu) = axis(i, self.size[0], self.wrap[0])?;
        let (jj, wv) = axis(j, self.size[1], self.wrap[1])?;
        Some((ii, jj, wu, wv))
    }
    /// Unrolled flat 2D coordinate for `(i, j)`, including periodic wrap offsets.
    pub(crate) fn flat_at(&self, i: isize, j: isize) -> Option<DVec2> {
        let (ii, jj, wu, wv) = self.resolve(i, j)?;
        let p = self.flat[jj * self.size[0] + ii]?;
        Some(
            p + DVec2::new(
                f64::from(wu) * self.period[0],
                f64::from(wv) * self.period[1],
            ),
        )
    }
    pub fn there(&self, i: isize, j: isize) -> bool {
        self.resolve(i, j)
            .is_some_and(|(ii, jj, _, _)| self.flat[jj * self.size[0] + ii].is_some())
    }
    /// Whether `(i, j)` lies inside the raw grid without periodic wrapping.
    pub(crate) fn there_unwrapped(&self, i: isize, j: isize) -> bool {
        let inside = |x: isize, n: usize| (0..n as isize).contains(&x);
        inside(i, self.size[0])
            && inside(j, self.size[1])
            && self.flat[j as usize * self.size[0] + i as usize].is_some()
    }
    /// Corners of a cell in order around it, `None` where one is missing.
    pub fn corners(&self, i: usize, j: usize) -> [Option<usize>; 4] {
        [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)].map(|(a, b)| {
            let (ii, jj, _, _) = self.resolve(a as isize, b as isize)?;
            let idx = self.index(ii, jj);
            self.flat[idx].is_some().then_some(idx)
        })
    }
    /// The halves of a cell that are there, and whether the cut between them goes from
    /// its first corner to its third. It goes one way and the other in turn, and past a
    /// corner that is missing.
    pub fn halves(&self, i: usize, j: usize) -> (bool, [Option<[usize; 3]>; 2]) {
        let [a, b, c, d] = self.corners(i, j);
        let whole = [a, b, c, d].iter().all(Option::is_some);
        let rises = if whole {
            (i + j).is_multiple_of(2)
        } else {
            a.is_some() && c.is_some()
        };
        let all = |[p, q, r]: [Option<usize>; 3]| Some([p?, q?, r?]);
        let halves = if rises {
            [all([a, b, c]), all([a, c, d])]
        } else {
            [all([a, b, d]), all([b, c, d])]
        };
        (rises, halves)
    }
    /// The triangles of all cells.
    pub fn triangles(&self) -> Vec<[usize; 3]> {
        let [cu, cv] = self.cell_count();
        let cells = (0..cv).flat_map(|j| (0..cu).map(move |i| [i, j]));
        cells
            .flat_map(|[i, j]| self.halves(i, j).1.into_iter().flatten())
            .collect()
    }
    pub fn count(&self) -> usize {
        self.flat.iter().flatten().count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cut_cloth_weighs_what_its_area_does() {
        let f = Fabric::cotton();
        let s = Sheet::rectangle([5, 9], 0.1, &f);
        assert!((s.mass.iter().sum::<f64>() - 0.4 * 0.8 * f.weight).abs() < 1e-12);
        let d = Sheet::disc(0.5, 0.02, &f);
        let area = std::f64::consts::PI * 0.25;
        assert!((d.mass.iter().sum::<f64>() / f.weight / area - 1.).abs() < 0.01);
        assert!(d.count() < d.flat.len());
    }
    /// Where one corner is missing the other three are a triangle, whichever it is.
    #[test]
    fn a_cell_without_a_corner_is_half_a_cell() {
        let f = Fabric::cotton();
        for gone in [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]] {
            let gone = DVec2::from_array(gone);
            let keep = |p: DVec2| ((p * gone).min_element() <= 0.).then_some(p);
            let s = Sheet::cut([2, 2], 0.1, &f, keep);
            assert_eq!((s.triangles().len(), s.count()), (1, 3), "without {gone}");
        }
        assert_eq!(Sheet::cut([2, 2], 0.1, &f, Some).triangles().len(), 2);
    }
}
