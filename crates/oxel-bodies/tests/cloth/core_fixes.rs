//! What once broke cloth: sizes, shapes and ties at the end of what is allowed, and a flag
//! that stayed on one side of the wind.
use glam::{DVec2, DVec3, Vec3A};
use oxel_bodies::cloth::{
    Cloth, Fabric, Form, Pin, Relief, Sheet, Solid, Weave,
    near::{Near, crossed},
    touch::{NONE, Touch, solve, solve_with},
    wide::{N, Trio},
};
use std::sync::Arc;

const G: Vec3A = Vec3A::new(0., -9.81, 0.);
const TICK: f32 = 1. / 60.;
const MOST: f32 = 1. / 240.;

fn finite(c: &Cloth) -> bool {
    c.x.iter().all(|x| x.is_finite())
}
fn weight(c: &Cloth) -> f32 {
    c.weave.sheet.mass.iter().sum::<f64>() as f32 * 9.81
}

/// Eight columns or fewer leave as many spare numbers as one more row would have.
#[test]
fn cloth_of_any_size_falls() {
    let f = Fabric::cotton();
    let sizes = [[2, 2], [2, 20], [5, 9], [8, 8], [8, 17], [20, 2], [17, 8]];
    let cut = sizes.map(|size| Sheet::rectangle(size, 0.1, &f));
    let discs = [0.1, 0.25].map(|r| Sheet::disc(r, 0.1, &f));
    for sheet in cut.into_iter().chain(discs) {
        let size = sheet.size;
        let mut c = Cloth::new(Weave::new(sheet, f), |p| DVec3::new(p.x, 0., p.y));
        c.air.density = 0.;
        for _ in 0..30 {
            c.tick(TICK, MOST, G, &mut []);
        }
        // Nothing but gravity moves it, so it stays as it was cut.
        let fell = c.middle().y;
        assert!((fell + 1.23).abs() < 0.03, "{size:?} fell {fell} m");
        let strain = c.weave.strain(&c.x).fold(0f64, |a, e| a.max(e.abs()));
        assert!(strain < 1e-3, "{size:?} is strained by {strain}");
    }
}

/// Plates and discs thinner than the cloth on them.
#[test]
fn thin_bodies_are_as_thick_as_they_are() {
    const ROUND: f32 = 2e-3;
    for thin in [0., 1e-4, 5e-4, 1.9e-3, 2e-3, 1e-2] {
        let forms = [
            Form::Box(Vec3A::new(0.3, thin, 0.2)),
            Form::Cylinder(0.3, thin),
        ];
        for form in forms {
            for far in [1e-4, 1e-3, 0.05] {
                for side in [1., -1.] {
                    let p = Vec3A::new(0.1, side * (thin + far), 0.05);
                    let (gap, n) = form.gap(p, ROUND);
                    assert!((gap - far).abs() < 1e-6, "{form:?}: {gap} m, not {far}");
                    assert!(n.distance(Vec3A::Y * side) < 1e-4, "{form:?}: {n}");
                }
            }
            // From the middle one side is as near as the other.
            let (gap, _) = form.gap(Vec3A::new(0.1, 0., 0.), ROUND);
            assert!((gap + thin).abs() < 1e-6, "{form:?}: {gap} m in the middle");
        }
        // A thin rod, from the side.
        let (gap, n) = Form::Cylinder(thin, 0.3).gap(Vec3A::X * (thin + 0.01), ROUND);
        assert!((gap - 0.01).abs() < 1e-6 && n.x > 0.999, "{gap} m, {n}");
    }
}
#[test]
fn ground_of_few_heights_and_a_hull_without_sides() {
    let relief = |wide: usize, heights: &[f32]| Relief {
        corner: [0.; 2],
        cell: 1.,
        wide,
        heights: heights.to_vec(),
    };
    let at = Vec3A::new(0.5, 2., 0.3);
    for (wide, heights) in [(0, &[][..]), (0, &[1.][..]), (3, &[][..]), (3, &[1.][..])] {
        assert_eq!(relief(wide, heights).gap(at), (f32::INFINITY, Vec3A::Y));
    }
    assert_eq!(relief(1, &[1.]).gap(at), (1., Vec3A::Y));
    // One row and one column that rise by 1 in 1.
    let half = std::f32::consts::FRAC_1_SQRT_2;
    let (gap, n) = relief(2, &[0., 1.]).gap(at);
    assert!((gap - 1.5 * half).abs() < 1e-6 && (n.x + half).abs() < 1e-6);
    let (gap, n) = relief(1, &[0., 1.]).gap(at);
    assert!((gap - 1.7 * half).abs() < 1e-6 && (n.z + half).abs() < 1e-6);

    assert_eq!(
        Form::Hull(vec![], vec![]).gap(at, 1e-3),
        (f32::INFINITY, Vec3A::Y)
    );
    // Cloth falls past both and through no error.
    let f = Fabric::cotton();
    let mut c = Cloth::new(Weave::new(Sheet::rectangle([9, 9], 0.1, &f), f), |p| {
        DVec3::new(p.x, 0.1, p.y)
    });
    let forms = [
        Form::Hull(vec![], vec![]),
        Form::Relief(Arc::new(relief(0, &[]))),
    ];
    let mut solids = forms.map(|form| Solid::fixed(form, DVec3::ZERO));
    c.air.density = 0.;
    for _ in 0..30 {
        c.tick(TICK, MOST, G, &mut solids);
    }
    assert!(finite(&c) && c.middle().y < -0.3);
}

/// Points on two sides of a grid that a cut moves onto the same place of its edge.
#[test]
fn a_cut_that_joins_points_falls_in_as_many_steps() {
    let f = Fabric::canvas();
    // The second reaches past the edge by next to nothing.
    for past in [0., 1e-9, 1e-5] {
        let keep = |p: DVec2| Some(p.min(DVec2::new(0.25 + past * p.x, 0.3)));
        let sheet = Sheet::cut([9, 9], 0.1, &f, keep);
        let joined = Weave::new(sheet, f);
        let whole = Weave::new(Sheet::rectangle([9, 9], 0.1, &f), f);
        // Or a tick would take steps without end.
        let (step, usual) = (joined.longest(), whole.longest());
        assert!(step > 0.02 * usual, "steps of {step} s, not {usual}");
        let mut c = Cloth::new(joined, |p| DVec3::new(p.x, 0., p.y));
        for _ in 0..30 {
            c.tick(TICK, MOST, G, &mut []);
        }
        assert!(finite(&c), "{past}");
        // The columns that were joined stay together.
        for j in 0..9 {
            let [a, b] = [7, 8].map(|i| c.weave.at(i, j));
            if c.weave.area[a] > 0. && c.weave.area[b] > 0. {
                let apart = c.x[a].distance(c.x[b]);
                assert!(apart < 0.01, "{apart} m apart, reaching past by {past}");
            }
        }
    }
}

#[test]
fn what_is_torn_out_leaves_something() {
    let f = Fabric::canvas();
    let disc = || Weave::new(Sheet::disc(0.4, 0.1, &f), f);
    let k = disc().at(4, 4);
    for part in [0., 0.25, 0.999, 1., 7., -1.] {
        let mut w = disc();
        let all = w.sheet.mass.iter().sum::<f64>();
        let own = 1. / w.light[k];
        let gone = w.tear(k, part);
        assert!((0. ..own).contains(&gone), "{gone} of {own} kg at {part}");
        assert!((1. / w.light[k] + gone - own).abs() < 1e-5 * own);
        let left = w.sheet.mass.iter().sum::<f64>() + f64::from(gone);
        assert!((left - all).abs() < 1e-6 * all);
    }
    // Where no cloth is, and beside the grid.
    let mut w = disc();
    let was = w.sheet.mass.clone();
    for k in [w.at(0, 0), w.at(w.wide - 1, 2), w.len() - 1] {
        assert_eq!((w.tear(k, 1.), w.light[k]), (0., 0.));
    }
    assert_eq!(w.sheet.mass, was);
}

/// Two layers of a folded cloth, closer than f32 can be wrong by for things of a metre. All
/// else is in parts of a power of 2, or that error would tilt their planes and show them.
#[test]
fn layers_that_all_but_touch_do_not_pass() {
    let f = Fabric::canvas();
    let sheet = Sheet::rectangle([17, 9], 0.125, &f);
    let w = Weave::new(sheet.clone(), f);
    let at = |k: usize| w.at(k % 17, k / 17);
    // As high as this at one end of the fold and at the other.
    let folded = |low: f32, high: f32| {
        let mut to = Trio::new(w.len() + N);
        for k in 0..17 * 9 {
            let (i, j) = ((k % 17) as f32 * 0.125, (k / 17) as f32 * 0.125);
            let x = if k % 17 <= 8 {
                Vec3A::new(i, 0., j)
            } else {
                Vec3A::new(2.03125 - i, low + (high - low) * j, j + 0.046875)
            };
            to.set(at(k), x);
        }
        to
    };
    let count = |go: &Trio| {
        let x: Vec<DVec3> = (0..w.len()).map(|k| go.get(k).as_dvec3()).collect();
        crossed(&sheet, &x, at)
    };
    for gap in [1e-7, 2e-7, 4e-7, 6e-7, 2e-6] {
        for past in [0.2, 0.5, 1.3, 1e4] {
            let mut near = Near::new(&sheet, w.wide, w.rows, f.thick as f32, 0.3);
            let (start, from) = (Trio::new(w.len() + N), folded(gap, gap));
            let mut go = folded(gap, -gap * past);
            assert_eq!(count(&from), 0, "{gap} m apart they cross already");
            assert!(
                count(&go) > 0,
                "{gap} m, past by {past} of it: nothing to stop"
            );
            let mut place = go.clone();
            near.look(&from, &place);
            near.gate(&start, &mut place, &mut go, &w.light, &from);
            let t = near.tally;
            let did = [t.gated, t.stopped];
            assert_eq!(count(&go), 0, "{gap} m, past by {past} of it: {did:?}");
        }
    }
}

/// Cloth that does not feel itself goes through itself, and does again feel itself after.
#[test]
fn layers_can_be_left_out() {
    let f = Fabric::canvas();
    let sheet = Sheet::rectangle([9, 9], 0.1, &f);
    let w = Weave::new(sheet.clone(), f);
    let mut near = Near::new(&sheet, w.wide, w.rows, f.thick as f32, 0.3);
    let at = |k: usize| w.at(k % 9, k / 9);
    // The last three columns stand over the others, or are through them.
    let shape = |low: f32, high: f32| {
        let mut to = Trio::new(w.len() + N);
        for k in 0..81 {
            let (i, j) = ((k % 9) as f32, (k / 9) as f32 * 0.1);
            let x = match k % 9 {
                0..=5 => Vec3A::new(i * 0.1, 0., j),
                _ => Vec3A::new(1.03 - i * 0.1, low + (high - low) * j / 0.8, j + 0.04),
            };
            to.set(at(k), x);
        }
        to
    };
    let count = |go: &Trio| {
        let x: Vec<DVec3> = (0..w.len()).map(|k| go.get(k).as_dvec3()).collect();
        crossed(&sheet, &x, at)
    };
    let start = Trio::new(w.len() + N);
    let step = |near: &mut Near| {
        let (from, mut go) = (shape(0.05, 0.05), shape(0.05, -0.05));
        let mut place = go.clone();
        let mut out: Vec<Touch> = vec![];
        near.look(&from, &place);
        near.touches(&start, &from, &mut out);
        near.gate(&start, &mut place, &mut go, &w.light, &from);
        (count(&go), out.len())
    };
    assert_eq!(step(&mut near).0, 0);
    let searches = near.tally.searches;
    near.enabled = false;
    let (through, touching) = step(&mut near);
    assert!(through > 0 && touching == 0);
    assert_eq!(near.tally.searches, searches, "it still looks");
    near.enabled = true;
    assert_eq!(step(&mut near).0, 0, "it no longer looks");
}

/// A corner that hangs on two things: on a hook and a cord with slack, and on two cords.
#[test]
fn two_ties_at_one_point_both_hold() {
    let f = Fabric::cotton();
    let hang = |two: [(Vec3A, f32); 2]| {
        let sheet = Sheet::rectangle([9, 9], 0.1, &f);
        let mut c = Cloth::new(Weave::new(sheet, f), |p| DVec3::new(p.x, p.y, 0.));
        let [a, b] = [c.weave.at(0, 8), c.weave.at(8, 8)];
        let up = c.x[a].as_vec3a();
        for (solid, (off, cord)) in two.into_iter().enumerate() {
            c.pins.push(Pin::new(a, solid, up + off).cord(cord));
        }
        c.pins.push(Pin::new(b, 2, c.x[b].as_vec3a()));
        let mut solids = [0; 3].map(|_| Solid::fixed(Form::None, DVec3::ZERO));
        let mut mean = [Vec3A::ZERO; 3];
        for tick in 0..480 {
            c.tick(TICK, MOST, G, &mut solids);
            if tick >= 360 {
                (0..3).for_each(|k| mean[k] += solids[k].push / (120. * TICK));
            }
        }
        // What the cloth takes from them they lose.
        let all = mean[0] + mean[1] + mean[2];
        let off = all.distance(G.normalize() * weight(&c));
        assert!(off < 0.03 * weight(&c), "{all} N under {} N", weight(&c));
        (c.x[a].as_vec3a() - up, mean, weight(&c))
    };
    let (hook, slack) = ((Vec3A::ZERO, 0.), (Vec3A::new(0., 0.1, 0.), 0.5));
    for (two, tight) in [([hook, slack], 0), ([slack, hook], 1)] {
        let (off, mean, weight) = hang(two);
        assert!(off.length() < 1e-3, "it slipped off its hook by {off}");
        assert!(mean[tight].y < -0.3 * weight, "the hook feels {mean:?}");
        assert_eq!(mean[1 - tight], Vec3A::ZERO, "a slack cord pulls");
    }
    let cord = |x: f32| (Vec3A::new(x, 0.2, 0.), 0.25);
    for two in [[cord(-0.15), cord(0.15)], [cord(0.15), cord(-0.15)]] {
        let (off, mean, weight) = hang(two);
        for (k, (from, long)) in two.into_iter().enumerate() {
            let far = off.distance(from);
            assert!((far - long).abs() < 1e-3, "a cord of {long} m is {far} m");
            // Each pulls along itself.
            let along = (off - from).normalize().dot(mean[k]);
            assert!(along > 0.1 * weight && along > 0.99 * mean[k].length());
        }
    }
}

#[test]
fn a_pose_ahead_is_the_pose_after_a_step() {
    let turn = glam::DQuat::from_rotation_x(0.4);
    let form = Form::Ball(0.1);
    let mut s = Solid::free(form, DVec3::new(1., 2., 3.), turn, 2., Vec3A::splat(0.1));
    (s.speed, s.spin) = (Vec3A::new(1., -2., 0.5), Vec3A::new(3., 1., -7.));
    for _ in 0..5 {
        let ahead = s.pose_after(DVec3::X, MOST);
        s.go(MOST);
        assert_eq!(ahead, s.pose(DVec3::X));
    }
}
#[test]
fn contacts_are_solved_the_same_in_room_that_was_used() {
    let touch = |k: usize| Touch {
        at: [k, k, k, k],
        by: [1., 0., 0., 0.],
        normal: Vec3A::Y,
        base: -0.01 * k as f32,
        was: Vec3A::ZERO,
        grip: 0.3,
        body: NONE,
        arm: Vec3A::ZERO,
        load: 0.,
        rub: Vec3A::ZERO,
        from: 0,
    };
    let (light, mut gives) = (vec![2.; 8], vec![7.; 50]);
    for count in [6, 3] {
        let run = |gives: Option<&mut Vec<f32>>| {
            let mut all: Vec<Touch> = (0..count).map(touch).collect();
            let mut go = Trio::new(8);
            match gives {
                Some(gives) => solve_with(&mut all, &mut go, &light, &mut [], MOST, gives),
                None => solve(&mut all, &mut go, &light, &mut [], MOST),
            }
            (go, all.iter().map(|t| t.load).collect::<Vec<_>>())
        };
        let alone = run(None);
        assert!((alone.0.y[2] - 0.02).abs() < 1e-6);
        assert_eq!(run(Some(&mut gives)), alone);
        assert_eq!(gives.len(), count);
    }
}

/// Where the tip of a flag on a pole is across the wind, by its length, 60 times a second.
/// It gets `lead` seconds before that.
fn fly(sheet: Sheet, f: Fabric, held: usize, wind: f32, lead: usize, g: Vec3A) -> Vec<f64> {
    let [nu, nv] = sheet.size;
    let at = |i: usize| sheet.flat[sheet.index(i, 0)].expect("a whole sheet").x;
    let (pole, long) = (at(0), at(nu - 1) - at(0));
    let mut c = Cloth::new(Weave::new(sheet, f), |p| {
        let s = (p.x - pole) / long;
        DVec3::new(s * long, p.y, 0.02 * (3. * s).sin() * s * long)
    });
    for k in (0..nv).flat_map(|j| (0..held).map(move |i| (i, j))) {
        let k = c.weave.at(k.0, k.1);
        c.weave.weigh(k, 0.);
        c.x[k].z = 0.;
    }
    c.air.wind.x.fill(wind);
    let tip = c.weave.at(nu - 1, nv / 2);
    let mut seen = vec![];
    for _ in 0..(lead + 10) * 60 {
        c.tick(TICK, MOST, g, &mut []);
        seen.push(c.x[tip].z / long);
    }
    assert!(finite(&c));
    seen.split_off(lead * 60)
}
/// Its mean, how far it goes from there, and how often a second it comes by, upwards.
fn swing(seen: &[f64]) -> (f64, f64, f64) {
    let mean = seen.iter().sum::<f64>() / seen.len() as f64;
    let reach = seen.iter().map(|z| (z - mean).abs()).fold(0., f64::max);
    let ups = seen.windows(2).filter(|z| z[0] < mean && z[1] >= mean);
    (mean, reach, ups.count() as f64 * 60. / seen.len() as f64)
}
/// Without lift a light flag bent to one side stayed there, 25 degrees off the wind, and
/// trembled.
#[test]
fn a_flag_flaps_around_the_wind() {
    std::thread::scope(|s| {
        for wind in [3f32, 5., 8., 12.] {
            s.spawn(move || {
                let f = Fabric::nylon();
                let sheet = Sheet::rectangle([19, 13], 0.05, &f);
                let seen = fly(sheet, f, 1, wind, 5, G);
                let (mean, reach, pitch) = swing(&seen);
                let zero = seen.windows(2).filter(|z| z[0] * z[1] < 0.).count();
                let pitch = pitch * 0.9 / f64::from(wind);
                println!("{wind} m/s: mean {mean:.3}, reach {reach:.3}, {zero} times through the middle, fL/U {pitch:.2}");
                assert!(mean.abs() < 0.1, "at {wind} m/s it stays {mean} beside the wind");
                assert!(zero > 20, "it came through the middle {zero} times");
                // Bounds for sense. Nobody measured this flag.
                assert!((0.04..0.6).contains(&reach), "it reaches {reach}");
                assert!((0.3..3.).contains(&pitch), "it flaps with fL/U {pitch}");
            });
        }
    });
}
/// Paper of 80 g/m² that was filmed, Raynaud and Mulleners 2026, soon after it begins to
/// flap: reach 0.31 of its length and fL/U 0.53. In less wind it hangs straight.
#[test]
fn a_paper_flag_flaps_as_measured() {
    let f = Fabric {
        stretch: [1e4; 2],
        crimp: 0.,
        dry: [0., 1.],
        loss: [1e-2, 1e-4],
        ..Fabric::woven(0.08, 1e-3, [3.4e-4; 3], 4e3)
    };
    let run = |wind: f32| {
        let sheet = Sheet::rectangle([9, 8], 0.02, &f);
        swing(&fly(sheet, f, 2, wind, 3, Vec3A::ZERO))
    };
    let (_, calm, _) = run(4.);
    assert!(calm < 0.02, "it flaps in 4 m/s already, by {calm}");
    let (mean, reach, pitch) = run(6.5);
    let pitch = pitch * 0.16 / 6.5;
    println!("mean {mean:.3}, reach {reach:.3}, fL/U {pitch:.3}");
    assert!(mean.abs() < 0.03, "it stays {mean} beside the wind");
    assert!((reach - 0.31).abs() < 0.1, "it reaches {reach}");
    assert!((0.33..0.73).contains(&pitch), "it flaps with fL/U {pitch}");
}
/// A canvas that falls, snaps taut on two corners and swings in air that stands still. The
/// air that it carries along may not push it more than it was pushed.
#[test]
fn still_air_does_not_drive_a_sheet() {
    let f = Fabric::canvas();
    let sheet = Sheet::rectangle([32, 32], 2. / 31., &f);
    let mut c = Cloth::new(Weave::new(sheet, f), |p| DVec3::new(p.x, 0., p.y));
    for k in [c.weave.at(0, 0), c.weave.at(31, 0)] {
        c.weave.weigh(k, 0.);
        c.held.push((k, Vec3A::ZERO));
    }
    for tick in 0..480 {
        c.tick(TICK, MOST, G, &mut []);
        // Something slows it a little, too.
        if tick > 120 {
            let v = &mut c.weave.speed;
            for v in [&mut v.x, &mut v.y, &mut v.z] {
                v.iter_mut().for_each(|v| *v *= 0.97);
            }
        }
    }
    let speeds = (0..c.weave.len()).map(|k| c.weave.speed.get(k).length());
    let speed = speeds.fold(0., f32::max);
    assert!(speed < 0.2, "a corner still goes at {speed} m/s");
}
