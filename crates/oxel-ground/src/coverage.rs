//! Project snow in horizontal area. Keep both the support fraction and
//! the mean optical response. Taking opacity after averaging water mass
//! would turn small, deep drifts into continuous bright sheets.
#[cfg(test)]
use crate::divide::Scenario;
#[cfg(test)]
use crate::{
    Location,
    archive::Archive,
    atlas::{Atlas, Key},
    view::Look,
};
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
    use crate::{CELL, Controls, Material, Mesh, TyreKind, atlas::add, site::Site};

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

    /// Reference implementation using full `Patch::fine` / `Atlas::full` expansion
    /// for differential verification against joint optical projection.
    fn ref_ice(atlas: &Atlas, c: Key) -> f64 {
        atlas.full(c).env.snow_swe
    }

    fn ref_cover(atlas: &Atlas, p: Location, level: usize, swe: f64) -> [f32; 2] {
        if level == 0 {
            return point(swe);
        }
        let half = 1_i128 << (level - 1);
        let support = p.cell;
        let mut area = 0.0;
        let mut reflected = 0.0;
        let mut add_point = |x, z, weight: f64| {
            let h = if x == 0 && z == 0 {
                swe
            } else {
                ref_ice(atlas, add(support, x, z))
            };
            if h > 0.0 {
                area += weight;
                reflected += weight * opacity(h);
            }
        };
        if level <= 2 {
            let w = |v: i128| if v.abs() == half { 0.5 } else { 1.0 };
            for z in -half..=half {
                for x in -half..=half {
                    add_point(x, z, w(x) * w(z));
                }
            }
            let den = (4 * half * half) as f64;
            [(area / den) as f32, (reflected / den) as f32]
        } else {
            let n = if level <= 4 { 4 } else { 2 };
            let step = half * 2 / n;
            for j in 0..n {
                for i in 0..n {
                    add_point(
                        -half + i * step + step / 2,
                        -half + j * step + step / 2,
                        1.0,
                    );
                }
            }
            let den = (n * n) as f64;
            [(area / den) as f32, (reflected / den) as f32]
        }
    }

    #[test]
    fn optimized_cover_matches_frozen_reference_across_patches_dormant_and_huge_coords() {
        for scenario in [
            Scenario::ProvingGround,
            Scenario::SandcastleCoast,
            Scenario::QuarryDig,
        ] {
            let mut atlas = Atlas::new(Site::divide(scenario, 42));
            let far = Location::at_cell(-(1_i128 << 88), 1_i128 << 89);
            atlas.activate(Location::ZERO, far);
            // Create altered patches at levels 0, 1, 2, 3 and a dormant archived patch.
            for (k, lev) in [([0, 0], 0), ([1, 0], 1), ([2, 0], 2), ([3, 0], 3)] {
                let idx = atlas.ensure(k, lev);
                let t = &mut atlas.patches[idx];
                t.data[0].env.snow_swe = 0.012;
                t.data[0].env.snow_depth = 0.08;
                t.data[0].sync();
                t.touch(10);
            }
            // Also make an altered patch with snow, then archive it into dormant.
            let dorm_key = [-50, 50];
            let di = atlas.ensure(dorm_key, 0);
            atlas.patches[di].data[17].env.snow_swe = 0.005;
            atlas.patches[di].data[17].env.snow_depth = 0.03;
            atlas.patches[di].data[17].sync();
            atlas.patches[di].touch(11);
            // Dry altered dormant patch too.
            let dry_dorm_key = [-51, 50];
            let ddi = atlas.ensure(dry_dorm_key, 0);
            atlas.patches[ddi].data[5].env.water.depth = 0.1;
            atlas.patches[ddi].touch(12);
            atlas.replan = true;
            atlas.activate(Location::ZERO, far);
            assert!(atlas.dormant.contains_key(&dorm_key));
            assert!(atlas.dormant.contains_key(&dry_dorm_key));

            let bases = [
                [0_i128, 0],
                [15, 15],
                [16, 0],
                [31, 1],
                [48, 0],
                [-1, -1],
                [dorm_key[0] * 16 + 1, dorm_key[1] * 16 + 1],
                [dry_dorm_key[0] * 16 + 5, dry_dorm_key[1] * 16],
                [far.cell[0] + 15, far.cell[1] - 1],
                [2000, -2000],
            ];
            for base in bases {
                for dz in [-1_i128, 0, 1] {
                    for dx in [-1_i128, 0, 1] {
                        let c = [base[0] + dx, base[1] + dz];
                        let p = Location {
                            chart: 0,
                            cell: c,
                            local: [0.5 * CELL, 0.0, 0.5 * CELL],
                        };
                        let swe = atlas.full(c).env.snow_swe;
                        for level in 0..=6 {
                            let got = atlas.cover(p, level, swe);
                            let exp = ref_cover(&atlas, p, level, swe);
                            assert!(
                                got[0] >= 0.0
                                    && got[0] <= 1.0
                                    && got[1] >= 0.0
                                    && got[1] <= got[0] + 1e-6,
                                "area mask X must bound Y at {scenario:?} c={c:?} L{level}: {got:?}"
                            );
                            assert!(
                                (got[0] - exp[0]).abs() <= 1e-6 && (got[1] - exp[1]).abs() <= 1e-6,
                                "{scenario:?} c={c:?} L{level}: got {got:?} vs exp {exp:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn powder_release_dynamic_coverage_matches_fresh_mesh() {
        let gravel = |_: [f64; 2]| crate::Column {
            soil: [0.3, 0.3, 0.1, 0.],
            ..Default::default()
        };
        let mut w = crate::Domain::new_with_pickup(gravel);
        w.set_weather(0.0, -6.0, false);
        let obs = Location::new(4.15, 1.3, 7.0);
        w.set_observer(obs);
        let mut inc = Mesh::default();
        w.mesh(obs, 150.0, 1, &mut inc);
        assert!(inc.vertices.iter().all(|v| v.coverage == [0, 0]));

        w.release_column(Location::new(2.4, 0.0, 7.0), 0.8, 1.65, Material::Snow);
        for tick in 0..25 {
            w.step(
                1.0 / 60.0,
                Controls {
                    brake: true,
                    ..Default::default()
                },
            );
            w.mesh(obs, 150.0, 1, &mut inc);
            if tick % 5 == 0 {
                let mut fresh = Mesh::default();
                w.mesh(obs, 150.0, 1, &mut fresh);
                // Match vertices by world position (modulo freelist slot permutation).
                assert_eq!(inc.anchor, fresh.anchor);
                assert_eq!(inc.vertices.len(), fresh.vertices.len());
                let mut a: Vec<_> = inc
                    .shown()
                    .iter()
                    .map(|v| (v.position[0].to_bits(), v.position[2].to_bits(), v.coverage))
                    .collect();
                let mut b: Vec<_> = fresh
                    .shown()
                    .iter()
                    .map(|v| (v.position[0].to_bits(), v.position[2].to_bits(), v.coverage))
                    .collect();
                a.sort_unstable();
                b.sort_unstable();
                assert_eq!(
                    a, b,
                    "powder tick {tick} incremental coverage diverged from fresh"
                );
            }
        }
        assert!(
            inc.vertices
                .iter()
                .any(|v| v.coverage[0] > 0 && v.coverage[1] > 0),
            "released snow pillar must produce positive coverage"
        );
    }

    #[test]
    fn dynamic_offscreen_changing_coarsened_swe_oracle() {
        // Verify that dynamically evolving SWE on coarsened patches (level >= 1,
        // offscreen from the observer) and evicted dormant archives:
        // 1. Matches full Patch::fine / Archive::point / Site::initial reference
        //    across levels 0..=6, including tile crossings.
        // 2. Keeps area mask X >= optical response Y on every vertex.
        // 3. Propagates dynamic coarsened SWE changes into an incremental Mesh so
        //    it stays bit-for-bit identical to a fresh Mesh (modulo slot order).
        let mut w = crate::divide::open(Scenario::ProvingGround, 42);
        w.set_weather(0.0, 14.0, false);

        // Place observer away from the truck and away from a remote painted snow deposit
        // so active patches sit at coarse levels (1, 2, 3) relative to the observer.
        let remote_snow = Location::new(-14.0, 0.0, 16.0);
        w.release_column(remote_snow, 1.4, 0.25, Material::Snow);
        // The land itself is at rest. This is too steep for that.
        w.release_column(Location::new(-31.0, 0.0, 29.0), 1.6, 1.8, Material::Snow);

        let mut obs = Location::at_cell(112, -128);
        w.set_observer(obs);

        let mut inc = Mesh::default();
        w.mesh(obs, 1800.0, 1, &mut inc);

        let mut saw_altered_coarse_snow = false;
        let mut saw_far_swe_evolution = false;
        let mut prev_far_swe: std::collections::HashMap<Key, f64> =
            std::collections::HashMap::new();
        let mut initial_cover_snapshot: Option<Vec<(i128, i128, [u16; 2])>> = None;
        let cover_snapshot = |m: &Mesh| {
            let mut snap: Vec<_> = m
                .shown()
                .iter()
                .map(|v| {
                    let dx = ((v.position[0] as f64 - 0.5 * CELL) / CELL).round() as i128;
                    let dz = ((v.position[2] as f64 - 0.5 * CELL) / CELL).round() as i128;
                    (m.anchor.cell[0] + dx, m.anchor.cell[1] + dz, v.coverage)
                })
                .collect();
            snap.sort_unstable();
            snap
        };

        for tick in 0..45 {
            // Move observer partway through so patches cross coarse/fine and dormant boundaries,
            // plus smooth sub-step motion in between.
            if tick == 20 {
                obs = Location::at_cell(304, -304);
                w.set_observer(obs);
            } else if tick == 32 {
                obs = Location::at_cell(112, -128);
                w.set_observer(obs);
            } else if (21..32).contains(&tick) && tick % 3 == 0 {
                obs = obs.translated([0.22, 0.0, 0.17]);
                w.set_observer(obs);
            }

            w.step(
                1.0 / 60.0,
                Controls {
                    brake: true,
                    ..Default::default()
                },
            );
            w.mesh(obs, 1800.0, 1, &mut inc);

            if tick == 0 {
                initial_cover_snapshot = Some(cover_snapshot(&inc));
            }

            if tick % 5 == 4 {
                // Track altered coarsened patches whose SWE is dynamically evolving.
                let map = &w.bed.map;
                let mut coarse_probe_cells = Vec::new();
                for t in &map.patches {
                    let sum_swe: f64 = t.data.iter().map(|c| c.env.snow_swe).sum();
                    // What slides is worked out in fine cells wherever it is.
                    let far = Location::at_cell(16 * t.key[0], 16 * t.key[1]).relative_to(obs);
                    if t.altered && far[0].hypot(far[2]) > 40. {
                        let before = prev_far_swe.insert(t.key, sum_swe);
                        saw_far_swe_evolution |=
                            before.is_some_and(|prev| (sum_swe - prev).abs() > 1e-12);
                    }
                    if t.level >= 1 && t.altered && sum_swe > 0.0 {
                        saw_altered_coarse_snow = true;
                        if coarse_probe_cells.len() < 12 {
                            coarse_probe_cells.push([t.key[0] * 16 + 3, t.key[1] * 16 + 5]);
                            coarse_probe_cells.push([t.key[0] * 16 + 15, t.key[1] * 16]);
                        }
                    }
                }
                // Also probe any dormant archived patches and virgin snow cells.
                for (dk, _) in map.dormant.iter().take(4) {
                    coarse_probe_cells.push([dk[0] * 16 + 4, dk[1] * 16 + 4]);
                }
                coarse_probe_cells.push(remote_snow.cell);

                // 1. Direct scalar-vs-full reference oracle for cover() on coarsened/dormant/virgin cells.
                for c in coarse_probe_cells {
                    let p = Location {
                        chart: 0,
                        cell: c,
                        local: [0.5 * CELL, 0.0, 0.5 * CELL],
                    };
                    let swe = map.full(c).env.snow_swe;
                    for level in 0..=6 {
                        let got = map.cover(p, level, swe);
                        let exp = ref_cover(map, p, level, swe);
                        assert!(
                            got[0] >= 0.0
                                && got[0] <= 1.0
                                && got[1] >= 0.0
                                && got[1] <= got[0] + 1e-6,
                            "tick {tick} c={c:?} L{level}: X must bound Y, got {got:?}"
                        );
                        assert!(
                            (got[0] - exp[0]).abs() <= 1e-6 && (got[1] - exp[1]).abs() <= 1e-6,
                            "tick {tick} c={c:?} L{level}: cover {got:?} != ref {exp:?}"
                        );
                    }
                }

                // 2. Full incremental vs fresh Mesh oracle (coverage + SWE bit-for-bit,
                // keyed by absolute world cell so anchor rebase differences do not mask parity).
                // A second look at a world that stands still brings the far
                // levels up to date, whose turn has not come yet.
                w.mesh(obs, 1800.0, 1, &mut inc);
                let mut fresh = Mesh::default();
                w.mesh(obs, 1800.0, 1, &mut fresh);
                assert_eq!(inc.vertices.len(), fresh.vertices.len());
                for v in &inc.shown() {
                    assert!(
                        v.coverage[0] >= v.coverage[1],
                        "tick {tick}: vertex area mask X={} < optical Y={}",
                        v.coverage[0],
                        v.coverage[1]
                    );
                }
                let world_entry = |m: &Mesh, v: &crate::Vertex| {
                    let dx = ((v.position[0] as f64 - 0.5 * CELL) / CELL).round() as i128;
                    let dz = ((v.position[2] as f64 - 0.5 * CELL) / CELL).round() as i128;
                    (
                        (m.anchor.cell[0] + dx, m.anchor.cell[1] + dz),
                        (v.coverage, v.snow_swe.to_bits()),
                    )
                };
                if tick >= 20 {
                    // After observer motion/jumps, 0.25-step hysteresis at coarse levels may keep
                    // `inc` on a prior level origin relative to `fresh`; verify bit-for-bit parity
                    // on every shared world vertex (>=95% of the clipmap).
                    let fresh_map: std::collections::HashMap<_, _> = fresh
                        .shown()
                        .iter()
                        .map(|v| world_entry(&fresh, v))
                        .collect();
                    let mut matched = 0usize;
                    for v in &inc.shown() {
                        let (k, val) = world_entry(&inc, v);
                        if let Some(&fval) = fresh_map.get(&k) {
                            matched += 1;
                            assert_eq!(
                                val, fval,
                                "tick {tick} cell {k:?}: incremental mesh diverged from fresh during smooth motion"
                            );
                        }
                    }
                    assert!(
                        matched * 100 >= inc.shown().len() * 95,
                        "tick {tick}: expected >=95% shared vertices, got {matched}/{}",
                        inc.vertices.len()
                    );
                } else {
                    let mut a: Vec<_> = inc.shown().iter().map(|v| world_entry(&inc, v)).collect();
                    let mut b: Vec<_> = fresh
                        .shown()
                        .iter()
                        .map(|v| world_entry(&fresh, v))
                        .collect();
                    a.sort_unstable();
                    b.sort_unstable();
                    assert_eq!(
                        a, b,
                        "tick {tick}: incremental mesh diverged from fresh under offscreen coarsened SWE evolution"
                    );
                }
            }
        }

        assert!(
            saw_altered_coarse_snow,
            "test must exercise altered coarsened patches (level >= 1) with snow"
        );
        assert!(
            saw_far_swe_evolution,
            "distant snow must slide while it is watched from afar"
        );

        let final_snap = cover_snapshot(&inc);
        assert_ne!(
            initial_cover_snapshot.unwrap(),
            final_snap,
            "mesh coverage must reflect dynamic offscreen snow evolution"
        );
    }

    #[test]
    #[ignore = "Release benchmark of covered mesh at a radius of 1800m and L3..L6 quadrature error"]
    fn bench_cover_r1800_and_quadrature() {
        use std::time::Instant;
        for (name, ticks, long, radius) in [
            ("long_r1500", 725, true, 1500.0),
            ("long_r1800", 725, true, 1800.0),
            ("short_r1500", 361, false, 1500.0),
            ("short_r1800", 361, false, 1800.0),
        ] {
            let mut w = crate::divide::open(Scenario::ProvingGround, 42);
            let mut mesh = Mesh::default();
            let mut obs = w.pose().position.translated([0., 0.38, 0.]);
            let mut warm = Vec::new();
            let mut late = Vec::new();
            let mut cold_ms = 0.0;
            for tick in 0..ticks {
                let ctrl = if long {
                    let t1 = tick + 1;
                    Controls {
                        tyre: if t1 < 42 {
                            TyreKind::AllTerrain
                        } else {
                            TyreKind::OffRoad
                        },
                        throttle: f64::from((56..661).contains(&t1)),
                        brake: t1 >= 667,
                        four_wheel_drive: true,
                        ..Default::default()
                    }
                } else {
                    Controls {
                        tyre: TyreKind::OffRoad,
                        throttle: if tick < 165 {
                            1.
                        } else if tick < 195 {
                            0.4
                        } else {
                            0.
                        },
                        steer: if (165..195).contains(&tick) { 0.2 } else { 0. },
                        brake: tick >= 195,
                        ..Default::default()
                    }
                };
                w.step(1. / 60., ctrl);
                let p = w.pose();
                let mut d = p.position.relative_to(obs);
                d[0] += p.velocity[0] * 8.4 * 0.009;
                d[1] += 0.38;
                d[2] += p.velocity[2] * 8.4 * 0.009;
                obs = obs.translated(d.map(|x| x * (1. - (-22_f64 / 60.).exp())));
                let t0 = Instant::now();
                w.mesh(obs, radius, 2, &mut mesh);
                let ms = t0.elapsed().as_secs_f64() * 1000.0;
                if tick == 0 {
                    cold_ms = ms;
                } else if tick > 29 {
                    warm.push(ms);
                    if (long && tick >= 550) || (!long && tick >= 200) {
                        late.push(ms);
                    }
                }
            }
            warm.sort_by(f64::total_cmp);
            late.sort_by(f64::total_cmp);
            let pct = |a: &[f64], p: usize| a[p * a.len() / 100];
            let mean = |a: &[f64]| a.iter().sum::<f64>() / a.len() as f64;
            eprintln!(
                "[{name}] cold={cold_ms:.2}ms | warm p50/p95/p99={:.3}/{:.3}/{:.3}ms | late mean/p95={:.3}/{:.3}ms",
                pct(&warm, 50),
                pct(&warm, 95),
                pct(&warm, 99),
                mean(&late),
                pct(&late, 95),
            );
        }

        // Mixed-boundary quadrature accuracy on Divide at L3..L6.
        let w = crate::divide::open(Scenario::ProvingGround, 42);
        let map = &w.bed.map;
        for level in [3usize, 4, 5, 6] {
            let half = 1_i128 << (level - 1);
            let step = 1_i128 << level;
            let mut n_mixed = 0usize;
            let mut err_x = 0.0_f64;
            let mut err_y = 0.0_f64;
            let mut max_x = 0.0_f64;
            for gz in (-12..=12).step_by(3) {
                for gx in (-12..=12).step_by(3) {
                    let cx = gx * step;
                    let cz = gz * step;
                    let mut exact_a = 0.0;
                    let mut exact_r = 0.0;
                    let w_fn = |v: i128| if v.abs() == half { 0.5 } else { 1.0 };
                    for dz in -half..=half {
                        let wz = w_fn(dz);
                        for dx in -half..=half {
                            let h = map.full([cx + dx, cz + dz]).env.snow_swe;
                            if h > 0.0 {
                                let wt = wz * w_fn(dx);
                                exact_a += wt;
                                exact_r += wt * opacity(h);
                            }
                        }
                    }
                    let den = (4 * half * half) as f64;
                    let ex = exact_a / den;
                    let ey = exact_r / den;
                    if ex <= 0.001 || ex >= 0.999 {
                        continue;
                    }
                    n_mixed += 1;
                    let cur = map.cover(
                        Location::at_cell(cx, cz),
                        level,
                        map.full([cx, cz]).env.snow_swe,
                    );
                    let dx_c = (cur[0] as f64 - ex).abs();
                    let dy_c = (cur[1] as f64 - ey).abs();
                    err_x += dx_c * dx_c;
                    err_y += dy_c * dy_c;
                    max_x = max_x.max(dx_c);
                }
            }
            if n_mixed > 0 {
                let m = n_mixed as f64;
                eprintln!(
                    "QUADRATURE L{level} ({n_mixed} mixed): RMSE=({:.4},{:.4}) maxX={:.4}",
                    (err_x / m).sqrt(),
                    (err_y / m).sqrt(),
                    max_x,
                );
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

    #[test]
    fn bare_sand_strip_projects_mass_and_optical_area_independently() {
        let mut w = crate::divide::open(Scenario::Rollover, 42);
        let mut mesh = Mesh::default();
        let p = Location::new(-5.7, 0., 0.);
        let mut reports = Vec::new();
        for case in 0..5 {
            let map = &mut w.bed.map;
            map.serial += 1;
            for i in -6i128..=6 {
                for j in -6i128..=6 {
                    let id = map.ensure(tile([i, j]), 0);
                    let patch = &mut map.patches[id];
                    let q = &mut patch.data[local([i, j])];
                    q.layer.soil = match case {
                        0 if i == 0 => [0., 0.1, 0., 0.],
                        1 if i == 0 && j == 0 => [0., 0.1, 0., 0.],
                        2 => [0.; 4],
                        3 => [0., 1e-10, 0., 0.],
                        4 if j == 0 => [0.1, 0., 0., 0.],
                        4 => [0., 0., 0.01, 0.],
                        _ => [0.; 4],
                    };
                    q.sync();
                    patch.touch(map.serial);
                }
            }
            let raw = w.sample(Location::new(CELL / 2., 0., CELL / 2.));
            w.mesh(p, 22., 0, &mut mesh);
            let v = vertex(&mesh, 0, 0);
            assert_eq!(v.soil, raw.soil.map(|h| h as f32));
            let opacity =
                |h: f64, rho: f64| -(-h * rho * 1.5 / (2648.572459187976 * 0.004)).exp_m1();
            let expected = match case {
                0 => [0., 0.5 * opacity(0.1, 1590.), 0., 0.],
                1 => [0., 0.25 * opacity(0.1, 1590.), 0., 0.],
                2 => [0.; 4],
                3 => [0., opacity(1e-10, 1590.), 0., 0.],
                _ => [
                    0.5 * opacity(0.1, 1680.),
                    0.,
                    0.5 * opacity(0.01, 1410.),
                    0.,
                ],
            };
            eprintln!(
                "strip case {case} actual {:?}, expected {expected:?}",
                v.material
            );
            reports.push((v.material, expected));
            let mut fresh = Mesh::default();
            w.mesh(p, 22., 0, &mut fresh);
            assert_eq!(vertex(&fresh, 0, 0).material, v.material);
        }
        for (actual, expected) in reports {
            for (a, b) in actual.into_iter().zip(expected) {
                assert!((a as f64 - b).abs() <= 1e-7 * b.abs(), "area {a} vs {b}");
            }
        }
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
