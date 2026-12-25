//! The pickup between two ticks.
use crate::{Location, PatchPlane, TruckPose, WheelPose};
use glam::{DQuat, DVec3};
use std::f64::consts::TAU;

fn mix(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}
fn mix3(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    DVec3::from(a).lerp(b.into(), t).to_array()
}
fn direction(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    DVec3::from(a)
        .lerp(b.into(), t)
        .normalize_or(b.into())
        .to_array()
}
fn place(a: Location, b: Location, t: f64) -> Location {
    b.translated(a.relative_to(b).map(|d| d * (1. - t)))
}
fn turn(a: DQuat, b: DQuat, t: f64) -> DQuat {
    a.slerp(b, t).normalize()
}
fn quat(raw: [f64; 4]) -> DQuat {
    let q = DQuat::from_array(raw);
    if q.length_squared() > 1e-10 {
        q.normalize()
    } else {
        DQuat::IDENTITY
    }
}

/// The same patch of rubber in both ticks moves evenly. Another one, for
/// example on the other shoulder, takes over at once.
fn patch(a: &WheelPose, b: &WheelPose, i: usize, hub: Location, t: f64) -> PatchPlane {
    let (p, q) = (a.patches[i], b.patches[i]);
    let arm = |w: &WheelPose, p: &PatchPlane| DVec3::from(p.point.relative_to(w.position));
    let to = arm(b, &q);
    let same = p.load > 0.
        && q.load > 0.
        && DVec3::from(p.normal).dot(q.normal.into()) > 0.9
        && arm(a, &p).distance(to) < 0.15;
    if !same {
        return PatchPlane {
            point: hub.translated(to.to_array()),
            ..q
        };
    }
    PatchPlane {
        point: hub.translated(arm(a, &p).lerp(to, t).to_array()),
        normal: direction(p.normal, q.normal, t),
        forward: direction(p.forward, q.forward, t),
        length: mix(p.length, q.length, t),
        width: mix(p.width, q.width, t),
        centre_offset: mix(p.centre_offset, q.centre_offset, t),
        compression: mix(p.compression, q.compression, t),
        load: mix(p.load, q.load, t),
    }
}

fn wheel(a: &WheelPose, b: &WheelPose, dt: f64, t: f64) -> WheelPose {
    let position = place(a.position, b.position, t);
    // A fast wheel turns more than half way round in a tick. Its speed says
    // how often, and the measured angles say exactly how far.
    let guess = 0.5 * (a.omega + b.omega) * dt;
    let turned = b.spin - a.spin;
    let turned = turned + TAU * ((guess - turned) / TAU).round();
    let fork = |w: &WheelPose| quat(w.orientation) * DQuat::from_rotation_x(-w.spin);
    let spin = b.spin - turned * (1. - t);
    let orientation = turn(fork(a), fork(b), t) * DQuat::from_rotation_x(spin);
    WheelPose {
        patches: [0, 1].map(|i| patch(a, b, i, position, t)),
        position,
        orientation: orientation.normalize().to_array(),
        velocity: mix3(a.velocity, b.velocity, t),
        omega: mix(a.omega, b.omega, t),
        point: position.translated(b.point.relative_to(b.position)),
        travel: mix(a.travel, b.travel, t),
        compression: mix(a.compression, b.compression, t),
        steering: mix(a.steering, b.steering, t),
        spin,
        ..*b
    }
}

/// The pose a share `t` of the way from one tick to the next, which lasted
/// `dt` seconds. What cannot lie in between, such as the material under a
/// wheel, comes from the later one.
pub fn between(a: &TruckPose, b: &TruckPose, dt: f64, t: f64) -> TruckPose {
    if t >= 1. {
        return *b;
    }
    TruckPose {
        position: place(a.position, b.position, t),
        orientation: turn(quat(a.orientation), quat(b.orientation), t).to_array(),
        velocity: mix3(a.velocity, b.velocity, t),
        angular_velocity: mix3(a.angular_velocity, b.angular_velocity, t),
        wheels: std::array::from_fn(|i| wheel(&a.wheels[i], &b.wheels[i], dt, t)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::divide::Scenario;
    use crate::Controls;
    use terrain_systems::TICK;

    #[test]
    fn both_ends_are_the_ticks_and_the_middle_lies_between_them() {
        let mut world = crate::divide::open(Scenario::ProvingGround, 42);
        for _ in 0..90 {
            world.step(
                TICK,
                Controls {
                    throttle: 1.,
                    steer: 0.4,
                    ..Default::default()
                },
            );
        }
        let a = world.pose();
        world.step(
            TICK,
            Controls {
                throttle: 1.,
                ..Default::default()
            },
        );
        let b = world.pose();
        assert!(b.velocity[0].hypot(b.velocity[2]) > 2.);
        for (t, end) in [(0., &a), (1., &b)] {
            let p = between(&a, &b, TICK, t);
            let near = |p: Location, q: Location| DVec3::from(p.relative_to(q)).length() < 1e-9;
            assert!(near(p.position, end.position));
            assert!(quat(p.orientation).angle_between(quat(end.orientation)) < 1e-6);
            for (w, v) in p.wheels.iter().zip(&end.wheels) {
                assert!(near(w.position, v.position));
                assert!(quat(w.orientation).angle_between(quat(v.orientation)) < 1e-6);
            }
        }
        let half = between(&a, &b, TICK, 0.5);
        for (m, (p, q)) in [(half.position, (a.position, b.position))]
            .into_iter()
            .chain((0..4).map(|i| {
                (
                    half.wheels[i].position,
                    (a.wheels[i].position, b.wheels[i].position),
                )
            }))
        {
            let (near, far) = (DVec3::from(m.relative_to(p)), DVec3::from(q.relative_to(p)));
            assert!((near * 2. - far).length() < 1e-9 && far.length() > 0.02);
        }
    }

    #[test]
    fn a_wheel_keeps_turning_forwards_faster_than_half_a_turn_per_tick() {
        for omega in [-420., -100., 3., 188., 260., 700.] {
            let at = |spin: f64| WheelPose {
                orientation: DQuat::from_rotation_x(spin).to_array(),
                spin,
                omega,
                ..Default::default()
            };
            let turned = omega * TICK;
            // The solver may keep the angle within one turn.
            let (a, b) = (at(1.), at((1. + turned).rem_euclid(TAU)));
            for t in [0.25, 0.5, 0.75] {
                let q = quat(wheel(&a, &b, TICK, t).orientation);
                let expected = DQuat::from_rotation_x(1. + t * turned);
                assert!(q.angle_between(expected) < 1e-6, "{omega} rad/s at {t}");
            }
        }
    }
}
