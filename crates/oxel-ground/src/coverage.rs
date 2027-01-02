//! Project snow in horizontal area. Keep both the support fraction and
//! the mean optical response. Taking opacity after averaging water mass
//! would turn small, deep drifts into continuous bright sheets.
#[cfg(test)]
use crate::divide::Scenario;
#[cfg(test)]
use crate::{Location, archive::Archive, atlas::Atlas, view::Look};
use oxel_soil::snow::opacity;

#[inline]
pub(crate) fn point(swe: f64) -> [f32; 2] {
    if swe > 0. && swe.is_finite() {
        [1., opacity(swe) as f32]
    } else {
        [0.; 2]
    }
}

// The independent snow oracle below must exercise the actual joint
// optical projector. Its snow result depends only on the supplied
// central SWE and the surrounding fine columns.
#[cfg(test)]
impl Atlas {
    fn cover(&self, p: Location, level: usize, swe: f64) -> [f32; 2] {
        Look {
            originals: None,
            map: self,
            weather: self.weather.as_ref(),
        }
        .project(p, level, [swe, 0.], Default::default())
        .snow
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::site::Site;

    #[test]
    fn a_positive_fine_ice_footprint_survives_a_rounded_zero_mean() {
        let mut atlas = Atlas::new(Site::divide(Scenario::ProvingGround, 42));
        let t = atlas.ensure([0, 0], 0);
        let ice = f64::from_bits(1);
        let patch = &mut atlas.patches[t];
        patch.data[0].env.snow_swe = ice;
        patch.data[0].env.snow_depth = ice / 0.15;
        patch.touch(3);
        patch.adapt(2);
        assert_eq!(patch.data[0].env.snow_swe, 0.);
        assert_eq!(patch.fine(0).env.snow_swe, ice);
        for archived in [false, true] {
            if archived {
                let entry = Archive::encode(&mut atlas.patches[t], &atlas.site, 4, 0.).unwrap();
                atlas.patches.remove(t);
                atlas.ids.remove(&[0, 0]);
                atlas.dormant.insert([0, 0], entry);
            }
            assert_eq!(atlas.full([0, 0]).env.snow_swe, ice);
            for (level, offset) in [(1, 1), (3, 3)] {
                let p = Location::at_cell(offset, offset);
                let cov = atlas.cover(p, level, 0.);
                // The corner has quarter weight over four unit cells
                // at L1, and one of sixteen equal-area strata at L3.
                assert_eq!(cov, [1. / 16., 0.], "archive={archived} level={level}");
            }
        }
    }
}
#[cfg(test)]
mod projection_tests {
    use crate::atlas::{local, tile};
    use crate::divide::Scenario;
    use crate::{CELL, Location, Mesh, Vertex};

    fn vertex(m: &Mesh, x: i128, z: i128) -> Vertex {
        let p = Location::at_cell(x, z).translated([CELL / 2., 0., CELL / 2.]);
        let [x, _, z] = p.relative_to(m.anchor);
        m.shown()
            .into_iter()
            .find(|v| v.position[0] == x as f32 && v.position[2] == z as f32)
            .unwrap()
    }

    // Integrate the affine attribute and its horizontal first moments on
    // each triangle. A vertex average here would overcount stitch vertices.
    fn moments(m: &Mesh, lane: usize) -> [f64; 3] {
        let mut sum = [0.; 3];
        for f in m.triangles() {
            let pos = |v: Vertex| {
                let x = m.anchor.cell[0] as f64 + v.position[0] as f64 / CELL - 0.5;
                let z = m.anchor.cell[1] as f64 + v.position[2] as f64 / CELL - 0.5;
                let a = if lane < 4 {
                    v.material[lane] as f64
                } else {
                    v.coverage[lane - 4] as f64 / 65535.
                };
                [x, z, a]
            };
            let [x, z, u] = pos(f[0]);
            if x.abs() > 7. || z.abs() > 9. {
                continue;
            }
            let [y, r, v] = pos(f[1]);
            let [t, s, w] = pos(f[2]);
            let area = ((y - x) * (s - z) - (t - x) * (r - z)).abs() * 0.5;
            let a = u + v + w;
            sum[0] += area * a / 3.;
            sum[1] += area * ((x + y + t) * a + x * u + y * v + t * w) / 12.;
            sum[2] += area * ((z + r + s) * a + z * u + r * v + s * w) / 12.;
        }
        sum
    }

    #[test]
    fn sand_on_rock_and_gravel_under_ice_cross_the_entire_first_grid_morph() {
        // Both the compact and the High clipmaps.
        for (detail, start, width, travel) in [(0, 21.5, 5., 14.), (1, 22.5, 8., 16.)] {
            for ice in [false, true] {
                let mut w = crate::divide::open(Scenario::Rollover, 42);
                let mut m = Mesh::default();
                let (lane, h, rho, col, half) = if ice {
                    (0, 2e-5, 1680., 1i128, 2i128)
                } else {
                    (1, 0.1, 1590., 0, 3)
                };
                let op = -(-h * rho * 1.5_f64 / (2648.572459187976 * 0.004)).exp_m1();
                let swe = 0.000917;
                let alpha = oxel_soil::snow::opacity(swe);
                let op = if ice { op * (1. - alpha) } else { op };
                let n = (2 * half + 1) as f64;
                let member = |i: i128, j: i128| i == col && j.abs() <= half;
                let map = &mut w.bed.map;
                map.serial += 1;
                for i in -14i128..=14 {
                    for j in -14i128..=14 {
                        let id = map.ensure(tile([i, j]), 0);
                        let patch = &mut map.patches[id];
                        let c = &mut patch.data[local([i, j])];
                        c.layer.soil = [0.; 4];
                        c.asphalt = 0.;
                        if member(i, j) {
                            c.layer.soil[lane] = h;
                            if ice {
                                c.env.snow_swe = swe;
                                c.env.snow_depth = 0.001;
                            }
                        }
                        c.sync();
                        patch.touch(map.serial);
                    }
                }
                let stock = |x: i128, z: i128| if member(x, z) { 1. } else { 0. };
                // Integrate exact unit-square overlap with a parent box of
                // width two centred at an even sample, independent of the mesh.
                let parent = |x: i128, z: i128| {
                    let mut a = 0.;
                    for j in -half..=half {
                        let width = |d: i128| (1.5 - d.abs() as f64).clamp(0., 1.);
                        a += width(col - x) * width(j - z);
                    }
                    a * 0.25
                };
                let mut max_return = 0.0_f64;
                let mut max_mass = 0.0_f64;
                let mut max_offset = 0.0_f64;
                let mut max_cross = 0.0_f64;
                let mut max_oracle = 0.0_f64;
                let mut max_ice = 0.0_f64;
                let mut frames = Vec::new();
                let mut count = 0;
                for phase in 0..=160 {
                    let k = phase.min(160 - phase);
                    let x = travel + k as f64 / 4.;
                    let pos = Location::new((x + 0.5) * CELL, 0., 0.5 * CELL);
                    w.mesh(pos, 7., detail, &mut m);
                    // Vertex owner may switch at a snap. Complete the inner
                    // morph before a clean even sample moves to the next ring.
                    let basis = |i: i128, j: i128| {
                        let t = (((x - i as f64).abs() - start) / width).clamp(0., 1.);
                        let blend = t * t * (3. - 2. * t);
                        let (a, b) = (i & 1, j & 1);
                        let coarse = (parent(i - a, j - b) + parent(i + a, j + b)) / 2.;
                        let fine = stock(i, j);
                        let area = fine + (coarse - fine) * blend;
                        let support = (stock(i - a, j - b) + stock(i + a, j + b)) / 2.;
                        (area, fine + (support - fine) * blend)
                    };
                    // A uniform triangle grid integrates each interior hat with
                    // unit area and its centroid at that post, in cell units.
                    // Compare the entire moving ring (including stitch triangles)
                    // against the independent fine-grid integral of this basis.
                    let mut reference = [0.; 3];
                    for j in -7..=7 {
                        for i in -5..=5 {
                            let a = op * basis(i, j).0;
                            reference[0] += a;
                            reference[1] += i as f64 * a;
                            reference[2] += j as f64 * a;
                        }
                    }
                    for v in &m.shown() {
                        let i =
                            m.anchor.cell[0] + (v.position[0] as f64 / CELL - 0.5).round() as i128;
                        let j =
                            m.anchor.cell[1] + (v.position[2] as f64 / CELL - 0.5).round() as i128;
                        if i.abs() > 5 || j.abs() > 7 {
                            continue;
                        }
                        let (area, relative_h) = basis(i, j);
                        max_oracle = max_oracle.max((v.material[lane] as f64 - op * area).abs());
                        assert!(
                            (v.material[lane] as f64 - op * area).abs() < 4e-7 * op,
                            "ice={ice} x={x} post {i}/{j} area={area} material={:?}",
                            v.material
                        );
                        assert!(
                            v.material
                                .iter()
                                .enumerate()
                                .all(|(k, u)| lane == k || *u == 0.)
                        );
                        // Actual stock follows the geometric point interpolation.
                        let expected_h = h * relative_h;
                        assert!((v.soil[lane] as f64 - expected_h).abs() < 4e-7 * h);
                        if ice {
                            for (value, target) in v.coverage.into_iter().zip([area, alpha * area])
                            {
                                let e = (value as f64 / 65535. - target).abs();
                                max_ice = max_ice.max(e);
                                // The card goes on with the rounded shares of both levels.
                                assert!(e < 1.01 / 65535.);
                            }
                        } else {
                            assert_eq!(v.coverage, [0, 0]);
                        }
                        count += 1;
                    }
                    let a = moments(&m, lane);
                    // At a seam some triangles are cut along the other diagonal.
                    for (f, g) in a.into_iter().zip(reference) {
                        assert!(
                            (f - g).abs() < 0.01 * n * op,
                            "ice={ice} step={k} expected {reference:?}, mesh {a:?}"
                        );
                    }
                    let rel = a[0] / (n * op) - 1.;
                    let offset = (a[1] / a[0] - col as f64) * CELL;
                    let cross = a[2] / a[0] * CELL;
                    assert!(a[0] > 0.);
                    max_mass = max_mass.max(rel.abs());
                    max_offset = max_offset.max(offset.abs());
                    max_cross = max_cross.max(cross.abs());
                    if phase <= 80 {
                        frames.push(a)
                    } else {
                        for (f, g) in a.into_iter().zip(frames[k as usize]) {
                            max_return = max_return.max((f - g).abs());
                        }
                    }
                    if k == 0 || k == 80 {
                        assert!(rel.abs() < 1e-7 && offset.abs() < 1e-8 && cross.abs() < 1e-8);
                    }
                }
                eprintln!(
                    "strip morph detail={detail} ice={ice} n={count} return={max_return:e} max absolute oracle={max_oracle:e} snow={max_ice:e}, integral relative={max_mass:e}, dx={max_offset:e} dz={max_cross:e} m"
                );
                // The varying interpolation weight does not conserve a narrow
                // stripe's image-space integral. Report the worst departure from
                // the constant physical stock separately from mesh error above.
                assert!(max_return < 2e-7 * n * op);
            }
        }
    }
    #[test]
    fn ice_and_mineral_overlap_is_measured_before_averaging() {
        let mut w = crate::divide::open(Scenario::Rollover, 42);
        let mut mesh = Mesh::default();
        let mut errors = Vec::new();
        // A one-cell stripe spans 50% of the 2x2 square. Also test
        // a full sheet, thin ice, and an optically thin mineral layer.
        for (name, mask, swe, depth, lane) in [
            ("bare half", 0, 0., 0.1, 0),
            ("same half", 1, 0.025, 0.1, 0),
            ("opposite half", 2, 0.025, 0.1, 0),
            ("thin ice/sand", 1, 1e-5, 0.00002, 1),
            ("broad gravel", 2, 0.004, 0.012, 0),
            ("complete snow", 3, 0.03, 0.1, 1),
            ("almost opaque", 3, 0.02351, 0.1, 0),
        ] {
            let map = &mut w.bed.map;
            map.serial += 1;
            for i in -8i128..=8 {
                for j in -8i128..=8 {
                    let id = map.ensure(tile([i, j]), 0);
                    let patch = &mut map.patches[id];
                    let q = &mut patch.data[local([i, j])];
                    q.layer.soil = [0.; 4];
                    let deposit = i == 0;
                    if deposit {
                        q.layer.soil[lane] = depth
                    }
                    q.env.snow_swe = if mask & (if deposit { 1 } else { 2 }) != 0 {
                        swe
                    } else {
                        0.
                    };
                    q.env.snow_depth = q.env.snow_swe / 0.917;
                    q.asphalt = 0.;
                    q.sync();
                    patch.touch(map.serial);
                }
            }
            w.mesh(Location::new(-5.7, 0., 0.), 22., 0, &mut mesh);
            let v = vertex(&mesh, 0, 0);
            let rho = if lane == 0 { 1680. } else { 1590. };
            let a = -(-depth * rho * 1.5 / (2648.572459187976 * 0.004)).exp_m1();
            let s = oxel_soil::snow::opacity(swe);
            let expected = 0.5 * a * if mask & 1 == 0 { 1. } else { 1. - s };
            let optical = s * if mask == 3 { 1. } else { 0.5 };
            let seen = v.material[lane] as f64;
            eprintln!(
                "{name} visible={seen:e} exact={expected:e} snow={optical:e} old product={:e}",
                0.5 * a * (1. - optical)
            );
            assert_eq!(v.soil[lane], depth as f32);
            assert!((v.coverage[1] as f64 / 65535. - optical).abs() <= 0.51 / 65535.);
            assert!(
                v.material
                    .iter()
                    .enumerate()
                    .all(|(k, h)| k == lane || *h == 0.)
            );
            errors.push((name, seen, expected));
        }
        for (name, seen, expected) in errors {
            assert!(
                (seen - expected).abs() <= 1e-7 * expected.abs(),
                "{name}: {seen} vs {expected}"
            );
        }
    }
}
