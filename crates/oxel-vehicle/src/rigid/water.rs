//! The fluid adapter owns the incident field, entry memory, spray and opposite
//! parcel impulses. All requests describe the same pre-contact body state.
use super::dynamics::*;
use super::*;

/// Seven sealed equivalent cylinders. Their total volume is 1.99 m³.
/// The collision hull itself is sampled against the measured GLB.
const NODES: [Vec3; 7] = [
    [-0.48, -0.10, 1.05],
    [0.48, -0.10, 1.05],
    [-0.65, -0.10, 0.],
    [0., -0.10, 0.],
    [0.65, -0.10, 0.],
    [-0.48, -0.10, -1.05],
    [0.48, -0.10, -1.05],
];

/// End of the exhaust pipe, below the rear bumper. By assumption, the model of the
/// body has none.
const PIPE: Vec3 = [0.6, -0.24, -2.35];
/// Exhaust in m³/kg once water has cooled it, at 290 K and the pressure half a metre
/// down.
const COLD_GAS: f64 = 287. * 290. / 1.06e5;

impl TyreKind {
    /// Mechanical tread geometry (height in metres, plan void fraction).
    pub fn tread(self) -> (f64, f64) {
        match self {
            Self::Highway => (0.004, 0.28),
            Self::AllTerrain => (0.010, 0.44),
            Self::OffRoad => (0.018, 0.60),
            Self::Mud => (0.028, 0.70),
            Self::Chains => (0.012, 0.65),
        }
    }
}

/// Impulse of the water on wheel `i`, and how much of the wheel it carries.
fn wade(v: &Vehicle, i: usize, g: &mut (impl Road + ?Sized), dt: f64) -> (Row, f64) {
    let orientation = v.orientation;
    let (lug_height, void_fraction) = v.tyre.tread();
    let (w, up, omega) = (&v.wheels[i], v.up(), v.angular_velocity);
    let axle = rotate(orientation, w.local_axle());
    let mut request = Immersion {
        wheel: Some(i),
        position: w.position,
        velocity: w.velocity,
        axle,
        forward: cross(axle, up),
        up,
        angular_velocity: omega,
        omega: w.omega - dot(omega, axle),
        radius: RADIUS,
        width: WIDTH,
        lug_height,
        void_fraction,
        coverage: w.coverage,
        lug_front: v.tread(i).front(),
        arch: if v.carriage.is_some() { 0. } else { 1. },
        drag: None,
        mobility: 0.,
        beneath: 0.,
        slide: 0.,
        dt,
    };
    let afloat;
    [afloat, request.beneath] = planing::ride(request, g);
    request.slide = planing::SLIDE * afloat * w.normal_load;
    let a = g.immerse_tread(request, v.tread(i), w.spin);
    let row = hub_row(
        i,
        w,
        inverse(orientation, a.impulse),
        inverse(orientation, a.moment),
    );
    (row, afloat)
}

/// The first wheel alone, on a carriage. How the level of the water changes
/// around it does not come back as a push.
pub(super) fn exchange_wheel(v: &mut Vehicle, m: &mut Motion, g: &mut impl Road, dt: f64) {
    let (row, afloat) = wade(v, 0, g, dt);
    v.wheels[0].afloat = afloat;
    m.impulse(&row);
}

impl Vehicle {
    /// Stand in the water for `dt` seconds. It takes up its room there and gets the
    /// push of it, and nothing else acts on it.
    pub fn wade(&mut self, dt: f64, ground: &mut impl Road) {
        let mut m = Motion::from_body(self);
        exchange(self, &mut m, ground, dt);
        m.store(self);
    }
}

pub(super) fn exchange(v: &mut Vehicle, m: &mut Motion, g: &mut impl Road, dt: f64) {
    let orientation = v.orientation;
    let omega = v.angular_velocity;
    let mut accumulated = ZERO;
    let wheels = {
        let v = &*v;
        g.wade(dt, |g, i| wade(v, i, g, dt))
    };
    for (wheel, (row, afloat)) in v.wheels.iter_mut().zip(wheels) {
        wheel.afloat = afloat;
        for (entry, x) in accumulated.iter_mut().zip(row) {
            *entry += x;
        }
    }
    for r in NODES {
        let arm = rotate(orientation, r);
        let a = g.immerse(Immersion {
            wheel: None,
            position: add(v.position, arm),
            velocity: add(v.velocity, cross(omega, arm)),
            axle: rotate(orientation, X),
            up: v.up(),
            forward: v.forward(),
            angular_velocity: omega,
            radius: 0.35,
            width: 0.74,
            dt,
            ..Immersion::default()
        });
        let j = inverse(orientation, a.impulse);
        let k = body_row(j, add(cross(r, j), inverse(orientation, a.moment)));
        for (entry, x) in accumulated.iter_mut().zip(k) {
            *entry += x;
        }
    }
    let arm = rotate(orientation, PIPE);
    let gas = (v.power.drive.made.air + v.power.drive.made.fuel) * COLD_GAS * dt;
    // It leaves so fast that it breaks up like a wave.
    g.breathe(
        add(v.position, arm),
        add(v.velocity, cross(omega, arm)),
        gas,
        0.,
    );
    let a = g.finish_immersion(v, dt);
    let body = body_row(
        inverse(orientation, a.impulse),
        inverse(orientation, a.moment),
    );
    for (entry, x) in accumulated.iter_mut().zip(body) {
        *entry += x;
    }
    m.impulse(&accumulated);
}
