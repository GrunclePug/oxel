//! A rocket engine over time: pipes, pumps, valves, a chamber and a nozzle.
//! What it burns only decides what flows into the chamber. Liquids come through
//! an injector as far as pressure pushes them, a solid burns off its surface, a
//! cold gas comes out of a bottle. Pressure is where as much leaves as comes.
use crate::burn::cool::skirt;
use crate::burn::nozzle::*;
use crate::burn::table::*;
use crate::burn::tank::*;
use oxel_systems::keep;
use std::sync::Arc;

/// A block that burns from its surface.
#[derive(Clone, Debug, PartialEq)]
pub struct Grain {
    /// kg/m³
    pub density: f64,
    /// The surface retreats by `rate * p^power` in m/s, with p in MPa.
    pub rate: f64,
    pub power: f64,
    /// Metres to burn through.
    pub web: f64,
    /// Burning surface in m² at the start, at even steps between, and at the end.
    pub surface: Vec<f64>,
}
impl Grain {
    /// Tubes that burn inside and at both ends: outer width, bore and length of
    /// each in m.
    pub fn tubes(
        density: f64,
        rate: f64,
        power: f64,
        [outer, bore, length]: [f64; 3],
        count: f64,
    ) -> Self {
        let web = (0.5 * (outer - bore)).min(0.5 * length);
        let surface = (0..=16)
            .map(|i| {
                let gone = web * f64::from(i) / 16.;
                let (bore, length) = (bore + 2. * gone, length - 2. * gone);
                let ends = 0.5 * (outer * outer - bore * bore);
                count * std::f64::consts::PI * (bore * length + ends)
            })
            .collect();
        Self {
            density,
            rate,
            power,
            web,
            surface,
        }
    }
    fn surface(&self, gone: f64) -> f64 {
        match self.surface.as_slice() {
            [] => 0.,
            [only] => *only,
            many => {
                let n = many.len() - 1;
                let x = if self.web > 0. {
                    (gone / self.web).clamp(0., 1.) * n as f64
                } else {
                    0.
                };
                let i = (x as usize).min(n - 1);
                many[i] + (many[i + 1] - many[i]) * (x - i as f64)
            }
        }
    }
    /// kg that are left once `gone` metres have burnt.
    pub fn mass(&self, gone: f64) -> f64 {
        match self.surface.as_slice() {
            [] => 0.,
            [only] => self.density * (self.web - gone).max(0.) * *only,
            many => {
                let n = many.len() - 1;
                let step = self.web / n as f64;
                let part = |i: usize| {
                    let (from, to) = ((i as f64 * step).max(gone), (i + 1) as f64 * step);
                    (to - from).max(0.) * 0.5 * (self.surface(from) + many[i + 1])
                };
                self.density * (0..n).map(part).sum::<f64>()
            }
        }
    }
    /// kg/s at a pressure, and how it grows with the logarithm of that.
    fn burn(&self, gone: f64, p: f64) -> [f64; 2] {
        let flow = self.density * self.surface(gone) * self.rate * (p * 1e-6).powf(self.power);
        [flow, flow * self.power]
    }
}

#[derive(Clone, Debug)]
pub enum Fuel {
    /// Two liquids, or one that decays by itself.
    Liquid(Arc<Table>),
    Solid(Arc<Table>, Grain),
    /// Gas from a bottle, as it is.
    Cold,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pump {
    /// Seconds in which full torque would bring the wheel to speed.
    pub inertia: f64,
    /// Share of the speed that a bottle of gas gives before the start.
    pub bottle: f64,
}

/// The fixed facts of an engine. Index 0 is the oxidizer or the only liquid,
/// 1 the fuel.
#[derive(Clone, Debug)]
pub struct Design {
    pub fuel: Fuel,
    pub nozzle: Nozzle,
    /// Pa in the chamber at full thrust.
    pub pc: f64,
    /// kg/s at full thrust.
    pub flow: [f64; 2],
    /// Pressure lost in the injector over chamber pressure, behind pumps.
    pub injector: f64,
    /// Pa in the tanks, or behind the regulator of a bottle.
    pub feed: f64,
    /// Seconds of full flow that the pipes between valve and chamber hold.
    pub pipes: f64,
    /// Seconds from the signal until each valve moves, and until it has opened.
    pub lag: [f64; 2],
    pub valve: f64,
    /// Share of full thrust by which it throttles up per second.
    pub rate: f64,
    /// Smallest throttle.
    pub floor: f64,
    pub pump: Option<Pump>,
    /// Area ratio up to which fuel cools the wall. What lies behind it glows.
    pub cooled: f64,
}
impl Design {
    /// Sizes an engine for a thrust in a vacuum. Pushed by its tanks at first,
    /// see [`pumped`](Self::pumped).
    pub fn liquid(table: Arc<Table>, thrust: f64, pc: f64, ratio: f64, area: f64) -> Self {
        let place = table.place(ratio, 1.);
        let of = |throat| jet(Nozzle { throat, area }, &Feed::burnt(&table, place, pc), 0.);
        let mut throat = thrust / (1.8 * pc);
        for _ in 0..8 {
            throat *= thrust / of(throat).thrust;
        }
        let flow = of(throat).flow;
        let share = [ratio / (1. + ratio), 1. / (1. + ratio)];
        Self {
            nozzle: Nozzle { throat, area },
            pc,
            flow: share.map(|s| s * flow),
            injector: 0.25,
            feed: 1.6 * pc,
            pipes: 0.144,
            lag: [0.05; 2],
            valve: 0.05,
            rate: 1.,
            floor: 0.1,
            pump: None,
            cooled: area.min(10.),
            fuel: Fuel::Liquid(table),
        }
    }
    /// The same behind pumps that the chamber drives. Tanks then stay thin.
    pub fn pumped(self, pump: Pump, feed: f64) -> Self {
        Self {
            pump: Some(pump),
            cooled: self.nozzle.area,
            feed,
            lag: [0.1; 2],
            valve: 0.2,
            ..self
        }
    }
    /// A block in a case. It burns until nothing is left, whatever is ordered.
    pub fn solid(table: Arc<Table>, grain: Grain, nozzle: Nozzle) -> Self {
        Self {
            fuel: Fuel::Solid(table, grain),
            nozzle,
            pc: 0.,
            flow: [0.; 2],
            injector: 0.,
            feed: 0.,
            pipes: 0.,
            lag: [0.; 2],
            valve: 0.04,
            rate: f64::INFINITY,
            floor: 1.,
            pump: None,
            // Its throat loses its skin instead.
            cooled: 1.,
        }
    }
    /// A jet of bottled gas, sized for a thrust in a vacuum at 290 K.
    pub fn cold(mass: f64, thrust: f64, pc: f64, area: f64) -> Self {
        let feed = Feed::cold(mass, cold_gamma(mass), 290., pc);
        let mut throat = thrust / (1.6 * pc);
        for _ in 0..8 {
            throat *= thrust / jet(Nozzle { throat, area }, &feed, 0.).thrust;
        }
        Self {
            fuel: Fuel::Cold,
            nozzle: Nozzle { throat, area },
            pc,
            flow: [flow(throat, &feed, 0.), 0.],
            injector: 0.1,
            feed: 1.2 * pc,
            pipes: 0.,
            lag: [0.; 2],
            valve: 0.02,
            rate: f64::INFINITY,
            floor: 0.05,
            pump: None,
            cooled: area,
        }
    }
    fn table(&self) -> Option<&Table> {
        match &self.fuel {
            Fuel::Liquid(table) | Fuel::Solid(table, _) => Some(table),
            Fuel::Cold => None,
        }
    }
}
/// Ratio of specific heats of a cold gas: helium has one atom, nitrogen two,
/// methane and steam more.
fn cold_gamma(mass: f64) -> f64 {
    if mass < 5. && mass > 3. {
        1.667
    } else if (mass - 16.).abs() < 1. {
        1.31
    } else {
        1.4
    }
}

/// How an engine stands.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Engine {
    want: bool,
    /// Seconds since the last order to start or stop.
    since: f64,
    /// How far each valve is open.
    pub open: [f64; 2],
    /// Where the actuator stands, 0 to 1.
    pub throttle: f64,
    /// Share of the pipes that holds liquid.
    fill: [f64; 2],
    /// Speed of the pumps over that at full thrust.
    pub wheel: f64,
    /// Metres of a solid that have burnt.
    pub gone: f64,
    pub lit: bool,
    /// Pa
    pub pc: f64,
    /// kg/s that left the chamber.
    pub flow: [f64; 2],
    /// Place on the axis of mixtures.
    pub place: f64,
    pub gas: Chamber,
    pub jet: Jet,
    /// K of the nozzle where no fuel cools it any more. 0 while it is dark.
    pub skirt: f64,
}
/// What an engine did in a step.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ran {
    /// N s
    pub push: f64,
    /// kg that left it.
    pub kg: f64,
}
/// s that valves, pipes and pumps follow well in one go, by `burn/any-step`.
const LONGEST: f64 = 1. / 30.;
/// Equal parts of `dt` that are not longer than `longest`.
pub(crate) fn parts(dt: f64, longest: f64) -> u32 {
    (dt / longest - 1e-6).ceil().max(1.) as u32
}
/// K below which nobody sees metal glow.
const DARK: f64 = 700.;
keep!(Engine {
    want,
    since,
    open,
    throttle,
    fill,
    wheel,
    gone,
    lit,
    pc,
    flow,
    place,
    gas,
    jet,
    skirt
});
keep!(Chamber {
    cstar,
    t,
    mass,
    gamma,
    shares
});
keep!(Jet {
    thrust,
    flow,
    full,
    attached,
    speed,
    p,
    t,
    mach
});

/// What pushes on the injector of one liquid.
#[derive(Clone, Copy, Default)]
struct Push {
    p: f64,
    /// kg/s per root of a pascal.
    wide: f64,
    /// Share of what comes that is liquid.
    wet: f64,
}

impl Engine {
    /// kg between valves and chamber.
    pub fn held(&self, d: &Design) -> f64 {
        (0..2).map(|i| self.fill[i] * d.pipes * d.flow[i]).sum()
    }
    /// kg of a solid that are left.
    pub fn grain(&self, d: &Design) -> f64 {
        if let Fuel::Solid(_, grain) = &d.fuel {
            grain.mass(self.gone)
        } else {
            0.
        }
    }
    /// Nothing flows and nothing is ordered.
    pub fn rests(&self) -> bool {
        !self.want
            && self.open == [0.; 2]
            && self.fill == [0.; 2]
            && self.wheel == 0.
            && self.pc == 0.
            && self.skirt == 0.
    }

    /// Runs for `dt` seconds, however long. `tanks` are the oxidizer's and the
    /// fuel's, or the same one twice where there is only one.
    pub fn step(
        &mut self,
        d: &Design,
        tanks: &mut [Tank],
        from: [usize; 2],
        order: f64,
        outside: f64,
        dt: f64,
    ) -> Ran {
        if dt <= 0. || !dt.is_finite() {
            return Ran::default();
        }
        let parts = parts(dt, LONGEST);
        let dt = dt / f64::from(parts);
        let mut ran = Ran::default();
        for _ in 0..parts {
            self.run(d, tanks, from, order, outside, dt);
            ran.push += self.jet.thrust * dt;
            ran.kg += (self.flow[0] + self.flow[1]) * dt;
        }
        if d.cooled < d.nozzle.area && (self.lit || self.skirt > 0.) {
            let dt = dt * f64::from(parts);
            let t = skirt(d, self, self.skirt.max(DARK), dt);
            self.skirt = if self.lit || t > DARK { t } else { 0. };
        }
        ran
    }
    fn run(
        &mut self,
        d: &Design,
        tanks: &mut [Tank],
        from: [usize; 2],
        order: f64,
        outside: f64,
        dt: f64,
    ) {
        if let Fuel::Solid(table, grain) = &d.fuel {
            return self.smoulder(d, table, grain, order, outside, dt);
        }
        self.actuate(d, order, dt);
        if self.open == [0.; 2] && self.fill == [0.; 2] && self.wheel < 1e-3 {
            (self.wheel, self.lit, self.pc, self.flow, self.jet) =
                (0., false, 0., [0.; 2], Jet::default());
            return;
        }
        let pushes = self.pushes(d, tanks, from);
        // Liquid runs into the pipes, and leaves them as far as they are full.
        let wet = if d.pipes > 0. {
            self.fill.map(|f| f * f)
        } else {
            self.open
        };
        let through = |i: usize, p: f64| pushes[i].wide * wet[i] * (pushes[i].p - p).max(0.).sqrt();
        let full = d.flow[0] + d.flow[1];
        let idle = Idle::of(tanks, from);
        let want = self.want;
        let state = |p: f64| {
            let flows = [through(0, p), through(1, p)];
            let total = flows[0] + flows[1];
            let Some(table) = d.table() else {
                return (flows, idle.feed(p), None);
            };
            let place = table.place(flows[0], flows[1]);
            let burns = Table::burns(place) && total > 0.01 * full && (self.lit || want);
            let feed = if burns {
                Feed::burnt(table, place, p)
            } else {
                idle.feed(p)
            };
            (flows, feed, burns.then_some(place))
        };
        let most = pushes[0].p.max(pushes[1].p);
        let pc = meet(self.pc, [outside, most], |p| {
            let (flows, feed, _) = state(p);
            let slope: f64 = (0..2)
                .map(|i| 0.5 * flows[i] * p / (pushes[i].p - p).max(1e-3 * p))
                .sum();
            let out = flow(d.nozzle.throat, &feed, outside);
            [flows[0] + flows[1] - out, slope + out]
        });
        let (flows, feed, place) = state(pc);
        (self.flow, self.pc, self.lit, self.gas) = (flows, pc, place.is_some(), feed.chamber);
        self.place = place.unwrap_or(self.place);
        let burned = self.drink(d, tanks, from, &pushes, dt);
        self.spin(d, dt);
        self.blow(d, &feed, outside, burned);
    }

    /// Orders, valves and the throttle.
    fn actuate(&mut self, d: &Design, order: f64, dt: f64) {
        let order = if order.is_finite() { order } else { 0. };
        let want = order > 0.;
        if want != self.want {
            if want {
                self.throttle = order.clamp(d.floor, 1.);
                if let (Some(p), true) = (d.pump, self.wheel < 0.1) {
                    self.wheel = self.wheel.max(p.bottle);
                }
            }
            (self.want, self.since) = (want, 0.);
        }
        let before = self.since;
        self.since += dt;
        if want {
            let aim = order.clamp(d.floor, 1.);
            self.throttle += (aim - self.throttle).clamp(-1.4 * d.rate * dt, d.rate * dt);
        }
        for (open, lag) in self.open.iter_mut().zip(d.lag) {
            // Only a start has an order of its own. All close at once.
            let from = if want { lag } else { d.lag[0].min(d.lag[1]) };
            let moves = self.since - before.max(from);
            if moves > 0. {
                let side = if want { 1. } else { -1. };
                *open = (*open + side * moves / d.valve).clamp(0., 1.);
            }
        }
    }

    fn pushes(&self, d: &Design, tanks: &[Tank], from: [usize; 2]) -> [Push; 2] {
        // An engine without pumps narrows its injector, one with pumps slows them.
        let f = self.throttle;
        let gate = if d.pump.is_some() {
            1.
        } else {
            f * ((d.feed - d.pc) / (d.feed - f * d.pc)).sqrt()
        };
        let lift = d.pump.map_or(0., |_| {
            (d.pc * (1. + d.injector) - d.feed) * self.wheel * self.wheel
        });
        let step = if d.pump.is_some() {
            d.injector * d.pc
        } else {
            d.feed - d.pc
        };
        std::array::from_fn(|i| {
            let k = &tanks[from[i]];
            if d.flow[i] == 0. {
                return Push::default();
            }
            let wet = k.wet();
            let cold = matches!(d.fuel, Fuel::Cold);
            // A regulator holds the pressure behind a bottle down.
            let p = if cold {
                k.p().min(d.feed)
            } else {
                k.p() + lift * wet
            };
            let dense = if cold {
                k.fluid.thin(d.feed, 290.)
            } else {
                k.fluid.density(k.t)
            };
            let thin = k.fluid.thin(p, k.warm).max(1e-6 * dense);
            let share = wet + (1. - wet) * (thin / dense).sqrt();
            Push {
                p,
                wide: d.flow[i] / step.sqrt() * gate * share,
                wet: wet / share.max(1e-9),
            }
        })
    }

    /// Books what the chamber took against the pipes, and what these take
    /// against the tanks. Returns the physical chamber flow in kg/s.
    fn drink(
        &mut self,
        d: &Design,
        tanks: &mut [Tank],
        from: [usize; 2],
        pushes: &[Push; 2],
        dt: f64,
    ) -> f64 {
        let mut burned = 0.;
        for i in 0..2 {
            let tank = &mut tanks[from[i]];
            let push = pushes[i];
            if d.pipes == 0. {
                self.flow[i] = tank.draw(self.flow[i] * dt, push.wet) / dt;
                burned += self.flow[i];
                continue;
            }
            let room = d.pipes * d.flow[i];
            let had = self.fill[i] * room;
            let could = push.wide * self.open[i] * (push.p - self.pc).max(0.).sqrt() * dt;
            let out = (self.flow[i] * dt).min(had + could);
            // The valve gives no more than the pipes can hold.
            let came = tank.draw(could.min(room - had + out), push.wet);
            let taken = out.min(had + came);
            let left = (had + came - taken).max(0.);
            // The rest of a drained pipe counts as gone with the gas, without thrust.
            self.fill[i] = if left < 0.05 * room && self.open[i] == 0. {
                0.
            } else {
                left / room.max(1e-12)
            };
            self.flow[i] = (had + came - self.fill[i] * room) / dt;
            burned += taken / dt;
        }
        burned
    }

    /// Torque of a turbine that lives on the chamber, against that of the pumps.
    fn spin(&mut self, d: &Design, dt: f64) {
        let Some(pump) = d.pump else { return };
        let (share, f) = (self.pc / d.pc, self.throttle);
        // The valve before the turbine is full open until the thrust is nearly there.
        let x = ((f + d.injector * f * f) / (1. + d.injector)).sqrt();
        let valve = match self.want {
            false => 0.,
            true if share < 0.9 * f => 1.,
            true => x * x / (f * (2. - x)),
        };
        let open = self.open[0].min(self.open[1]);
        let turn =
            valve * open * share * (2. - self.wheel) - self.wheel * self.wheel - 0.02 * self.wheel;
        self.wheel = (self.wheel + turn * dt / pump.inertia).max(0.);
    }

    /// A solid, lit over its whole surface while its valve opens.
    fn smoulder(
        &mut self,
        d: &Design,
        table: &Table,
        grain: &Grain,
        order: f64,
        outside: f64,
        dt: f64,
    ) {
        let want = order.is_finite() && order > 0.;
        self.lit = (self.lit || want) && self.gone < grain.web;
        self.want = self.lit;
        self.open = if self.lit {
            [(self.open[0] + dt / d.valve.max(1e-9)).min(1.); 2]
        } else {
            [0.; 2]
        };
        if !self.lit {
            (self.pc, self.flow, self.jet) = (0., [0.; 2], Jet::default());
            return;
        }
        let caught = self.open[0];
        let feed = |p: f64| Feed::burnt(table, 0.5, p);
        self.pc = meet(self.pc, [outside.max(1e3), 1e9], |p| {
            let [made, slope] = grain.burn(self.gone, p).map(|v| v * caught);
            let out = flow(d.nozzle.throat, &feed(p), outside);
            [made - out, out - slope]
        });
        let before = grain.mass(self.gone);
        let rate = grain.rate * (self.pc * 1e-6).powf(grain.power) * caught;
        self.gone = (self.gone + rate * dt).min(grain.web);
        self.flow = [(before - grain.mass(self.gone)) / dt, 0.];
        (self.place, self.gas) = (0.5, feed(self.pc).chamber);
        self.blow(d, &feed(self.pc), outside, self.flow[0]);
    }

    /// The jet of exactly what left the chamber.
    fn blow(&mut self, d: &Design, feed: &Feed, outside: f64, total: f64) {
        let j = jet(d.nozzle, feed, outside);
        let by = if j.flow > 0. { total / j.flow } else { 0. };
        self.jet = Jet {
            thrust: j.thrust * by,
            flow: total,
            ..j
        };
    }
}

/// What comes out where nothing burns: the mean of what lies in the tanks.
struct Idle {
    mass: f64,
    gamma: f64,
    t: f64,
}
impl Idle {
    fn of(tanks: &[Tank], from: [usize; 2]) -> Self {
        let [a, b] = from.map(|i| &tanks[i]);
        let mass = 0.5 * (a.fluid.mass + b.fluid.mass);
        Self {
            mass,
            gamma: cold_gamma(mass),
            t: 0.5 * (a.warm + b.warm),
        }
    }
    fn feed(&self, p: f64) -> Feed<'static> {
        Feed::cold(self.mass, self.gamma, self.t, p)
    }
}

/// The pressure in `range` where `excess` is 0. It returns what comes in over
/// what leaves, and how fast that falls with the logarithm of the pressure.
/// It must not grow with pressure.
fn meet(near: f64, range: [f64; 2], excess: impl Fn(f64) -> [f64; 2]) -> f64 {
    let [mut low, mut high] = range.map(|p| p.max(1.));
    if high <= low {
        return low;
    }
    let mut p = near.clamp(low, high);
    for _ in 0..40 {
        let [over, slope] = excess(p);
        if over > 0. {
            low = p
        } else {
            high = p
        }
        let step = over / slope.max(1e-12);
        if step.abs() < 1e-6 {
            break;
        }
        let next = p * step.clamp(-3., 3.).exp();
        p = if next > low && next < high {
            next
        } else {
            (low * high).sqrt()
        };
        if high / low - 1. < 1e-9 {
            break;
        }
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::burn::gas::{AEROZINE, Gas, METHANE, OXYGEN};

    fn liquid_setup() -> (Design, [Tank; 2]) {
        let table = Arc::new(Table::pair(&Gas::nasa(), METHANE, OXYGEN));
        let d = Design::liquid(table, 12e3, 10e5, 3., 60.);
        let tanks = [
            Tank::new(Fluid::oxygen(), 95., 200., 1.1, d.feed),
            Tank::new(Fluid::methane(), 112., 100., 1.1, d.feed),
        ];
        (d, tanks)
    }

    #[test]
    fn order_above_one_and_non_finite_are_clamped() {
        let (d, mut tanks) = liquid_setup();
        let mut e = Engine::default();
        let before = tanks[0].mass() + tanks[1].mass();
        e.step(&d, &mut tanks, [0, 1], f64::INFINITY, 0., 1. / 60.);
        assert!(!e.want && e.throttle == 0.);
        assert_eq!(tanks[0].mass() + tanks[1].mass(), before);
        e.step(&d, &mut tanks, [0, 1], f64::NAN, 0., 1. / 60.);
        assert!(!e.want && e.throttle == 0.);
        e.step(&d, &mut tanks, [0, 1], 5., 0., 1. / 60.);
        assert_eq!(e.throttle, 1.);
        assert!(e.jet.thrust.is_finite());
    }

    #[test]
    fn non_positive_dt_is_noop() {
        let (d, mut tanks) = liquid_setup();
        let mut e = Engine::default();
        for dt in [0., -0.01, f64::NAN, f64::INFINITY] {
            let ran = e.step(&d, &mut tanks, [0, 1], 1., 0., dt);
            assert_eq!(ran, Ran::default());
            assert!(e.rests());
        }
    }

    #[test]
    fn shutdown_has_no_thrust_spike_and_conserves_mass() {
        let (d, base_tanks) = liquid_setup();
        for hz in [60., 240., 1000.] {
            let dt = 1. / hz;
            let mut tanks = base_tanks;
            let mut e = Engine::default();
            let before = tanks[0].mass() + tanks[1].mass();
            let mut gone = 0.;
            for _ in 0..(hz as usize) {
                gone += e.step(&d, &mut tanks, [0, 1], 1., 0., dt).kg;
            }
            let mut prev = e.jet.thrust;
            assert!(prev > 10e3);
            for _ in 0..(hz as usize * 3) {
                gone += e.step(&d, &mut tanks, [0, 1], 0., 0., dt).kg;
                assert!(
                    e.jet.thrust <= prev + 1e-6,
                    "shutdown thrust spiked from {prev} to {} at {hz} Hz",
                    e.jet.thrust
                );
                prev = e.jet.thrust;
            }
            let after = tanks[0].mass() + tanks[1].mass() + e.held(&d) + gone;
            assert!(
                ((after - before) / before).abs() < 1e-12,
                "mass drift at {hz} Hz: {before} vs {after}"
            );
        }
    }

    #[test]
    fn solid_ignites_from_one_tick_pulse_and_rests_after_burnout() {
        let table = Arc::new(Table::single(&Gas::nasa(), AEROZINE));
        let grain = Grain::tubes(1700., 0.01, 0.35, [0.1, 0.08, 0.4], 1.);
        let nozzle = Nozzle {
            throat: 0.002,
            area: 8.,
        };
        let mut d = Design::solid(table, grain, nozzle);
        d.cooled = d.nozzle.area;
        let mut e = Engine::default();
        let mut tanks = [];
        let dt = 1. / 120.;
        // Single-tick ignition pulse followed by zero order must still reach full open = 1.
        e.step(&d, &mut tanks, [0, 0], 1., 0., dt);
        assert!(e.lit && (e.open[0] - dt / d.valve).abs() < 1e-12);
        let mut peak_open = e.open[0];
        for _ in 0..30 {
            e.step(&d, &mut tanks, [0, 0], 0., 0., dt);
            peak_open = peak_open.max(e.open[0]);
        }
        assert_eq!(peak_open, 1.);
        // Burn all the way out even while order > 0 is held; afterwards it must rest.
        for _ in 0..500 {
            e.step(&d, &mut tanks, [0, 0], 1., 0., 0.02);
        }
        assert_eq!(e.grain(&d), 0.);
        assert!(e.rests(), "burned-out solid should rest: {e:?}");
    }

    #[test]
    fn grain_handles_empty_and_single_surface() {
        let empty = Grain {
            density: 1700.,
            rate: 0.01,
            power: 0.3,
            web: 0.1,
            surface: vec![],
        };
        assert_eq!(empty.surface(0.05), 0.);
        assert_eq!(empty.mass(0.05), 0.);
        let single = Grain {
            surface: vec![0.25],
            ..empty
        };
        assert_eq!(single.surface(0.05), 0.25);
        assert!((single.mass(0.04) - 1700. * 0.06 * 0.25).abs() < 1e-12);
    }
}
