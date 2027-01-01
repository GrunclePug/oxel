//! What shows of drifting snow is as much as flies.
use oxel_ground::drift::{Block, Drifts};
use oxel_ground::{
    Brush, CELL, Column, Domain, Geology, Location, Material, Medium, Particle, Tool, Wind,
};
use std::collections::BTreeMap;
use std::f64::consts::FRAC_PI_2;

struct Winter;
impl Geology for Winter {
    fn column(&self, _: [i128; 2]) -> Column {
        Column {
            snow_depth: 0.3,
            snow_density: 200.,
            soil: [0., 0., 0.5, 0.],
            ..Column::default()
        }
    }
    fn temperature(&self) -> f64 {
        -8.
    }
}
fn world(speed: f64) -> (Domain, Drifts) {
    let mut world = Domain::new_empty(Winter);
    world.set_wind(Wind {
        speed,
        towards: 1.,
        roughness: 1e-3,
    });
    let drifts = Drifts::join(&mut world);
    (world, drifts)
}
/// m² of grains in a ball of haze.
fn area(p: &Particle) -> f64 {
    let radius = f64::from(p.radius);
    1.5 * 4. / 3. * std::f64::consts::PI * radius.powi(3) / f64::from(p.drop_diameter)
}

#[test]
fn a_picture_shows_what_flies_and_stands_still_with_the_clock() {
    let (mut world, drifts) = world(14.);
    let start = world.inventory().snow_swe_m3;
    let mut shares = [0.; 2];
    for _ in 0..40 {
        world.step_empty(0.5, Location::ZERO);
        drifts.show(&mut world, Location::ZERO);
        let seen = world.particles().to_vec();
        let near = |p: &&Particle| {
            let [x, _, z] = p.position.relative_to(Location::ZERO);
            p.haze && x.hypot(z) < 20.
        };
        let (low, high): (Vec<_>, Vec<_>) = seen.iter().filter(near).partition(|p| p.scatter < 1.);
        let sum = |all: &[&Particle]| all.iter().map(|p| area(p)).sum::<f64>();
        let disc = std::f64::consts::PI * 400.;
        shares[0] += sum(&low) / disc / 40.;
        shares[1] += sum(&high) / disc / 40.;
    }
    // 60 g/m/s at 5.6 m/s in grains of a density of 917 kg/m³.
    assert!((0.03..0.15).contains(&shares[0]), "{}", shares[0]);
    // 200 m of sight in a veil some 3 m high.
    assert!((0.04..0.4).contains(&shares[1]), "{}", shares[1]);
    assert_eq!(world.inventory().snow_swe_m3, start);
}

#[test]
fn snakes_run_on_without_a_jump() {
    let (mut world, drifts) = world(12.);
    world.step_empty(1., Location::ZERO);
    let tick = 1. / 60.;
    let frame = |world: &mut Domain| {
        world.step_empty(tick, Location::ZERO);
        drifts.show(world, Location::ZERO);
        world.particles().to_vec()
    };
    let [old, new] = [frame(&mut world), frame(&mut world)];
    let mut same = 0;
    for p in &new {
        let Some(q) = old.iter().find(|q| q.id == p.id) else {
            continue;
        };
        let [x, _, z] = p.position.relative_to(q.position);
        let off = (x - f64::from(p.pace[0]) * tick).hypot(z - f64::from(p.pace[2]) * tick);
        assert!(off < 1e-6, "{off} m off its way");
        same += 1;
    }
    assert!(
        same > 100 && same * 10 > new.len() * 9,
        "{same} of {}",
        new.len()
    );
}

#[test]
fn nothing_flies_in_a_light_wind() {
    let (mut world, drifts) = world(4.);
    for _ in 0..10 {
        world.step_empty(1., Location::ZERO);
        drifts.show(&mut world, Location::ZERO);
        assert!(world.particles().is_empty());
    }
}

const TICK: f64 = 1. / 60.;

/// Loose snow, or bare dirt that gives nothing, by metres to the east.
struct Strips(fn(f64) -> bool);
impl Geology for Strips {
    fn column(&self, cell: [i128; 2]) -> Column {
        let loose = self.0((cell[0] as f64 + 0.5) * CELL);
        Column {
            snow_depth: if loose { 0.3 } else { 0. },
            ..Winter.column(cell)
        }
    }
    fn temperature(&self) -> f64 {
        -8.
    }
}
/// A metre of dry sand.
struct Beach;
impl Geology for Beach {
    fn column(&self, _: [i128; 2]) -> Column {
        Column {
            soil: [0., 1., 0., 0.],
            moisture: 0.,
            ..Column::default()
        }
    }
}
fn blown(ground: impl Geology + 'static, speed: f64) -> (Domain, Drifts) {
    let mut world = Domain::new_empty(ground);
    let drifts = Drifts::join(&mut world);
    blow(&mut world, speed);
    (world, drifts)
}
fn blow(world: &mut Domain, speed: f64) {
    world.set_wind(Wind {
        speed,
        towards: FRAC_PI_2,
        roughness: 1e-3,
    });
}
fn picture(world: &mut Domain, drifts: &Drifts, dt: f64, eye: Location) -> Vec<Particle> {
    world.step_empty(dt, eye);
    drifts.show(world, eye);
    let all = world.particles().iter();
    all.filter(|p| p.haze).cloned().collect()
}
/// The greatest change of any ball from one picture to the next, over the greatest
/// ball there is. Balls that come or go count with all that they have.
fn jump(old: &[Particle], new: &[Particle], low: bool) -> f64 {
    let sizes = |all: &[Particle]| -> BTreeMap<u32, f64> {
        let all = all.iter().filter(|p| (p.scatter < 1.) == low);
        all.map(|p| (p.id, area(p))).collect()
    };
    let (old, new) = (sizes(old), sizes(new));
    let most = old
        .values()
        .chain(new.values())
        .fold(0_f64, |a, &b| a.max(b));
    let of = |all: &BTreeMap<u32, f64>, id: &u32| all.get(id).copied().unwrap_or(0.);
    let off = |id: &u32| (of(&old, id) - of(&new, id)).abs();
    old.keys().chain(new.keys()).map(off).fold(0., f64::max) / most
}

/// Snakes cross a rolled pad and go on over bare ground, and get fainter on the way.
#[test]
fn snakes_do_not_end_at_an_edge() {
    let (mut world, drifts) = blown(Strips(|x| x < -12. || (-6. ..0.).contains(&x)), 14.);
    let mut old = picture(&mut world, &drifts, 1., Location::ZERO);
    for tick in 0..180 {
        let new = picture(&mut world, &drifts, TICK, Location::ZERO);
        for low in [true, false] {
            let jump = jump(&old, &new, low);
            assert!(jump < 0.1, "{jump} of a ball at once in tick {tick}");
        }
        old = new;
    }
    // 30 to 50 m behind the last loose snow.
    let eye = Location::new(40., 0., 0.);
    let mut sums = [0.; 2];
    for _ in 0..60 {
        for p in picture(&mut world, &drifts, 0.5, eye) {
            let [x, ..] = p.position.relative_to(eye);
            if p.scatter < 1. && x.abs() < 15. {
                sums[usize::from(x > 0.)] += area(&p);
            }
        }
    }
    let left = sums[1] / sums[0];
    assert!((0.5..0.95).contains(&left), "{left} of it 15 m further on");
}

/// The wind of the picture turns up at the pace of a gust, and not at once.
#[test]
fn a_new_wind_comes_in_smoothly() {
    let (mut world, drifts) = blown(Winter, 12.);
    let mut old = picture(&mut world, &drifts, 1., Location::ZERO);
    let pace = |all: &[Particle]| {
        let fast = |p: &Particle| f64::from(p.breeze[0]).hypot(f64::from(p.breeze[2]));
        all.iter()
            .filter(|p| p.scatter < 1.)
            .map(fast)
            .fold(0., f64::max)
    };
    let before = pace(&old);
    blow(&mut world, 18.);
    let mut most = 0_f64;
    for _ in 0..300 {
        let new = picture(&mut world, &drifts, TICK, Location::ZERO);
        most = most.max((pace(&new) - pace(&old)).abs());
        old = new;
    }
    assert!(
        pace(&old) > 1.3 * before,
        "{} after {before} m/s",
        pace(&old)
    );
    assert!(most < 0.05 * before, "{most} m/s in one tick");
}

#[test]
fn it_shows_in_any_chart() {
    let (mut world, drifts) = blown(Winter, 14.);
    world.step_empty(1., Location::ZERO);
    let eye = Location::ZERO.on(3);
    drifts.show(&mut world, eye);
    let all = world.particles();
    assert!(all.len() > 100 && all.iter().all(|p| p.position.chart == 3));
}

#[test]
fn a_storm_hangs_high_and_stays_within_what_can_be_drawn() {
    let (mut world, drifts) = blown(Beach, 16.);
    let sand = picture(&mut world, &drifts, 1., Location::ZERO);
    assert!(sand.iter().all(|p| p.material == Material::Sand));
    let (snakes, veil): (Vec<&Particle>, Vec<_>) = sand.iter().partition(|p| p.scatter < 1.);
    assert!(
        snakes.len() > 500 && veil.len() > 100,
        "{} balls of sand in snakes and {} of dust",
        snakes.len(),
        veil.len()
    );
    for (snow, speed) in [(true, 25.), (false, 25.), (true, 40.)] {
        let (mut world, drifts) = if snow {
            blown(Winter, speed)
        } else {
            blown(Beach, speed)
        };
        if snow {
            world.set_weather(1. / 3_600_000., -12., false);
        }
        for _ in 0..20 {
            let all = picture(&mut world, &drifts, 0.7, Location::ZERO);
            let count = all.len();
            assert!(
                (1000..2800).contains(&count),
                "{count} balls at {speed} m/s"
            );
            let ground = world.cover([0, 0]).top;
            let roof = if snow { 5. } else { 3.5 };
            let high = all.iter().filter(|p| p.position.local[1] > ground + roof);
            assert!(high.count() > 30, "nothing above the roof of a truck");
        }
    }
}

#[test]
fn no_blizzard_rises_from_snow_in_warm_rain() {
    let (mut world, drifts) = blown(Winter, 22.);
    let flies = |all: Vec<Particle>| {
        let snow = |p: &&Particle| p.material == Material::Snow;
        all.iter().filter(snow).count()
    };
    let cold = flies(picture(&mut world, &drifts, 1., Location::ZERO));
    world.set_weather(40. / 3_600_000., 5., false);
    (0..60).for_each(|_| world.step_empty(1., Location::ZERO));
    let warm = flies(picture(&mut world, &drifts, 1., Location::ZERO));
    assert!(
        cold > 1000 && warm == 0,
        "{cold} balls in the cold and {warm} in the rain"
    );
}

/// A truck disturbs the snow all around. The wind works on it a second later.
#[test]
fn snakes_run_on_over_ground_that_was_just_touched() {
    let (mut world, drifts) = blown(Winter, 14.);
    (0..5).for_each(|_| world.step_empty(1., Location::ZERO));
    let near = |world: &mut Domain| {
        let within = |p: &&Particle| {
            let [x, _, z] = p.position.relative_to(Location::ZERO);
            p.scatter < 1. && x.abs() < 8. && z.abs() < 8.
        };
        let all = picture(world, &drifts, TICK, Location::ZERO);
        all.iter().filter(within).map(area).sum::<f64>()
    };
    let before = near(&mut world);
    let brush = Brush {
        tool: Tool::Excavate,
        radius: 9.,
        strength: 0.05,
        ..Brush::default()
    };
    world.brush(Location::ZERO, brush, 0.02);
    for tick in 0..90 {
        let now = near(&mut world);
        assert!(now > 0.4 * before, "{now} m² of {before} in tick {tick}");
    }
}

#[test]
fn streamers_part_around_a_block() {
    let (mut open, free) = blown(Winter, 26.);
    let before = picture(&mut open, &free, 1., Location::ZERO);
    // Put the same incoming stream on either side of the dividing line.
    // At a fixed origin the random lattice can leave one side empty.
    let bead = before
        .iter()
        .filter(|p| p.scatter < 1.)
        .max_by(|a, b| a.radius.total_cmp(&b.radius))
        .expect("a streamer");
    let top = bead.position.local[1];
    for side in [-1., 1.] {
        let (mut blocked, drift) = blown(Winter, 26.);
        // Insert it between the step and the picture, before the ground
        // solver can change the supply in its shadow.
        blocked.step_empty(1., Location::ZERO);
        let centre = bead.position.translated([0., 1., -side * 0.6]);
        drift.stand(
            &mut blocked,
            [Block::new([2., 1., 1.2])],
            centre,
            [0., 0., 0., 1.],
        );
        drift.show(&mut blocked, Location::ZERO);
        let after = blocked.particles();
        let bent = after
            .iter()
            .find(|p| p.id == bead.id)
            .expect("the same bead");
        let [x, y, z] = bent.position.relative_to(centre);
        assert!(x.abs() < 1. && side * z > 1.2, "bead at {x}, {y}, {z}");
        assert!((bent.position.local[1] - top).abs() < 0.1);
        assert!(area(bent) > area(bead), "flank failed to brighten");
        for p in after.iter().filter(|p| p.haze && p.scatter < 1.) {
            let [x, _, z] = p.position.relative_to(centre);
            assert!(
                x.abs() >= 2. || z.abs() >= 1.2,
                "bead inside block at {x}, {z}"
            );
        }
    }
}

/// Extinction at driver height, averaged across a patch of road. The integral
/// of each Gaussian over the horizontal plane leaves its vertical profile.
fn extinction(all: &[Particle], eye: Location) -> f64 {
    let mut total = 0.;
    for p in all.iter().filter(|p| p.scatter >= 1.) {
        let [x, y, z] = p.position.relative_to(eye);
        if x.abs() < 5. && z.abs() < 9. {
            let width = f64::from(p.scatter);
            total += area(p) * (-0.5 * (y / width).powi(2)).exp()
                / (std::f64::consts::TAU.sqrt() * width);
        }
    }
    total / 180.
}

#[test]
fn fronts_sweep_downwind_leaving_clear_gaps() {
    for (mut world, drift) in [blown(Winter, 26.), blown(Beach, 26.)] {
        let eye = Location::new(0., world.cover([0, 0]).top + 1.5, 0.);
        let ahead = eye.translated([19.5, 0., 0.]);
        let mut road = Vec::new();
        for _ in 0..=40 {
            let all = picture(&mut world, &drift, 0.1, eye);
            assert!(all.len() < 3500, "{} puffs", all.len());
            road.push([extinction(&all, eye), extinction(&all, ahead)]);
        }
        let crest = road.iter().position(|v| v[0] > 0.12).expect("dense front");
        assert!(
            road[..crest].iter().any(|v| v[0] < 0.01) && road[crest..].iter().any(|v| v[0] < 0.01),
            "{road:?}"
        );
        assert!(
            road.windows(11)
                .any(|w| w[0][0] > 0.12 && w[0][1] < 0.03 && w[10][1] > 0.1 && w[10][0] < 0.03),
            "{road:?}"
        );
    }
}

#[test]
fn only_falling_snow_lifts_the_upper_veil() {
    let (mut world, drift) = blown(Winter, 26.);
    let ground = world.cover([0, 0]).top;
    let dry = picture(&mut world, &drift, TICK, Location::ZERO);
    assert!(dry.iter().any(|p| p.scatter >= 1.));
    assert!(
        dry.iter()
            .all(|p| p.position.local[1] < ground + 0.5 && p.scatter <= 1.1)
    );
    world.set_weather(0.5 / 3_600_000., -12., false);
    let snow = picture(&mut world, &drift, TICK, Location::ZERO);
    assert!(
        snow.iter()
            .any(|p| p.position.local[1] > ground + 5. && p.scatter > 3.)
    );
}

#[test]
fn near_the_eye_real_crystals_and_grains_fly_with_the_wind() {
    for ((mut world, drift), material, radius) in [
        (blown(Winter, 26.), Material::Snow, 0.0022),
        (blown(Beach, 26.), Material::Sand, 0.0007),
    ] {
        let eye = Location::new(0., world.cover([0, 0]).top + 1.5, 0.);
        let mut counts = Vec::new();
        for _ in 0..20 {
            picture(&mut world, &drift, 0.2, eye);
            let mut count = 0.;
            let mut parcels = 0;
            for p in world.particles().iter().filter(|p| !p.haze) {
                let [x, y, z] = p.position.relative_to(eye);
                assert!((1.5..=14.).contains(&x.hypot(y).hypot(z)));
                assert_eq!(p.within, Medium::Air);
                assert!(!p.water && p.solid_count >= 1. && p.solid_radius == radius);
                assert_eq!(p.material, material);
                if material == Material::Sand {
                    assert_eq!(p.mineral_area, [0., 1., 0., 0.]);
                }
                let [u, _, v] = world.wind_at(eye, 10.);
                let [x, _, z] = p.velocity;
                let alignment = (x * u + z * v) / (x.hypot(z) * u.hypot(v));
                assert!(
                    x > 10. && alignment > 0.95,
                    "velocity {:?} in wind {u}, {v}",
                    p.velocity
                );
                assert!(p.strip != [0.; 3] && p.arc != [0.; 3] && p.fan != [0.; 3]);
                count += p.solid_count;
                parcels += 1;
            }
            assert!((20..=48).contains(&parcels), "{parcels} parcels");
            counts.push(count);
        }
        assert!(
            counts.iter().copied().fold(0., f32::max)
                > 2. * counts.iter().copied().fold(f32::INFINITY, f32::min)
        );
    }
}
