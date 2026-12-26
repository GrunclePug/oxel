//! One person in a small box of ground.
use oxel_ground::{CELL, Column, Domain, IMPRINT_TEXELS, Location, Texel};
use oxel_systems::math::{rotate, sub};
use oxel_walker::{
    Deck, Intent, Person,
    skeleton::{Joint, PERSON},
};

const DT: f64 = 1. / 60.;

fn rock() -> Column {
    Column {
        hardness: 1.,
        joints: 0.,
        ..Column::default()
    }
}
fn strip(ground: impl Fn([f64; 2]) -> Column + Send + Sync + 'static, long: f64) -> Domain {
    Domain::new_box(ground, [[-1.5, -2.], [1.5, long]])
}
fn step(world: &mut Domain, who: &mut Person) {
    let at = who.at();
    world.step_among(DT, Default::default(), Some(at), &mut [who]);
}
fn ahead(run: bool) -> Intent {
    Intent {
        go: [0., 1.],
        run,
        ..Intent::default()
    }
}

#[test]
fn a_walk_starts_and_ends_at_once_and_both_sides_book_it() {
    let mut world = strip(|_| rock(), 12.);
    let mut who = Person::new(Location::ZERO, 0.);
    who.intent = ahead(false);
    let mut gave = [0.; 3];
    for tick in 0..240 {
        step(&mut world, &mut who);
        if tick == 24 {
            assert!(
                who.velocity()[2] > 1.2,
                "{} m/s after 0.4 s",
                who.velocity()[2]
            );
        }
    }
    let far = who.at().relative_to(Location::ZERO);
    assert!(
        (5.0..6.3).contains(&far[2]) && far[0].abs() < 0.1,
        "walked to {far:?}"
    );
    who.intent = Intent::default();
    for _ in 0..90 {
        step(&mut world, &mut who);
    }
    let stop = who.at().relative_to(Location::ZERO)[2] - far[2];
    assert!((0.1..0.9).contains(&stop), "stopped after {stop} m");
    for (k, v) in gave.iter_mut().enumerate() {
        *v = world.diagnostics().ground_impulse_ns[k] + who.books().feet[k];
        assert!(
            v.abs() < 1e-6,
            "axis {k}: the ground has {v} N s more than the feet gave"
        );
    }
    assert_eq!(who.books().falls, 0);
}

/// They stopped in mid-step and stayed so for as long as they stood.
#[test]
fn who_stops_closes_the_stride_and_does_not_freeze() {
    // The key is let go at any moment of a step, on rock and in snow.
    for (snow, late) in (0..8).map(|i| (0.3 * f64::from(i % 2), 4 * i)) {
        let mut world = strip(
            move |_| Column {
                snow_depth: snow,
                snow_density: 250.,
                ..rock()
            },
            12.,
        );
        let mut who = Person::new(Location::ZERO, 0.);
        who.intent = ahead(false);
        for _ in 0..120 + late {
            step(&mut world, &mut who);
        }
        who.intent = Intent::default();
        let along = |who: &Person| who.at().relative_to(Location::ZERO)[2];
        let mut farthest = along(&who);
        for _ in 0..66 {
            step(&mut world, &mut who);
            farthest = farthest.max(along(&who));
        }
        let back = farthest - along(&who);
        assert!(
            back < 0.08,
            "goes back by {back} m, {snow} m of snow, {late}"
        );
        let stride = |who: &Person| {
            let [l, r] = who.soles();
            assert!(
                l.down && r.down,
                "a foot is in the air 1.1 s after the stop, {snow} m of snow, {late}"
            );
            l.at.relative_to(r.at)[2].abs()
        };
        assert!(
            stride(&who) < 0.08,
            "the feet stay {} m apart, {snow} m of snow, {late}",
            stride(&who)
        );
        let steps = who.books().steps;
        let (mut last, mut frozen, mut far) = (who.shown().pose(), 0, 0_f64);
        let start = last.place;
        for _ in 0..300 {
            step(&mut world, &mut who);
            let pose = who.shown().pose();
            let moved = pose
                .place
                .relative_to(last.place)
                .map(f64::abs)
                .into_iter()
                .fold(0., f64::max);
            frozen = if moved < 1e-5 { frozen + 1 } else { 0 };
            assert!(frozen < 10, "frozen");
            assert!(moved < 0.004, "a jerk of {moved} m");
            far = far.max(pose.place.relative_to(start)[0].abs());
            last = pose;
        }
        assert!((0.01..0.12).contains(&far), "the weight goes {far} m aside");
        assert_eq!(who.books().steps, steps, "one closing step and no more");
    }
}

#[test]
fn soles_do_not_slide_and_bones_do_not_stretch() {
    let bones = [
        (Joint::ThighL, Joint::ShinL),
        (Joint::ShinL, Joint::FootL),
        (Joint::ShinR, Joint::FootR),
    ];
    let mut long = [0.; 3];
    for run in [false, true] {
        let mut world = strip(|_| rock(), 25.);
        let mut who = Person::new(Location::ZERO, 0.);
        who.intent = ahead(run);
        let (mut was, mut stood) = ([None; 2], 0);
        for tick in 0..240 {
            step(&mut world, &mut who);
            let pose = who.shown().pose();
            for (long, (a, b)) in long.iter_mut().zip(bones) {
                let [p, q] = [a, b].map(|j| pose.joints[j as usize].at);
                let now = (0..3).map(|k| (p[k] - q[k]).powi(2)).sum::<f64>().sqrt();
                if tick == 0 && !run {
                    *long = now;
                }
                assert!(
                    (now - *long).abs() < 1e-6,
                    "{a:?} grew from {long} to {now}"
                );
            }
            // The sole under the ball of a foot that stands stays where it is.
            for (i, was) in was.iter_mut().enumerate() {
                let (toes, foot) = [(Joint::ToesL, Joint::FootL), (Joint::ToesR, Joint::FootR)][i];
                let up = [0., PERSON.heads[toes as usize][1], 0.];
                let ball = sub(
                    pose.joints[toes as usize].at,
                    rotate(pose.joints[foot as usize].turn, up),
                );
                let ball = pose.place.translated(ball);
                let sole = who.soles()[i];
                let stands = sole.down && sole.slip < 1e-3;
                if let (true, Some(old)) = (stands, *was) {
                    let d = ball.relative_to(old);
                    assert!(
                        d[0].hypot(d[2]) < 0.012,
                        "sole {i} slid {d:?} at tick {tick}, run {run}"
                    );
                    stood += 1;
                }
                *was = stands.then_some(ball);
            }
        }
        assert!(stood > 60);
    }
}

#[test]
fn snow_keeps_two_rows_of_holes_and_all_its_mass() {
    let mut world = strip(
        |_| Column {
            snow_depth: 0.4,
            snow_density: 200.,
            ..rock()
        },
        8.,
    );
    let snow = world.inventory().water_equivalent_m3();
    let mut who = Person::new(Location::ZERO, 0.);
    who.intent = ahead(false);
    for _ in 0..240 {
        step(&mut world, &mut who);
    }
    let sunk = who.soles().map(|s| s.sunk);
    let low = |x: f64| {
        (0..200)
            .map(|i| world.sample(Location::new(x, 0., 0.02 * f64::from(i))).snow)
            .fold(f64::MAX, f64::min)
    };
    eprintln!(
        "sunk {sunk:?}, holes {} {}",
        0.4 - low(0.055),
        0.4 - low(-0.055)
    );
    assert!(
        low(0.055) < 0.34 && low(-0.055) < 0.34,
        "holes down to {} and {}",
        low(0.055),
        low(-0.055)
    );
    assert!(low(0.9) > 0.399);
    assert!((world.inventory().water_equivalent_m3() - snow).abs() < 1e-9);
    assert!(!world.imprints().is_empty());
    assert_eq!(who.books().falls, 0);
}

#[test]
fn somebody_who_stands_still_leaves_the_ground_alone() {
    let mut world = strip(
        |_| Column {
            soil: [0., 0.4, 0., 0.],
            ..Column::default()
        },
        3.,
    );
    let mut who = Person::new(Location::ZERO, 0.);
    for _ in 0..180 {
        step(&mut world, &mut who);
    }
    let (marks, books) = (world.imprints().revision(), who.books());
    for _ in 0..60 {
        step(&mut world, &mut who);
    }
    assert_eq!(world.imprints().revision(), marks);
    assert_eq!(
        who.books().feet,
        books.feet,
        "a load was given while at rest"
    );
    who.intent = ahead(false);
    for _ in 0..30 {
        step(&mut world, &mut who);
    }
    assert!(who.velocity()[2] > 1.);
}

#[test]
fn a_moving_deck_carries_people_and_gets_their_weight() {
    let mut world = strip(|_| rock(), 20.);
    let mut who = Person::new(Location::new(0., 1.2, 0.), 0.);
    who.decks.push(Deck {
        boxes: vec![[[-1., 1., -2.], [1., 1.2, 2.]]],
        ..Deck::default()
    });
    let mut weight = 0.;
    for tick in 0..300 {
        let t = f64::from(tick) * DT;
        // Off at 1.5 m/s² until it does 3 m/s.
        let v = (1.5 * (t - 1.)).clamp(0., 3.);
        let deck = &mut who.decks[0];
        deck.at = deck.at.translated([0., 0., v * DT]);
        deck.velocity = [0., 0., v];
        step(&mut world, &mut who);
        weight -= who.decks[0].take()[0][1];
    }
    let [x, y, z] = who.at().relative_to(who.decks[0].at);
    assert!(
        x.abs() < 0.3 && z.abs() < 0.6 && (y - 1.2).abs() < 0.05,
        "stands at {x} {y} {z} on the deck"
    );
    assert!((who.velocity()[2] - 3.).abs() < 0.05);
    let own = who.mass() * 9.81 * 5.;
    assert!(
        (weight / own - 1.).abs() < 0.02,
        "gave {weight} of {own} N s"
    );
}

/// Hips stay as high over a deck that rises as over one that does not.
#[test]
fn a_deck_that_rises_takes_people_along() {
    let mut world = strip(|_| rock(), 20.);
    let mut who = Person::new(Location::new(0., 1.2, 0.), 0.);
    who.decks.push(Deck {
        boxes: vec![[[-1., 1., -2.], [1., 1.2, 2.]]],
        ..Deck::default()
    });
    let mut high = |who: &mut Person, v: f64| {
        for _ in 0..180 {
            let deck = &mut who.decks[0];
            deck.at = deck.at.translated([0., v * DT, 0.]);
            deck.velocity = [0., v, 0.];
            step(&mut world, who);
        }
        // They have gone along through the last tick, at whose start the deck was told.
        who.hips()
            .relative_to(who.decks[0].at.translated([0., v * DT, 0.]))[1]
    };
    let (still, rises) = (high(&mut who, 0.), high(&mut who, 3.));
    assert!(
        (still - rises).abs() < 0.02,
        "{still} m over a deck at rest, {rises} m over one that rises"
    );
}

/// They do not hang in the air where it was.
#[test]
fn whoever_loses_the_deck_from_under_them_falls() {
    let mut world = strip(|_| rock(), 20.);
    let mut who = Person::new(Location::new(0., 1.2, 0.), 0.);
    who.decks.push(Deck {
        boxes: vec![[[-1., 1., -2.], [1., 1.2, 2.]]],
        ..Deck::default()
    });
    (0..60).for_each(|_| step(&mut world, &mut who));
    assert!(
        (who.at().local[1] - 1.2).abs() < 0.05,
        "stands at {:?}",
        who.at()
    );
    who.decks[0].boxes.clear();
    (0..300).for_each(|_| step(&mut world, &mut who));
    assert!(who.at().local[1].abs() < 0.1, "stands at {:?}", who.at());
}

/// Whoever fell over in snow once left a flat plate of 0.5 by 0.4 m there, with four
/// straight edges along the axes of the world.
#[test]
fn who_lies_in_snow_leaves_a_round_print() {
    let snow = |_: [f64; 2]| Column {
        snow_depth: 0.3,
        snow_density: 100.,
        ..Column::default()
    };
    let mut world = Domain::new_empty(snow);
    let mut who = Person::new(Location::new(0., 0.3, 0.), 0.);
    let mut lay = 0;
    for tick in 0..200 {
        if tick == 10 {
            who.shove([250., 0., 0.], 0.5);
        }
        step(&mut world, &mut who);
        lay += u32::from(who.lies());
        if lay == 40 {
            break;
        }
    }
    assert_eq!(lay, 40, "they never lay down");
    // Texels around the hips that something pressed, and the box around them.
    const N: i128 = IMPRINT_TEXELS as i128;
    let wide = CELL / N as f64;
    let [x, _, z] = who.hips().relative_to(Location::ZERO);
    let middle = [x, z].map(|v| (v / wide).floor() as i128);
    let mut tiles = std::collections::BTreeMap::new();
    let (mut count, mut low, mut high) = (0, [i128::MAX; 2], [i128::MIN; 2]);
    let mut deepest = 0_f32;
    for (i, j) in (-45..=45).flat_map(|j| (-45..=45).map(move |i| (i, j))) {
        let at = [middle[0] + i, middle[1] + j];
        let edge = 16 * N;
        let texels = tiles
            .entry(at.map(|v| v.div_euclid(edge)))
            .or_insert_with_key(|&key| {
                let mut all = vec![Texel::default(); (edge * edge) as usize];
                world.imprints().read(key, &mut all);
                all
            });
        let [x, z] = at.map(|v| v.rem_euclid(edge));
        let texel = texels[(z * edge + x) as usize];
        if texel.mark() > 0.1 {
            count += 1;
            (low, high) = (
                [low[0].min(i), low[1].min(j)],
                [high[0].max(i), high[1].max(j)],
            );
            deepest = deepest.min(texel.height());
        }
    }
    let size = [0, 1].map(|k| (high[k] - low[k] + 1) as f64 * wide);
    let share = f64::from(count) * wide * wide / (size[0] * size[1]);
    println!("pressed {size:.2?} m, {share:.3} of that box, {deepest} m");
    assert!(
        size.iter().all(|s| *s > 0.15),
        "nothing of {size:?} m to speak of"
    );
    // An ellipse fills 0.785 of the box around it.
    assert!(
        share < 0.9,
        "it fills {share} of the box of {size:?} m around it"
    );
}

/// Somebody who fell over on a deck lies on it and goes with it.
#[test]
fn a_moving_deck_takes_along_whoever_lies_on_it() {
    let mut world = strip(|_| rock(), 20.);
    let mut who = Person::new(Location::new(0., 1.2, 0.), 0.);
    who.decks.push(Deck {
        boxes: vec![[[-3., 1., -3.], [3., 1.2, 3.]]],
        ..Deck::default()
    });
    let mut lay = 0;
    for tick in 0..150 {
        let v = 0.05 * f64::from(tick);
        let deck = &mut who.decks[0];
        deck.at = deck.at.translated([0., 0., v * DT]);
        deck.velocity = [0., 0., v];
        if tick == 10 {
            who.shove([250., 0., 0.], 0.5);
        }
        step(&mut world, &mut who);
        lay += u32::from(who.lies());
    }
    let [x, y, z] = who.at().relative_to(who.decks[0].at);
    assert!(lay > 30, "they lay for {lay} ticks");
    assert!(
        x.abs() < 3. && z.abs() < 1. && who.hips().relative_to(who.decks[0].at)[1] > 1.2,
        "at {x} {y} {z} on the deck"
    );
}

#[test]
fn the_walk_is_the_same_far_from_the_origin() {
    let far = Location::at_cell((1 << 90) + 16 * 5, -(1 << 80));
    let track = |from: Location| {
        let mut world = Domain::new_empty(|_: [f64; 2]| Column {
            soil: [0., 0.4, 0., 0.],
            ..Column::default()
        });
        let mut who = Person::new(from, 0.6);
        who.intent = Intent {
            go: [0.6_f64.sin(), 0.6_f64.cos()],
            ..Intent::default()
        };
        (0..90)
            .map(|_| {
                step(&mut world, &mut who);
                who.at().relative_to(from)
            })
            .collect::<Vec<_>>()
    };
    for (a, b) in track(Location::ZERO).iter().zip(track(far)) {
        assert!(
            (0..3).all(|k| (a[k] - b[k]).abs() < 1e-9),
            "{a:?} near, {b:?} far"
        );
    }
}

#[test]
fn deep_water_carries_a_swimmer_and_the_current_takes_them_along() {
    let mut world = strip(
        |_| Column {
            height: -3.,
            water_level: Some(0.),
            ..rock()
        },
        8.,
    );
    let mut who = Person::new(Location::ZERO, 0.);
    for _ in 0..600 {
        step(&mut world, &mut who);
    }
    let eye = who.eye().relative_to(Location::ZERO)[1];
    assert!(
        who.swims() && (0.02..0.4).contains(&eye),
        "eyes {eye} m over the water"
    );
    who.intent = ahead(false);
    for _ in 0..420 {
        step(&mut world, &mut who);
    }
    let from = who.at();
    for _ in 0..240 {
        step(&mut world, &mut who);
    }
    let v = who.at().relative_to(from)[2] / 4.;
    assert!((0.45..0.7).contains(&v), "swims {v} m/s");
    let tilt = who.swimming().expect("in deep water").tilt.to_degrees();
    assert!((65.0..95.).contains(&tilt), "lies {tilt}° from upright");
}

#[test]
fn from_a_beach_they_swim_off_and_walk_out_again() {
    let mut world = strip(
        |[_, z]| Column {
            height: -0.15 * z.max(0.),
            water_level: Some(0.),
            ..rock()
        },
        20.,
    );
    let mut who = Person::new(Location::ZERO, 0.);
    who.intent = ahead(false);
    for _ in 0..1200 {
        step(&mut world, &mut who);
    }
    let far = who.at().relative_to(Location::ZERO)[2];
    assert!(who.swims() && far > 11., "{far} m from the shore");
    who.intent.go = [0., -1.];
    for _ in 0..1500 {
        step(&mut world, &mut who);
    }
    let far = who.at().relative_to(Location::ZERO)[2];
    assert!(who.grounded() && far < 3., "{far} m from the shore");
    assert_eq!(who.books().falls, 0);
}

#[test]
fn who_falls_in_water_comes_up_again() {
    for (depth, go) in [(0.6, 0.), (1.2, 0.), (1.2, 1.), (2.5, 0.), (2.5, 1.)] {
        let mut world = strip(
            move |_| Column {
                height: -depth,
                water_level: Some(0.),
                ..rock()
            },
            12.,
        );
        let mut who = Person::new(Location::ZERO.translated([0., -depth, 0.]), 0.);
        for _ in 0..30 {
            step(&mut world, &mut who);
        }
        who.intent.go = [0., go];
        who.shove([0., 0., -400.], 0.6);
        for _ in 0..420 {
            step(&mut world, &mut who);
        }
        let eye = who.eye().relative_to(Location::ZERO)[1];
        assert!(
            !who.lies() && eye > -0.1,
            "eyes {eye} m over {depth} m of water, after {} falls",
            who.books().falls
        );
        assert!(who.books().falls > 0 || depth > 1.3, "stands in {depth} m");
    }
}

/// Where hands go in and feet kick, water flies up and bubbles trail below, all of it
/// beside the swimmer. Who has dived leaves the surface alone and draws no air under.
#[test]
fn a_swimmer_breaks_the_surface_and_a_diver_does_not() {
    use oxel_ground::Medium;
    // They come up and dive at some moments of a stroke.
    for wait in [0, 17, 51, 85] {
        let mut world = strip(
            |_| Column {
                height: -2.3,
                water_level: Some(0.),
                ..rock()
            },
            20.,
        );
        let mut who = Person::new(Location::ZERO, 0.);
        (0..wait).for_each(|_| step(&mut world, &mut who));
        who.intent = ahead(true);
        // The ticks with new water in the air and with new air in the water, of so many.
        let watch = |world: &mut Domain, who: &mut Person, ticks: usize| {
            let mut seen = [0; 2];
            for tick in 1..=ticks {
                step(world, who);
                let mut now = [false; 2];
                for p in world.particles().iter().filter(|p| p.water) {
                    let at = p.position.relative_to(who.at());
                    let (far, age) = (at[0].hypot(at[2]), f64::from(p.age_s));
                    // Arms reach less than 2 m. Whoever swims leaves air behind at 1 m/s, and
                    // a drop that flies off faster than 2 m/s comes from an arm that whips.
                    assert!(
                        far < 2. + 2. * age,
                        "water or air {far} m from who made it {age} s ago, {wait}"
                    );
                    now[usize::from(matches!(p.within, Medium::Water { .. }))] |=
                        age < tick as f64 * DT;
                }
                (0..2).for_each(|k| seen[k] += usize::from(now[k]));
            }
            seen
        };
        watch(&mut world, &mut who, 420);
        assert!(who.swims());
        let [flies, bubbles] = watch(&mut world, &mut who, 300);
        assert!(flies > 100, "water in the air in {flies} of 300 ticks");
        assert!(bubbles > 200, "bubbles in {bubbles} of 300 ticks");
        who.intent = Intent {
            crouch: true,
            ..ahead(false)
        };
        watch(&mut world, &mut who, 420);
        let deep = -who.eye().relative_to(Location::ZERO)[1];
        assert!(deep > 0.5, "eyes {deep} m down");
        assert_eq!(
            watch(&mut world, &mut who, 120),
            [0, 0],
            "splash and bubbles over a diver"
        );
    }
}

/// Whoever stops going down swims on level at that depth, from any moment of a stroke.
#[test]
fn a_diver_holds_their_depth_and_does_not_rock() {
    for wait in [0, 15, 45, 60, 105] {
        let mut world = strip(
            |_| Column {
                height: -4.,
                water_level: Some(0.),
                ..rock()
            },
            24.,
        );
        let mut who = Person::new(Location::new(0., -0.3, 0.), 0.);
        who.intent = ahead(false);
        (0..360 + wait).for_each(|_| step(&mut world, &mut who));
        who.intent.crouch = true;
        (0..240).for_each(|_| step(&mut world, &mut who));
        who.intent.crouch = false;
        let left = -who.hips().relative_to(Location::ZERO)[1];
        (0..240).for_each(|_| step(&mut world, &mut who));
        let from = who.at().relative_to(Location::ZERO)[2];
        let (mut tilt, mut deep) = ([f64::MAX, f64::MIN], [f64::MAX, f64::MIN]);
        for _ in 0..600 {
            step(&mut world, &mut who);
            let swims = who.swimming().expect("they swim");
            for (span, v) in [
                (&mut tilt, swims.tilt),
                (&mut deep, -who.hips().relative_to(Location::ZERO)[1]),
            ] {
                *span = [span[0].min(v), span[1].max(v)];
            }
        }
        let pace = (who.at().relative_to(Location::ZERO)[2] - from) / (600. * DT);
        assert!(
            tilt[1] - tilt[0] < 0.4,
            "rocks from {tilt:.2?} radians, {wait}"
        );
        assert!(
            deep[0] > left - 0.3 && deep[1] < left + 0.3,
            "hips {deep:.2?} m down, from {left:.2}, {wait}"
        );
        assert!(pace > 0.4, "{pace:.2} m/s, {wait}");
    }
}

/// Who runs into a lake wades, and then swims, and never lands on their back.
#[test]
fn who_runs_into_a_lake_does_not_fall_over() {
    let ground = |[_, z]: [f64; 2]| Column {
        height: 0.35 - 0.085 * z,
        water_level: Some(0.),
        ..rock()
    };
    for start in [0., 0.7, 1.4, 2.1] {
        let mut world = Domain::new_box(ground, [[-1.5, -2.], [1.5, 40.]]);
        let mut who = Person::new(Location::new(0., 0.35, start), 0.);
        who.intent = ahead(true);
        let swims = (0..1500).any(|tick| {
            step(&mut world, &mut who);
            assert!(!who.lies(), "falls at {tick}, from {start}");
            who.swimming().is_some_and(|s| s.tilt > 1.1)
        });
        assert!(swims, "stays on their feet, from {start}");
    }
}

#[test]
fn a_runner_who_turns_does_not_stride_sideways() {
    let mut world = Domain::new_box(|_| rock(), [[-4., -4.], [14., 16.]]);
    let mut who = Person::new(Location::ZERO, 0.);
    who.intent = ahead(true);
    for _ in 0..100 {
        step(&mut world, &mut who);
    }
    let to = 115_f64.to_radians();
    who.intent.go = [to.sin(), to.cos()];
    let mut most: f64 = 0.;
    for _ in 0..150 {
        step(&mut world, &mut who);
        let v = who.velocity();
        let fast = v[0].hypot(v[2]);
        if fast > 3.5 {
            let askew = (v[0] * who.yaw().cos() - v[2] * who.yaw().sin()) / fast;
            most = most.max(askew.abs());
        }
    }
    assert!(
        most < 0.55,
        "strides {:.0}° aside",
        most.asin().to_degrees()
    );
    let v = who.velocity();
    assert!(
        (v[0].atan2(v[2]) - to).abs() < 0.15,
        "goes to {:.2} and not {to:.2}",
        v[0].atan2(v[2])
    );
}
