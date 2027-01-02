//! Regression tests for cloth physics, mesh generation, world integration,
//! torn cords, and live parameter sweeps.
use glam::{DVec3, Vec3A};
use oxel_bodies::cloth::{
    Cloth, ClothParams, Clothes, Fabric, Form, Pin, Sheet, Solid, To, Weave, cord, place::MOST,
};
use oxel_bodies::{Bodies, Pose, Shape, Solid as BodySolid};
use oxel_ground::{Column, Domain, Location};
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
