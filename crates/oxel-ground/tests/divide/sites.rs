use oxel_ground::divide::{Scenario, open};
use oxel_ground::{CELL, Location};
#[test]
fn quarry_faces_expose_the_foundation_and_retain_an_apron() {
    let world = open(Scenario::QuarryDig, 42);
    let mut exposed = 0;
    let mut apron = 0;
    let mut first = None;
    for ix in 90..300 {
        let x = (ix as f64 + 0.5) * CELL;
        let p = Location::new(x, 0., 7.);
        let s = world.sample(p);
        let slope = (world.sample(p.translated([CELL, 0., 0.])).height
            - world.sample(p.translated([-CELL, 0., 0.])).height)
            / (2. * CELL);
        if s.overburden <= 0.003 && slope > 0.65 {
            exposed += 1;
            first.get_or_insert((x, s.height, s.overburden, slope));
        }
        if slope.abs() < 0.15 && s.overburden > 0.3 {
            apron += 1;
        }
    }
    eprintln!("quarry cut at z=7 m, first {first:?}, exposed {exposed}, benches {apron}");
    assert!(exposed > 15 && apron > 35);
}

#[test]
fn unrelated_benches_do_not_wake_on_landing_at_shoulder() {
    use oxel_ground::{Controls, Material};
    let mut world = open(Scenario::Rollover, 42);
    let p = Location::at_cell(31, 226).translated([0.5 * CELL, 0., 0.5 * CELL]);
    let q = Location::at_cell(54, 248).translated([0.5 * CELL, 0., 0.5 * CELL]);
    world.set_observer(q);
    let points: Vec<_> = (0..16)
        .flat_map(|i| {
            (0..16).map(move |j| {
                Location::at_cell(48 + i, 240 + j).translated([0.5 * CELL, 0., 0.5 * CELL])
            })
        })
        .collect();
    let before: Vec<_> = points.iter().map(|p| world.sample(*p)).collect();
    // A 20 mm diameter spot on the sealed shoulder, 3 m from a steep
    // untouched wall. Even 5 m/s would reach just 0.33 m in four ticks.
    world.release_column(p, 0.010, 0.006, Material::Dirt);
    for _ in 0..4 {
        world.step(
            1. / 60.,
            Controls {
                brake: true,
                ..Default::default()
            },
        );
    }
    let mut dh = 0_f64;
    for (a, p) in before.iter().zip(&points) {
        let b = world.sample(*p);
        dh = dh.max((a.height - b.height).abs());
    }
    assert!(dh < 1e-10, "unreachable wall moved {dh} m");
}

#[test]
fn rough_cut_geology_cannot_hold_a_deep_bench_beyond_repose() {
    let world = open(Scenario::Rollover, 42);
    let mut steep = 0;
    let mut worst = 0_f64;
    for i in 48..64 {
        for j in 240..256 {
            let p = Location::at_cell(i, j).translated([0.5 * CELL, 0., 0.5 * CELL]);
            let s = world.sample(p);
            let slope = s.normal[0].hypot(s.normal[2]) / s.normal[1];
            if slope > 0.90 {
                steep += 1;
                worst = worst.max(s.overburden);
            }
        }
    }
    assert!(
        steep > 12 && worst <= 0.003,
        "steep sites {steep}, loose cover up to {worst} m"
    );
}

/// Regenerated ground beneath existing Divide Route saves must stay bit-exact
/// on road shoulders and verges (`6fe48bd4d^1` / `c09c1535e`).
#[test]
fn route_verge_preserves_legacy_ground() {
    use oxel_ground::divide::Divide;
    use oxel_ground::Geology;

    let hash = |acc: &mut u64, v: f64| {
        *acc ^= v.to_bits();
        *acc = acc.wrapping_mul(0x0000_0100_0000_01b3);
    };
    let cell = |x: f64, z: f64| Location::new(x, 0., z).cell;

    let route = Divide::new(Scenario::ProvingGround, 42);
    let mut route_hash = 0xcbf2_9ce4_8422_2325_u64;
    for z in [-30., -10., -4., 30., 50.] {
        let [mid, _] = route.track_at(z).expect("divide track at z");
        for off in [2.4, 2.75, 3.2, -2.75] {
            let c = route.column(cell(mid + off, z));
            hash(&mut route_hash, c.height);
            for m in c.soil {
                hash(&mut route_hash, m);
            }
            hash(&mut route_hash, c.compaction);
            hash(&mut route_hash, c.moisture);
            hash(&mut route_hash, c.snow_depth);
            hash(&mut route_hash, c.asphalt);
            hash(&mut route_hash, c.water_level.unwrap_or(f64::NAN));
        }
    }
    assert_eq!(
        route_hash, 0x0433_419d_6d4d_a397,
        "divide route legacy ground hash diverged"
    );
}

/// Regenerated ground beneath existing Divide Rollover saves must stay bit-exact
/// on ramp verges (`6fe48bd4d^1` / `c09c1535e`).
#[test]
fn rollover_verge_preserves_legacy_ground() {
    use oxel_ground::divide::Divide;
    use oxel_ground::Geology;

    let hash = |acc: &mut u64, v: f64| {
        *acc ^= v.to_bits();
        *acc = acc.wrapping_mul(0x0000_0100_0000_01b3);
    };
    let cell = |x: f64, z: f64| Location::new(x, 0., z).cell;

    let rollover = Divide::new(Scenario::Rollover, 42);
    let mut rollover_hash = 0xcbf2_9ce4_8422_2325_u64;
    for z in [6., 12., 18.] {
        for x in [-6.8, -5.8, -5.2, 7.8, 8.6, 9.6] {
            let c = rollover.column(cell(x, z));
            hash(&mut rollover_hash, c.height);
            for m in c.soil {
                hash(&mut rollover_hash, m);
            }
            hash(&mut rollover_hash, c.compaction);
            hash(&mut rollover_hash, c.moisture);
            hash(&mut rollover_hash, c.snow_depth);
            hash(&mut rollover_hash, c.asphalt);
            hash(&mut rollover_hash, c.water_level.unwrap_or(f64::NAN));
        }
    }
    assert_eq!(
        rollover_hash, 0x19ec_69dd_75bf_cf6e,
        "divide rollover legacy ground hash diverged"
    );
}
