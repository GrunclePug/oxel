//! The fluid adapter owns the incident field, entry memory, spray and opposite
//! parcel impulses. All requests describe the same pre-contact body state.
use super::dynamics::*;
use super::sizes::*;
use super::*;

/// Exhaust once water has cooled it to 290 K, in J/kg, and how far down it comes out, as kg
/// of water over each square metre.
const COLD_GAS: f64 = 287. * 290.;
const DOWN_THERE: f64 = 500.;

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
fn wade<const W: usize>(
    v: &Vehicle,
    i: usize,
    g: &mut (impl Road + ?Sized),
    dt: f64,
) -> (Row<W>, f64) {
    let orientation = v.orientation;
    let (lug_height, void_fraction) = v.tyre.tread();
    let (w, up, omega) = (&v.wheels[i], v.up(), v.angular_velocity);
    let axle = rotate(orientation, w.local_axle());
    let Mount { tyre, arch, .. } = w.mount;
    let mut request = Immersion {
        wheel: Some(v.first + i),
        position: w.position,
        velocity: w.velocity,
        axle,
        forward: cross(axle, up),
        up,
        angular_velocity: omega,
        omega: w.omega - dot(omega, axle),
        radius: tyre.radius,
        width: tyre.width,
        lug_height,
        void_fraction,
        coverage: w.coverage,
        lug_front: v.tread(i).front(),
        arch: if v.carriage.is_some() { 0. } else { arch },
        drag: None,
        mobility: 0.,
        beneath: 0.,
        slide: 0.,
        dt,
    };
    let afloat;
    [afloat, request.beneath] = planing::ride(request, tyre.inflation, g);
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
pub(super) fn exchange_wheel<const W: usize>(
    v: &mut Vehicle,
    m: &mut Motion<W>,
    g: &mut impl Road,
    dt: f64,
) {
    let (row, afloat) = wade(v, 0, g, dt);
    v.wheels[0].afloat = afloat;
    m.impulse(&row);
}

impl Vehicle {
    /// Stand in the water for `dt` seconds. It takes up its room there and gets the
    /// push of it, and nothing else acts on it.
    pub fn wade(&mut self, dt: f64, ground: &mut impl Road) {
        sized!(self, W => {
            let mut m = Motion::<W>::from_body(self);
            exchange(self, &mut m, ground, dt);
            m.store(self);
        });
    }
}

pub(super) fn exchange<const W: usize>(
    v: &mut Vehicle,
    m: &mut Motion<W>,
    g: &mut impl Road,
    dt: f64,
) {
    let orientation = v.orientation;
    let omega = v.angular_velocity;
    let mut accumulated = Row::ZERO;
    let wheels: [_; W] = {
        let v = &*v;
        g.wade(v.first, dt, |g, i| wade(v, i, g, dt))
    };
    for (wheel, (row, afloat)) in v.wheels.iter_mut().zip(wheels) {
        wheel.afloat = afloat;
        accumulated.take(1., &row);
    }
    for float in &v.build.body.floats {
        let r = float.at;
        let arm = rotate(orientation, r);
        let a = g.immerse(Immersion {
            wheel: None,
            position: add(v.position, arm),
            velocity: add(v.velocity, cross(omega, arm)),
            axle: rotate(orientation, X),
            up: v.up(),
            forward: v.forward(),
            angular_velocity: omega,
            radius: float.radius,
            width: float.width,
            dt,
            ..Immersion::default()
        });
        let j = inverse(orientation, a.impulse);
        let k = body_row(j, add(cross(r, j), inverse(orientation, a.moment)));
        accumulated.take(1., &k);
    }
    let arm = rotate(orientation, v.build.body.pipe);
    let presses = v.air.pressure.max(1e3) + DOWN_THERE * g.gravity();
    let gas = (v.power.drive.made.air + v.power.drive.made.fuel) * COLD_GAS / presses * dt;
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
    accumulated.take(1., &body);
    m.impulse(&accumulated);
}
