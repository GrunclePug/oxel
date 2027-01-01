//! Nuts on bolts. Sources and targets live in `crates/oxel-bodies/data/bolts/SOURCES.md`
//! and `crates/oxel-bodies/data/bolts/expected.json`.
use crate::scenes::scene::Scene;
use crate::{Bench, Rig, Targets};
use glam::{DQuat as Q, DVec3 as V};
use oxel_bodies::bolts::{
    Assembly, Clamp, Cluster, Driver, Flange, Hub, Joint, Kind, Size, Spanner, State, Stuff, Tool,
    bed::Sheet,
    flex::Ring,
    hex::Hex,
    law::{Hold, Law, Turn},
    m,
    part::{Mass, Part},
    stand::{H, RATE, Stand},
    thread::{FLANK, limits},
    tool::HAND,
};
use std::{f64::consts::TAU, sync::LazyLock};

pub const RIGS: &[Rig] = &[
    Rig::new("bolts/sizes", "ISO 965-2:1998, tables 1 to 3", sizes),
    Rig::new(
        "bolts/run",
        "ISO 68-1 profile, energy balance of a power screw",
        run,
    ),
    Rig::new("bolts/stand", "A nut on a shelf stays where it is", stand),
    Rig::new("bolts/start", "Everyone who has put a nut on", start),
    Rig::new(
        "bolts/jam",
        "Nicolson and Fearing 1993, ICRA, figs 8 to 10",
        jam,
    ),
    Rig::new(
        "bolts/tighten",
        "Fini and others 2025, PVP2025-154608; Eccles 2010; VDI 2230",
        tighten,
    ),
    Rig::new(
        "bolts/break",
        "Ohashi and Ishimura 1984, J. Japan Soc. Precision Eng. 50(10), fig. 4",
        break_it,
    ),
    Rig::new(
        "bolts/stretch",
        "Gilroy and Frank 1997, CTR 2958-1F, table A.4",
        stretch,
    ),
    Rig::new("bolts/settle", "Nijgh 2016, Delft, figs 3 to 5", settle),
    Rig::new("bolts/strip", "ISO 898-2, proof loads", strip),
    Rig::new(
        "bolts/shake",
        "Kasei 2007, JAMDSM 1(3); Ince and Guden 2021; Eccles 2010",
        shake,
    ),
    Rig::new(
        "bolts/flange",
        "Takaki and Fukuoka 2003, J. High Pressure Inst. Japan 41(3), fig. 4",
        flange,
    ),
    Rig::new(
        "bolts/wheel",
        "Five cone nuts in the right and in the wrong order",
        wheel_on,
    ),
    Rig::new(
        "bolts/spanner",
        "ISO 1711-1, and corners that somebody has rounded",
        spanner,
    ),
    Rig::new(
        "bolts/driver",
        "Makita DTW300, leaflet; Fukuoka 2023, J. JIME 58(5), fig. 5",
        driver,
    ),
    Rig::new(
        "bolts/pipe-flange",
        "ASME B16.5 class 150, lap joint, NPS 4",
        pipe_flange,
    ),
    Rig::new("bolts/steps", "Every law takes the step it is given", steps),
    Rig::new("bolts/rest", "The cheap form against the contacts", rest),
    Rig::new("bolts/cost", "Solver rounds in a tick for one nut", cost).slow(),
];

/// Pre-set benchmark targets from `crates/oxel-bodies/data/bolts/expected.json`.
static TARGETS: LazyLock<Targets> = LazyLock::new(|| {
    Targets::read(include_str!(
        "../../../../oxel-bodies/data/bolts/expected.json"
    ))
});

fn sizes(bench: &mut Bench) {
    // d max, min, d2 max, min of 6g, D2 max, min of 6H. ISO 965-2.
    let table = [
        (
            "size.m6",
            m(6., 1.),
            [5.974, 5.794, 5.324, 5.212, 5.500, 5.350],
        ),
        (
            "size.m12_fine",
            m(12., 1.5),
            [11.968, 11.732, 10.994, 10.854, 11.216, 11.026],
        ),
        (
            "size.m16",
            m(16., 2.),
            [15.962, 15.682, 14.663, 14.503, 14.913, 14.701],
        ),
        (
            "size.m64",
            m(64., 6.),
            [63.920, 63.320, 60.023, 59.743, 60.478, 60.103],
        ),
    ];
    for (id, size, want) in table {
        let have = limits(size);
        let off = (0..6)
            .map(|i| (have[i / 2][i % 2] - want[i]).abs())
            .fold(0., f64::max);
        bench.target(&TARGETS, id, off);
    }
}

/// A nut on a long bolt, away from the plate.
fn loose(size: Size, rub: f64) -> Stand {
    let joint = Joint {
        rub: [rub; 2],
        ..Joint::new(size, 3. * size.d)
    };
    let mut s = Stand::new(&joint, 0.03);
    s.all.gravity = V::Y * -9.81;
    s
}
/// Puts the nut at this height of its thread.
fn lift(s: &mut Stand, by: f64) {
    let lead = s.lead;
    let nut = s.nut_mut();
    nut.at.y += by;
    nut.turn = Q::from_rotation_y(TAU * nut.at.y / lead);
}
/// Its fall from rest over the first tenth of a second.
fn fall(mut s: Stand) -> f64 {
    s.rest(0.02);
    let v = s.nut().speed().y;
    s.rest(0.1);
    (v - s.nut().speed().y) / 0.1
}
/// Closed form of the same with friction.
fn fall_law(j: &Joint) -> f64 {
    let t = j.size.cut();
    let Mass::Own(mass, inertia) = j.nut_mass() else {
        unreachable!("a nut has a mass of its own")
    };
    let k = TAU / t.lead.abs();
    let (r, climb) = (j.thread_radius(), j.arms()[0]);
    let slope = climb / r;
    let grip = j.rub[0] * (1. + slope * slope + FLANK * FLANK).sqrt() / (1. + slope * slope).sqrt();
    let back = r * (slope - grip) / (1. + grip * slope);
    9.81 / (1. + inertia.y * k / (mass * back))
}
/// Friction at which a nut starts to turn by itself.
fn hold_limit(size: Size, h: f64) -> f64 {
    let holds = |rub: f64| {
        let mut s = loose(size, rub);
        for _ in 0..(1. / h) as usize {
            s.step_by(h);
        }
        // Without friction this nut falls at 12 mm/s after a second.
        s.nut().speed().y > -2e-5
    };
    let (mut slides, mut stands) = (0., 0.5);
    for _ in 0..12 {
        let rub = 0.5 * (slides + stands);
        *(if holds(rub) { &mut stands } else { &mut slides }) = rub;
    }
    0.5 * (slides + stands)
}
/// Travel per turn over the pitch.
fn travel(size: Size, speed: f64, turns: f64, h: f64) -> f64 {
    let mut s = loose(size, 0.15);
    lift(&mut s, 3. * turns * size.pitch);
    s.turn(Some((-speed * TAU, 5. * (size.d / 0.012).powi(3))));
    for _ in 0..(0.1 / h) as usize {
        s.step_by(h);
    }
    let (from, y) = (s.turned, s.nut().at.y);
    for _ in 0..(3. * turns / (speed * h)) as usize {
        if (s.turned - from).abs() >= turns * TAU {
            break;
        }
        s.step_by(h);
    }
    (s.nut().at.y - y) / ((s.turned - from) / TAU) / size.pitch
}
/// Torque at 20 kN.
fn torque_at(size: Size, h: f64) -> f64 {
    let mut s = Stand::new(&Joint::new(size, 0.03), 1e-5);
    s.turn(Some((-0.25 * TAU, 1e3)));
    let (mut pull, mut torque) = (0., 0.);
    for _ in 0..(5. / h) as usize {
        s.step_by(h);
        let (f, t) = (s.tension(), s.held_back());
        if f >= 20e3 {
            return torque + (t - torque) * (20e3 - pull) / (f - pull);
        }
        (pull, torque) = (f, t);
    }
    f64::NAN
}

fn run(bench: &mut Bench) {
    let coarse = m(12., 1.75);
    let left = Size {
        left: true,
        ..m(12., 1.5)
    };
    bench.target(&TARGETS, "run.travel_m6", travel(m(6., 1.), 2., 3., H));
    bench.target(&TARGETS, "run.travel_fine_left", travel(left, 2., 3., H));
    bench.target(&TARGETS, "run.travel_m64", travel(m(64., 6.), 0.5, 1., H));

    // The same three things at the usual and at eight times the rate.
    let laws: [&dyn Fn(f64) -> f64; 3] = [
        &|h| travel(coarse, 2., 2., h),
        &|h| hold_limit(coarse, h),
        &|h| torque_at(coarse, h),
    ];
    let most = laws
        .iter()
        .map(|law| (law(1. / 480.) / law(1. / 3840.) - 1.).abs())
        .fold(0., f64::max);
    bench.target(&TARGETS, "run.rate", most);

    // Play: a newton one way, then the other, without turning.
    for (id, way) in [("run.play_axial", V::Y), ("run.play_side", V::X)] {
        let mut s = loose(coarse, 0.);
        s.all.gravity = V::ZERO;
        s.turn(Some((0., 5.)));
        let ends = [1., -1.].map(|sign| {
            (0..3).for_each(|i| s.nut_mut().force[i] = sign * way[i]);
            (0..RATE).for_each(|_| s.step());
            s.nut().at.dot(way)
        });
        let cut = coarse.cut();
        let gap = 2. * (cut.nut_middle - cut.middle);
        let play = if way == V::Y { gap * FLANK } else { gap };
        bench.target(&TARGETS, id, (ends[0] - ends[1]) / play);
    }

    let j = |rub: f64| Joint {
        rub: [rub; 2],
        ..Joint::new(coarse, 0.036)
    };
    bench.target(
        &TARGETS,
        "run.fall",
        fall(loose(coarse, 0.)) / fall_law(&j(0.)),
    );
    bench.target(
        &TARGETS,
        "run.fall_rubbing",
        fall(loose(coarse, 0.02)) / fall_law(&j(0.02)),
    );
    bench.target(&TARGETS, "run.hold_m12", hold_limit(coarse, H));
    bench.target(
        &TARGETS,
        "run.hold_steep",
        hold_limit(
            Size {
                starts: 4,
                ..coarse
            },
            H,
        ),
    );

    // Dropped, turning and tumbling within its play.
    let mut s = loose(coarse, 0.);
    lift(&mut s, 0.05);
    s.nut_mut().set(V::new(0.3, 0.1, 0.2), V::new(3., 40., -5.));
    let start = s.all.energy();
    let mut most = start;
    for _ in 0..5 * RATE {
        s.step();
        most = most.max(s.all.energy());
        if s.nut().at.y < 0.01 {
            break;
        }
    }
    bench.target(&TARGETS, "run.energy", most / start);

    // Both bodies free. The hand's torque pushes back on the bolt.
    let j = j(0.15);
    let mut all = Cluster::default();
    let screw = all.add(Part::new(
        V::ZERO,
        Q::IDENTITY,
        Mass::Own(0.08, V::new(4e-5, 1.5e-6, 4e-5)),
    ));
    let y = 0.03 + 0.5 * j.height;
    let turn = Q::from_rotation_y(TAU * y / coarse.cut().lead);
    let nut = all.add(Part::new(V::Y * y, turn, j.nut_mass()));
    all.link(nut, screw, Law::Thread(j.engaged()));
    all.link(nut, screw, Law::Turn(Turn::new(-10., 0.5)));
    let (mut moved, mut off) = (0f64, 0f64);
    for _ in 0..RATE {
        all.step(H);
        let [nut, screw] = [nut, screw].map(|k| all.parts[k].momentum);
        for (a, b) in nut.into_iter().zip(screw) {
            moved = moved.max(a.abs());
            off = off.max((a + b).abs());
        }
    }
    bench.target(&TARGETS, "run.books", off / moved);
}

/// Ten minutes of a nut that should not move.
fn stand(bench: &mut Bench) {
    let coarse = m(12., 1.75);
    let mut s = loose(coarse, 0.1);
    s.rest(1.);
    let y = s.nut().at.y;
    s.rest(600.);
    bench.target(&TARGETS, "run.creep", (y - s.nut().at.y).abs() * 1e3);
}

/// A nut held above the end of a bolt, ready to be put on.
fn over(j: &Joint, above: f64) -> Stand {
    let mut s = Stand::new(j, 0.);
    let bolt = s.bolt;
    s.all.thread_mut(&bolt).end = END;
    s.all.gravity = V::Y * -9.81;
    let nut = s.nut_mut();
    nut.at = V::Y * (END + 0.5 * j.height + above);
    nut.turn = Q::IDENTITY;
    s
}
/// Height at which the bolt ends.
const END: f64 = 0.03;
/// Fingers: they keep the nut roughly straight and in place, and push.
fn fingers(s: &mut Stand, push: f64, turns: f64) {
    let nut = s.bolt.nut;
    // Fingers weigh something, so the nut does not dart about between them.
    if let Mass::Own(mass, inertia) = &mut s.all.parts[nut].mass {
        *mass += 0.1;
        *inertia += V::splat(1e-5);
    }
    let hold = Hold::new(V::ZERO, Q::IDENTITY, V::new(300., 0., 300.), [0., 2.]);
    s.all.link(nut, 0, Law::Hold(hold));
    s.nut_mut().force[1] = -push;
    s.turn(Some((turns * TAU, 0.5)));
}
/// One of 24 starts: any angle, up to half a millimetre off the middle.
fn begin(j: &Joint, i: u32) -> Stand {
    let mut s = over(j, 0.2e-3);
    let (sin, cos) = (f64::from(i) * 2.4).sin_cos();
    s.nut_mut().at += V::new(sin, 0., cos) * 0.5e-3 * f64::from(i % 4) / 3.;
    s.nut_mut().turn = Q::from_rotation_y(TAU * f64::from(i) / 24.);
    fingers(&mut s, 5., -1.);
    s
}

fn start(bench: &mut Bench) {
    let j = Joint {
        rub: [0.15; 2],
        ..Joint::new(m(12., 1.75), 0.03)
    };
    let mut caught = 0;
    for i in 0..24 {
        let mut s = begin(&j, i);
        let mut left = 3 * RATE;
        while s.turned > -1.25 * TAU && left > 0 {
            s.step();
            left -= 1;
        }
        // Whoever pulls now feels the thread.
        s.nut_mut().force[1] = 20.;
        s.turn(Some((0., 0.5)));
        let y = s.nut().at.y;
        (0..RATE / 5).for_each(|_| s.step());
        caught += u32::from(left > 0 && s.nut().at.y - y <= 0.5 * j.size.pitch);
    }
    bench
        .target(&TARGETS, "start.catch", f64::from(caught) / 24.)
        // Two stand on the end of the tooth, 2 degrees askew. Half a turn back frees both.
        .gap("some nuts stand askew on the end of a tooth until turned back");

    // Backwards with a light push. A fall counts from a twentieth of the pitch
    // in 20 ms, and falls within a quarter of a turn are one click.
    let mut s = over(&j, 0.2e-3);
    fingers(&mut s, 5., 0.5);
    let mut path = vec![];
    while s.turned < 6. * TAU && path.len() < 20 * RATE {
        s.step();
        path.push((s.turned / TAU, s.nut().at.y));
    }
    let (mut clicks, mut last, mut fallen) = (0, -1., 0.);
    for k in 1..path.len().saturating_sub(RATE / 50) {
        if path[k].0 < 0.5 || path[k].0 > 5.5 {
            continue;
        }
        fallen += (path[k - 1].1 - path[k].1).max(0.);
        if path[k].1 - path[k + RATE / 50].1 < 0.05 * j.size.pitch {
            continue;
        }
        if path[k].0 - last > 0.25 {
            clicks += 1;
        }
        last = path[k].0;
    }
    bench.curve(
        "back-spin",
        ["turns", "height m"],
        path.iter().map(|p| [p.0, p.1]),
    );
    bench.target(&TARGETS, "start.clicks", f64::from(clicks) / 5.);
    bench
        .target(&TARGETS, "start.click_height", fallen / 5. / j.size.pitch)
        .gap("the chamfer lets the nut slide off early, so it falls half as far");
}

/// A nut that a robot turns on askew.
fn jam(bench: &mut Bench) {
    // The robot, from eight angles of the thread. The paper does not say which
    // it used, so the middle one of the eight counts.
    let eight =
        |tilt: f64| -> Vec<Robot> { (0..8).map(|k| robot(tilt, f64::from(k) / 8.)).collect() };
    let middle = |mut x: Vec<f64>| {
        x.sort_by(f64::total_cmp);
        0.5 * (x[3] + x[4])
    };
    let (mut low, mut high) = (0.2, 2.4);
    for _ in 0..6 {
        let tilt = 0.5 * (low + high);
        let deep = eight(tilt).iter().filter(|r| r.depth >= 2.2).count();
        *(if deep >= 4 { &mut low } else { &mut high }) = tilt;
    }
    bench
        .target(&TARGETS, "start.jam", 0.5 * (low + high))
        .gap("it jams at 0.8 degrees, as the paper's own theory says");
    let tilts = [1.5, 1.75, 1.9, 2.05, 2.4];
    let depth: f64 = tilts.iter().flat_map(|t| eight(*t)).map(|r| r.depth).sum();
    bench.target(&TARGETS, "start.jam_depth", depth / 40.);
    let turned: f64 = eight(2.8).iter().map(|r| r.turned).sum();
    bench.target(&TARGETS, "start.jam_turn", turned / 8.);
    let lean = eight(1.2);
    bench
        .target(
            &TARGETS,
            "start.jam_share",
            middle(lean.iter().map(|r| r.share).collect()),
        )
        .gap("0.21 where the thread catches well, but the middle of eight angles catches badly");
    bench.target(
        &TARGETS,
        "start.straight",
        middle(eight(0.2).iter().map(|r| r.torque).collect()),
    );
}
struct Robot {
    depth: f64,
    turned: f64,
    share: f64,
    torque: f64,
}
/// The experiment of Nicolson and Fearing 1993 with its published numbers.
fn robot(tilt: f64, phase: f64) -> Robot {
    let mut size = m(14.6, 1.4);
    // As loose as they measured: 0.35 mm of play.
    let play = |fit: f64| {
        let t = Size { fit, ..size }.cut();
        2. * (t.nut_middle - t.middle)
    };
    size.fit = (0.35e-3 - play(0.)) / (play(1.) - play(0.));
    let j = Joint {
        rub: [0.18; 2],
        ..Joint::new(size, 0.03)
    };
    let mut s = over(&j, 0.3e-3);
    s.all.gravity = V::ZERO;
    let lean = Q::from_rotation_x(tilt.to_radians());
    let turn = |angle: f64| lean * Q::from_rotation_y(angle + phase * TAU);
    // The robot turns about the end of the bolt, so the face stays over it.
    let face = |at: V| at + lean * V::new(0., 0.5 * j.height, 0.);
    let mut mouth = V::new(0.3e-3, END + 0.3e-3, 0.);
    (s.nut_mut().turn, s.nut_mut().at) = (turn(0.), face(mouth));
    let (stiff, twist) = (V::new(17e3, 7e3, 17e3), [1.49, 28.65]);
    let nut = s.bolt.nut;
    let hold = s.all.link(
        nut,
        0,
        Law::Hold(Hold::new(face(mouth), turn(0.), stiff, twist)),
    );
    let mut out = Robot {
        depth: 0.,
        turned: 0.,
        share: 0.,
        torque: 0.,
    };
    let (mut t, mut touched) = (0., None);
    let (mut torque, mut righting) = (0., 0.);
    loop {
        t += H;
        mouth.y -= 0.238e-3 * H;
        let at = s.nut().at;
        let Law::Hold(grip) = &mut s.all.links[hold].law else {
            unreachable!("the robot holds the nut there")
        };
        // The hand gives way sideways at 0.3 mm/s for each newton.
        let force = (at - grip.at) * grip.stiff;
        mouth += V::new(force.x, 0., force.z) * 3e-4 * H;
        (grip.at, grip.turn) = (face(mouth), turn(-t));
        let goal = grip.turn;
        s.step();
        let error = Hold::error(goal, s.nut().turn);
        let axis = s.nut().turn * V::Y;
        // Their sensor is smooth over a tenth of a second.
        torque += (error.dot(axis) * twist[0] - torque) * H / 0.1;
        righting += ((error - axis * error.dot(axis)).length() * twist[1] - righting) * H / 0.1;
        if touched.is_none() && force.length() > 0.3 {
            touched = Some(t);
        }
        let low = s.nut().at - axis * 0.5 * j.height;
        out.depth = (END - low.y) / size.pitch;
        out.torque = out.torque.max(torque.abs());
        if torque.abs() > 0.08 || out.depth > 2.2 || t > 40. || torque.is_nan() {
            out.turned = (t - touched.unwrap_or(t)).to_degrees();
            out.share = torque.abs() / righting;
            return out;
        }
    }
}

fn m10() -> Joint {
    Joint {
        flats: 0.016,
        rub: [0.10, 0.09],
        ..Joint::new(m(10., 1.5), 0.03)
    }
}
fn tighten(bench: &mut Bench) {
    let mut s = Stand::new(&m10(), 1e-4);
    s.tighten(54.4, |_| false);
    let (pull, climb) = (s.tension(), s.lead / TAU);
    bench.target(&TARGETS, "tight.fini", pull * 1e-3);
    bench.target(&TARGETS, "tight.share_pitch", pull * climb / 54.4);
    let thread = s.all.shank(&s.bolt).twisting().abs();
    bench.target(
        &TARGETS,
        "tight.share_thread",
        (thread - pull * climb) / 54.4,
    );
    s.rest(0.2);
    bench.target(&TARGETS, "tight.undo", s.undo() / 54.4);

    for (id, rub) in [
        ("tight.dry", [0.430, 0.164]),
        ("tight.worn", [0.713, 0.449]),
    ] {
        let j = Joint {
            rub,
            hole: 0.013,
            flats: 0.0185 / 0.93,
            ..Joint::new(m(12., 1.75), 0.04)
        };
        let mut s = Stand::new(&j, 1e-4);
        s.tighten(80., |_| false);
        bench.target(&TARGETS, id, s.tension() * 1e-3);
    }
    for (id, size) in [
        ("tight.yield_m6", m(6., 1.)),
        ("tight.yield_m16", m(16., 2.)),
    ] {
        let j = Joint::new(size, 3. * size.d);
        let mut s = Stand::new(&j, 1e-4);
        s.tighten(1e5, |s| {
            let shank = s.all.shank(&s.bolt);
            let stress = shank
                .metal
                .map(|m| m.stress(shank.tension(), shank.twisting()));
            stress.is_some_and(|x| x >= 0.9 * j.steel[0])
        });
        bench.target(&TARGETS, id, s.tension() * 1e-3);
        if size.d == 0.016 {
            bench.target(&TARGETS, "tight.yield_torque", s.held_back());
        }
    }
    let mut s = Stand::new(&m10(), 1e-4);
    let mut path = vec![];
    s.tighten(1e5, |s| {
        path.push([s.turned.abs() / TAU, s.held_back(), s.tension() * 1e-3]);
        s.all.shank(&s.bolt).metal.is_some_and(|m| m.broken())
    });
    let most = |k: usize| path.iter().map(|p| p[k]).fold(0., f64::max);
    bench.curve(
        "torque to breaking",
        ["turns", "N m"],
        path.iter().map(|p| [p[0], p[1]]),
    );
    bench.curve(
        "tension to breaking",
        ["turns", "kN"],
        path.iter().map(|p| [p[0], p[2]]),
    );
    bench.target(&TARGETS, "tight.break_torque", most(1));
    bench.target(&TARGETS, "tight.break_load", most(2));
}

/// One M10x1.5 of class 8.8 turned until it breaks. It gave the rise of the
/// friction under the nut, and the strength of the steel is fitted to its
/// largest tension. Where the outer fibre begins to yield is not compared,
/// since the model flows with its whole section at once.
fn break_it(bench: &mut Bench) {
    let j = Joint {
        flats: 0.017,
        hole: 0.011,
        free: 0.4 * 0.055,
        steel: [844e6, 922e6],
        // The mean of what they read in the elastic range and at the knee.
        rub: [0.11, 0.118],
        ..Joint::new(m(10., 1.5), 0.055)
    };
    let mut s = Stand::new(&j, 1e-4);
    let mut path = vec![];
    let mut yielded = None;
    s.tighten(1e5, |s| {
        let shank = s.all.shank(&s.bolt);
        let metal = shank.metal.expect("a bolt knows its steel");
        let turns = s.turned.abs() / TAU;
        path.push([
            turns,
            s.tension() * 1e-3,
            s.held_back(),
            shank.twisting().abs(),
        ]);
        if metal.strain > 0. && yielded.is_none() {
            yielded = Some(turns);
        }
        metal.broken()
    });
    let most = |k: usize| path.iter().map(|p| p[k]).fold(0., f64::max);
    for (name, k, unit) in [
        ("tension", 1, "kN"),
        ("torque", 2, "N m"),
        ("thread", 3, "N m"),
    ] {
        bench.curve(name, ["turns", unit], path.iter().map(|p| [p[0], p[k]]));
    }
    let snug = path.iter().find(|p| p[1] >= 30.).expect("it gets tight")[0];
    let after = |degrees: f64| {
        let turns = snug + degrees / 360.;
        path.iter()
            .find(|p| p[0] >= turns)
            .expect("it turns so far")
    };
    // Read off a plot to 1 kN and 2 N m.
    for (degrees, tension, torque) in [(100., 42.5, 71.5), (200., 45., 74.), (300., 47., 77.)] {
        let now = after(degrees);
        let reading = bench.near(
            &format!("tension {degrees} degrees after 30 kN"),
            "kN",
            now[1],
            tension,
            2.,
        );
        if degrees == 100. {
            reading.gap("the whole section yields at once, while the outer fibre should go first");
        }
        bench.near(
            &format!("torque {degrees} degrees after 30 kN"),
            "N m",
            now[2],
            torque,
            5.,
        );
    }
    bench
        .near("largest tension", "kN", most(1), 48.7, 1.)
        .fitted();
    bench.near("largest torque in the thread", "N m", most(3), 36.5, 3.);
    bench
        .near("largest torque", "N m", most(2), 107., 11.)
        .fitted();
    // One bolt. The spread is what the three of Fini 2025 have in torque.
    let turns = path.last().expect("the nut turned")[0] - yielded.expect("it yields");
    bench.near("turns from yielding to the break", "1", turns, 2.6, 0.6);
}

fn stretch(bench: &mut Bench) {
    // Length of thread in the grip from the bolts that were used.
    let cases = [
        ("stretch.m24_32", m(24., 3.), 0.041, 0.032, 0.009),
        ("stretch.m24_96", m(24., 3.), 0.041, 0.096, 0.017),
        ("stretch.m20_30", m(20., 2.5), 0.034, 0.030, 0.016),
        ("stretch.m20_50", m(20., 2.5), 0.034, 0.050, 0.016),
    ];
    for (id, size, flats, grip, free) in cases {
        let j = Joint {
            flats,
            free,
            hole: size.d + 2e-3,
            steel: [635e6, 830e6],
            ..Joint::new(size, grip)
        };
        let mut s = Stand::new(&j, 1e-4);
        s.tighten(1e5, |s| s.tension() > 45e3);
        let (turned, from) = (s.turned, s.tension());
        s.tighten(1e5, |s| s.tension() > 0.6 * j.steel[0] * j.area());
        let turns = (s.turned - turned).abs() / TAU;
        let reading = bench.target(&TARGETS, id, (s.tension() - from) * 1e-3 / turns);
        if size.d == 0.024 {
            reading.gap("the table contradicts itself, its thinner M20 is stiffer than the M24");
        }
    }
}

fn settle(bench: &mut Bench) {
    // Blasted faces and threads give way by this much, fitted at 48 mm.
    const SETTLE: f64 = 5.6e-6;
    for (id, grip) in [("settle.48", 0.048), ("settle.148", 0.148)] {
        let mut s = Stand::new(&Joint::new(m(20., 2.5), grip), 1e-4);
        s.tighten(1e5, |s| s.tension() > 172e3);
        s.rest(0.2);
        let before = s.tension();
        s.shove(V::Y * -SETTLE * H, H);
        (0..RATE).for_each(|_| s.step());
        bench.target(&TARGETS, id, 1. - s.tension() / before);
    }
}

fn strip(bench: &mut Bench) {
    let cases = [
        ("strip.m10", m(10., 1.5), 0.0084, 640e6, 50.5e3),
        ("strip.m6", m(6., 1.), 0.0052, 640e6, 17.2e3),
        ("strip.m24", m(24., 3.), 0.0215, 750e6, 325e3),
        ("strip.thin", m(10., 1.5), 0.005, 600e6, 22e3),
    ];
    for (id, size, height, nut, proof) in cases {
        let reading = bench.target(&TARGETS, id, pull_off(size, height, nut) / proof);
        if ["strip.m24", "strip.thin"].contains(&id) {
            reading.gap("one factor serves all teeth, fitted to a single M10 nut");
        }
    }
}
/// The plate pushes the nut along a hard bolt until the teeth give way.
fn pull_off(size: Size, height: f64, nut: f64) -> f64 {
    let j = Joint {
        height,
        nut,
        ..Joint::new(size, 2. * size.d)
    };
    let mut s = Stand::new(&j, 1e-5);
    let bolt = s.bolt;
    s.all.shank_mut(&bolt).metal = None;
    s.shove(V::Y * 0.02 * size.pitch * H, H);
    let mut most = 0f64;
    for _ in 0..60 * RATE {
        s.step();
        let now = s.tension();
        most = most.max(now);
        if now < 0.7 * most && most > 1e3 {
            break;
        }
    }
    most
}

/// Kasei's joint. The paper does not give the friction of its oil with MoS2.
/// That in the thread and that under the nut are fitted to two readings, the
/// side force of the second cycle (figure 13) and the turn at 80 um in the
/// fifth (table 2).
fn kasei(pitch: f64) -> Joint {
    Joint {
        flats: 0.016,
        rub: [0.055, 0.063],
        ..Joint::new(m(10., pitch), 0.028)
    }
}
/// Cycles until half of the pull is gone.
fn half(j: Joint, far: f64) -> f64 {
    let mut s = Stand::tight(&j, 10e3);
    let start = s.tension();
    for n in 1..1200 {
        if s.cycle(far).tension < 0.5 * start {
            return f64::from(n);
        }
    }
    f64::INFINITY
}

fn shake(bench: &mut Bench) {
    for (far, slip, turn) in [
        (60e-6, "shake.slip_60", "shake.turn_60"),
        (80e-6, "shake.slip_80", "shake.turn_80"),
        (100e-6, "shake.slip_100", "shake.turn_100"),
        (120e-6, "shake.slip_120", "shake.turn_120"),
    ] {
        let mut s = Stand::tight(&kasei(1.5), 10e3);
        let cycles = [(); 5].map(|()| s.cycle(far));
        if far == 80e-6 {
            bench.target(&TARGETS, "shake.force", cycles[1].force * 1e-3);
        }
        bench.target(&TARGETS, slip, cycles[4].slip * 1e6);
        bench.target(&TARGETS, turn, cycles[4].turn.to_degrees() * 60.);
    }
    let mut s = Stand::tight(&kasei(1.5), 10e3);
    let start = s.tension();
    (0..300).for_each(|_| {
        s.cycle(15e-6);
    });
    bench.target(&TARGETS, "shake.small", 1. - s.tension() / start);
    // Both loosen too fast at the end, the fine one much too fast.
    let rubs = "friction stays the same, while real friction grows as parts rub";
    bench
        .target(&TARGETS, "shake.coarse", half(kasei(1.5), 80e-6))
        .gap(rubs);
    bench
        .target(&TARGETS, "shake.fine", half(kasei(1.25), 80e-6))
        .gap(rubs);

    let m8 = |rub: [f64; 2], grip: f64| Joint {
        flats: 0.013,
        height: 0.0065,
        hole: 0.009,
        rub,
        ..Joint::new(m(8., 1.25), grip)
    };
    // Bolts of ISO 4017 have their thread up to the head.
    let whole = Joint {
        free: 0.023,
        ..m8([0.113, 0.121], 0.023)
    };
    let mut s = Stand::tight(&whole, 17.6e3);
    let start = s.tension();
    (0..400).for_each(|_| {
        s.cycle(0.45e-3);
    });
    bench
        .target(&TARGETS, "shake.ince", (start - s.tension()) / 400.)
        // Theirs loosens evenly for 850 cycles. Their friction under the nut
        // grew from 0.12 to 0.20 in seven tightenings.
        .gap(rubs);

    for (id, pull) in [("shake.torque_5", 5e3), ("shake.torque_15", 15e3)] {
        let mut s = Stand::tight(&m8([0.15; 2], 0.03), pull);
        s.turn(Some((0., 1e3)));
        (0..4).for_each(|_| {
            s.cycle(0.65e-3);
        });
        let reading = bench.target(&TARGETS, id, s.cycle(0.65e-3).torque);
        if pull > 1e4 {
            reading.gap("grip and friction are not published, and with ours nothing slips");
        }
    }

    // A pull along the bolt opens the plates, which push the nut less far.
    let j = Joint {
        flats: 0.016,
        ..Joint::new(m(10., 1.5), 0.028)
    };
    let mut s = Stand::tight(&j, 20e3);
    let start = s.tension();
    let far = 0.6 * start / j.plates();
    let mut y = 0.;
    for k in 1..=1000 * 48 {
        let to = 0.5 * far * (1. - (f64::from(k) / 48. * TAU).cos());
        s.shove(V::Y * (to - y), H);
        y = to;
        s.step();
    }
    bench.target(&TARGETS, "shake.along", 1. - s.tension() / start);
}

/// Turns nut `i` on, a turn a second or slower, until `enough` or until it
/// stands still under this torque. Then the hand lets go.
fn turn_on(
    all: &mut Assembly,
    i: usize,
    speed: f64,
    most: f64,
    enough: impl Fn(&Assembly) -> bool,
) {
    all.turn(i, Some((-speed * TAU, most)));
    let mut still = 0;
    for _ in 0..20 * RATE {
        all.step(H);
        let slow = all.spin(i).abs() < 1e-2;
        still = if slow { still + 1 } else { 0 };
        if still > RATE / 20 || enough(all) {
            break;
        }
    }
    all.turn(i, None);
    (0..RATE / 6).for_each(|_| all.step(H));
}

/// Two flanges of a 4 inch pipe. What hub and pipe put against rolling is
/// fitted to the first pass in star order. The shell of the pipe alone would
/// put 0.6e6 N against it.
fn pipe() -> Flange {
    Flange {
        ring: Ring {
            inner: 0.0575,
            outer: 0.1145,
            thick: 0.024,
            metal: Stuff::STEEL,
            hub: 2.6e6,
            pair: true,
        },
        joint: Joint::new(m(16., 2.), 0.051),
        bolts: 8,
        circle: 0.095_25,
        gasket: [0.0575, 0.0786],
        sheet: Sheet::FIBRE,
        stands: 0.02,
    }
}
fn flange(bench: &mut Bench) {
    let pull = 33.2e3;
    // Mean of two runs, in the order in which the bolts were tightened.
    let star = [
        [0.625, 0.64, 0.49, 0.49, 1.12, 1.15, 1., 1.01],
        [0.985, 1., 0.93, 0.93, 1.025, 1.03, 1., 1.01],
        [0.995, 1., 0.975, 0.985, 1.015, 1.01, 1.01, 1.01],
    ];
    let round = [
        [0.625, 0.935, 0.795, 0.785, 0.81, 0.815, 0.675, 1.01],
        [0.95, 0.98, 0.955, 0.95, 0.975, 0.935, 0.945, 1.01],
        [0.99, 1., 0.99, 0.995, 0.99, 0.99, 0.995, 1.01],
    ];
    for (name, order, seen) in [
        ("star", [0, 4, 2, 6, 1, 5, 3, 7], star),
        ("round", [0, 1, 2, 3, 4, 5, 6, 7], round),
    ] {
        let mut all = Assembly::flange(&pipe());
        all.all.gravity = V::Y * -9.81;
        for snug in [0.01, 0.02, 0.03, 0.04, 0.05, 0.05] {
            for i in order {
                turn_on(&mut all, i, 1., 1e4, |a| a.tension(i) >= snug * pull);
            }
        }
        for (pass, seen) in seen.iter().enumerate() {
            for i in order {
                turn_on(&mut all, i, 0.25, 1e4, |a| a.tension(i) >= pull);
            }
            let off = order.iter().zip(seen);
            let off = off.map(|(i, seen)| (all.tension(*i) / pull - seen).abs());
            let id = format!("flange.{name}_{}", pass + 1);
            bench.target(&TARGETS, &id, off.fold(0., f64::max));
        }
        if name == "round" {
            (0..RATE).for_each(|_| all.step(H));
            let before = all.all.work.steps;
            (0..RATE).for_each(|_| all.step(H));
            bench.target(
                &TARGETS,
                "flange.rest",
                (all.all.work.steps - before) as f64,
            );
        }
    }
}

/// Room around the spigot. It is so wide that only the nuts can centre a wheel.
const ROOM: f64 = 1.5e-3;
/// The pickup's wheel on a level axle. X is up there.
fn hanging() -> Assembly {
    let mut all = Assembly::wheel(&Hub {
        joint: Joint {
            height: 0.0165,
            cone: TAU / 6.,
            rub: [0.15; 2],
            grip: 0.012,
            free: 0.005,
            ..wheel()
        },
        bolts: 5,
        circle: 0.057_15,
        face: [0.032, 0.075],
        spigot: 0.009,
        play: ROOM,
        wheel: 22.,
        inertia: [0.75, 1.2],
        out: 0.03,
        stands: 0.025,
    });
    all.all.gravity = V::X * -9.81;
    all
}
fn wheel_on(bench: &mut Bench) {
    let off = |all: &Assembly| {
        let at = all.all.parts[all.plate].at;
        at.x.hypot(at.z) / ROOM
    };
    // Where the wheel ends up depends on how it happens to stick, down to the
    // last bit of a sine. So every nut is the first one once, and the mean counts.
    let star = [0, 2, 4, 1, 3];
    let from = |start: usize| {
        let star = star.map(|i| (i + start) % 5);
        let mut right = hanging();
        let mut first = 0.;
        for torque in [5., 60., 110.] {
            for i in star {
                turn_on(&mut right, i, 0.5, torque, |_| false);
                if i == start {
                    first = right.tension(i);
                }
            }
        }
        let mut wrong = hanging();
        (0..5).for_each(|i| turn_on(&mut wrong, (i + start) % 5, 0.5, 110., |_| false));
        let (centred, pulls) = (off(&right), right.tensions());
        star.iter()
            .for_each(|i| turn_on(&mut right, *i, 0.5, 110., |_| false));
        let change = right.tensions().into_iter().zip(&pulls);
        let change = change.map(|(b, a)| (b / a - 1.).abs());
        [
            pulls.iter().sum::<f64>() / 5e3,
            1. - pulls[start] / first,
            centred,
            off(&wrong),
            change.fold(0., f64::max),
        ]
    };
    let ends = std::thread::scope(|s| {
        let runs = [0, 1, 2, 3, 4].map(|start| s.spawn(move || from(start)));
        runs.map(|run| run.join().expect("a wheel is on"))
    });
    let [pull, first, centred, crooked, again] =
        std::array::from_fn(|k| ends.iter().map(|end| end[k]).sum::<f64>() / 5.);
    bench.target(&TARGETS, "wheel.pull", pull);
    bench.target(&TARGETS, "wheel.first", first);
    bench.target(&TARGETS, "wheel.centred", centred);
    // A cone of 60 degrees slides at a friction of 0.15, so each nut pulls its
    // own hole to the middle, also the first one at full torque.
    bench
        .target(&TARGETS, "wheel.crooked", crooked)
        .gap("a cone slides at this friction, so each nut centres its own hole");
    bench.target(&TARGETS, "wheel.again", again);
}

/// One bolt of class 8.8 through a thick plate, with a nut that has met it.
fn single(d: f64, pitch: f64, grip: f64) -> Assembly {
    let mut all = Assembly::wheel(&Hub {
        joint: Joint {
            rub: [0.14; 2],
            ..Joint::new(m(d, pitch), grip)
        },
        bolts: 1,
        circle: 0.,
        face: [0.02, 0.05],
        spigot: 0.005,
        play: 0.1e-3,
        wheel: 2.,
        inertia: [2e-3, 3e-3],
        out: 0.5 * grip,
        stands: 0.03,
    });
    all.all.gravity = V::Y * -9.81;
    turn_on(&mut all, 0, 1., 5., |_| false);
    all
}
/// Pulls harder and harder at a spanner until something gives way.
fn heave(open: bool, worn: f64) -> f64 {
    let mut all = single(12., 1.75, 0.03);
    let flats = all.nuts[0].joint.flats;
    Hex::round_off(&mut all.nuts[0].outline, flats, worn);
    all.take(Tool::Spanner(Spanner::new(flats, open)), 0, 0.);
    let mut most = 0f64;
    for k in 0..15 * RATE {
        all.push(-200. * k as f64 * H, HAND);
        all.step(H);
        let Some(held) = all.tool() else { break };
        // It flies round once nothing holds it.
        if all.all.parts[held.part].spin().y.abs() > 3. * HAND / Spanner::new(flats, open).length {
            break;
        }
        most = most.max(-all.torque());
    }
    most
}
fn spanner(bench: &mut Bench) {
    let new = heave(true, 0.);
    bench.target(&TARGETS, "tool.open", new);
    // It falls evenly, from 176 N m with 30 % gone to 23 with 90 %. A ring
    // breaks the bolt until 80 % are gone.
    bench.target(&TARGETS, "tool.worn", heave(true, 0.6) / new);
    bench.target(&TARGETS, "tool.round", heave(true, 0.9) / new);
}

/// Holds the trigger. Returns the pull at every step, and after every blow.
fn hammer(all: &mut Assembly, rate: f64, seconds: f64) -> (Vec<f64>, Vec<f64>) {
    let flats = all.nuts[0].joint.flats;
    all.take(Tool::Driver(Driver::new(flats).at(rate)), 0, 0.);
    all.squeeze(-1.);
    let (mut pulls, mut blows) = (vec![], vec![]);
    for _ in 0..(seconds / H) as usize {
        all.step(H);
        pulls.push(all.tension(0));
        if all.blows() as usize > blows.len() {
            blows.push(all.tension(0));
        }
    }
    all.leave();
    (pulls, blows)
}
fn driver(bench: &mut Bench) {
    for (name, d, pitch, grip, rate) in [
        ("soft", 12., 1.75, 0.03, 30.),
        ("medium", 14., 2., 0.05, 2600. / 60.),
        ("hard", 16., 2., 0.05, 3400. / 60.),
    ] {
        let mut all = single(d, pitch, grip);
        let arm: f64 = all.nuts[0].joint.arms().iter().sum();
        let (pulls, blows) = hammer(&mut all, rate, 5.);
        let at = |seconds: f64| arm * pulls[(seconds / H) as usize - 1];
        bench.curve(
            name,
            ["seconds", "torque N m"],
            pulls
                .iter()
                .enumerate()
                .map(|(k, p)| [k as f64 * H, arm * p]),
        );
        bench.target(&TARGETS, &format!("driver.{name}_5"), at(5.));
        if name == "soft" {
            bench
                .target(&TARGETS, "driver.soft_1", at(1.))
                .gap("the maker does not say how soft his joint is");
            let mut late = single(d, pitch, grip);
            let early = hammer(&mut late, rate, 1.).1.len();
            bench.target(&TARGETS, "driver.rate", (blows.len() - early) as f64 / 4.);
            let more = hammer(&mut all, rate, 2.).0;
            let more = more[more.len() - 1] / pulls[pulls.len() - 1];
            bench.target(&TARGETS, "driver.again", more);
        }
        if name == "hard" {
            for (id, n) in [("driver.root_5", 5), ("driver.root_10", 10)] {
                bench.target(&TARGETS, id, blows[n - 1] / blows[0]);
            }
        }
    }
}

/// A driver takes the eight nuts off one by one. The lower flange hangs on whatever nuts
/// are left, and then goes down to its braces. The hall shows it.
fn pipe_flange(bench: &mut Bench) {
    for rate in [30., 60., 144.] {
        let Scene {
            mut world,
            mut play,
        } = crate::scenes::flange::pipe_flange();
        while play.step(&mut world, 1. / rate) {}
        let graph = &play.seen.graph;
        let braces = graph.measured[0][0][1];
        let drop = graph.ours.last().map_or(f64::NAN, |p| p[1]);
        bench.within(
            &format!("way down to the braces against the drawing, {rate} Hz"),
            "",
            drop / braces,
            0.97..=1.03,
        );
        let falls = graph.ours.iter().find(|p| p[1] > 0.25 * braces);
        let falls = falls.map_or(0., |p| p[0]);
        let hangs = graph.ours.iter().filter(|p| p[0] < falls - 0.3);
        bench.within(
            &format!("hangs lower while a nut is left, {rate} Hz"),
            "mm",
            1e3 * hangs.map(|p| p[1]).fold(0., f64::max),
            0.0..=40.,
        );
        bench.curve(
            &format!("{rate} Hz"),
            ["seconds", "drop m"],
            graph.ours.iter().copied(),
        );
    }
}

/// The steps of a game at 30, 60, 72, 120 and 144 pictures a second, and one
/// that needs no splitting, all against 1/1920 s.
fn steps(bench: &mut Bench) {
    let laws: [(&str, &dyn Fn(f64) -> f64); 4] = [
        ("steps.play", &|h| {
            let mut s = loose(m(12., 1.75), 0.);
            s.all.gravity = V::ZERO;
            s.turn(Some((0., 5.)));
            let ends = [1., -1.].map(|push| {
                s.nut_mut().force[0] = push;
                (0..(1. / h).round() as usize).for_each(|_| s.step_by(h));
                s.nut().at.x
            });
            ends[0] - ends[1]
        }),
        ("steps.tight", &|h| {
            let mut s = Stand::new(&Joint::new(m(12., 1.75), 0.036), 1e-4);
            s.turn(Some((-3., 50.)));
            (0..(2. / h).round() as usize).for_each(|_| s.step_by(h));
            s.tension()
        }),
        ("steps.shake", &|h| {
            let mut s = Stand::tight(&kasei(1.5), 10e3);
            (0..3).for_each(|_| {
                s.cycle_by(80e-6, h);
            });
            s.cycle_by(80e-6, h).turn
        }),
        ("steps.driver", &|h| {
            let mut all = single(12., 1.75, 0.03);
            let flats = all.nuts[0].joint.flats;
            all.take(Tool::Driver(Driver::new(flats)), 0, 0.);
            all.squeeze(-1.);
            (0..(1. / h).round() as usize).for_each(|_| all.step(h));
            all.tension(0)
        }),
    ];
    for (id, law) in laws {
        let fine = law(1. / 1920.);
        let off = [30., 60., 72., 120., 144., 960.].map(|r| [r, law(1. / r) / fine - 1.]);
        bench.curve(&id[6..], ["steps a second", "off"], off);
        bench.target(
            &TARGETS,
            id,
            off.iter().fold(0., |most, o| o[1].abs().max(most)),
        );
    }
}

/// A wheel nut of the pickup.
fn wheel() -> Joint {
    Joint {
        flats: 0.019,
        steel: [940e6, 1040e6],
        nut: 1040e6,
        ..Joint::new(m(12., 1.5), 0.02)
    }
}
/// The same joint again, from the cheap form alone.
fn wake(clamp: &Clamp, joint: &Joint) -> Stand {
    let mut s = Stand::new(joint, 0.);
    let bolt = s.bolt;
    clamp.wake(joint, &mut s.all, &bolt);
    s
}
fn rest(bench: &mut Bench) {
    let joint = wheel();
    let kind = Kind::plain(joint, 0.15);
    let [mut pull, mut turn, mut undoing, mut law] = [0f64; 4];
    let angle = |s: &Stand| {
        let x = s.nut().turn * V::Z;
        x.x.atan2(x.z)
    };
    for load in [1e3, 10e3, 45e3] {
        let mut stays = Stand::tight(&joint, load);
        let small = Clamp::rest(&stays.all, &stays.bolt, 0., 0);
        let mut woken = wake(&small, &joint);
        turn = turn.max((angle(&woken) - angle(&stays)).abs().to_degrees());
        for _ in 0..RATE / 10 {
            stays.step();
            woken.step();
            pull = pull.max((woken.tension() - stays.tension()).abs() / load);
            turn = turn.max((angle(&woken) - angle(&stays)).abs().to_degrees());
        }
        let (a, b) = (stays.undo(), woken.undo());
        undoing = undoing.max((b / a - 1.).abs());
        law = law.max((small.undoes_at(&kind) / a - 1.).abs());
    }
    bench.target(&TARGETS, "rest.jump_tension", pull);
    bench.target(&TARGETS, "rest.jump_turn", turn);
    bench.target(&TARGETS, "rest.jump_undo", undoing);
    bench.target(&TARGETS, "rest.undo", law);

    // The tables come from the contacts at 3.7 and 15 kN, Kasei has 10.
    let mut worst = 1f64;
    for pitch in [1.5, 1.25] {
        let kind = Kind::new(kasei(pitch), 0.);
        for far in [60e-6, 80e-6, 100e-6, 120e-6] {
            let mut s = Stand::tight(&kind.joint, 10e3);
            (0..4).for_each(|_| {
                s.cycle(far);
            });
            let mut small = Clamp::rest(&s.all, &s.bolt, 0., 0);
            let (a, b) = (small.slide(&kind, far), s.cycle(far).turn);
            worst = worst.max(a / b).max(b / a);
        }
    }
    bench.target(&TARGETS, "rest.shake", worst);
    bench.target(
        &TARGETS,
        "same.hash",
        f64::from(u8::from(story() == story())),
    );
}
/// Everything that a replay does, as bits.
fn story() -> Vec<u64> {
    let j = Joint {
        grip: 0.03,
        ..wheel()
    };
    let mut out = vec![];
    let mut keep = |s: &Stand| {
        let numbers = s.all.parts.iter().flat_map(|p| {
            p.momentum
                .into_iter()
                .chain(p.at.to_array())
                .chain(p.turn.to_array())
        });
        out.extend(numbers.map(f64::to_bits));
    };
    let mut s = over(&j, 0.2e-3);
    fingers(&mut s, 5., -1.);
    (0..3 * RATE / 2).for_each(|_| s.step());
    keep(&s);
    let mut s = Stand::tight(&j, 20e3);
    (0..3).for_each(|_| {
        s.cycle(0.2e-3);
    });
    keep(&s);
    let mut s = wake(&Clamp::rest(&s.all, &s.bolt, 0., 0), &j);
    s.undo();
    keep(&s);
    out
}

/// Rounds of the solver in each tick of 1/60 s, and milliseconds, the best of
/// five runs of the same.
fn ticks(start: impl Fn() -> Stand, count: usize) -> Vec<[f64; 2]> {
    let mut best = vec![[0., f64::MAX]; count];
    for _ in 0..5 {
        let mut s = start();
        for [rounds, ms] in &mut best {
            let before = s.all.work.rounds;
            let clock = std::time::Instant::now();
            (0..RATE / 60).for_each(|_| s.step());
            *ms = ms.min(clock.elapsed().as_secs_f64() * 1e3);
            *rounds = (s.all.work.rounds - before) as f64;
        }
    }
    best
}
/// Rounds are the same on every machine and are judged. Milliseconds are for
/// whoever asks what a round takes on his.
fn cost(bench: &mut Bench) {
    let size = m(12., 1.75);
    let running = || {
        let mut s = loose(size, 0.12);
        s.turn(Some((-TAU, 2.)));
        (0..RATE / 10).for_each(|_| s.step());
        s
    };
    let run = ticks(running, 60);
    let tight = || {
        let mut s = Stand::tight(&Joint::new(size, 0.03), 20e3);
        s.turn(Some((-0.1 * TAU, 1e3)));
        s
    };
    let tighten = ticks(tight, 30);
    let j = Joint {
        rub: [0.15; 2],
        ..Joint::new(size, 0.03)
    };
    let start: Vec<_> = (0..24).flat_map(|i| ticks(|| begin(&j, i), 90)).collect();
    let mean = |x: &[[f64; 2]]| x.iter().map(|x| x[0]).sum::<f64>() / x.len() as f64;
    bench.target(&TARGETS, "cost.run", mean(&run));
    bench.target(&TARGETS, "cost.tighten", mean(&tighten));
    let worst = start.iter().fold(0., |most, x| x[0].max(most));
    bench.target(&TARGETS, "cost.start", worst);
    for (name, path) in [("run", run), ("tighten", tighten), ("start", start)] {
        bench.curve(name, ["rounds a tick", "ms"], path);
    }

    // Ten thousand tight bolts of 16 kinds hold under loads that change sides.
    let kinds: Vec<Kind> = (0..16)
        .map(|i| Kind::plain(Joint::new(size, 0.02 + 0.002 * f64::from(i)), 0.15))
        .collect();
    let bolts: Vec<Clamp> = (0..10_000)
        .map(|i| Clamp {
            pull: 20e3 + f64::from(i % 997),
            twist: 10.,
            turn: 0.,
            kind: i % 16,
        })
        .collect();
    let mut loads: Vec<[f64; 2]> = (0..10_000)
        .map(|i| [f64::from(i % 313) * 10., f64::from(i % 211) * 10.])
        .collect();
    for _ in 0..2 {
        for l in &mut loads {
            l[0] = -l[0];
        }
        let moved = bolts
            .iter()
            .zip(&loads)
            .filter(|(b, l)| b.check(&kinds[b.kind as usize], l[0], l[1]) != State::Holds)
            .count();
        assert_eq!(moved, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Targets in `crates/oxel-bodies/data/bolts/expected.json` that no rig reads, and why.
    const LEFT_OUT: [&str; 1] = [
        // Times on a clock differ between machines and belong in a benchmark of their own.
        "cost.rest",
    ];

    #[test]
    fn every_target_is_read() {
        let here = include_str!("bolts.rs");
        let missing: Vec<_> = TARGETS
            .ids()
            .filter(|id| {
                !LEFT_OUT.contains(id)
                    && !here.contains(&format!("\"{id}\""))
                    && !id.starts_with("flange.")
                    && !id.starts_with("driver.")
            })
            .collect();
        assert!(missing.is_empty(), "{missing:?}");
        assert!(LEFT_OUT.iter().all(|id| TARGETS.ids().any(|t| t == *id)));
    }
}
