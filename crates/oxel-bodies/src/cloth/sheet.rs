//! What a cloth is made of and how it is cut: warp along u, weft along v.
use crate::cloth::params::{FabricWetPresets, KnitFabric, SailclothFabric, ShellFabric};
use glam::{DVec2, DVec3};
use std::f64::consts::TAU;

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
    /// Water held at saturation per dry fabric mass, kg/kg (Chau et al. 2017; ASTM D2402).
    pub water_hold: f64,
    /// Solid fiber material density for Archimedes buoyancy underwater, kg/m³.
    pub fiber_density: f64,
}

impl Fabric {
    /// Cloth of which weight, thickness, bending in warp, weft and on the bias
    /// and shear were measured. The rest is what woven cloth has in common.
    pub fn woven(weight: f64, thick: f64, bend: [f64; 3], shear: f64) -> Self {
        let wp = FabricWetPresets::default();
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
            water_hold: wp.woven_hold,
            fiber_density: wp.woven_density,
        }
    }
    /// A sheet of one rubber: stretches and shears like it bends.
    pub fn rubber(weight: f64, thick: f64, young: f64, bend: f64) -> Self {
        let wp = FabricWetPresets::default();
        let s = young * thick;
        Self {
            stretch: [s, s],
            crimp: 0.,
            dry: [0., 1.],
            grip: [0.8, 0.6],
            water_hold: 0.0,
            fiber_density: wp.rubber_density,
            ..Self::woven(weight, thick, [bend; 3], s / 3.)
        }
    }
    /// Bed sheet, cotton plain weave.
    pub fn cotton() -> Self {
        let wp = FabricWetPresets::default();
        Self {
            stretch: [1.2e4, 8e3],
            water_hold: wp.cotton_hold,
            ..Self::woven(0.135, 0.8e-3, [10.1e-6, 8.2e-6, 8.2e-6], 107.)
        }
    }
    /// Truck tarpaulin of heavy cotton canvas.
    pub fn canvas() -> Self {
        let wp = FabricWetPresets::default();
        Self {
            stretch: [1.5e5, 1.2e5],
            strength: [5e4, 5e4],
            water_hold: wp.canvas_hold,
            ..Self::woven(0.48, 2e-3, [271e-6, 90e-6, 130e-6], 800.)
        }
    }
    /// Ripstop nylon as in parachutes.
    pub fn nylon() -> Self {
        let wp = FabricWetPresets::default();
        Self {
            stretch: [4e4; 2],
            strength: [8.8e3; 2],
            water_hold: wp.nylon_hold,
            fiber_density: wp.nylon_density,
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
            water_hold: p.water_hold,
            fiber_density: p.fiber_density,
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
            water_hold: p.water_hold,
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
            water_hold: p.water_hold,
            fiber_density: p.fiber_density,
            ..Self::woven(
                p.weight,
                p.thick,
                [p.bend_warp, p.bend_weft, p.bend_bias],
                p.shear,
            )
        }
    }
}

/// Composite Simpson arc length along `(rx * cos(t), rz * sin(t))` over `[a, b]`, m.
fn ellipse_arc(rx: f64, rz: f64, a: f64, b: f64) -> f64 {
    const PANELS: usize = 8;
    let h = (b - a) / PANELS as f64;
    let speed = |theta: f64| (-rx * theta.sin()).hypot(rz * theta.cos());
    let mut sum = speed(a) + speed(b);
    for k in 1..PANELS {
        let w = if k % 2 == 1 { 4 } else { 2 };
        sum += f64::from(w) * speed(a + h * k as f64);
    }
    sum * h / f64::from(3u32)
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
    /// Per-row circumference along a wrapped warp axis (`wrap[0]`) for tapered tubes, m.
    pub(crate) row_period: Vec<f64>,
    /// Optional per-weft-link 3D rest lengths (`size[0] * (size[1] - 1)`) for tapered
    /// curved surfaces such as [`Sheet::skirt`], where the 3D slant length varies by angle.
    pub(crate) weft_rest: Vec<f64>,
    /// Place in the flat cloth, m. `None` where the pattern has a hole or ends.
    pub flat: Vec<Option<DVec2>>,
    /// kg.
    pub mass: Vec<f64>,
}

impl Sheet {
    fn fill_mass(&mut self, f: &Fabric) {
        let mut mass = vec![0.; self.flat.len()];
        let [cu, cv] = self.cell_count();
        for j in 0..cv {
            for i in 0..cu {
                let (_, halves) = self.halves(i, j);
                let local = [
                    (i as isize, j as isize),
                    (i as isize + 1, j as isize),
                    (i as isize + 1, j as isize + 1),
                    (i as isize, j as isize + 1),
                ];
                let pts = local.map(|(a, b)| self.flat_at(a, b));
                let ids = self.corners(i, j);
                for t in halves.into_iter().flatten() {
                    let pos = t.map(|k| {
                        let slot = ids
                            .iter()
                            .position(|c| *c == Some(k))
                            .expect("triangle corner belongs to cell");
                        pts[slot].expect("a triangle has all of its corners")
                    });
                    let m = 0.5 * (pos[1] - pos[0]).perp_dot(pos[2] - pos[0]).abs() * f.weight
                        / f64::from(3u32);
                    t.iter().for_each(|&k| mass[k] += m);
                }
            }
        }
        // What hangs on nothing is not there.
        for (p, m) in self.flat.iter_mut().zip(&mass) {
            if *m == 0. {
                *p = None;
            }
        }
        self.mass = mass;
    }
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
            row_period: Vec::new(),
            weft_rest: Vec::new(),
            flat,
            mass: vec![],
        };
        s.fill_mass(f);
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
    /// Closed 360° tapered elliptical skirt or coat hem (`wrap = [true, false]`).
    /// Each row `j` matches the Ramanujan perimeter of its interpolated ellipse
    /// `(rx(t), rz(t))`, unrolled into centered `(arc_s, t * height)` coordinates.
    pub fn skirt(
        around: usize,
        along: usize,
        top_radii: [f64; 2],
        bottom_radii: [f64; 2],
        height: f64,
        f: &Fabric,
    ) -> Self {
        assert!(
            around >= 3
                && along >= 2
                && top_radii[0] > 0.
                && top_radii[1] > 0.
                && bottom_radii[0] > 0.
                && bottom_radii[1] > 0.
                && height > 0.
                && top_radii[0].is_finite()
                && top_radii[1].is_finite()
                && bottom_radii[0].is_finite()
                && bottom_radii[1].is_finite()
                && height.is_finite(),
            "invalid skirt ({around}x{along}, top {top_radii:?}, bottom {bottom_radii:?}, height {height})"
        );
        let mut flat = Vec::with_capacity(around * along);
        let mut row_period = Vec::with_capacity(along);
        let mut segs = vec![0.; around];
        for j in 0..along {
            let t = j as f64 / (along - 1) as f64;
            let rx = top_radii[0] + (bottom_radii[0] - top_radii[0]) * t;
            let rz = top_radii[1] + (bottom_radii[1] - top_radii[1]) * t;
            let mut perimeter = 0.;
            for (i, seg) in segs.iter_mut().enumerate() {
                let a = TAU * i as f64 / around as f64;
                let b = TAU * (i + 1) as f64 / around as f64;
                let len = ellipse_arc(rx, rz, a, b);
                *seg = len;
                perimeter += len;
            }
            let mut arc_s = 0.;
            let y = t * height;
            for &seg in &segs {
                flat.push(Some(DVec2::new(arc_s - 0.5 * perimeter, y)));
                arc_s += seg;
            }
            row_period.push(perimeter);
        }
        let mean_period = row_period.iter().sum::<f64>() / along as f64;
        let mut weft_rest = Vec::with_capacity(around * (along - 1));
        for j in 0..along - 1 {
            for i in 0..around {
                let p0 = Self::skirt_point(around, along, top_radii, bottom_radii, height, i, j);
                let p1 =
                    Self::skirt_point(around, along, top_radii, bottom_radii, height, i, j + 1);
                weft_rest.push(p0.distance(p1));
            }
        }
        let mut s = Self {
            size: [around, along],
            wrap: [true, false],
            period: [mean_period, 0.],
            row_period,
            weft_rest,
            flat,
            mass: vec![],
        };
        s.fill_mass(f);
        s
    }
    /// Exact 3D rest position `(rx * cos(theta), -t * height, rz * sin(theta))` for
    /// grid point `(i, j)` of [`Sheet::skirt`], in metres.
    pub fn skirt_point(
        around: usize,
        along: usize,
        top_radii: [f64; 2],
        bottom_radii: [f64; 2],
        height: f64,
        i: usize,
        j: usize,
    ) -> DVec3 {
        assert!(
            around >= 3
                && along >= 2
                && i < around
                && j < along
                && top_radii[0] > 0.
                && top_radii[1] > 0.
                && bottom_radii[0] > 0.
                && bottom_radii[1] > 0.
                && height > 0.
                && top_radii[0].is_finite()
                && top_radii[1].is_finite()
                && bottom_radii[0].is_finite()
                && bottom_radii[1].is_finite()
                && height.is_finite(),
            "invalid skirt point ({i}, {j}) for {around}x{along} skirt"
        );
        let t = j as f64 / (along - 1) as f64;
        let rx = top_radii[0] + (bottom_radii[0] - top_radii[0]) * t;
        let rz = top_radii[1] + (bottom_radii[1] - top_radii[1]) * t;
        let theta = TAU * i as f64 / around as f64;
        DVec3::new(rx * theta.cos(), -t * height, rz * theta.sin())
    }
    /// Curved open-rim hood pattern (`wrap = [false, false]`). Row `j = 0` is the collar
    /// attachment rim (`0.78 * width`), flaring smoothly to full `width` over the crown
    /// with gently rounded front corners.
    pub fn hood(around: usize, deep: usize, width: f64, depth: f64, f: &Fabric) -> Self {
        assert!(
            around >= 3
                && deep >= 2
                && width > 0.
                && depth > 0.
                && width.is_finite()
                && depth.is_finite(),
            "invalid hood ({around}x{deep}, width {width} m, depth {depth} m)"
        );
        let wp = FabricWetPresets::default();
        let mut flat = Vec::with_capacity(around * deep);
        for j in 0..deep {
            let v = j as f64 / (deep - 1) as f64;
            let flare = wp.hood_collar + (1. - wp.hood_collar) * (v * v * ((2. + 1.) - 2. * v));
            for i in 0..around {
                let s = 2. * (i as f64 / (around - 1) as f64) - 1.;
                let x = 0.5 * s * width * flare;
                let y = depth * v * (1. - wp.hood_corner * s * s * v);
                flat.push(Some(DVec2::new(x, y)));
            }
        }
        let mut s = Self {
            size: [around, deep],
            wrap: [false, false],
            period: [0., 0.],
            row_period: Vec::new(),
            weft_rest: Vec::new(),
            flat,
            mass: vec![],
        };
        s.fill_mass(f);
        s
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
        let pu = self.row_period.get(jj).copied().unwrap_or(self.period[0]);
        Some(p + DVec2::new(f64::from(wu) * pu, f64::from(wv) * self.period[1]))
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

    #[test]
    fn fabric_water_properties_match_material_presets() {
        let woven = Fabric::woven(0.2, 1e-3, [10e-6; 3], 100.);
        assert_eq!((woven.water_hold, woven.fiber_density), (1.5, 1520.));
        let cotton = Fabric::cotton();
        assert_eq!((cotton.water_hold, cotton.fiber_density), (2.2, 1520.));
        let canvas = Fabric::canvas();
        assert_eq!((canvas.water_hold, canvas.fiber_density), (1.4, 1520.));
        let knit = Fabric::knit();
        assert_eq!((knit.water_hold, knit.fiber_density), (2.5, 1520.));
        let nylon = Fabric::nylon();
        assert_eq!((nylon.water_hold, nylon.fiber_density), (0.15, 1140.));
        let shell = Fabric::shell();
        assert_eq!((shell.water_hold, shell.fiber_density), (0.05, 1140.));
        let sail = Fabric::sailcloth();
        assert_eq!((sail.water_hold, sail.fiber_density), (0.12, 1380.));
        let rubber = Fabric::rubber(0.5, 1e-3, 1e6, 1e-4);
        assert_eq!((rubber.water_hold, rubber.fiber_density), (0.0, 1100.));
    }

    #[test]
    fn skirt_conserves_circumference_mass_and_flare_rest_lengths() {
        let ellipse_perimeter = |rx: f64, rz: f64| {
            let d = (rx - rz) / (rx + rz);
            let h = d * d;
            std::f64::consts::PI * (rx + rz) * (1. + 3. * h / (10. + (4. - 3. * h).sqrt()))
        };
        let f = Fabric::shell();
        let (around, along) = (24, 6);
        let top = [0.20, 0.14];
        let bot = [0.30, 0.22];
        let height = 0.45;
        let s = Sheet::skirt(around, along, top, bot, height, &f);
        assert_eq!(s.wrap, [true, false]);
        assert_eq!(s.count(), around * along);

        // Each row's unrolled warp circumference matches Ramanujan's ellipse perimeter,
        // and each warp edge matches the 3D chord between adjacent `skirt_point` vertices.
        let mut expected_area = 0.;
        let dy = height / (along - 1) as f64;
        for j in 0..along {
            let t = j as f64 / (along - 1) as f64;
            let rx = top[0] + (bot[0] - top[0]) * t;
            let rz = top[1] + (bot[1] - top[1]) * t;
            let want_c = ellipse_perimeter(rx, rz);
            let mut sum_c = 0.;
            for i in 0..around {
                let a = s.flat_at(i as isize, j as isize).unwrap();
                let b = s.flat_at(i as isize + 1, j as isize).unwrap();
                let flat_len = a.distance(b);
                sum_c += flat_len;
                let pa = Sheet::skirt_point(around, along, top, bot, height, i, j);
                let pb = Sheet::skirt_point(around, along, top, bot, height, (i + 1) % around, j);
                let chord = pa.distance(pb);
                assert!(
                    (flat_len / chord - 1.).abs() < 0.01,
                    "row {j} col {i}: flat {flat_len} vs 3D chord {chord}"
                );
            }
            assert!(
                (sum_c - want_c).abs() < 1e-9,
                "row {j} circumference {sum_c} vs Ramanujan {want_c}"
            );
            if j + 1 < along {
                let t1 = (j + 1) as f64 / (along - 1) as f64;
                let rx1 = top[0] + (bot[0] - top[0]) * t1;
                let rz1 = top[1] + (bot[1] - top[1]) * t1;
                expected_area += 0.5 * (want_c + ellipse_perimeter(rx1, rz1)) * dy;
            }
        }
        let total_mass: f64 = s.mass.iter().sum();
        assert!(
            (total_mass - expected_area * f.weight).abs() < 1e-9,
            "mass {total_mass} vs expected {}",
            expected_area * f.weight
        );
    }

    #[test]
    fn hood_tapers_collar_flares_crown_and_rounds_front_corners() {
        let f = Fabric::knit();
        let (around, deep) = (9, 6);
        let (width, depth) = (0.40, 0.28);
        let h = Sheet::hood(around, deep, width, depth, &f);
        assert_eq!(h.wrap, [false, false]);
        assert_eq!(h.count(), around * deep);
        assert!(h.mass.iter().all(|&m| m > 0.));

        let collar_l = h.flat[h.index(0, 0)].unwrap();
        let collar_r = h.flat[h.index(around - 1, 0)].unwrap();
        let rim_l = h.flat[h.index(0, deep - 1)].unwrap();
        let rim_mid = h.flat[h.index(around / 2, deep - 1)].unwrap();
        let rim_r = h.flat[h.index(around - 1, deep - 1)].unwrap();

        assert!((collar_r.x - collar_l.x - 0.78 * width).abs() < 1e-12);
        assert!((rim_r.x - rim_l.x - width).abs() < 1e-12);
        assert_eq!(collar_l.y, 0.);
        assert!((rim_mid.y - depth).abs() < 1e-12);
        assert!(rim_l.y < rim_mid.y && (rim_l.y - rim_r.y).abs() < 1e-12);

        let area = h.mass.iter().sum::<f64>() / f.weight;
        assert!(area > 0.75 * width * depth && area < width * depth);
    }
}
