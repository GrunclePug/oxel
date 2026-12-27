//! Water that a hull throws, from the columns it lies in into the air.
use crate::contact::Coupling;
use oxel_hydro::{Seam, Sheet, SplashDomain, Spray, VISCOSITY, WATER_DENSITY, WaterDomain};
use oxel_systems::{ground::Jet, math::*};

/// Random speed in the jet over its own. It comes smoothly out of the pressure
/// under a hull and is calmer than what a tyre throws, by assumption.
const UNREST: f64 = 0.04;
/// Thickness of the layer that friction holds back on a smooth surface, over the root of
/// viscosity times the way along it over the speed (Blasius 1908).
const HOLDS: f64 = 1.72;
/// Water left in a column that a jet drinks from, m.
const KEEP: f64 = 0.02;
/// Water that deep only lends what is thrown. A boat throws a hundred litres a
/// second, a millimetre of its lake. Taking them out and putting them back
/// would keep a street of tiles awake behind it, m.
pub const LENDS: f64 = 2.5;

/// Water in the air that the deep still counts as its own.
#[derive(Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Loan {
    /// All of it, m³.
    pub out: f64,
    /// The part that came down elsewhere. The deep loses it for good at the
    /// next throw.
    pub owed: f64,
}

/// Takes the water of a jet out of its strip and sends it flying. Returns the
/// momentum it gained, N s. What the deep lends keeps its momentum in the
/// books of the deep as well, so that is none.
pub fn peel(bed: &mut Coupling, jet: &Jet) -> Vec3 {
    let jet = &Jet {
        volume: jet.volume * leaves(jet),
        ..*jet
    };
    if jet.volume <= 0. {
        return [0.; 3];
    }
    const SPOTS: [(f64, f64); 6] = [
        (-0.33, -0.25),
        (0., -0.25),
        (0.33, -0.25),
        (-0.33, 0.25),
        (0., 0.25),
        (0.33, 0.25),
    ];
    let each = jet.volume / SPOTS.len() as f64;
    let mut water = Spray::default();
    let mut brought = [0.; 3];
    let under = bed.origin.translated(jet.from);
    let lends = bed
        .map
        .index(under.cell)
        .is_some_and(|(t, i)| bed.map.patches[t].data[i].env.water.depth >= LENDS);
    if lends && jet.volume > 1e-7 {
        water.volume = jet.volume;
        bed.debris.loan.out += jet.volume;
    }
    for (a, b) in SPOTS {
        let at = add(jet.from, add(scale(jet.across, a), scale(jet.edge, b)));
        if lends {
            // A few buckets at a time, so that hardly any tile wakes for them.
            let loan = bed.debris.loan;
            if loan.owed > 0.05 {
                let Some((c, area)) = bed.water_cell(at[0], at[2]) else {
                    continue;
                };
                let paid = c.lift(area, loan.owed.min(0.05 * area)).volume;
                bed.debris.loan = Loan {
                    out: loan.out - paid,
                    owed: loan.owed - paid,
                };
            }
            continue;
        }
        let Some((c, area)) = bed.water_cell(at[0], at[2]) else {
            continue;
        };
        let some = c.lift(area, each.min((c.water.depth - KEEP).max(0.) * area));
        water.volume += some.volume;
        brought = add(brought, scale(some.velocity, some.volume));
        water
            .cargo
            .iter_mut()
            .zip(some.cargo)
            .for_each(|(sum, more)| *sum += more);
    }
    if water.volume <= 1e-7 {
        // Too little to see, and it falls back at once.
        if water.volume > 0. {
            water.position = jet.at;
            water.velocity = scale(brought, 1. / water.volume);
            water.diameter = 1e-3;
            bed.eject(water);
        }
        return [0.; 3];
    }
    let away = add(jet.velocity, scale(jet.edge_velocity, -1.));
    let unrest = UNREST * norm(jet.velocity);
    let luck = |k: u32| 2. * oxel_hydro::dice(jet.seed ^ k.wrapping_mul(0x9e37_79b9)) - 1.;
    let shake = [luck(1), luck(2), luck(3)].map(|v| v * unrest);
    // What left in this step reaches from the edge outwards.
    water.position = add(jet.at, scale(away, 0.5 * jet.dt));
    water.velocity = add(jet.velocity, shake);
    water.spray_strip = jet.edge;
    water.spray_arc = scale(away, jet.dt);
    water.scatter_m = 0.5 * jet.thick;
    let mut sheet = Sheet::fresh(
        jet.change,
        unrest,
        jet.thick,
        norm(jet.edge),
        (0.4 * luck(4)).exp(),
    );
    // The arc points to what left before.
    let place = (u32::MAX / 2).saturating_sub(jet.step);
    let along = (f64::from(jet.station) * norm(jet.edge)) as f32;
    // As if all patches were equally long, so that each begins where the last ends.
    let down = 0.13 * (place & 0xfff) as f32;
    sheet.seam = Seam {
        edge: jet.lip,
        row: jet.station,
        place,
        weave: [[along, down], [along, down + 0.13]],
    };
    sheet.fill(&mut water, jet.seed);
    if lends {
        bed.debris.lend(bed.origin, water, sheet);
        return [0.; 3];
    }
    bed.launch(water, sheet);
    scale(
        add(scale(water.velocity, water.volume), scale(brought, -1.)),
        WATER_DENSITY,
    )
}

/// Share of a jet that leaves its edge. On its way there along the body friction holds a
/// layer of it back. A hull that only bobs drives a film up its bottom that is thinner than
/// that, which runs down again.
fn leaves(jet: &Jet) -> f64 {
    let fast = norm(add(jet.velocity, scale(jet.edge_velocity, -1.)));
    let area = norm(jet.edge) * fast * jet.dt;
    if area <= 0. {
        return 0.;
    }
    let held = HOLDS * (VISCOSITY * 0.5 * norm(jet.across) / fast).sqrt();
    (1. - held * area / jet.volume.max(1e-12)).max(0.)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The jet of a bottom 0.7 m wide that rises by 0.3 and comes down this fast, as
    /// `oxel-boat` has it: Wagner's speed and thickness, and less of it where waves can run
    /// away.
    fn slam(falls: f64) -> Jet {
        let (wide, rise, deep) = (0.7, 0.3, 0.4);
        let run = 0.5 * std::f64::consts::PI * falls / rise;
        let part = falls * falls / (falls * falls + 0.1 * 9.81 * deep);
        let thick = std::f64::consts::PI * wide * (falls / run).powi(2) / 8.;
        let (long, dt) = (0.4, 1. / 60.);
        Jet {
            edge: [0., 0., long],
            velocity: [2. * run, 0., 0.],
            across: [2. * wide, 0., 0.],
            volume: part * thick * run * long * dt,
            thick,
            dt,
            ..Jet::default()
        }
    }

    #[test]
    fn a_hull_that_bobs_throws_nothing_and_one_that_slams_does() {
        for falls in [0.05, 0.1, 0.2] {
            assert_eq!(leaves(&slam(falls)), 0., "{falls} m/s");
        }
        assert!(leaves(&slam(0.8)) > 0.7);
        assert!(leaves(&slam(3.)) > leaves(&slam(0.8)));
    }

    #[test]
    fn what_leaves_does_not_depend_on_the_step() {
        let one = slam(0.6);
        let long = Jet {
            dt: 4. * one.dt,
            volume: 4. * one.volume,
            ..one
        };
        assert!((leaves(&one) - leaves(&long)).abs() < 1e-12);
    }
}
