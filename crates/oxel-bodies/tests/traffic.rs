//! Isolate the impulse from the ground, engine and suspension forces.
use oxel_bodies::{
    Bodies,
    bumps::{Bumps, Mover, shove_vehicle, vehicle_body},
};
use oxel_ground::{Column, Domain, Ground, Guest, Location, Road};
use oxel_systems::{Body, Push, math::*, pieces::Pieces};
use oxel_vehicle::{Build, CoatLoad, Vehicle, fleet, rigid::Parking};
use std::sync::Arc;

struct Car {
    id: usize,
    car: Vehicle,
    pieces: Pieces,
    park: Parking,
    dt: f64,
    got: usize,
    road: bool,
    origin: Location,
}
struct Flat;
impl Ground for Flat {
    fn sample(&self, _: f64, _: f64) -> oxel_systems::ground::Surface {
        Default::default()
    }
}
impl Road for Flat {}
impl Car {
    fn new(id: usize, build: Arc<Build>, x: f64, z: f64, angle: f64, speed: f64) -> Self {
        let pieces = build.pieces();
        let mut car = Vehicle::new(build).put(x, z, angle, &Flat);
        car.velocity = [0., 0., speed];
        car.sync_wheels();
        Self {
            id,
            car,
            pieces,
            park: Default::default(),
            dt: 1. / 60.,
            got: 0,
            road: false,
            origin: Location::ZERO,
        }
    }
    fn momenta(&self) -> [Vec3; 2] {
        let (p, l) = self.car.momenta();
        [p, add(l, cross(self.car.center_of_mass(), p))]
    }
}
impl Guest for Car {
    fn at(&self) -> Location {
        self.origin.translated(self.car.position)
    }
    fn undisturbed(&mut self, _: &dyn Road, _: Location) -> bool {
        self.park.asleep()
    }
    fn vehicle(&mut self, origin: Location) -> Option<(&mut Vehicle, oxel_vehicle::Controls)> {
        if !self.road {
            return None;
        }
        self.car.translate(self.origin.relative_to(origin));
        self.origin = origin;
        Some((&mut self.car, Default::default()))
    }
    fn meet(&mut self, _: &mut dyn Ground, _: Location, dt: f64) {
        assert!(
            !self.road,
            "a road vehicle must get the parallel wheel search"
        );
        self.car
            .translate(scale(self.car.momenta().0, dt / self.car.mass()));
    }
}
impl Mover for Car {
    fn solid(&mut self) -> Vec<(Body, Pieces)> {
        vec![(
            vehicle_body(&self.car, self.at(), self.dt),
            self.pieces.clone(),
        )]
    }
    fn shove(&mut self, _: usize, p: Push) {
        if shove_vehicle(&mut self.car, &mut self.park, p) {
            self.got += 1;
        }
    }
}
fn collide<const N: usize>(cars: [Car; N], rev: bool, dt: f64, ticks: usize) -> [Car; N] {
    run(cars, rev, dt, ticks, |_, _| {})
}
fn run<const N: usize>(
    mut cars: [Car; N],
    rev: bool,
    dt: f64,
    ticks: usize,
    tune: impl FnOnce(&Bodies, &mut Domain),
) -> [Car; N] {
    let mut world = Domain::new_empty(|_: [f64; 2]| Column::default());
    let bodies = Bodies::join(&mut world);
    bodies.report_impacts(&mut world, Some(0.1));
    tune(&bodies, &mut world);
    let mut bumps = Bumps::default();
    if rev {
        cars.reverse();
    }
    for c in &mut cars {
        c.dt = dt;
    }
    let total = |cars: &[Car; N]| {
        cars.iter()
            .map(Car::momenta)
            .fold([[0.; 3]; 2], |a, b| [add(a[0], b[0]), add(a[1], b[1])])
    };
    let before = total(&cars);
    let mut hits = 0;
    let mut residual = [0_f64; 2];
    for _ in 0..ticks {
        bumps.meet(
            &mut world,
            cars.iter_mut()
                .map(|c| (c.id, c as &mut (dyn Mover + Send))),
        );
        let mut guests = cars.each_mut().map(|c| bumps.guest(c.id, c));
        world.step_among(
            dt,
            Default::default(),
            Some(Location::ZERO),
            &mut guests.each_mut().map(|g| g as &mut (dyn Guest + Send)),
        );
        hits += bodies.impacts(&world).len();
        let after = total(&cars);
        for k in 0..2 {
            residual[k] = residual[k].max(norm(sub(after[k], before[k])));
        }
    }
    if rev {
        cars.reverse();
    }
    assert!(cars.iter().all(|c| c.got > 0));
    assert!(hits > 0);
    assert!(residual[0] < 1e-8 && residual[1] < 1e-8, "{residual:?}");
    cars
}

fn sedans(gap: f64) -> [Car; 2] {
    let build = fleet::sedan();
    let nose = build
        .body
        .shell
        .iter()
        .map(|p| p[1][2])
        .reduce(f64::max)
        .expect("front bumper");
    let start = nose + gap * 0.5;
    let speed = 30. / 3.6;
    [
        Car::new(1, build.clone(), 0., -start, 0., speed),
        Car::new(2, build, 0., start, std::f64::consts::PI, -speed),
    ]
}

#[test]
fn head_on_at_thirty_kmh_each() {
    for dt in [1. / 60., 1. / 15., 1. / 240.] {
        let run = |rev| collide(sedans(0.02), rev, dt, 2);
        let [a, b] = run(false);
        let [c, d] = run(true);
        assert_eq!(a.car.velocity, c.car.velocity);
        assert_eq!(b.car.angular_velocity, d.car.angular_velocity);
        // K. L. Monson (1995), fig. 5.32, transverse full frontal at ≈61 km/h closing.
        // https://vesselmechanics.mech.utah.edu/wp-content/uploads/2017/09/Monson-KL.-Mag-mech-restitution.-Thesis-1995.pdf
        let e = (b.car.velocity[2] - a.car.velocity[2]) / (60. / 3.6);
        assert!((e - 0.14).abs() < 0.025, "e={e}");
    }
}

#[test]
fn offset_blow_balances_both_momenta() {
    let run = |rev| {
        // Make contact late, with a displaced centre of mass and an
        // oblique closing velocity. The delayed part still has to act
        // at the original contact after both cars have moved.
        let mut pickup = Car::new(1, fleet::pickup(), 0., -2.65, 0., 8.);
        pickup.car.wears(0, CoatLoad::mass(4.), 0.6);
        pickup.car.body_wears(CoatLoad::mass(12.));
        let mass = pickup.car.mass();
        let cars = collide(
            [pickup, Car::new(2, fleet::sedan(), 0.9, 2.7, 2.9, -7.)],
            rev,
            1. / 15.,
            3,
        );
        assert_eq!(cars[0].car.mass(), mass);
        assert_eq!(cars[0].car.wheels[0].coating_kg, 4.);
        cars
    };
    let [a, b] = run(false);
    let [c, d] = run(true);
    assert_eq!(a.car.velocity, c.car.velocity);
    assert_eq!(b.car.angular_velocity, d.car.angular_velocity);
}

#[test]
fn simultaneous_blows_do_not_depend_on_registration_order() {
    let run = |rev| {
        collide(
            [
                Car::new(1, fleet::pickup(), 0., -4.95, 0., 8.),
                Car::new(2, fleet::sedan(), 0.15, 0., 0., 0.),
                Car::new(3, fleet::sedan(), 0., 4.7, std::f64::consts::PI, -7.),
            ],
            rev,
            1. / 60.,
            6,
        )
    };
    for (a, b) in run(false).iter().zip(run(true)) {
        assert_eq!(a.car.momenta(), b.car.momenta());
    }
}

#[test]
fn shared_sideways_motion_does_not_spin_a_late_frontal_hit() {
    let run = |side| {
        let mut cars = sedans(0.8);
        for c in &mut cars {
            c.car.velocity[0] = side;
            c.car.sync_wheels();
        }
        collide(cars, false, 1. / 15., 2)
    };
    for (a, b) in run(0.).iter().zip(run(10.)) {
        let diff = norm(sub(a.car.angular_velocity, b.car.angular_velocity));
        assert!(diff < 1e-8, "spin changed by {diff} rad/s");
    }
}

#[test]
#[ignore = "Twenty iterations of every traffic case under solver contention"]
fn traffic_keeps_its_momenta_with_busy_workers() {
    let cases: [fn(); 4] = [
        head_on_at_thirty_kmh_each,
        offset_blow_balances_both_momenta,
        simultaneous_blows_do_not_depend_on_registration_order,
        shared_sideways_motion_does_not_spin_a_late_frontal_hit,
    ];
    std::thread::scope(|scope| {
        for &[first, second] in cases.as_chunks::<2>().0 {
            scope.spawn(move || {
                for _ in 0..20 {
                    first();
                    second();
                }
            });
        }
    });
}
