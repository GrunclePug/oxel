//! A middleweight adventure motorcycle accelerating into a medium and a steep
//! steady turn on dry asphalt, compared against Cossalter's equilibrium lean
//! angle `tan(phi) = v * omega / g`.
use crate::scenes::{
    scene::{Body, Form, Graph, Meadow, Scene, Stand, View},
    skin,
};
use glam::{DQuat as Q, DVec3 as V};
use oxel_bodies::bolts::mesh::{self, Shape, look};
use oxel_ground::{
    Column, Domain, Guest, Location,
    systems::{
        ground::{Ground, Surface},
        math::dot,
    },
};
use oxel_vehicle::{
    Controls, Road, Vehicle, fleet,
    rigid::{GRAVITY, Lent},
};
use std::f64::consts::{FRAC_PI_2, PI, TAU};

/// Total duration, s: straight acceleration + medium turn + steep turn.
const LASTS: f64 = 13.;
const START: [f64; 2] = [-38., -48.];
const PAD: [[f64; 2]; 2] = [[-90., -90.], [90., 90.]];

/// Initial suspension placement reads the displayed road, as for a ridden bike.
struct Pad<'a>(&'a Domain, Location);
impl Ground for Pad<'_> {
    fn sample(&self, x: f64, z: f64) -> Surface {
        let p = self.0.sample(self.1.translated([x, 0., z]));
        Surface {
            height: p.height - self.1.local[1],
            water_depth: p.water,
            ..Surface::default()
        }
    }
}
impl Road for Pad<'_> {}

struct Rider {
    bike: Vehicle,
    origin: Location,
    input: Controls,
}
impl Guest for Rider {
    fn at(&self) -> Location {
        self.origin.translated(self.bike.position)
    }
    fn supports(&self, hold: &mut dyn FnMut(Location)) {
        for wheel in &self.bike.wheels {
            hold(self.origin.translated(wheel.position));
        }
    }
    fn meet(&mut self, _: &mut dyn Ground, _: Location, _: f64) {
        unreachable!("a motorcycle uses the road through drive")
    }
    fn drive(&mut self, road: &mut dyn Road, origin: Location, dt: f64) {
        self.bike.translate(self.origin.relative_to(origin));
        self.origin = origin;
        self.bike.step(dt, self.input, &mut Lent(road));
    }
}

fn controls_at(t: f64) -> Controls {
    if t < 3.0 {
        Controls {
            throttle: 0.34,
            ..Controls::default()
        }
    } else if t < 7.5 {
        Controls {
            throttle: 0.18,
            steer: 0.55,
            ..Controls::default()
        }
    } else {
        Controls {
            throttle: 0.28,
            steer: 0.90,
            ..Controls::default()
        }
    }
}

/// Wheel mesh centred on its own hub, spinning about local X, with rounded tyre crown,
/// alloy rim, spokes and brake disc.
fn wheel_form(radius: f64, width: f64, rim_r: f64) -> Form {
    let mut s = Shape::default();
    let tyre = look([0.045, 0.045, 0.048], 0.85, 0.);
    let alloy = look([0.62, 0.63, 0.65], 0.28, 0.92);
    let hub = look([0.22, 0.23, 0.25], 0.42, 0.85);
    let disc = look([0.52, 0.52, 0.54], 0.24, 0.95);

    // Lathe is about Y; rotate by 90 deg around Z so the wheel axle lies along X.
    let mut lathe_y = Shape::default();
    let hw = 0.5 * width;
    let crown = radius - rim_r;
    let profile: Vec<(f64, f64)> = (0..=12)
        .map(|i| {
            let a = -FRAC_PI_2 + PI * i as f64 / 12.;
            let r = rim_r + crown * a.cos().max(0.);
            let y = hw * a.sin();
            (r, y)
        })
        .collect();
    lathe_y.lathe(&profile, 36, tyre);
    // Rim band and centre hub.
    lathe_y.lathe(
        &[
            (rim_r - 0.025, -hw * 0.72),
            (rim_r, -hw * 0.72),
            (rim_r, hw * 0.72),
            (rim_r - 0.025, hw * 0.72),
        ],
        36,
        alloy,
    );
    lathe_y.bar(0.055, -hw * 0.85, hw * 0.85, 0.008, 24, hub);
    lathe_y.bar(rim_r * 0.52, hw * 0.55, hw * 0.62, 0.002, 28, disc);

    let to_x = Q::from_rotation_z(-FRAC_PI_2);
    s.add(&lathe_y, V::ZERO, to_x);
    // 10 radial spokes in the YZ plane so wheel rotation is unmistakable in motion.
    for i in 0..10 {
        let a = TAU * i as f64 / 10.;
        let end = V::new(0., (rim_r - 0.02) * a.sin(), (rim_r - 0.02) * a.cos());
        s.rod(V::ZERO, end, 0.007, alloy);
    }
    skin(&s, 1.)
}

/// Motorcycle chassis, engine, fairing, tank, seat, swingarm and leaning test rider
/// in body coordinates (origin at `fleet::MOTORCYCLE_MIDDLE`).
fn chassis_form() -> Form {
    let mid = V::from_array(fleet::MOTORCYCLE_MIDDLE);
    let at = |x: f64, y: f64, z: f64| V::new(x, y, z) - mid;

    let rally_blue = look([0.07, 0.24, 0.62], 0.26, 0.15);
    let fairing_white = look([0.82, 0.83, 0.85], 0.30, 0.05);
    let frame_dark = look([0.10, 0.11, 0.12], 0.50, 0.75);
    let engine_alloy = look([0.36, 0.37, 0.39], 0.38, 0.85);
    let exhaust = look([0.64, 0.62, 0.58], 0.22, 0.94);
    let seat_black = look([0.05, 0.05, 0.055], 0.78, 0.);
    let jacket = look([0.11, 0.12, 0.14], 0.72, 0.);
    let hi_vis = look([0.85, 0.52, 0.04], 0.60, 0.);
    let helmet = look([0.88, 0.88, 0.90], 0.18, 0.05);
    let visor = look([0.02, 0.025, 0.035], 0.10, 0.2);

    let mut s = Shape::default();
    // Engine block & bash plate.
    s.block(
        at(0., 0.46, 0.06),
        V::new(0.14, 0.17, 0.22),
        0.02,
        engine_alloy,
    );
    s.block(at(0., 0.27, 0.08), V::new(0.12, 0.03, 0.22), 0.01, exhaust);
    // Trellis frame rails & tail subframe.
    for side in [-1., 1.] {
        s.rod(
            at(side * 0.12, 0.88, 0.40),
            at(side * 0.13, 0.52, -0.22),
            0.022,
            frame_dark,
        );
        s.rod(
            at(side * 0.13, 0.52, -0.22),
            at(side * 0.11, 0.86, -0.82),
            0.018,
            frame_dark,
        );
        // Swingarm to rear axle.
        s.rod(
            at(side * 0.12, 0.44, -0.22),
            at(side * 0.11, 0.335, -0.775),
            0.024,
            engine_alloy,
        );
    }
    // Fuel tank & rally side shrouds.
    s.block(
        at(0., 0.89, 0.16),
        V::new(0.16, 0.13, 0.26),
        0.045,
        rally_blue,
    );
    s.block(
        at(0., 0.98, 0.24),
        V::new(0.13, 0.06, 0.18),
        0.03,
        fairing_white,
    );
    // Stepped saddle & tail fairing.
    s.block(
        at(0., 0.87, -0.28),
        V::new(0.13, 0.055, 0.28),
        0.025,
        seat_black,
    );
    s.block(
        at(0., 0.91, -0.68),
        V::new(0.11, 0.05, 0.24),
        0.025,
        rally_blue,
    );
    // Exhaust muffler on the left side.
    s.rod(
        at(-0.16, 0.42, 0.05),
        at(-0.19, 0.68, -0.76),
        0.038,
        exhaust,
    );
    // Rider: boots on pegs, knees against tank, torso leaned forward, arms to bars, helmet.
    for side in [-1., 1.] {
        let peg = at(side * 0.21, 0.38, -0.10);
        let knee = at(side * 0.20, 0.72, 0.06);
        let hip = at(side * 0.14, 0.95, -0.22);
        let shoulder = at(side * 0.19, 1.38, -0.05);
        let elbow = at(side * 0.29, 1.21, 0.15);
        let hand = at(side * 0.36, 1.16, 0.36);
        s.rod(peg, knee, 0.055, seat_black);
        s.rod(knee, hip, 0.072, jacket);
        s.rod(shoulder, elbow, 0.052, jacket);
        s.rod(elbow, hand, 0.044, jacket);
    }
    // Rider torso with hi-vis stripe so lean angle reads cleanly from behind.
    let mut torso = Shape::default();
    torso.block(V::ZERO, V::new(0.19, 0.24, 0.11), 0.05, jacket);
    torso.block(
        V::new(0., 0.04, -0.09),
        V::new(0.16, 0.07, 0.03),
        0.015,
        hi_vis,
    );
    s.add(&torso, at(0., 1.18, -0.14), Q::from_rotation_x(0.28));
    // Full-face white helmet + dark visor.
    let mut head = Shape::default();
    let prof: Vec<(f64, f64)> = (0..=10)
        .map(|i| {
            let a = -FRAC_PI_2 + PI * i as f64 / 10.;
            (0.125 * a.cos().max(0.), 0.135 * a.sin())
        })
        .collect();
    head.lathe(&prof, 20, helmet);
    head.block(
        V::new(0., 0.02, 0.105),
        V::new(0.085, 0.04, 0.03),
        0.01,
        visor,
    );
    s.add(&head, at(0., 1.54, 0.01), Q::from_rotation_x(0.15));

    skin(&s, 1.)
}

/// Steerable front fork, triple clamp, wide handlebars, rally nose and windscreen
/// expressed relative to the front steering pivot (`mount.pivot`).
fn fork_form(pivot: V) -> Form {
    let mid = V::from_array(fleet::MOTORCYCLE_MIDDLE);
    let at = |x: f64, y: f64, z: f64| V::new(x, y, z) - mid - pivot;

    let gold = look([0.74, 0.56, 0.16], 0.24, 0.90);
    let chrome = mesh::CHROME;
    let bar_dark = look([0.10, 0.10, 0.11], 0.42, 0.80);
    let rally_blue = look([0.07, 0.24, 0.62], 0.26, 0.15);
    let glass = look([0.72, 0.80, 0.86], 0.12, 0.1);
    let lamp = look([0.95, 0.94, 0.88], 0.15, 0.0);

    let mut s = Shape::default();
    // Twin telescopic fork legs from top triple clamp to front axle.
    for side in [-1., 1.] {
        let top = at(side * 0.105, 1.08, 0.44);
        let mid_leg = at(side * 0.105, 0.66, 0.63);
        let axle = at(side * 0.105, 0.345, 0.775);
        s.rod(top, mid_leg, 0.024, gold);
        s.rod(mid_leg, axle, 0.019, chrome);
    }
    // Triple clamps & wide handlebars.
    s.block(
        at(0., 1.08, 0.44),
        V::new(0.13, 0.022, 0.04),
        0.006,
        bar_dark,
    );
    s.block(
        at(0., 0.88, 0.53),
        V::new(0.13, 0.022, 0.04),
        0.006,
        bar_dark,
    );
    s.rod(at(-0.42, 1.15, 0.37), at(0.42, 1.15, 0.37), 0.015, bar_dark);
    // High front mudguard, rally nose and windscreen.
    s.block(
        at(0., 0.78, 0.72),
        V::new(0.075, 0.018, 0.20),
        0.008,
        rally_blue,
    );
    s.block(
        at(0., 1.08, 0.62),
        V::new(0.12, 0.10, 0.08),
        0.02,
        rally_blue,
    );
    s.block(at(0., 1.09, 0.70), V::new(0.07, 0.05, 0.015), 0.005, lamp);
    let mut screen = Shape::default();
    screen.block(V::ZERO, V::new(0.11, 0.15, 0.01), 0.004, glass);
    s.add(&screen, at(0., 1.30, 0.58), Q::from_rotation_x(-0.45));

    skin(&s, 1.)
}

/// Build the 4 bodies (chassis+rider, front fork, front wheel, rear wheel) from current state.
fn bike_bodies(origin: Location, v: &Vehicle, forms: &[Form; 4]) -> Vec<Body> {
    let body_at = origin.translated(v.position);
    let body_turn = Q::from_array(v.orientation);

    let front = &v.wheels[0];
    let pivot = V::from_array(front.mount.pivot);
    let kingpin = V::from_array(front.mount.kingpin).normalize_or(V::Y);
    let steer_q = Q::from_axis_angle(kingpin, front.steer);
    let fork_at = body_at.translated((body_turn * pivot).to_array());
    let fork_turn = body_turn * steer_q;

    let front_hub = V::from_array(front.local_position());
    let front_at = body_at.translated((body_turn * front_hub).to_array());
    let front_turn = fork_turn * Q::from_rotation_x(front.spin);

    let rear = &v.wheels[1];
    let rear_hub = V::from_array(rear.local_position());
    let rear_at = body_at.translated((body_turn * rear_hub).to_array());
    let rear_turn = body_turn * Q::from_rotation_x(rear.spin);

    vec![
        Body {
            form: forms[0].clone(),
            at: body_at,
            turn: body_turn.to_array(),
        },
        Body {
            form: forms[1].clone(),
            at: fork_at,
            turn: fork_turn.to_array(),
        },
        Body {
            form: forms[2].clone(),
            at: front_at,
            turn: front_turn.to_array(),
        },
        Body {
            form: forms[3].clone(),
            at: rear_at,
            turn: rear_turn.to_array(),
        },
    ]
}

/// Amber vertical plumb line + Cossalter equilibrium lean ray + angle arc right behind the bike.
fn lean_guides(
    world: &Domain,
    origin: Location,
    v: &Vehicle,
    eq_signed: f64,
) -> Vec<Vec<Location>> {
    let fwd = V::from_array(v.forward()).with_y(0.).normalize_or(V::Z);
    // In vehicle coordinates, positive lean is towards +X.
    let left = V::Y.cross(fwd).normalize_or(V::X);
    let base = origin.translated([
        v.position[0] - 1.35 * fwd.x,
        0.02,
        v.position[2] - 1.35 * fwd.z,
    ]);
    let base = base.translated([0., world.sample(base).height - origin.local[1], 0.]);
    const LEN: f64 = 1.65;
    let plumb = vec![base, base.translated([0., LEN, 0.])];
    let (s, c) = eq_signed.sin_cos();
    let tip = (left * (LEN * s) + V::Y * (LEN * c)).to_array();
    let target = vec![base, base.translated(tip)];
    if eq_signed.abs() < 0.03 {
        return vec![plumb, target];
    }
    const STEPS: usize = 12;
    let arc: Vec<Location> = (0..=STEPS)
        .map(|i| {
            let a = eq_signed * i as f64 / STEPS as f64;
            let (sa, ca) = a.sin_cos();
            let off = (left * (1.2 * sa) + V::Y * (1.2 * ca)).to_array();
            base.translated(off)
        })
        .collect();
    vec![plumb, target, arc]
}

/// Chase camera centred on the bike, angled so the sweeping left turn stays in 3/4 view.
fn chase_view(origin: Location, v: &Vehicle) -> View {
    View {
        middle: origin.translated(v.position).translated([0., 0.35, 0.]),
        range: 5.6,
        yaw: -0.65,
        pitch: 0.22,
    }
}

pub fn lean_and_balance() -> Scene {
    let asphalt = |_: [f64; 2]| Column {
        asphalt: 1.,
        hardness: 1.,
        joints: 0.,
        steepest: 0.,
        ..Column::default()
    };
    // Open ground streams with the rider, instead of keeping 180 m of
    // asphalt at contact resolution even at the opposite end of the pad.
    let world = Domain::new_empty(Stand::new(asphalt, PAD, 0.));
    let origin = Location::new(START[0], 0., START[1]);
    let bike_build = fleet::motorcycle();

    let forms = [
        chassis_form(),
        fork_form(V::from_array(bike_build.mounts[0].pivot)),
        wheel_form(
            bike_build.mounts[0].tyre.radius,
            bike_build.mounts[0].tyre.width,
            0.279,
        ),
        wheel_form(
            bike_build.mounts[1].tyre.radius,
            bike_build.mounts[1].tyre.width,
            0.241,
        ),
    ];

    let bike = Vehicle {
        first: 4,
        ..Vehicle::new(bike_build)
    }
    .put(0., 0., 0., &Pad(&world, origin));
    let initial_bodies = bike_bodies(origin, &bike, &forms);
    let initial_guides = lean_guides(&world, origin, &bike, 0.);
    let initial_view = chase_view(origin, &bike);
    let mut rider = Rider {
        bike,
        origin,
        input: Controls::default(),
    };

    let mut scene = Scene::new(
        world,
        "The ray predicts lean for a steady turn. Compare the bike as it steers into the bend, then holds it. Transient lean can cross the line.",
        LASTS,
        initial_view,
        Graph {
            axes: ["atan(v*omega/g), deg", "lean angle, deg"],
            measured: vec![vec![[-5., -5.], [40., 40.]]],
            ours: vec![[0., 0.]],
        },
        move |world, seen, dt| {
            rider.input = controls_at(seen.time - 0.5 * dt);
            world.step_among(dt, Default::default(), Some(rider.at()), &mut [&mut rider]);
            let v = &rider.bike;
            let speed = dot(v.velocity, v.forward());
            let eq = (speed * v.angular_velocity[1] / GRAVITY).atan();
            // Keep the signed countersteer and transient roll. Only thin
            // nearby samples, without changing the values shown.
            let point = [eq.to_degrees(), v.lean()[0].to_degrees()];
            if seen.graph.ours.last().is_none_or(|p| (point[0]-p[0]).hypot(point[1]-p[1]) >= 0.3)
                || seen.time >= LASTS - 1e-6
            {
                seen.graph.ours.push(point);
            }
            seen.bodies = bike_bodies(rider.origin, v, &forms);
            seen.outlines = lean_guides(world, rider.origin, v, eq);
            seen.view = chase_view(rider.origin, v);
        },
    )
    .cite("Cossalter 2006, tan(phi) = v*omega/g")
    .legend("Cossalter eq.", "simulated lean")
    .meadow(Meadow::around(PAD, 0.));

    scene.play.seen.bodies = initial_bodies;
    scene.play.seen.outlines = initial_guides;
    scene
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_motorcycle_rides_the_ground_on_display() {
        let Scene {
            mut world,
            mut play,
        } = lean_and_balance();
        let time = world.graph().now();
        let at = play.seen.bodies[0].at;
        world.release_column(at, 3., 0.08, oxel_ground::Material::Asphalt);
        for _ in 0..30 {
            play.step(&mut world, 1. / 60.);
        }
        let rise = play.seen.bodies[0].at.relative_to(at)[1];
        assert!(rise > 0.035, "the road rose 80 mm, the bike rose {rise} m");
        assert!((world.graph().now().seconds() - time.seconds() - 0.5).abs() < 1e-4);
    }

    #[test]
    fn motorcycle_tracks_cossalter_equilibrium_into_steep_lean() {
        let outcomes = [30., 60., 144.].map(ride);
        for [angle, lean] in outcomes {
            assert!(
                (angle - outcomes[1][0]).abs() < 1. && (lean - outcomes[1][1]).abs() < 1.,
                "last equilibrium and lean angles: {outcomes:?}"
            );
        }
    }

    fn ride(rate: f64) -> [f64; 2] {
        let Scene {
            mut world,
            mut play,
        } = lean_and_balance();
        while play.step(&mut world, 1. / rate) {
            let [x, _, z] = play.seen.view.middle.relative_to(Location::ZERO);
            assert!(
                x >= PAD[0][0] + 4.
                    && x <= PAD[1][0] - 4.
                    && z >= PAD[0][1] + 4.
                    && z <= PAD[1][1] - 4.,
                "motorcycle left asphalt skidpad at ({x:.1}, {z:.1})"
            );
        }
        let peak_eq = play.seen.graph.ours.iter().map(|p| p[0]).fold(0., f64::max);
        let peak_lean = play.seen.graph.ours.iter().map(|p| p[1]).fold(0., f64::max);
        assert!(
            peak_eq > 18. && peak_lean > 18. && peak_lean < 42.,
            "expected steady lean > 18 deg, got eq={peak_eq:.1}, lean={peak_lean:.1}"
        );
        let ratio = peak_lean / peak_eq;
        assert!(
            (0.90..=1.22).contains(&ratio),
            "lean/eq ratio {ratio:.3} outside finite-tyre band"
        );
        let [angle, lean] = *play.seen.graph.ours.last().unwrap();
        assert!(
            (angle - lean).abs() < 5. && angle > 18.,
            "steady lean {lean}, predicted {angle}"
        );
        [angle, lean]
    }
}
