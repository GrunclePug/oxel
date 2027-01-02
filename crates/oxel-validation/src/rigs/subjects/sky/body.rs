//! What air does to balls, capsules, wings and raindrops.
use super::{TARGETS, air, table::table};
use crate::Rig;
use oxel_sky::{
    Planet, Profile,
    body::{Meets, Patch, falling, nose_constant, nose_light, thin, wing},
};
use std::f64::consts::PI;

/// Patches of a body turned about X. The outline is (x, r) from nose to tail.
fn turned(outline: &[(f64, f64)]) -> Vec<Patch> {
    const AROUND: usize = 48;
    let mut out = Vec::new();
    for w in outline.windows(2) {
        let ((x0, r0), (x1, r1)) = (w[0], w[1]);
        let (dx, dr) = (x1 - x0, r1 - r0);
        let slant = dx.hypot(dr);
        let r = 0.5 * (r0 + r1);
        for k in 0..AROUND {
            let (s, c) = (2. * PI * (k as f64 + 0.5) / AROUND as f64).sin_cos();
            out.push(Patch {
                at: [0.5 * (x0 + x1), r * c, r * s],
                normal: [-dr / slant, dx / slant * c, dx / slant * s],
                area: 2. * PI * r * slant / AROUND as f64,
            });
        }
    }
    out
}
fn ball() -> Vec<Patch> {
    let n = 60;
    let line = (0..=n).map(|i| {
        let a = PI * f64::from(i) / f64::from(n);
        (-a.cos(), a.sin())
    });
    turned(&line.collect::<Vec<_>>())
}
/// The Apollo capsule, blunt face at x = 0, in diameters (DeRose 1969, figure 4).
fn capsule() -> Vec<Patch> {
    let (nose, edge, cone): (f64, f64, f64) = (1.2, 0.05, 33f64.to_radians());
    // The edge circle touches the inside of the blunt sphere and reaches r = 0.5.
    let r_edge = 0.5 - edge;
    let open = (r_edge / (nose - edge)).asin();
    let x_edge = nose - (nose - edge) * open.cos();
    let mut line: Vec<(f64, f64)> = (0..=24)
        .map(|i| {
            let a = open * f64::from(i) / 24.;
            (nose * (1. - a.cos()), nose * a.sin())
        })
        .collect();
    let stop = PI / 2. + cone;
    line.extend((1..=12).map(|i| {
        let a = open + (stop - open) * f64::from(i) / 12.;
        (x_edge - edge * a.cos(), r_edge + edge * a.sin())
    }));
    let &(x, r) = line.last().expect("the line begins with the nose");
    let tip = 0.75;
    line.extend((1..=12).map(|i| {
        let s = f64::from(i) / 12.;
        (x + (tip - x) * s, r - (tip - x) * s * cone.tan())
    }));
    line.push((tip, 0.));
    turned(&line)
}
fn meets(wind: [f64; 3], mach: f64) -> Meets {
    Meets {
        wind,
        mach,
        gamma: 1.4,
        thin: 0.,
    }
}

pub const BALL: Rig = Rig::new(
    "sky/ball-at-any-speed",
    "Krumins 1972, drag of spheres; Singh and others 2020 above Mach 5",
    |b| {
        let ball = ball();
        let drag = |m: f64| meets([1., 0., 0.], m).loads(&ball, [0.; 3]).0[0] / PI;
        b.target(&TARGETS, "b-sph-cd-m0.3", drag(0.3));
        let blend = "suction at the shoulder ends too early, one blend serves all shapes";
        b.target(&TARGETS, "b-sph-cd-m0.9", drag(0.9)).gap(blend);
        b.target(&TARGETS, "b-sph-cd-m1.0", drag(1.)).gap(blend);
        b.target(&TARGETS, "b-sph-cd-m2", drag(2.));
        b.target(&TARGETS, "b-sph-cd-m4", drag(4.));
        b.target(&TARGETS, "b-sph-cd-hyp", drag(20.));
        let seen = table!("bodies/sphere_cd_vs_mach_krumins1972.csv");
        b.curve(
            "drag over measured",
            ["Mach", "1"],
            seen.iter()
                .map(|r| [r.need("mach"), drag(r.need("mach")) / r.need("cd_re10000")]),
        );
    },
);

pub const CAPSULE: Rig = Rig::new(
    "sky/capsule-trims-itself",
    "DeRose 1969, capsule in free flight; Hillje 1967, flight AS-202",
    |b| {
        let shape = capsule();
        let area = PI / 4.;
        // Angles count from the pointed end first, so 180 degrees is blunt face first.
        let fly = |angle: f64, mach: f64, offset: f64| {
            let a = PI - angle.to_radians();
            let (f, m) = meets([a.cos(), a.sin(), 0.], mach).loads(&shape, [0.27, offset, 0.]);
            let drag = f[0] * a.cos() + f[1] * a.sin();
            let lift = f[0] * a.sin() - f[1] * a.cos();
            (lift / drag, drag / area, m[2])
        };
        let trim = |mach: f64, offset: f64| {
            let (mut low, mut high) = (120., 180.);
            let sign = fly(high, mach, offset).2.signum();
            for _ in 0..50 {
                let mid = 0.5 * (low + high);
                if fly(mid, mach, offset).2.signum() == sign {
                    high = mid
                } else {
                    low = mid
                }
            }
            high
        };
        let (a, c) = (trim(18., -0.028), trim(18., -0.046));
        let flight = trim(28., -0.0299);
        air::put(
            b,
            [
                ("b-capsule-trim-28", a),
                ("b-capsule-ld-28", fly(a, 18., -0.028).0),
                ("b-capsule-trim-46", c),
                ("b-capsule-ld-46", fly(c, 18., -0.046).0),
                ("b-apollo-alpha-m28", flight),
                ("b-apollo-ld-m28", fly(flight, 28., -0.0299).0),
                ("b-apollo-ld-m6", fly(trim(6., -0.0299), 6., -0.0299).0),
            ],
        );
    },
);

pub const WING: Rig = Rig::new(
    "sky/wing-through-a-stall",
    "Sheldahl and Klimas 1981, NACA 0012 at Re 700 000",
    |b| {
        let at = |deg: f64| wing(deg.to_radians(), 0.1, 11f64.to_radians(), 0.0067);
        let most = (0..30).map(|i| at(f64::from(i)).0).fold(0., f64::max);
        air::put(
            b,
            [
                ("b-naca0012-cl5", at(5.).0),
                ("b-naca0012-clmax", most),
                ("b-naca0012-cd90", at(90.).1),
            ],
        );
    },
);

struct Shell {
    mass: f64,
    width: f64,
    drag: f64,
    /// Drag where molecules never meet.
    drag_far: f64,
    lift_over_drag: f64,
}
/// Speed of an entry shell on Mars when it reaches `end`, from `start` metres
/// with `speed` against the air and `down` radians below the horizon.
fn entry(c: &Profile, s: &Shell, start: f64, speed: f64, down: f64, end: f64) -> f64 {
    const GM: f64 = 4.282_837e13;
    let (mut z, mut v, mut g) = (start, speed, -down);
    let dt = 0.02;
    while z > end {
        let a = c.at(z);
        let share = thin(a.free() / s.width);
        let area = PI / 4. * s.width * s.width;
        let drag = s.drag + (s.drag_far - s.drag) * share;
        let drag = 0.5 * a.density() * v * v * area * drag / s.mass;
        let r = 3_389_500. + z;
        let pull = GM / (r * r);
        v += dt * (-drag - pull * g.sin());
        g += dt * (drag * s.lift_over_drag - (pull - v * v / r) * g.cos()) / v;
        z += dt * v * g.sin();
    }
    v
}

pub const ENTRY: Rig = Rig::new(
    "sky/entry",
    "Entry profiles of Viking 2 and Phoenix; Cauchon 1967, FIRE II; Sutton and Graves 1971",
    |b| {
        let angle =
            |stars: f64, down: f64, seen: f64| (stars * down.to_radians().sin() / seen).asin();
        let viking = Shell {
            mass: 980.4,
            width: 3.5,
            drag: 1.6,
            drag_far: 2.6,
            lift_over_drag: 0.18,
        };
        let phoenix = Shell {
            mass: 572.743,
            width: 2.65,
            drag: 1.65,
            drag_far: 2.6,
            lift_over_drag: 0.,
        };
        let two = angle(4612.1, 17.08, 4477.);
        let three = angle(5600.34, 13.01, 5516.7);
        // 1643.0 s of FIRE II: 7.80e-4 kg/m3, 10.48 km/s, nose 0.805 m.
        // Measured above and below 0.2 um. `nose_light` returns total radiation only,
        // so splitting by the measured band share tests only the total sum (4.87 MW/m2).
        let light = nose_light(7.80e-4, 10_480., 0.805);
        let of_air = [(0.755, 0.1112), (0.232, 0.1201), (0.013, 0.1495)];
        air::put(
            b,
            [
                (
                    "c-mars2-speed-30",
                    entry(&air::viking_2(), &viking, 244e3, 4477., two, 30e3),
                ),
                (
                    "c-mars3-speed-30",
                    entry(&air::phoenix(), &phoenix, 145.9e3, 5516.7, three, 30e3),
                ),
                ("b-sg-air", nose_constant(&of_air)),
                ("b-sg-co2", nose_constant(&[(1., 0.1210)])),
                ("b-fire2-qrad", light * 3.3 / 4.87),
                ("b-fire2-qvuv", light * 1.57 / 4.87),
            ],
        );
    },
);

pub const DROP: Rig = Rig::new(
    "sky/raindrop-falls",
    "Atlas and others 1973, a fit to Gunn and Kinzer 1949",
    |b| {
        let ground = Profile::of(&Planet::earth()).expect("Earth has air").at(0.);
        air::put(b, [("b-rain-v2mm", falling(&ground, 9.80665, 2e-3, 998.))]);
    },
);
