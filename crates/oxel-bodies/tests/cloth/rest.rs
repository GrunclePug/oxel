//! A cloth that falls comes to rest, crosses itself nowhere, and what lies under
//! it carries its weight, neither more nor less.
use glam::{DVec3, Vec3A};
use oxel_bodies::cloth::{Cloth, Fabric, Form, Net, Pin, Sheet, Solid, Weave, near::crossed};

const G: Vec3A = Vec3A::new(0., -9.81, 0.);

fn sheet(n: usize, high: f64) -> Cloth {
    let f = Fabric {
        stretch: [2e4, 1.5e4],
        ..Fabric::woven(0.15, 2e-3, [10e-6, 7e-6, 6e-6], 107.)
    };
    Cloth::new(
        Weave::new(Sheet::rectangle([n, n], 1.2 / (n - 1) as f64, &f), f),
        |p| DVec3::new(p.x, high, p.y),
    )
}
fn weight(c: &Cloth) -> f32 {
    c.weave.sheet.mass.iter().sum::<f64>() as f32 * 9.81
}

#[test]
fn it_comes_to_rest_on_a_ball_and_wakes_with_it() {
    let mut c = sheet(21, 0.75);
    let mut solids = [
        Solid::fixed(Form::Floor, DVec3::ZERO),
        Solid::fixed(Form::Ball(0.25), DVec3::Y * 0.45),
    ];
    let mut time = 0.;
    while !c.rests() {
        c.tick(1. / 60., 1. / 240., G, &mut solids);
        time += 1. / 60.;
        assert!(time < 15., "it never rests");
    }
    let n = c.weave.sheet.size[0];
    assert_eq!(
        crossed(&c.weave.sheet, &c.x, |k| k / n * c.weave.wide + k % n),
        0
    );
    let low =
        c.x.iter()
            .map(|x| x.distance(DVec3::Y * 0.45))
            .fold(f64::MAX, f64::min);
    assert!(
        low > 0.249,
        "a point is {low} m from the middle of the ball"
    );
    // Asleep it still weighs.
    let x = c.x.clone();
    c.tick(1. / 60., 1. / 240., G, &mut solids);
    assert_eq!(c.x, x);
    let push = (solids[0].push + solids[1].push) * 60.;
    assert!(
        (push.y + weight(&c)).abs() < 0.05 * weight(&c),
        "{push} N under {} N",
        weight(&c)
    );
    // The ball goes, and the cloth falls.
    solids[1].at.x += 0.05;
    c.tick(1. / 60., 1. / 240., G, &mut solids);
    assert!(!c.rests());
}

/// What the cloth takes from a body the body loses.
#[test]
fn both_sides_book_the_same() {
    let mut c = sheet(17, 0.6);
    let ball = Solid::free(
        Form::Ball(0.2),
        DVec3::Y * 0.9,
        Default::default(),
        2.,
        Vec3A::splat(0.032),
    );
    let mut solids = [Solid {
        speed: Vec3A::new(0.5, -3., 0.),
        ..ball
    }];
    let moves = |c: &Cloth| {
        let kg = |k: usize| {
            if c.weave.light[k] > 0. {
                1. / c.weave.light[k]
            } else {
                0.
            }
        };
        (0..c.weave.len())
            .map(|k| c.weave.speed.get(k) * kg(k))
            .sum::<Vec3A>()
    };
    c.air.density = 0.;
    let (mut before, mut most) = (solids[0].speed * 2., 0f32);
    for _ in 0..30 {
        let from = solids[0].speed;
        c.tick(1. / 60., 1. / 240., Vec3A::ZERO, &mut solids);
        let s = &mut solids[0];
        assert!(
            ((s.speed - from) * 2. - s.push).length() < 2e-3,
            "{} and {}",
            (s.speed - from) * 2.,
            s.push
        );
        most = most.max(s.push.length());
        s.at += (s.speed / 60.).as_dvec3();
        before = before.max(moves(&c) + s.speed * 2.);
        let all = moves(&c) + s.speed * 2.;
        assert!(all.distance(Vec3A::new(1., -6., 0.)) < 0.02 * 6., "{all}");
    }
    assert!(most > 0.05, "they never met");
}

/// Four hooks and a cord carry a cloth, and the ring that holds more than it can
/// lets go.
#[test]
fn eyelets_carry_the_cloth_and_tear() {
    let mut c = sheet(17, 1.);
    let n = 17;
    let corners = [(0, 0), (n - 1, 0), (0, n - 1), (n - 1, n - 1)].map(|(i, j)| c.weave.at(i, j));
    let mut solids = [Solid::fixed(Form::None, DVec3::ZERO)];
    for k in corners {
        c.pins.push(Pin::new(
            k,
            0,
            (c.x[k] * DVec3::new(0.9, 1., 0.9)).as_vec3a(),
        ));
    }
    let middle = c.weave.at(n / 2, n / 2);
    c.pins.push(
        Pin::new(middle, 0, Vec3A::new(0., 0.95, 0.))
            .cord(0.1)
            .tears(500.),
    );
    let mut mean = Vec3A::ZERO;
    for tick in 0..240 {
        c.tick(1. / 60., 1. / 240., G, &mut solids);
        if tick >= 180 {
            mean += solids[0].push;
        }
    }
    assert!(
        (mean.y + weight(&c)).abs() < 0.03 * weight(&c),
        "{mean} N under {} N",
        weight(&c)
    );
    for p in &c.pins[..4] {
        assert!(
            c.x[p.point].as_vec3a().distance(p.arm) < 1e-3,
            "{:?}",
            c.x[p.point]
        );
    }
    let long = c.x[middle].distance(DVec3::new(0., 0.95, 0.));
    assert!(
        (0.095..0.101).contains(&long),
        "a cord of 0.1 m is {long} m long"
    );
    // Somebody pulls at it.
    c.wake();
    c.pins[0].strength = 0.3;
    c.tick(0.1, 1. / 240., G, &mut solids);
    assert!(c.pins[0].torn && c.pins[1..].iter().all(|p| !p.torn));
}

/// Three crates under a tied canvas tarpaulin: it falls onto them, is tied down and flaps in
/// a gale. What is drawn of it goes no deeper into them than half of its thickness, or one
/// would see wood through whole cloth. For a moment it may, for a load that finds its way.
#[test]
fn nothing_shows_through_a_cloth() {
    for rate in [15, 60, 240] {
        let canvas = Fabric::canvas();
        let cut = Weave::new(Sheet::rectangle([33, 25], 0.1, &canvas), canvas);
        let mut c = Cloth::new(cut, |p| DVec3::new(p.x, 0.95, p.y));
        let crates = [
            ([-0.42, 0.31, 0.05], [0.4, 0.3, 0.5]),
            ([0.45, 0.26, -0.1], [0.4, 0.25, 0.45]),
            ([-0.3, 0.77, 0.], [0.3, 0.15, 0.3]),
        ];
        let mut solids = vec![Solid::fixed(Form::Floor, DVec3::ZERO)];
        solids.extend(crates.map(|(at, half)| {
            Solid::fixed(Form::Box(Vec3A::from_array(half)), DVec3::from_array(at))
        }));
        let net = Net::new(&c, 3);
        let (mut places, mut normals) = (vec![], vec![]);
        let (mut looks, mut seen, mut most) = (0, 0, f32::NEG_INFINITY);
        for tick in 1..=7 * rate {
            if tick == 2 * rate {
                c.air.density = 1.2;
                let eyelets = (0..33 * 25).map(|k| [k % 33, k / 33]);
                let eyelets = eyelets.filter(|[i, j]| i % 8 == 0 && j % 8 == 0);
                for [i, j] in eyelets.filter(|[i, j]| i % 32 == 0 || j % 24 == 0) {
                    let k = c.weave.at(i, j);
                    let x = c.x[k].as_vec3a();
                    let peg = Vec3A::new(x.x * 1.1, 0., x.z * 1.1);
                    c.pins.push(Pin::new(k, 0, peg).cord(x.distance(peg)));
                }
            }
            if tick >= 2 * rate {
                let wind = (3. + 3. * (tick as f32 / rate as f32 - 2.)).min(15.);
                let way = Vec3A::new(0.7, 0.1, 0.7);
                (0..c.x.len()).for_each(|k| c.air.wind.set(k, way * wind));
            }
            c.tick(1. / rate as f32, 1. / 240., G, &mut solids);
            // It falls onto them in the first second.
            if tick < rate || tick % (rate / 15) != 0 {
                continue;
            }
            let mid = net.lay(&c, 0., &mut places, &mut normals);
            let deep = solids[1..].iter().flat_map(|s| {
                let off = (mid - s.at).as_vec3a();
                let own = |t: &[u32; 3]| t.map(|k| places[k as usize] + off);
                net.sides
                    .iter()
                    .map(|t| s.form.shows(own(t)))
                    .collect::<Vec<_>>()
            });
            let deep = deep.fold(f32::NEG_INFINITY, f32::max);
            looks += 1;
            seen += usize::from(deep > 0.5 * canvas.thick as f32);
            most = most.max(deep);
        }
        assert!(
            seen * 30 < looks && most < 0.005,
            "in {seen} of {looks} looks at {rate}/s a crate is through it, by up to {most} m"
        );
    }
}
