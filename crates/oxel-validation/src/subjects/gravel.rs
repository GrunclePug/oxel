use crate::{
    Bench, Rig,
    plate::{self, GRAVEL},
    tick, ticks,
    wheel::{Wheel, bed},
};
use oxel_ground::TyreKind;

pub const RIGS: &[Rig] = &[
    Rig::new(
        "gravel/crushed-stone",
        "Strength Characterization of Open-Graded Aggregates 2015, FHWA-HRT-15-034, tables 6, 7, 8 and 14, https://ntlrepository.blob.core.windows.net/lib/61000/61500/61503/15034.pdf",
        crushed_stone,
    ),
    Rig::new(
        "gravel/arrester-bed",
        "Outcalt 2008, CDOT-2008-1, appendix B, with Wambold and others 1988 and the design manual of Washington State, https://rosap.ntl.bts.gov/view/dot/92960",
        arrester_bed,
    ),
    Rig::new(
        "gravel/stones-from-a-rolling-tyre",
        "Bless and others 1983, FOD Generation by Aircraft Tires, section VIII B, https://archive.org/details/DTIC_ADA133319",
        stones_from_a_rolling_tyre,
    ),
];

/// Nine sizes of crushed diabase and limestone, 0.8 to 22 mm. Density as scooped
/// and as vibrated, the slope of the heap that a lifted cylinder of 15 cm leaves,
/// and a shear box of 30 cm at 34 to 207 kPa. The range is that of the seven
/// sizes above 5 mm.
fn crushed_stone(bench: &mut Bench) {
    let [loose, dense] = [0., 1.].map(|c| plate::bed(GRAVEL, c, 0.));
    bench.within(
        "density as scooped",
        "kg/m³",
        loose.density(),
        1416. ..=1701.,
    );
    bench.within(
        "density as vibrated",
        "kg/m³",
        dense.density(),
        1663. ..=1988.,
    );
    bench
        .within(
            "slope of a heap",
            "°",
            loose.rest_slope().atan().to_degrees(),
            28. ..=30.8,
        )
        .gap("dry gravel rests at one slope of 38 degrees, whatever its stones");
    let normal = 100e3;
    bench
        .within(
            "angle of friction in the shear box",
            "°",
            (plate::shear(&loose, normal, 0.3) / normal)
                .atan()
                .to_degrees(),
            44.8..=56.4,
        )
        .gap("friction is set by tyres sliding on loose stones, not by the stones");
}

/// Roads that end in a deep bed of loose stones to stop trucks. The design table
/// gives a rolling resistance of 0.05 of the weight on loose crushed aggregate and
/// 0.10 on loose gravel that was not crushed. Trucks in beds of 0.9 m of rounded
/// river gravel, 6 to 38 mm, slowed down at 0.52 g on average. Both come from a
/// review. The runs themselves are not open.
fn arrester_bed(bench: &mut Bench) {
    const LOAD: f64 = 4046.;
    let ground = bed(0.9, [1., 0., 0., 0.], 0., 0.1);
    let mut rig = Wheel::new(ground, 5., TyreKind::AllTerrain, LOAD);
    rig.tow(0.5, 5.);
    let read = rig.tow(0.4, 5.);
    let resistance = -read.drawbar / LOAD;
    bench.within(
        "rolling resistance on loose gravel",
        "1",
        resistance,
        0.05..=0.1,
    );
    bench
        .near("resistance in an arrester bed", "1", resistance, 0.516, 0.1)
        .gap("deep loose gravel is as stiff as the top of a gravel road");
}

/// A small aircraft tyre, 13 inches across, rolls at 11 to 18 m/s over angular
/// and round stones of 6 to 25 mm, loose on concrete or on a tamped bed of crushed
/// stone. Two cameras followed more than a thousand of them. About 90 % left
/// slower than 2.5 m/s and none faster than half the speed of the tyre. Most
/// flew off sideways, within 40° of the axle, and their speed did not grow with
/// that of the tyre. Stones that rose less than 75 mm were not counted. Ours
/// rolls over deep loose gravel, so how many fly is only held to a wide range of
/// our own. Without that range a tyre that flings nothing at all went unnoticed.
fn stones_from_a_rolling_tyre(bench: &mut Bench) {
    /// Enough for a hundred stones, a tenth of which rise that high.
    const WAY_M: f64 = 200.;
    let counted = (2. * 9.81 * 0.075_f64).sqrt();
    let mut typical = vec![];
    for speed in [11., 18.] {
        let ground = bed(0.3, [1., 0., 0., 0.], 0.5, 0.02);
        let mut rig = Wheel::new(ground, WAY_M, TyreKind::Highway, 7000.);
        let mut seen = std::collections::BTreeSet::new();
        let mut stones: Vec<[f64; 3]> = vec![];
        for _ in 0..ticks(WAY_M / speed) {
            rig.tow(tick(), speed);
            for p in rig.world.particles() {
                let stone = !p.haze && !p.water && p.mineral_area[0] > 0.5;
                // As it left the tyre, before it fell for the rest of the step.
                let [x, y, z] = p.velocity;
                let left = [x, y + 9.81 * f64::from(p.age_s), z];
                if stone && seen.insert(p.id) && left[1] > counted {
                    stones.push(left);
                }
            }
        }
        bench
            .within(
                &format!("stones that rise 75 mm on each metre, tyre at {speed} m/s"),
                "1",
                stones.len() as f64 / WAY_M,
                0.02..=2.,
            )
            .must();
        let share = |pick: &dyn Fn(&[f64; 3]) -> bool| {
            stones.iter().filter(|v| pick(v)).count() as f64 / stones.len() as f64
        };
        let norm = |v: &[f64; 3]| v.iter().map(|v| v * v).sum::<f64>().sqrt();
        let mut speeds: Vec<_> = stones.iter().map(norm).collect();
        speeds.sort_by(f64::total_cmp);
        bench.within(
            &format!("share slower than 2.5 m/s, tyre at {speed} m/s"),
            "1",
            share(&|v| norm(v) < 2.5),
            0.8..=1.,
        );
        bench.within(
            &format!("fastest stone over the speed of the tyre, {speed} m/s"),
            "1",
            speeds.last().map_or(f64::NAN, |v| v / speed),
            0. ..=0.5,
        );
        bench.within(
            &format!("share within 40° of the axle, tyre at {speed} m/s"),
            "1",
            share(&|v| v[2].abs() < v[0].abs() * 40_f64.to_radians().tan()),
            0.5..=1.,
        );
        typical.push(speeds.get(speeds.len() / 2).copied().unwrap_or(f64::NAN));
    }
    // The paper says that it does not grow. A quarter is our own margin.
    bench.near(
        "middle speed at 18 m/s over that at 11 m/s",
        "1",
        typical[1] / typical[0],
        1.,
        0.25,
    );
}
