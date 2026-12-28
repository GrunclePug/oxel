//! Vehicles that come to a world beside the pickup that belongs to it.
use oxel_ground::{Column, Controls, Domain, Guest, Location, Road, systems::ground::Ground};
use oxel_vehicle::{Vehicle, fleet, rigid::Lent};

const DT: f64 = 1. / 60.;
/// Metres of water over a level bed of rock.
const DEEP: f64 = 0.55;

struct Drives {
    v: Vehicle,
    origin: Location,
}
impl Drives {
    /// A buggy at rest at a place.
    fn at(x: f64, z: f64) -> Self {
        let build = fleet::buggy();
        let mut v = Vehicle::new(build);
        v.first = 16;
        v.translate([x, 0., z]);
        Self {
            v,
            origin: Location::ZERO,
        }
    }
}
impl Guest for Drives {
    fn at(&self) -> Location {
        self.origin.translated(self.v.position)
    }
    fn meet(&mut self, _: &mut dyn Ground, _: Location, _: f64) {
        unreachable!("it asks for the road")
    }
    fn drive(&mut self, road: &mut dyn Road, origin: Location, dt: f64) {
        self.v.translate(self.origin.relative_to(origin));
        self.origin = origin;
        self.v.step(dt, brake(), &mut Lent(road));
    }
}
fn brake() -> oxel_vehicle::Controls {
    Controls {
        brake: true,
        ..Default::default()
    }
    .into()
}
fn pool(_: [f64; 2]) -> Column {
    Column {
        water_level: Some(DEEP),
        ..Default::default()
    }
}
fn run(world: &mut Domain, seconds: f64, guests: &mut [&mut (dyn Guest + Send)]) {
    for _ in 0..(seconds / DT).round() as usize {
        let stand = Controls {
            brake: true,
            ..Default::default()
        };
        world.step_among(DT, stand, Some(Location::ZERO), guests);
    }
}
/// Level of the water at a place.
fn level(world: &Domain, x: f64, z: f64) -> f64 {
    let here = world.sample(Location::new(x, 0., z));
    here.height + here.water
}

/// Each holds back the water where it stands itself. What the other one holds back is no
/// push for it.
#[test]
fn two_that_stand_in_one_pool_stand_as_each_does_alone() {
    let mut alone = Domain::new_with_pickup(pool);
    run(&mut alone, 3., &mut []);
    let mut empty = Domain::new_empty(pool);
    let mut single = Drives::at(3.5, 0.);
    run(&mut empty, 3., &mut [&mut single]);

    let mut both = Domain::new_with_pickup(pool);
    let mut other = Drives::at(3.5, 0.);
    run(&mut both, 3., &mut [&mut other]);
    let off = both.pose().position.relative_to(alone.pose().position);
    assert!(
        off.iter().all(|x| x.abs() < 0.01),
        "the pickup is {off:?} off"
    );
    let off = other.at().relative_to(single.at());
    assert!(
        off.iter().all(|x| x.abs() < 0.01),
        "the buggy is {off:?} off"
    );
}

#[test]
fn one_that_is_set_down_elsewhere_or_leaves_makes_no_hole_and_no_wave() {
    let mut world = Domain::new_empty(pool);
    let mut guest = Drives::at(0., 0.);
    run(&mut world, 2., &mut [&mut guest]);
    world.let_go(guest.v.first);
    guest = Drives::at(12., 0.);
    run(&mut world, 3., &mut [&mut guest]);
    for (x, z) in [(0., 0.), (1., 1.5), (-1., -1.5)] {
        let off = level(&world, x, z) - DEEP;
        assert!(off.abs() < 0.03, "{off} m at {x}, {z}");
    }
    // Nobody has to say that it is gone for good.
    run(&mut world, 3., &mut []);
    for (x, z) in [(12., 0.), (13., 1.5), (11., -1.5)] {
        let off = level(&world, x, z) - DEEP;
        assert!(off.abs() < 0.03, "{off} m at {x}, {z}");
    }
}
