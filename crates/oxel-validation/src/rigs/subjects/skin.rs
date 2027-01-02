//! The ground against anything with a skin: plates, tines, legs, rods, balls and
//! wheels, pushed through grains, soil and mud.
//!
//! Most ask the law for a face alone, in ground as strong as the paper says it
//! was. Those at the end run in the engine, with heaps and furrows.
use crate::{Bench, Rig};
use oxel_soil::{
    G, Soil,
    plough::{Bearing, Grip, Hold, Reach, Touch},
};
use oxel_systems::{
    Body, Location, Push,
    skin::{Answer, Face, Form, Medium, Skin, meet},
};
use std::{f64::consts::PI, ops::Range, sync::LazyLock};

const LI: &str = "Li, Zhang and Goldman 2013, Science 339, 1408, supplement fig. S4, S5 and table S3, https://doi.org/10.1126/science.1229163";

pub(super) const RIGS: &[Rig] = &[
    Rig::new("skin/plates-at-every-tilt", LI, plates_at_every_tilt),
    Rig::new("skin/turning-legs", LI, turning_legs),
    Rig::new(
        "skin/yawed-plate",
        "Treers, Cao and Stuart 2021, IEEE Robotics and Automation Letters, fig. 3B, https://doi.org/10.1109/LRA.2021.3057052",
        yawed_plate,
    ),
    Rig::new(
        "skin/narrow-tines",
        "Swick 1984, Virginia Tech, tables 1 and 2, https://vtechworks.lib.vt.edu/bitstreams/c97db5f0-82c4-4791-9446-20cc8b586f31/download",
        narrow_tines,
    ),
    Rig::new(
        "skin/upright-rod",
        "Albert, Pfeifer, Barabasi and Schiffer 1999, PRL 82, 205, https://www.barabasi.com/media/pub_imports/files/59.pdf",
        upright_rod,
    ),
    Rig::new(
        "skin/level-rods",
        "Ding, Gravish and Goldman 2011, PRL 106, 028001, https://arxiv.org/abs/1011.3861",
        level_rods,
    ),
    Rig::new(
        "skin/falling-ball",
        "Katsuragi and Durian 2007, Nature Physics 3, 420, https://arxiv.org/abs/cond-mat/0703072",
        falling_ball,
    ),
    Rig::new(
        "skin/lugged-wheel",
        "Agarwal, Karsai, Goldman and Kamrin 2021, Science Advances 7, eabe0631, https://arxiv.org/abs/2005.10976",
        lugged_wheel,
    ),
    Rig::new(
        "skin/plate-in-mud",
        "Chen, Yi and Shan 2024, fig. 6, https://arxiv.org/abs/2403.02617, and Chen and others 2026, fig. 8, https://arxiv.org/abs/2604.12006, and Liu, Huang and Qian 2023, fig. 4B, https://par.nsf.gov/servlets/purl/10497539",
        plate_in_mud,
    ),
    Rig::new(
        "skin/wide-sweeps",
        "Rahman 2000, University of Manitoba, pages 36 to 42, https://www.nlc-bnc.ca/obj/s4/f2/dsk1/tape3/PQDD_0018/MQ53212.pdf",
        wide_sweeps,
    ),
];

type Vec3 = [f64; 3];

/// Level ground that nothing changes: the law for a face, and no more.
pub(super) struct Bank {
    /// Its strength at a depth in m.
    soil: Box<dyn Fn(f64) -> Soil>,
    grip: Grip,
    soaked: f64,
    held: Vec<(Hold, f64)>,
}
impl Bank {
    pub fn new(soil: impl Fn(f64) -> Soil + 'static, grip: Grip) -> Self {
        Self {
            soil: Box::new(soil),
            grip,
            soaked: 0.,
            held: vec![],
        }
    }
    /// The same all the way down: Pa, the tangent of its friction, kg/m³, and the
    /// friction of the body over that of the ground.
    fn even(cohesion: f64, friction: f64, density: f64, rough: f64) -> Self {
        Self::new(
            move |depth| Soil {
                cohesion,
                friction,
                stress: density * G * depth,
                density,
            },
            Grip::rough(rough),
        )
    }
}
impl Medium for Bank {
    const STRIDE: f64 = 0.02;
    fn look(&mut self, faces: &[Face], parts: &[Range<usize>], inside: &mut Vec<usize>) {
        self.held.clear();
        self.held.resize(faces.len(), Default::default());
        for part in parts {
            // The share of a face that is below the surface, and how deep.
            let below = |i: usize| {
                let f = &faces[i];
                let half = 0.5 * f.area.sqrt() * f.out[0].hypot(f.out[2]) + 1e-9;
                let low = half - f.at[1];
                (low > 0.).then(|| {
                    (
                        (low / (2. * half)).min(1.),
                        0.5 * low.min(2. * half) + (low - 2. * half).max(0.),
                    )
                })
            };
            let touches = part.clone().filter_map(|i| {
                let Face { at, out, area, .. } = faces[i];
                below(i).map(|(_, depth)| Touch {
                    at,
                    out,
                    area,
                    depth,
                })
            });
            let reach = Reach::of(touches);
            for i in part.clone() {
                let Some((share, depth)) = below(i) else {
                    continue;
                };
                let hold = Bearing::new((self.soil)(depth), reach).hold(
                    faces[i].out,
                    self.grip,
                    self.soaked,
                );
                self.held[i] = (hold, share * faces[i].area);
                inside.push(i);
            }
        }
    }
    fn answer(&self, i: usize, face: &Face) -> Answer {
        let (hold, area) = &self.held[i];
        Answer {
            drag: hold.push(face.out, face.velocity).map(|p| p * area),
            ..Answer::default()
        }
    }
    fn book(&mut self, _: usize, _: &Face, _: Vec3, _: f64) {}
}

/// Force in N and moment in N m about the origin on a form that is driven like this.
pub(super) fn driven(bank: &mut Bank, form: Form, twist: [f64; 6]) -> [f64; 6] {
    const DT: f64 = 1e-6;
    let body = Body {
        twist,
        ..Body::default()
    };
    meet(bank, &Skin::of(form), &[body], &[], Location::default(), DT)[0]
        .six
        .map(|j| j / DT)
}
/// About X, Y or Z.
fn turn(axis: usize, degrees: f64) -> [f64; 4] {
    let (s, c) = (0.5 * degrees.to_radians()).sin_cos();
    let mut q = [0., 0., 0., c];
    q[axis] = s;
    q
}

const POPPY: f64 = 0.7265;
const GLASS: f64 = 0.45;
/// Friction and bulk density of Li's five beds, and the stress on a level plate that
/// goes down, N/cm³. Friction is the slope at which the loose grains rest.
const BEDS: [(&str, f64, f64, f64); 5] = [
    ("poppyLP", POPPY, 638., 0.35),
    ("poppyCP", POPPY, 682., 0.56),
    ("gs0.3LP", GLASS, 1450., 0.24),
    ("gs0.3CP", GLASS, 1550., 0.40),
    ("gs3CP", GLASS, 1638., 0.29),
];
/// The figures of the paper as numbers. They belong to its publisher, so a copy of these
/// crates may come without them. `data/SOURCES.md` tells how to read them off again.
static LI_ROWS: LazyLock<String> = LazyLock::new(|| {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/data/skin/li-2013.txt");
    std::fs::read_to_string(path).unwrap_or_default()
});
fn li(kind: &str, medium: &str) -> impl Iterator<Item = (Vec<&'static str>, Vec<f64>)> {
    let start = format!("{kind} {medium} ");
    let rows = LI_ROWS.lines().filter(move |l| l.starts_with(&start));
    rows.map(|l| {
        let (words, numbers) = l
            .split_whitespace()
            .skip(2)
            .partition(|w: &&str| w.parse::<f64>().is_err());
        let numbers: Vec<&str> = numbers;
        (
            words,
            numbers
                .iter()
                .map(|w| w.parse().expect("only numbers are left"))
                .collect(),
        )
    })
}

/// A plate of 38 by 25 by 6 mm at 7 tilts and 13 directions in five beds, 5 cm deep.
/// The tilts and the directions set the pattern of the law. The curves that the authors
/// fit to each bed miss it by 0.12 to 0.2 in lift and 0.06 to 0.11 in drag. The level
/// plate says whether the capacity of a footing gives its size, and that is held out.
fn plates_at_every_tilt(bench: &mut Bench) {
    if LI_ROWS.is_empty() {
        return bench.absent();
    }
    for (name, friction, density, level) in BEDS {
        let stress = |tilt: f64, down: f64| {
            let form = Form::block([0.0254, 0.0064, 0.0381], 0.0064)
                .moved(turn(2, -tilt), [0., -0.05, 0.]);
            let (s, c) = down.to_radians().sin_cos();
            let mut bank = Bank::even(0., friction, density, 0.5);
            let f = driven(&mut bank, form, [-0.01 * c, -0.01 * s, 0., 0., 0., 0.]);
            // N/cm³ on the plate at its middle.
            [f[1], f[0]].map(|f| f / (0.0254 * 0.0381 * 0.05) * 1e-6)
        };
        let own = stress(0., 90.)[0];
        let reading = bench.near(
            &format!("{name}: level plate"),
            "N/cm³",
            own,
            level,
            0.25 * level,
        );
        if ["poppyLP", "gs0.3CP"].contains(&name) {
            reading.gap(
                "strength follows from friction and weight, but how tight grains lie counts more",
            );
        }
        for (axis, side) in ["z", "x"].into_iter().enumerate() {
            let rows = li("plate", name).filter(|r| r.0 == [side]);
            let mut sum = 0.;
            for ((_, row), tilt) in rows.zip([90., 60., 30., 0., -30., -60., -90.]) {
                for (j, got) in row.iter().enumerate() {
                    let share = stress(tilt, 15. * j as f64 - 90.)[axis] / own;
                    sum += (share - got / level).powi(2) / 91.;
                }
            }
            let what = format!(
                "{name}: mean miss of the {}, over the level plate",
                ["lift", "drag"][axis]
            );
            bench
                .within(&what, "", sum.sqrt(), 0. ..=[0.14, 0.11][axis])
                .fitted();
        }
    }
}

/// Three legs of 76 mm that turn through the ground on an axle 2 cm above it. With the
/// stresses measured on plates in the same beds, the authors come within 33 %.
fn turning_legs(bench: &mut Bench) {
    if LI_ROWS.is_empty() {
        return bench.absent();
    }
    let bar = |points: Vec<[f64; 2]>| {
        let ribs: Vec<Vec<Vec3>> = points
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let (a, b) = (
                    points[i.saturating_sub(1)],
                    points[(i + 1).min(points.len() - 1)],
                );
                let d = [b[0] - a[0], b[1] - a[1]];
                let size = d[0].hypot(d[1]) / 0.0032;
                let (x, y) = (-d[1] / size, d[0] / size);
                vec![
                    [p[0] - x, p[1] - y, -0.0127],
                    [p[0] + x, p[1] + y, -0.0127],
                    [p[0] + x, p[1] + y, 0.0127],
                    [p[0] - x, p[1] - y, 0.0127],
                ]
            })
            .collect();
        Form::loft(&ribs, 0.0064)
    };
    let round = |side: f64| {
        let at = |i: usize| (PI * i as f64 / 16.).sin_cos();
        bar((0..=16)
            .map(at)
            .map(|(s, c)| [side * 0.0381 * s, 0.0381 * (c - 1.)])
            .collect())
    };
    for (shape, form) in [
        ("c-leg", round(-1.)),
        ("flat", bar(vec![[0., 0.], [0., -0.0762]])),
        ("reversed", round(1.)),
    ] {
        assert!(form.volume() > 0., "{shape} is inside out");
        for (name, friction, density, level) in BEDS {
            let mut bank = Bank::even(0., friction, density, 0.5);
            // As strong as this bed was under the level plate, so that only the shape counts.
            let plate =
                Form::block([0.0254, 0.0064, 0.0381], 0.0064).moved(turn(2, 0.), [0., -0.05, 0.]);
            let own = driven(&mut bank, plate, [0., -0.01, 0., 0., 0., 0.])[1]
                / (0.0254 * 0.0381 * 0.05)
                * 1e-6;
            let force = |degrees: f64, bank: &mut Bank| {
                let place = form.clone().moved(turn(2, -degrees), [0., 0.02, 0.]);
                // About the axle, which is 2 cm above the origin of the twist.
                driven(bank, place, [-0.2 * 0.02, 0., 0., 0., 0., -0.2]).map(|f| f * level / own)
            };
            let curve: Vec<[f64; 6]> = (0..17)
                .map(|i| force(15. * f64::from(i) - 120., &mut bank))
                .collect();
            for (side, what) in [("z", "lift"), ("x", "thrust")] {
                let row = li("leg", name)
                    .find(|r| r.0 == [shape, side])
                    .expect("the paper has every leg in every bed")
                    .1;
                let most = |v: &mut dyn Iterator<Item = f64>| v.fold(f64::NEG_INFINITY, f64::max);
                // Two curves leak in from above at the end of the record.
                let measured = most(&mut row[..14].iter().copied());
                let got = most(&mut curve.iter().map(|f| if side == "z" { f[1] } else { f[0] }));
                let reading = bench.near(
                    &format!("{shape} in {name}: most {what}"),
                    "N",
                    got,
                    measured,
                    0.33 * measured,
                );
                let strong = [
                    ("c-leg", "poppyLP"),
                    ("c-leg", "poppyCP"),
                    ("c-leg", "gs3CP"),
                    ("flat", "gs3CP"),
                    ("reversed", "gs0.3CP"),
                    ("reversed", "gs3CP"),
                ];
                if side == "x" && strong.contains(&(shape, name)) {
                    reading.gap(
                        "oxel-soil/plough.rs applies whole-leg depth ratio uniformly to shallow upper faces",
                    );
                }
            }
        }
    }
}

/// An upright steel plate of 51 mm, 32 mm deep in loose glass, dragged at any yaw. A
/// law that only knew the speed into the face would give 71 % at 45° and 17 % at 80°.
fn yawed_plate(bench: &mut Bench) {
    let force = |yaw: f64| {
        let form =
            Form::block([0.0032, 0.051, 0.051], 0.0064).moved(turn(1, yaw), [0., -0.0317, 0.]);
        let mut bank = Bank::even(0., GLASS, 1500., 0.5);
        let f = driven(&mut bank, form, [0.01, 0., 0., 0., 0., 0.]);
        let (s, c) = yaw.to_radians().sin_cos();
        [-f[0] * c + f[2] * s, f[0] * s + f[2] * c].map(f64::abs)
    };
    let broad = force(0.)[0];
    bench.near("square to its way", "N", broad, 5.84, 1.2);
    for (yaw, share, along) in [
        (20., 0.928, 0.115),
        (45., 0.839, 0.224),
        (60., 0.693, 0.247),
        (80., 0.42, 0.243),
    ] {
        let f = force(yaw);
        bench.near(
            &format!("against its face at {yaw}°"),
            "of that",
            f[0] / broad,
            share,
            0.08,
        );
        bench.near(
            &format!("along its face at {yaw}°"),
            "of that",
            f[1] / broad,
            along,
            0.08,
        );
    }
}

/// Flat tines 25 to 102 mm wide in a soil that sticks: 2.19 kPa, 36.3°, 1870 kg/m³.
/// Width, rake, depth in cm, speed in cm/s, draft and lift in N, mean of two runs.
/// Two of the 27 cases are left out. They give three times what their neighbours do.
const TINES: [[f64; 6]; 25] = [
    [2.5, 60., 5.1, 5.7, 37., -2.8],
    [2.5, 60., 10.2, 127., 188., -34.],
    [2.5, 60., 15.2, 69., 355., -60.],
    [2.5, 75., 5.1, 33., 66., 7.4],
    [2.5, 75., 10.2, 5.4, 128., 9.3],
    [2.5, 75., 15.2, 121., 466., -11.],
    [2.5, 90., 5.1, 122., 151., 31.],
    [2.5, 90., 10.2, 69., 268., 37.],
    [2.5, 90., 15.2, 5.4, 442., 38.],
    [5.1, 60., 5.1, 69., 93., -12.],
    [5.1, 60., 15.2, 125., 593., -74.],
    [5.1, 75., 5.1, 122., 150., 12.],
    [5.1, 90., 5.1, 5.4, 110., 37.],
    [5.1, 90., 10.2, 121., 485., 90.],
    [7.6, 60., 10.2, 5.6, 233., -29.],
    [7.6, 75., 10.2, 69., 395., 16.],
    [7.6, 75., 15.2, 5.3, 627., 35.],
    [7.6, 90., 15.2, 33., 886., 170.],
    [10.2, 60., 10.2, 33., 293., -61.],
    [10.2, 60., 15.2, 5.3, 520., -98.],
    [10.2, 75., 5.1, 5.3, 134., 17.5],
    [10.2, 75., 10.2, 120., 632., 23.],
    [10.2, 75., 15.2, 68., 904., 38.],
    [10.2, 90., 10.2, 5.5, 516., 115.],
    [10.2, 90., 15.2, 118., 1239., 243.],
];
/// A flat blade whose lower edge leads at this depth, `rake` degrees from level. It is
/// ground sharp from behind, m.
pub(super) fn blade(width: f64, long: f64, thick: f64, rake: f64, depth: f64, pitch: f64) -> Form {
    let (s, c) = rake.to_radians().sin_cos();
    let edge = [0., -depth];
    let back = [-long * c, long * s - depth];
    let at = |z: f64| {
        vec![
            [edge[0], edge[1], z],
            [back[0], back[1], z],
            [back[0] - thick * s, back[1] - thick * c, z],
        ]
    };
    Form::loft(&[at(-0.5 * width), at(0.5 * width)], pitch)
}
fn narrow_tines(bench: &mut Bench) {
    const FRICTION: f64 = 0.7346;
    let mut shares = vec![];
    for [width, rake, depth, speed, draft, lift] in TINES {
        // Measured on steel at each rake.
        let rough = (50.5 - 0.45 * rake).to_radians().tan() / FRICTION;
        let grip = Grip {
            rubs: rough,
            sticks: 1930. / 2190.,
        };
        let mut bank = Bank {
            grip,
            ..Bank::even(2190., FRICTION, 1870., rough)
        };
        let form = blade(
            0.01 * width,
            0.02 * depth / rake.to_radians().sin(),
            0.013,
            rake,
            0.01 * depth,
            0.013,
        );
        let f = driven(&mut bank, form, [0.01 * speed, 0., 0., 0., 0., 0.]);
        shares.push([
            -f[0] / draft,
            (f[1] - lift) / draft,
            speed,
            width,
            depth,
            rake,
        ]);
    }
    let mean = |v: &mut dyn Iterator<Item = f64>| {
        let v: Vec<f64> = v.collect();
        v.iter().sum::<f64>() / v.len() as f64
    };
    let all = mean(&mut shares.iter().map(|s| s[0]));
    bench.near(
        "draft over the measured one, mean of 25 tines",
        "",
        all,
        1.,
        0.1,
    );
    let spread = mean(&mut shares.iter().map(|s| (s[0] / all - 1.).powi(2))).sqrt();
    bench.within(
        "its spread, where two runs differ by 0.05 to 0.18",
        "",
        spread,
        0. ..=0.18,
    );
    for (what, slow) in [("slower than 0.1 m/s", true), ("faster than 1 m/s", false)] {
        let some = shares
            .iter()
            .filter(|s| if slow { s[2] < 10. } else { s[2] > 100. });
        bench.near(
            &format!("the same, {what}"),
            "",
            mean(&mut some.map(|s| s[0])),
            1.,
            0.15,
        );
    }
    let lift = mean(&mut shares.iter().map(|s| s[1]));
    bench.near("miss of the lift over the draft, mean", "", lift, 0., 0.1);
    bench.curve(
        "draft over the measured one",
        ["speed cm/s", "share"],
        shares.iter().map(|s| [s[2], s[0]]),
    );
}

/// Rods that stand in loose beads and are dragged at 1.5 mm/s. The force goes with the
/// width and the square of the depth, within 5 %. How tight they lay is not known, and
/// that alone changes the drag by 28 % (Gravish, Umbanhowar and Goldman 2010).
fn upright_rod(bench: &mut Bench) {
    for (width, depth) in [(0.019, 0.1), (0.0047, 0.1), (0.038, 0.1), (0.019, 0.04)] {
        let rod = Form::round(&[[0.5 * width, -depth], [0.5 * width, depth]], 0.01)
            .moved(turn(0, -90.), [0.; 3]);
        let mut bank = Bank::even(0., GLASS, 1500., 0.4);
        let got = -driven(&mut bank, rod, [0.0015, 0., 0., 0., 0., 0.])[0];
        let what = format!("{} mm wide, {} mm deep", 1000. * width, 1000. * depth);
        let measured = 2.43 * 2500. * G * width * depth * depth;
        bench.near(&what, "N", got, measured, 0.28 * measured);
    }
}

/// Rods of 25 mm by 10 cm that lie in shaken glass and are dragged at 10 cm/s. One
/// that is flat below and round above is pulled down.
fn level_rods(bench: &mut Bench) {
    let radius = 0.0127;
    let rod = |half: bool| {
        let n = 16;
        let mut rib: Vec<[f64; 2]> = (0..=if half { n / 2 } else { n - 1 })
            .map(|i| (2. * PI * i as f64 / n as f64).sin_cos())
            .map(|(s, c)| [radius * c, radius * s])
            .collect();
        if half {
            rib.iter_mut().for_each(|p| p[1] -= 0.4244 * radius);
        }
        let at = |z: f64| rib.iter().map(|p| [p[0], p[1], z]).collect::<Vec<Vec3>>();
        Form::loft(&[at(-0.05), at(0.05)], 0.008)
    };
    let drag = |form: &Form, depth: f64| {
        let mut bank = Bank::even(0., GLASS, 1530., 0.6);
        let f = driven(
            &mut bank,
            form.clone().moved(turn(2, 0.), [0., -depth, 0.]),
            [0.1, 0., 0., 0., 0., 0.],
        );
        [-f[0], f[1]]
    };
    let square = Form::block([2. * radius, 2. * radius, 0.1], 0.008);
    for (name, form, force, lifts) in [
        ("round", rod(false), 10.5, [3.3, 7.0]),
        ("square", square, 10., [1.5, 4.0]),
        ("half round", rod(true), 5., [-1.1, -1.8]),
    ] {
        let reading = bench.near(
            &format!("{name}: drag 4 cm deep"),
            "N",
            drag(&form, 0.041)[0],
            force,
            0.25 * force,
        );
        if name == "half round" {
            reading.gap("oxel-soil/plough.rs blends vertical pullout from upward face normal even in horizontal drag");
        }
        for (depth, lift) in [0.041, 0.103].into_iter().zip(lifts) {
            // The ground carries the undersides too well.
            bench
                .near(
                    &format!("{name}: lift {:.1} cm deep", 100. * depth),
                    "N",
                    drag(&form, depth)[1],
                    lift,
                    0.6,
                )
                .gap("each face answers alone, though a rod probably shields its own underside");
        }
    }
}

/// A steel ball of 25 mm and 69 g falls into loose glass. The depth of its lowest
/// point and the time it takes to stop, also with steps as long as a tick.
fn falling_ball(bench: &mut Bench) {
    let skin = Skin::of(Form::ball(0.0127, 0.004));
    let fall = |speed: f64, dt: f64| {
        let mass = 0.0692;
        let mobility = std::array::from_fn(|i| {
            std::array::from_fn(|j| {
                if i != j {
                    0.
                } else if i < 3 {
                    1. / mass
                } else {
                    1. / (0.4 * mass * 0.0127_f64.powi(2))
                }
            })
        });
        let mut ball = Body {
            at: Location::default().translated([0., 0.0127, 0.]),
            twist: [0., -speed, 0., 0., 0., 0.],
            mobility,
            free: [0., -G * dt, 0., 0., 0., 0.],
            ..Body::default()
        };
        let mut bank = Bank::even(0., GLASS, 1520., 0.4);
        let mut time = 0.;
        while ball.twist[1] < -1e-3 || time == 0. {
            let push = meet(
                &mut bank,
                &skin,
                &[ball],
                &[Push::default()],
                Location::default(),
                dt,
            )[0]
            .six;
            let was = ball.twist[1];
            ball.twist[1] += ball.free[1] + push[1] / mass;
            ball.at = ball
                .at
                .translated([0., 0.5 * (was + ball.twist[1]) * dt, 0.]);
            time += dt;
        }
        [100. * (0.0127 - ball.at.local[1]), time]
    };
    for (speed, depth, time) in [
        (0., 1.80, 0.1),
        (0.64, 2.67, 0.061),
        (1.17, 3.51, 0.054),
        (2.41, 5.66, 0.051),
        (4.03, 7.59, 0.049),
    ] {
        let [deep, stops] = fall(speed, 1. / 3840.);
        bench.near(
            &format!("depth at {speed} m/s"),
            "cm",
            deep,
            depth,
            0.2 * depth,
        );
        bench.near(
            &format!("time at {speed} m/s"),
            "s",
            stops,
            time,
            0.25 * time,
        );
        let [long, _] = fall(speed, 1. / 60.);
        bench
            .near(
                &format!("depth at {speed} m/s in steps of 1/60 s"),
                "of that",
                long / deep,
                1.,
                0.1,
            )
            .must();
    }
}

/// A wheel of 188 mm with 20 lugs of 12 mm turns in loose poppy seeds, free to go
/// along and to sink. Slip counts from the tips of the lugs.
fn lugged_wheel(bench: &mut Bench) {
    const LUGS: usize = 20;
    let mut wheel = Form::round(&[[0.094, -0.07], [0.094, 0.07]], 0.02);
    for i in 0..LUGS {
        let lug = Form::block([0.012, 0.006, 0.14], 0.012).moved([0., 0., 0., 1.], [0.1, 0., 0.]);
        wheel = wheel.plus(lug.moved(turn(2, 360. * i as f64 / LUGS as f64), [0.; 3]));
    }
    let skin = Skin::of(wheel);
    let run = |rpm: f64| {
        let dt = 1. / 480.;
        let spin = -rpm * 2. * PI / 60.;
        let mut mobility = [[0.; 6]; 6];
        (mobility[0][0], mobility[1][1]) = (1. / 23., 1. / 6.3);
        let mut body = Body {
            at: Location::default().translated([0., 0.09, 0.]),
            twist: [0., 0., 0., 0., 0., spin],
            mobility,
            free: [4. / 23. * dt, -G * dt, 0., 0., 0., 0.],
            ..Body::default()
        };
        let mut bank = Bank::even(0., POPPY, 638., 0.6);
        let (mut angle, mut sum, mut count) = (0., [0.; 2], 0.);
        for k in 0..(12. / dt) as usize {
            let push = meet(&mut bank, &skin, &[body], &[], Location::default(), dt)[0].six;
            let was = body.twist;
            body.twist[0] += body.free[0] + push[0] / 23.;
            body.twist[1] += body.free[1] + push[1] / 6.3;
            body.at = body.at.translated([
                0.5 * (was[0] + body.twist[0]) * dt,
                0.5 * (was[1] + body.twist[1]) * dt,
                0.,
            ]);
            angle += spin * dt;
            body.turn = turn(2, angle.to_degrees());
            if k as f64 * dt > 6. {
                sum = [sum[0] + body.twist[0], sum[1] + 0.106 - body.at.local[1]];
                count += 1.;
            }
        }
        sum.map(|v| v / count)
    };
    for (rpm, speed, sinks) in [
        (10., 0.102, 30.),
        (20., 0.195, 31.),
        (30., 0.278, 35.),
        (40., 0.353, 38.),
        (60., 0.351, 46.),
    ] {
        let [v, deep] = run(rpm);
        let fast = bench.near(&format!("speed at {rpm} rpm"), "m/s", v, speed, 0.1 * speed);
        let stays = "the wheel throws no grains out behind, so it does not dig";
        if rpm >= 40. {
            fast.gap(stays);
        }
        let reading = bench.near(
            &format!("sinkage at {rpm} rpm"),
            "mm",
            1000. * deep,
            sinks,
            0.2 * sinks,
        );
        if rpm >= 60. {
            reading.gap(stays);
        }
    }
}

/// Mud of sand and three times as much clay, a quarter of it water, which yields at
/// 6 kPa. A block of 51 by 38 mm goes in and comes out again, and holds on.
fn plate_in_mud(bench: &mut Bench) {
    // Its strength in shear is set by the push, and the rest is held out.
    let mut bank = Bank {
        soaked: 1.,
        ..Bank::even(1100., 0.02, 1840., 1.)
    };
    let block = |deep: f64| {
        Form::block([0.051, 0.025, 0.038], 0.008).moved([0., 0., 0., 1.], [0., 0.0125 - deep, 0.])
    };
    let press = driven(&mut bank, block(0.021), [0., -0.01, 0., 0., 0., 0.])[1];
    let pull = -driven(&mut bank, block(0.016), [0., 0.016, 0., 0., 0., 0.])[1];
    bench.near("push at 21 mm", "N", press, 18.5, 3.).fitted();
    let flipper = Form::block([0.003, 0.05, 0.03], 0.01).moved([0., 0., 0., 1.], [0., -0.01, 0.]);
    let drag = -driven(&mut bank, flipper, [0.05, 0., 0., 0., 0., 0.])[0];
    bench.near(
        "drag of a flipper 3 cm wide and 3.5 cm deep",
        "N",
        drag,
        17.7,
        5.,
    );
    bench
        .near("pull on the way out over that", "", pull / press, 0.7, 0.12)
        .fitted();
}

/// Flat V-shaped sweeps drawn through loamy sand of 9.2 kPa and 29° at 0.6 to 1.4 m/s.
/// Their wings are taken as one straight blade of the same width, length and rake, and
/// their shank is not described. A third one lies nearly level, so that its shank does
/// most of the work, and is left out.
fn wide_sweeps(bench: &mut Bench) {
    for (name, width, long, rake, drafts) in [
        (
            "33 cm",
            0.33,
            0.12,
            21.5_f64,
            [(5, 260., 30.), (10, 540., 60.), (15, 1030., 200.)],
        ),
        (
            "57 cm",
            0.57,
            0.24,
            18.5,
            [(5, 520., 50.), (10, 1110., 60.), (15, 1660., 320.)],
        ),
    ] {
        for (depth, draft, spread) in drafts {
            let deep = 0.01 * f64::from(depth);
            let mut bank = Bank {
                grip: Grip {
                    rubs: 0.73,
                    sticks: 0.,
                },
                ..Bank::even(9230., 0.554, 1566., 0.73)
            };
            let got = -driven(
                &mut bank,
                blade(width, long, 0.004, rake, deep, 0.03),
                [1., 0., 0., 0., 0., 0.],
            )[0];
            let reading = bench.near(
                &format!("sweep of {name}, {depth} cm deep"),
                "N",
                got,
                draft,
                spread,
            );
            // The formula of McKyes and Ali falls short of this one too, by a fifth.
            if name == "57 cm" {
                reading
                    .gap("oxel-soil/plough.rs blends vertical pullout from upward face normal and rig zeros adhesion");
            }
        }
    }
}
