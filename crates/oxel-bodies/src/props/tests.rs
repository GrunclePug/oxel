use super::{
    kinds::{GRANITE, Hold},
    sample::{POST, STONE},
    *,
};
use oxel_ground::{Column, Controls};

const DT: f64 = 1. / 60.;

#[test]
fn a_file_keeps_the_format() {
    for kind in [&*STONE, &*POST].into_iter().chain(kinds::all()) {
        check(kind);
    }
}
fn check(kind: &Kind) {
    let name = kind.name;
    let mesh = model::mesh(kind.glb).unwrap_or_else(|e| panic!("{name}: {e:#}"));
    assert!(
        mesh.ball.1 > 0. && !mesh.indices.is_empty(),
        "{name}: empty mesh"
    );
    let count: Vec<_> = mesh.levels.iter().map(|l| l.indices.len() / 3).collect();
    assert!(
        count.is_sorted_by(|a, b| a > b),
        "{name}: {count:?} triangles"
    );
    for corner in &mesh.corners {
        let long = glam::Vec3::from(corner.normal).length();
        assert!((long - 1.).abs() < 0.02, "{name}: a normal of {long}");
    }
    let body = kind.body();
    for hull in &body.hulls {
        assert!(
            hull.len() <= 32,
            "{name}: a hull with {} corners",
            hull.len()
        );
        let low = hull.iter().map(|p| p.y).fold(0., f64::min);
        assert!(
            low > -0.01 || kind.matter.hold != Hold::Loose,
            "{name}: a hull goes {low} m below the ground"
        );
    }
    // The hulls reach as far as what one sees, both ways.
    let seen = mesh.corners.iter().map(|c| f64::from(c.position[1]));
    let high = seen.fold(0., f64::max);
    assert!(
        (high - body.high).abs() < 0.06,
        "{name}: {high} m and {} m",
        body.high
    );
    if kind.matter.hold == Hold::Loose {
        assert!(
            body.high < 2.2 * body.wide,
            "{name} stands on its short side"
        );
    }
}
fn rule([x, z]: [f64; 2]) -> Option<Strewn> {
    // A road through the middle.
    (x.abs() > 5.).then_some(Strewn {
        stones: 4.,
        largest: if z > 0. { 3. } else { 0.8 },
    })
}
const FIELD: [[f64; 2]; 2] = [[-60., -60.], [60., 60.]];

#[test]
fn a_seed_gives_the_same_stones() {
    let show = |seed, field| format!("{:?}", strewn(&[&STONE], seed, field, rule));
    assert_eq!(show(5, FIELD), show(5, FIELD));
    assert_ne!(show(5, FIELD), show(6, FIELD));
}

#[test]
fn granite_weighs_what_it_should() {
    let cut = Cut {
        up: DVec3::Y,
        deep: 0.2,
    };
    let solid = STONE.solid(1., Hold::Loose, cut);
    // An ellipsoid with half axes of 0.5, 0.35 and 0.5 m, and its hull with 7 sides.
    let whole = GRANITE.density * TAU * 2. / 3. * 0.5 * 0.35 * 0.5;
    let share = solid.mass() / whole;
    assert!((0.6..1.02).contains(&share), "{share} of {whole} kg");
}

/// Firm soil with a little sand on it, as beside a road.
fn verge(_: [f64; 2]) -> Column {
    Column {
        soil: [0.2, 0.5, 0.2, 0.],
        compaction: 0.8,
        ..Column::default()
    }
}
/// The pickup on its way along Z, and what it meets there.
struct Ride {
    world: Domain,
    things: Things,
    /// Seconds in a tick.
    dt: f64,
}
impl Ride {
    fn new(all: &[Thing]) -> Self {
        let mut world = Domain::new_with_pickup(verge);
        let bodies = Bodies::join(&mut world);
        let things = Things::lay(&world, &bodies, all);
        Self {
            world,
            things,
            dt: DT,
        }
    }
    fn tick(&mut self, controls: Controls) {
        self.things.gather(&mut self.world);
        self.world.step_among(self.dt, controls, None, &mut []);
        self.things.follow(&mut self.world);
    }
    /// Keep a speed in m/s for one tick, holding the line along X = 0.
    fn at(&mut self, speed: f64) {
        let pose = self.world.pose();
        let x = pose.position.relative_to(Location::ZERO)[0];
        let [vx, _, vz] = pose.velocity;
        let steer = (-x * 0.15 - vx * 0.1).clamp(-0.25, 0.25);
        self.tick(Controls {
            throttle: ((speed - vz) * 0.8).clamp(0., 1.),
            steer,
            ..Controls::default()
        });
    }
    fn z(&self) -> f64 {
        self.world.pose().position.relative_to(Location::ZERO)[2]
    }
    /// How far the lowest part of a rod of a thing leans, rad.
    fn leans(&self, which: u32, member: u8) -> f64 {
        let seen = self.things.seen();
        (seen.apart.iter())
            .filter(|p| (p.which, p.member) == (which, member))
            .map(|p| (p.turn * DVec3::Y).y.clamp(-1., 1.).acos())
            .fold(0., f64::max)
    }
}
/// Both at 20 km/h and 80 km/h the sign folds or breaks and the pickup drives over it.
#[test]
fn a_pickup_at_20_and_80_km_h_hits_a_sign() {
    for (target, far) in [(20. / 3.6, 20.), (80. / 3.6, 120.)] {
        let mut ride = Ride::new(&[Thing::new(&kinds::ACCESSIBLE_SIGN, [0.3, far], 0.)]);
        let mut met = 0.;
        let mut high_plate = 0_f64;
        for _ in 0..(20. / DT) as usize {
            ride.at(target);
            let seen = ride.things.seen();
            if seen.apart.is_empty() {
                met = ride.world.pose().velocity[2];
            }
            for p in seen.apart.iter().filter(|p| p.member == 1) {
                high_plate = high_plate.max(p.at.relative_to(Location::ZERO)[1]);
            }
            if ride.z() > far + 10. {
                break;
            }
        }
        let (z, speed) = (ride.z(), ride.world.pose().velocity[2]);
        let post = ride
            .things
            .seen()
            .apart
            .iter()
            .filter(|p| p.member == 0)
            .count();
        let leans = ride.leans(0, 0);
        assert!(
            (met - target).abs() < 2.5,
            "target {target:.1} m/s, met at {met:.1}"
        );
        assert!(
            z > far + 10. && speed > 0.5 * target,
            "{z} m at {speed} m/s"
        );
        assert!(
            post >= 2 && leans > 0.8,
            "target={target:.1} met={met:.1} z={z:.1} x={:.2} speed={speed:.1}: {post} parts, lean {leans:.2} rad, apart={}",
            ride.world.pose().position.relative_to(Location::ZERO)[0],
            ride.things.seen().apart.len()
        );
        if target < 10. {
            assert!(
                high_plate < 3.0,
                "at 20 km/h the plate catapulted to {high_plate:.2} m"
            );
        }
    }
}
