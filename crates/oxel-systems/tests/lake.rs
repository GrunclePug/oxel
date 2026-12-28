//! Tiles that change their level under a body at 100 m/s.
#[path = "common/lake.rs"]
#[expect(dead_code, reason = "other tests share the file and use the rest")]
mod lake;
use lake::*;
use oxel_systems::Time;

#[test]
fn books_balance_while_tiles_follow_a_fast_body() {
    let mut l = Lake::new(drive(100., 0.02));
    for beat in 1..=6 {
        // Between beats a level may have moved only a part of its tiles.
        l.graph.advance_to(Time(0).ticks(64 * beat));
        let (far, b) = (l.graph.look(&l.far).clone(), l.balance());
        assert!(
            b.kg.abs() < 1e-13 * far.moved.kg && b.joule.abs() < 1e-13 * far.moved.joule,
            "{b:?} of {:?}",
            far.moved
        );
    }
    let changes = l.graph.look(&l.far).changes.clone();
    assert!(changes[0] / l.graph.now().seconds() > 300., "{changes:?}");
    assert!(l.graph.check().is_empty(), "{:?}", l.graph.check());
}

#[test]
fn a_lake_at_rest_stays_at_rest_while_its_levels_change() {
    let mut l = Lake::new(drive(100., 0.));
    for _ in 0..5 {
        (0..60).for_each(|_| l.graph.advance());
        let fastest = l.cells().iter().map(|c| c.4).fold(0., f64::max);
        assert!(fastest < 1e-9, "{fastest} m/s");
    }
}

#[test]
fn spreading_work_over_a_step_changes_no_bit_and_levels_the_load() {
    let mut lakes = [true, false].map(|spread| {
        Lake::new(Shape {
            spread,
            ..drive(100., 0.02)
        })
    });
    let mut worst = [0_f64; 2];
    for tick in 0..256 {
        for (l, worst) in lakes.iter_mut().zip(&mut worst) {
            let before = l.work();
            l.graph.advance();
            // The first tick begins the steps of all levels.
            *worst = if tick == 0 {
                0.
            } else {
                worst.max(l.work() - before)
            };
        }
    }
    let [a, b] = lakes.map(|l| (l.cells(), l.work()));
    assert!(a == b, "some cell differs");
    assert!(worst[0] < 0.7 * worst[1], "{worst:?}");
}

/// The water asserts that it always finds a neighbour of the next level. A
/// faster body leaves its rings behind. Spread work would find that neighbour
/// a tick late.
#[test]
#[should_panic(expected = "without a neighbour")]
fn a_body_faster_than_its_rings_is_noticed() {
    Lake::new(Shape {
        spread: false,
        ..drive(125., 0.)
    })
    .graph
    .advance_to(Time(0).ticks(640));
}

/// Level 0 touches level 2 in one point, at 36 m.
fn corner(level: usize, at: [f64; 2], side: f64, _: f64) -> bool {
    match level {
        3 => true,
        2 => !(at[0] > 35. && at[1] > 35.),
        _ => at[0] + side > 35.9 && at[0] < 35.9 && at[1] + side > 35.9 && at[1] < 35.9,
    }
}

#[test]
fn three_levels_may_meet_in_a_point() {
    let way = [0.8, 0.6];
    let mut l = Lake::new(ridge(3, [4, 4], way, 25., corner));
    l.graph.advance_to(Time(0).ticks(512));
    let count = l.tiles();
    assert!(count.iter().all(|c| *c > 0), "{count:?}");
    let b = l.balance();
    assert!(b.kg.abs() < 1e-9 && l.lost() == Wet::default(), "{b:?}");
}

#[test]
fn a_ridge_crosses_a_seam_at_an_angle_without_an_echo() {
    let (way, side) = (
        [30_f64.to_radians().cos(), 30_f64.to_radians().sin()],
        9. / 8.,
    );
    let run = |cut| {
        let mut l = Lake::new(ridge(2, [8, 8], way, 30., cut));
        l.graph.advance_to(Time(0).ticks(256));
        fields(&l.cells(), side)
    };
    // Out of the fine level against fine water everywhere, and the reverse.
    for (two, one) in [
        (
            run(|n, at, _, _| n == 2 || at[0] < 35.),
            run(|_, _, _, _| true),
        ),
        (
            run(|n, at, _, _| n == 2 || at[0] > 35.),
            run(|n, _, _, _| n == 2),
        ),
    ] {
        let echo = apart(&two, &one, side, |x, z| {
            x < 30. && x * way[0] + z * way[1] < 32. && (20. ..52.).contains(&z)
        }) / 0.05;
        assert!(echo < 0.02, "{echo}");
    }
}
