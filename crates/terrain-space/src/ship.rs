//! A ship as it is at one moment: what is still joined to it, what its tanks
//! hold, how it moves. One rigid body whose mass, middle and inertia follow
//! what it burns. After each tick every link knows what it had to bear, and
//! tears off when that was too much.
use crate::{
    Design, Form, Kind, Lump, Set, Weighed,
    skin::{self, Stream},
    touch::{Answers, Footing, Sole, Touch, solve},
};
use glam::{DMat3, DQuat, DVec3};
use std::sync::{Arc, LazyLock};
use terrain_burn::{
    engine::{Design as Plan, Engine, Pump},
    gas::{Gas, METHANE, OXYGEN},
    table::Table,
    tank::{Fluid, Tank},
};
use terrain_systems::{Air, GRAVITY, tumble};

/// What methane and oxygen give when they burn. Made once, in some 50 ms.
static FLAME: LazyLock<Arc<Table>> =
    LazyLock::new(|| Arc::new(Table::pair(&Gas::nasa(), METHANE, OXYGEN)));
/// kg of oxygen for each kg of methane.
const RATIO: f64 = 3.5;
/// Longest step of a contact, s. A step near the ground is split into these.
const FINE: f64 = 1. / 240.;
/// Seconds until a link feels a load. A frame of some metres rings 10 to 30
/// times a second, and a blow much shorter than that does not reach its joints.
const BENDS: f64 = 0.01;
/// kg/s that pumps move from the main tanks to the small ones.
const REFILL: f64 = 40.;
/// Slower than this for a second, a ship on the ground falls asleep.
const STILL: [f64; 2] = [0.004, 0.0015];
/// The same in water, where it goes on drifting for long, and how much a level
/// has to change to wake it, m.
const DRIFTS: [f64; 2] = [0.03, 0.01];
const RIPPLE: f64 = 0.02;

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
    /// What the link of each part bears, over what it can.
    strain: Vec<f64>,
    pub at: Motion,
    /// All of it, as heavy as it is now.
    pub weighed: Weighed,
    /// The same without what flows.
    dry: Weighed,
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
            hot: vec![290.; design.skin.len()],
            worn: vec![0.; design.skin.len()],
            strain: vec![0.; design.parts.len()],
            at: Motion::default(),
            weighed: nothing,
            dry: nothing,
            felt: DVec3::ZERO,
            blown: [DVec3::ZERO; 2],
            outside: 0.,
            hard: vec![],
            touches: vec![],
            still: 0.,
            asleep: false,
            afloat: false,
            along: 0.,
            deep: DVec3::ZERO,
            bed: vec![],
            look: 0,
            push: [DVec3::ZERO; 2],
            gone: 0.,
            design,
        };
        ship.weigh();
        ship.at.p = ship.weighed.centre;
        ship
    }

    /// Weighs all parts anew, after something was joined or lost.
    fn weigh(&mut self) {
        let parts = self
            .design
            .parts
            .iter()
            .zip(&self.has)
            .filter(|(_, has)| **has);
        self.dry = Weighed::sum(parts.map(|(p, _)| Lump::new(p.form, p.turn, p.at, p.mass)));
        self.weighed = self.sum();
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
    fn shares(&self, store: usize) -> f64 {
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
    /// Weighs again after something flowed. The hull goes on as it moved, and
    /// its new middle with it.
    fn reweigh(&mut self) {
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
                terrain_burn::tank::settling(height, pull)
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
    pub fn wake(&mut self) {
        (self.asleep, self.still) = (false, 0.);
    }
    /// kg of what can still burn in a set of stores.
    pub fn fuel(&self, stores: impl IntoIterator<Item = usize>) -> f64 {
        stores.into_iter().map(|i| self.stores[i].liquid).sum()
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
        for i in 0..self.stores.len() {
            let store = self.design.stores[i];
            let wet = store.from.map_or(0., |f| self.stores[f].wet());
            if let Some(from) = store.from {
                // Pumps fill the small tanks up while the large ones give liquid.
                let short = store.full - self.stores[i].liquid;
                let come = short.min(REFILL * dt).min(self.stores[from].liquid)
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
            self.hot[i] = stream.warm(piece, facing, self.hot[i], dt);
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
            if !self.disturbed(feet.as_deref()) {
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
            (dt / FINE - 1e-6).ceil().max(1.) as usize
        } else {
            1
        };
        let h = dt / n as f64;
        if near {
            let feet = feet.as_deref_mut().expect("it is near something");
            self.find(feet, dt);
        }
        let push = std::mem::take(&mut self.push);
        self.at.v += push[0] / self.weighed.mass;
        self.at.w += self.answers().inverse * push[1];
        // The turning ground bends every path the same way.
        let bend = DQuat::from_scaled_axis(around.spin * -h);
        let mut fastest = [0_f64; 2];
        for i in 0..n {
            let accel = self.at.q * force / self.weighed.mass;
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
                hits += (v - v0) * self.weighed.mass;
                self.crush(v, w, h);
            }
            fastest = [fastest[0].max(v.length()), fastest[1].max(w.length())];
            // What it holds of spin stays, and its wheels carry some of that.
            let w = w.clamp_length_max(WHIRL);
            let held = self.inertia(self.at.q) * (w + around.spin) + self.at.q * self.wheels;
            let spin =
                |q: DQuat| self.inertia(q).inverse() * (held - q * self.wheels) - around.spin;
            let (q, w) = tumble(self.at.q.to_array(), w.to_array(), h, |q| {
                spin(DQuat::from_array(q)).to_array()
            });
            (self.at.w, self.at.q) = (w.into(), DQuat::from_array(q));
            self.at.p += v * h;
            pull = (around.pull)(self.at.p);
            self.at.v = bend * v + (pull + accel) * (h / 2.);
        }
        let outer = self.at.q * force * dt + hits + push[0];
        self.felt = self.at.q.inverse() * outer / (self.weighed.mass * dt);
        if let Some(feet) = feet.filter(|_| near || self.afloat) {
            self.report(&mut events, feet, &mut loads, before, dt);
            self.doze(fastest, &mut events, feet, dt);
        }
        self.judge(&loads, before, dt, &mut events);
        self.scorch(dt, &mut events);
        events
    }
    /// Its inertia in the axes of simulation when it is turned by `q`.
    pub(crate) fn inertia(&self, q: DQuat) -> DMat3 {
        let r = DMat3::from_quat(q);
        r * self.weighed.inertia * r.transpose()
    }
    fn answers(&self) -> Answers {
        let r = DMat3::from_quat(self.at.q);
        Answers {
            light: 1. / self.weighed.mass,
            inverse: r * self.weighed.inverse * r.transpose(),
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
    /// Legs and the ramp move by motors, in three and eight seconds.
    fn unfold(&mut self, dt: f64) {
        for leg in &mut self.legs {
            // A leg that stands on something stays as it is.
            if leg.load == 0. {
                leg.out += (leg.want - leg.out).clamp(-dt / 3., dt / 3.);
            }
        }
        self.ramp[0] += (self.ramp[1] - self.ramp[0]).clamp(-dt / 8., dt / 8.);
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
                let free = l.out > 0.99 && l.spent < s.stroke;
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
            // A hull that gives 2 cm under its own weight on one corner.
            let stiff = self.weighed.mass * GRAVITY / 0.02;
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
    /// Which soles touch in this tick.
    fn find(&mut self, feet: &Footing, dt: f64) {
        let ahead = self.at.v * dt;
        let found: Vec<Touch> = self
            .soles()
            .filter_map(|s| {
                // Those that will touch before the tick is over count too.
                let sole = Sole {
                    at: s.at + ahead.min(DVec3::ZERO),
                    ..s
                };
                let mut t = Touch::new(sole, self.at.p, feet)?;
                t.follow(s, self.at.p, feet);
                Some(t)
            })
            .collect();
        let load = self.weighed.mass * GRAVITY / found.len().max(1) as f64;
        let old = std::mem::replace(&mut self.touches, found);
        for t in &mut self.touches {
            let last = old
                .iter()
                .find(|o| o.part == t.part && o.leg == t.leg && o.leg.is_some());
            let down = t.closing(self.at.v, self.at.w).max(0.) * dt;
            t.ask(last.map_or(load, |o| o.load() / dt), down, feet);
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
                let Kind::Leg(s) = self.design.parts[leg.part].kind else {
                    unreachable!("a leg is a leg")
                };
                leg.spent = (leg.spent + t.closing(v, w).max(0.) * h / t.steep()).min(s.stroke);
            }
        }
    }
    fn report(
        &mut self,
        events: &mut Vec<Event>,
        feet: &mut Footing,
        loads: &mut Vec<(usize, DVec3, DVec3)>,
        before: Motion,
        dt: f64,
    ) {
        let back = self.at.q.inverse();
        let mut now = vec![0.; self.legs.len()];
        for t in &self.touches {
            t.book(feet, dt);
            loads.push((
                t.part,
                self.weighed.centre + back * t.arm(),
                back * t.sum / dt,
            ));
            if let Some(k) = t.leg {
                now[k] = t.load() / dt;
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
    /// everything off.
    fn doze(&mut self, fastest: [f64; 2], events: &mut Vec<Event>, feet: &Footing, dt: f64) {
        // Pumps that still run down do no harm.
        let off =
            |m: &Running| m.order <= 0. && m.engine.flow == [0.; 2] && m.engine.open == [0.; 2];
        let quiet = self.motors.iter().all(|m| off(m) || !self.has[m.part])
            && self.ramp[0] == self.ramp[1]
            && self.wring == DVec3::ZERO
            && (self.lies() || self.afloat);
        let still = if self.lies() { STILL } else { DRIFTS };
        if !quiet || fastest[0] > still[0] || fastest[1] > still[1] {
            self.still = 0.;
            return;
        }
        self.still += dt;
        if self.still >= 1. {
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
    /// Whether an order, a push or the ground under it wakes it. Each tick looks
    /// at one point.
    fn disturbed(&mut self, feet: Option<&Footing>) -> bool {
        let told = self.motors.iter().any(|m| m.order > 0. && self.has[m.part])
            || self.push != [DVec3::ZERO; 2]
            || self.ramp[0] != self.ramp[1]
            || self.wring != DVec3::ZERO
            || self.legs.iter().any(|l| l.want != l.out);
        let Some(feet) = feet else { return true };
        if told || self.bed.is_empty() {
            return told;
        }
        self.look = (self.look + 1) % self.bed.len();
        let (at, height) = self.bed[self.look];
        if !self.lies() {
            return (feet.over(at) - height).abs() > RIPPLE;
        }
        (feet.below(at).height - height).abs() > 1e-3
    }

    /// What every link had to bear in this tick: what it takes to move all behind
    /// it as they moved, less what pushed them there.
    fn judge(
        &mut self,
        loads: &[(usize, DVec3, DVec3)],
        before: Motion,
        dt: f64,
        events: &mut Vec<Event>,
    ) {
        let back = self.at.q.inverse();
        let turning = back * (self.at.w - before.w) / dt;
        let spin = back * self.at.w;
        let needs = |at: DVec3| {
            let r = at - self.weighed.centre;
            self.felt + turning.cross(r) + spin.cross(spin.cross(r))
        };
        let parts = &self.design.parts;
        let mut bears = vec![[DVec3::ZERO; 2]; parts.len()];
        let mut add = |i: usize, at: DVec3, f: DVec3| {
            bears[i][0] += f;
            bears[i][1] += (at - parts[i].at).cross(f);
        };
        for (i, p) in parts.iter().enumerate().filter(|(i, _)| self.has[*i]) {
            add(i, p.at, needs(p.at) * p.mass);
        }
        for (i, l) in self.liquids() {
            add(i, l.at, needs(l.at) * l.mass);
        }
        for &(i, at, push) in loads {
            add(i, at, -push);
        }
        // From the tips to the trunk.
        let mut worst: Option<(usize, f64)> = None;
        for i in (1..parts.len()).rev().filter(|i| self.has[*i]) {
            // What a piece itself hung on is gone.
            let Some(on) = parts[i].on.filter(|on| self.has[*on]) else {
                continue;
            };
            let [f, m] = bears[i];
            let [most, twist] = parts[i].bears;
            let now = (f.length() / most).max(m.length() / twist);
            self.strain[i] += (now - self.strain[i]) * (1. - (-dt / BENDS).exp());
            let over = self.strain[i];
            if over > 1. && worst.is_none_or(|w| over > w.1) {
                worst = Some((i, over));
            }
            bears[on][0] += f;
            bears[on][1] += m + (parts[i].at - parts[on].at).cross(f);
        }
        // One at a time: once it is off, the others bear less.
        if let Some((part, over)) = worst {
            events.push(Event::Torn { part, load: over });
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
        let mut other = self.clone();
        let before: Vec<f64> = (0..self.stores.len()).map(|s| self.shares(s)).collect();
        for i in 0..self.has.len() {
            other.has[i] = self.has[i] && behind[i];
            self.has[i] &= !behind[i];
        }
        for ship in [&mut *self, &mut other] {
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
    /// Lets go of the next stage. Springs push the two apart with 1 m/s.
    pub fn drop_stage(&mut self) -> Option<Self> {
        let link = (0..self.has.len()).find(|&i| self.has[i] && self.design.parts[i].stage)?;
        let mut other = self.cut(link)?;
        let at = self.place(self.design.parts[link].at);
        let (a, b) = (self.weighed.mass, other.weighed.mass);
        let push = self.at.q * DVec3::Y * (a * b / (a + b));
        self.hit(at, push);
        other.hit(at, -push);
        Some(other)
    }
    /// An impulse in N s at a point, all in the axes of simulation.
    pub fn hit(&mut self, at: DVec3, push: DVec3) {
        self.at.v += push / self.weighed.mass;
        self.at.w += self.answers().inverse * (at - self.at.p).cross(push);
    }
}
