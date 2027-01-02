//! Thrust from the gas in a chamber, a nozzle and the air outside. Burnt and
//! cold gas follow the same laws.
use crate::burn::table::*;
use std::f64::consts::PI;

pub const G0: f64 = 9.80665;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Nozzle {
    /// m²
    pub throat: f64,
    /// Exit over throat.
    pub area: f64,
}
impl Nozzle {
    pub fn throat_d(&self) -> f64 {
        (4. * self.throat / PI).sqrt()
    }
    pub fn exit_d(&self) -> f64 {
        self.throat_d() * self.area.sqrt()
    }
}

/// The gas before a nozzle.
#[derive(Clone, Copy)]
pub struct Feed<'t> {
    pub p: f64,
    pub chamber: Chamber,
    fire: Option<(&'t Table, f64)>,
}
impl<'t> Feed<'t> {
    /// Burnt at a place on the axis of mixtures of its table.
    pub fn burnt(table: &'t Table, place: f64, p: f64) -> Self {
        Self {
            p,
            chamber: table.chamber(place, p),
            fire: Some((table, place)),
        }
    }
    /// A gas that keeps its composition: its molar mass, ratio of specific heats
    /// and temperature.
    pub fn cold(mass: f64, gamma: f64, t: f64, p: f64) -> Self {
        let mut chamber = Chamber {
            t,
            mass,
            gamma,
            ..Chamber::default()
        };
        chamber.cstar = (chamber.r() * t / gamma).sqrt() * Perfect(gamma).throat();
        Self {
            p,
            chamber,
            fire: None,
        }
    }
    /// At a Mach number, for a gas that keeps its ratio of specific heats.
    fn perfect(&self, mach: f64) -> Exit {
        let Chamber { t, gamma, .. } = self.chamber;
        let t = t / Perfect(gamma).warmth(mach);
        Exit {
            speed: mach * (gamma * self.chamber.r() * t).sqrt(),
            fall: Perfect(gamma).fall(mach),
            t,
            mach,
        }
    }
    fn exit(&self, area: f64) -> Exit {
        let g = Perfect(self.chamber.gamma);
        match self.fire {
            Some((table, x)) => {
                let small = Table::node(0.);
                let large = Table::node((AREAS - 1) as f64);
                if area < small {
                    let node = table.exit(x, self.p, small);
                    let end = g.mach(small);
                    let m = g.mach(area.max(1.));
                    let share = (m - 1.) / (end - 1.).max(1e-9);
                    let e = self.perfect(m);
                    let at_end = self.perfect(end);
                    Exit {
                        speed: e.speed + share * (node.speed - at_end.speed),
                        fall: e.fall + share * (node.fall - at_end.fall),
                        t: e.t + share * (node.t - at_end.t),
                        mach: e.mach + share * (node.mach - at_end.mach),
                    }
                } else if area > large {
                    let e0 = table.exit(x, self.p, large);
                    let m0 = e0.mach.max(1. + 1e-6);
                    let m = g.mach(g.area(m0) * (area / large));
                    let t_ratio = g.warmth(m0) / g.warmth(m);
                    Exit {
                        speed: e0.speed * (m / m0) * t_ratio.sqrt(),
                        fall: e0.fall + g.fall(m) - g.fall(m0),
                        t: e0.t * t_ratio,
                        mach: m,
                    }
                } else {
                    table.exit(x, self.p, area)
                }
            }
            None => self.perfect(g.mach(area.max(1.))),
        }
    }
}

/// Flow without loss of a gas with this ratio of specific heats.
#[derive(Clone, Copy)]
pub(crate) struct Perfect(pub f64);
impl Perfect {
    /// Temperature at rest over temperature here.
    pub fn warmth(self, mach: f64) -> f64 {
        1. + 0.5 * (self.0 - 1.) * mach * mach
    }
    /// ln of pressure at rest over pressure here.
    pub fn fall(self, mach: f64) -> f64 {
        self.0 / (self.0 - 1.) * self.warmth(mach).ln()
    }
    /// `((g + 1) / 2)^((g + 1) / (2 g - 2))`
    fn throat(self) -> f64 {
        (0.5 * (self.0 + 1.)).powf(0.5 * (self.0 + 1.) / (self.0 - 1.))
    }
    fn area(self, mach: f64) -> f64 {
        self.warmth(mach).powf(0.5 * (self.0 + 1.) / (self.0 - 1.)) / (mach * self.throat())
    }
    /// The supersonic Mach number at an area ratio.
    fn mach(self, area: f64) -> f64 {
        if area <= 1. {
            return 1.;
        }
        let mut m = 1. + 1.5 * (area - 1.).max(0.).sqrt().min(4.);
        for _ in 0..30 {
            let slope = (m * m - 1.) / (m * self.warmth(m));
            let step = (area / self.area(m)).ln() / slope.max(1e-3);
            m = (m + step.clamp(-0.5 * (m - 1.), 2.)).max(1. + 1e-6);
            if step.abs() < 1e-9 {
                break;
            }
        }
        m
    }
}

/// What leaves a nozzle.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Jet {
    /// N
    pub thrust: f64,
    /// kg/s
    pub flow: f64,
    /// Area ratio where the flow leaves the wall, or that of the exit.
    pub full: f64,
    pub attached: bool,
    /// Mean speed, pressure, temperature and Mach number of the gas there.
    pub speed: f64,
    pub p: f64,
    pub t: f64,
    pub mach: f64,
}

/// Viscosity of hot exhaust in Pa s. Within 15 % for cold nitrogen too.
pub fn viscosity(t: f64) -> f64 {
    1.0e-4 * (t / 3500.).powf(0.65)
}
/// Everything that a perfect nozzle leaves out for burnt gas: mixing, walls,
/// spreading, slow chemistry. It follows the Reynolds number of the throat. Both
/// numbers were fitted, on RS-25 and on a 445 N thruster.
const LOSS: f64 = 0.0627;
const LOSS_POWER: f64 = 0.34;
/// Gas that does not burn only rubs along the walls, in an orderly layer. Fitted
/// to cold nitrogen from a throat of 0.66 mm (NASA TM-113127).
const RUBS: f64 = 6.;
pub fn loss(flow: f64, throat: f64, feed: &Feed) -> f64 {
    let reynolds = 4. * flow / (PI * (4. * throat / PI).sqrt() * viscosity(feed.chamber.t));
    let lost = if feed.fire.is_some() {
        LOSS * (reynolds / 1e6).max(1e-4).powf(-LOSS_POWER)
    } else {
        RUBS / reynolds.max(1.).sqrt()
    };
    lost.min(0.4)
}
/// The wall of a bell feels more than the mean pressure of its section. Set so
/// that RS-25 runs full at sea level, as it does. Anything from 1.3 would do.
pub const BELL: f64 = 1.5;
/// Wall pressure over outside pressure at which a turbulent flow leaves the
/// wall (Stark, 2010).
pub fn leaves(mach: f64) -> f64 {
    1. / mach
}
/// How far a section is from losing the flow. It leaves below 0. Near the throat
/// there is no bell yet. Without that, thrust would jump as the flow there
/// becomes faster than sound.
fn margin(e: &Exit, over: f64) -> f64 {
    let grown = (0.5 * (e.mach - 1.)).clamp(0., 1.);
    let bell = 1. + (BELL - 1.) * grown * grown;
    over - e.fall + (bell * leaves(e.mach).recip()).ln()
}

/// kg/s through a throat, with the half of the loss that arises before it.
/// Below about twice the outside pressure the flow is slower than sound.
pub fn flow(throat: f64, feed: &Feed, outside: f64) -> f64 {
    let g = Perfect(feed.chamber.gamma);
    if feed.p <= outside {
        return 0.;
    }
    let ideal = feed.p * throat / feed.chamber.cstar;
    let over = (feed.p / outside.max(1e-9)).ln();
    let part = if over < g.fall(1.) {
        g.area(slow_mach(g, over)).recip()
    } else {
        1.
    };
    let ideal = ideal * part;
    if feed.fire.is_none() {
        return ideal;
    }
    ideal / (1. - 0.5 * loss(ideal, throat, feed))
}
fn slow_mach(g: Perfect, over: f64) -> f64 {
    (2. / (g.0 - 1.) * ((over * (g.0 - 1.) / g.0).exp() - 1.)).sqrt()
}

pub fn jet(nozzle: Nozzle, feed: &Feed, outside: f64) -> Jet {
    let flow = flow(nozzle.throat, feed, outside);
    if flow <= 0. {
        return Jet::default();
    }
    let lost = loss(flow, nozzle.throat, feed);
    let over = (feed.p / outside.max(1e-9)).ln();
    let g = Perfect(feed.chamber.gamma);
    let slow = over < g.fall(1.);
    let mut full = nozzle.area.max(1.);
    let mut e = if slow {
        feed.perfect(slow_mach(g, over))
    } else {
        feed.exit(full)
    };
    let attached = !slow && margin(&e, over) >= 0.;
    if slow {
        full = 1.;
    } else if !attached {
        (full, e) = parting(feed, over, full);
    }
    let p = feed.p * (-e.fall).exp();
    // Beyond the place where it leaves, air fills the nozzle and pushes on both
    // sides alike. The loss counts on what is left to push.
    let speed = (1. - lost) * e.speed;
    let before = if feed.fire.is_some() { 0.5 * lost } else { 0. };
    let push = (1. - lost) / (1. - before) * (p - outside) * full * nozzle.throat;
    Jet {
        thrust: flow * speed + push,
        flow,
        full,
        attached,
        speed,
        p,
        t: e.t,
        mach: e.mach,
    }
}

/// The section where the flow leaves the wall, somewhere before `area`.
fn parting(feed: &Feed, over: f64, area: f64) -> (f64, Exit) {
    let g = Perfect(feed.chamber.gamma);
    let first = feed.fire.map(|(table, x)| table.line(x, feed.p));
    if let Some(line) = first {
        let large = Table::node((AREAS - 1) as f64);
        if area > large && margin(&line[AREAS - 1], over) >= 0. {
            let (mut low, mut high) = (large, area);
            for _ in 0..40 {
                let m = (low * high).sqrt();
                if margin(&feed.exit(m), over) >= 0. {
                    low = m;
                } else {
                    high = m;
                }
            }
            return (low, feed.exit(low));
        }
        if let Some(low) = line[..AREAS - 1]
            .iter()
            .rposition(|e| margin(e, over) >= 0.)
        {
            // Between the last node that holds and the next.
            let (a, b) = (margin(&line[low], over), margin(&line[low + 1], over));
            let f = (a / (a - b)).clamp(0., 1.);
            let full = Table::node(low as f64 + f).min(area);
            return (full, Table::at_area(&line, full));
        }
    }
    // A perfect gas from the throat on. A burnt one meets its table at the
    // first node.
    let end = first.map_or_else(
        || g.mach(area),
        |line| g.mach(Table::node(0.)).min(line[0].mach.max(1.)),
    );
    let (at_end, node) = (feed.perfect(end), first.map(|line| line[0]));
    let at = |m: f64| {
        let e = feed.perfect(m);
        let share = (m - 1.) / (end - 1.).max(1e-9);
        node.map_or(e, |n| Exit {
            speed: e.speed + share * (n.speed - at_end.speed),
            fall: e.fall + share * (n.fall - at_end.fall),
            t: e.t + share * (n.t - at_end.t),
            mach: e.mach + share * (n.mach - at_end.mach),
        })
    };
    let (mut low, mut high) = (1., end);
    for _ in 0..40 {
        let m = 0.5 * (low + high);
        if margin(&at(m), over) >= 0. {
            low = m
        } else {
            high = m
        }
    }
    (g.area(low).min(area), at(low))
}

/// The exhaust of an engine that is only known by its data sheet.
pub fn sheet(table: &Table, pc: f64, ratio: f64, nozzle: Nozzle, outside: f64) -> Jet {
    jet(
        nozzle,
        &Feed::burnt(table, table.place(ratio, 1.), pc),
        outside,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::burn::gas::*;

    /// Thrust may not jump while the chamber fills, whichever law rules.
    #[test]
    fn thrust_grows_smoothly_from_nothing_to_a_full_nozzle() {
        let gas = Gas::nasa();
        let table = Table::pair(&gas, METHANE, OXYGEN);
        let nozzle = Nozzle {
            throat: 0.01,
            area: 40.,
        };
        let sea = 101_325.;
        let feeds: [&dyn Fn(f64) -> f64; 2] = [
            &|p| jet(nozzle, &Feed::burnt(&table, 0.5, p), sea).thrust,
            &|p| jet(nozzle, &Feed::cold(28., 1.4, 290., p), sea).thrust,
        ];
        for thrust in feeds {
            assert_eq!(thrust(0.9 * sea), 0.);
            let (mut p, mut last) = (sea, 0.);
            while p < 300e5 {
                p *= 1.01;
                let now = thrust(p);
                assert!(now > last, "{now} N after {last} at {p} Pa");
                // Bernoulli's root is steep at first, then 1 % more pressure gives
                // at most a little more than 1 % of what pushes in all.
                assert!(
                    now - last < 0.025 * (now + sea * nozzle.throat * 2.) || p < 1.1 * sea,
                    "{last} to {now} N at {p} Pa"
                );
                last = now;
            }
        }
    }

    #[test]
    fn a_perfect_gas_finds_its_mach_number() {
        for g in [1.1, 1.25, 1.4, 1.667] {
            for m in [1.001, 1.5, 3., 7., 12.] {
                let found = Perfect(g).mach(Perfect(g).area(m));
                assert!((found / m - 1.).abs() < 1e-6, "{found} for {m} at {g}");
            }
        }
    }

    #[test]
    fn large_area_ratio_expands_physically_without_energy_creation() {
        let gas = Gas::nasa();
        let table = Table::pair(&gas, METHANE, OXYGEN);
        let feed = Feed::burnt(&table, table.place(3.4, 1.), 100e5);
        let isp = |area: f64| {
            let j = jet(Nozzle { throat: 0.01, area }, &feed, 0.);
            j.thrust / j.flow / G0
        };
        let at_300 = isp(300.);
        let at_301 = isp(301.);
        let at_10000 = isp(10_000.);
        assert!(
            (at_301 - at_300).abs() < 1.,
            "discontinuity at 300: {at_300} vs {at_301}"
        );
        assert!(
            at_10000 > at_300 && at_10000 < 450.,
            "area=10000 Isp unphysical: {at_10000} s (at 300: {at_300} s)"
        );
        // Sub-table area ratio (1 < area < 2) also stays continuous.
        let at_1_5 = isp(1.5);
        let at_2 = isp(2.);
        assert!(at_1_5 > 200. && at_1_5 < at_2, "{at_1_5} vs {at_2}");
    }
}
