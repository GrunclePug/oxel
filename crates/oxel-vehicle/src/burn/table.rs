//! What a running game reads: one propellant or one pair, solved over mixture,
//! pressure and area when the game starts.
use crate::burn::gas::*;

const PRESSURES: usize = 8;
pub(crate) const AREAS: usize = 11;
/// A mixture counts as `f / (1 + f)`, where f is fuel over the fuel that all the
/// oxidizer can burn. One half is a complete burn. Outside these it goes out.
pub const LEAN: f64 = 0.16;
pub const RICH: f64 = 0.88;
const MIXES: usize = 33;
/// Chamber pressures in Pa, and area ratios.
const LOW: f64 = 0.2e5;
const HIGH: f64 = 400e5;
const SMALL: f64 = 2.;
const LARGE: f64 = 300.;
/// The gases a table knows the share of. The rest is nitrogen, argon and traces.
pub const GASES: [&str; 6] = ["H2O", "CO2", "CO", "H2", "OH", "O2"];

/// The gas in a chamber.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Chamber {
    /// Characteristic speed of a perfect chamber in m/s: pressure times throat over flow.
    pub cstar: f64,
    pub t: f64,
    /// kg/kmol
    pub mass: f64,
    /// Ratio of specific heats along the expansion.
    pub gamma: f64,
    /// Share of each of the [`GASES`] by number.
    pub shares: [f64; 6],
}
const CHAMBER: usize = 10;
impl Chamber {
    fn from(v: [f64; CHAMBER]) -> Self {
        let [cstar, t, mass, gamma, shares @ ..] = v;
        Self {
            cstar,
            t,
            mass,
            gamma,
            shares: shares.map(|s| s.max(0.)),
        }
    }
    /// J/(kg K)
    pub fn r(&self) -> f64 {
        R / self.mass
    }
}

/// The gas at one section of a nozzle.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Exit {
    pub speed: f64,
    /// ln of chamber pressure over pressure here.
    pub fall: f64,
    pub t: f64,
    pub mach: f64,
}
#[derive(Debug)]
pub struct Table {
    fuel: Propellant,
    oxidizer: Option<Propellant>,
    /// Oxidizer over fuel by mass where nothing is left of either.
    pub complete: f64,
    mixes: usize,
    chamber: Vec<[f32; CHAMBER]>,
    exit: Vec<[f32; 4]>,
}

/// The first of four nodes around a place on an even axis, and their cubic weights.
fn weights(x: f64, n: usize) -> (usize, [f64; 4]) {
    let x = x.clamp(0., (n - 1) as f64);
    let i = (x as usize).min(n - 2);
    let f = x - i as f64;
    // At the ends the cubic leans on the three points it has.
    if i == 0 {
        return (
            0,
            [
                (1. - f) * (2. - f) / 2.,
                f * (2. - f),
                f * (f - 1.) / 2.,
                0.,
            ],
        );
    }
    if i == n - 2 {
        let f = 1. - f;
        return (
            n - 4,
            [
                0.,
                f * (f - 1.) / 2.,
                f * (2. - f),
                (1. - f) * (2. - f) / 2.,
            ],
        );
    }
    let (a, b) = (f * f, f * f * f);
    let four = [
        2. * a - b - f,
        3. * b - 5. * a + 2.,
        4. * a - 3. * b + f,
        b - a,
    ];
    (i - 1, four.map(|w| w / 2.))
}

impl Table {
    /// A pair that meets in the chamber.
    pub fn pair(gas: &Gas, fuel: Propellant, oxidizer: Propellant) -> Self {
        let need = |p: &Propellant| (2. * p.atoms[0] + p.atoms[1] / 2. - p.atoms[2]) / p.mass;
        Self::build(
            gas,
            fuel,
            Some(oxidizer),
            -need(&fuel) / need(&oxidizer),
            MIXES,
        )
    }
    /// One that burns or decays by itself, such as a solid or hydrazine.
    pub fn single(gas: &Gas, propellant: Propellant) -> Self {
        Self::build(gas, propellant, None, 0., 1)
    }
    fn build(
        gas: &Gas,
        fuel: Propellant,
        oxidizer: Option<Propellant>,
        complete: f64,
        mixes: usize,
    ) -> Self {
        let mut t = Self {
            fuel,
            oxidizer,
            complete,
            mixes,
            chamber: vec![],
            exit: vec![],
        };
        let areas: Vec<f64> = (0..AREAS).map(|i| Self::node(i as f64)).collect();
        let row = |i: usize| {
            let x = LEAN + (RICH - LEAN) * i as f64 / (MIXES - 1) as f64;
            let mix = t.mix(complete * (1. - x) / x);
            let (mut near, mut chamber, mut exit) = (None, vec![], vec![]);
            for j in 0..PRESSURES {
                let pc = LOW * (HIGH / LOW).powf(j as f64 / (PRESSURES - 1) as f64);
                let r = rocket(gas, &mix, pc, &areas, near.as_ref());
                let [a, b, c, d, e, f] = GASES.map(|name| gas.share(&r.chamber, name));
                let (t, mass) = (r.chamber.t, r.chamber.mass());
                chamber.push([r.cstar, t, mass, r.gamma, a, b, c, d, e, f].map(|v| v as f32));
                let line = r
                    .points
                    .iter()
                    .map(|q| [q.speed, (pc / q.p).ln(), q.t, q.mach]);
                exit.extend(line.map(|q| q.map(|v| v as f32)));
                near = Some(r.chamber);
            }
            (chamber, exit)
        };
        // Rows do not depend on each other, so four threads share them.
        let rows: Vec<_> = std::thread::scope(|s| {
            let each = mixes.div_ceil(4);
            let work: Vec<_> = (0..mixes)
                .step_by(each)
                .map(|from| {
                    let row = &row;
                    s.spawn(move || (from..mixes.min(from + each)).map(row).collect::<Vec<_>>())
                })
                .collect();
            work.into_iter()
                .flat_map(|w| w.join().expect("a row of a table"))
                .collect()
        });
        for (chamber, exit) in rows {
            t.chamber.extend(chamber);
            t.exit.extend(exit);
        }
        t
    }
    /// What goes in at a ratio of oxidizer to fuel by mass.
    pub fn mix(&self, ratio: f64) -> Mix {
        match self.oxidizer {
            Some(oxidizer) => mix(&[(self.fuel, 1.), (oxidizer, ratio)]),
            None => mix(&[(self.fuel, 1.)]),
        }
    }
    pub fn bytes(&self) -> usize {
        size_of_val(&self.chamber[..]) + size_of_val(&self.exit[..])
    }
    /// The place on the axis of mixtures, for flows of oxidizer and fuel.
    pub fn place(&self, oxidizer: f64, fuel: f64) -> f64 {
        if self.oxidizer.is_none() {
            return 0.5;
        }
        let f = fuel * self.complete;
        if f + oxidizer > 0. {
            f / (f + oxidizer)
        } else {
            0.
        }
    }
    pub fn burns(x: f64) -> bool {
        (LEAN..=RICH).contains(&x)
    }
    fn grid(&self, x: f64, pc: f64) -> [(usize, [f64; 4]); 2] {
        let pressure = (pc.max(1.) / LOW).ln() / (HIGH / LOW).ln() * (PRESSURES - 1) as f64;
        let mixture = (x - LEAN) / (RICH - LEAN) * (MIXES - 1) as f64;
        let mixture = if self.mixes == 1 {
            (0, [1., 0., 0., 0.])
        } else {
            weights(mixture, MIXES)
        };
        [mixture, weights(pressure, PRESSURES)]
    }
    /// The up to 16 nodes around a place, each with its weight.
    fn around(&self, x: f64, pc: f64) -> impl Iterator<Item = (f64, usize)> {
        let [(i, a), (j, b)] = self.grid(x, pc);
        let rows = a.into_iter().enumerate().filter(|w| w.1 != 0.);
        rows.flat_map(move |(di, wa)| {
            b.into_iter()
                .enumerate()
                .map(move |(dj, wb)| (wa * wb, (i + di) * PRESSURES + j + dj))
        })
    }
    pub fn chamber(&self, x: f64, pc: f64) -> Chamber {
        let mut out = [0.; CHAMBER];
        for (w, at) in self.around(x, pc) {
            out.iter_mut()
                .zip(&self.chamber[at])
                .for_each(|(o, v)| *o += w * f64::from(*v));
        }
        Chamber::from(out)
    }
    /// All areas of one chamber at once, so that a search along the nozzle for
    /// the place where the flow leaves the wall costs nothing more.
    pub(crate) fn line(&self, x: f64, pc: f64) -> [Exit; AREAS] {
        self.stretch(x, pc, 0)
    }
    /// The section with an area ratio from 2 to 300.
    pub fn exit(&self, x: f64, pc: f64, area: f64) -> Exit {
        let (i, w) = Self::between(area);
        Self::blend(&self.stretch::<4>(x, pc, i), w)
    }
    fn stretch<const N: usize>(&self, x: f64, pc: f64, from: usize) -> [Exit; N] {
        let mut out = [[0.; 4]; N];
        for (w, at) in self.around(x, pc) {
            let at = at * AREAS + from;
            for (o, row) in out.iter_mut().zip(&self.exit[at..at + N]) {
                o.iter_mut()
                    .zip(row)
                    .for_each(|(o, v)| *o += w * f64::from(*v));
            }
        }
        out.map(|[speed, fall, t, mach]| Exit {
            speed,
            fall,
            t,
            mach,
        })
    }
    fn blend(four: &[Exit], w: [f64; 4]) -> Exit {
        let sum = |pick: fn(&Exit) -> f64| four.iter().zip(w).map(|(e, w)| w * pick(e)).sum();
        Exit {
            speed: sum(|e| e.speed),
            fall: sum(|e| e.fall),
            t: sum(|e| e.t),
            mach: sum(|e| e.mach),
        }
    }
    /// The area ratio at a place between two nodes.
    pub(crate) fn node(i: f64) -> f64 {
        SMALL * (LARGE / SMALL).powf(i / (AREAS - 1) as f64)
    }
    pub(crate) fn at_area(line: &[Exit; AREAS], area: f64) -> Exit {
        let (i, w) = Self::between(area);
        Self::blend(&line[i..i + 4], w)
    }
    fn between(area: f64) -> (usize, [f64; 4]) {
        weights(
            (area.max(1.) / SMALL).ln() / (LARGE / SMALL).ln() * (AREAS - 1) as f64,
            AREAS,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_guards_negative_pressure_and_clamps_shares() {
        let table = Table::pair(&Gas::nasa(), METHANE, OXYGEN);
        for p in [-1e5, 0., 10e5] {
            let c = table.chamber(0.5, p);
            assert!(c.t.is_finite() && c.cstar.is_finite());
            assert!(c.shares.iter().all(|&s| s.is_finite() && s >= 0.));
            let e = table.exit(0.5, p, 10.);
            assert!(e.speed.is_finite() && e.fall.is_finite() && e.t.is_finite());
        }
        // Sweep mixtures to catch any cubic overshoot into negative mole fractions.
        for i in 0..=200 {
            let x = LEAN + (RICH - LEAN) * f64::from(i) / 200.;
            let c = table.chamber(x, 50e5);
            assert!(
                c.shares.iter().all(|&s| s >= 0.),
                "negative share at x={x}: {:?}",
                c.shares
            );
        }
    }
}
