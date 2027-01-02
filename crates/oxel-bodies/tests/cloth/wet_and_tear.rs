//! Integration tests for wet cloth hydrodynamics, realistic fabric tearing with ragged
//! zero-pop `Net::sync` splits, and walker Slice 2 garment helpers (`Sheet::skirt`,
//! `Sheet::hood`, `Pin::fixed_blended`, `Rig::from_capsules`, wet/damped `Strands`).
use glam::{DQuat, DVec3, Vec3A};
use oxel_bodies::cloth::{
    Cloth, Clothes, Fabric, Form, Frame, Net, Outfit, OutfitEnv, OutfitLod, OutfitSpec, Pin, Rig,
    Sheet, Solid, StrandSpec, Strands, Weave, garment::standing_person_frames,
};
use oxel_ground::{Column, Domain, Location};

const DT: f32 = 1. / 60.;
const MOST: f32 = 1. / 240.;
const G: Vec3A = Vec3A::new(0., -9.81, 0.);

/// Checks that no edge of an intact cell crosses any other intact triangle.
fn crossed_intact(cloth: &Cloth) -> usize {
    let sides = cloth.intact_triangles();
    let mut edges: Vec<[usize; 2]> = sides
        .iter()
        .flat_map(|t| {
            [(0, 1), (1, 2), (2, 0)]
                .map(|(a, b)| [t[a].min(t[b]) as usize, t[a].max(t[b]) as usize])
        })
        .collect();
    edges.sort_unstable();
    edges.dedup();
    let boxes: Vec<_> = sides
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|k| cloth.x[k as usize]);
            (a.min(b).min(c), a.max(b).max(c), *t)
        })
        .collect();
    let mut count = 0;
    for e in edges {
        let [a, b] = e.map(|k| cloth.x[k]);
        let (lo, hi) = (a.min(b), a.max(b));
        for (tlo, thi, t) in &boxes {
            if thi.cmplt(lo).any()
                || tlo.cmpgt(hi).any()
                || t.iter().any(|&k| e.contains(&(k as usize)))
            {
                continue;
            }
            let [c, d, f] = t.map(|k| cloth.x[k as usize]);
            let side = |p: DVec3| (d - c).cross(f - c).dot(p - c);
            let round = |u: DVec3, v: DVec3| (b - a).cross(u - a).dot(v - a);
            let turns = [round(c, d), round(d, f), round(f, c)];
            let through = turns.iter().all(|t| *t > 0.) || turns.iter().all(|t| *t < 0.);
            count += usize::from(side(a) * side(b) < 0. && through);
        }
    }
    count
}

#[test]
fn wet_cotton_droops_heavier_than_dry_and_interpolates_wetness() {
    let f = Fabric::cotton();
    let make = |soak: f32| {
        let cut = Weave::new(Sheet::rectangle([11, 11], 0.08, &f), f);
        let mut c = Cloth::new(cut, |p| DVec3::new(p.x, 1.2 - p.y, 0.));
        c.air.density = 1.2;
        c.air.wind.z.fill(3.8);
        if soak > 0. {
            c.soak(soak);
        }
        let mut post = [Solid::fixed(Form::None, DVec3::ZERO)];
        for i in 0..11 {
            let k = c.weave.at(i, 0);
            c.pins.push(Pin::fixed(k, 0, c.x[k].as_vec3a()));
        }
        for _ in 0..180 {
            c.tick(DT, MOST, G, &mut post);
        }
        c
    };
    let dry = make(0.);
    let wet = make(1.0);
    let dry_tip_y = dry.x[dry.weave.at(5, 10)].y;
    let wet_tip_y = wet.x[wet.weave.at(5, 10)].y;
    assert!(
        wet_tip_y < dry_tip_y - 0.04,
        "soaked cotton should hang lower in a 3.8 m/s breeze (wet={wet_tip_y:.4} vs dry={dry_tip_y:.4})"
    );
    let net = Net::new(&wet, 2);
    let mut w_out = vec![];
    net.lay_wet(&wet, &mut w_out);
    assert_eq!(w_out.len(), net.flat.len());
    assert!(
        w_out.iter().all(|&w| w > 0.5 && w <= 1.0),
        "Net::lay_wet should carry soaked wetness to mesh vertices"
    );
}

#[test]
fn cloth_in_world_water_pool_soaks_buoys_and_drifts_stably() {
    // Standing pool 0.6 m deep over flat bed at y = 0.
    let pool = |_: [f64; 2]| Column {
        height: 0.,
        water_level: Some(0.6),
        ..Column::default()
    };
    let mut world = Domain::new_box(pool, [[-2.0; 2], [2.0; 2]]);
    let clothes = Clothes::join(&mut world);
    let f = Fabric::cotton();
    let cut = Weave::new(Sheet::rectangle([9, 9], 0.08, &f), f);
    let cloth = Cloth::new(cut, |p| DVec3::new(p.x, 0.72, p.y));
    let net = Net::new(&cloth, 2);
    let slot = clothes.add(&mut world, cloth, Location::ZERO);
    for _ in 0..180 {
        world.step_empty(1. / 60., Location::ZERO);
    }
    let (mean_wet, mid_y, all_finite) = clothes
        .see(&world, slot, |c, _| {
            let active: Vec<f32> = (0..c.x.len())
                .filter(|&k| c.weave.area[k] > 0.)
                .map(|k| c.wetness()[k])
                .collect();
            let mean = active.iter().sum::<f32>() / active.len() as f32;
            (mean, c.middle().y, c.x.iter().all(|p| p.is_finite()))
        })
        .expect("cloth present");
    assert!(all_finite, "submerged cloth must stay finite");
    assert!(
        mean_wet > 0.6,
        "cloth dropped into 0.6 m pool should soak quickly (got mean wet {mean_wet:.3})"
    );
    assert!(
        mid_y > 0.05 && mid_y < 0.62,
        "buoyancy and water drag should slow sinking in the pool (mid_y={mid_y:.3})"
    );
    let mut wet_mesh = vec![];
    assert!(clothes.lay_wet(&world, slot, &net, &mut wet_mesh));
    assert!(wet_mesh.iter().any(|&w| w > 0.5));
}

#[test]
fn rain_wets_upward_cloth_and_wet_cling_holds_on_slope() {
    let f = Fabric::cotton();
    let cut = Weave::new(Sheet::rectangle([9, 9], 0.08, &f), f);
    let mut c = Cloth::new(cut, |p| DVec3::new(p.x, 0.1, p.y));
    c.weave.begin(&c.x, true);
    c.rain(0.02, 5.0);
    let mean_w: f32 = (0..c.x.len())
        .filter(|&k| c.weave.area[k] > 0.)
        .map(|k| c.wetness()[k])
        .sum::<f32>()
        / c.weave.sheet.count() as f32;
    assert!(
        mean_w > 0.2,
        "rain should soak upward cloth (got {mean_w:.3})"
    );

    // On a mild tilt, wet cotton clings more tightly than dry cotton.
    let slide = |soak: f32| {
        let mut s = Cloth::new(Weave::new(Sheet::rectangle([9, 9], 0.08, &f), f), |p| {
            DVec3::new(p.x, f.thick + 0.001, p.y)
        });
        s.air.density = 0.;
        if soak > 0. {
            s.soak(soak);
        }
        let mut floor = [Solid {
            grip: 0.28,
            ..Solid::fixed(Form::Floor, DVec3::ZERO)
        }];
        let slope = 20.0f32.to_radians();
        let g = Vec3A::new(9.81 * slope.sin(), -9.81 * slope.cos(), 0.);
        for _ in 0..90 {
            s.tick(DT, MOST, g, &mut floor);
        }
        s.middle().x
    };
    let dry_x = slide(0.);
    let wet_x = slide(1.0);
    assert!(
        wet_x < dry_x,
        "wet cling should resist sliding on a 20 deg slope (wet={wet_x:.4} vs dry={dry_x:.4})"
    );
}

#[test]
fn cut_segment_splits_cloth_cleanly_with_zero_pop_jagged_net_and_zero_crossings() {
    let f = Fabric::canvas();
    let cut = Weave::new(Sheet::rectangle([11, 11], 0.08, &f), f);
    let mut c = Cloth::new(cut, |p| DVec3::new(p.x, 1.0, p.y));
    let mut net = Net::new(&c, 3);
    assert!(!net.sync(&c), "intact net sync should be an O(1) no-op");

    // Cut half-way down the middle column (`x = 0`, `z` from -0.42 to 0.02) -> crack tip + rip!
    let broken = c.cut_segment(DVec3::new(0.0, 1.0, -0.45), DVec3::new(0.0, 1.0, 0.02));
    assert!(
        broken >= 4,
        "expected at least 4 broken links, got {broken}"
    );
    assert!(net.sync(&c), "net.sync must rebuild after tear");
    assert!(
        !net.sync(&c),
        "subsequent sync with same revision is a no-op"
    );

    // Zero-pop check: lay immediately after tear — all positions & normals finite and unit-length.
    let (mut places, mut normals, mut tangents) = (vec![], vec![], vec![]);
    net.lay_with_tangents(&c, 0., &mut places, &mut normals, &mut tangents);
    assert!(!places.is_empty());
    assert!(places.iter().all(|p| p.is_finite()));
    assert!(
        normals
            .iter()
            .all(|n| n.is_finite() && (n.length() - 1.).abs() < 1e-3)
    );
    assert!(
        tangents
            .iter()
            .all(|t| t.is_finite() && (t.truncate().length() - 1.).abs() < 1e-3)
    );
    assert!(
        !net.hem_edges().is_empty(),
        "torn net must emit open hem edges along both sides of the rip"
    );

    // Pin top-left and top-right corners and pull them apart slightly; the slit opens cleanly.
    let mut posts = [
        Solid::fixed(Form::None, DVec3::ZERO),
        Solid::fixed(Form::None, DVec3::ZERO),
    ];
    let left_pin = c.weave.at(0, 0);
    let right_pin = c.weave.at(10, 0);
    c.pins
        .push(Pin::fixed(left_pin, 0, c.x[left_pin].as_vec3a()));
    c.pins
        .push(Pin::fixed(right_pin, 1, c.x[right_pin].as_vec3a()));
    posts[0].speed = Vec3A::new(-0.3, 0., 0.);
    posts[1].speed = Vec3A::new(0.3, 0., 0.);
    for _ in 0..60 {
        c.tick(DT, MOST, G, &mut posts);
        for p in &mut posts {
            p.at += p.speed.as_dvec3() * f64::from(DT);
        }
    }
    assert!(c.x.iter().all(|p| p.is_finite()));
    assert_eq!(crossed_intact(&c), 0, "torn flaps must not self-intersect");
    // The two sides of the cut separated cleanly (initial span across cols 4..6 is 0.16 m).
    let gap = c.x[c.weave.at(4, 0)].distance(c.x[c.weave.at(6, 0)]);
    assert!(
        gap > 0.19,
        "pulled rip should open visibly (gap={gap:.3} m)"
    );
}

#[test]
fn dynamic_tension_zips_a_notched_sheet_into_two_pieces() {
    let f = Fabric {
        strength: [250., 250.],
        ..Fabric::cotton()
    };
    let cut = Weave::new(Sheet::rectangle([9, 9], 0.08, &f), f);
    let mut c = Cloth::new(cut, |p| DVec3::new(p.x, 1.0, p.y));
    c.air.density = 0.;
    // Seed a single edge notch at `(3, 0)` warp link so stress concentrates there.
    assert!(c.tear_link(3, 0, 0));
    let initial = c.torn_link_count();
    let mut posts = [
        Solid::fixed(Form::None, DVec3::ZERO),
        Solid::fixed(Form::None, DVec3::ZERO),
    ];
    for j in 0..9 {
        let l = c.weave.at(0, j);
        let r = c.weave.at(8, j);
        c.pins.push(Pin::fixed(l, 0, c.x[l].as_vec3a()));
        c.pins.push(Pin::fixed(r, 1, c.x[r].as_vec3a()));
    }
    posts[0].speed = Vec3A::new(-0.25, 0., 0.);
    posts[1].speed = Vec3A::new(0.25, 0., 0.);
    for _ in 0..120 {
        c.tick(DT, MOST, G, &mut posts);
        for p in &mut posts {
            p.at += p.speed.as_dvec3() * f64::from(DT);
        }
    }
    assert!(c.x.iter().all(|p| p.is_finite()));
    assert!(
        c.torn_link_count() > initial + 3,
        "high tension should propagate the tear from the notch (before={initial}, after={})",
        c.torn_link_count()
    );
    let mut net = Net::new(&c, 2);
    let (mut p, mut n) = (vec![], vec![]);
    net.lay(&c, 0., &mut p, &mut n);
    assert!(p.iter().all(|v| v.is_finite()));
    assert!(n.iter().all(|v| v.is_finite()));
    let _ = net.sync(&c);
}

#[test]
fn isolated_vertex_and_closed_tube_seam_tear_stay_finite() {
    // 1. Isolated vertex (all 4 incident links broken).
    let f = Fabric::cotton();
    let mut c = Cloth::new(Weave::new(Sheet::rectangle([7, 7], 0.08, &f), f), |p| {
        DVec3::new(p.x, 1.0, p.y)
    });
    assert!(c.tear_link(2, 3, 0));
    assert!(c.tear_link(3, 3, 0));
    assert!(c.tear_link(3, 2, 1));
    assert!(c.tear_link(3, 3, 1));
    let mut floor = [Solid::fixed(Form::Floor, DVec3::ZERO)];
    for _ in 0..60 {
        c.tick(DT, MOST, G, &mut floor);
    }
    assert!(c.x.iter().all(|p| p.is_finite()));
    let net = Net::new(&c, 2);
    let (mut p, mut n) = (vec![], vec![]);
    net.lay(&c, 0., &mut p, &mut n);
    assert!(p.iter().all(|v| v.is_finite()) && n.iter().all(|v| v.is_finite()));

    // 2. Closed tube (`Sheet::skirt`): tear 1 seam link -> localized slit, then unzip whole seam.
    let shell = Fabric::shell();
    let skirt = Sheet::skirt(12, 6, [0.18, 0.14], [0.22, 0.17], 0.30, &shell);
    let mut tube = Cloth::new(Weave::new(skirt, shell), |p| {
        let theta = p.x / 0.18;
        DVec3::new(0.18 * theta.cos(), 1.0 - p.y, 0.14 * theta.sin())
    });
    assert!(tube.tear_link(11, 5, 0), "bottom seam link should tear");
    for _ in 0..30 {
        tube.tick(DT, MOST, G, &mut floor);
    }
    assert!(tube.x.iter().all(|p| p.is_finite()));
    // Unzip remaining seam links.
    for j in 0..5 {
        tube.tear_link(11, j, 0);
    }
    for _ in 0..30 {
        tube.tick(DT, MOST, G, &mut floor);
    }
    assert!(tube.x.iter().all(|p| p.is_finite()));
    let tnet = Net::new(&tube, 2);
    tnet.lay(&tube, 0., &mut p, &mut n);
    assert!(p.iter().all(|v| v.is_finite()));
}

#[test]
fn walker_skirt_hood_blended_pins_and_wet_strands_work_together() {
    // Capsules matching a person's pelvis + spine + thigh.
    let mut rig = Rig::from_capsules(
        [
            (0, DVec3::new(0., -0.08, 0.), DVec3::new(0., 0.08, 0.), 0.14),
            (1, DVec3::new(0., 0.0, 0.), DVec3::new(0., 0.20, 0.), 0.15),
        ],
        0.3,
    );
    assert_eq!(rig.bone_count(), 2);
    let frames = |t: f64| {
        [
            Frame {
                at: DVec3::new(0., 1.0 + 0.03 * (4. * t).sin(), 0.4 * t),
                turn: DQuat::from_rotation_y(0.2 * (2. * t).sin()),
            },
            Frame {
                at: DVec3::new(0., 1.16 + 0.03 * (4. * t).sin(), 0.4 * t),
                turn: DQuat::from_rotation_x(0.15 * (3. * t).sin()),
            },
        ]
    };
    let f0 = frames(0.);
    rig.snap(&f0);
    assert!(rig.was_snapped());

    // Elliptical flared jacket skirt pinned with dual-bone `Pin::fixed_blended`.
    let shell = Fabric::shell();
    let around = 16;
    let along = 5;
    let top_r = [0.18, 0.15];
    let bot_r = [0.22, 0.18];
    let h = 0.24;
    let sheet = Sheet::skirt(around, along, top_r, bot_r, h, &shell);
    let mut jacket = Cloth::new(Weave::new(sheet, shell), |flat| {
        // Place vertices on the elliptical flare around the pelvis/spine waist.
        let j = ((flat.y / h) * (along - 1) as f64)
            .round()
            .clamp(0., (along - 1) as f64) as usize;
        let t = j as f64 / (along - 1) as f64;
        let rx = top_r[0] * (1. - t) + bot_r[0] * t;
        let rz = top_r[1] * (1. - t) + bot_r[1] * t;
        let theta = flat.x / (0.5 * (rx + rz)).max(0.1);
        DVec3::new(rx * theta.cos(), 1.08 - flat.y, rz * theta.sin())
    });
    let (p0, q0) = rig.bone_world_pose(&f0, 0);
    let (p1, q1) = rig.bone_world_pose(&f0, 1);
    for i in 0..around {
        let k = jacket.weave.at(i, 0);
        let x = jacket.x[k];
        let arm_a = (q0.inverse() * (x - p0)).as_vec3a();
        let arm_b = (q1.inverse() * (x - p1)).as_vec3a();
        jacket
            .pins
            .push(Pin::fixed_blended(k, 0, arm_a, 1, arm_b, 0.5));
    }

    // Hood sheet + wet pack strap with blended pin.
    let hood_sheet = Sheet::hood(9, 5, 0.36, 0.28, &shell);
    let mut hood = Cloth::new(Weave::new(hood_sheet, shell), |p| {
        DVec3::new(p.x, 1.32 - 0.3 * p.y, -0.18 - 0.7 * p.y)
    });
    for i in 0..9 {
        let k = hood.weave.at(i, 0);
        let arm = (q1.inverse() * (hood.x[k] - p1)).as_vec3a();
        hood.pins.push(Pin::fixed(k, 1, arm));
    }

    let mut strands = Strands::new(&[StrandSpec::lace(10, 0.36, false)], |_, k| {
        DVec3::new(0.16, 1.08 - 0.04 * k as f64, 0.05)
    });
    let sx = strands.positions(0)[0];
    strands.pin_blended(
        0,
        0,
        (0, (q0.inverse() * (sx - p0)).as_vec3a()),
        (1, (q1.inverse() * (sx - p1)).as_vec3a()),
        0.5,
    );
    strands.soak(0, 1.0);
    let rev0 = strands.revision();

    for step in 1..=90 {
        let f = frames(step as f64 * f64::from(DT));
        let solids = rig.advance(&f, DT);
        jacket.tick(DT, MOST, G, solids);
        hood.tick(DT, MOST, G, solids);
        strands.tick(DT, MOST, G, Vec3A::new(5., 0., 0.), 1.2, solids);
        assert!(!rig.was_snapped());
    }
    assert!(jacket.x.iter().all(|p| p.is_finite()));
    assert!(hood.x.iter().all(|p| p.is_finite()));
    assert!(strands.positions(0).iter().all(|p| p.is_finite()));
    assert!(strands.revision() > rev0);
    // Check blended waist-ring pin tracked the exact midpoint of bones 0 and 1.
    let f_end = frames(90. * f64::from(DT));
    let k0 = jacket.weave.at(0, 0);
    let p_pin = jacket.pins[0];
    let (sb, arm_b, wb) = p_pin.blend.expect("blended pin");
    let expected = rig.blended_point(&f_end, p_pin.solid, p_pin.arm, sb, arm_b, wb);
    assert!(
        jacket.x[k0].distance(expected) < 5e-3,
        "blended pin drifted: got {:?} vs {:?}",
        jacket.x[k0],
        expected
    );
}

#[test]
fn wet_cloth_evaporates_while_asleep_and_restores_exact_dry_mass() {
    let f = Fabric::cotton();
    let mut c = Cloth::new(Weave::new(Sheet::rectangle([7, 7], 0.08, &f), f), |p| {
        DVec3::new(p.x, 0.02, p.y)
    });
    let dry_light = c.weave.light.clone();
    c.wet_params.dry_rate = 0.8;
    c.solver.sleep_period = 0.25;
    c.soak(0.8);
    let mut floor = [Solid::fixed(Form::Floor, DVec3::ZERO)];
    // Let the wet cloth settle to sleep on the floor.
    for _ in 0..180 {
        c.tick(DT, MOST, G, &mut floor);
        if c.rests() {
            break;
        }
    }
    assert!(c.rests(), "wet cloth on floor should settle to sleep");
    let w_at_sleep = c.wetness()[c.weave.at(3, 3)];
    assert!(
        w_at_sleep > 0.05,
        "cloth should still be wet when entering sleep: {w_at_sleep}"
    );
    let rev_at_sleep = c.revision();
    // Continue ticking while asleep until completely dry.
    for _ in 0..600 {
        c.tick(DT, MOST, G, &mut floor);
    }
    assert!(
        c.rests(),
        "drying on a static floor should not require waking"
    );
    assert!(
        c.revision() > rev_at_sleep,
        "drying while asleep must bump revision so lay_wet updates"
    );
    let max_wet = c.wetness().iter().copied().fold(0.0f32, f32::max);
    assert!(
        max_wet <= 1e-4,
        "cloth should finish drying while asleep: {max_wet}"
    );
    for (k, (&got, &want)) in c.weave.light.iter().zip(&dry_light).enumerate() {
        assert!(
            (got - want).abs() <= 1e-5 * want.max(1.),
            "vertex {k} inverse mass did not restore to dry value: got {got}, want {want}"
        );
    }
}

#[test]
fn dynamic_tear_and_eyelet_notch_while_touching_solid_stay_safe() {
    let mut f = Fabric::cotton();
    f.strength = [160., 160.];
    let mut c = Cloth::new(Weave::new(Sheet::rectangle([9, 9], 0.07, &f), f), |p| {
        DVec3::new(p.x, 0.26, p.y)
    });
    c.tear_params.eyelet_notch = true;
    // Place a solid ball directly underneath so active `rests`/`leans`/`touches` exist
    // in the exact same substep as dynamic tension tearing and eyelet tearing.
    let mut solids = [
        Solid::fixed(Form::Ball(0.24), DVec3::ZERO),
        Solid::fixed(Form::None, DVec3::ZERO),
        Solid::fixed(Form::None, DVec3::ZERO),
    ];
    for j in 0..9 {
        let l = c.weave.at(0, j);
        let r = c.weave.at(8, j);
        c.pins.push(Pin::new(l, 1, c.x[l].as_vec3a()).tears(25.));
        c.pins.push(Pin::fixed(r, 2, c.x[r].as_vec3a()));
    }
    c.tear_link(4, 4, 0);
    solids[1].speed = Vec3A::new(-0.35, 0., 0.);
    solids[2].speed = Vec3A::new(0.35, 0., 0.);
    for _ in 0..90 {
        c.tick(DT, MOST, G, &mut solids);
        for s in &mut solids[1..] {
            s.at += s.speed.as_dvec3() * f64::from(DT);
        }
    }
    assert!(c.x.iter().all(|p| p.is_finite()));
    assert!(c.torn_link_count() > 1, "expected dynamic or eyelet tears");
    let net = Net::new(&c, 2);
    let (mut p, mut n) = (vec![], vec![]);
    net.lay(&c, 0., &mut p, &mut n);
    assert!(p.iter().all(|v| v.is_finite()) && n.iter().all(|v| v.is_finite()));
}

#[test]
fn skirt_weft_rest_lengths_match_3d_slant_around_ellipse() {
    let f = Fabric::shell();
    let (around, along) = (16, 6);
    let (top, bot, height) = ([0.14, 0.24], [0.30, 0.16], 0.35);
    let sheet = Sheet::skirt(around, along, top, bot, height, &f);
    let weave = Weave::new(sheet, f);
    for j in 0..along - 1 {
        for i in 0..around {
            let p0 = Sheet::skirt_point(around, along, top, bot, height, i, j);
            let p1 = Sheet::skirt_point(around, along, top, bot, height, i, j + 1);
            let want = p0.distance(p1) as f32;
            let got = weave.weft.rest[j * weave.weft.wide + i];
            assert!(
                (got - want).abs() < 1e-4,
                "weft rest mismatch at ({i}, {j}): got {got}, want {want}"
            );
        }
    }
}

#[test]
fn net_sync_through_rip_and_tip_closure_stay_consistent() {
    let f = Fabric::cotton();
    let mut c = Cloth::new(Weave::new(Sheet::rectangle([9, 9], 0.08, &f), f), |p| {
        DVec3::new(p.x, 0.5, p.y)
    });
    // Vertical through-rip across 3 warp links + an L-tear corner.
    assert!(c.tear_link(4, 2, 0));
    assert!(c.tear_link(4, 3, 0));
    assert!(c.tear_link(4, 4, 0));
    assert!(c.tear_link(4, 4, 1));
    for fine in [2, 3] {
        let net = Net::new(&c, fine);
        let (mut p, mut n) = (vec![], vec![]);
        net.lay(&c, 0., &mut p, &mut n);
        assert!(p.iter().all(|v| v.is_finite()) && n.iter().all(|v| v.is_finite()));
        assert!(!net.hem_edges().is_empty());
        // No degenerate triangles with repeated vertex indices.
        for &[a, b, d] in &net.sides {
            assert!(
                a != b && b != d && a != d,
                "degenerate triangle [{a}, {b}, {d}]"
            );
        }
    }
}

#[test]
fn clothes_sync_net_rebuilds_torn_world_cloth_and_sun_dries_faster_than_shade() {
    let flat = |_: [f64; 2]| Column {
        height: 0.,
        ..Column::default()
    };
    let mut world = Domain::new_box(flat, [[-2.0; 2], [2.0; 2]]);
    let clothes = Clothes::join(&mut world);
    let f = Fabric::cotton();
    let make = |x: f64| {
        let mut c = Cloth::new(Weave::new(Sheet::rectangle([9, 9], 0.08, &f), f), |p| {
            DVec3::new(p.x + x, 0.08, p.y)
        });
        c.wet_params.dry_rate = 0.15;
        c
    };
    let c_sun = make(-0.6);
    let c_shade = make(0.6);
    let mut net = Net::new(&c_sun, 2);
    let slot_sun = clothes.add(&mut world, c_sun, Location::ZERO);
    let slot_shade = clothes.add(&mut world, c_shade, Location::ZERO);

    assert!(
        !clothes.sync_net(&world, slot_sun, &mut net),
        "intact cloth sync_net should be an O(1) no-op"
    );
    // Rain works even before the first world tick (normals initialized on demand).
    clothes.rain(&mut world, slot_sun, 0.04, 2.0);
    let rained = clothes
        .see(&world, slot_sun, |c, _| {
            c.wetness().iter().copied().fold(0.0f32, f32::max)
        })
        .expect("cloth present");
    assert!(
        rained > 0.1,
        "world Clothes::rain before first tick must soak upward cloth (got {rained:.3})"
    );
    // Soak both equally, then compare sun vs shade drying through `Clothes` world hooks.
    clothes.soak(&mut world, slot_sun, 0.9);
    clothes.soak(&mut world, slot_shade, 0.9);
    clothes.set_sun(&mut world, slot_sun, 950.0);
    clothes.set_sun(&mut world, slot_shade, 0.0);

    // Tear a slit in the world cloth and verify `Clothes::sync_net` rebuilds `Net` once.
    clothes.edit(&mut world, slot_sun, |c| {
        assert!(c.tear_link(4, 3, 0));
        assert!(c.tear_link(4, 4, 0));
    });
    assert!(
        clothes.sync_net(&world, slot_sun, &mut net),
        "sync_net must rebuild after world cloth tears"
    );
    assert!(
        !clothes.sync_net(&world, slot_sun, &mut net),
        "second sync_net with same topology must be a no-op"
    );
    let (mut places, mut normals, mut wet) = (vec![], vec![], vec![]);
    assert!(
        clothes
            .lay(&world, slot_sun, &net, &mut places, &mut normals)
            .is_some()
    );
    assert!(clothes.lay_wet(&world, slot_sun, &net, &mut wet));
    assert_eq!(wet.len(), places.len());
    assert!(places.iter().all(|p| p.is_finite()));

    for _ in 0..180 {
        world.step_empty(1. / 60., Location::ZERO);
    }
    let mean_wet = |slot| {
        clothes
            .see(&world, slot, |c, _| {
                let mut sum = 0.0f32;
                let mut n = 0usize;
                for k in 0..c.x.len() {
                    if c.weave.area[k] > 0. {
                        sum += c.wetness()[k];
                        n += 1;
                    }
                }
                sum / n.max(1) as f32
            })
            .expect("cloth present")
    };
    let w_sun = mean_wet(slot_sun);
    let w_shade = mean_wet(slot_shade);
    let lost_sun = 0.9 - w_sun;
    let lost_shade = 0.9 - w_shade;
    assert!(
        lost_sun > 2.0 * lost_shade && w_sun < w_shade,
        "sunlit world cloth should dry >2x faster than shaded (sun={w_sun:.3} lost={lost_sun:.3} vs shade={w_shade:.3} lost={lost_shade:.3})"
    );
}

#[test]
fn outfit_person_handles_swim_sun_lods_and_relocation() {
    let rest = standing_person_frames(DVec3::ZERO, 0.);
    let mut outfit = Outfit::person(&rest, Fabric::cotton(), OutfitSpec::default());
    outfit.hem.wet_params.dry_rate = 0.25;
    outfit.hood.wet_params.dry_rate = 0.25;

    // Swim submerged -> emerges soaked.
    let swim = OutfitEnv {
        wind: Vec3A::new(1.5, 0., 0.),
        water_level: Some(1.55),
        water_flow: Vec3A::new(0.2, 0., 0.),
        ..OutfitEnv::default()
    };
    for _ in 0..60 {
        outfit.tick(&rest, DT, &swim, OutfitLod::Player);
    }
    assert!(outfit.hem_wetness() > 0.6 && outfit.hood_wetness() > 0.5);
    let m1 = outfit.lay_hem(0.);
    assert_eq!(m1.places.len(), m1.prev_places.len());
    assert_eq!(m1.places.len(), m1.wet.len());
    assert!(m1.wet.iter().any(|&w| w > 0.6));

    // Dry in sun + breeze -> wetness drops sharply.
    let sun = OutfitEnv {
        wind: Vec3A::new(4.5, 0., 0.),
        humidity: 0.003,
        temp_k: 298.15,
        sun_wm2: 950.0,
        ..OutfitEnv::default()
    };
    let wet_start = outfit.hem_wetness();
    for _ in 0..180 {
        outfit.tick(&rest, DT, &sun, OutfitLod::Player);
    }
    assert!(outfit.hem_wetness() < wet_start * 0.3);

    // Nearby LOD ticks hem/hood without ticking strands; Far LOD is a strict no-op.
    let step_pose = standing_person_frames(DVec3::new(0.05, 0., 0.), 0.05);
    let srev = outfit.strands.revision();
    let hrev = outfit.hem.revision();
    outfit.tick(&step_pose, DT, &sun, OutfitLod::Nearby);
    assert!(outfit.hem.revision() > hrev);
    assert_eq!(outfit.strands.revision(), srev);
    let hrev2 = outfit.hem.revision();
    outfit.tick(&step_pose, DT, &sun, OutfitLod::Far);
    assert_eq!(outfit.hem.revision(), hrev2);

    // Relocate 300 m away cleanly.
    let moved = standing_person_frames(DVec3::new(300., 0., -150.), 0.9);
    outfit.tick(&moved, DT, &sun, OutfitLod::Player);
    assert!(outfit.hem.x.iter().all(|p| p.is_finite()));
    assert!(outfit.hood.x.iter().all(|p| p.is_finite()));
    let m2 = outfit.lay_hem(0.);
    assert!(m2.places.iter().all(|p| p.is_finite()));
    assert_eq!(m2.prev_places.len(), m2.places.len());
}
