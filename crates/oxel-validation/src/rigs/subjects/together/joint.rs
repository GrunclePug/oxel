//! Two plates, a bolt with a real thread, a nut that is turned on, and
//! something between the plates. It is built, pushed, pulled, shaken and taken
//! apart, and each reading names the part that it is about.
use super::Lines;
use crate::scenes::joint::*;
use crate::{Bench, subjects::matter};
use glam::DVec3 as V;
use oxel_bodies::bolts::{
    Stuff, Tool,
    bed::Sheet,
    part::{first, six},
};
use oxel_soil::matter::{Memory, Room, Soft};
use rayon::prelude::*;
use std::f64::consts::{PI, TAU};

/// Cork begins to fold at 0.6 MPa and spruce gives way at 3, so they get less.
const CORK: Case = Case {
    name: "cork",
    metal: Stuff::STEEL,
    sheet: Sheet {
        thick: 5e-3,
        soft: Soft::CORK,
    },
    torque: 8.,
};
const SPRUCE: Case = Case {
    name: "spruce",
    metal: Stuff::STEEL,
    sheet: Sheet {
        thick: 20e-3,
        soft: Soft::SPRUCE,
    },
    torque: 15.,
};
/// Where the plate leaves for good, by its speed over 4 ms: it, and the pushes on
/// ring and nut. While the ring holds, it moves at 1 cm/s, but for a jump when the
/// nut lets go. A slide loosens the nut, so what counts is the load at its start.
fn slides(path: &[[f64; 4]]) -> [f64; 4] {
    let some = (4e-3 / h()).round() as usize;
    let holds = |p: &&[[f64; 4]]| (p[some][0] - p[0][0]).abs() < 0.02 * some as f64 * h();
    path.windows(some + 1).rfind(holds).expect("it was held")[some]
}
/// N/m on the way from one share of that force to another.
fn stiff(path: &[[f64; 4]], from: f64, to: f64) -> f64 {
    let most = slides(path)[1];
    let [a, b] = [from, to].map(|s| {
        *path
            .iter()
            .find(|p| p[1] >= s * most)
            .expect("it was pushed")
    });
    (b[1] - a[1]) / (b[0] - a[0])
}
/// Friction of rubber on steel between the points that were read off the figure.
fn measured_grip(pressure: f64) -> f64 {
    let rows = matter::ON_STEEL.map(|[p, rub]| [p * matter::KGF, rub]);
    let k = rows
        .iter()
        .position(|r| r[0] > pressure)
        .unwrap_or(rows.len() - 1)
        .max(1);
    let ([a, x], [b, y]) = (rows[k - 1], rows[k]);
    x + (y - x) * (pressure - a) / (b - a)
}
pub fn bolted_joint(bench: &mut Bench) {
    let mut jobs: Vec<Box<dyn Fn() -> Lines + Send + Sync>> = vec![];
    for case in [METAL, RUBBER, CORK, SPRUCE] {
        jobs.push(Box::new(move || tightened(&case)));
        jobs.push(Box::new(move || pushed(&case)));
        jobs.push(Box::new(move || pulled(&case)));
        jobs.push(Box::new(move || taken_apart(&case)));
    }
    jobs.push(Box::new(shaken));
    let lines: Vec<Lines> = jobs.par_iter().map(|j| j()).collect();
    lines.into_iter().flatten().for_each(|line| line(bench));
}
/// One line about one part of one joint.
fn line(
    lines: &mut Lines,
    case: &Case,
    what: &str,
    unit: &'static str,
    got: f64,
    law: f64,
    spread: f64,
) {
    let what = format!("{}: {what}", case.name);
    lines.push(Box::new(move |b| {
        b.near(&what, unit, got, law, spread).must();
    }));
}
/// The thread, the torque, the clamp force and what each part gives for it.
fn tightened(case: &Case) -> Lines {
    let mut out = vec![];
    // Fingers put the nut on the end of the bolt and spin it down.
    let mut it = Bolted {
        all: case.build(false),
    };
    it.all.fit(0);
    it.all.take(Tool::Fingers, 0, 0.);
    it.all.press(5., V::ZERO);
    it.all.squeeze(-1.);
    let mut way = vec![];
    while it.all.tension(0) < 60. && (way.len() as f64) < 20. / h() {
        it.all.step(h());
        way.push([-it.all.nuts[0].turned / TAU, it.all.nut(0).0.y]);
    }
    it.all.leave();
    let at = |turns: f64| {
        way.iter()
            .find(|w| w[0] >= turns)
            .map_or([f64::NAN; 2], |w| *w)
    };
    let [a, b] = [at(3.), at(8.)];
    let joint = it.all.nuts[0].joint;
    let size = joint.size;
    let climbs = (a[1] - b[1]) / (b[0] - a[0]) / size.pitch;
    line(
        &mut out,
        case,
        "thread, travel of a turn over the pitch",
        "1",
        climbs,
        1.,
        0.01,
    );

    let made = it.tighten(case);
    // VDI 2230: what climbs, what rubs in the thread and what rubs under the nut.
    let middle = size.d - 0.649_52 * size.pitch;
    let arm = 0.159 * size.pitch + 0.577 * middle * joint.rub[0] + joint.ring()[0] * joint.rub[1];
    line(
        &mut out,
        case,
        "nut, clamp force over VDI 2230 at its torque",
        "1",
        made.clamp * arm / case.torque,
        1.,
        0.03,
    );
    // Bolt, thread and metal in a row, with half a diameter in head and nut each.
    // Teeth and rough faces give a little more.
    let bar = |across: f64, long: f64| long / (Stuff::STEEL.young * PI / 4. * across * across);
    let gives = bar(size.d, joint.grip - joint.free + 0.5 * size.d)
        + bar(2. * (joint.area() / PI).sqrt(), joint.free)
        + bar(size.d - 1.2269 * size.pitch, 0.5 * size.d)
        + 1. / joint.plates();
    let gave = made.winds * size.pitch - made.squeezed;
    line(
        &mut out,
        case,
        "bolt and plates, stretch over their stiffness",
        "1",
        gave / (gives * made.clamp),
        1.1,
        0.1,
    );

    // Left alone: the ring bears what the bolt pulls, less the plate that hangs.
    it.run(1.5);
    let steps = it.all.all.work.steps;
    it.run(0.5);
    line(
        &mut out,
        case,
        "steps of the solver once it rests",
        "1",
        (it.all.all.work.steps - steps) as f64,
        0.,
        0.,
    );
    let [squeezed, load] = it.ring();
    let clamp = it.all.tension(0);
    let hangs = 9.81 * case.plate_mass();
    line(
        &mut out,
        case,
        "pull of the bolt over what ring and plate put on it",
        "1",
        clamp / (load + hangs),
        1.,
        2e-3,
    );
    // The ring in the joint against a piece of it that was pressed alone.
    if case.sheet.thick > 1e-3 {
        // Its time counts too: rubber lets go while the nut is still turning.
        let eases = case.sheet.soft.eases;
        let (mut memory, mut alone) = (Memory::default(), 0.);
        for [pressed, seconds] in &made.path {
            alone = case.alone(*pressed)[0];
            memory.pass(alone, eases, *seconds);
        }
        memory.pass(alone, eases, 2.);
        let alone = memory.ahead(eases, 0.).of([alone, 0.])[0];
        line(
            &mut out,
            case,
            "ring in the joint over one pressed alone",
            "1",
            load / alone,
            1.,
            0.02,
        );
        let share = squeezed / case.sheet.thick;
        let what = format!("{}: part of its thickness that the ring lost", case.name);
        // Drawings ask for 0.1 to 0.3 of rubber, and cork takes half.
        let range = match case.name {
            "rubber" => 0.1..=0.3,
            "cork" => 0.3..=0.6,
            _ => 0. ..=0.02,
        };
        out.push(Box::new(move |b| {
            b.within(&what, "1", share, range).must();
        }));
    }
    // The hand that held the plate up had pressed on the ring too.
    let (name, after, hand) = (case.name, clamp / made.clamp, (HAND + hangs) / made.clamp);
    out.push(Box::new(move |b| {
        b.within(
            &format!("{name}: pull left after 2 s"),
            "1",
            after,
            0.98..=1. + hand,
        )
        .must();
    }));
    out
}
/// From the side: in a slot the plate goes when friction ends, both ways, and in
/// a hole the bolt stops it.
fn pushed(case: &Case) -> Lines {
    let mut out = vec![];
    let (mut it, _) = Bolted::tight(case, true);
    it.run(0.5);
    let rate = 0.25 * case.torque * 1e3;
    let far = if case.name == RUBBER.name {
        0.008
    } else {
        0.003
    };
    let there = it.push(rate, far, 40e3);
    it.all.load([0.; 6]);
    it.run(0.3);
    let back = it.push(-rate, 1.7 * far, 40e3);
    let nut = it.all.nuts[0].joint.rub[1];
    for (way, path) in [("one way", &there), ("the other", &back)] {
        let [_, force, load, clamp] = slides(path);
        let rub = if case.name == RUBBER.name {
            measured_grip(load / case.area())
        } else {
            case.sheet.soft.grip.high
        };
        // Rubber has the points of a test. For the others this only says that the
        // coefficient of the law arrives.
        let over = if case.name == RUBBER.name {
            "what was measured"
        } else {
            "its coefficient"
        };
        let what = format!("friction, push that slides it {way} over {over}");
        line(
            &mut out,
            case,
            &what,
            "1",
            force.abs() / (rub * load + nut * clamp),
            1.,
            0.05,
        );
    }
    if ["rubber", "cork"].contains(&case.name) {
        // The nut slips first, and then only the ring holds. Spruce hardly gives,
        // so there the nut is still letting go.
        let law = case.sheet.soft.shears(0.) * case.area() / case.sheet.thick;
        line(
            &mut out,
            case,
            "ring, stiffness from the side over that of a block",
            "1",
            stiff(&there, 0.65, 0.9) / law,
            1.,
            0.1,
        );
    }
    let (mut it, _) = Bolted::tight(case, false);
    let path = it.push(rate, 5e-3, 1.2 * slides(&there)[1]);
    line(
        &mut out,
        case,
        "hole, way of the plate to the bolt",
        "mm",
        1e3 * path[path.len() - 1][0],
        0.5e3 * (HOLE - 0.012),
        0.45,
    );
    out
}
/// Along the bolt: who bears the pull, and when the plates part.
fn pulled(case: &Case) -> Lines {
    let mut out = vec![];
    let (mut it, made) = Bolted::tight(case, false);
    it.run(1.);
    let (start, [squeezed, _]) = (it.all.tension(0), it.ring());
    let mut path = vec![];
    // The bolt yields at 54 kN.
    while it.ring()[1] > 0. && it.all.tension(0) < 45e3 {
        let pull = 10e3 * path.len() as f64 * h();
        it.all.load(six(V::Y * pull, V::ZERO));
        it.all.step(h());
        path.push([pull, it.all.tension(0), it.ring()[1]]);
    }
    let last = path[path.len() - 1];
    // How much of a small pull the bolt feels: all of it on something soft, and
    // none on metal, where it only takes the load off the faces.
    let early = path
        .iter()
        .find(|p| p[0] > 0.2 * start)
        .expect("it was pulled");
    let feels = (early[1] - start) / early[0];
    let upper = made.clamp / (made.winds * 1.75e-3 - made.squeezed);
    let lower = {
        let e = squeezed;
        let [a, b] = [e, 0.98 * e].map(|s| {
            case.sheet.soft.press(
                s / case.sheet.thick,
                e / case.sheet.thick,
                Room::ring(RING[0], RING[1], case.sheet.thick),
            )[0]
        });
        (a - b) * case.area() / (0.02 * e)
    };
    line(
        &mut out,
        case,
        "bolt, part of a pull that it feels",
        "1",
        feels,
        upper / (upper + lower),
        0.06,
    );
    // On something soft the bolt feels the pull, and some of them would yield it first.
    let parts = if last[2] <= 0. { last[0] } else { f64::NAN };
    if case.name == METAL.name || parts.is_finite() {
        let hangs = 9.81 * case.plate_mass();
        line(
            &mut out,
            case,
            "plates, pull at which they part over that in the bolt",
            "1",
            parts / (last[1] - hangs),
            1.,
            0.01,
        );
    }
    // Metal comes back by a thousandth of a millimetre and holds on a little longer.
    if case.name == METAL.name {
        line(
            &mut out,
            case,
            "plates, pull at which they part over the clamp force",
            "1",
            parts / start,
            1.01,
            0.015,
        );
    }
    let name = format!("{} pulled", case.name);
    out.push(Box::new(move |b| {
        b.curve(
            &name,
            ["pull N", "bolt N"],
            path.iter().map(|p| [p[0], p[1]]),
        )
    }));
    out
}
/// Junker 1969: a push from the side turns a nut loose once it makes its face
/// slip, and not before: with 2.5 times what holds the nut, and not with 0.6.
fn shaken() -> Lines {
    let left = |case: &Case, share: f64| {
        let (mut it, _) = Bolted::tight(case, false);
        it.run(1.);
        let force = share * it.all.nuts[0].joint.rub[1] * it.all.tension(0);
        it.shake(force, 40)
    };
    let mut out = vec![];
    for (case, share, low, high) in [
        (METAL, 2.5, 0.995, 1.001),
        (RUBBER, 0.6, 0.98, 1.001),
        (RUBBER, 2.5, 0., 0.85),
    ] {
        let what = format!(
            "{}: nut, pull left after 40 pushes of {share} of its friction",
            case.name
        );
        let got = left(&case, share);
        out.push(Box::new(move |b: &mut Bench| {
            b.within(&what, "1", got, low..=high).must();
        }) as Box<dyn FnOnce(&mut Bench) + Send>);
    }
    out
}
/// Off again. The plate stays on the bolt as long as the nut does, and then falls.
fn taken_apart(case: &Case) -> Lines {
    let mut out = vec![];
    let (mut it, made) = Bolted::tight(case, false);
    it.run(1.);
    let mut most = 0f64;
    it.turn(0.02, 1e3, |all| {
        let now = -all.all.held_back(&all.nuts[0].bolt);
        most = most.max(now);
        most > 0. && now < 0.8 * most
    });
    let joint = it.all.nuts[0].joint;
    let law = joint.undoes().abs() * made.clamp;
    line(
        &mut out,
        case,
        "nut, torque that undoes it over that of the friction",
        "1",
        most / law,
        1.,
        0.05,
    );
    it.all.turn(0, Some((3. * TAU, 50.)));
    let mut astray = 0f64;
    let mut falls = vec![];
    for _ in 0..(20. / h()) as usize {
        it.all.step(h());
        if it.all.is_bare() {
            break;
        }
        let plate = &it.all.all.parts[it.all.plate];
        if it.all.nuts[0].gone {
            falls.push(first(&plate.twist()).y);
        } else {
            // The nut bears it, half a nut and half a plate away.
            let gap = it.all.nut(0).0.y - 0.5 * joint.height - plate.at.y - 0.5 * PLATE[2];
            astray = astray
                .max(gap.abs())
                .max(plate.at.x.hypot(plate.at.z) - 0.5 * (HOLE - 0.012));
        }
    }
    line(
        &mut out,
        case,
        "plate, farthest from its nut on the way down",
        "mm",
        1e3 * astray,
        0.,
        1.,
    );
    let speeds = [falls.first(), falls.last()].map(|v| v.copied().unwrap_or(f64::NAN));
    let pull = (speeds[1] - speeds[0]) / ((falls.len().max(2) - 1) as f64 * h());
    line(
        &mut out,
        case,
        "plate, falls once the nut is off",
        "m/s²",
        pull,
        9.81,
        0.3,
    );
    out
}
