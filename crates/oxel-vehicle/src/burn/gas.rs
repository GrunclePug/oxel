//! Hot gas in chemical equilibrium. The method is that of NASA CEA (Gordon and
//! McBride, RP-1311, 1994): the mixture with the lowest free energy, found with
//! Newton steps in one multiplier per element. The gas data are NASA's.

pub const R: f64 = 8314.462618; // J/(kmol K)
pub const P0: f64 = 1e5;
const E: usize = 5; // C, H, O, N, Ar

#[derive(Clone)]
pub struct Species {
    pub name: String,
    pub mass: f64,       // kg/kmol
    pub atoms: [f64; E], // C, H, O, N, Ar
    fit: [[f64; 9]; 2],  // to 1000 K and to 6000 K
}
impl Species {
    /// Cp/R, H/RT and S/R at the standard pressure.
    fn at(&self, t: f64) -> [f64; 3] {
        // The fits begin at 200 K. Below, the gas keeps its last heat capacity.
        let c = t.max(200.);
        let a = &self.fit[(c > 1000.) as usize];
        let cp = a[0] / (c * c) + a[1] / c + a[2] + c * (a[3] + c * (a[4] + c * (a[5] + c * a[6])));
        let h = -a[0] / (c * c)
            + a[1] * c.ln() / c
            + a[2]
            + c * (a[3] / 2. + c * (a[4] / 3. + c * (a[5] / 4. + c * a[6] / 5.)))
            + a[7] / c;
        let s = -a[0] / (2. * c * c) - a[1] / c
            + a[2] * c.ln()
            + c * (a[3] + c * (a[4] / 2. + c * (a[5] / 3. + c * a[6] / 4.)))
            + a[8];
        [cp, (h * c + cp * (t - c)) / t, s + cp * (t / c).ln()]
    }
}

/// What goes in, per kg: atoms (kmol) and enthalpy (J).
#[derive(Clone, Copy, Debug)]
pub struct Mix {
    pub atoms: [f64; E],
    pub enthalpy: f64,
}
/// A propellant: atoms, kg/kmol and J/kmol as it lies in the tank.
#[derive(Clone, Copy, Debug)]
pub struct Propellant {
    pub atoms: [f64; E],
    pub mass: f64,
    pub heat: f64,
}
pub const METHANE: Propellant = Propellant {
    atoms: [1., 4., 0., 0., 0.],
    mass: 16.04246,
    heat: -89.233e6,
};
pub const HYDROGEN: Propellant = Propellant {
    atoms: [0., 2., 0., 0., 0.],
    mass: 2.01588,
    heat: -9.012e6,
};
pub const OXYGEN: Propellant = Propellant {
    atoms: [0., 0., 2., 0., 0.],
    mass: 31.9988,
    heat: -12.979e6,
};
pub const N2O4: Propellant = Propellant {
    atoms: [0., 0., 4., 2., 0.],
    mass: 92.011,
    heat: -17.549e6,
};
/// Half hydrazine and half dimethyl hydrazine by mass, per 1 kg = 1 kmol of itself.
pub const AEROZINE: Propellant = Propellant {
    atoms: [
        1. / 60.09832,
        4. / 60.09832 + 2. / 32.04516,
        0.,
        1. / 60.09832 + 1. / 32.04516,
        0.,
    ],
    mass: 1.,
    heat: 0.5 * 48.9e6 / 60.09832 + 0.5 * 50.38e6 / 32.04516,
};
/// Petrol as CH1.87 that gives 42.9 MJ/kg when it burns to vapour.
pub const PETROL: Propellant = {
    let mass = 12.0107 + 1.87 * 1.00794;
    Propellant {
        atoms: [1., 1.87, 0., 0., 0.],
        mass,
        heat: 42.9e6 * mass - 393.51e6 - 0.935 * 241.826e6,
    }
};
pub const AIR: Propellant = Propellant {
    atoms: [0., 0., 0.4190, 1.5617, 0.0093],
    mass: 28.96,
    heat: 0.,
};

pub fn mix(parts: &[(Propellant, f64)]) -> Mix {
    let total: f64 = parts.iter().map(|p| p.1).sum();
    let mut m = Mix {
        atoms: [0.; E],
        enthalpy: 0.,
    };
    for (p, kg) in parts {
        let n = kg / total / p.mass;
        for e in 0..E {
            m.atoms[e] += n * p.atoms[e];
        }
        m.enthalpy += n * p.heat;
    }
    m
}

#[derive(Clone, Debug)]
pub struct State {
    pub t: f64,
    pub p: f64,
    /// Mole numbers, kmol per kg, in the order of [`Gas::species`].
    pub n: Vec<f64>,
    pub total: f64,
    pub h: f64,  // J/kg
    pub s: f64,  // J/(kg K)
    pub cp: f64, // J/(kg K), composition held
}
impl State {
    pub fn mass(&self) -> f64 {
        1. / self.total
    }
    pub fn density(&self) -> f64 {
        self.p / (self.total * R * self.t)
    }
    pub fn u(&self) -> f64 {
        self.h - self.total * R * self.t
    }
}

/// Which two quantities are held.
#[derive(Clone, Copy)]
pub enum Hold {
    /// Pressure and enthalpy.
    Hp(f64, f64),
    /// Pressure and entropy.
    Sp(f64, f64),
    /// Density and internal energy.
    Uv(f64, f64),
}

pub struct Gas {
    pub species: Vec<Species>,
}
impl Gas {
    /// The gases of `data/species.tsv`.
    pub fn nasa() -> Self {
        Self::read(include_str!("../../data/burn/species.tsv"))
    }
    fn read(text: &str) -> Self {
        let species = text
            .lines()
            .filter(|l| !l.starts_with('#'))
            .map(|line| {
                let w: Vec<&str> = line.split('\t').collect();
                let x: Vec<f64> = w[1..]
                    .iter()
                    .map(|v| v.parse().expect("numbers after the name"))
                    .collect();
                let mut fit = [[0.; 9]; 2];
                fit[0].copy_from_slice(&x[7..16]);
                fit[1].copy_from_slice(&x[16..25]);
                Species {
                    name: w[0].into(),
                    mass: x[0],
                    atoms: x[2..7].try_into().expect("a column for each element"),
                    fit,
                }
            })
            .collect();
        Self { species }
    }
    pub fn index(&self, name: &str) -> usize {
        self.species
            .iter()
            .position(|s| s.name == name)
            .expect("a gas of the table")
    }
    pub fn share(&self, s: &State, name: &str) -> f64 {
        s.n[self.index(name)] / s.total
    }

    /// The equilibrium. `near` starts the search from a neighbour.
    pub fn solve(&self, mix: &Mix, hold: Hold, near: Option<&State>) -> State {
        let live: Vec<usize> = (0..E).filter(|&e| mix.atoms[e] > 1e-12).collect();
        let ok: Vec<bool> = self
            .species
            .iter()
            .map(|s| (0..E).all(|e| s.atoms[e] == 0. || live.contains(&e)))
            .collect();
        let count = ok.iter().filter(|&&x| x).count() as f64;
        let k = self.species.len();
        let (mut t, mut total, mut ln): (f64, f64, Vec<f64>) = match near {
            Some(s) => (
                s.t,
                s.total,
                s.n.iter().map(|n| n.max(1e-30).ln()).collect(),
            ),
            None => (3500., 0.1, vec![(0.1 / count).ln(); k]),
        };
        let mut data = vec![[0.; 3]; k];
        let mut n = vec![0.; k];
        let mut rounds = 0;
        loop {
            rounds += 1;
            let p = match hold {
                Hold::Hp(p, _) | Hold::Sp(p, _) => p,
                Hold::Uv(rho, _) => rho * total * R * t,
            };
            let volume = matches!(hold, Hold::Uv(..));
            let e = live.len();
            // Unknowns: a multiplier per element, the step of ln(total) and of ln(T).
            // At fixed volume the total has no equation of its own.
            let (it, size) = if volume { (e, e + 1) } else { (e + 1, e + 2) };
            let mut m = [[0.; E + 3]; E + 2];
            let (mut sum, mut held) = (0., 0.);
            let lnp = (p / P0).ln();
            for j in (0..k).filter(|&j| ok[j]) {
                let sp = &self.species[j];
                data[j] = sp.at(t);
                n[j] = ln[j].exp();
                let [cp, h, s0] = data[j];
                let nj = n[j];
                let s = s0 - (ln[j] - total.ln()) - lnp;
                let mu = h - s;
                sum += nj;
                // The weight of this species in the energy or entropy equation.
                let (x, own) = match hold {
                    Hold::Hp(..) => (h, cp + h * h),
                    Hold::Sp(..) => (s, cp + h * s),
                    Hold::Uv(..) => (h - 1., cp - 1. + (h - 1.) * (h - 1.)),
                };
                let first = if volume { h - 1. } else { h };
                held += nj * x;
                for (a, &ea) in live.iter().enumerate() {
                    let na = nj * sp.atoms[ea];
                    if na == 0. {
                        continue;
                    }
                    for (b, &eb) in live.iter().enumerate() {
                        m[a][b] += na * sp.atoms[eb];
                    }
                    if !volume {
                        m[a][e] += na;
                        m[e][a] += na;
                    }
                    m[a][it] += na * first;
                    m[it][a] += na * x;
                    m[a][size] += na * mu - na;
                }
                if !volume {
                    m[e][it] += nj * h;
                    m[e][size] += nj * mu;
                    m[it][e] += nj * x;
                }
                m[it][it] += nj * own;
                m[it][size] += nj * x * mu;
            }
            for (a, &ea) in live.iter().enumerate() {
                m[a][size] += mix.atoms[ea];
            }
            if !volume {
                m[e][e] += sum - total;
                m[e][size] += total - sum;
            }
            m[it][size] += match hold {
                Hold::Hp(_, h) => h / (R * t) - held,
                Hold::Sp(_, s) => s / R - held + total - sum,
                Hold::Uv(_, u) => u / (R * t) - held,
            };
            let x = eliminate(&mut m, size);
            let dt = x[it];
            let dn = if volume { 0. } else { x[e] };
            let mut worst: f64 = 5. * dt.abs().max(dn.abs());
            let mut step = vec![0.; k];
            let mut small: f64 = 1.;
            for j in (0..k).filter(|&j| ok[j]) {
                let sp = &self.species[j];
                let [_, h, s0] = data[j];
                let mu = h - s0 + (ln[j] - total.ln()) + lnp;
                let pull: f64 = live
                    .iter()
                    .enumerate()
                    .map(|(a, &ea)| sp.atoms[ea] * x[a])
                    .sum();
                let first = if volume { h - 1. } else { h };
                step[j] = pull + dn + first * dt - mu;
                let share = ln[j] - total.ln();
                if share > -18.4 {
                    worst = worst.max(step[j].abs());
                } else if step[j] > 0. {
                    small = small.min(((-9.2 - share) / (step[j] - dn).abs().max(1e-9)).abs());
                }
            }
            let gain = (2. / worst.max(1e-30)).min(1.).min(small);
            t = (t * (gain * dt).exp()).clamp(60., 6000.);
            total *= (gain * dn).exp();
            for j in (0..k).filter(|&j| ok[j]) {
                ln[j] = (ln[j] + gain * step[j]).clamp(-90., 5.);
            }
            if volume {
                total = (0..k).filter(|&j| ok[j]).map(|j| ln[j].exp()).sum();
            }
            let moved: f64 = (0..k)
                .filter(|&j| ok[j])
                .map(|j| n[j] * step[j].abs())
                .sum::<f64>()
                / sum;
            if gain == 1. && moved < 1e-7 && dt.abs() < 1e-7 || rounds == 200 {
                let p = if let Hold::Uv(rho, _) = hold {
                    rho * total * R * t
                } else {
                    p
                };
                return self.state(t, p, ln, total, &ok);
            }
        }
    }
    fn state(&self, t: f64, p: f64, ln: Vec<f64>, total: f64, ok: &[bool]) -> State {
        let (mut h, mut s, mut cp) = (0., 0., 0.);
        let mut n = vec![0.; ln.len()];
        for j in (0..ln.len()).filter(|&j| ok[j]) {
            let d = self.species[j].at(t);
            n[j] = ln[j].exp();
            h += n[j] * d[1] * R * t;
            s += n[j] * (d[2] - (ln[j] - total.ln()) - (p / P0).ln()) * R;
            cp += n[j] * d[0] * R;
        }
        State {
            t,
            p,
            n,
            total,
            h,
            s,
            cp,
        }
    }
    /// The same gas at another temperature and pressure, with nothing burning.
    pub fn frozen(&self, from: &State, t: f64, p: f64) -> State {
        let ok: Vec<bool> = from.n.iter().map(|n| *n > 0.).collect();
        let ln = from
            .n
            .iter()
            .map(|n| if *n > 0. { n.ln() } else { -90. })
            .collect();
        self.state(t, p, ln, from.total, &ok)
    }
    /// Expands or presses it without heat and without burning.
    pub fn slide(&self, from: &State, p: f64) -> State {
        let p = p.max(1.);
        let mut t = from.t * (p / from.p.max(1.)).powf(from.total * R / from.cp);
        for _ in 0..30 {
            let s = self.frozen(from, t, p);
            let d = (s.s - from.s) / s.cp;
            t = (t * (-d).exp()).max(1.);
            if d.abs() < 1e-10 {
                break;
            }
        }
        self.frozen(from, t, p)
    }
}

fn eliminate(m: &mut [[f64; E + 3]; E + 2], n: usize) -> [f64; E + 2] {
    for c in 0..n {
        let best = (c..n)
            .max_by(|&a, &b| m[a][c].abs().total_cmp(&m[b][c].abs()))
            .expect("c is below n");
        m.swap(c, best);
        let row = m[c];
        for line in m.iter_mut().take(n).skip(c + 1) {
            let f = line[c] / row[c];
            if f != 0. {
                for i in c..=n {
                    line[i] -= f * row[i];
                }
            }
        }
    }
    let mut x = [0.; E + 2];
    for c in (0..n).rev() {
        let mut v = m[c][n];
        for i in c + 1..n {
            v -= m[c][i] * x[i];
        }
        x[c] = v / m[c][c];
    }
    x
}

/// One point of a nozzle in which the gas stays in equilibrium.
#[derive(Clone, Copy, Debug, Default)]
pub struct Point {
    pub area: f64, // over the throat
    pub p: f64,    // Pa
    pub t: f64,
    pub speed: f64, // m/s
    pub mach: f64,
}
/// An ideal rocket: chamber, characteristic speed, points at the asked areas.
pub struct Ideal {
    pub chamber: State,
    pub gamma: f64,
    pub cstar: f64,
    pub points: Vec<Point>,
}
impl Ideal {
    pub fn vacuum(&self, i: usize) -> f64 {
        let q = self.points[i];
        q.speed + q.p * q.area * self.cstar / self.chamber.p
    }
}

pub fn rocket(gas: &Gas, mix: &Mix, pc: f64, areas: &[f64], near: Option<&State>) -> Ideal {
    let pc = pc.max(1.);
    let chamber = gas.solve(mix, Hold::Hp(pc, mix.enthalpy), near);
    let at = |p: f64, near: &State| gas.solve(mix, Hold::Sp(p, chamber.s), Some(near));
    // Ratio of specific heats along the path, from two states that lie close.
    let gamma = |s: &State| {
        let o = at(s.p * 0.99, s);
        (0.99f64).ln() / (o.density() / s.density()).ln()
    };
    let g0 = gamma(&chamber);
    let mut p = pc * (2. / (g0 + 1.)).powf(g0 / (g0 - 1.));
    let mut s = at(p, &chamber);
    for _ in 0..12 {
        let g = gamma(&s);
        let m2 = 2. * (chamber.h - s.h) * s.density() / (g * s.p);
        let next = p * (1. + g * m2) / (1. + g);
        let done = (next / p - 1.).abs() < 1e-7;
        p = next;
        s = at(p, &s);
        if done {
            break;
        }
    }
    let throat = s;
    let flux = throat.density() * (2. * (chamber.h - throat.h).max(0.)).sqrt();
    let mut points = vec![];
    let mut lnp = (p * 0.4).ln();
    let mut near = throat.clone();
    // The slope of ln(area) against ln(p) follows from two rounds.
    let (mut before, mut slope): (Option<(f64, f64)>, f64) = (None, -0.5);
    for &area in areas {
        if area <= 1. {
            let speed = (2. * (chamber.h - throat.h).max(0.)).sqrt();
            let g = gamma(&throat);
            let mach = speed * (throat.density() / (g * throat.p)).sqrt();
            points.push(Point {
                area: 1.,
                p: throat.p,
                t: throat.t,
                speed,
                mach,
            });
            continue;
        }
        for step in 0..64 {
            let s = at(lnp.exp(), &near);
            let speed = (2. * (chamber.h - s.h).max(0.)).sqrt();
            let here = flux / (s.density() * speed).max(1e-12);
            if let Some((l, a)) = before
                && (lnp - l).abs() > 1e-9
            {
                slope = ((here / a).ln() / (lnp - l)).clamp(-0.98, -0.05);
            }
            before = Some((lnp, here));
            let off = (area / here).ln();
            if off.abs() < 1e-5 || step == 63 {
                let g = gamma(&s);
                let mach = speed * (s.density() / (g * s.p)).sqrt();
                points.push(Point {
                    area: here,
                    p: s.p,
                    t: s.t,
                    speed,
                    mach,
                });
                near = s;
                break;
            }
            near = s;
            lnp += (off / slope).clamp(-1.5, 1.5);
        }
    }
    Ideal {
        gamma: g0,
        cstar: pc / flux,
        chamber,
        points,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rocket_handles_unit_and_sub_unit_area_without_hanging() {
        let gas = Gas::nasa();
        let m = mix(&[(METHANE, 1.), (OXYGEN, 3.4)]);
        let ideal = rocket(&gas, &m, 100e5, &[0.5, 1., 10.], None);
        assert_eq!(ideal.points.len(), 3);
        assert!((ideal.points[0].mach - 1.).abs() < 0.05);
        assert!((ideal.points[1].mach - 1.).abs() < 0.05);
        assert!(ideal.points[2].mach > 2. && ideal.points[2].speed.is_finite());
    }

    #[test]
    fn slide_guards_non_positive_pressure() {
        let gas = Gas::nasa();
        let m = mix(&[(METHANE, 1.), (OXYGEN, 3.4)]);
        let chamber = gas.solve(&m, Hold::Hp(50e5, m.enthalpy), None);
        for p in [0., -100.] {
            let s = gas.slide(&chamber, p);
            assert!(s.t.is_finite() && s.t > 0. && s.p == 1.);
        }
    }
}
