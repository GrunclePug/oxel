//! What the ground does when anything with a skin moves through it.
use oxel_ground::{
    CELL, Column, Domain, Location,
    systems::{
        Body, Push,
        skin::{Form, Skin},
    },
};

const SAND: Column = Column {
    soil: [0., 1.5, 0., 0.],
    moisture: 0.,
    height: 0.,
    compaction: 0.5,
    firmness: 0.,
    water_level: None,
    snow_depth: 0.,
    snow_density: 150.,
    snow_bond: 0.,
    snow_grain_mm: 0.3,
    snow_water: 0.,
    asphalt: 0.,
    turf: [0.; 4],
    crowns: 0.,
    strand: 0.,
    hardness: 0.7,
    joints: 0.2,
    steepest: f64::INFINITY,
};

/// Volume of the soil in a box, loose m³.
fn soil(world: &Domain, half: [i32; 2]) -> f64 {
    let cells = (-half[1]..half[1]).flat_map(|z| (-half[0]..half[0]).map(move |x| [x, z]));
    let depth = |[x, z]: [i32; 2]| {
        let at = Location::new((f64::from(x) + 0.5) * CELL, 0., (f64::from(z) + 0.5) * CELL);
        world.sample(at).soil.iter().sum::<f64>()
    };
    cells.map(depth).sum::<f64>() * CELL * CELL
}
fn height(world: &Domain, x: f64, z: f64) -> f64 {
    world.sample(Location::new(x, 0., z)).height
}

/// Something with mass that the ground, gravity and a twist per second move.
struct Free {
    skin: Skin,
    body: Body,
    mass: f64,
}
impl Free {
    fn new(form: Form, density: f64, at: [f64; 3]) -> Self {
        let mass = density * form.volume();
        // As a ball of the same volume, which is enough here.
        let radius = (0.75 / std::f64::consts::PI * form.volume()).cbrt();
        let mobility = std::array::from_fn(|i| {
            std::array::from_fn(|j| match (i == j, i < 3) {
                (false, _) => 0.,
                (_, true) => 1. / mass,
                _ => 1. / (0.4 * mass * radius * radius),
            })
        });
        let body = Body {
            at: Location::new(at[0], at[1], at[2]),
            mobility,
            ..Body::default()
        };
        Self {
            skin: Skin::of(form),
            body,
            mass,
        }
    }
    fn step(&mut self, world: &mut Domain, dt: f64) -> [f64; 6] {
        let mut last = [0.; 6];
        let at = self.body.at;
        world.step_with(dt, at, |ground, _, dt| {
            let b = &mut self.body;
            b.free = [0., -9.81 * dt, 0., 0., 0., 0.];
            let push = ground.press(7, &self.skin, &[*b], &[Push::default()], dt)[0].six;
            let was = b.twist;
            for i in 0..6 {
                b.twist[i] += b.free[i] + (0..6).map(|j| b.mobility[i][j] * push[j]).sum::<f64>();
            }
            let way: [f64; 6] = std::array::from_fn(|i| 0.5 * (was[i] + b.twist[i]) * dt);
            b.at = b.at.translated([way[0], way[1], way[2]]);
            b.turn = turned(b.turn, [way[3], way[4], way[5]]);
            last = push.map(|j| j / dt);
        });
        last
    }
}
fn turned(q: [f64; 4], w: [f64; 3]) -> [f64; 4] {
    let ([a, b, c, d], [x, y, z]) = (q, w.map(|v| 0.5 * v));
    let q = [
        a + x * d + y * c - z * b,
        b - x * c + y * d + z * a,
        c + x * b - y * a + z * d,
        d - x * a - y * b - z * c,
    ];
    let size = q.iter().map(|v| v * v).sum::<f64>().sqrt();
    q.map(|v| v / size)
}

/// Drive a form along +X at a depth from `x` on, and hear of every push.
fn tow(
    world: &mut Domain,
    skin: &Skin,
    from: [f64; 3],
    speed: f64,
    way: f64,
    dt: f64,
    mut each: impl FnMut(f64, [f64; 6], &Domain),
) {
    for k in 0..(way / speed / dt).round() as usize {
        let x = from[0] + speed * dt * k as f64;
        let body = Body {
            at: Location::new(x, from[1], from[2]),
            twist: [speed, 0., 0., 0., 0., 0.],
            ..Body::default()
        };
        let mut push = [0.; 6];
        world.step_with(dt, Location::ZERO, |ground, _, dt| {
            push = ground.press(1, skin, &[body], &[Push::default()], dt)[0]
                .six
                .map(|j| j / dt);
        });
        each(x, push, world);
    }
}
fn world(column: Column, half: [i32; 2]) -> Domain {
    let corners = half.map(|n| f64::from(n) * CELL);
    Domain::new_box(move |_: [f64; 2]| column, [corners.map(|c| -c), corners])
}

#[test]
fn a_plate_ploughs_a_trench_and_keeps_every_grain() {
    let half = [28, 14];
    let skin = Skin::of(Form::block([0.02, 0.6, 0.4], 0.1));
    let mut pulls = vec![];
    for dt in [1. / 240., 1. / 120., 1. / 60.] {
        let mut world = world(SAND, half);
        let before = soil(&world, half);
        let (mut sum, mut n) = (0., 0.);
        tow(
            &mut world,
            &skin,
            [-1.5, 0.1, 0.],
            0.2,
            2.5,
            dt,
            |x, push, _| {
                if x > 0. {
                    (sum, n) = (sum - push[0], n + 1.);
                }
            },
        );
        let after = soil(&world, half);
        assert!(
            (after / before - 1.).abs() < 1e-9,
            "{before} m³ and then {after}"
        );
        pulls.push(sum / n);
        // It leaves a furrow with a bank on each side, and pushes a heap.
        assert!(
            height(&world, 0., 0.) < -0.02
                && height(&world, 0., 0.35) > 0.03
                && height(&world, 1.1, 0.) > 0.1
        );
    }
    assert!(
        pulls.iter().all(|p| (p / pulls[0] - 1.).abs() < 0.03),
        "{pulls:?} N"
    );
}
#[test]
fn a_heavy_ball_sinks_in_and_then_rests() {
    let sand = SAND;
    let clay = Column {
        soil: [0., 0., 0., 1.5],
        moisture: 0.8,
        ..SAND
    };
    let rock = Column {
        soil: [0.; 4],
        ..SAND
    };
    let snow = Column {
        snow_depth: 0.8,
        snow_density: 200.,
        snow_bond: 0.5,
        ..SAND
    };
    for (name, column, depths) in [
        ("sand", sand, 0.04..0.2),
        ("clay", clay, 0.02..0.3),
        ("rock", rock, 0.0..0.03),
        ("snow", snow, 0.2..0.8),
    ] {
        let mut world = world(column, [14, 14]);
        let start = height(&world, 0., 0.);
        let mut ball = Free::new(Form::ball(0.25, 0.08), 3000., [0.02, start + 0.75, 0.01]);
        (0..600).for_each(|_| _ = ball.step(&mut world, 1. / 60.));
        let was = ball.body.at;
        let depth = start + 0.25 - was.local[1];
        assert!(depths.contains(&depth), "{name}: {depth} m deep");
        let push = (0..600)
            .map(|_| ball.step(&mut world, 1. / 60.))
            .next_back()
            .unwrap()[1];
        // Snow goes on changing below it.
        let still = if name == "snow" { 1e-3 } else { 1e-6 };
        assert!(
            (push / (9.81 * ball.mass) - 1.).abs() < still,
            "{name}: {push} N"
        );
        let moved = ball.body.at.relative_to(was);
        assert!(
            moved.iter().all(|v| v.abs() < 5. * still),
            "{name}: {moved:?} m in 10 s"
        );
    }
}

/// Lower a form at a constant speed and return the push at the end, N.
fn lower(world: &mut Domain, skin: &Skin, from: [f64; 3], speed: f64, way: f64, dt: f64) -> f64 {
    let mut last = 0.;
    for k in 0..(way / speed / dt).round() as usize {
        let at = Location::new(from[0], from[1] - speed * dt * k as f64, from[2]);
        let body = Body {
            at,
            twist: [0., -speed, 0., 0., 0., 0.],
            ..Body::default()
        };
        world.step_with(dt, Location::ZERO, |ground, _, dt| {
            last = ground.press(1, skin, &[body], &[Push::default()], dt)[0].six[1] / dt;
        });
    }
    last
}
#[test]
fn a_plate_sinks_into_snow_as_deep_as_the_law_of_snow_says() {
    use oxel_soil::snow::{Press, Snow};
    for (density, bond) in [(200., 0.), (200., 0.5), (300., 0.5)] {
        // One that fits the columns and one that does not.
        for size in [4. * CELL, 0.5] {
            let column = Column {
                snow_depth: 0.8,
                snow_density: density,
                snow_bond: bond,
                ..SAND
            };
            let mut world = world(column, [14, 14]);
            let from = [0., 0.05 + height(&world, 0., 0.), 0.];
            let push = lower(
                &mut world,
                &Skin::of(Form::block([size, 0.1, size], 0.1)),
                from,
                0.5,
                0.2,
                1. / 60.,
            );
            let mut snow = Snow {
                depth: 0.8,
                swe: 0.0008 * density,
                bond,
                temperature: -5.,
                grain: 0.3e-3,
                ..Default::default()
            };
            let press = Press {
                pascals: push / size / size,
                covered: 1.,
                width: 0.,
                passes: 0.,
                dt: 1. / 60.,
            };
            let law: f64 = (0..600).map(|_| snow.press(press)).sum();
            assert!(
                (law / 0.2 - 1.).abs() < 0.2,
                "{density} kg/m³, {bond}, {size} m: sank 0.2 m under {} Pa and {law} m by the law",
                press.pascals
            );
        }
    }
}
