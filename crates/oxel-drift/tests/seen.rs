//! What shows of drifting snow is as much as flies.
use oxel_drift::Drifts;
use oxel_ground::{Column, Domain, Geology, Location, Particle, Wind};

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
            x.hypot(z) < 20.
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
