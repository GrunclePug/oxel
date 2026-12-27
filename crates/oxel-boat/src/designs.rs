//! Whole boats: two that were tested, one tanker, and the first boat of the
//! game. Numbers with a source stand next to it, the others are choices.
use crate::body::*;
use crate::fin::Fin;
use crate::hull::Hull;
use crate::prop::*;
use crate::shapes::*;
use crate::tuning::{Tuning, Turning};
use crate::vessel::*;
use glam::{DQuat, DVec3};
use oxel_ground::burn::{gas::Gas, piston::Make};
use std::f64::consts::PI;
use std::sync::{Arc, LazyLock};

pub(crate) const INCH: f64 = 0.0254;
pub const RPM: f64 = 2. * PI / 60.;

/// A body that floats at rest: height and trim from its weight.
pub fn float(hull: &Hull, mass: f64, centre: DVec3, gyration: [f64; 2]) -> Body {
    let [pitch, roll] = gyration;
    let k = DVec3::new(pitch * pitch, pitch * pitch, roll * roll);
    let mut body = Body::new(mass, k * mass);
    let need = mass / crate::foil::RHO;
    let length = hull.length();
    for _ in 0..4000 {
        let (volume, arm) = hull.afloat(&body, centre);
        body.at.y += (volume - need) / need * 0.02 * length * 0.1;
        body.turn =
            DQuat::from_rotation_x(-(volume * arm.z / (need * length)).clamp(-0.01, 0.01) * 0.2)
                * body.turn;
    }
    body
}

/// From the transom to the pin of an engine that is not set back, m.
pub(crate) const PIN: f64 = 0.15;

/// An outboard on the transom, `x` to port of the middle. `below` is how far
/// its plate lies under the keel line.
pub fn outboard((make, ratio): (Arc<Make>, f64), prop: Propeller, x: f64, below: f64) -> Drive {
    let d = prop.diameter;
    // The plate sits a finger's width over the blades.
    let plate = 0.5 * d + 0.03;
    let hub = DVec3::new(x, -below - plate, -0.45);
    let pivot = DVec3::new(x, 0.3, -PIN);
    let chord = 0.65 * d;
    // From the plate down to the end of the skeg, with a gearcase as thick as
    // its bevel gear.
    let leg = Fin {
        root: DVec3::new(x, -below, hub.z + 0.55 * chord),
        span: DVec3::NEG_Y * (plate + 0.55 * d),
        chord: DVec3::NEG_Z * chord,
        thick: 0.22,
        aspect: 2. * (plate + 0.55 * d) / chord,
    };
    Drive {
        steers: true,
        fins: vec![leg],
        // As thick as the bevel gears need, 0.3 of the propeller.
        front: 0.25 * PI * (0.3 * d).powi(2),
        plate: [plate, 0.9 * d],
        ..Drive::new(make, ratio, 0.05, prop, hub, pivot)
    }
}
/// Outboards of Yamaha as their maker describes them: size in litres, cylinders,
/// compression and kW at the shaft of the propeller, all rated at 5500 rev/min and to be
/// run from 5000 to 6000. The limiter stands at 6200, by assumption.
struct Sold(f64, f64, f64, f64);
impl Sold {
    fn make(&self) -> Arc<Make> {
        let Sold(litres, cylinders, squeeze, kilowatts) = *self;
        let make = Make::marine(&Gas::nasa(), 1e-3 * litres, cylinders, squeeze, 6200. * RPM);
        Arc::new(make.rated(1e3 * kilowatts / GEARS, 5500. * RPM))
    }
}
static F225: LazyLock<Arc<Make>> = LazyLock::new(|| Sold(4.169, 6., 10.3, 168.).make());
static F150: LazyLock<Arc<Make>> = LazyLock::new(|| Sold(1e3 * FIRST_ENGINE, 4., 9., 110.).make());
static F50: LazyLock<Arc<Make>> = LazyLock::new(|| Sold(0.996, 4., 9.5, 37.3).make());
/// Its compression is not given, so it has that of the one above.
static F35: LazyLock<Arc<Make>> = LazyLock::new(|| Sold(0.747, 3., 9.5, 26.1).make());

/// Warrior V198 DC with a Yamaha F225: 19.67 ft, 3706 lb, propeller 15.5 x 16.
/// Chine, deadrise and centre of mass are not published.
pub fn warrior() -> Vessel {
    let shape = Workboat {
        length: 5.99,
        beam: 2.05,
        stern: 0.97,
        shoulder: 0.5,
        full: 0.05,
        deadrise: [19., 21., 50.],
        forefoot: 0.55,
        stem: 0.6,
        depth: 1.1,
        flare: 0.22,
    };
    let hull = shape.hull(24).painted();
    let centre = DVec3::new(0., 0.6, 0.36 * shape.length);
    let body = float(&hull, 1681., centre, [0.25 * shape.length, 0.9]);
    let mut boat = Vessel::new(body, hull, centre);
    let prop = wageningen(15.5 * INCH, 3, 0.65, 16. / 15.5);
    boat.drives = vec![outboard((F225.clone(), 1.75), prop, 0., -0.75 * INCH)];
    boat.wind = [1.5, 5.];
    boat
}

/// Willie Predator, 20 ft x 84 in, of Maynord 2001. Deadrise, chine and
/// propeller are not given: these are common for such an aluminium boat.
pub fn predator(mass: f64, horsepower: f64) -> Vessel {
    let shape = Workboat {
        length: 6.1,
        beam: 1.83,
        stern: 1.,
        shoulder: 0.55,
        full: 0.15,
        deadrise: [12., 14., 35.],
        forefoot: 0.6,
        stem: 0.5,
        depth: 0.8,
        flare: 0.15,
    };
    let hull = shape.hull(24).painted();
    let centre = DVec3::new(0., 0.45, 0.36 * shape.length);
    let body = float(&hull, mass, centre, [0.25 * shape.length, 0.75]);
    let mut boat = Vessel::new(body, hull, centre);
    let strong = horsepower > 40.;
    let prop = wageningen(
        11.1 * INCH,
        3,
        0.6,
        if strong { 12. / 11.1 } else { 10. / 11.1 },
    );
    let make = if strong { &F50 } else { &F35 };
    boat.drives = vec![outboard((Arc::clone(make), 1.85), prop, 0., 0.)];
    boat.wind = [1., 4.];
    boat
}

/// The first boat: an aluminium landing craft with a bow ramp and a flat deck
/// that takes the pickup, driven by two outboards that tilt up on a beach.
pub const FIRST: Workboat = Workboat {
    length: 9.6,
    beam: 2.8,
    stern: 1.,
    shoulder: 0.62,
    full: 0.72,
    deadrise: [12., 13., 20.],
    forefoot: 0.6,
    stem: 0.62,
    depth: 1.15,
    flare: 0.12,
};
/// Displacement of its engines, m3.
pub(crate) const FIRST_ENGINE: f64 = 2.785e-3;
/// Diameter of its propellers.
pub const FIRST_PROPELLER: f64 = 15.25 * INCH;
/// Its outboards from port to starboard, as somebody tuned them.
pub fn first_drives(tuning: &Tuning) -> Vec<Drive> {
    let Tuning {
        engine,
        propeller,
        mount,
        helm,
        ..
    } = tuning;
    let make = Arc::new(engine.make(&F150));
    let [diameter, pitch] = tuning.screw();
    let n = engine.count();
    let hangs = tuning.hangs();
    let drive = |i: usize| {
        let mut prop = wageningen(diameter, propeller.blades, propeller.area, pitch / diameter);
        prop.law = propeller.law;
        let x = tuning.place(i);
        // One in the middle turns like those to starboard.
        let side = if 2 * i + 1 < n { 1. } else { -1. };
        prop.hand = match propeller.turning {
            Turning::Outwards => -side,
            Turning::Inwards => side,
            Turning::Alike => 1.,
        };
        let mut drive = outboard((make.clone(), engine.ratio), prop, x, mount.depth);
        for part in [&mut drive.hub, &mut drive.pivot, &mut drive.fins[0].root] {
            part.z -= mount.back;
        }
        drive.pivot.y = mount.pin;
        // As heavy as one of the same shape.
        drive.shaft *= (diameter / FIRST_PROPELLER).powi(5);
        drive.mount = hangs.clone();
        drive.size = tuning.size();
        (drive.gears, drive.oil, drive.hot) = (engine.gears, engine.oil, engine.exhaust);
        drive.rates = [helm.opens, helm.closes];
        drive.neutral = helm.neutral;
        drive.shifts = helm.shift;
        drive.revs = helm.revs;
        drive
    };
    (0..n).map(drive).collect()
}
/// Puts weight, size and drag of the hull in, wherever the boat is.
pub fn first_hull(boat: &mut Vessel, tuning: &Tuning) {
    let (mass, centre, inertia) = tuning.weighs();
    let tuning = &tuning.hull;
    let by = boat.body.turn * (centre - boat.centre);
    boat.body.at += by;
    // Every other point goes on as it did, and so do its waves.
    boat.body.velocity += boat.body.spin.cross(by);
    if let Some(p) = &mut boat.patch {
        p.shift(by);
    }
    boat.centre = centre;
    (boat.body.mass, boat.body.inertia) = (mass, inertia);
    (boat.hull.rough, boat.hull.law) = (tuning.rough, tuning.law);
    boat.wind = [tuning.air, tuning.abeam];
    boat.wells
        .iter_mut()
        .for_each(|w| w.drains = tuning.scuppers);
}
pub fn first(loaded: bool) -> Vessel {
    let hull = FIRST.hull(24).painted();
    let tuning = Tuning::default();
    let ((light, own, inertia), truck) = (tuning.weighs(), 1650.);
    // Empty, the engines and the wheelhouse aft draw the centre back. The
    // truck stands with its own centre 5 m from the transom.
    let mass = light + if loaded { truck } else { 0. };
    let mix = |own: f64, cargo: f64| (own * light + cargo * (mass - light)) / mass;
    let centre = DVec3::new(0., mix(own.y, 1.15), mix(own.z, 4.7));
    let body = float(
        &hull,
        mass,
        centre,
        [inertia.x, inertia.z].map(|i| (i / light).sqrt()),
    );
    let mut boat = Vessel::new(body, hull, centre);
    boat.drives = first_drives(&tuning);
    boat.wind = [tuning.hull.air, tuning.hull.abeam];
    boat.wells = vec![Well {
        back: 0.3,
        front: 8.6,
        half: 1.3,
        floor: 0.45,
        rim: 1.15,
        volume: 0.,
        drains: tuning.hull.scuppers,
    }];
    boat
}

/// KVLCC2 at full scale: 320 m, propeller 9.86 m, rudder 136.7 m2.
pub fn tanker() -> Vessel {
    let (length, beam, draught) = (320., 58., 20.8);
    let hull = ship(length, beam, draught, 0.81, 0.12 * length, 28);
    let mass = 0.81 * length * beam * draught * crate::foil::RHO;
    let mut body = Body::new(
        mass,
        DVec3::new(80f64.powi(2), 80f64.powi(2), 23f64.powi(2)) * mass,
    );
    // Its centre of mass lies 18.6 m over the keel, and so far aft that it
    // floats level.
    let (_, middle) = hull.afloat(&body, DVec3::ZERO);
    let centre = DVec3::new(0., 18.6 - draught, middle.z);
    let at = float(&hull, mass, centre, [80., 23.]);
    (body.at, body.turn) = (at.at, at.turn);
    let mut boat = Vessel::new(body, hull, centre);
    let prop = wageningen(9.86, 4, 0.431, 0.721);
    let hub = DVec3::new(0., -15.3, 0.02 * length);
    // Its speed is held in the test, so no engine works.
    boat.drives = vec![Drive {
        drag: 0.39,
        spin: 7.8,
        fixed: Some(7.8),
        ..Drive::new(F225.clone(), 1., 1e5, prop, hub, hub)
    }];
    let chord = 136.7 / 15.8;
    let fin = Fin {
        root: DVec3::new(0., -4.5, 0.25 * chord),
        span: DVec3::NEG_Y * 15.8,
        chord: DVec3::NEG_Z * chord,
        thick: 0.18,
        aspect: 1.826,
    };
    boat.rudders = vec![(fin, 0.5)];
    boat
}
