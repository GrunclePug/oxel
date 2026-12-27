//! The shape of the boat for the ground: hull, legs and propellers as closed
//! skins, and the bodies that move them. A leg swings up on its pin when the
//! ground pushes harder than its weight and the thrust hold it down, and a
//! propeller that digs brakes its engine.
use crate::{
    body::{Six, add, times, wrench},
    designs,
    prop::Propeller,
    vessel::{Drive, Vessel},
};
use glam::{DQuat, DVec3, dvec3};
use oxel_ground::{
    Location,
    systems::{
        Body, Push,
        skin::{Form, Skin},
    },
};
use std::f64::consts::TAU;

/// A piece of a leg between two levels.
pub(crate) struct Wing {
    /// Height, chord and nose of its lower and its upper end, in axes of the
    /// hull, m.
    pub ends: [[f64; 3]; 2],
    /// Over the chord.
    pub thick: f64,
}
/// How far behind the transom a pin at it has the middle of the leg, m.
const MIDDLE: f64 = 0.45;
/// Between the tips of the blades and the plate over them, m.
pub(crate) const OVER: f64 = 0.03;
/// Radius of the gearcase over the diameter of the propeller.
pub(crate) const CASE: f64 = 0.15;
/// How deep the skeg reaches below the shaft, over the diameter of the propeller.
pub(crate) const SKEG: f64 = 0.55;

/// A place along the leg, which is longer and thicker behind a larger propeller.
pub(crate) fn along(z: f64, k: f64) -> f64 {
    (z + MIDDLE) * k - MIDDLE
}
/// Skeg and leg of an outboard with a propeller of this diameter. The skeg is as
/// thin as a hand is wide long, which is what cuts into a bed.
pub(crate) fn wings(diameter: f64) -> [Wing; 2] {
    let hub = -0.5 * diameter - OVER;
    let k = diameter / designs::FIRST_PROPELLER;
    let end = |y: f64, chord: f64, nose: f64| [y, chord * k, along(nose, k)];
    [
        Wing {
            ends: [
                end(hub - SKEG * diameter, 0.1, -0.36),
                end(hub, 0.24, -0.32),
            ],
            thick: 0.09,
        },
        Wing {
            ends: [end(hub, 0.25, -0.31), end(OVER, 0.3, -0.35)],
            thick: 0.2,
        },
    ]
}
/// A point on the outline of a foil, by the angle around it.
pub(crate) fn foil(angle: f64, y: f64, chord: f64, nose: f64, thick: f64) -> DVec3 {
    let x = 0.5 - 0.5 * angle.cos();
    let t = 5.
        * thick
        * chord
        * (0.2969 * x.sqrt() - 0.126 * x - 0.3516 * x * x + 0.2843 * x.powi(3)
            - 0.1036 * x.powi(4));
    dvec3(-t * angle.sin().signum(), y, nose - x * chord)
}

/// A closed skin over ribs, whichever way round they run.
fn closed(ribs: &[Vec<DVec3>], pitch: f64) -> Form {
    let mut ribs: Vec<Vec<[f64; 3]>> = ribs
        .iter()
        .map(|r| r.iter().map(|p| p.to_array()).collect())
        .collect();
    let form = Form::loft(&ribs, pitch);
    if form.volume() > 0. {
        return form;
    }
    ribs.iter_mut().for_each(|r| r.reverse());
    Form::loft(&ribs, pitch)
}

/// Skeg, leg, gearcase and the plate over the blades, about the pin.
fn leg(drive: &Drive) -> Form {
    let d = drive.prop.diameter;
    let k = d / designs::FIRST_PROPELLER;
    // The hub lies where a pin at the transom would have it, and deeper on a longer shaft.
    let hub = drive.hub.y;
    let drop = hub + 0.5 * d + OVER;
    let base = dvec3(
        0.,
        drive.pivot.y - drop,
        (drive.pivot - drive.hub).z - MIDDLE,
    );
    let still = [0., 0., 0., 1.];
    let along = |z: f64| along(z, k);
    let shift = |x: f64, y: f64, z: f64| (dvec3(x, y, z) - base).to_array();
    let r = CASE * d;
    let case = [
        [0.95 * r, along(-0.5)],
        [r, along(-0.47)],
        [r, along(-0.4)],
        [0.8 * r, along(-0.34)],
        [0.45 * r, along(-0.29)],
        [0., along(-0.27)],
    ];
    let mut all = Form::round(&case, 0.05).moved(still, shift(0., hub - drop, 0.));
    let plate = Form::block([0.19 * k, 0.012, 0.4 * k], 0.07);
    all = all.plus(plate.moved(still, shift(0., -0.006, along(-0.57))));
    for Wing { ends, thick } in wings(d) {
        let ribs = ends.map(|[y, chord, nose]| {
            (0..8)
                .map(|k| foil(TAU * k as f64 / 8., y, chord, nose, thick) - base)
                .collect::<Vec<_>>()
        });
        all = all.plus(closed(&ribs, 0.07));
    }
    all
}
/// Blades with their edges, and the hub, about the hub.
fn blades(prop: &Propeller) -> Form {
    /// Thickness of an edge over that of its section.
    const EDGE: f64 = 0.15;
    let radius = 0.5 * prop.diameter;
    let hub = prop.stations[0].r - 0.5 * prop.stations[0].dr;
    let mut all = Form::round(&[[0.9 * hub, -0.08], [hub, -0.06], [0.9 * hub, 0.08]], 0.06);
    let first = prop.stations[0];
    let last = prop.stations[prop.stations.len() - 1];
    let mut rings = vec![(0.95 * hub, first.chord, first.pitch, first.thick)];
    rings.extend(
        prop.stations
            .iter()
            .map(|s| (s.r, s.chord, s.pitch, s.thick)),
    );
    rings.push((radius, 0.25 * last.chord, last.pitch, last.thick));
    for blade in 0..prop.blades as usize {
        let turn = DQuat::from_rotation_z(TAU * blade as f64 / prop.blades);
        let ribs: Vec<Vec<DVec3>> = rings
            .iter()
            .map(|&(r, chord, pitch, thick)| {
                [
                    (-0.5, EDGE),
                    (0., 1.),
                    (0.5, EDGE),
                    (0.5, -EDGE),
                    (0., -1.),
                    (-0.5, -EDGE),
                ]
                .map(|(x, side)| turn * prop.blade(r, chord, pitch, x, 0.5 * side * thick * chord))
                .to_vec()
            })
            .collect();
        all = all.plus(closed(&ribs, 0.07));
    }
    all
}

/// Of the hull, and of each drive with its propeller turning in it.
pub fn skins(v: &Vessel) -> (Skin, Vec<Skin>) {
    let ribs: Vec<Vec<DVec3>> = v
        .hull
        .ribs()
        .into_iter()
        .map(|r| r.into_iter().map(|p| p - v.centre).collect())
        .collect();
    let dry = |mut skin: Skin| {
        // Water and air have laws of their own here.
        (skin.asks.water, skin.asks.air) = (false, false);
        skin
    };
    let drives = v
        .drives
        .iter()
        .map(|d| dry(Skin::of(leg(d)).with(blades(&d.prop), [0., 0., 1.])));
    (dry(Skin::of(closed(&ribs, 0.3))), drives.collect())
}

fn vector(six: &Six, first: usize) -> DVec3 {
    dvec3(six[first], six[first + 1], six[first + 2])
}
fn join(a: DVec3, b: DVec3) -> Six {
    [a.x, a.y, a.z, b.x, b.y, b.z]
}

impl Vessel {
    /// What the hull gains in `dt` seconds without the ground at one part of it:
    /// at a leg, or at the hull itself. What the ground does at the others counts,
    /// or each would carry the whole weight.
    fn gained(&self, without: Option<usize>, dt: f64) -> Six {
        let mut others = self.given;
        if without.is_some() {
            add(&mut others, 1., &self.borne);
        }
        (0..self.drives.len())
            .filter(|i| Some(*i) != without)
            .for_each(|i| add(&mut others, 1., &self.carried(i)));
        let more = times(&self.body.mobility(), &others);
        std::array::from_fn(|k| (self.gains[k] + more[k]) * dt)
    }
    /// The hull for whoever pushes it, at the start of `dt` seconds. `origin` is
    /// where the coordinates of the boat count from.
    pub fn hull_body(&self, origin: Location, dt: f64) -> Body {
        let b = &self.body;
        Body {
            at: origin.translated(b.at.to_array()),
            turn: b.turn.to_array(),
            twist: b.twist(),
            mobility: b.mobility(),
            free: self.gained(None, dt),
        }
    }
    /// The same for a leg, about its pin, and its propeller, which has turned by
    /// `angle`.
    pub fn drive_bodies(&self, i: usize, origin: Location, angle: f64, dt: f64) -> [Body; 2] {
        let (d, b) = (&self.drives[i], &self.body);
        let arm = b.turn * (d.pivot - self.centre);
        let lean = b.turn * d.lean(self.wheel);
        let pin = lean * DVec3::X;
        // A push on the pin moves the hull, and one about it the leg alone once it
        // hangs free there.
        let swings = d.swings(d.struck[1].dot(pin), b.gravity);
        let mobility = b.mobility();
        let mut rows = [[0.; 6]; 6];
        for k in 0..6 {
            let mut one = [0.; 6];
            one[k] = 1.;
            let (force, moment) = (vector(&one, 0), vector(&one, 3));
            let six = join(force, moment + arm.cross(force));
            let gain = times(&mobility, &six);
            let turn = vector(&gain, 3)
                + if swings {
                    pin * (pin.dot(moment) / d.mount.inertia)
                } else {
                    DVec3::ZERO
                };
            let gain = join(vector(&gain, 0) + vector(&gain, 3).cross(arm), turn);
            (0..6).for_each(|j| rows[j][k] = gain[j]);
        }
        let gained = self.gained(Some(i), dt);
        let [v, w] = [vector(&gained, 0), vector(&gained, 3)];
        let back = if swings {
            -pin * (d.borne(0., b.gravity) / d.mount.inertia * dt)
        } else {
            DVec3::ZERO
        };
        let leg = Body {
            at: origin.translated((b.at + arm).to_array()),
            turn: lean.to_array(),
            twist: join(b.point(arm), b.spin + pin * d.kick[1]),
            mobility: rows,
            free: join(v + w.cross(arm), w + back),
        };
        let out = lean * (d.hub - d.pivot);
        let axis = lean * DVec3::Z;
        let own = axis * (d.prop.hand / d.turning());
        let mut ease = [[0.; 6]; 6];
        for (r, k) in (0..9).map(|n| (n / 3, n % 3)) {
            ease[3 + r][3 + k] = own[r] * axis[k] * d.prop.hand;
        }
        let blades = Body {
            at: origin.translated((b.at + arm + out).to_array()),
            turn: (lean * DQuat::from_rotation_z(angle)).to_array(),
            twist: join(
                vector(&leg.twist, 0) + vector(&leg.twist, 3).cross(out),
                vector(&leg.twist, 3) + axis * (d.spin * d.prop.hand),
            ),
            mobility: ease,
            free: join(
                vector(&leg.free, 0),
                vector(&leg.free, 3) + axis * (d.gain * d.prop.hand * dt),
            ),
        };
        [leg, blades]
    }
    /// What the ground gave a leg and its propeller in `dt` seconds, about pin and
    /// hub. It works evenly over that time.
    pub fn struck(&mut self, i: usize, pushes: &[Push], dt: f64) {
        let lean = self.body.turn * self.drives[i].lean(self.wheel);
        let d = &mut self.drives[i];
        let (mut force, mut moment) = (DVec3::ZERO, DVec3::ZERO);
        d.ploughs = 0.;
        let out = [DVec3::ZERO, lean * (d.hub - d.pivot)];
        for (k, (push, arm)) in pushes.iter().zip(out).enumerate() {
            let six = wrench(arm, vector(&push.six, 0) / dt);
            force += vector(&six, 0);
            let own = vector(&push.six, 3) / dt;
            moment += vector(&six, 3) + own;
            if k == 1 {
                d.ploughs = -own.dot(lean * DVec3::Z) * d.prop.hand;
            }
        }
        d.struck = [force, moment];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::designs;
    use oxel_ground::systems::skin::{Answer, Face, Medium, meet};
    use std::ops::Range;

    /// Sand that yields at a pressure that grows with the depth, in N/m³, and
    /// rubs. Its surface lies at y = 0.
    struct Sand(f64);
    impl Medium for Sand {
        const STRIDE: f64 = 0.03;
        fn look(&mut self, faces: &[Face], _: &[Range<usize>], inside: &mut Vec<usize>) {
            inside.extend((0..faces.len()).filter(|i| faces[*i].at[1] < 0.));
        }
        fn answer(&self, _: usize, face: &Face) -> Answer {
            let v = DVec3::from(face.velocity);
            let out = DVec3::from(face.out);
            let into = v.dot(out);
            if into <= 0. {
                return Answer::default();
            }
            let hold = self.0 * -face.at[1] * face.area;
            let slide = v - out * into;
            Answer {
                drag: (-(out + slide / v.length() * 0.4) * hold).to_array(),
                ..Answer::default()
            }
        }
        fn book(&mut self, _: usize, _: &Face, _: [f64; 3], _: f64) {}
    }

    #[test]
    fn its_skins_are_closed() {
        let boat = designs::first(false);
        let (hull, drives) = skins(&boat);
        let leak = |f: &Form| {
            f.faces
                .iter()
                .map(|f| DVec3::from(f.out) * f.area)
                .sum::<DVec3>()
                .length()
        };
        for part in drives.iter().chain([&hull]).flat_map(|s| &s.parts) {
            assert!(leak(&part.form) < 1e-9, "{}", leak(&part.form));
        }
        let (hull, leg) = (&hull.parts[0].form, &drives[0].parts[0].form);
        assert!((15. ..25.).contains(&hull.volume()), "{} m³", hull.volume());
        assert!(
            (0.004..0.012).contains(&leg.volume()),
            "{} m³",
            leg.volume()
        );
        // A blade is a few millimetres thick.
        let prop = drives[0].parts[1].form.volume();
        assert!((0.0008..0.002).contains(&prop), "{prop} m³");
    }

    /// On land, with its hubs 10 cm under the surface of the ground. Returns turns a minute of the crank, how far
    /// the leg swung, and whether the engine died.
    fn dig(sand: f64, throttle: f64, rate: f64) -> (f64, f64, bool) {
        let mut v = designs::first(false);
        let (_, skins) = skins(&v);
        v.level = -10.;
        v.body.at.y -= 0.1 + (v.body.at + v.body.turn * (v.drives[0].hub - v.centre)).y;
        v.body.free = [0.; 6];
        v.drives.iter_mut().for_each(|d| d.gear = 0.);
        let sea = Low;
        let mut angle = [0.; 2];
        let dt = 1. / rate;
        for tick in 0..(3. * rate) as usize {
            if tick == rate as usize {
                v.drives.iter_mut().for_each(|d| d.gear = 1.);
            }
            if tick >= rate as usize {
                // As fast as a hand opens it.
                v.drives
                    .iter_mut()
                    .for_each(|d| d.throttle = throttle.min(d.throttle + 2.5 * dt));
            }
            for i in 0..2 {
                let bodies = v.drive_bodies(i, Location::ZERO, angle[i], dt);
                let pushes = meet(&mut Sand(sand), &skins[i], &bodies, &[], Location::ZERO, dt);
                v.struck(i, &pushes, dt);
            }
            let steps = (120. * dt).round().max(1.);
            for _ in 0..steps as usize {
                v.step(&sea, dt / steps);
                angle
                    .iter_mut()
                    .zip(&v.drives)
                    .for_each(|(a, d)| *a += d.spin * d.prop.hand * dt / steps);
            }
        }
        let d = &v.drives[0];
        (d.crank / designs::RPM, d.kick[0], !d.motor.fires)
    }
    /// Water far below.
    struct Low;
    impl crate::body::Water for Low {
        fn level(&self, _: f64, _: f64) -> f64 {
            -10.
        }
        fn velocity(&self, _: DVec3) -> DVec3 {
            DVec3::ZERO
        }
    }

    /// On land, with its legs kicked up. Out of gear they fall, and thrust astern holds them.
    #[test]
    fn thrust_astern_keeps_a_kicked_leg_up() {
        for rate in [30., 60., 240.] {
            let left = [0., -4000.].map(|thrust| {
                let mut d = designs::first(false).drives.swap_remove(0);
                (d.kick, d.thrust) = ([0.6, 0.], thrust);
                (0..(2. * rate) as usize).for_each(|_| d.kicked(0., 1. / rate, crate::foil::G));
                d.kick[0]
            });
            assert_eq!(left, [0., 0.6], "at {rate} steps a second");
            // Sand that pushes harder than the thrust still presses it down.
            let mut d = designs::first(false).drives.swap_remove(0);
            (d.kick, d.thrust) = ([0.6, 0.], -4000.);
            (0..rate as usize).for_each(|_| d.kicked(-6000., 1. / rate, crate::foil::G));
            assert!(d.kick[0] < 0.1, "{:?}", d.kick);
        }
    }

    /// Somebody turns the mount to its ends while a leg is kicked up.
    #[test]
    fn a_propeller_over_its_pin_holds_no_leg_up() {
        let mut tuning = crate::tuning::Tuning::default();
        (tuning.mount.pin, tuning.mount.depth) = (0.1, -0.4);
        let mut d = designs::first_drives(&tuning).swap_remove(0);
        assert!(d.hub.y > d.pivot.y);
        (d.kick, d.thrust) = ([0.3, 0.], -4000.);
        (0..120).for_each(|_| d.kicked(0., 1. / 60., crate::foil::G));
        assert_eq!(d.kick[0], 0.);
    }

    #[test]
    fn sand_stops_the_blades_and_mud_only_brakes_them() {
        for rate in [60., 120.] {
            // With the throttle open the limiter hides what mud takes.
            let runs = [(0., 1.), (0., 0.4), (2e4, 0.4), (4e5, 0.), (4e5, 1.)]
                .map(|(sand, throttle)| dig(sand, throttle, rate));
            let [open, free, mud, idle, sand] = runs;
            assert!(
                !open.2 && open.0 > 5500.,
                "in the air the engine races: {open:?}"
            );
            assert!(
                !mud.2 && mud.0 < free.0 - 100.,
                "{mud:?} and in the air {free:?}"
            );
            assert!(idle.2 && idle.0 < 1., "{idle:?}");
            assert!(sand.2, "{sand:?}");
        }
    }
}
