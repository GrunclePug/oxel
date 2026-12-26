use crate::{
    Bench, Rig,
    pace::{tick, ticks},
    plate,
    wheel::{DIAMETER, SECTION, WIDTH, Wheel, bed},
};
use oxel_ground::{Controls, Domain, Material, TestBed, TyreKind};
use oxel_vehicle::rigid::TYRE_STIFFNESS;
use rayon::prelude::*;

pub const RIGS: &[Rig] = &[
    Rig::new(
        "tyre/slip-on-sandy-loam",
        "Naranjo 2013, thesis, Virginia Tech, table A-1, https://hdl.handle.net/10919/51165",
        slip_on_sandy_loam,
    ),
    Rig::new(
        "tyre/pull-and-tow-on-dry-sand",
        "Turnage 1972, WES TR 3-666 report 8, plates 1 and 2, https://archive.org/details/DTIC_AD0751750",
        pull_and_tow_on_dry_sand,
    ),
    Rig::new(
        "tyre/truck-tyre-on-dry-sand",
        "Turnage and Green 1966, WES TR 3-666 report 4, tables 3 and 4, https://archive.org/details/DTIC_AD0632245",
        truck_tyre_on_dry_sand,
    ),
    Rig::new(
        "tyre/braked-to-a-stop-on-dry-sand",
        "Smith and Turnage 1975, AFWL-TR-74-315, table II, test 7, https://archive.org/details/DTIC_ADA014912",
        braked_on_dry_sand,
    ),
    Rig::new(
        "tyre/passes-on-dry-sand",
        "Turnage 1972, WES TR 3-666 report 8, tables 9 and 10, https://archive.org/details/DTIC_AD0751750",
        passes_on_dry_sand,
    ),
    Rig::new(
        "tyre/pull-and-tow-on-clay",
        "Turnage 1972, WES TR 3-666 report 8, plate 12 and table 8, https://archive.org/details/DTIC_AD0751750",
        pull_and_tow_on_clay,
    ),
    Rig::new(
        "tyre/ruts-of-an-eight-wheeler",
        "Affleck 2005, ERDC/CRREL TR-05-12, tables 2 and A1, https://archive.org/details/DTIC_ADA464712",
        ruts_of_an_eight_wheeler,
    ),
    Rig::new(
        "tyre/ruts-of-a-forwarder",
        "Eliasson 2005, Silva Fennica 39, 549, table 1, https://www.silvafennica.fi/pdf/366",
        ruts_of_a_forwarder,
    ),
    Rig::new(
        "tyre/pickup-up-a-slope-of-sand",
        "WES MP 4-535, 1962, figure 6, https://archive.org/details/DTIC_AD0744214",
        pickup_up_a_slope,
    ),
];

/// Seconds over four cells of the ground at 1 m/s. What the wheel does changes from
/// cell to cell, so a mean covers whole ones.
const OVER: f64 = 4. * oxel_ground::CELL;

/// A pickup tyre, 0.806 m across and 0.235 m wide, at 200 kPa under 5 kN. The
/// bin held 18 to 20 cm of loamy sand over steel, tilled, levelled and rolled
/// once: 1490 to 1590 kg/m³ dry, 2.6 % of water by weight, a cone index that
/// grows by 4.4 kPa per mm, 17° and 9.7 kPa in an undrained triaxial test. The
/// carriage moved at 7.5 cm/s, ours at 1 m/s. Three runs, four at small slip.
///
/// Our tyre is larger. It gets the load that gives it the same sand number,
/// G (b d)^1.5 / W (see the next rig), and its sinkage is compared as a share of
/// its diameter.
fn slip_on_sandy_loam(bench: &mut Bench) {
    const THEIRS: [f64; 2] = [0.235, 0.806];
    let load = 5000. * (WIDTH * DIAMETER / (THEIRS[0] * THEIRS[1])).powf(1.5);
    // Slip, pull over load in three runs, sinkage in inches.
    let table: [(f64, [f64; 3], &[f64]); 4] = [
        (
            0.1,
            [0.2475, 0.2489, 0.2482],
            &[1.7848, 2.2307, 2.0767, 2.0289],
        ),
        (0.2, [0.2375, 0.2378, 0.2597], &[2.3793, 2.6964, 2.5723]),
        (0.4, [0.2340, 0.2493, 0.2467], &[3.4237, 3.1134, 3.4599]),
        (0.75, [0.2630, 0.2631, 0.2668], &[5.1496, 5.3709, 4.9860]),
    ];
    let ground = || bed(0.19, [0., 0., 1., 0.], 0.5, 0.095);
    let (mut pulls, mut depths) = (vec![], vec![]);
    for (slip, pulled, sunk) in table {
        let mut rig = Wheel::new(ground(), 1.4, TyreKind::AllTerrain, load);
        let (axle, tread) = (1., 1. / (1. - slip));
        rig.drive(0.8, axle, tread);
        let read = rig.drive(OVER, axle, tread);
        let (pull, depth) = (read.drawbar / load, read.sinkage / DIAMETER);
        pulls.push([slip, pull]);
        depths.push([slip, depth]);
        // The spread between runs is 0.02 at one slip and 0.03 between beds.
        bench
            .near(
                &format!("pull over load, slip {slip}"),
                "1",
                pull,
                mean(&pulled),
                0.03,
            )
            .fitted()
            .gap("all dirt has a friction of 29 degrees, this loam had 17");
        let measured = mean(sunk) * 0.0254 / THEIRS[1];
        bench
            .near(
                &format!("sinkage over diameter, slip {slip}"),
                "1",
                depth,
                measured,
                0.2 * measured,
            )
            .gap("dirt is as firm tilled as trodden, so the wheel hardly sinks");
    }
    bench.curve("pull", ["slip", "pull over load"], pulls);
    bench.curve("sinkage", ["slip", "sinkage over diameter"], depths);
}

/// Some 300 runs with ten tyres of 0.4 to 1.05 m under 0.4 to 20 kN in bins of
/// air-dry Yuma sand. They fall on one curve against the sand number
/// a = G (b d)^1.5 / W · δ/h, where G is how fast the cone index grows with
/// depth, b the width of the tyre, d its diameter and δ/h its deflection over
/// the height of its sidewall. Sinkage and torque are read off plate 1.
///
/// A bed as dense as our loose sand, 1590 kg/m³, has a relative density of 76 %
/// between their 1394 and 1666, and there G is 8 psi/in, from 6.5 to 10
/// (figure 7). Since the deflection of our tyre grows with the load, a stays 7.7
/// under any load, from 6.2 to 9.7.
fn pull_and_tow_on_dry_sand(bench: &mut Bench) {
    const PSI_PER_INCH: f64 = 6894.76 / 0.0254;
    let number = |gradient: f64| {
        gradient * PSI_PER_INCH * (WIDTH * DIAMETER).powf(1.5) / (TYRE_STIFFNESS * SECTION)
    };
    let [low, high] = [6.5, 10.].map(number);
    let pull = |a: f64| 0.53 - 4.5 / (a + 3.7);
    let tow = |a: f64| 0.015 + 0.83 / (a - 2.);
    for load in [7000., 14000.] {
        let ground = || bed(0.6, [0., 1., 0., 0.], 0., 0.01);
        let kn = load / 1000.;
        let mut rig = Wheel::new(ground(), 1.4, TyreKind::Highway, load);
        rig.tow(0.8, 1.);
        let read = rig.tow(OVER, 1.);
        bench
            .within(
                &format!("towed, resistance over load, {kn} kN"),
                "1",
                -read.drawbar / load,
                // The points lie within 0.03 of the curve.
                tow(high) - 0.03..=tow(low) + 0.03,
            )
            .fitted();
        let mut rig = Wheel::new(ground(), 1.4, TyreKind::Highway, load);
        rig.drive(0.8, 1., 1.25);
        let read = rig.drive(OVER, 1., 1.25);
        let arm = 0.5 * DIAMETER - load / TYRE_STIFFNESS;
        for (what, got, range, gap) in [
            (
                "pull over load",
                read.drawbar / load,
                pull(low) - 0.05..=pull(high) + 0.05,
                None,
            ),
            (
                "torque over load and radius",
                read.torque / (load * arm),
                0.33..=0.45,
                Some("a guess for road tyres takes 12 % off, and sand is too soft"),
            ),
            (
                "sinkage over diameter",
                read.sinkage / DIAMETER,
                0.05..=0.13,
                (load < 1e4).then_some("cells of 70 mm let the light tyre sink 1 mm too little"),
            ),
        ] {
            let what = format!("{what}, slip 0.2, {kn} kN");
            bench.within(&what, "1", got, range).fitted().gap = gap;
        }
    }
}

const SOFT_SAND: &str = "all dry sand is as soft as the loosest, whatever its density";

/// The rows of one large tyre, 11.00-20, 1.05 m across and 0.29 m wide, that lie
/// closest to ours: soft tyre, deflection 35 % of the sidewall, a cone index of
/// 240 kPa in the upper 15 cm, which is sand of 1590 kg/m³ (plate 37).
fn truck_tyre_on_dry_sand(bench: &mut Bench) {
    let ground = || bed(0.6, [0., 1., 0., 0.], 0., 0.01);
    // Tests 39A and 52A, at 38 and 36 psi, and 12A towed, at 36 psi.
    for (load, pull, sinkage, towed) in [
        (13500., 0.299, 0.050, Some((0.118, 0.050))),
        (19800., 0.169, 0.103, None),
    ] {
        let kn = load / 1000.;
        let mut rig = Wheel::new(ground(), 1.4, TyreKind::Highway, load);
        rig.drive(0.8, 1., 1.25);
        let read = rig.drive(OVER, 1., 1.25);
        // Neighbours in the table differ by as much.
        bench
            .near(
                &format!("pull over load, slip 0.2, {kn} kN"),
                "1",
                read.drawbar / load,
                pull,
                0.05,
            )
            .gap(SOFT_SAND);
        bench
            .near(
                &format!("sinkage over diameter, slip 0.2, {kn} kN"),
                "1",
                read.sinkage / DIAMETER,
                sinkage,
                0.2 * sinkage,
            )
            .gap = (load < 19e3).then_some(SOFT_SAND);
        let Some((resistance, sinkage)) = towed else {
            continue;
        };
        let mut rig = Wheel::new(ground(), 1.4, TyreKind::Highway, load);
        rig.tow(0.8, 1.);
        let read = rig.tow(OVER, 1.);
        bench
            .near(
                &format!("towed, resistance over load, {kn} kN"),
                "1",
                -read.drawbar / load,
                resistance,
                0.03,
            )
            .gap(SOFT_SAND);
        bench
            .near(
                &format!("towed, sinkage over diameter, {kn} kN"),
                "1",
                read.sinkage / DIAMETER,
                sinkage,
                0.2 * sinkage,
            )
            .gap(SOFT_SAND);
    }
}

/// A tyre of 0.72 by 0.21 m under 3.3 kN is pulled at 1.5 m/s while a brake slows
/// it from rolling to a full stop. It bulldozes and digs itself in. The bed had
/// 3.4 MPa/m, which is sand of some 1610 kg/m³. Ours gets the load that gives it
/// the same G (b d)^1.5 / W.
fn braked_on_dry_sand(bench: &mut Bench) {
    const THEIRS: [f64; 2] = [0.21, 0.719];
    let load = 3300. * (WIDTH * DIAMETER / (THEIRS[0] * THEIRS[1])).powf(1.5);
    let (mut drags, mut depths) = (vec![], vec![]);
    for (skid, drag, depth) in [
        (0.2, 0.344, 0.0064),
        (0.45, 0.654, 0.029),
        (0.71, 0.877, 0.0763),
        (0.94, 1.043, 0.1173),
    ] {
        let ground = bed(0.6, [0., 1., 0., 0.], 0.2, 0.01);
        let mut rig = Wheel::new(ground, 2., TyreKind::Highway, load);
        let (axle, tread) = (1.5, 1.5 * (1. - skid));
        rig.drive(0.8, axle, tread);
        let read = rig.drive(OVER, axle, tread);
        let got = [-read.drawbar / load, read.sinkage / DIAMETER];
        drags.push([skid, got[0]]);
        depths.push([skid, got[1]]);
        bench
            .near(
                &format!("drag over load, skid {skid}"),
                "1",
                got[0],
                drag,
                0.1,
            )
            .gap = (skid < 0.25)
            .then_some("the wheel lies too deep at little skid and ploughs sand ahead");
        // Another run at 0.78 sank a tenth more than this one.
        bench
            .near(
                &format!("sinkage over diameter, skid {skid}"),
                "1",
                got[1],
                depth,
                0.005 + 0.1 * depth,
            )
            .gap = match skid {
            ..0.5 => Some(SOFT_SAND),
            0.9.. => Some("digging follows the speed of the tread, and a locked one hardly turns"),
            _ => None,
        };
    }
    bench.curve("drag", ["skid", "drag over load"], drags);
    bench.curve("sinkage", ["skid", "sinkage over diameter"], depths);
}

/// The same wheel three times over one track. The three rows of table 9 around
/// our sand number, 6.4, 8 and 11.4, lost 0.024, 0.042 and 0.1 of the load in pull
/// from the first pass to the second, and 0.008, 0.03 and 0.092 to the third.
/// Towed, passes two and three took 0.75 and 0.74 of the first, in looser sand
/// 0.86 and 0.77 down to 0.60 and 0.42.
fn passes_on_dry_sand(bench: &mut Bench) {
    const LOAD: f64 = 14000.;
    let bin = || {
        let ground = bed(0.6, [0., 1., 0., 0.], 0., 0.01);
        Wheel::new(ground, 1.4, TyreKind::Highway, LOAD)
    };
    // To and fro over the same metre and a half, read in the middle of it. At the
    // ends the wheel climbs out of the hole in which it turned round.
    const ASIDE: f64 = 0.4;
    let mut rig = bin();
    let pulls = [1., -1., 1.].map(|way| {
        rig.drive(ASIDE, way, 1.25 * way);
        let read = rig.drive(OVER, way, 1.25 * way);
        rig.drive(ASIDE, way, 1.25 * way);
        way * read.drawbar / LOAD
    });
    let mut rig = bin();
    let tows = [1., -1., 1.].map(|way| {
        rig.tow(ASIDE, way);
        let read = rig.tow(OVER, way);
        rig.tow(ASIDE, way);
        -way * read.drawbar
    });
    const FRESH: &str = "in its own rut a wheel keeps the grip of fresh sand";
    for (what, got, range, gap) in [
        (
            "pull over load lost by pass 2",
            pulls[0] - pulls[1],
            0.024..=0.1,
            Some(FRESH),
        ),
        (
            "pull over load lost by pass 3",
            pulls[0] - pulls[2],
            0.008..=0.092,
            Some(FRESH),
        ),
        (
            "towed, force of pass 2 over pass 1",
            tows[1] / tows[0],
            0.6..=0.86,
            Some("cells of 70 mm let the second pass roll a hair too easily"),
        ),
        (
            "towed, force of pass 3 over pass 1",
            tows[2] / tows[0],
            0.42..=0.78,
            None,
        ),
    ] {
        bench.within(what, "1", got, range).gap = gap;
    }
}

/// Bins of fat clay with full pores and tyres under 0.2 to 20 kN. The runs fall on
/// one curve against the clay number B = C b d / W · (δ/h)^0.5 /
/// (1 + b/2d), where C is the cone index of the upper 15 cm. Ours is read from
/// the engine's own plate law, as in the rig of the cone: near 250 kPa for the
/// clay of 38 % water, inside their 55 to 390. The points lie within 0.1 of
/// the curve of the pull and 0.02 of that of the towed force. The sinkage is
/// that of table 8 at the same numbers.
fn pull_and_tow_on_clay(bench: &mut Bench) {
    let clay = plate::bed(plate::MUD, 0., 0.44);
    let index = (0..15)
        .map(|i| plate::pressure(&clay, 0.02, 0.005 + 0.01 * f64::from(i)))
        .sum::<f64>()
        / 15.;
    let ground = || bed(0.6, [0., 0., 0., 1.], 0., 0.44);
    for (load, sinkage) in [(5000., 0.02..=0.035), (12000., 0.055..=0.12)] {
        let kn = load / 1000.;
        let squash = load / TYRE_STIFFNESS / SECTION;
        let number =
            index * WIDTH * DIAMETER / load * squash.sqrt() / (1. + 0.5 * WIDTH / DIAMETER);
        let mut rig = Wheel::new(ground(), 1.4, TyreKind::Highway, load);
        rig.drive(0.8, 1., 1.25);
        let read = rig.drive(OVER, 1., 1.25);
        bench.near(
            &format!("pull over load, slip 0.2, {kn} kN, clay number {number:.1}"),
            "1",
            read.drawbar / load,
            1.51 - 12.37 / (number + 5.94),
            0.1,
        );
        bench
            .within(
                &format!("sinkage over diameter, slip 0.2, {kn} kN"),
                "1",
                read.sinkage / DIAMETER,
                sinkage,
            )
            .gap("moisture 0.44 runs drained Bangkok clay instead of saturated fat clay and clamps 20 mm cone to 50 mm plate");
        let mut rig = Wheel::new(ground(), 1.4, TyreKind::Highway, load);
        rig.tow(0.8, 1.);
        let read = rig.tow(OVER, 1.);
        bench
            .near(
                &format!("towed, resistance over load, {kn} kN"),
                "1",
                -read.drawbar / load,
                0.01 + 0.2 / (number - 1.5),
                0.02,
            )
            .gap("moisture 0.44 runs drained Bangkok clay instead of saturated fat clay, halving rolling drag");
    }
}

/// How deep the rut in the middle of the bin is, over the diameter of the wheel.
fn rut(rig: &Wheel) -> f64 {
    let across = rig.across(0.4, 0.1);
    -mean(&across.iter().map(|p| p[1]).collect::<Vec<_>>()) / DIAMETER
}

/// An army truck of 17.7 t on eight tyres, 1.13 m across and 0.31 m wide under
/// 22 kN each, went straight over thawed silty sand, 14 to 45 cm deep on frozen
/// ground, with 34 to 50 % of water. Ruts at four or five places: 4.0 to 5.5 cm
/// after one pass of the truck, 6 to 11 after four, 4.5 to 18 after eight. The
/// means are 4.4, 9.3 and 13. Our wheel has the same load over width times
/// diameter.
fn ruts_of_an_eight_wheeler(bench: &mut Bench) {
    const THEIRS: [f64; 2] = [0.31, 1.13];
    let load = 21800. * WIDTH * DIAMETER / (THEIRS[0] * THEIRS[1]);
    let ground = bed(0.3, [0., 0.7, 0.3, 0.], 0.3, 0.9);
    let mut rig = Wheel::new(ground, 0.8, TyreKind::OffRoad, load);
    let mut ruts = vec![];
    for wheel in 1..=32 {
        rig.roll(0.8 * f64::from(wheel % 2), 3.);
        if wheel % 4 == 0 {
            ruts.push([f64::from(wheel / 4), rut(&rig)]);
        }
    }
    let after = |trucks: usize| ruts[trucks - 1][1];
    const FLOODED: &str = "flooded sand takes the plate values of a clay, whatever its density";
    bench
        .within("rut over diameter, 1 truck", "1", after(1), 0.035..=0.049)
        .gap(FLOODED);
    bench
        .within("rut over diameter, 4 trucks", "1", after(4), 0.053..=0.097)
        .gap(FLOODED);
    bench
        .within("rut over diameter, 8 trucks", "1", after(8), 0.04..=0.159)
        .gap(FLOODED);
    // The means of the places. A place alone lies within a factor of two of it.
    bench
        .within(
            "rut of 8 trucks over that of 1",
            "1",
            after(8) / after(1),
            2. ..=4.,
        )
        .fitted()
        // Cells of 0.14 m gave 2.04, those of 70 mm give 1.99.
        .gap("soaked moisture 0.9 triggers rubble backfill across reversing passes after four trucks");
    bench.curve("rut", ["trucks", "rut over diameter"], ruts);
    bench.curve("section", ["across m", "height m"], rig.across(0.4, 0.9));
}

/// A harvester of 19.7 t on six tyres and then a loaded forwarder of 37.8 t on
/// eight, 0.75 m wide and by their size 1.45 m across, with 30 kN on each front
/// tyre and 63 kN on each rear one. Moist sandy silty till of 985 kPa cone index.
/// The rut was 3.2 to 3.3 cm after the harvester, 4.5 to 5.2 after one forwarder
/// and 6.0 to 9.2 after four, at three tyre pressures that made no significant
/// difference. No scatter is given besides.
fn ruts_of_a_forwarder(bench: &mut Bench) {
    const THEIRS: [f64; 2] = [0.75, 1.45];
    let scale = WIDTH * DIAMETER / (THEIRS[0] * THEIRS[1]);
    let ground = bed(0.6, [0., 0.6, 0.4, 0.], 0.3, 0.4);
    let mut rig = Wheel::new(ground, 0.8, TyreKind::OffRoad, 32200. * scale);
    let mut end = 0.;
    let mut pass = |rig: &mut Wheel, load: f64| {
        rig.load = load * scale;
        end = 0.8 - end;
        rig.roll(end, 3.);
    };
    for _ in 0..3 {
        pass(&mut rig, 32200.);
    }
    let harvester = rut(&rig);
    let mut ruts = vec![[0., harvester]];
    for forwarder in 1..=4 {
        for load in [29600., 29600., 63000., 63000.] {
            pass(&mut rig, load);
        }
        ruts.push([f64::from(forwarder), rut(&rig)]);
    }
    const FIRM: &str = "soil has one stiffness for every density, this till was firm";
    for (what, got, range, gap) in [
        (
            "rut over diameter, harvester",
            harvester,
            0.022..=0.023,
            Some(FIRM),
        ),
        (
            "rut over diameter, and 1 forwarder",
            ruts[1][1],
            0.031..=0.036,
            Some(FIRM),
        ),
        (
            "rut over diameter, and 4 forwarders",
            ruts[4][1],
            0.041..=0.064,
            Some(FIRM),
        ),
        (
            "rut of 4 forwarders over that of 1",
            ruts[4][1] / ruts[1][1],
            1.33..=1.96,
            Some("ruts grow by 32 % from one forwarder to four, measured are 33 % and more"),
        ),
    ] {
        bench.within(what, "1", got, range).gap = gap;
    }
    bench.curve("rut", ["forwarders", "rut over diameter"], ruts);
}

fn mean(all: &[f64]) -> f64 {
    all.iter().sum::<f64>() / all.len() as f64
}

/// Trucks with all wheels driven went up beaches and dunes in low gear until they
/// stuck. How steep they get follows from C l³ / W, where C is how fast the cone index
/// grows with depth, l the length of the print of a tyre on a road and W its load. For
/// ours on sand of 1590 kg/m³ that is 9.2, from 7.4 to 11.5 with C as in
/// `pull_and_tow_on_dry_sand`, and there the two 4x4 of figure 6 climb 3 to 10 %. A
/// slope takes what the wheels pull, and one alone in a bin pulls up to 0.19 of its load
/// in such sand, so the range ends there. Ours starts from rest with the pedal down.
fn pickup_up_a_slope(bench: &mut Bench) {
    let climbs = |percent: f64| {
        let mut world = Domain::on_test_bed(TestBed {
            material: Material::Sand,
            depth: 0.6,
            moisture: 0.03,
            grade: percent / 100.,
            step_z: f64::INFINITY,
            ..TestBed::default()
        });
        let drive = |world: &mut Domain, seconds: f64, throttle: f64| {
            let controls = Controls {
                throttle,
                brake: throttle == 0.,
                low_gear: true,
                diff_lock: true,
                four_wheel_drive: true,
                tyre: TyreKind::AllTerrain,
                ..Controls::default()
            };
            (0..ticks(seconds)).for_each(|_| world.step(tick(), controls));
        };
        drive(&mut world, 0.5, 0.);
        drive(&mut world, 3., 1.);
        let start = world.pose().position;
        drive(&mut world, 1., 1.);
        // One that has dug itself in still creeps by a few centimetres.
        world.pose().position.relative_to(start)[2] > 0.5
    };
    const SLOPES: [f64; 4] = [5., 10., 15., 20.];
    let up: Vec<_> = SLOPES.into_par_iter().map(climbs).collect();
    let steepest = SLOPES.iter().zip(up).take_while(|(_, up)| *up).last();
    bench
        .within(
            "steepest of 5, 10, 15 and 20 % that it climbs",
            "%",
            steepest.map_or(0., |(slope, _)| *slope),
            3. ..=19.,
        )
        .gap("rear wheels gain pull in the ruts of the front ones, real ones lose");
}
