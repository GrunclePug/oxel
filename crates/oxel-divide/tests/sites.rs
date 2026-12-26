use oxel_divide::{open, Scenario};
use oxel_ground::{Location, CELL};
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
