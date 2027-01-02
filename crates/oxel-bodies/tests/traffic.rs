//! Isolate the impulse from the ground, engine and suspension forces.
use oxel_bodies::{
    Bodies,
    bumps::{Bumps, Mover, shove_vehicle, vehicle_body},
};
use oxel_ground::{Column, Domain, Ground, Guest, Location, Road};
use oxel_systems::{Body, Push, math::*, pieces::Pieces};
use oxel_vehicle::{Build, CoatLoad, Controls, Vehicle, fleet, rigid::Parking};
use std::sync::Arc;

struct Car {
    id: usize,
    car: Vehicle,
    pieces: Pieces,
    park: Parking,
    dt: f64,
    got: usize,
    road: Option<Controls>,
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
            road: None,
            origin: Location::ZERO,
        }
    }
    fn drive_among(&mut self, world: &mut Domain, bumps: &mut Bumps<usize>, at: Location) {
        bumps.meet(world, [(self.id, self as &mut (dyn Mover + Send))]);
        world.step_among(
            self.dt,
            Default::default(),
            Some(at),
            &mut [&mut bumps.guest(self.id, self)],
        );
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
    fn vehicle(&mut self, origin: Location) -> Option<(&mut Vehicle, Controls)> {
        let controls = self.road?;
        self.car.translate(self.origin.relative_to(origin));
        self.origin = origin;
        Some((&mut self.car, controls))
    }
    fn meet(&mut self, _: &mut dyn Ground, _: Location, dt: f64) {
        assert!(
            self.road.is_none(),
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

fn fallen_pine(thick: f64, at: Location, along: [f64; 2]) -> (Domain, oxel_plants::forest::Forest) {
    use oxel_plants::{Tree, forest::Forest, species::PINE};
    let mut world = Domain::new_empty(|_: [f64; 2]| Column {
        hardness: 1.,
        asphalt: 1.,
        ..Default::default()
    });
    Bodies::join(&mut world);
    let forest = Forest::join(&mut world);
    let [x, z] = along;

    let tree = Tree::new(&PINE, thick, 20.);
    let name = forest.plant(&mut world, tree, at, 0.);
    forest.saw(&mut world, name, 0.4, [x, 0., z]);
    for _ in 0..60 * 25 {
        world.step_empty(1. / 60., at);
        if forest.awake(&world) == 0 {
            break;
        }
    }
    (world, forest)
}

/// A rescue or an old save can leave a stem inside the frame or a rim.
/// Even lifting the vehicle by the full diameter would cost only m g d.
#[test]
fn a_vehicle_put_down_on_a_log_does_not_launch() {
    let mut worst = 0f64;
    for (build, thick, z) in [
        (fleet::pickup(), 0.7, 0.),
        (fleet::pickup(), 0.7, 1.2),
        (fleet::pickup(), 0.7, 2.2),
        (fleet::motorcycle(), 0.3, 0.),
    ] {
        for hz in [30, 60, 240] {
            let (mut world, _forest) = fallen_pine(thick, Location::ZERO, [1., 0.]);
            let mut c = Car::new(1, build.clone(), 4., z, 0., 0.);
            c.car.first = 4;
            c.dt = 1. / f64::from(hz);
            c.road = Some(Controls {
                brake: true,
                handbrake: true,
                engine_off: true,
                ..Default::default()
            });
            let mut bumps = Bumps::default();
            let start = c.at();
            let (mut head, mut peak, mut rise) = (0f64, 0f64, 0f64);
            for _ in 0..2 * hz {
                c.drive_among(&mut world, &mut bumps, Location::ZERO);
                let height = c.at().relative_to(start)[1];
                let speed = c.car.speed();
                peak = peak.max(speed);
                rise = rise.max(height);
                head = head.max(height + speed.powi(2) / (2. * c.car.gravity));
            }
            println!(
                "{} at {z} m, {hz} Hz, {peak:.3} m/s, rose {rise:.3} m, head {head:.3} m",
                build.name
            );
            worst = worst.max(head / thick);
        }
    }
    assert!(worst <= 1., "rose by {worst} diameters");
}

/// Cut a pine and let it settle. Watch the moving hub and the timber,
/// even as the trunk rolls away or the link under the wheel changes.
#[test]
fn a_felled_pine_carries_the_wheel_at_any_rate() {
    use glam::{DQuat, DVec3};
    use oxel_bodies::rapier::parry::{
        bounding_volume::Aabb,
        query::{Ray, RayCast},
    };

    for (build, angle, speed) in [
        (fleet::motorcycle(), 90f64, 0.5),
        (fleet::motorcycle(), 60., 0.),
        (fleet::pickup(), 90., 0.5),
    ] {
        let cross = |hz: usize| {
            let (x, z) = angle.to_radians().sin_cos();
            let at = Location::new(-4. * x, 0., -4. * z);
            let (mut world, forest) = fallen_pine(0.3, at, [x, z]);
            let fallen = |world: &Domain| {
                forest
                    .moved(world)
                    .into_iter()
                    .find(|p| !p.rooted)
                    .expect("the cut stem")
            };
            let log = fallen(&world);
            assert!(log.asleep);
            let side =
                DVec3::from_array(log.origin.relative_to(Location::ZERO)) + log.links[0].body.0;
            let (x0, z0) = (side.x + 4. * x, side.z + 4. * z);
            let mut c = Car::new(1, build.clone(), x0, z0 - 2., 0., speed);
            c.dt = 1. / hz as f64;
            c.road = Some(Controls {
                throttle: 0.4,
                ..Default::default()
            });
            c.car.first = 4;
            c.car.roll_at(speed);
            let mut bumps = Bumps::default();
            let mut nearest = f64::INFINITY;
            let (mut supported, mut over) = (false, false);
            for _ in 0..2 * hz {
                c.drive_among(&mut world, &mut bumps, at);
                let log = fallen(&world);
                let centre = DVec3::from_array(c.at().relative_to(log.origin));
                let turn = DQuat::from_array(c.car.orientation);
                for l in &log.links {
                    let (foot, q) = l.body;
                    let axis = q * DVec3::Y;
                    let len = l.span[1] - l.span[0];
                    let back = turn.conjugate();
                    let ray = Ray::new(back * (foot - centre), back * axis);
                    for [low, high] in &build.body.shell {
                        let part = Aabb::new((*low).into(), (*high).into());
                        assert!(!part.intersects_local_ray(&ray, len), "stem in the frame");
                    }
                    for w in &c.car.wheels {
                        let hub = centre + DVec3::from_array(sub(w.position, c.car.position));
                        let axle = turn * DVec3::from_array(w.local_axle());
                        // The stem where it crosses the middle plane of the wheel.
                        let s = axle.dot(hub - foot) / axle.dot(axis);
                        if (0. ..=len).contains(&s) {
                            let gap = hub - foot - axis * s;
                            nearest = nearest.min(gap.length() - w.mount.tyre.radius);
                            over |=
                                gap.dot(axis.cross(DVec3::Y)) > 0. && gap.y > w.mount.tyre.radius;
                        }
                        supported |= w.patches.iter().any(|p| p.load > 0. && p.normal[2] < 0.);
                    }
                }
            }
            assert!(
                supported && over && nearest > 0.,
                "{} {angle}° at {hz} Hz, gap {nearest}, supported {supported}, over {over}",
                build.name
            );
            nearest
        };
        let [slow, fast] = [30, 240].map(cross);
        // The closest approaches agree to within the tyre's static deflection.
        assert!(
            (slow - fast).abs() < build.mounts[0].squeezed(),
            "{} {angle}° {slow} {fast}",
            build.name
        );
    }
}
