//! Inventory, bed-isolation, paving, momentum and galactic-address regressions
//! for external terrain edits (`Domain::release_column` and `Domain::brush`).
use oxel_ground::divide::{Divide, Scenario, open};
use oxel_ground::{Brush, CELL, Column, Controls, Domain, Location, Material, TerrainSample, Tool};
use std::f64::consts::PI;

const DT: f64 = 1. / 60.;
const AREA: f64 = CELL * CELL;

fn cell_center(x: i128, z: i128) -> Location {
    Location {
        chart: 0,
        cell: [x, z],
        local: [CELL * 0.5, 0., CELL * 0.5],
    }
}

fn assert_inventory_matches(w: &Domain, tol: f64, label: &str) {
    let inv = w.inventory();
    let d = w.diagnostics();
    assert!(d.is_finite(), "{label}: non-finite diagnostics {d:?}");
    let water_expected = d.edit_water_m3 + d.weather_m3 + d.tide_m3;
    let water_err = (inv.water_equivalent_m3() - water_expected).abs();
    assert!(
        water_err <= tol,
        "{label}: water mismatch inv={} expected={} (edit={} weather={} tide={}) err={water_err:e}",
        inv.water_equivalent_m3(),
        water_expected,
        d.edit_water_m3,
        d.weather_m3,
        d.tide_m3,
    );
    for j in 0..4 {
        let err = (inv.minerals_m3[j] - d.edit_minerals_m3[j]).abs();
        assert!(
            err <= tol,
            "{label}: mineral[{j}] mismatch inv={} edit={} err={err:e}",
            inv.minerals_m3[j],
            d.edit_minerals_m3[j],
        );
    }
}

/// Every centre of a square as finely as `w` splits it there, with its area.
fn centres(w: &Domain, anchor: [i128; 2], span: i128) -> Vec<(Location, f64)> {
    let mut out = Vec::new();
    for z in -span..=span {
        for x in -span..=span {
            let corner = Location::at_cell(anchor[0] + x, anchor[1] + z);
            let pitch = w.pitch(corner);
            let n = (CELL / pitch).round() as i32;
            for (i, j) in (0..n).flat_map(|j| (0..n).map(move |i| (i, j))) {
                let [x, z] = [i, j].map(|k| (f64::from(k) + 0.5) * pitch);
                out.push((corner.translated([x, 0., z]), pitch * pitch));
            }
        }
    }
    out
}

fn sum_bedrock(w: &Domain, anchor: [i128; 2], span: i128) -> f64 {
    centres(w, anchor, span)
        .into_iter()
        .map(|(p, area)| w.sample(p).bedrock * area)
        .sum()
}

/// The coarse cells of a square, where a tool that moves only water works.
fn snapshot_cells(w: &Domain, anchor: [i128; 2], span: i128) -> Vec<([i128; 2], TerrainSample)> {
    let cells =
        (-span..=span).flat_map(|z| (-span..=span).map(move |x| [anchor[0] + x, anchor[1] + z]));
    cells
        .map(|c| (c, w.sample(cell_center(c[0], c[1]))))
        .collect()
}

#[test]
fn release_column_tracks_all_materials_and_isolates_bed_delta() {
    let anchor = [8_i128, -12_i128];
    let at = Location::at_cell(anchor[0], anchor[1]).translated([0.04, 0., 0.09]);
    let radius = 0.65;
    let height = 0.42;
    let cylinder = PI * radius * radius * height;
    let span = (radius / CELL).ceil() as i128 + 3;

    for material in [
        Material::Gravel,
        Material::Sand,
        Material::Dirt,
        Material::Mud,
        Material::Snow,
        Material::Asphalt,
    ] {
        let mut w = open(Scenario::ProvingGround, 42);
        let bed0 = sum_bedrock(&w, anchor, span);
        let virgin = open(Scenario::ProvingGround, 42);

        w.release_column(at, radius, height, material);

        let inv = w.inventory();
        let d = w.diagnostics();
        assert_inventory_matches(&w, 1e-11, &format!("release {material:?}"));
        let bed_delta = sum_bedrock(&w, anchor, span) - bed0;
        assert!(
            (bed_delta - d.edit_rock_m3).abs() < 1e-11,
            "{material:?}: bed_delta={bed_delta} vs edit_rock_m3={}",
            d.edit_rock_m3
        );

        match material {
            Material::Gravel | Material::Sand | Material::Dirt | Material::Mud => {
                let idx = material as usize - 1;
                assert!(
                    (d.edit_minerals_m3[idx] - cylinder).abs() < 1e-10,
                    "{material:?}: mineral volume {} vs cylinder {cylinder}",
                    d.edit_minerals_m3[idx]
                );
                for (j, &vol) in d.edit_minerals_m3.iter().enumerate() {
                    if j != idx {
                        assert_eq!(vol, 0., "{material:?} leaked into lane {j}");
                    }
                }
                assert_eq!(d.edit_water_m3, 0.);
                assert_eq!(d.edit_rock_m3, 0.);
                assert!(bed_delta.abs() < 1e-12);
            }
            Material::Snow => {
                let expected_swe = 0.15 * cylinder;
                assert!(
                    (d.edit_water_m3 - expected_swe).abs() < 1e-10,
                    "snow swe {} vs {expected_swe}",
                    d.edit_water_m3
                );
                assert_eq!(d.edit_minerals_m3, [0.; 4]);
                assert_eq!(d.edit_rock_m3, 0.);
                assert!(
                    (inv.snow_swe_m3 - d.edit_water_m3).abs() < 1e-12,
                    "snow swe inv={} vs edit={}",
                    inv.snow_swe_m3,
                    d.edit_water_m3
                );
            }
            Material::Asphalt => {
                // Paving over soil-covered terrain must put bare asphalt on top,
                // leave no active granular layer, and report negative minerals + positive bed delta.
                let mut sealed_minerals = [0.; 4];
                let mut touched = 0usize;
                for (c, area) in centres(&w, anchor, span) {
                    let (old, now) = (virgin.sample(c), w.sample(c));
                    if now.asphalt > 0.5 {
                        touched += 1;
                        assert_eq!(now.asphalt, 1., "paved cell {:?} asphalt", c);
                        assert_eq!(now.substrate, [1., 0.], "paved cell {:?} substrate", c);
                        assert_eq!(now.overburden, 0., "paved cell {:?} retained loose soil", c);
                        assert_eq!(now.soil, [0.; 4], "paved cell {:?} retained soil stocks", c);
                        assert_eq!(now.snow, 0., "paved cell {:?} retained snow", c);
                        assert_eq!(now.dominant(), Material::Asphalt);
                        for j in 0..4 {
                            sealed_minerals[j] += old.soil[j] * area;
                        }
                    }
                }
                assert!(touched > 0);
                // The pavement lies on top of the soil that it seals.
                let (old, now) = (virgin.sample(at), w.sample(at));
                assert!(
                    (now.height - old.height - height).abs() < 0.01,
                    "{} to {} m",
                    old.height,
                    now.height
                );
                for j in 0..4 {
                    // The finer cells continue the ground around them, and
                    // the shares of its minerals change from cell to cell.
                    assert!(
                        (d.edit_minerals_m3[j] + sealed_minerals[j]).abs()
                            < 0.02 * sealed_minerals[j] + 1e-11,
                        "asphalt mineral[{j}] edit={} expected -{}",
                        d.edit_minerals_m3[j],
                        sealed_minerals[j]
                    );
                }
                assert!(d.edit_rock_m3 > cylinder);
            }
        }
    }
}

#[test]
fn brush_tools_track_water_snow_liquid_pore_water_minerals_grade_and_blast() {
    // 1. PourWater conserves horizontal momentum (added water at rest) and tracks edit_water_m3.
    {
        let mut w = open(Scenario::DamBreak, 42);
        let target = Location::new(0., 0., 2.5);
        for _ in 0..10 {
            w.step(
                DT,
                Controls {
                    brake: true,
                    ..Default::default()
                },
            );
        }
        let anchor = target.cell;
        let span = 8_i128;
        let before = snapshot_cells(&w, anchor, span);
        let p_before: [f64; 2] = before.iter().fold([0.; 2], |mut acc, (_, s)| {
            acc[0] += s.water * s.flow[0] * AREA;
            acc[1] += s.water * s.flow[1] * AREA;
            acc
        });
        assert!(
            p_before[0].hypot(p_before[1]) > 1e-4,
            "expected flowing water before pour"
        );

        let d0 = w.diagnostics();
        w.brush(
            target,
            Brush {
                tool: Tool::PourWater,
                radius: 0.7,
                strength: 3.0,
                ..Default::default()
            },
            DT,
        );
        assert_inventory_matches(&w, 1e-10, "PourWater on DamBreak");
        let d1 = w.diagnostics();
        assert!(d1.edit_water_m3 > d0.edit_water_m3);
        assert_eq!(d1.edit_minerals_m3, [0.; 4]);
        assert_eq!(d1.edit_rock_m3, 0.);

        let after = snapshot_cells(&w, anchor, span);
        let p_after: [f64; 2] = after.iter().fold([0.; 2], |mut acc, (_, s)| {
            acc[0] += s.water * s.flow[0] * AREA;
            acc[1] += s.water * s.flow[1] * AREA;
            acc
        });
        assert!(
            (p_after[0] - p_before[0]).abs() < 1e-11 && (p_after[1] - p_before[1]).abs() < 1e-11,
            "PourWater altered water momentum: {p_before:?} -> {p_after:?}"
        );
    }

    // 2. Drive tool is a no-op.
    {
        let mut w = open(Scenario::ProvingGround, 42);
        let inv0 = w.inventory();
        w.brush(
            Location::new(2., 0., 2.),
            Brush {
                tool: Tool::Drive,
                radius: 1.0,
                strength: 5.0,
                ..Default::default()
            },
            DT,
        );
        assert_eq!(w.inventory(), inv0);
        let d = w.diagnostics();
        assert_eq!(d.edit_water_m3, 0.);
        assert_eq!(d.edit_minerals_m3, [0.; 4]);
        assert_eq!(d.edit_rock_m3, 0.);
    }

    // 3. Excavate removes snow SWE, snow_liquid, soil, and pore_water with exact signed debits.
    {
        let mut w = Domain::new_with_pickup(Divide::new(Scenario::SandcastleCoast, 42).in_air(16.));
        // SandcastleCoast starts with saturated beach pores (pore_water > 0) at warm temperature (16 C).
        let site = Location::new(4.0, 0., -2.0);
        w.release_column(site, 0.9, 0.35, Material::Snow);
        assert_inventory_matches(&w, 1e-11, "before warm melt");
        // Step briefly in warm air so snow develops nonzero retained snow_liquid.
        for _ in 0..8 {
            w.step(
                DT,
                Controls {
                    brake: true,
                    ..Default::default()
                },
            );
        }
        let inv_mid = w.inventory();
        assert!(
            inv_mid.snow_swe_m3 > 0.,
            "expected snow SWE before excavate"
        );
        assert!(
            inv_mid.snow_liquid_m3 > 0.,
            "expected snow liquid before excavate"
        );
        assert_inventory_matches(&w, 1e-10, "after warm melt before excavate");

        let d_before = w.diagnostics();
        let bed0 = sum_bedrock(&w, site.cell, 10);
        w.brush(
            site,
            Brush {
                tool: Tool::Excavate,
                radius: 0.85,
                strength: 12.0,
                ..Default::default()
            },
            0.05,
        );
        let d_after = w.diagnostics();
        let inv_after = w.inventory();
        assert!(
            d_after.edit_water_m3 < d_before.edit_water_m3,
            "Excavate did not debit water/snow/pore inventory: {} -> {}",
            d_before.edit_water_m3,
            d_after.edit_water_m3
        );
        assert!(
            inv_after.pore_m3 < inv_mid.pore_m3,
            "Excavate should debit pore water removed with excavated saturated soil: {} -> {}",
            inv_mid.pore_m3,
            inv_after.pore_m3
        );
        assert!(
            d_after.edit_minerals_m3.iter().sum::<f64>() < 0.,
            "Excavate did not debit excavated minerals: {:?}",
            d_after.edit_minerals_m3
        );
        assert_eq!(d_after.edit_rock_m3, 0.);
        assert_eq!(sum_bedrock(&w, site.cell, 10) - bed0, 0.);
        assert_inventory_matches(&w, 1e-10, "after Excavate");

        // Stepping after excavate must stay conserved (no unexpelled excess pore surge or drift).
        for _ in 0..10 {
            w.step(
                DT,
                Controls {
                    brake: true,
                    ..Default::default()
                },
            );
        }
        assert_inventory_matches(&w, 1e-9, "after post-Excavate steps");
    }

    // 4. Grade conserves minerals, water (including pore water), and leaves rock delta zero.
    {
        let mut w = open(Scenario::SandcastleCoast, 42);
        let site = Location::new(3.0, 0., 1.0);
        w.release_column(site.translated([0.4, 0., 0.]), 0.5, 0.6, Material::Sand);
        w.brush(
            site,
            Brush {
                tool: Tool::PourWater,
                radius: 0.9,
                strength: 2.0,
                ..Default::default()
            },
            0.05,
        );
        for _ in 0..6 {
            w.step(
                DT,
                Controls {
                    brake: true,
                    ..Default::default()
                },
            );
        }
        let d_before = w.diagnostics();
        let bed0 = sum_bedrock(&w, site.cell, 12);
        for _ in 0..5 {
            w.brush(
                site,
                Brush {
                    tool: Tool::Grade,
                    radius: 1.0,
                    strength: 6.0,
                    ..Default::default()
                },
                0.05,
            );
        }
        let d_after = w.diagnostics();
        assert_eq!(d_after.edit_minerals_m3, d_before.edit_minerals_m3);
        assert_eq!(d_after.edit_water_m3, d_before.edit_water_m3);
        assert_eq!(d_after.edit_rock_m3, 0.);
        assert!((sum_bedrock(&w, site.cell, 12) - bed0).abs() < 1e-12);
        assert_inventory_matches(&w, 1e-9, "after Grade on wet slope");

        // Grading a flat bare-asphalt region must be a clean no-op with zero loss.
        let mut flat = open(Scenario::Rollover, 42);
        let pad = Location::new(0., 0., -4.);
        let d0 = flat.diagnostics();
        flat.brush(
            pad,
            Brush {
                tool: Tool::Grade,
                radius: 0.9,
                strength: 4.0,
                ..Default::default()
            },
            0.05,
        );
        assert_eq!(flat.diagnostics().edit_minerals_m3, d0.edit_minerals_m3);
        assert_eq!(flat.diagnostics().edit_water_m3, d0.edit_water_m3);
        assert_eq!(flat.diagnostics().edit_rock_m3, d0.edit_rock_m3);
        assert_inventory_matches(&flat, 1e-11, "after Grade on bare asphalt");
    }

    // 5. Blast counts ejected particles once (internal relocation, zero external mineral/water edit).
    {
        let mut w = open(Scenario::QuarryDig, 42);
        let site = Location::new(1.0, 0., 7.0);
        // Wet the mound first so pore_water > 0 is also exercised during Blast.
        w.brush(
            site,
            Brush {
                tool: Tool::PourWater,
                radius: 0.9,
                strength: 3.0,
                ..Default::default()
            },
            0.05,
        );
        for _ in 0..10 {
            w.step(
                DT,
                Controls {
                    brake: true,
                    ..Default::default()
                },
            );
        }
        let d_before = w.diagnostics();
        let bed0 = sum_bedrock(&w, site.cell, 12);

        w.brush(
            site,
            Brush {
                tool: Tool::Blast,
                radius: 0.75,
                strength: 4.0,
                ..Default::default()
            },
            0.05,
        );
        let d_after = w.diagnostics();
        assert_eq!(
            d_after.edit_minerals_m3, d_before.edit_minerals_m3,
            "Blast must not debit or double-count ejected particles"
        );
        assert_eq!(
            d_after.edit_water_m3, d_before.edit_water_m3,
            "Blast must conserve water when pores are disturbed"
        );
        assert_eq!(d_after.edit_rock_m3, 0.);
        assert!((sum_bedrock(&w, site.cell, 12) - bed0).abs() < 1e-12);
        assert_inventory_matches(&w, 1e-10, "immediately after Blast");

        let mut peak_particles = 0usize;
        for _ in 0..90 {
            w.step(
                DT,
                Controls {
                    brake: true,
                    ..Default::default()
                },
            );
            peak_particles = peak_particles.max(w.particles().len());
            assert_inventory_matches(&w, 1e-9, "during/after Blast flight");
        }
        assert!(peak_particles > 0, "Blast did not launch airborne clods");
    }
}

#[test]
fn repeated_paving_and_subsequent_loose_cover_preserve_backing_contact_and_inventory() {
    let mut w = open(Scenario::ProvingGround, 42);
    let pad = Location::new(3.5, 0., -3.0);
    let anchor = pad.cell;
    let span = 12_i128;

    // Prepare layered overburden: natural soil + added snow + water infiltration (pore_water > 0).
    w.brush(
        pad,
        Brush {
            tool: Tool::PourWater,
            radius: 1.0,
            strength: 2.0,
            ..Default::default()
        },
        0.04,
    );
    for _ in 0..8 {
        w.step(
            DT,
            Controls {
                brake: true,
                ..Default::default()
            },
        );
    }
    w.release_column(pad, 0.9, 0.20, Material::Snow);
    assert_inventory_matches(&w, 1e-10, "prepared site before paving");

    let bed0 = sum_bedrock(&w, anchor, span);
    let pre_pave_center = w.sample(cell_center(anchor[0], anchor[1]));
    assert!(
        pre_pave_center.overburden > 0.1,
        "expected pre-existing loose soil"
    );
    assert!(pre_pave_center.snow > 0.1, "expected pre-existing snow");

    // 1. First paving lift over soil + snow + pore water.
    let lift1 = 0.15;
    w.release_column(pad, 0.95, lift1, Material::Asphalt);
    assert_inventory_matches(&w, 1e-10, "after first paving");
    let d1 = w.diagnostics();
    let bed1 = sum_bedrock(&w, anchor, span);
    assert!((bed1 - bed0 - d1.edit_rock_m3).abs() < 1e-10);
    assert!(
        d1.edit_minerals_m3.iter().sum::<f64>() < 0.,
        "first paving should debit sealed overburden: {:?}",
        d1.edit_minerals_m3
    );

    let paved1 = w.sample(cell_center(anchor[0], anchor[1]));
    assert_eq!(paved1.asphalt, 1.);
    assert_eq!(paved1.substrate, [1., 0.]);
    assert_eq!(paved1.overburden, 0.);
    assert_eq!(paved1.soil, [0.; 4]);
    assert_eq!(paved1.snow, 0.);
    assert_eq!(paved1.dominant(), Material::Asphalt);
    assert!(
        (paved1.bedrock - (pre_pave_center.bedrock + pre_pave_center.overburden + lift1)).abs()
            < 1e-12,
        "paving should sit on top of mineral surface + lift: {} vs {}",
        paved1.bedrock,
        pre_pave_center.bedrock + pre_pave_center.overburden + lift1
    );

    // 2. Repeated paving on already bare asphalt: only bed rises; minerals & water edits unchanged.
    let lift2 = 0.12;
    w.release_column(pad, 0.70, lift2, Material::Asphalt);
    assert_inventory_matches(&w, 1e-10, "after repeated paving");
    let d2 = w.diagnostics();
    let bed2 = sum_bedrock(&w, anchor, span);
    assert_eq!(d2.edit_minerals_m3, d1.edit_minerals_m3);
    assert_eq!(d2.edit_water_m3, d1.edit_water_m3);
    assert!((bed2 - bed0 - d2.edit_rock_m3).abs() < 1e-10);
    let expected_lift2 = PI * 0.70_f64.powi(2) * lift2;
    assert!(
        ((d2.edit_rock_m3 - d1.edit_rock_m3) - expected_lift2).abs() < 1e-10,
        "repeated bare paving rock delta {} vs {expected_lift2}",
        d2.edit_rock_m3 - d1.edit_rock_m3
    );
    let paved2 = w.sample(cell_center(anchor[0], anchor[1]));
    assert_eq!(paved2.asphalt, 1.);
    assert_eq!(paved2.substrate, [1., 0.]);
    assert_eq!(paved2.overburden, 0.);
    assert_eq!(paved2.dominant(), Material::Asphalt);
    assert!((paved2.bedrock - (paved1.bedrock + lift2)).abs() < 1e-12);

    // 3. Cover bare asphalt with new loose sand (PourSoil brush) and verify backing + contact!
    let d_before_cover = w.diagnostics();
    w.brush(
        pad,
        Brush {
            tool: Tool::PourSoil,
            material: Material::Sand,
            radius: 0.75,
            strength: 4.0,
            moisture: 0.15,
        },
        0.05,
    );
    assert_inventory_matches(&w, 1e-10, "after covering bare asphalt with sand");
    let d3 = w.diagnostics();
    assert_eq!(d3.edit_rock_m3, d_before_cover.edit_rock_m3);
    assert!(d3.edit_minerals_m3[1] > d_before_cover.edit_minerals_m3[1]);

    let covered = w.sample(cell_center(anchor[0], anchor[1]));
    assert_eq!(
        covered.asphalt, 0.,
        "covered asphalt must expose loose sand to contact"
    );
    assert_eq!(
        covered.substrate,
        [1., 0.],
        "loose material on pavement must retain hard continuous pavement backing"
    );
    assert!(covered.overburden > 0.05);
    assert_eq!(covered.bedrock, paved2.bedrock);
    assert_eq!(covered.dominant(), Material::Sand);

    // Drive/settle truck wheels on a wide paved-then-covered patch vs bare paved patch to verify contact.
    let mut bare_world = open(Scenario::ProvingGround, 42);
    let test_spot = Location::new(0.0, 0., -4.0);
    bare_world.release_column(test_spot, 3.5, 0.2, Material::Asphalt);
    let mut covered_world = open(Scenario::ProvingGround, 42);
    covered_world.release_column(test_spot, 3.5, 0.2, Material::Asphalt);
    covered_world.release_column(test_spot, 3.5, 0.15, Material::Sand);

    bare_world.relocate(test_spot, 0.);
    covered_world.relocate(test_spot, 0.);
    for _ in 0..45 {
        bare_world.step(
            DT,
            Controls {
                brake: true,
                ..Default::default()
            },
        );
        covered_world.step(
            DT,
            Controls {
                brake: true,
                ..Default::default()
            },
        );
    }
    for wheel in bare_world.pose().wheels {
        assert!(wheel.grounded);
        assert_eq!(wheel.material, Material::Asphalt);
        assert_eq!(wheel.sinkage, 0.);
    }
    for wheel in covered_world.pose().wheels {
        assert!(wheel.grounded);
        assert_eq!(wheel.material, Material::Sand);
        assert!(
            wheel.sinkage > 0.,
            "wheel on sand-covered pavement should sink into sand"
        );
    }
    assert_inventory_matches(&bare_world, 1e-9, "bare paved contact");
    assert_inventory_matches(&covered_world, 1e-9, "covered paved contact");

    // 4. Re-paving over the sand-covered asphalt seals the new sand away again.
    let lift3 = 0.08;
    w.release_column(pad, 0.85, lift3, Material::Asphalt);
    assert_inventory_matches(&w, 1e-10, "after re-paving over covered asphalt");
    let repaved = w.sample(cell_center(anchor[0], anchor[1]));
    assert_eq!(repaved.asphalt, 1.);
    assert_eq!(repaved.substrate, [1., 0.]);
    assert_eq!(repaved.overburden, 0.);
    assert_eq!(repaved.dominant(), Material::Asphalt);
    let bed3 = sum_bedrock(&w, anchor, span);
    assert!((bed3 - bed0 - w.diagnostics().edit_rock_m3).abs() < 1e-10);
}

#[test]
fn signed_galactic_2_pow_90_crossing_edits_step_and_eviction_conserve_inventory() {
    let sites = [
        // Straddling negative 2^90 tile boundary (cell & 15 == 15 -> 0).
        Location::at_cell(-(1_i128 << 90) - 1, (1_i128 << 90) - 1).translated([0.11, 0., 0.03]),
        // Straddling positive 2^90 tile boundary with opposite sign axes.
        Location::at_cell((1_i128 << 90) - 1, -(1_i128 << 90) - 1).translated([0.02, 0., 0.12]),
        // Straddling signed zero origin boundary (-1 -> 0).
        Location::at_cell(-1, -1).translated([0.07, 0., 0.07]),
    ];

    let mut w = open(Scenario::ProvingGround, 42);
    let mut expected_rock = 0.;

    for (k, &at) in sites.iter().enumerate() {
        let span = 12_i128;
        let bed_before = sum_bedrock(&w, at.cell, span);

        w.release_column(at, 0.55, 0.35, Material::Sand);
        w.release_column(at.translated([0.65, 0., 0.]), 0.45, 0.25, Material::Snow);
        w.brush(
            at.translated([-0.35, 0., 0.35]),
            Brush {
                tool: Tool::PourWater,
                radius: 0.55,
                strength: 4.0,
                ..Default::default()
            },
            0.05,
        );
        w.brush(
            at.translated([0.2, 0., -0.3]),
            Brush {
                tool: Tool::PourSoil,
                material: Material::Asphalt,
                radius: 0.45,
                strength: 2.0,
                ..Default::default()
            },
            0.05,
        );
        w.brush(
            at.translated([0.0, 0., 0.4]),
            Brush {
                tool: Tool::Excavate,
                radius: 0.4,
                strength: 3.0,
                ..Default::default()
            },
            0.05,
        );
        w.brush(
            at,
            Brush {
                tool: Tool::Grade,
                radius: 0.7,
                strength: 4.0,
                ..Default::default()
            },
            0.05,
        );
        w.brush(
            at.translated([-0.1, 0., -0.1]),
            Brush {
                tool: Tool::Blast,
                radius: 0.45,
                strength: 3.0,
                ..Default::default()
            },
            0.05,
        );

        let bed_after = sum_bedrock(&w, at.cell, span);
        expected_rock += bed_after - bed_before;
        assert_inventory_matches(&w, 1e-10, &format!("galactic site {k} immediate"));
        assert!(
            (w.diagnostics().edit_rock_m3 - expected_rock).abs() < 1e-10,
            "galactic site {k} rock delta {} vs {expected_rock}",
            w.diagnostics().edit_rock_m3
        );
    }

    // Advance dynamics & airborne clods across all three signed sites.
    for _ in 0..30 {
        w.step(
            DT,
            Controls {
                brake: true,
                ..Default::default()
            },
        );
    }
    assert_inventory_matches(&w, 1e-9, "galactic sites after dynamics");

    // Force remote eviction into dormant Archive by relocating observer & truck far away,
    // wait for tiles to sleep, then verify archived inventory still matches Diagnostics.
    let remote = Location::at_cell(1_i128 << 95, -(1_i128 << 94));
    w.relocate(remote, 0.);
    w.set_observer(remote);
    for _ in 0..10 {
        w.step(
            DT,
            Controls {
                brake: true,
                ..Default::default()
            },
        );
    }
    assert_inventory_matches(&w, 1e-9, "galactic sites after remote relocation");
}

#[test]
fn rain_suspended_sediment_and_dynamic_movement_after_tools_stay_conserved() {
    let mut w = open(Scenario::DamBreak, 42);
    // Warm rain so precipitation falls as liquid water and adds to weather_m3.
    w.set_weather(0.015, 14.0, false);

    // Let the dam-break wave mobilize bed minerals into suspended sediment.
    let mut peak_sediment = 0_f64;
    for _ in 0..30 {
        w.step(
            DT,
            Controls {
                brake: true,
                ..Default::default()
            },
        );
        let s: f64 = w.inventory().sediment_m3.iter().sum();
        peak_sediment = peak_sediment.max(s);
    }
    assert!(
        peak_sediment > 1e-6,
        "expected nonzero suspended sediment in DamBreak"
    );
    assert_inventory_matches(&w, 1e-9, "DamBreak rain before tools");

    // Apply tools directly into the active turbid channel!
    let channel = Location::new(0., 0., 4.0);
    let susp_before: f64 = w.inventory().sediment_m3.iter().sum();
    assert!(
        susp_before > 1e-6,
        "expected active suspended sediment before tools"
    );
    let bed0 = sum_bedrock(&w, channel.cell, 14);
    w.brush(
        channel,
        Brush {
            tool: Tool::PourWater,
            radius: 0.7,
            strength: 4.0,
            ..Default::default()
        },
        0.05,
    );
    assert!(
        (w.inventory().sediment_m3.iter().sum::<f64>() - susp_before).abs() < 1e-12,
        "PourWater must preserve suspended sediment"
    );
    w.release_column(
        channel.translated([0.5, 0., 0.]),
        0.55,
        0.45,
        Material::Sand,
    );
    w.release_column(
        channel.translated([-0.5, 0., 0.5]),
        0.45,
        0.25,
        Material::Snow,
    );
    w.brush(
        channel.translated([0.0, 0., -0.6]),
        Brush {
            tool: Tool::PourSoil,
            material: Material::Asphalt,
            radius: 0.55,
            strength: 3.0,
            ..Default::default()
        },
        0.05,
    );
    assert!(
        (w.inventory().sediment_m3.iter().sum::<f64>() - susp_before).abs() < 1e-12,
        "paving under turbid water must preserve suspended sediment"
    );
    w.brush(
        channel.translated([0.3, 0., 0.6]),
        Brush {
            tool: Tool::Excavate,
            radius: 0.5,
            strength: 4.0,
            ..Default::default()
        },
        0.05,
    );
    assert!(
        (w.inventory().sediment_m3.iter().sum::<f64>() - susp_before).abs() < 1e-12,
        "Excavate must preserve suspended sediment"
    );
    w.brush(
        channel,
        Brush {
            tool: Tool::Grade,
            radius: 0.9,
            strength: 5.0,
            ..Default::default()
        },
        0.05,
    );
    w.brush(
        channel.translated([0.4, 0., -0.2]),
        Brush {
            tool: Tool::Blast,
            radius: 0.5,
            strength: 4.0,
            ..Default::default()
        },
        0.05,
    );

    assert_inventory_matches(&w, 1e-9, "immediately after tools in turbid rain channel");
    let bed_delta = sum_bedrock(&w, channel.cell, 14) - bed0;
    assert!(
        (bed_delta - w.diagnostics().edit_rock_m3).abs() < 1e-9,
        "channel bed delta {bed_delta} vs edit_rock_m3={}",
        w.diagnostics().edit_rock_m3
    );

    // Continue rain, wave propagation, sediment transport, soil slumping and clod landing.
    let mut peak_particles = 0usize;
    for _ in 0..45 {
        w.step(
            DT,
            Controls {
                brake: true,
                ..Default::default()
            },
        );
        peak_particles = peak_particles.max(w.particles().len());
        peak_sediment = peak_sediment.max(w.inventory().sediment_m3.iter().sum());
        assert_inventory_matches(&w, 1e-8, "post-tool rain and dynamic movement");
    }
    let d = w.diagnostics();
    assert!(d.weather_m3 > 0., "expected rain accumulation");
    assert!(d.transferred_m3 > 0., "expected fluid transport");
    assert!(d.moved_soil_m3 > 0., "expected granular movement");
    assert!(peak_particles > 0, "expected airborne blast particles");
    assert!(peak_sediment > 1e-6, "expected suspended sediment");
}

/// What is in a closed box stays in it, also where a wall runs through a tile.
#[test]
fn nothing_passes_the_walls_of_a_box() {
    let tank = |[x, _z]: [f64; 2]| Column {
        height: if x < -1. { 1.5 } else { 0. },
        soil: [0., if x < -1. { 1.5 } else { 0. }, 0., 0.],
        water_level: (x > 1.).then_some(0.6),
        ..Column::default()
    };
    let mut world = Domain::new_box(tank, [[-3., -0.7], [3., 0.7]]);
    let outside = [
        Location::new(-3.2, 0., 0.),
        Location::new(3.2, 0., 0.),
        Location::new(0., 0., 0.9),
    ];
    let before = outside.map(|p| world.sample(p));
    let start = world.inventory();
    for _ in 0..240 {
        world.step_empty(1. / 60., Location::ZERO);
    }
    let foot = world.sample(Location::new(-0.6, 0., 0.));
    assert!(
        foot.soil[1] > 0.1,
        "the wall of sand did not fall: {foot:?}"
    );
    assert_eq!(
        before.map(|s| (s.height, s.liquid)),
        outside
            .map(|p| world.sample(p))
            .map(|s| (s.height, s.liquid))
    );
    let end = world.inventory();
    assert!(
        (end.minerals_m3[1] - start.minerals_m3[1]).abs() < 1e-9,
        "{start:?} became {end:?}"
    );
    assert!(
        (end.water_equivalent_m3() - start.water_equivalent_m3()).abs() < 1e-9,
        "{start:?} became {end:?}"
    );
}

#[test]
fn soil_that_lands_beyond_a_wall_stays_there() {
    let bed = |_: [f64; 2]| Column {
        soil: [0., 0.3, 0., 0.],
        ..Column::default()
    };
    let mut world = Domain::new_box(bed, [[-0.7; 2], [0.7; 2]]);
    let pour = Brush {
        tool: Tool::PourSoil,
        material: Material::Sand,
        radius: 0.3,
        strength: 1.,
        moisture: 0.,
    };
    let beyond = Location::new(1.2, 0., 0.);
    let before = world.sample(beyond).height;
    for _ in 0..30 {
        world.brush(beyond, pour, 1. / 60.);
        world.step_empty(1. / 60., Location::ZERO);
    }
    assert!(world.sample(beyond).height > before + 0.1);
}

/// Grass stands where nobody dug, is gone where somebody did, and lies under what is
/// tipped on it, near by and in the picture of coarse cells.
#[test]
fn digging_and_tipping_take_the_grass_away() {
    let turf = [0.5, 0.1, 0.2, 0.1];
    let mut w = Domain::new_empty(move |_: [f64; 2]| Column {
        soil: [0., 0., 0.6, 0.],
        turf,
        crowns: 0.4,
        ..Column::default()
    });
    let far = Location::new(9., 0., 9.);
    let [pit, heap] = [Location::ZERO, Location::new(4., 0., 0.)];
    let grass = |w: &Domain, at: Location| w.sample(at).turf;
    let near = |a: [f64; 4], b: [f64; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01);
    for _ in 0..30 {
        for (tool, at) in [(Tool::Excavate, pit), (Tool::PourSoil, heap)] {
            w.brush(
                at,
                Brush {
                    tool,
                    radius: 0.8,
                    strength: 0.6,
                    material: Material::Dirt,
                    ..Default::default()
                },
                DT,
            );
        }
        w.step_empty(DT, Location::ZERO);
    }
    assert!(near(grass(&w, far), turf), "{:?}", grass(&w, far));
    assert!((w.sample(far).crowns - 0.4).abs() < 1e-9);
    for at in [pit, heap] {
        assert!(near(grass(&w, at), [0.; 4]), "{:?}", grass(&w, at));
    }
    // Between them it is whole again two metres away.
    assert!(near(grass(&w, Location::new(2., 0., 2.5)), turf));
}

/// A blade that levels a slope leaves no grass on what it has cut, nor under what it has
/// laid down, and a road leaves neither grass nor trees, also in the finer cells that a car
/// has made of the ground.
#[test]
fn a_blade_and_a_road_take_the_plants_away() {
    let turf = [0.6, 0., 0., 0.];
    let start = |slope: f64| {
        let mut w = Domain::new_with_pickup(move |[x, _]: [f64; 2]| Column {
            height: slope * x,
            soil: [0., 0., 0.1, 0.],
            turf,
            crowns: 0.7,
            ..Column::default()
        });
        (0..30).for_each(|_| w.step(DT, Controls::default()));
        w
    };
    let brush = |tool, radius| Brush {
        tool,
        radius,
        strength: 5.,
        material: Material::Asphalt,
        ..Default::default()
    };
    let mut w = start(0.3);
    let at = Location::new(6., 0., 6.);
    (0..60).for_each(|_| w.brush(at, brush(Tool::Grade, 1.5), DT));
    for x in [-0.8, 0.8] {
        let there = w.sample(at.translated([x, 0., 0.]));
        assert!(there.turf[0] < 0.1, "{x}: {:?}", there.turf);
    }
    let mut w = start(0.);
    let under = Location::ZERO;
    w.brush(under, brush(Tool::PourSoil, 3.), DT);
    // What the wheels do afterwards goes from the finer cells to the coarse ones.
    (0..30).for_each(|_| w.step(DT, Controls::default()));
    for x in [-1.5, -0.7, 0., 0.7, 1.5] {
        let there = w.sample(under.translated([x, 0., 0.3]));
        assert!(
            there.turf == [0.; 4] && there.crowns == 0.,
            "{x}: {:?} {}",
            there.turf,
            there.crowns
        );
    }
}
