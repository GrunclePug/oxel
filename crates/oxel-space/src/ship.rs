//! A ship as it is at one moment: what is still joined to it, what its tanks
//! hold, how it moves. One rigid body whose mass, middle and inertia follow
//! what it burns. After each tick every link knows what it had to bear, and
//! tears off when that was too much.
use crate::{
    Design, Form, Kind, Lump, Set, ShipParams, Weighed,
    skin::{self, Stream},
    touch::{Answers, Footing, Sole, Touch, solve},
};
use glam::{DMat3, DQuat, DVec3};
use oxel_vehicle::burn::{
    engine::{Design as Plan, Engine, Pump},
    gas::{Gas, METHANE, OXYGEN},
    table::Table,
    tank::{Fluid, Tank},
};
use oxel_systems::{Air, STANDARD_GRAVITY, tumble};
use std::sync::{Arc, LazyLock};

/// What methane and oxygen give when they burn. Made once, in some 50 ms.
static FLAME: LazyLock<Arc<Table>> =
    LazyLock::new(|| Arc::new(Table::pair(&Gas::nasa(), METHANE, OXYGEN)));
/// kg of oxygen for each kg of methane.
const RATIO: f64 = 3.5;
/// K of a ship that comes from the works.
const FRESH: f64 = 290.;
/// A sleeper wakes when its pull has changed by more than this, m/s².
const HEAVIER: f64 = 1e-3;
/// Nothing here holds together when it turns faster, rad/s.
const WHIRL: f64 = 100.;

/// Everything outside that acts on a ship in one tick, in the axes in which it
/// is simulated.
pub struct Around<'a> {
    /// m/s² at a point. On turning ground with what the turn adds to it.
    pub pull: &'a dyn Fn(DVec3) -> DVec3,
    /// How the axes themselves turn, rad/s.
    pub spin: DVec3,
    pub air: Air,
    /// How it heats a nose, see [`crate::AirColumn::nose`].
    pub nose: f64,
    /// Speed of the air here.
    pub wind: DVec3,
}

/// Where the middle of mass is, how fast, how it is turned and how it spins.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    pub p: DVec3,
    pub v: DVec3,
    /// From the axes of the ship to those in which it is simulated.
    pub q: DQuat,
    /// rad/s against those, in those.
    pub w: DVec3,
}
impl Default for Motion {
    fn default() -> Self {
        Self {
            p: DVec3::ZERO,
            v: DVec3::ZERO,
            q: DQuat::IDENTITY,
            w: DVec3::ZERO,
        }
    }
}

/// One engine and what it is told.
#[derive(Clone, Debug)]
pub struct Running {
    pub part: usize,
    pub set: Set,
    plan: Arc<Plan>,
    pub engine: Engine,
    /// Share of full thrust that is wanted, 0 to stop.
    pub order: f64,
    /// Swing about X and Z that is wanted, and where it stands, rad.
    pub aim: [f64; 2],
    pub swung: [f64; 2],
}
impl Running {
    pub fn plan(&self) -> &Plan {
        &self.plan
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Leg {
    pub part: usize,
    /// 0 folded, 1 out, and where it is wanted.
    pub out: f64,
    pub want: f64,
    /// m of its stroke that are used up for good.
    pub spent: f64,
    /// N on it in the last tick.
    pub load: f64,
}

/// What became of a ship in a tick.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A foot met the ground, or the hull met water, m/s down and sideways.
    Touched { part: usize, down: f64, along: f64 },
    /// It came to rest on the ground.
    Rests,
    /// A link had to bear more than it can, and tore. It ought to be cut there.
    Torn { part: usize, load: f64 },
    /// A piece of skin burnt through.
    Burnt { part: usize },
}

#[derive(Clone)]
pub struct Ship {
    pub design: Arc<Design>,
    pub params: ShipParams,
    /// Scale factor on aerodynamic drag forces from [`crate::PartsParams::drag`].
    pub drag: f64,
    /// Which parts are still joined to it.
    pub has: Vec<bool>,
    pub stores: Vec<Tank>,
    pub motors: Vec<Running>,
    pub legs: Vec<Leg>,
    /// How far the ramp is open, 0 to 1, and how far it should be.
    pub ramp: [f64; 2],
    /// N m s in its turning wheels, in the axes of the ship, and the N m that
    /// they should give.
    pub wheels: DVec3,
    pub wring: DVec3,
    /// K of each piece of skin, and the share of it that has burnt away.
    pub hot: Vec<f64>,
    pub worn: Vec<f64>,
    /// K of the hottest that any skin on it has been, for the marks that heat leaves.
    /// What breaks off takes that of the whole ship along.
    pub peak_skin: f64,
    /// What the link of each part bears, over what it can.
    strain: Vec<f64>,
    pub at: Motion,
    /// All of it, as heavy as it is now.
    pub weighed: Weighed,
    /// The same without what flows.
    dry: Weighed,
    /// The share of each store whose tanks are still there, and which parts were
    /// when that was counted.
    shares: Vec<f64>,
    counted: Vec<bool>,
    /// All that flows as it was weighed last: liquid, gas and warmth of each store,
    /// and what the pipes hold.
    flowed: Vec<f64>,
    /// m/s² that somebody on board feels, in the axes of the ship.
    pub felt: DVec3,
    /// N and N m that the air gave in the last tick, in the axes of the ship, and
    /// Pa outside.
    pub blown: [DVec3; 2],
    pub outside: f64,
    /// What touches the ground besides its feet: a part and a point of it.
    hard: Vec<(usize, DVec3)>,
    touches: Vec<Touch>,
    /// Seconds without motion, and whether it sleeps.
    still: f64,
    pub asleep: bool,
    /// m/s² that pulled at it when it fell asleep, in the axes of simulation.
    pub(crate) slept_pull: DVec3,
    /// Water carries some of it, and so many kg of that go up and down with it.
    pub afloat: bool,
    along: f64,
    /// N s that it gave to water that is too deep for a current of the world.
    pub deep: DVec3,
    /// Points on which it fell asleep and how high the ground was there, and
    /// which of them to look at next.
    bed: Vec<(DVec3, f64)>,
    look: usize,
    /// N s and N m s from outside, in the axes of simulation, about its middle.
    pub push: [DVec3; 2],
    /// kg that have left it through engines and vents since it was built.
    pub gone: f64,
}

/// How a ship was shaken for a moment: N that pushed on all of it and rad/s² by which
/// it was turned, in the axes of simulation.
#[derive(Clone, Copy)]
struct Shaken {
    push: DVec3,
    turn: DVec3,
}

/// How far a leg is out after this share of its time, both from 0 to 1.
fn ease(t: f64) -> f64 {
    t * t * (3. - 2. * t)
}
/// The share of its time after which it is out so far.
fn when(out: f64) -> f64 {
    0.5 - ((1. - 2. * out.clamp(0., 1.)).asin() / 3.).sin()
}

fn plan(motor: &crate::Motor) -> Plan {
    let d = Plan::liquid(
        FLAME.clone(),
        motor.thrust,
        motor.chamber,
        RATIO,
        motor.area,
    );
    match (motor.set, motor.pumped) {
        // Fast valves right at the chamber.
        (Set::Jets, _) => Plan {
            pipes: 0.,
            lag: [0.01; 2],
            valve: 0.01,
            rate: f64::INFINITY,
            feed: 20e5,
            ..d
        },
        (_, false) => Plan { feed: 20e5, ..d },
        // Pumps as those of RL10, which `burn` fitted.
        (_, true) => Plan {
            floor: 0.3,
            ..d.pumped(
                Pump {
                    inertia: 0.25,
                    bottle: 0.3,
                },
                3e5,
            )
        },
    }
}

impl Ship {
    /// Fresh from the works, all tanks full, standing at the origin.
    pub fn new(design: Arc<Design>) -> Self {
        let mut plans: Vec<(crate::Motor, Arc<Plan>)> = vec![];
        let (mut motors, mut legs) = (vec![], vec![]);
        for (part, p) in design.parts.iter().enumerate() {
            match p.kind {
                Kind::Motor(m) => {
                    let like = |a: &crate::Motor| {
                        (a.thrust, a.chamber, a.area, a.set) == (m.thrust, m.chamber, m.area, m.set)
                    };
                    let made = plans
                        .iter()
                        .find(|(a, _)| like(a))
                        .map(|(_, plan)| plan.clone());
                    let plan = made.unwrap_or_else(|| {
                        let new = Arc::new(plan(&m));
                        plans.push((m, new.clone()));
                        new
                    });
                    motors.push(Running {
                        part,
                        set: m.set,
                        plan,
                        engine: Engine::default(),
                        order: 0.,
                        aim: [0.; 2],
                        swung: [0.; 2],
                    });
                }
                Kind::Leg(_) => legs.push(Leg {
                    part,
                    out: 1.,
                    want: 1.,
                    spent: 0.,
                    load: 0.,
                }),
                _ => {}
            }
        }
        let stores = design.stores.iter().enumerate().map(|(i, s)| {
            let (fluid, t) = if s.oxygen {
                (Fluid::oxygen(), 95.)
            } else {
                (Fluid::methane(), 112.)
            };
            let room = |p: &crate::Part| {
                if matches!(p.kind, Kind::Tank { store, .. } if store == i) {
                    p.form.volume()
                } else {
                    0.
                }
            };
            let volume: f64 = design.parts.iter().map(room).sum();
            Tank::new(
                fluid,
                t,
                s.full * s.begins,
                volume * fluid.density(t) / (s.full * s.begins),
                s.pressure,
            )
        });
        let nothing = Weighed {
            mass: 0.,
            centre: DVec3::ZERO,
            inertia: DMat3::ZERO,
            inverse: DMat3::ZERO,
        };
        let mut ship = Self {
            has: vec![true; design.parts.len()],
            stores: stores.collect(),
            motors,
            legs,
            ramp: [0.; 2],
            wheels: DVec3::ZERO,
            wring: DVec3::ZERO,
            hot: vec![FRESH; design.skin.len()],
            peak_skin: FRESH,
            worn: vec![0.; design.skin.len()],
            strain: vec![0.; design.parts.len()],
            at: Motion::default(),
            weighed: nothing,
            dry: nothing,
            shares: vec![],
            counted: vec![],
            flowed: vec![],
            felt: DVec3::ZERO,
            blown: [DVec3::ZERO; 2],
            outside: 0.,
            hard: vec![],
            touches: vec![],
            still: 0.,
            asleep: false,
            slept_pull: DVec3::ZERO,
            afloat: false,
            along: 0.,
            deep: DVec3::ZERO,
            bed: vec![],
            look: 0,
            push: [DVec3::ZERO; 2],
            gone: 0.,
            params: ShipParams::default(),
            drag: 1.,
            design,
        };
        ship.weigh();
        ship.at.p = ship.weighed.centre;
        ship
    }

    /// Rebuilds the ship's tuned design in place from `base` and `p`, keeping
    /// running engines, tank fill fractions, and world position intact.
    pub fn retune(&mut self, base: &Design, p: crate::PartsParams) {
        let old_centre = self.weighed.centre;
        let next = Arc::new(base.tuned(p));
        // Scale liquid, gas and geometric volume together so fill fraction and
        // pressurisation stay unchanged when tank capacity is adjusted.
        for (i, (k, s)) in self.stores.iter_mut().zip(&next.stores).enumerate() {
            let was = self.design.stores[i].full;
            if was > 0. && s.full != was {
                let ratio = s.full / was;
                k.liquid *= ratio;
                k.gas *= ratio;
                k.volume *= ratio;
            }
        }
        let mut plans: Vec<(crate::Motor, Arc<Plan>)> = vec![];
        for m in &mut self.motors {
            let (Kind::Motor(old), Kind::Motor(spec)) =
                (self.design.parts[m.part].kind, next.parts[m.part].kind)
            else {
                continue;
            };
            if old.thrust == spec.thrust {
                continue;
            }
            let like = |a: &crate::Motor| {
                (a.thrust, a.chamber, a.area, a.set)
                    == (spec.thrust, spec.chamber, spec.area, spec.set)
            };
            let made = plans
                .iter()
                .find(|(a, _)| like(a))
                .map(|(_, plan)| plan.clone());
            m.plan = made.unwrap_or_else(|| {
                let new = Arc::new(plan(&spec));
                plans.push((spec, new.clone()));
                new
            });
        }
        self.drag = p.drag;
        self.design = next;
        self.weigh();
        let step = self.at.q * (self.weighed.centre - old_centre);
        self.at.p += step;
        self.at.v += self.at.w.cross(step);
        self.wake();
    }

    /// Weighs all parts anew, after something was joined or lost.
    fn weigh(&mut self) {
        self.count();
        let parts = self
            .design
            .parts
            .iter()
            .zip(&self.has)
            .filter(|(_, has)| **has);
        self.dry = Weighed::sum(parts.map(|(p, _)| Lump::new(p.form, p.turn, p.at, p.mass)));
        self.weighed = self.sum();
        self.remember();
        self.hard = self.design.hard(&self.has);
    }
    /// What each tank holds: its part, its share of the store, and how full it is.
    fn tanks(&self) -> impl Iterator<Item = (usize, usize, f64, f64)> + Clone + '_ {
        let share = |store: usize| self.shares(store);
        self.design
            .parts
            .iter()
            .enumerate()
            .filter(|(i, _)| self.has[*i])
            .filter_map(move |(i, p)| match p.kind {
                Kind::Tank { store, share: s } => {
                    let k = &self.stores[store];
                    let full = k.fluid.density(k.t) * k.volume;
                    Some((i, store, s / share(store), (k.liquid / full).clamp(0., 1.)))
                }
                _ => None,
            })
    }
    /// The share of a store whose tanks are still there.
    pub(crate) fn shares(&self, store: usize) -> f64 {
        self.shares[store]
    }
    fn count(&mut self) {
        self.shares = (0..self.stores.len()).map(|s| self.share_of(s)).collect();
        self.counted.clone_from(&self.has);
    }
    fn share_of(&self, store: usize) -> f64 {
        let one = |(i, p): (usize, &crate::Part)| match p.kind {
            Kind::Tank { store: s, share } if s == store && self.has[i] => share,
            _ => 0.,
        };
        self.design
            .parts
            .iter()
            .enumerate()
            .map(one)
            .sum::<f64>()
            .max(1e-12)
    }
    /// What flows, as lumps where it lies. It stands on the floor of its tank.
    fn liquids(&self) -> impl Iterator<Item = (usize, Lump)> + Clone + '_ {
        let tanks = self.tanks().map(|(i, store, share, full)| {
            let (p, mass) = (&self.design.parts[i], self.stores[store].mass() * share);
            let (form, at) = match p.form {
                Form::Round { below, above, half } if p.turn == DQuat::IDENTITY => {
                    let half2 = half * full.max(0.01);
                    (
                        Form::Round {
                            below,
                            above,
                            half: half2,
                        },
                        p.at - DVec3::Y * (half - half2),
                    )
                }
                form => (form, p.at),
            };
            (i, Lump::new(form, p.turn, at, mass))
        });
        let pipes = self.motors.iter().filter(|m| self.has[m.part]).map(|m| {
            let p = &self.design.parts[m.part];
            (
                m.part,
                Lump::new(
                    Form::Ball(0.1),
                    DQuat::IDENTITY,
                    p.at,
                    m.engine.held(&m.plan),
                ),
            )
        });
        tanks.chain(pipes)
    }
    fn sum(&self) -> Weighed {
        let dry = Lump::from(&self.dry);
        Weighed::sum(std::iter::once(dry).chain(self.liquids().map(|(_, l)| l)))
    }
    /// All that decides what [`Self::liquids`] weigh and where they lie.
    fn flows(&self) -> impl Iterator<Item = f64> + '_ {
        let stores = self.stores.iter().flat_map(|k| [k.liquid, k.gas, k.t]);
        stores.chain(self.motors.iter().map(|m| m.engine.held(&m.plan)))
    }
    fn remember(&mut self) {
        let mut flowed = std::mem::take(&mut self.flowed);
        flowed.clear();
        flowed.extend(self.flows());
        self.flowed = flowed;
    }
    /// Weighs again after something flowed. The hull goes on as it moved, and
    /// its new middle with it.
    fn reweigh(&mut self) {
        if self.counted != self.has {
            self.count();
        } else if self.flows().eq(self.flowed.iter().copied()) {
            return;
        }
        self.remember();
        let old = self.weighed.centre;
        self.weighed = self.sum();
        let step = self.at.q * (self.weighed.centre - old);
        self.at.p += step;
        self.at.v += self.at.w.cross(step);
    }

    /// Where a point of the design is, in the axes of simulation.
    pub fn place(&self, own: DVec3) -> DVec3 {
        self.at.p + self.at.q * (own - self.weighed.centre)
    }
    /// Speed of a point of the design.
    pub fn speed(&self, own: DVec3) -> DVec3 {
        self.at.v + self.at.w.cross(self.at.q * (own - self.weighed.centre))
    }
    /// Puts it so that a point of the design is at `p`, turned by `q`, at rest.
    pub fn put(&mut self, own: DVec3, p: DVec3, q: DQuat) {
        self.at = Motion {
            p: p + q * (self.weighed.centre - own),
            q,
            ..Motion::default()
        };
        self.wake();
    }
    /// The sole of a foot, in the axes of the design.
    pub fn foot(&self, leg: &Leg) -> DVec3 {
        let Kind::Leg(s) = self.design.parts[leg.part].kind else {
            unreachable!("a leg is a leg")
        };
        s.foot + DVec3::Y * (leg.spent.max(s.fold * (1. - leg.out)))
    }
    /// What can touch the ground, in the axes of the design: feet and corners.
    pub fn ends(&self) -> impl Iterator<Item = DVec3> + '_ {
        self.hard.iter().map(|c| c.1).chain(
            self.legs
                .iter()
                .filter(|l| self.has[l.part])
                .map(|l| self.foot(l)),
        )
    }
    /// How far its hull reaches from the middle of mass, m.
    pub fn reach(&self) -> f64 {
        self.ends()
            .map(|p| p.distance(self.weighed.centre))
            .fold(1., f64::max)
    }
    /// The tanks of a set give liquid. After a coast it floats, and pumps would
    /// draw gas.
    pub fn settled(&self, set: Set) -> bool {
        self.drinks(set).all(|i| self.stores[i].settled > 0.99)
    }
    /// Seconds that the landing engines have to push until it does so after a
    /// long coast.
    pub fn settling(&self, set: Set) -> f64 {
        let pull = self.strength(Set::Landing, 0.)[0] / self.weighed.mass;
        if pull <= 0. {
            return 0.;
        }
        self.drinks(set)
            .filter(|&i| !self.design.stores[i].screen)
            .map(|i| {
                let height = 2. * (0.75 * self.stores[i].volume / std::f64::consts::PI).cbrt();
                oxel_vehicle::burn::tank::settling(height, pull)
            })
            .fold(0., f64::max)
    }
    /// Which way the engines of a set push once they push through its middle, in
    /// the axes of the ship. What it carries is never quite between them.
    pub fn line(&self, set: Set) -> DVec3 {
        let (mut sum, mut n, mut swing) = (DVec3::ZERO, 0., 0.);
        for m in self
            .motors
            .iter()
            .filter(|m| m.set == set && self.has[m.part])
        {
            let p = &self.design.parts[m.part];
            if let Kind::Motor(k) = p.kind {
                (sum, n, swing) = (sum + p.at, n + 1., k.swing);
            }
        }
        if n == 0. || swing <= 0. {
            return DVec3::Y;
        }
        let way = self.weighed.centre - sum / n;
        let side = DVec3::new(way.x, 0., way.z);
        (DVec3::Y * way.y.max(1e-3) + side.clamp_length_max(way.y.max(1e-3) * swing.tan()))
            .normalize()
    }
    fn drinks(&self, set: Set) -> impl Iterator<Item = usize> + '_ {
        let from = self
            .motors
            .iter()
            .find(|m| m.set == set && self.has[m.part])
            .map(|m| match self.design.parts[m.part].kind {
                Kind::Motor(k) => k.from,
                _ => unreachable!("a motor is a motor"),
            });
        from.into_iter().flatten()
    }
    /// Moves it to other axes in which all around it lies as before. Asleep it sleeps on.
    pub(crate) fn carry(&mut self, to: Motion) {
        let turn = (to.q * self.at.q.inverse()).normalize();
        for (p, _) in &mut self.bed {
            *p = to.p + turn * (*p - self.at.p);
        }
        self.push = self.push.map(|j| turn * j);
        self.slept_pull = turn * self.slept_pull;
        self.at = to;
    }
    pub fn wake(&mut self) {
        (self.asleep, self.still) = (false, 0.);
    }
    /// kg of what can still burn in a set of stores.
    pub fn fuel(&self, stores: impl IntoIterator<Item = usize>) -> f64 {
        stores.into_iter().map(|i| self.stores[i].liquid).sum()
    }
    /// kg that a set of engines can burn: as long as it has both liquids.
    pub fn burnable(&self, set: Set) -> f64 {
        let from: Vec<usize> = self.drinks(set).collect();
        let flow = self
            .motors
            .iter()
            .find(|m| m.set == set && self.has[m.part])
            .map(|m| m.plan.flow);
        let (&[a, b], Some(flow)) = (&from[..], flow) else {
            return 0.;
        };
        (self.stores[a].liquid / flow[0]).min(self.stores[b].liquid / flow[1]) * (flow[0] + flow[1])
    }
    /// The engines of a set are there and have something to burn. What the last
    /// thousandth of a store gives is mostly gas.
    pub fn ready(&self, set: Set) -> bool {
        let full = |i: usize| self.design.stores[i].full * self.shares(i);
        self.strength(set, 0.)[0] > 0.
            && self
                .drinks(set)
                .all(|i| self.stores[i].liquid > 1e-3 * full(i))
    }
    /// The engines that slow it down for a landing: the large ones, or the small
    /// ones once those have nothing to burn.
    pub fn brakes(&self) -> Set {
        if self.ready(Set::Main) {
            Set::Main
        } else {
            Set::Landing
        }
    }
    /// m/s that all stages together still give in a vacuum, one after the other: the
    /// booster, the large engines and the small ones (Tsiolkovsky 1903). 2 % of what
    /// a set drinks stays in tanks and pipes.
    pub fn reserve(&self) -> f64 {
        const STUCK: f64 = 0.02;
        let (mut mass, mut sum) = (self.weighed.mass, 0.);
        let mut burn = |mass: &mut f64, set: Set, kg: f64| {
            let [thrust, flow] = self.strength(set, 0.);
            if flow > 0. && kg > 0. {
                let left = *mass - (1. - STUCK) * kg;
                sum += thrust / flow * (*mass / left).ln();
                *mass = left;
            }
        };
        let booster = self.burnable(Set::Booster);
        burn(&mut mass, Set::Booster, booster);
        let link = (0..self.has.len()).find(|&i| self.has[i] && self.design.parts[i].stage);
        if let Some(link) = link.filter(|&i| !self.sits_on_top(i)) {
            // All of that stage stays behind, with what is left in it.
            let behind = self.design.behind(link);
            let gone = |i: usize| behind[i] && self.has[i];
            let dry: f64 = (0..self.has.len())
                .filter(|&i| gone(i))
                .map(|i| self.design.parts[i].mass)
                .sum();
            let wet: f64 = self
                .liquids()
                .filter(|(i, _)| gone(*i))
                .map(|(_, l)| l.mass)
                .sum();
            mass -= dry + wet - (1. - STUCK) * booster;
        }
        let main = self.burnable(Set::Main);
        burn(&mut mass, Set::Main, main);
        // Without large engines their stores fill the small ones up.
        let mut small = self.burnable(Set::Landing);
        if self.strength(Set::Main, 0.)[0] <= 0. && small > 0. {
            small += self.fuel(
                self.drinks(Set::Landing)
                    .filter_map(|i| self.design.stores[i].from),
            );
        }
        burn(&mut mass, Set::Landing, small);
        sum
    }
    /// N that a set of engines gives at full thrust into air of this pressure,
    /// and kg/s that it burns.
    pub fn strength(&self, set: Set, outside: f64) -> [f64; 2] {
        let live = self
            .motors
            .iter()
            .filter(|m| m.set == set && self.has[m.part]);
        live.map(|m| {
            let Kind::Motor(k) = self.design.parts[m.part].kind else {
                unreachable!("a motor is a motor")
            };
            let exit = m.plan.nozzle.throat * m.plan.nozzle.area;
            [k.thrust - outside * exit, m.plan.flow[0] + m.plan.flow[1]]
        })
        .fold([0.; 2], |a, b| [a[0] + b[0], a[1] + b[1]])
    }
    pub fn thrust(&self) -> f64 {
        self.motors
            .iter()
            .filter(|m| m.set != Set::Jets)
            .map(|m| m.engine.jet.thrust)
            .sum()
    }

    /// Valves, pumps and flames for a tick. Force and moment about the middle in
    /// the axes of the ship, and what each part pushes.
    fn burn(
        &mut self,
        outside: f64,
        dt: f64,
        loads: &mut Vec<(usize, DVec3, DVec3)>,
    ) -> [DVec3; 2] {
        let (mut force, mut moment) = (DVec3::ZERO, DVec3::ZERO);
        let (middle, spin) = (self.weighed.centre, self.at.q.inverse() * self.at.w);
        let mut lit = [false; 8];
        for m in &mut self.motors {
            if !self.has[m.part] || (m.order <= 0. && m.engine.rests()) {
                continue;
            }
            let part = &self.design.parts[m.part];
            let Kind::Motor(k) = part.kind else {
                unreachable!("a motor is a motor")
            };
            // 15 degrees a second, a guess within what gimbals of pumped engines do.
            for (at, aim) in m.swung.iter_mut().zip(m.aim) {
                let step = 15_f64.to_radians() * dt;
                *at += (aim.clamp(-k.swing, k.swing) - *at).clamp(-step, step);
            }
            m.engine
                .step(&m.plan, &mut self.stores, k.from, m.order, outside, dt);
            if m.engine.lit {
                for s in k.from {
                    lit[s] = true;
                }
            }
            let flow = m.engine.jet.flow;
            self.gone += flow * dt;
            let way =
                DQuat::from_rotation_x(m.swung[0]) * DQuat::from_rotation_z(m.swung[1]) * k.way;
            let push = way * m.engine.jet.thrust;
            let arm = part.at - middle;
            // What leaves takes its share of the spin along, which calms it.
            let drag = -arm.cross(spin.cross(arm)) * flow;
            loads.push((m.part, part.at, push));
            force += push;
            moment += arm.cross(push) + drag;
        }
        let pull = self.felt.y;
        let refill = self.params.refill;
        for i in 0..self.stores.len() {
            let store = self.design.stores[i];
            let wet = store.from.map_or(0., |f| self.stores[f].wet());
            if let Some(from) = store.from {
                // Pumps fill the small tanks up while the large ones give liquid.
                let short = store.full * self.shares(i) - self.stores[i].liquid;
                let come = short.min(refill * dt).min(self.stores[from].liquid)
                    * f64::from(u8::from(wet > 0.99));
                if come > 0. {
                    self.stores[i].liquid += come;
                    self.stores[from].liquid -= come;
                }
            }
            let k = &mut self.stores[i];
            self.gone += k.step(dt, lit[i]);
            if store.screen {
                k.settled = 1.
            } else {
                k.slosh(pull, dt)
            }
        }
        [force, moment]
    }

    /// Air on the skin, in the axes of the ship.
    fn fly(
        &mut self,
        around: &Around,
        dt: f64,
        loads: &mut Vec<(usize, DVec3, DVec3)>,
    ) -> [DVec3; 2] {
        let back = self.at.q.inverse();
        let (wind, spin) = (back * (around.wind - self.at.v), back * self.at.w);
        let stream = Stream::new(around.air, wind.length(), self.design.width, around.nose);
        let (mut force, mut moment) = (DVec3::ZERO, DVec3::ZERO);
        for (i, piece) in self.design.skin.iter().enumerate() {
            if !self.has[piece.part] || piece.under.is_some_and(|u| self.has[u]) {
                continue;
            }
            let Some(stream) = &stream else {
                self.hot[i] = skin::cool(piece, self.hot[i], dt);
                continue;
            };
            let arm = piece.at - self.weighed.centre;
            let (push, facing) = stream.push(piece, wind - spin.cross(arm));
            let push = push * self.drag;
            self.hot[i] = stream.warm(piece, facing, self.hot[i], dt);
            self.peak_skin = self.peak_skin.max(self.hot[i]);
            loads.push((piece.part, piece.at, push));
            force += push;
            moment += arm.cross(push);
        }
        [force, moment]
    }

    /// One step of at most 1/60 s, as far as its engines allow.
    pub fn tick(&mut self, around: &Around, mut feet: Option<&mut Footing>, dt: f64) -> Vec<Event> {
        let mut events = vec![];
        if self.asleep {
            if !self.disturbed(feet.as_deref(), (around.pull)(self.at.p)) {
                return events;
            }
            self.wake();
        }
        self.unfold(dt);
        let mut loads = vec![];
        let [f1, m1] = self.burn(around.air.pressure, dt, &mut loads);
        let [f2, m2] = self.fly(around, dt, &mut loads);
        (self.blown, self.outside) = ([f2, m2], around.air.pressure);
        self.reweigh();
        let (mut force, mut moment) = (f1 + f2, m1 + m2);
        let before = self.at;
        let mut pull = (around.pull)(self.at.p);
        let swum = feet
            .as_deref()
            .and_then(|f| self.swim(f, pull, self.at.q * force, self.along, dt));
        if let (Some(s), Some(feet)) = (&swum, feet.as_deref_mut()) {
            let back = self.at.q.inverse();
            (force, moment) = (force + back * s.force, moment + back * s.moment);
            loads.extend(s.loads.iter().map(|&(part, at, f)| (part, at, back * f)));
            self.shove(feet, s);
            if self.along == 0. && s.along > 0. && before.v.y < -0.1 {
                events.push(Event::Touched {
                    part: s.loads[0].0,
                    down: -before.v.y,
                    along: before.v.x.hypot(before.v.z),
                });
            }
        }
        (self.afloat, self.along) = (swum.is_some(), swum.map_or(0., |s| s.along));
        let mut hits = DVec3::ZERO;
        let near = feet.as_ref().is_some_and(|f| {
            let gap = f.below(self.at.p).gap;
            gap < self.reach() * 1.5 + self.at.v.length() * dt + 1.
        });
        if !near {
            self.touches.clear();
        }
        let n = if near {
            (dt / self.params.fine - 1e-6).ceil().max(1.) as usize
        } else {
            1
        };
        let h = dt / n as f64;
        if near {
            let feet = feet.as_deref_mut().expect("it is near something");
            self.find(feet, pull.length(), dt);
        }
        let push = std::mem::take(&mut self.push);
        self.at.v += push[0] / self.weighed.mass;
        let knock = self.answers().inverse * push[1];
        self.at.w += knock;
        // Links feel each substep of a contact by itself. Over a longer step a short
        // blow would come out weaker.
        let bundle = self.held();
        let mut worst = None;
        // The turning ground bends every path the same way.
        let bend = DQuat::from_scaled_axis(around.spin * -h);
        let mut fastest = [0_f64; 2];
        for i in 0..n {
            let accel = self.at.q * force / self.weighed.mass;
            let mut hit = DVec3::ZERO;
            let spun = self.at.w;
            let mut v = bend * (self.at.v + (pull + accel) * (h / 2.));
            let mut w = self.turn(moment, around.spin, h);
            if near {
                let feet = feet.as_deref_mut().expect("it is near something");
                if i > 0 {
                    self.follow(feet);
                }
                let answers = self.answers();
                let v0 = v;
                solve(&mut self.touches, &answers, &mut v, &mut w, h);
                hit = (v - v0) * self.weighed.mass;
                hits += hit;
                self.crush(v, w, h);
            }
            fastest = [fastest[0].max(v.length()), fastest[1].max(w.length())];
            // What it holds of spin stays, and its wheels carry some of that.
            let w = w.clamp_length_max(WHIRL);
            let held = self.inertia(self.at.q) * (w + around.spin) + self.at.q * self.wheels;
            let spin = |q: DQuat| self.eased(q) * (held - q * self.wheels) - around.spin;
            let (q, w) = tumble(self.at.q.to_array(), w.to_array(), h, |q| {
                spin(DQuat::from_array(q)).to_array()
            });
            (self.at.w, self.at.q) = (w.into(), DQuat::from_array(q));
            self.at.p += v * h;
            pull = (around.pull)(self.at.p);
            self.at.v = bend * v + (pull + accel) * (h / 2.);
            if !self.touches.is_empty() {
                let shaken = Shaken {
                    push: self.at.q * force + (hit + push[0] / n as f64) / h,
                    turn: (self.at.w - spun) / h + knock / dt,
                };
                self.judge(&bundle, &loads, shaken, h, &mut worst);
            }
        }
        let outer = self.at.q * force * dt + hits + push[0];
        self.felt = self.at.q.inverse() * outer / (self.weighed.mass * dt);
        if let Some(feet) = feet.filter(|_| near || self.afloat) {
            self.report(&mut events, feet, before);
            self.doze(fastest, &mut events, feet, pull.length(), dt);
        }
        self.slept_pull = pull;
        if self.touches.is_empty() {
            let shaken = Shaken {
                push: outer / dt,
                turn: (self.at.w - before.w) / dt,
            };
            self.judge(&bundle, &loads, shaken, dt, &mut worst);
        }
        // One at a time: once it is off, the others bear less.
        if let Some((part, load)) = worst {
            events.push(Event::Torn { part, load });
        }
        self.scorch(dt, &mut events);
        events
    }
    /// Its inertia in the axes of simulation when it is turned by `q`.
    pub(crate) fn inertia(&self, q: DQuat) -> DMat3 {
        let r = DMat3::from_quat(q);
        r * self.weighed.inertia * r.transpose()
    }
    /// The inverse of that.
    fn eased(&self, q: DQuat) -> DMat3 {
        let r = DMat3::from_quat(q);
        r * self.weighed.inverse * r.transpose()
    }
    fn answers(&self) -> Answers {
        Answers {
            light: 1. / self.weighed.mass,
            inverse: self.eased(self.at.q),
        }
    }
    /// Its spin after a moment has acted for `h`. The wheels take the opposite of
    /// what they give the ship.
    fn turn(&mut self, moment: DVec3, axes: DVec3, h: f64) -> DVec3 {
        let torque = self.held_by_wheels(h);
        // Seen from axes that turn, a steady spin turns the other way.
        let own = self.inertia(self.at.q) * (self.at.w + axes);
        let own = DQuat::from_scaled_axis(axes * -h) * own + self.at.q * (moment + torque) * h;
        self.answers().inverse * own - axes
    }
    /// N m that the wheels give, as far as they can take it.
    fn held_by_wheels(&mut self, h: f64) -> DVec3 {
        let mut given = DVec3::ZERO;
        for (i, p) in self.design.parts.iter().enumerate() {
            if let (Kind::Wheels { torque, hold }, true) = (p.kind, self.has[i]) {
                let want = self
                    .wring
                    .clamp(DVec3::splat(-torque), DVec3::splat(torque));
                let next = (self.wheels - want * h).clamp(DVec3::splat(-hold), DVec3::splat(hold));
                given = (self.wheels - next) / h;
                self.wheels = next;
            }
        }
        given
    }
    /// Legs and the ramp move by motors. A leg starts and ends gently.
    fn unfold(&mut self, dt: f64) {
        let (leg_step, ramp_step) = (dt / self.params.legs, dt / self.params.ramp);
        for leg in &mut self.legs {
            // A leg that stands on something stays as it is.
            if leg.load == 0. && leg.out != leg.want {
                // How far through its time it is says all, so any step does the same.
                let (now, end) = (when(leg.out), when(leg.want));
                leg.out = if (end - now).abs() <= leg_step {
                    leg.want
                } else {
                    ease(now + leg_step * (end - now).signum())
                };
            }
        }
        self.ramp[0] += (self.ramp[1] - self.ramp[0]).clamp(-ramp_step, ramp_step);
    }

    fn soles(&self) -> impl Iterator<Item = Sole> + '_ {
        let count = self.legs.iter().filter(|l| self.has[l.part]).count().max(1) as f64;
        let share = self.weighed.mass / count;
        let feet = self
            .legs
            .iter()
            .enumerate()
            .filter(|(_, l)| self.has[l.part])
            .map(move |(k, l)| {
                let Kind::Leg(s) = self.design.parts[l.part].kind else {
                    unreachable!("a leg is a leg")
                };
                // It gives 1 cm before it yields, and hardly springs back: a crushed
                // honeycomb does not. Neither has a source for this leg.
                let stiff = s.force / 0.01;
                // A folded one gives way in its hinges as well. Only a strut that has no
                // stroke left stands like a pole.
                let free = l.spent < s.stroke;
                Sole {
                    part: l.part,
                    leg: Some(k),
                    at: self.place(self.foot(l)),
                    radius: s.radius,
                    stiff,
                    damp: 1.6 * (stiff * share).sqrt(),
                    most: if free { s.force } else { f64::INFINITY },
                }
            });
        let hard = self.hard.iter().map(move |&(part, own)| {
            // A hull that gives 2 cm on one corner under its weight on the Earth, where it
            // was built. It is as stiff on the Moon.
            let stiff = self.weighed.mass * STANDARD_GRAVITY / 0.02;
            Sole {
                part,
                leg: None,
                at: self.place(own),
                radius: 0.3,
                stiff,
                damp: 1.6 * (stiff * self.weighed.mass).sqrt(),
                most: f64::INFINITY,
            }
        });
        feet.chain(hard)
    }
    /// Which soles touch in this tick, where `g` m/s² pull it down.
    fn find(&mut self, feet: &Footing, g: f64, dt: f64) {
        let ahead = self.at.v * dt;
        let found: Vec<Touch> = self
            .soles()
            .filter_map(|s| {
                // Those that will touch before the tick is over count too.
                let sole = Sole {
                    at: s.at + ahead.min(DVec3::ZERO),
                    ..s
                };
                let mut t = Touch::new(sole, self.at.p, feet, dt)?;
                if sole.at != s.at {
                    t.follow(s, self.at.p, feet);
                }
                Some(t)
            })
            .collect();
        let load = self.weighed.mass * g / found.len().max(1) as f64;
        let old = std::mem::replace(&mut self.touches, found);
        for t in &mut self.touches {
            let last = old
                .iter()
                .find(|o| o.part == t.part && o.leg == t.leg && o.leg.is_some());
            let down = t.closing(self.at.v, self.at.w).max(0.) * dt;
            t.ask(last.map_or(load, Touch::load), down, feet, last);
            if let Some(o) = last {
                t.remember(o);
            }
        }
    }
    fn follow(&mut self, feet: &Footing) {
        let mut touches = std::mem::take(&mut self.touches);
        let soles: Vec<Sole> = self.soles().collect();
        for t in &mut touches {
            if let Some(s) = soles
                .iter()
                .filter(|s| s.part == t.part && s.leg == t.leg)
                .min_by(|a, b| {
                    t.apart(a.at - self.at.p)
                        .total_cmp(&t.apart(b.at - self.at.p))
                })
            {
                t.follow(*s, self.at.p, feet);
            }
        }
        self.touches = touches;
    }
    /// Struts that press as hard as they can get shorter instead.
    fn crush(&mut self, v: DVec3, w: DVec3, h: f64) {
        for t in &self.touches {
            if let Some(k) = t.leg.filter(|_| t.gives_way(h)) {
                let leg = &mut self.legs[k];
                // What a folded one gives way by is not its stroke.
                if leg.out < 0.99 {
                    continue;
                }
                let Kind::Leg(s) = self.design.parts[leg.part].kind else {
                    unreachable!("a leg is a leg")
                };
                leg.spent = (leg.spent + t.closing(v, w).max(0.) * h / t.steep()).min(s.stroke);
            }
        }
    }
    fn report(&mut self, events: &mut Vec<Event>, feet: &mut Footing, before: Motion) {
        let mut now = vec![0.; self.legs.len()];
        for t in &self.touches {
            t.book(feet);
            if let Some(k) = t.leg {
                now[k] = t.load();
                let v = before.v + before.w.cross(t.arm());
                if self.legs[k].load == 0. && now[k] > 0. && v.y < -0.1 {
                    events.push(Event::Touched {
                        part: t.part,
                        down: -v.y,
                        along: v.x.hypot(v.z),
                    });
                }
            }
        }
        for (leg, load) in self.legs.iter_mut().zip(now) {
            leg.load = load;
        }
    }

    /// Falls asleep after a second at rest, on the ground or in water, with
    /// everything off. Where `g` m/s² is weak, who swims bobs more slowly, as the root of
    /// it, and has to be as much slower and still for longer. It would sleep on the crest
    /// otherwise.
    fn doze(
        &mut self,
        fastest: [f64; 2],
        events: &mut Vec<Event>,
        feet: &Footing,
        g: f64,
        dt: f64,
    ) {
        // Pumps that still run down do no harm.
        let off =
            |m: &Running| m.order <= 0. && m.engine.flow == [0.; 2] && m.engine.open == [0.; 2];
        let quiet = self.motors.iter().all(|m| off(m) || !self.has[m.part])
            && self.ramp[0] == self.ramp[1]
            && self.wring == DVec3::ZERO
            && (self.lies() || self.afloat);
        let swims = !self.lies() && self.afloat;
        let slower = if swims {
            (STANDARD_GRAVITY / g.max(1e-3)).sqrt()
        } else {
            1.
        };
        let still = if swims {
            [self.params.drift_speed, self.params.drift_spin].map(|most| most / slower)
        } else {
            [self.params.still_speed, self.params.still_spin]
        };
        if !quiet || fastest[0] > still[0] || fastest[1] > still[1] {
            self.still = 0.;
            return;
        }
        self.still += dt;
        if self.still >= slower {
            self.asleep = true;
            (self.at.v, self.at.w) = (DVec3::ZERO, DVec3::ZERO);
            let on = self
                .touches
                .iter()
                .filter(|t| t.load() > 0.)
                .map(|t| self.at.p + t.arm());
            self.bed = on.map(|p| (p, feet.below(p).height)).collect();
            if self.bed.is_empty() {
                self.bed.push((self.at.p, feet.over(self.at.p)));
            }
            events.push(Event::Rests);
        }
    }
    /// It touches the ground.
    pub fn lies(&self) -> bool {
        self.touches.iter().any(|t| t.load() > 0.)
    }
    /// Falls asleep at once, where nobody looks.
    pub fn sleep(&mut self) {
        (self.asleep, self.at.v, self.at.w) = (true, DVec3::ZERO, DVec3::ZERO);
        self.bed.clear();
    }
    /// Another weight than the one it fell asleep with, m/s², presses it deeper or lets
    /// it rise.
    pub(crate) fn weighs_else(&self, pull: DVec3) -> bool {
        (pull - self.slept_pull).length() > HEAVIER
    }
    /// Whether an order, a push, another weight or the ground under it wakes it. Each
    /// tick looks at one point.
    pub(crate) fn disturbed(&mut self, feet: Option<&Footing>, pull: DVec3) -> bool {
        // A leg that something stands on cannot follow, and one that would fold under a
        // ship on the ground waits until that has left it.
        let lies = self.lies();
        let moves = |l: &Leg| {
            self.has[l.part] && l.want != l.out && l.load == 0. && !(lies && l.want < l.out)
        };
        let told = self.motors.iter().any(|m| m.order > 0. && self.has[m.part])
            || self.push != [DVec3::ZERO; 2]
            || self.ramp[0] != self.ramp[1]
            || self.wring != DVec3::ZERO
            || self.weighs_else(pull)
            || self.legs.iter().any(moves);
        let Some(feet) = feet else { return true };
        if told || self.bed.is_empty() {
            return told;
        }
        self.look = (self.look + 1) % self.bed.len();
        let (at, height) = self.bed[self.look];
        if !lies {
            return (feet.over(at) - height).abs() > self.params.ripple;
        }
        (feet.below(at).height - height).abs() > 1e-3
    }

    /// All that its links hold: each part and what is in it, where, and its kg.
    fn held(&self) -> Vec<(usize, DVec3, f64)> {
        let parts = self.design.parts.iter().enumerate();
        parts
            .filter(|(i, _)| self.has[*i])
            .map(|(i, p)| (i, p.at, p.mass))
            .chain(self.liquids().map(|(i, l)| (i, l.at, l.mass)))
            .collect()
    }
    /// What every link had to bear in the last `dt` seconds: what it takes to move all
    /// behind it as they moved, less what pushed them there. `worst` is the link that
    /// was closest to its end, and how much it bore over what it can.
    fn judge(
        &mut self,
        held: &[(usize, DVec3, f64)],
        loads: &[(usize, DVec3, DVec3)],
        shaken: Shaken,
        dt: f64,
        worst: &mut Option<(usize, f64)>,
    ) {
        let back = self.at.q.inverse();
        let felt = back * shaken.push / self.weighed.mass;
        let turning = back * shaken.turn;
        let spin = back * self.at.w;
        let needs = |at: DVec3| {
            let r = at - self.weighed.centre;
            felt + turning.cross(r) + spin.cross(spin.cross(r))
        };
        let parts = &self.design.parts;
        let mut bears = vec![[DVec3::ZERO; 2]; parts.len()];
        let mut add = |i: usize, at: DVec3, f: DVec3| {
            bears[i][0] += f;
            bears[i][1] += (at - parts[i].at).cross(f);
        };
        for &(i, at, mass) in held {
            add(i, at, needs(at) * mass);
        }
        for &(i, at, push) in loads {
            add(i, at, -push);
        }
        for t in &self.touches {
            let at = self.weighed.centre + back * t.arm();
            add(t.part, at, -(back * t.impulse()) / dt);
        }
        // From the tips to the trunk.
        let follows = 1. - (-dt / self.params.bends).exp();
        for i in (1..parts.len()).rev().filter(|i| self.has[*i]) {
            // What a piece itself hung on is gone.
            let Some(on) = parts[i].on.filter(|on| self.has[*on]) else {
                continue;
            };
            let [f, m] = bears[i];
            let [most, twist] = parts[i].bears;
            let now = (f.length() / most).max(m.length() / twist);
            self.strain[i] += (now - self.strain[i]) * follows;
            let over = self.strain[i];
            if over > 1. && worst.is_none_or(|w| over > w.1) {
                *worst = Some((i, over));
            }
            bears[on][0] += f;
            bears[on][1] += m + (parts[i].at - parts[on].at).cross(f);
        }
    }
    /// Skin above its limit is gone in some seconds, twice as fast 100 K hotter.
    /// How fast is a guess.
    fn scorch(&mut self, dt: f64, events: &mut Vec<Event>) {
        for (i, piece) in self
            .design
            .skin
            .iter()
            .enumerate()
            .filter(|(_, p)| self.has[p.part])
        {
            let over = self.hot[i] - piece.cover.limit;
            if over > 0. && self.worn[i] < 1. {
                self.worn[i] += dt / 20. * (over / 100.).exp2();
                if self.worn[i] >= 1. {
                    events.push(Event::Burnt { part: piece.part });
                }
            }
        }
    }

    /// Cuts the link of a part. What hangs on it flies on by itself with the
    /// speed that it has there, and takes what its tanks hold along.
    pub fn cut(&mut self, part: usize) -> Option<Self> {
        if part == 0 || !self.has[part] {
            return None;
        }
        let behind = self.design.behind(part);
        if self.has.iter().zip(&behind).all(|(has, off)| !has || *off) {
            return None;
        }
        // Somebody may have taken parts off since.
        self.count();
        let mut other = self.clone();
        let before: Vec<f64> = (0..self.stores.len()).map(|s| self.shares(s)).collect();
        for i in 0..self.has.len() {
            other.has[i] = self.has[i] && behind[i];
            self.has[i] &= !behind[i];
        }
        for ship in [&mut *self, &mut other] {
            ship.count();
            for s in 0..ship.stores.len() {
                let share = ship.shares(s) / before[s];
                let k = &mut ship.stores[s];
                k.liquid *= share;
                k.gas *= share;
                k.volume *= share.max(1e-9);
            }
            if !ship
                .design
                .parts
                .iter()
                .zip(&ship.has)
                .any(|(p, has)| *has && matches!(p.kind, Kind::Wheels { .. }))
            {
                ship.wheels = DVec3::ZERO;
            }
            for m in ship.motors.iter_mut().filter(|m| !ship.has[m.part]) {
                (m.order, m.engine) = (0., Engine::default());
            }
            let old = ship.weighed.centre;
            ship.weigh();
            let step = ship.at.q * (ship.weighed.centre - old);
            ship.at.p += step;
            ship.at.v += ship.at.w.cross(step);
            ship.touches.clear();
            ship.wake();
        }
        // Nobody gives it orders any more.
        (other.gone, other.deep, other.wring, other.ramp[1]) =
            (0., DVec3::ZERO, DVec3::ZERO, other.ramp[0]);
        for m in &mut other.motors {
            (m.order, m.aim) = (0., [0.; 2]);
        }
        Some(other)
    }
    /// How many times it can still let go of something.
    pub fn stages(&self) -> usize {
        self.has
            .iter()
            .zip(&self.design.parts)
            .filter(|(has, p)| **has && p.stage)
            .count()
    }
    /// Lets go of the next stage. Its engines are shut first, or what is left of their
    /// thrust would drive an empty booster into the ship. Springs then push the two
    /// apart: what hung below goes back, and what sat on top goes ahead.
    pub fn drop_stage(&mut self) -> Option<Self> {
        let link = (0..self.has.len()).find(|&i| self.has[i] && self.design.parts[i].stage)?;
        let mut other = self.cut(link)?;
        other.shut();
        let at = self.place(self.design.parts[link].at);
        let (a, b) = (self.weighed.mass, other.weighed.mass);
        let way = if self.sits_on_top(link) {
            DVec3::NEG_Y
        } else {
            DVec3::Y
        };
        let push = self.at.q * way * (self.params.apart * a * b / (a + b));
        self.hit(at, push);
        other.hit(at, -push);
        Some(other)
    }
    /// A part lies ahead of what it hangs on, not below it.
    fn sits_on_top(&self, part: usize) -> bool {
        let parts = &self.design.parts;
        parts[part]
            .on
            .is_some_and(|on| parts[part].at.y > parts[on].at.y)
    }
    /// Closes the valves at the tanks. What the pipes held runs back.
    fn shut(&mut self) {
        for m in self.motors.iter_mut().filter(|m| self.has[m.part]) {
            let Kind::Motor(k) = self.design.parts[m.part].kind else {
                unreachable!("a motor is a motor")
            };
            let (held, flow) = (m.engine.held(&m.plan), m.plan.flow);
            for (store, flow_of) in k.from.into_iter().zip(flow) {
                self.stores[store].liquid += held * flow_of / (flow[0] + flow[1]);
            }
            (m.order, m.engine) = (0., Engine::default());
        }
        self.reweigh();
    }
    /// An impulse in N s at a point, all in the axes of simulation.
    pub fn hit(&mut self, at: DVec3, push: DVec3) {
        self.at.v += push / self.weighed.mass;
        self.at.w += self.answers().inverse * (at - self.at.p).cross(push);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Globe, Shape, Stand, VACUUM};
    use oxel_systems::ground::{Contact, Ground, Surface};

    /// Flat rock.
    struct Rock;
    impl Ground for Rock {
        fn sample(&self, _: f64, _: f64) -> Surface {
            Surface::default()
        }
        fn height(&self, _: f64, _: f64) -> f64 {
            0.
        }
        fn apply(&mut self, _: Contact) {}
    }
    /// A light lander with its legs out or folded, on its way down to that, m/s.
    fn falls(down: f64, legs: f64) -> (Ship, Stand) {
        let globe = Globe::new(
            0,
            Shape {
                radius: 6.4e9,
                flat: 0.,
            },
        );
        let mut pad = globe.place(DVec3::new(0.6, 0.5, 0.62).normalize() * 6.4e9);
        pad.local[1] = 0.;
        let mut s = Ship::new(Arc::new(Design::lander()));
        for k in &mut s.stores {
            k.liquid *= 0.1;
        }
        s.weigh();
        for leg in &mut s.legs {
            (leg.out, leg.want) = (legs, legs);
        }
        let low = s.legs.iter().map(|l| s.foot(l).y).fold(1., f64::min);
        s.put(DVec3::Y * low, DVec3::Y * 0.05, DQuat::IDENTITY);
        s.at.v = DVec3::NEG_Y * down;
        (s, Stand::new(globe.chart(pad.chart), pad))
    }
    fn tick(s: &mut Ship, stand: Stand, dt: f64) -> Vec<Event> {
        let around = Around {
            pull: &|_| DVec3::NEG_Y * 1.62,
            spin: DVec3::ZERO,
            air: VACUUM,
            nose: 0.,
            wind: DVec3::ZERO,
        };
        let mut feet = Footing {
            ground: &mut Rock,
            stand,
            origin: stand.anchor.on(0),
        };
        s.tick(&around, Some(&mut feet), dt)
    }

    /// A blow lasts some milliseconds. Averaged over a frame it came out weaker the
    /// longer the frame was.
    #[test]
    fn a_blow_strains_a_ship_as_much_at_any_step() {
        let all = [15., 30., 60., 144., 240.].map(|rate: f64| {
            let (mut s, stand) = falls(6.5, 1.);
            let mut worst = 0_f64;
            for _ in 0..(1.5 * rate) as usize {
                // What tears is not cut, so that all of them bear the same.
                for e in tick(&mut s, stand, 1. / rate) {
                    if let Event::Torn { load, .. } = e {
                        worst = worst.max(load);
                    }
                }
                worst = s.strain.iter().copied().fold(worst, f64::max);
            }
            worst
        });
        let (low, high) = (
            all.iter().copied().fold(f64::MAX, f64::min),
            all.iter().copied().fold(0., f64::max),
        );
        assert!(low > 0.3 && high / low < 1.1, "{all:?}");
    }
    /// A frame that takes twice as long does not make a foot twice as light.
    #[test]
    fn a_foot_bears_the_same_when_frames_are_uneven() {
        let (mut s, stand) = falls(0.3, 1.);
        for _ in 0..60 {
            tick(&mut s, stand, 1. / 60.);
        }
        let weight = s.weighed.mass * 1.62;
        for i in 0..40 {
            tick(&mut s, stand, if i % 2 == 0 { 1. / 60. } else { 1. / 240. });
            let load: f64 = s.touches.iter().map(Touch::load).sum();
            assert!((load / weight - 1.).abs() < 0.1, "{load} N of {weight}");
        }
    }
    /// Folded legs give way at their force. They stood like poles that nothing bends.
    #[test]
    fn folded_legs_are_no_poles() {
        let (mut s, stand) = falls(3., 0.);
        let Kind::Leg(strut) = s.design.parts[s.legs[0].part].kind else {
            panic!("a leg is a leg")
        };
        let mut most = 0_f64;
        for _ in 0..60 {
            tick(&mut s, stand, 1. / 60.);
            most = s.legs.iter().map(|l| l.load).fold(most, f64::max);
        }
        assert!(most > 0. && most <= strut.force * 1.001, "{most} N");
        assert!(s.legs.iter().all(|l| l.spent == 0.));
    }
    /// It is weighed again only when something flowed, and then as before.
    #[test]
    fn a_ship_knows_when_to_weigh_itself() {
        let (mut s, stand) = falls(0., 1.);
        s.stores[0].liquid *= 0.5;
        tick(&mut s, stand, 1. / 60.);
        assert!((s.sum().mass - s.weighed.mass).abs() < 1e-9);
        s.motors.iter_mut().for_each(|m| m.order = 0.5);
        for _ in 0..30 {
            tick(&mut s, stand, 1. / 60.);
            assert_eq!(s.sum().mass, s.weighed.mass);
        }
        let tank = s.design.parts.iter().position(|p| p.name == "oxygen tank");
        s.has[tank.expect("it has one")] = false;
        tick(&mut s, stand, 1. / 60.);
        assert!((s.shares(0) - 0.75).abs() < 1e-12);
        assert_eq!(s.sum().mass, s.weighed.mass);
    }
}
