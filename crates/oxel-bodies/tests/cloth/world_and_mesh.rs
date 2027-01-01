//! Regression tests for cloth physics, mesh generation, world integration,
//! torn cords, and live parameter sweeps.
use glam::{DVec3, Vec3A};
use oxel_bodies::{Bodies, Pose, Shape, Solid as BodySolid};
use oxel_bodies::cloth::{
    Cloth, ClothParams, Clothes, Fabric, Form, Net, Pin, Sheet, Solid, To, Weave, cord, place::MOST,
};
use oxel_ground::{Brush, Column, Domain, Location, Tool};
use oxel_systems::params::{Board, Kind, Order, Params, Tuned, Value, Walk};

const G: Vec3A = Vec3A::new(0., -9.81, 0.);
const TICK: f32 = 1. / 60.;

fn finite(c: &Cloth) -> bool {
    c.x.iter().all(|x| x.is_finite())
        && (0..c.weave.len()).all(|k| c.weave.speed.get(k).is_finite())
}

/// `dt <= 0` or non-finite leaves state untouched; alternating `1e-5 s` and `1/15 s`
/// ticks never explode warm-start displacements into NaN or huge velocities.
#[test]
fn zero_and_uneven_ticks_stay_bounded() {
    let f = Fabric::canvas();
    let sheet = Sheet::rectangle([11, 11], 0.1, &f);
    let mut c = Cloth::new(Weave::new(sheet, f), |p| DVec3::new(p.x, 1., p.y));
    let [a, b] = [c.weave.at(0, 0), c.weave.at(10, 0)];
    let mut solids = [Solid::fixed(Form::None, DVec3::ZERO)];
    c.pins.push(Pin::new(a, 0, c.x[a].as_vec3a()));
    c.pins.push(Pin::new(b, 0, c.x[b].as_vec3a()));

    let before_x = c.x.clone();
    let before_rev = c.revision();
    for bad in [0., -0.01, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        c.tick(bad, MOST, G, &mut solids);
    }
    assert_eq!(c.x, before_x);
    assert_eq!(c.revision(), before_rev);

    // Alternate tiny micro-steps and coarse 15 Hz steps.
    let mut max_speed = 0f32;
    let mut max_strain = 0f64;
    for k in 0..80 {
        let dt = if k % 2 == 0 { 1e-5 } else { 1. / 15. };
        c.tick(dt, MOST, G, &mut solids);
        assert!(finite(&c), "non-finite state at tick {k} (dt={dt})");
        for i in 0..c.weave.len() {
            max_speed = max_speed.max(c.weave.speed.get(i).length());
        }
        for e in c.weave.strain(&c.x) {
            max_strain = max_strain.max(e.abs());
        }
    }
    assert!(
        max_speed < 25.,
        "uneven ticks blew up speed to {max_speed} m/s"
    );
    assert!(
        max_strain < 0.1,
        "uneven ticks blew up strain to {max_strain}"
    );
    assert!(c.revision() > before_rev);
}

/// Per-vertex `Settle`: a ball touching only the top of a hanging strip must not damp
/// the freely swinging bottom hem into syrup.
#[test]
fn per_vertex_settle_keeps_hanging_strip_swinging() {
    let f = Fabric::cotton();
    let sheet = Sheet::rectangle([5, 17], 0.05, &f);
    // Start hanging from y = 1.0 down along -Y, displaced in +X by a gentle tilt.
    let mut c = Cloth::new(Weave::new(sheet, f), |p| {
        let down = p.y + 0.4; // 0..0.8 m down
        let angle = 0.28f64; // ~16 degrees
        DVec3::new(down * angle.sin(), 1.0 - down * angle.cos(), p.x)
    });
    c.air.density = 0.;
    let mut solids = [
        Solid::fixed(Form::None, DVec3::ZERO),
        // Small ball gently pressing against the top row only (y ~ 0.96).
        Solid::fixed(Form::Ball(0.04), DVec3::new(-0.04, 0.96, 0.)),
    ];
    for i in 0..5 {
        let k = c.weave.at(i, 0);
        c.pins.push(Pin::new(k, 0, c.x[k].as_vec3a()));
    }
    let hem = c.weave.at(2, 16);
    // Measure swing amplitude across the 3rd pendulum cycle (period ~ 2*pi*sqrt(0.55/9.81) ~ 1.5 s).
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for tick in 0..360 {
        c.tick(TICK, MOST, G, &mut solids);
        let t = tick as f32 * TICK;
        if (2.5..=5.0).contains(&t) {
            let x = c.x[hem].x;
            lo = lo.min(x);
            hi = hi.max(x);
        }
    }
    let swing = hi - lo;
    assert!(
        swing > 0.04,
        "global settle killed pendulum swing: only {swing:.4} m peak-to-peak on 3rd cycle"
    );
}

/// Small balls (radius 40, 60, 80 mm) on 100 mm cloth cells must be caught by
/// `Part::Edge` contacts rather than tunneling through the cell interior.
#[test]
fn small_balls_stay_on_cloth_without_tunneling() {
    let f = Fabric::canvas();
    for radius in [0.04f32, 0.06, 0.08] {
        let sheet = Sheet::rectangle([15, 15], 0.1, &f);
        let mut c = Cloth::new(Weave::new(sheet, f), |p| DVec3::new(p.x, 1.0, p.y));
        let mut solids = vec![
            Solid::fixed(Form::None, DVec3::ZERO),
            // Drop ball offset by half a cell (0.05, 0.05) so it hits between 4 vertices.
            Solid::free(
                Form::Ball(radius),
                DVec3::new(0.05, 1.0 + f64::from(radius) + 0.05, 0.05),
                Default::default(),
                0.5,
                Vec3A::splat(0.002),
            ),
        ];
        solids[1].fall = G;
        for (i, j) in [(0, 0), (14, 0), (0, 14), (14, 14)] {
            let k = c.weave.at(i, j);
            c.pins.push(Pin::new(k, 0, c.x[k].as_vec3a()));
        }
        for _ in 0..150 {
            c.tick(TICK, MOST, G, &mut solids);
            let ball = &mut solids[1];
            ball.at += (ball.speed * TICK).as_dvec3();
        }
        let center_cloth_y = c.x[c.weave.at(7, 7)].y;
        assert!(
            solids[1].at.y > center_cloth_y - f64::from(radius),
            "ball r={radius} m tunneled through cloth: ball y={:.3}, cloth y={:.3}",
            solids[1].at.y,
            center_cloth_y
        );
        assert!(
            solids[1].at.y > 0.4,
            "ball r={radius} m fell through cloth to y={:.3}",
            solids[1].at.y
        );
    }
}

/// `Fabric::grip[1]` (cloth-on-body friction) controls sliding distance over a solid.
#[test]
fn fabric_body_grip_controls_sliding_friction() {
    let slide = |body_grip: f64| {
        let mut f = Fabric::cotton();
        f.grip[1] = body_grip;
        let sheet = Sheet::rectangle([7, 7], 0.08, &f);
        let mut c = Cloth::new(Weave::new(sheet, f), |p| DVec3::new(p.x, 0.02, p.y));
        c.air.density = 0.;
        // Tilt gravity by 25° so low friction slides while high friction sticks.
        let tilt = 25f32.to_radians();
        let g = Vec3A::new(9.81 * tilt.sin(), -9.81 * tilt.cos(), 0.);
        let mut solids = [Solid {
            grip: 0.5,
            ..Solid::fixed(Form::Floor, DVec3::ZERO)
        }];
        for _ in 0..120 {
            c.tick(TICK, MOST, g, &mut solids);
        }
        c.middle().x
    };
    let slippery = slide(0.05);
    let grippy = slide(0.9);
    assert!(
        slippery > grippy + 0.3,
        "Fabric::grip[1] did not affect sliding: slippery={slippery:.3} m, grippy={grippy:.3} m"
    );
}

/// Flat `Sheet::disc` has 0 inverted normals and < 1 mm warp; `lay_with_tangents`,
/// `uvs`, `hem_edges`, tube seam duplication, empty sheets, and `Cloth::revision()` all
/// work cleanly.
#[test]
fn disc_and_tube_mesh_normals_tangents_uvs_and_hem_edges() {
    let f = Fabric::cotton();
    let disc = Sheet::disc(0.5, 0.08, &f);
    let cloth = Cloth::new(Weave::new(disc, f), |p| DVec3::new(p.x, 0.5, p.y));
    let net = Net::new(&cloth, 3);
    let (mut places, mut normals, mut tangents) = (vec![], vec![], vec![]);
    let mid = net.lay_with_tangents(&cloth, 0., &mut places, &mut normals, &mut tangents);

    assert!(!places.is_empty());
    assert_eq!(places.len(), normals.len());
    assert_eq!(places.len(), tangents.len());
    let uvs = net.uvs();
    assert_eq!(uvs.len(), places.len());
    assert!(
        uvs.iter()
            .all(|[u, v]| (0.0..=1.0).contains(u) && (0.0..=1.0).contains(v))
    );

    // Every normal on the flat disc must point in the same direction (0 inverted normals),
    // and surface warp must be < 1 mm.
    let ref_n = normals[0];
    let mut inverted = 0usize;
    let mut max_warp = 0f64;
    for (p, (n, t)) in places.iter().zip(normals.iter().zip(&tangents)) {
        if n.dot(ref_n) < 0.99 {
            inverted += 1;
        }
        let world_y = mid.y + f64::from(p.y);
        max_warp = max_warp.max((world_y - 0.5).abs());
        let tv = Vec3A::new(t.x, t.y, t.z);
        assert!((tv.length() - 1.).abs() < 1e-4, "non-unit tangent {t:?}");
        assert!(tv.dot(*n).abs() < 1e-4, "tangent not orthogonal to normal");
        assert!((t.w.abs() - 1.).abs() < 1e-6, "invalid handedness {}", t.w);
    }
    assert_eq!(inverted, 0, "flat disc had {inverted} inverted normals");
    assert!(max_warp < 1e-3, "flat disc warped by {max_warp} m");

    let hem = net.hem_edges();
    assert!(!hem.is_empty(), "disc must have boundary hem edges");

    // Wrapped tube: seam column duplicated with U = 0.0 and U = 1.0, and hem excludes seam.
    let shell = Fabric::shell();
    let tube_sheet = Sheet::tube(16, 6, 0.05, &shell);
    let radius = 16. * 0.05 / std::f64::consts::TAU;
    let tube_cloth = Cloth::new(Weave::new(tube_sheet, shell), |p| {
        let theta = p.x / radius;
        DVec3::new(radius * theta.cos(), 1.0 - p.y, radius * theta.sin())
    });
    let tube_net = Net::new(&tube_cloth, 2);
    let tube_uvs = tube_net.uvs();
    assert!(tube_uvs.iter().any(|uv| uv[0] == 0.0));
    assert!(tube_uvs.iter().any(|uv| (uv[0] - 1.0).abs() < 1e-6));
    let tube_hem = tube_net.hem_edges();
    // 16 cells * 2 subdivisions = 32 edges per rim * 2 rims (top & bottom) = 64 edges.
    assert_eq!(
        tube_hem.len(),
        64,
        "tube hem should only cover top and bottom rims, not closed seam"
    );

    // Empty cut and tiny disc never produce NaN.
    let empty = Sheet::cut([4, 4], 0.1, &f, |_| None);
    let mut empty_cloth = Cloth::new(Weave::new(empty, f), |p| DVec3::new(p.x, 0., p.y));
    assert!(empty_cloth.middle().is_finite());
    assert!(empty_cloth.near.cell.is_finite() && empty_cloth.near.cell > 0.);
    empty_cloth.tick(TICK, MOST, G, &mut []);
    assert!(finite(&empty_cloth));

    let tiny_disc = Sheet::disc(0.03, 0.1, &f);
    assert!(tiny_disc.count() >= 3);
    let mut tiny_cloth = Cloth::new(Weave::new(tiny_disc, f), |p| DVec3::new(p.x, 0., p.y));
    tiny_cloth.tick(TICK, MOST, G, &mut []);
    assert!(finite(&tiny_cloth));
}

/// `Clothes::untie` removes the target pin cleanly without corrupting remaining pins.
#[test]
fn untie_keeps_remaining_pins_aligned() {
    let mut world = Domain::new_box(|_: [f64; 2]| Column::default(), [[-2.; 2], [2.; 2]]);
    let _bodies = Bodies::join(&mut world);
    let clothes = Clothes::join(&mut world);
    let f = Fabric::canvas();
    let sheet = Cloth::new(Weave::new(Sheet::rectangle([9, 9], 0.1, &f), f), |p| {
        DVec3::new(p.x, 1.0, p.y)
    });
    let left_k = sheet.weave.at(0, 0);
    let right_k = sheet.weave.at(8, 0);
    let left_x = sheet.x[left_k];
    let right_x = sheet.x[right_k];
    let slot = clothes.add(&mut world, sheet, Location::ZERO);
    let p0 = clothes.tie(
        &mut world,
        slot,
        left_k,
        To::Place(Location::new(left_x.x, left_x.y, left_x.z)),
        0.,
        f32::INFINITY,
    );
    let _p1 = clothes.tie(
        &mut world,
        slot,
        right_k,
        To::Place(Location::new(right_x.x, right_x.y, right_x.z)),
        0.,
        f32::INFINITY,
    );
    assert!(clothes.untie(&mut world, slot, p0));
    assert!(!clothes.untie(&mut world, slot, 99));
    for _ in 0..90 {
        world.step_empty(1. / 60., Location::ZERO);
    }
    let (pins_len, left_now, right_now) = clothes
        .see(&world, slot, |c, _| {
            (c.pins.len(), c.x[left_k], c.x[right_k])
        })
        .expect("sheet exists");
    assert_eq!(pins_len, 1);
    assert!(
        left_now.y < 0.7,
        "untied left corner did not fall: {left_now}"
    );
    assert!(
        right_now.distance(right_x) < 0.02,
        "remaining right pin drifted to {right_now} instead of staying at {right_x}"
    );
}

/// Repeat `hang` is idempotent, never destroys a non-peg chest or shared peg,
/// negative `cord` in `cord::peg` is guarded, and a 5 mm short cord does not explode spin.
#[test]
fn hang_safety_idempotency_and_short_cords() {
    let rock = |_: [f64; 2]| Column {
        hardness: 1.,
        joints: 0.,
        ..Column::default()
    };
    let mut world = Domain::new_box(rock, [[-2.25; 2], [2.25; 2]]);
    let bodies = Bodies::join(&mut world);
    let clothes = Clothes::join(&mut world);

    // Negative cord length in `cord::peg` does not panic or create invalid mass.
    let neg_peg = cord::peg(&mut world, &bodies, Location::new(1.5, 0., 1.5), -2.5);
    let neg_mass = bodies.solid(&world, neg_peg.0).expect("peg exists").mass();
    assert!(neg_mass.is_finite() && neg_mass > 0.);

    // Non-peg chest: tearing a cord tied to a chest must NOT destroy or replace the chest.
    let chest_solid = BodySolid::new(Shape::cuboid([0.25, 0.25, 0.25]), 400.);
    let chest = bodies.add(
        &mut world,
        chest_solid,
        Pose::at(Location::new(0., 0.26, 0.)),
    );
    clothes.lie_on(&mut world, &bodies, chest);

    let f = Fabric::canvas();
    let sheet = Cloth::new(Weave::new(Sheet::rectangle([9, 9], 0.1, &f), f), |p| {
        DVec3::new(p.x, 1.0, p.y)
    });
    let k0 = sheet.weave.at(0, 0);
    let k1 = sheet.weave.at(8, 0);
    let k2 = sheet.weave.at(0, 8);
    let slot = clothes.add(&mut world, sheet, Location::ZERO);

    let chest_pin = clothes.tie(
        &mut world,
        slot,
        k0,
        To::Body(chest, [0., 0.25, 0.]),
        0.2,
        1.,
    );
    // Shared peg with two pins tied to the same peg!
    let foot = Location::new(1.0, 0., 0.);
    let tied_loc = foot.translated([0., cord::TIED, 0.]);
    let mut shared_peg = cord::peg(&mut world, &bodies, foot, 0.5);
    let orig_peg_slot = shared_peg.0;
    let sp1 = clothes.tie(&mut world, slot, k1, To::Place(tied_loc), 0.5, 1.);
    let sp2 = clothes.tie(&mut world, slot, k2, To::Place(tied_loc), 0.005, 1.);

    // Force-tear all three pins with realistic scrap speeds.
    clothes.edit(&mut world, slot, |c| {
        c.pins[chest_pin].torn = true;
        c.pins[chest_pin].scrap = Some(oxel_bodies::cloth::Scrap {
            mass: 0.01,
            at: Vec3A::new(0., 0.2, 0.),
            speed: Vec3A::new(1., 0., 0.),
        });
        c.pins[sp1].torn = true;
        c.pins[sp1].scrap = Some(oxel_bodies::cloth::Scrap {
            mass: 0.01,
            at: Vec3A::new(-0.3, 0.4, 0.),
            speed: Vec3A::new(0., -1., 0.),
        });
    });

    // Hang on chest: chest remains a cuboid with the exact same Slot, and repeat hang is no-op.
    let mut chest_hold = (chest, [0., 0.25, 0.]);
    let links1 = clothes.hang(&mut world, &bodies, slot, chest_pin, &mut chest_hold);
    assert!(!links1.is_empty());
    assert_eq!(chest_hold.0, chest, "hang must not replace a non-peg chest");
    let still_cuboid = bodies
        .solid(&world, chest)
        .expect("chest still exists")
        .parts
        .iter()
        .any(|p| matches!(p.shape, Shape::Cuboid { .. }));
    assert!(still_cuboid, "chest shape must remain intact");
    let links_dup = clothes.hang(&mut world, &bodies, slot, chest_pin, &mut chest_hold);
    assert!(links_dup.is_empty(), "second hang call must be idempotent");

    // Hang first pin on shared peg while second pin is still untorn: peg must NOT be swapped.
    let shared_links1 = clothes.hang(&mut world, &bodies, slot, sp1, &mut shared_peg);
    assert!(!shared_links1.is_empty());
    assert_eq!(
        shared_peg.0, orig_peg_slot,
        "shared peg must not be destroyed while another pin uses it"
    );

    // Tear the 5 mm short cord at 2 m/s and hang it on the same peg -> bounded spin.
    clothes.edit(&mut world, slot, |c| {
        c.pins[sp2].torn = true;
        c.pins[sp2].scrap = Some(oxel_bodies::cloth::Scrap {
            mass: 0.01,
            at: Vec3A::new(0., 0.005, 0.),
            speed: Vec3A::new(2., 0., 0.),
        });
    });
    let short_links = clothes.hang(&mut world, &bodies, slot, sp2, &mut shared_peg);
    assert!(!short_links.is_empty());
    assert_eq!(shared_peg.0, orig_peg_slot);
    let s = bodies
        .state(&world, short_links[0])
        .expect("short link exists");
    let spin = DVec3::from_slice(&s.twist[3..]).length();
    assert!(
        spin.is_finite() && spin < 50.,
        "short 5 mm cord exploded angular velocity to {spin} rad/s"
    );
}

/// Excavating the ground under a sleeping cloth wakes it so it falls into the pit.
#[test]
fn ground_excavation_wakes_sleeping_cloth() {
    let sand = |_: [f64; 2]| Column {
        height: 0.5,
        soil: [0., 1.5, 0., 0.],
        ..Column::default()
    };
    let mut world = Domain::new_box(sand, [[-2.25; 2], [2.25; 2]]);
    let _bodies = Bodies::join(&mut world);
    let clothes = Clothes::join(&mut world);
    let f = Fabric::canvas();
    let sheet = Cloth::new(Weave::new(Sheet::rectangle([9, 9], 0.1, &f), f), |p| {
        DVec3::new(p.x, 0.55, p.y)
    });
    let slot = clothes.add(&mut world, sheet, Location::ZERO);

    // Let cloth settle and fall asleep on the ground.
    for _ in 0..360 {
        world.step_empty(1. / 60., Location::ZERO);
        if clothes.see(&world, slot, |c, _| c.rests()).unwrap_or(false) {
            break;
        }
    }
    assert!(
        clothes.see(&world, slot, |c, _| c.rests()).unwrap(),
        "cloth did not fall asleep"
    );
    let before_y = clothes.see(&world, slot, |c, _| c.middle().y).unwrap();

    // Excavate directly underneath the sleeping cloth.
    let dig = Brush {
        tool: Tool::Excavate,
        radius: 1.0,
        strength: 5.0,
        ..Brush::default()
    };
    for _ in 0..20 {
        world.brush(Location::ZERO, dig, 0.1);
    }
    for _ in 0..120 {
        world.step_empty(1. / 60., Location::ZERO);
    }
    let after_y = clothes.see(&world, slot, |c, _| c.middle().y).unwrap();
    assert!(
        after_y < before_y - 0.15,
        "sleeping cloth hovered after ground excavation: before={before_y:.3}, after={after_y:.3}"
    );
}

/// A chest hanging in a sleeping sheet stays held and does not enter a drop/catch cycle.
#[test]
fn hanging_chest_in_sleeping_sheet_stays_held() {
    let mut world = Domain::new_box(|_: [f64; 2]| Column::default(), [[-2.25; 2], [2.25; 2]]);
    let bodies = Bodies::join(&mut world);
    let clothes = Clothes::join(&mut world);
    let f = Fabric::canvas();
    let sheet = Cloth::new(Weave::new(Sheet::rectangle([13, 13], 0.1, &f), f), |p| {
        DVec3::new(p.x, 1.2, p.y)
    });
    let corners = [(0, 0), (12, 0), (0, 12), (12, 12)].map(|(i, j)| sheet.weave.at(i, j));
    let corner_pos = corners.map(|k| sheet.x[k]);
    let slot = clothes.add(&mut world, sheet, Location::ZERO);
    for (k, x) in corners.into_iter().zip(corner_pos) {
        clothes.tie(
            &mut world,
            slot,
            k,
            To::Place(Location::new(x.x, x.y, x.z)),
            0.,
            f32::INFINITY,
        );
    }
    let wood = BodySolid::new(Shape::cuboid([0.15; 3]), 400.);
    let chest = bodies.add(&mut world, wood, Pose::at(Location::new(0., 1.36, 0.)));
    clothes.lie_on(&mut world, &bodies, chest);

    // Let the chest settle into the sheet.
    for _ in 0..840 {
        world.step_empty(1. / 60., Location::ZERO);
    }
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for _ in 0..240 {
        world.step_empty(1. / 60., Location::ZERO);
        let y = bodies
            .pose(&world, chest)
            .expect("chest exists")
            .at
            .relative_to(Location::ZERO)[1];
        lo = lo.min(y);
        hi = hi.max(y);
    }
    assert!(lo > 0.5, "hanging chest dropped to y={lo:.3}");
    assert!(
        hi - lo < 0.03,
        "hanging chest entered drop/catch cycle: swing {:.4} m ({lo:.3}..{hi:.3})",
        hi - lo
    );
}

/// Parameter sweep (`no_parameter_breaks_it`): defaults lie within declared ranges and
/// turning every `physics/*` and `solver/*` parameter to both range ends never panics or
/// produces NaN.
#[test]
fn no_parameter_breaks_it() {
    let mut tuned = Tuned::new(ClothParams::default());
    let mut board = Board::default();
    board.read(&mut tuned);
    let astray: Vec<_> = board.astray().map(|r| r.path.clone()).collect();
    assert!(astray.is_empty(), "parameters astray: {astray:?}");
    assert!(board.rows.len() > 30, "expected full cloth parameter board");

    let f = Fabric::cotton();
    for row in &board.rows {
        if !(row.path.starts_with("physics/") || row.path.starts_with("solver/")) {
            continue;
        }
        let ends: Vec<Value<String>> = match (row.now, row.kind) {
            (_, Kind::Choice(names)) => names.iter().map(|n| Value::Choice((*n).into())).collect(),
            (Value::Switch(on), _) => vec![Value::Switch(!on)],
            _ => row.spec.range.map(Value::Number).into(),
        };
        for end in ends {
            assert!(
                Order::Set(row.path.clone(), end.clone())
                    .obey(&mut tuned)
                    .is_empty()
            );
            let mut c = Cloth::new(Weave::new(Sheet::rectangle([6, 6], 0.1, &f), f), |p| {
                DVec3::new(p.x, 0.3, p.y)
            });
            c.physics = tuned.physics;
            c.solver = tuned.solver;
            c.air.density = tuned.physics.air_density;
            let mut solids = [Solid::fixed(Form::Floor, DVec3::ZERO)];
            for _ in 0..4 {
                c.tick(TICK, MOST, G, &mut solids);
            }
            assert!(
                finite(&c),
                "parameter {} = {:?} produced non-finite cloth state",
                row.path,
                end
            );
            assert!(Order::Reset(row.path.clone()).obey(&mut tuned).is_empty());
        }
    }
}

/// Live menu wiring: `Clothes::params` exposes `"cloth/..."` with zero astray defaults,
/// inspecting it never wakes a sleeping cloth, and turning every menu parameter to both
/// ends of its range in a live `Domain` keeps cloth finite and panic-free.
#[test]
fn world_menu_params_sweep_and_sleep_isolation() {
    struct WorldMenu<'a> {
        clothes: &'a Clothes,
        world: &'a mut Domain,
    }
    impl Params for WorldMenu<'_> {
        fn params(&mut self, to: &mut Walk<'_>) {
            self.clothes.params(self.world, to);
        }
    }

    let mut world = Domain::new_box(|_: [f64; 2]| Column::default(), [[-2.; 2], [2.; 2]]);
    let _bodies = Bodies::join(&mut world);
    let clothes = Clothes::join(&mut world);
    let f = Fabric::cotton();
    let sheet = Cloth::new(Weave::new(Sheet::rectangle([6, 6], 0.1, &f), f), |p| {
        DVec3::new(p.x, 0.05, p.y)
    });
    let slot = clothes.add(&mut world, sheet, Location::ZERO);
    for _ in 0..180 {
        world.step_empty(1. / 60., Location::ZERO);
    }
    let was_resting = clothes
        .see(&world, slot, |c, _| (c.rests(), c.revision()))
        .expect("cloth present");
    assert!(was_resting.0, "cloth should sleep before menu inspection");

    let mut board = Board::default();
    board.read(&mut WorldMenu {
        clothes: &clothes,
        world: &mut world,
    });
    let astray: Vec<_> = board.astray().map(|r| r.path.clone()).collect();
    assert!(astray.is_empty(), "menu defaults astray: {astray:?}");
    assert!(
        board.rows.len() >= 20,
        "expected player-facing cloth parameters, got {}",
        board.rows.len()
    );
    assert!(
        board.rows.iter().all(|r| r.path.starts_with("cloth/")),
        "unexpected parameter path outside cloth/: {:?}",
        board.rows.iter().map(|r| &r.path).collect::<Vec<_>>()
    );

    // Inspecting the menu must not wake a sleeping cloth.
    world.step_empty(1. / 60., Location::ZERO);
    let after_read = clothes
        .see(&world, slot, |c, _| (c.rests(), c.revision()))
        .expect("cloth present");
    assert!(after_read.0, "reading menu woke sleeping cloth");
    assert_eq!(after_read.1, was_resting.1, "reading menu stepped cloth");

    // Turn every exposed parameter to both ends of its range and back.
    for row in &board.rows {
        let ends: Vec<Value<String>> = match (row.now, row.kind) {
            (_, Kind::Choice(names)) => names.iter().map(|n| Value::Choice((*n).into())).collect(),
            (Value::Switch(on), _) => vec![Value::Switch(!on)],
            _ => row.spec.range.map(Value::Number).into(),
        };
        let orders = ends
            .into_iter()
            .map(|end| Order::Set(row.path.clone(), end))
            .chain([Order::Reset(row.path.clone())]);
        for order in orders {
            assert!(
                order
                    .obey(&mut WorldMenu {
                        clothes: &clothes,
                        world: &mut world,
                    })
                    .is_empty(),
                "order failed: {order:?}"
            );
            for _ in 0..3 {
                world.step_empty(1. / 60., Location::ZERO);
            }
            let ok = clothes
                .see(&world, slot, |c, _| finite(c))
                .expect("cloth present");
            assert!(ok, "menu order {order:?} produced non-finite cloth");
        }
    }
}

/// Removing and re-adding a cloth with cached contacts never panics during contact
/// renumbering, and two pins tearing on the same peg before either `hang` call both keep
/// the peg valid.
#[test]
fn readd_with_contacts_and_simultaneous_peg_tears_stay_safe() {
    let mut world = Domain::new_box(|_: [f64; 2]| Column::default(), [[-2.; 2], [2.; 2]]);
    let bodies = Bodies::join(&mut world);
    let clothes = Clothes::join(&mut world);
    let f = Fabric::canvas();
    let sheet = Cloth::new(Weave::new(Sheet::rectangle([6, 6], 0.1, &f), f), |p| {
        DVec3::new(p.x, 0.05, p.y)
    });
    let slot = clothes.add(&mut world, sheet, Location::ZERO);
    for _ in 0..30 {
        world.step_empty(1. / 60., Location::ZERO);
    }
    let taken = clothes.remove(&mut world, slot).expect("cloth removed");
    let readded = clothes.add(&mut world, taken, Location::ZERO);
    for _ in 0..10 {
        world.step_empty(1. / 60., Location::ZERO);
    }
    assert!(clothes.see(&world, readded, |c, _| finite(c)).unwrap());

    // Two pins tied to one shared ballast peg that both tear before either `hang` call.
    let mut peg = clothes.peg(&mut world, &bodies, Location::new(0., 0., 0.), 0.5);
    let peg_before = peg.0;
    let at = cord::place(&world, &bodies, peg);
    let banner = Cloth::new(Weave::new(Sheet::rectangle([6, 6], 0.1, &f), f), |p| {
        DVec3::new(p.x, 1.0, p.y)
    });
    let [a, b] = [banner.weave.at(0, 0), banner.weave.at(5, 0)];
    let bslot = clothes.add(&mut world, banner, Location::ZERO);
    let p0 = clothes.tie(&mut world, bslot, a, To::Place(at), 0.3, 1e-3);
    let p1 = clothes.tie(&mut world, bslot, b, To::Place(at), 0.3, 1e-3);
    for _ in 0..60 {
        world.step_empty(1. / 60., Location::ZERO);
    }
    let both_torn = clothes
        .see(&world, bslot, |c, _| {
            c.pins[p0].torn
                && c.pins[p1].torn
                && c.pins[p0].scrap.is_some()
                && c.pins[p1].scrap.is_some()
        })
        .unwrap();
    assert!(both_torn, "both weak pins should tear before hang");
    let mut peg_copy = peg;
    let first = clothes.hang(&mut world, &bodies, bslot, p0, &mut peg);
    assert!(!first.is_empty());
    assert_eq!(
        peg.0, peg_before,
        "shared peg must not be destroyed while second scrap waits"
    );
    let second = clothes.hang(&mut world, &bodies, bslot, p1, &mut peg_copy);
    assert!(!second.is_empty());
}
