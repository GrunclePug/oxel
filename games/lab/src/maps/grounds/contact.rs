//! Coast into each obstacle with the engine stopped. In particular a parked vehicle
//! has no supply of energy with which to throw itself off a wheel stop.
use super::Thing;
use oxel_bodies::{
    Bodies, Pose, Shape, Solid,
    bumps::{self, Bumps, Mover},
};
use oxel_ground::{
    Column, Controls, Domain, Ground, Guest, Location, Road, Vehicle, VehicleControls,
    systems::{Body, Push, Slot, ground::Surface, math::*, pieces::Pieces},
};
use oxel_bodies::props::{Things, kinds};
use oxel_vehicle::{Build, fleet, rigid::Parking};
use std::sync::{Arc, LazyLock};

struct Driver {
    v: Vehicle,
    origin: Location,
    parts: Pieces,
    dt: f64,
    brake: bool,
    rider: Option<VehicleControls>,
}
impl Guest for Driver {
    fn at(&self) -> Location {
        self.origin.translated(self.v.position)
    }
    fn supports(&self, hold: &mut dyn FnMut(Location)) {
        for w in &self.v.wheels {
            hold(self.origin.translated(w.position));
        }
    }
    fn meet(&mut self, _: &mut dyn Ground, _: Location, _: f64) {
        unreachable!("runs on wheels")
    }
    fn vehicle(&mut self, origin: Location) -> Option<(&mut Vehicle, VehicleControls)> {
        self.v.translate(self.origin.relative_to(origin));
        self.origin = origin;
        Some((
            &mut self.v,
            VehicleControls {
                engine_off: self.rider.is_none(),
                brake: self.brake,
                ..self.rider.unwrap_or_default()
            },
        ))
    }
}
impl Mover for Driver {
    fn solid(&mut self) -> Vec<(Body, Pieces)> {
        vec![(
            bumps::vehicle_body(&self.v, self.at(), self.dt),
            self.parts.clone(),
        )]
    }
    fn shove(&mut self, _: usize, push: Push) {
        bumps::shove_vehicle(&mut self.v, &mut Parking::default(), push);
    }
}

struct Bed<'a>(&'a Domain);
impl Ground for Bed<'_> {
    fn sample(&self, x: f64, z: f64) -> Surface {
        let here = self.0.sample(Location::new(x, 0., z));
        Surface {
            height: here.height,
            water_depth: here.water,
            ..Default::default()
        }
    }
}
impl Road for Bed<'_> {}

struct Course {
    world: Domain,
    bumps: Bumps<u8>,
    props: Things,
    driver: Driver,
    probe: Option<Probe>,
    loose: Option<(Slot, f64, Vec3)>,
}
#[derive(Clone, Copy, Debug)]
enum Obstacle {
    Stop([f64; 2]),
    Step,
    Rock,
    Block,
    Pinched,
    Flood,
    Lake,
    Bank,
}

const STOPS: [[f64; 2]; 6] = [
    [-53.45, 18.],
    [-53.4, 44.5],
    [-52.2, 58.5],
    [-52.2, 69.5],
    [-38.8, -2.5],
    [46.8, 30.],
];
fn stop(place: [f64; 2]) -> Thing {
    static THINGS: LazyLock<Vec<Thing>> = LazyLock::new(super::things);
    THINGS
        .iter()
        .find(|t| {
            (t.at[0] - place[0]).abs() < 1e-8
                && (t.at[1] - place[1]).abs() < 1e-8
                && std::ptr::eq(t.kind, &kinds::WHEEL_STOP)
        })
        .expect("authored wheel stop")
        .clone()
}
impl Course {
    fn new(
        build: Arc<Build>,
        obstacle: Obstacle,
        hz: u32,
        angle: f64,
        one: bool,
        kmh: f64,
    ) -> Self {
        let (mut world, x, z) = match obstacle {
            Obstacle::Flood => (Domain::new_empty(oxel_server::grounds::Grounds), -37.5, 12.),
            Obstacle::Bank => {
                let [x, z] = crate::maps::lake::LANDING;
                (Domain::new_empty(crate::maps::lake::Lake), x, z)
            }
            Obstacle::Lake => (Domain::new_empty(crate::maps::lake::Lake), -3.4, 7.),
            _ => (
                Domain::new_empty(|_: [f64; 2]| Column {
                    hardness: 1.,
                    joints: 0.,
                    ..Default::default()
                }),
                0.,
                0.,
            ),
        };
        let bodies = Bodies::join(&mut world);
        let mut v = Vehicle::new(build.clone());
        let front = v
            .wheels
            .iter()
            .map(|w| w.position[2])
            .fold(f64::NEG_INFINITY, f64::max);
        let rear = v
            .wheels
            .iter()
            .map(|w| w.position[2])
            .fold(f64::INFINITY, f64::min);
        let track = v
            .wheels
            .iter()
            .map(|w| w.position[0].abs())
            .fold(0., f64::max);
        let parked = kmh == 0.;
        let mut things = Vec::new();
        let mut loose = None;
        let mut probe = None;
        let mut high = 0.;
        match obstacle {
            Obstacle::Stop(place) => {
                let mut t = stop(place);
                high = 0.1 * t.scale - t.sunk;
                t.yaw = angle;
                t.at = [if one { 1.3 * track } else { 0. }, 0.];
                probe = Some(Probe::of(&t));
                things.push(t);
            }
            Obstacle::Step => {
                high = 0.10;
                let half = if one { 0.5 * track } else { 2. / angle.cos() };
                let lead = [if one { track } else { 0. }, 0.5 * high, 0.];
                probe = Some(Probe {
                    foot: lead,
                    turn: turn(Y, angle),
                    shape: ShapeCheck::Step { half, high },
                });
                bodies.lay(
                    &mut world,
                    Solid::new(Shape::cuboid([half, high / 2., 15.]), 2400.),
                    Pose::at(
                        Location::ZERO.translated(add(lead, rotate(turn(Y, angle), [0., 0., 15.]))),
                    )
                    .turned(Y, angle),
                    true,
                );
            }
            Obstacle::Block | Obstacle::Pinched | Obstacle::Rock => {
                let radius = 0.06;
                let block = !matches!(obstacle, Obstacle::Rock);
                if matches!(obstacle, Obstacle::Pinched) {
                    let mut back = stop(STOPS[4]);
                    back.at = [track, 0.10 + 0.075 * back.scale + 0.001];
                    things.push(back);
                }
                let (shape, axis) = if block {
                    (
                        Shape::cuboid([0.16, radius, 0.10]),
                        [
                            0.06_f64.hypot(0.10).powi(2) / 3.,
                            0.16_f64.hypot(0.10).powi(2) / 3.,
                            0.16_f64.hypot(0.06).powi(2) / 3.,
                        ],
                    )
                } else {
                    (Shape::ball(radius), [0.4 * radius * radius; 3])
                };
                let born = if block {
                    ShapeCheck::Block([0.16, radius, 0.10])
                } else {
                    ShapeCheck::Stone(radius)
                };
                probe = Some(Probe {
                    foot: [track, radius, 0.],
                    turn: turn(Y, angle),
                    shape: born,
                });
                let solid = Solid::new(shape, 2400.);
                let kg = solid.mass();
                let slot = bodies.add(
                    &mut world,
                    solid,
                    Pose::at(Location::new(track, radius, 0.)).turned(Y, angle),
                );
                loose = Some((slot, kg, scale(axis, kg)));
                high = 2. * radius;
            }
            _ => {}
        }
        let props = Things::lay(&world, &bodies, &things);
        let wet = matches!(obstacle, Obstacle::Lake | Obstacle::Flood | Obstacle::Bank);
        let start = if matches!(obstacle, Obstacle::Bank) {
            z - front - 0.6
        } else if wet {
            z
        } else if parked {
            -rear
        } else {
            -front - (0.9 + angle.sin().abs() * track) / angle.cos()
        };
        v = v.put(x, start, 0., &Bed(&world));
        v.first = 4;
        v.power.stop();
        if parked {
            v.translate([0., high, 0.]);
        }
        let driver = Driver {
            v,
            origin: Location::ZERO,
            parts: build.pieces(),
            dt: 1. / f64::from(hz),
            brake: parked,
            // The engine stays stopped. A stationary bike needs a real
            // foot, as does one coasting at walking pace into the water.
            rider: (build.rider.is_some() && (parked || wet)).then(VehicleControls::default),
        };
        let mut course = Self {
            world,
            bumps: Bumps::default(),
            props,
            driver,
            loose,
            probe,
        };
        if !parked {
            for _ in 0..hz / 4 {
                course.advance();
            }
            course.driver.v.roll_at(kmh / 3.6);
        }
        course
    }
    fn advance(&mut self) {
        let who = &mut self.driver;
        let (dt, at) = (who.dt, who.at());
        self.bumps
            .meet(&mut self.world, [(1, who as &mut (dyn Mover + Send))]);
        self.props.gather(&mut self.world);
        self.world.step_among(
            dt,
            Controls::default(),
            Some(at),
            &mut [&mut self.bumps.guest(1, who)],
        );
        self.props.follow(&mut self.world);
    }
    fn centre(&self) -> Vec3 {
        self.driver
            .origin
            .translated(self.driver.v.center_of_mass())
            .relative_to(Location::ZERO)
    }
    fn energy(&self) -> f64 {
        let v = &self.driver.v;
        let body = &v.build.body;
        let angular = |spin: Vec3, inertia: Vec3| 0.5 * dot(spin.map(|w| w * w), inertia);
        let mut energy = v.mass() * v.gravity * self.centre()[1]
            + 0.5 * body.mass * dot(v.velocity, v.velocity)
            + angular(inverse(v.orientation, v.angular_velocity), body.inertia.0);
        for w in &v.wheels {
            energy += 0.5
                * (w.mass() * dot(w.velocity, w.velocity) + w.inertia() * w.omega.powi(2))
                + w.mount.spring.energy(w.travel);
            for patch in w.patches {
                energy += 0.5 * w.mount.tyre.stiffness * patch.compression.powi(2);
            }
        }
        for bar in &v.build.bars {
            let [a, b] = bar.wheels;
            energy += 0.5 * bar.rate * (v.wheels[a].travel - v.wheels[b].travel).powi(2);
        }
        if let Some((slot, kg, inertia)) = self.loose {
            let ports = self.world.ports();
            let o = self
                .world
                .graph()
                .look(&ports.bodies)
                .last(slot)
                .expect("loose body state")[0];
            let [x, y, z, a, b, c] = o.twist;
            energy += kg
                * (v.gravity * o.at.relative_to(Location::ZERO)[1] + 0.5 * (x * x + y * y + z * z))
                + angular(inverse(o.turn, [a, b, c]), inertia);
        }
        energy
    }
}
// Probe the authored surfaces independently of the collision engine. A point of
// concrete is inside the drawn rubber if it lies inside the free tyre AND on the
// tyre side of every supporting plane. Also probe the metal, which cannot bend.
#[derive(Clone, Copy)]
struct Probe {
    foot: Vec3,
    turn: Quat,
    shape: ShapeCheck,
}
#[derive(Clone, Copy)]
enum ShapeCheck {
    Kerb(f64),
    Step { half: f64, high: f64 },
    Block(Vec3),
    Stone(f64),
}
impl Probe {
    fn of(t: &Thing) -> Self {
        Self {
            foot: [t.at[0], -t.sunk, t.at[1]],
            turn: turn(Y, t.yaw),
            shape: ShapeCheck::Kerb(t.scale),
        }
    }
    fn check(&self, driver: &Driver, peaks: &mut Peak) {
        let vehicle = &driver.v;
        let foot = Location::ZERO
            .translated(self.foot)
            .relative_to(driver.origin);
        let (middle, half) = match self.shape {
            ShapeCheck::Kerb(s) => ([0., 0.05 * s, 0.], scale([0.9, 0.05, 0.075], s)),
            ShapeCheck::Step { half, high } => ([0., 0., 15.], [half, 0.5 * high, 15.]),
            ShapeCheck::Block(half) => ([0.; 3], half),
            ShapeCheck::Stone(r) => ([0.; 3], [r; 3]),
        };
        for (w, mould) in vehicle.wheels.iter().zip(&vehicle.moulds) {
            let centre = inverse(self.turn, sub(w.position, foot));
            let tyre = w.mount.tyre;
            let reach = tyre.radius.hypot(tyre.width * 0.5);
            if (0..3).any(|k| (centre[k] - middle[k]).abs() > half[k] + reach) {
                continue;
            }
            let axle = rotate(w.orientation, X);
            let rim = tyre.rim;
            let mut measure = |q: Vec3| {
                let ray = sub(q, w.position);
                let axial = dot(ray, axle);
                if axial.abs() > 0.5 * tyre.width || dot(ray, ray) > reach * reach {
                    return;
                }
                let inward = -mould.distance(axle, ray).0;
                if inward <= 0. {
                    return;
                }
                let remains = w
                    .patches
                    .iter()
                    .filter(|p| p.load > 0. || p.compression > 0.)
                    .map(|p| dot(sub(q, p.point), p.normal))
                    .fold(inward, f64::min);
                peaks.uncovered = peaks.uncovered.max(remains);
                let middle = norm(sub(ray, scale(axle, axial)));
                // The Minkowski sum contains this inscribed cylinder exactly.
                peaks.metal = peaks
                    .metal
                    .max((rim[0][0] - middle).min(rim[1][1] - axial.abs()));
                peaks.sunk = peaks.sunk.max(inward);
            };
            let mut point = |local: Vec3| measure(add(foot, rotate(self.turn, local)));
            match self.shape {
                ShapeCheck::Kerb(s) => {
                    // Top, chamfers and toe from tools/places/furniture.py.
                    let profile = [
                        [-0.075, 0.045],
                        [-0.050, 0.090],
                        [-0.040, 0.100],
                        [0., 0.100],
                        [0.040, 0.100],
                        [0.050, 0.090],
                        [0.075, 0.045],
                    ];
                    for j in -16..=16 {
                        let x = (centre[0] + f64::from(j) * 0.02).clamp(-0.87 * s, 0.87 * s);
                        for [z, y] in profile {
                            point([x, s * y, s * z]);
                        }
                    }
                }
                ShapeCheck::Step { half, high } => {
                    for j in -16..=16 {
                        let x = (centre[0] + f64::from(j) * 0.02).clamp(-half, half);
                        point([x, 0.5 * high, 0.]);
                        point([x, 0.5 * high, centre[2].clamp(0., 30.)]);
                    }
                }
                ShapeCheck::Block(half) => {
                    for x in -4i32..=4 {
                        for y in -2i32..=2 {
                            for z in -3i32..=3 {
                                if x.abs() == 4 || y.abs() == 2 || z.abs() == 3 {
                                    point([
                                        half[0] * f64::from(x) / 4.,
                                        half[1] * f64::from(y) / 2.,
                                        half[2] * f64::from(z) / 3.,
                                    ]);
                                }
                            }
                        }
                    }
                }
                ShapeCheck::Stone(radius) => {
                    let (_, out) = mould.distance(axle, sub(foot, w.position));
                    measure(sub(foot, scale(out, radius)));
                }
            }
        }
    }
}

// NCHRP 537, pp. 61–64. C2500, 100–150 mm curbs. At 70–100 km/h,
// incidence 5–25°, Table 20 gives 5238 N s / 2000 kg, 116°/s roll
// and 71.6°/s pitch. Beyond that range take a conservative extrapolation:
// double the normal incident speed and allow four times the energy.
// Different sizes get the same kinetic energy per kg about either axis.
fn bounds(v: &Vehicle, kmh: f64, angle: f64, rise: f64) -> [f64; 4] {
    let factor = (kmh * angle.cos().abs() / (70. * 25_f64.to_radians().sin())).max(1.);
    let up = 5238. / 2000. * factor;
    let body = &v.build.body;
    let scale = |index: usize| {
        let base = oxel_vehicle::rigid::INERTIA[index] / oxel_vehicle::rigid::SPRUNG_MASS;
        (base * body.mass / body.inertia.0[index]).sqrt()
    };
    [
        rise + up * up / (2. * v.gravity),
        up,
        116_f64.to_radians() * factor * scale(2),
        71.6_f64.to_radians() * factor * scale(0),
    ]
}

fn fleet() -> [Arc<Build>; 3] {
    [fleet::pickup(), fleet::buggy(), fleet::motorcycle()]
}
#[test]
fn the_rear_tyres_rest_on_the_concrete() {
    let mut failures = Vec::new();
    for build in fleet() {
        for hz in [30, 60, 144] {
            let mut rig = Course::new(build.clone(), Obstacle::Stop(STOPS[0]), hz, 0., false, 0.);
            let mut failed = false;
            for frame in 0..4 * hz {
                rig.driver.brake = frame < 2 * hz;
                rig.advance();
                if frame < 3 * hz {
                    continue;
                }
                let v = &rig.driver.v;
                for w in v.wheels.iter().filter(|w| w.mount.at[2] < 0.) {
                    let [_, y, z] = rig
                        .driver
                        .origin
                        .translated(w.position)
                        .relative_to(Location::ZERO);
                    let crown = 0.1 * 1.35 - 0.04;
                    let tyre = w.mount.tyre;
                    let squeeze = tyre.radius + crown - y;
                    let load = w.normal_load;
                    let plane = rig
                        .driver
                        .origin
                        .translated(w.patches[0].point)
                        .relative_to(Location::ZERO);
                    let expected = load / tyre.stiffness;
                    let settled = z.abs() < 0.054
                        && load > 0.
                        && (plane[1] - crown).abs() < 0.001
                        && (squeeze - expected).abs() < 0.002
                        && (squeeze - w.deflection).abs() < 0.001
                        && v.speed() < 0.01
                        && norm(v.angular_velocity) < 0.01;
                    if frame + 1 == 4 * hz || (!settled && !failed) {
                        let reading = format!(
                            "{} {hz}Hz rear hub y={y:.4}m z={z:.4}m, overlap={:.2}mm, load {load:.2}N expects {:.2}mm, drawn height={:.2}mm, speed={:.5}m/s, spin={:.5}rad/s",
                            build.name,
                            squeeze * 1000.,
                            expected * 1000.,
                            plane[1] * 1000.,
                            v.speed(),
                            norm(v.angular_velocity)
                        );
                        println!("{reading}");
                        if !settled && !failed {
                            failures.push(reading);
                            failed = true;
                        }
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[derive(Debug, Default)]
struct Peak {
    uncovered: f64,
    sunk: f64,
    metal: f64,
    rise: f64,
    up: f64,
    roll: f64,
    pitch: f64,
    max_energy: f64,
    end_energy: f64,
    compression: f64,
    excursion: f64,
    vertical_g: f64,
    water: f64,
}
fn hit(build: Arc<Build>, obstacle: Obstacle, hz: u32, angle: f64, one: bool, kmh: f64) -> Peak {
    let mut rig = Course::new(build.clone(), obstacle, hz, angle, one, kmh);
    let start = rig.centre();
    let energy = rig.energy();
    let wet = matches!(obstacle, Obstacle::Lake | Obstacle::Flood | Obstacle::Bank);
    let mut peak = Peak::default();
    let seconds = 0.65
        + (if wet {
            7.
        } else {
            5. + (1. + angle.sin().abs() * 2.) / angle.cos()
        }) * 3.6
            / kmh;
    for _ in 0..(seconds * f64::from(hz)).ceil() as usize {
        let vy = rig.driver.v.velocity[1];
        rig.advance();
        let v = &rig.driver.v;
        if let Some(mut p) = rig.probe {
            if let Some((slot, ..)) = rig.loose {
                let ports = rig.world.ports();
                let prop = rig
                    .world
                    .graph()
                    .look(&ports.bodies)
                    .last(slot)
                    .expect("loose body state")[0];
                p.foot = prop.at.relative_to(Location::ZERO);
                p.turn = prop.turn;
            }
            p.check(&rig.driver, &mut peak);
        }
        let excess = rig.energy() - energy;
        assert!(excess.is_finite());
        let angles = inverse(v.orientation, v.angular_velocity);
        peak.rise = peak.rise.max(rig.centre()[1] - start[1]);
        peak.up = peak.up.max(v.momenta().0[1] / v.mass());
        peak.vertical_g = peak
            .vertical_g
            .max((v.velocity[1] - vy).abs() * f64::from(hz) / v.gravity);
        peak.roll = peak.roll.max(angles[2].abs());
        peak.pitch = peak.pitch.max(angles[0].abs());
        peak.max_energy = peak.max_energy.max(excess);
        peak.end_energy = excess;
        peak.water = peak
            .water
            .max(norm(rig.world.diagnostics().immersion_impulse_ns));
        for w in &v.wheels {
            peak.compression = peak.compression.max(w.deflection);
            peak.excursion = peak.excursion.max(w.mount.spring.stands - w.travel);
        }
    }
    let scenario = format!("{obstacle:?}").replace(", ", ":");
    println!(
        "{},{scenario},{hz},{angle},{one},{kmh},{:.6},{:.6},{:.6},{:.6},{:.4},{:.4},{:.6},{:.6},{:.4},{:.5},{:.5},{:.5},{:.5}",
        build.name,
        peak.rise,
        peak.up,
        peak.roll,
        peak.pitch,
        peak.max_energy,
        peak.end_energy,
        peak.compression,
        peak.excursion,
        peak.water,
        peak.uncovered,
        peak.metal,
        peak.sunk,
        peak.vertical_g
    );
    peak
}

#[test]
fn the_motorcycle_walks_out_of_wheelspin_in_the_mud_lane() {
    // At the start of the long mud run there is no firm dirt at either
    // side of the wheel. This includes the load on each sinking boot.
    for hz in [30, 60, 144] {
        let dt = 1. / f64::from(hz);
        let origin = Location::new(oxel_server::grounds::strips::middle(4), 0., 62.);
        let mut world = Domain::new_empty(oxel_server::grounds::column);
        world.load_ground_at(origin);
        let [x, _, z] = origin.relative_to(Location::ZERO);
        let mut v = Vehicle::new(fleet::motorcycle());
        v.relocate(x, z, 0., &Bed(&world));
        v.first = 8;
        let parts = v.build.pieces();
        let mut driver = Driver {
            v,
            origin: Location::ZERO,
            parts,
            dt,
            brake: true,
            rider: None,
        };
        let mut steps = 0.;
        let mut peak = 0f64;
        let mut fastest = 0f64;
        for tick in 1..=8 * hz {
            let t = f64::from(tick) * dt;
            driver.brake = t < 2.;
            driver.rider = Some(VehicleControls {
                throttle: if t < 0.78 {
                    0.
                } else if driver.brake {
                    0.9
                } else {
                    1.
                },
                keys: true,
                tyre: oxel_vehicle::TyreKind::AllTerrain,
                ..Default::default()
            });
            world.step_among(
                dt,
                Controls::default(),
                Some(driver.at()),
                &mut [&mut driver],
            );
            let v = &driver.v;
            if t >= 2. {
                peak = peak.max(v.lean()[0].abs().to_degrees());
                fastest = fastest.max(v.wheels[1].patch_speed.slip.abs());
                if v.feet().iter().all(|&p| p > 0.95) {
                    steps += dt * v.feels.walks;
                }
            }
        }
        let metres = driver.at().relative_to(origin)[2];
        assert!(
            metres > 0.8 && peak < 14. && fastest > 0.2 && steps > 0.3,
            "{hz} Hz, {metres} m forward, {peak}° bank, {fastest} m/s slip, {steps} s pushing"
        );
    }
}

#[test]
fn the_motorcycle_turns_off_the_rolled_apron_onto_dry_dirt() {
    // Cross the change from the 2 cm gravel bed to the dirt trough while
    // turning, then ask for the other side and stop. The two axles are
    // on different beds until the rear has crossed the same boundary.
    for hz in [30, 60, 144] {
        for side in [-1., 1.] {
            let mut world = Domain::new_empty(oxel_server::grounds::column);
            let mut v = Vehicle::new(fleet::motorcycle()).put(0., 0., 0., &Bed(&world));
            v.first = 8;
            let parts = v.build.pieces();
            let dt = 1. / f64::from(hz);
            let mut driver = Driver {
                v,
                origin: Location::new(oxel_server::grounds::strips::middle(0), 0., 8.),
                parts,
                dt,
                brake: true,
                rider: Some(VehicleControls::default()),
            };
            let mut peak = 0f64;
            let mut left = 0f64;
            let mut right = 0f64;
            for k in 1..=(8.4 * f64::from(hz)).round() as u32 {
                let t = f64::from(k) * dt;
                let steer = if t < 170. / 60. {
                    0.
                } else if t < 239. / 60. {
                    side * 0.65
                } else if t < 5. {
                    -side * 0.65
                } else {
                    0.
                };
                let throttle = if !(1. ..5.).contains(&t) {
                    0.
                } else if t < 170. / 60. {
                    1.
                } else {
                    0.24
                };
                driver.rider = Some(VehicleControls {
                    throttle,
                    steer,
                    keys: true,
                    tyre: oxel_vehicle::TyreKind::AllTerrain,
                    ..Default::default()
                });
                driver.brake = throttle == 0.;
                world.step_among(
                    dt,
                    Controls::default(),
                    Some(driver.at()),
                    &mut [&mut driver],
                );
                let bank = driver.v.lean()[0].to_degrees() * side;
                peak = peak.max(bank.abs());
                if t < 239. / 60. {
                    left = left.max(bank);
                } else {
                    right = right.max(-bank);
                }
                assert!(
                    peak < 32. && !driver.v.fallen,
                    "{side} {hz} Hz at {t}s bank {bank}°"
                );
            }
            assert!(
                driver.v.speed() < 0.15,
                "{side} {hz} Hz, still rolling at {} m/s after braking",
                driver.v.speed()
            );
            let travelled = driver.at().relative_to(Location::ZERO)[2] - 8.;
            assert!(
                left > 3. && right > 2. && travelled > 9.,
                "{side} {hz} Hz, banks {left}° / {right}°, advanced {travelled} m"
            );
        }
    }
}

#[test]
fn a_motorcycle_rider_rises_to_cross_rocks_and_kerbs() {
    for hz in [30, 60, 144] {
        for obstacle in [Obstacle::Step, Obstacle::Rock, Obstacle::Stop(STOPS[0])] {
            let mut rig = Course::new(fleet::motorcycle(), obstacle, hz, 0., false, 18.);
            rig.driver.rider = Some(VehicleControls {
                throttle: 0.4,
                ..Default::default()
            });
            let bike = &mut rig.driver.v;
            bike.power = oxel_vehicle::rigid::Power::new(&bike.build, bike.air);
            // Give the rider time to see the obstacle and shift their weight.
            bike.translate([0., 0., -2.2]);
            let mut rise = 0_f64;
            let mut lowest = 5_f64;
            let mut travel = 0_f64;
            // Before it rolls up there.
            let low = bike.wheels[0].position[1];
            let mut climbs = 0_f64;
            for _ in 0..2 * hz {
                rig.advance();
                let v = &rig.driver.v;
                let front = &v.wheels[0];
                let z = rig
                    .driver
                    .origin
                    .translated(front.position)
                    .relative_to(Location::ZERO)[2];
                if z < 0. {
                    rise = rise.max(v.stance.as_ref().unwrap().rider_offset()[1]);
                }
                lowest = lowest.min(v.velocity[2]);
                travel = travel.max(front.mount.spring.stands - front.travel);
                climbs = climbs.max(front.position[1] - low);
                assert!(!v.fallen && v.up()[1] > 0.85);
                // On the pegs, give or take a few millimetres.
                assert!(v.feet().iter().all(|&out| out < 0.01), "{:?}", v.feet());
            }
            let run = rig.driver.at().relative_to(Location::ZERO)[2];
            println!(
                "{hz} Hz {obstacle:?}, rose {rise:.3} m, compression {travel:.3} m, front wheel {climbs:.3} m up, slowest {lowest:.3} m/s, passed by {run:.3} m"
            );
            assert!(rise > 0.07 && lowest > 1.5 && run > 2.);
            // Prove the wheel met the obstacle. The loose 12 cm stone can
            // roll away. Over the others the wheel rises, and with a rider off
            // the saddle hardly any of that goes into the fork.
            if let Some((slot, ..)) = rig.loose {
                let ports = rig.world.ports();
                let rock = rig
                    .world
                    .graph()
                    .look(&ports.bodies)
                    .last(slot)
                    .expect("loose stone")[0];
                let [x, _, z] = rock.at.relative_to(Location::ZERO);
                assert!(x.hypot(z) > 0.06, "stone stayed at ({x}, {z})");
            } else {
                assert!(climbs > 0.04, "{obstacle:?}: {climbs} m up");
            }
        }
    }
}

#[test]
fn the_pickup_climbs_the_backfilled_kerb() {
    // NCHRP 537 Tables 20–23. The 100 mm step has no bevel. Use the
    // vertical curb's limits (150 mm) for that comparison. A short bar
    // has a second falling edge, so its trajectory is checked separately.
    for hz in [30, 60, 144] {
        let p = hit(fleet::pickup(), Obstacle::Step, hz, 0., false, 18.);
        assert!(
            p.vertical_g <= 2.5 && p.excursion <= 0.131 && p.end_energy <= 0.,
            "{hz} Hz {p:?}"
        );
        for speed in [70., 100.] {
            for approach in [5., 15., 25.] {
                let yaw = (90_f64 - approach).to_radians();
                let p = hit(fleet::pickup(), Obstacle::Step, hz, yaw, false, speed);
                assert!(
                    p.up <= 5238. / 2000.
                        && p.pitch <= 71.6_f64.to_radians()
                        && p.roll <= 116_f64.to_radians()
                        && p.end_energy <= 0.,
                    "{hz} Hz {approach}° {speed} km/h {p:?}"
                );
            }
        }
    }
}

#[test]
fn an_unpowered_pickup_cannot_vault_off_a_wheel_stop() {
    // NCHRP 537, pp. 61–64. C2500, perpendicular at 18 km/h on 100–150 mm
    // kerbs: up to 131 mm compression and 2.5 g at the centre. Table 20:
    // 70 and 100 km/h oblique traversals, up to 5238 N s on 2000 kg.
    for hz in [30, 60, 144] {
        for (one, kmh) in [(false, 18.), (true, 18.), (true, 48.), (false, 48.)] {
            let p = hit(fleet::pickup(), Obstacle::Stop(STOPS[4]), hz, 0., one, kmh);
            let [height, jump, roll, pitch] = bounds(&Vehicle::new(fleet::pickup()), kmh, 0., 0.13);
            assert!(
                p.up <= jump
                    && p.rise <= height
                    && p.roll <= roll
                    && p.pitch <= pitch
                    && p.uncovered < 0.002
                    && p.metal < 0.001
                    && p.end_energy <= 0.,
                "{p:?}"
            );
        }
    }
}

#[test]
fn a_rescue_on_a_kerb_does_not_preload_the_tyre() {
    for hz in [30, 60, 144] {
        // The map gathers the concrete only after the relocation command.
        let mut rig = Course::new(fleet::pickup(), Obstacle::Stop(STOPS[0]), hz, 0., false, 0.);
        rig.driver.v.translate([0., -0.095, 0.]);
        rig.advance();
        let v = &rig.driver.v;
        for w in &v.wheels[2..] {
            let hub = rig
                .driver
                .origin
                .translated(w.position)
                .relative_to(Location::ZERO);
            assert!(
                hub[1] >= 0.095 + w.mount.tyre.radius - w.mount.squeezed() - 0.002,
                "{hz} Hz: hub={hub:?}"
            );
        }
        assert!(v.momenta().0[1] <= 0., "{hz} Hz: {:?}", v.velocity);
    }
}

// The lakeside trailer has its brake on. The tyres, guards and drawbar
// belong to one rigid prop, so this is a set-down test of the real hulls.
#[test]
fn the_braked_boat_trailer_stays_on_its_tyres() {
    let trailer = &kinds::BOAT_TRAILER;
    let hulls = &trailer.body().hulls;
    let toe = hulls
        .iter()
        .flatten()
        .filter(|p| p.x.abs() > 0.75)
        .min_by(|a, b| a.y.total_cmp(&b.y))
        .expect("trailer tyre vertex");
    let shape = |kind: &oxel_bodies::props::Kind, scale: f64| {
        Solid::of(kind.body().hulls.iter().map(|h| {
            let points = h.iter().map(|p| (*p * scale).to_array()).collect();
            oxel_bodies::Part::new(Shape::Hull { points }, kind.matter.density)
        }))
        .rubbing(kind.matter.friction)
    };
    for hz in [30, 60, 144] {
        let mut world = Domain::new_empty(|_: [f64; 2]| Column {
            hardness: 1.,
            joints: 0.,
            ..Default::default()
        });
        let bodies = Bodies::join(&mut world);
        let stop = stop(STOPS[0]);
        let high = 0.1 * stop.scale - stop.sunk;
        bodies.lay(
            &mut world,
            shape(stop.kind, stop.scale),
            Pose::at(Location::new(0., -stop.sunk, toe.z)),
            true,
        );
        let slot = bodies.add(
            &mut world,
            shape(trailer, 1.),
            Pose::at(Location::new(0., high, 0.)),
        );
        let dt = 1. / f64::from(hz);
        for _ in 0..4 * hz {
            world.step_empty(dt, Location::ZERO);
        }
        let pose = bodies.pose(&world, slot).expect("trailer pose");
        let state = bodies.state(&world, slot).expect("trailer state");
        let height = pose.at.translated(rotate(pose.turn, toe.to_array())).local[1];
        println!("trailer {hz}Hz: y={height}m twist={:?}", state.twist);
        assert!((height - high).abs() < 0.005 && state.twist.iter().all(|v| v.abs() < 0.01));
    }
}

#[test]
fn the_approach_to_the_flood_does_not_launch_the_pickup() {
    // The front wheel reaches the 130 mm entry stop at 13.4 m/s in
    // the recorded approach. Check the trajectory independently of drawing.
    for hz in [30, 60, 144] {
        let speed = 48.;
        let p = hit(
            fleet::pickup(),
            Obstacle::Stop(STOPS[4]),
            hz,
            0.,
            false,
            speed,
        );
        let [height, up, roll, pitch] = bounds(&Vehicle::new(fleet::pickup()), speed, 0., 0.13);
        assert!(
            p.up <= up
                && p.rise <= height
                && p.roll <= roll
                && p.pitch <= pitch
                && p.uncovered <= 0.002
                && p.metal <= 0.001
                && p.max_energy <= 0.
                && p.end_energy <= 0.,
            "{hz} Hz {p:?}"
        );
    }
}

#[test]
fn vehicles_cross_loose_and_pinched_solids_without_launching_or_phasing() {
    for build in fleet() {
        let v = Vehicle::new(build.clone());
        for obstacle in [Obstacle::Block, Obstacle::Rock, Obstacle::Pinched] {
            for kmh in [48., 80.] {
                let p = hit(build.clone(), obstacle, 60, 0., true, kmh);
                let [height, up, roll, pitch] = bounds(&v, kmh, 0., 0.12);
                assert!(
                    p.max_energy <= 0.
                        && p.end_energy <= 0.
                        && p.uncovered <= 0.002
                        && p.metal <= 0.001
                        && p.rise <= height
                        && p.up <= up
                        && p.roll <= roll
                        && p.pitch <= pitch,
                    "{} {obstacle:?} {kmh} km/h: {p:?}",
                    build.name
                );
            }
        }
    }
    let moto = Vehicle::new(fleet::motorcycle());
    for hz in [30, 60, 144] {
        let p = hit(fleet::motorcycle(), Obstacle::Pinched, hz, 0., true, 80.);
        let [height, up, roll, pitch] = bounds(&moto, 80., 0., 0.12);
        assert!(
            p.max_energy <= 0.
                && p.end_energy <= 0.
                && p.uncovered <= 0.002
                && p.metal <= 0.001
                && p.rise <= height
                && p.up <= up
                && p.roll <= roll
                && p.pitch <= pitch,
            "Motorcycle Pinched {hz} Hz: {p:?}"
        );
    }
}

#[test]
fn vehicles_enter_water_and_banks_without_launching() {
    for hz in [30, 60, 144] {
        for kmh in [48., 80.] {
            let p = hit(fleet::motorcycle(), Obstacle::Flood, hz, 0., false, kmh);
            let [height, up, roll, pitch] = bounds(&Vehicle::new(fleet::motorcycle()), kmh, 0., 0.);
            assert!(
                p.water > 0.
                    && p.max_energy <= 0.
                    && p.end_energy <= 0.
                    && p.rise <= height
                    && p.up <= up
                    && p.roll <= roll
                    && p.pitch <= pitch,
                "Motorcycle Flood {hz} Hz {kmh} km/h: {p:?}"
            );
        }
    }
    for build in fleet() {
        let v = Vehicle::new(build.clone());
        for obstacle in [Obstacle::Flood, Obstacle::Lake, Obstacle::Bank] {
            for kmh in [5., 48.] {
                let p = hit(build.clone(), obstacle, 60, 0., false, kmh);
                let [height, up, roll, pitch] = bounds(&v, kmh, 0., 0.);
                assert!(
                    p.water > 0.
                        && p.max_energy <= 0.
                        && p.end_energy <= 0.
                        && p.rise <= height
                        && p.up <= up
                        && p.roll <= roll
                        && p.pitch <= pitch,
                    "{} {obstacle:?} {kmh} km/h: {p:?}",
                    build.name
                );
            }
        }
    }
}

// Sweep all the approaches separately from the fast regression checks.
// The output is one CSV row for each unpowered run, including failures.
#[cfg(test)]
mod table {
    use super::*;
    const SPEEDS: [f64; 7] = [5., 18., 25., 48., 70., 80., 100.];

    fn sweep(build: Arc<Build>, hz: u32) {
        let v = Vehicle::new(build.clone());
        let mut failures = Vec::new();
        let mut run = |obstacle, angle: f64, one, kmh| {
            let p = hit(build.clone(), obstacle, hz, angle, one, kmh);
            let height = match obstacle {
                Obstacle::Stop(place) => {
                    let t = stop(place);
                    0.1 * t.scale - t.sunk
                }
                Obstacle::Step => 0.1,
                Obstacle::Block | Obstacle::Pinched | Obstacle::Rock => 0.12,
                _ => 0.,
            };
            let [rise, up, roll, pitch] = bounds(&v, kmh, angle, height);
            if p.end_energy > 0.
                || p.max_energy > 0.
                || p.metal > 0.001
                || p.uncovered > 0.002
                || p.rise > rise
                || p.up > up
                || p.roll > roll
                || p.pitch > pitch
            {
                failures.push(format!(
                    "{} {hz}Hz {obstacle:?} yaw={angle} one={one} {kmh} km/h: {p:?}",
                    build.name
                ));
            }
        };
        for kmh in SPEEDS {
            for obstacle in STOPS
                .map(Obstacle::Stop)
                .into_iter()
                .chain([Obstacle::Step])
            {
                for angle in [0., 0.35] {
                    run(obstacle, angle, false, kmh);
                    if build.mounts.len() > 2 {
                        run(obstacle, angle, true, kmh);
                    }
                }
            }
            for obstacle in [
                Obstacle::Rock,
                Obstacle::Block,
                Obstacle::Pinched,
                Obstacle::Flood,
                Obstacle::Lake,
                Obstacle::Bank,
            ] {
                run(
                    obstacle,
                    0.,
                    matches!(
                        obstacle,
                        Obstacle::Rock | Obstacle::Pinched | Obstacle::Block
                    ),
                    kmh,
                );
            }
        }
        assert!(
            failures.is_empty(),
            "{} failures:\n{}",
            failures.len(),
            failures.join("\n")
        );
    }
    macro_rules! sweeps {
        ($($name:ident $vehicle:ident $hz:literal),+$(,)?)=>{$(
            #[test]
            #[ignore="all crossings at seven speeds, use --run-ignored only"]
            fn $name() {
                sweep(fleet::$vehicle(),$hz);
            }
        )+}
    }
    sweeps!(
        pickup_30 pickup 30, pickup_60 pickup 60, pickup_144 pickup 144,
        buggy_30 buggy 30, buggy_60 buggy 60, buggy_144 buggy 144,
        motorcycle_30 motorcycle 30, motorcycle_60 motorcycle 60, motorcycle_144 motorcycle 144,
    );
}

/// Who presses run in mud runs, and keeps running: the wet ground costs speed, but it never
/// throws them back below a walk and up again, also when the breath runs out and they walk.
#[test]
fn whoever_presses_run_in_mud_runs() {
    use oxel_walker::{Person, effort::Run};
    for hz in [30, 60, 144] {
        let dt = 1. / f64::from(hz);
        let went = [(Run::Distance, 1.9), (Run::Sprint, 2.4)].map(|(mode, least)| {
            let origin = Location::new(oxel_server::grounds::strips::middle(4), 0., 62.);
            let mut world = Domain::new_empty(oxel_server::grounds::column);
            world.load_ground_at(origin);
            let mut who = Person::new(origin, 0.);
            who.intent.go = [0., 1.];
            let mut was = 0.;
            let paces: Vec<f64> = (0..40)
                .map(|_| {
                    for _ in 0..hz {
                        who.request_run(mode);
                        world.step_among(
                            dt,
                            Controls::default(),
                            Some(who.hips()),
                            &mut [&mut who],
                        );
                    }
                    let far = who.hips().relative_to(origin)[2];
                    far - std::mem::replace(&mut was, far)
                })
                .collect();
            assert!(
                paces[2..12].iter().all(|&pace| pace > least)
                    && paces[12..].iter().all(|&pace| pace > 1.3)
                    // Out of breath after nine seconds of sprinting they lose the most at once.
                    && paces[..12].windows(2).all(|w| w[1] > 0.83 * w[0])
                    && paces[11..].windows(2).all(|w| w[1] > 0.8 * w[0]),
                "{mode:?} at {hz} Hz, metres in each second: {paces:.2?}"
            );
            paces[..12].iter().sum::<f64>()
        });
        assert!(
            went[1] > 1.15 * went[0],
            "sprint and run at {hz} Hz: {went:.1?} m"
        );
    }
}
