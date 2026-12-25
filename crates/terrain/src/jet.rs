//! Water that a hull throws, from the columns it lies in into the air.
use crate::contact::Coupling;
use terrain_hydro::{Seam, Sheet, SplashDomain, Spray, WaterDomain, WATER_DENSITY};
use terrain_systems::{ground::Jet, math::*};

/// Random speed in the jet over its own. It comes smoothly out of the pressure
/// under a hull and is calmer than what a tyre throws, by assumption.
const UNREST: f64 = 0.04;
/// Water left in a column that a jet drinks from, m.
const KEEP: f64 = 0.02;
/// Water that deep only lends what is thrown. A boat throws a hundred litres a
/// second, a millimetre of its lake. Taking them out and putting them back
/// would keep a street of tiles awake behind it, m.
pub const LENDS: f64 = 2.5;

/// Water in the air that the deep still counts as its own.
#[derive(Clone, Copy, Debug, Default)]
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
    let luck = |k: u32| 2. * terrain_hydro::dice(jet.seed ^ k.wrapping_mul(0x9e37_79b9)) - 1.;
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
