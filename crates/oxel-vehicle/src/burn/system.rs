//! Engines on a body of any world, as one system of a `oxel-systems` graph.
//!
//! It takes fuel out of tanks, pushes the body at each nozzle, and shows a
//! [`Blast`] for whoever has ground, dust, water or a picture. While all engines
//! are off it sleeps and costs nothing.
use crate::burn::blast::Blast;
use crate::burn::engine::{Design, Engine, Fuel};
use crate::burn::plume::Plume;
use crate::burn::table::GASES;
use crate::burn::tank::Tank;
use oxel_systems::{
    Graph, Io, Look, Next, Node, Port, Ports, Push, Slot, Span, Step, Vec3, amounts, keep, turned,
};
use std::sync::Arc;

/// One engine and how it sits in the craft. All places are in the craft's own
/// axes, from any point that you choose for all of them.
#[derive(Clone, Debug)]
pub struct Mount {
    pub design: Arc<Design>,
    /// The end of the nozzle.
    pub at: Vec3,
    /// The way that the exhaust goes, of length 1.
    pub way: Vec3,
    /// Radians by which it can lean.
    pub leans: f64,
    /// Which tanks feed it: the oxidizer's, the fuel's. The same one twice for a
    /// gas. A solid needs none.
    pub from: [usize; 2],
}
/// All engines and tanks of one craft.
#[derive(Clone, Debug, Default)]
pub struct Craft {
    pub mounts: Vec<Mount>,
    /// Each tank and its middle.
    pub tanks: Vec<(Tank, Vec3)>,
    /// kg without anything that burns, and its centre.
    pub dry: (f64, Vec3),
    /// The way from the outlets of the tanks into them, of length 1.
    pub up: Vec3,
}
/// What the pilot asks of one engine.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Order {
    /// 0 to 1. An engine that cannot go as low as asked stays at its floor.
    pub throttle: f64,
    /// Where the exhaust should lean, in the craft's axes. 1 is as far as it can.
    pub lean: Vec3,
}
keep!(Order { throttle, lean });
amounts!(
    /// All that ever left the nozzles and vents, in kg and J. Whoever makes
    /// clouds, frost or bad air of it takes the difference between two looks.
    pub struct Spent {
        water,
        dioxide,
        monoxide,
        hydrogen,
        /// Fuel that did not burn, and everything else.
        other,
        /// Warmth above that of the air.
        heat,
    }
);

/// The ports of the engines of one craft.
#[derive(Clone)]
pub struct Rocket {
    pub node: Node,
    /// One per mount. Write here to fly.
    pub orders: Port<Vec<Order>>,
    pub engines: Port<Vec<Engine>>,
    pub tanks: Port<Vec<Tank>>,
    /// One place per mount under `slot`. A jet with no force is off.
    pub blasts: Port<Look<Blast>>,
    pub slot: Slot,
    pub spent: Port<Spent>,
}

impl Craft {
    /// kg and centre of mass with what is left in tanks, pipes and grains. Whoever
    /// moves the body needs both, and `Body::at` is that centre.
    pub fn weigh(&self, tanks: &[Tank], engines: &[Engine]) -> (f64, Vec3) {
        let held = |(m, e): (&Mount, &Engine)| (e.held(&m.design) + e.grain(&m.design), m.at);
        let all = tanks
            .iter()
            .zip(&self.tanks)
            .map(|(k, (_, at))| (k.mass(), *at));
        let all = all
            .chain(self.mounts.iter().zip(engines).map(held))
            .chain([self.dry]);
        let (mut mass, mut middle) = (0., [0.; 3]);
        for (kg, at) in all {
            mass += kg;
            (0..3).for_each(|i| middle[i] += kg * at[i]);
        }
        (mass, middle.map(|v| v / mass.max(1e-12)))
    }
}

/// Bolts the engines of a craft to a body.
pub fn engines(place: &mut Graph, ports: &Ports, name: &str, on: Slot, craft: Craft) -> Rocket {
    let n = craft.mounts.len();
    let orders = place.port(format!("{name} orders"), "", vec![Order::default(); n]);
    let running = place.port(format!("{name} engines"), "", vec![Engine::default(); n]);
    let tanks: Vec<Tank> = craft.tanks.iter().map(|k| k.0).collect();
    let tanks = place.port(format!("{name} tanks"), "kg, Pa, K", tanks);
    let spent = place.port(format!("{name} spent"), "kg, J", Spent::default());
    let blasts = place.port(format!("{name} blasts"), "N", Look::default());
    let slot = place.edit(&blasts).enter(vec![Blast::default(); n.max(1)]);
    let made = (
        orders.clone(),
        running.clone(),
        tanks.clone(),
        blasts.clone(),
        spent.clone(),
    );
    let node = place.add(name, Step::new(0), |w| {
        let orders = w.reads(&orders);
        // An engine that is off feels neither the way of the craft nor the air.
        let (bodies, air, pull) = (
            w.senses(&ports.bodies, |_| 0u32, |_, _| false),
            w.senses(&ports.air, |_| 0u32, |_, _| false),
            w.senses(&ports.gravity, |_| 0u32, |_, _| false),
        );
        let (engines, tanks) = (w.writes(&running), w.writes(&tanks));
        let (blasts, spent) = (w.writes(&blasts), w.writes(&spent));
        let pushes = w.gives(&ports.pushes);
        let (mut last, mut unfelt) = (None::<Vec3>, 0.);
        move |io: &Io, over: Span| {
            let bodies = io.read(&bodies);
            let Some(body) = bodies.last(on).map(|b| b[0]) else {
                return Next::Sleep;
            };
            let (mut engines, mut tanks) = (io.write(&engines), io.write(&tanks));
            let orders = io.read(&orders);
            let order = |i: usize| orders.get(i).copied().unwrap_or_default();
            let air = io.read(&air).at(body.at, f64::INFINITY, over.from);
            let dt = over.dt();

            // What a scale at the outlets would show since the last step.
            let speed = [body.twist[0], body.twist[1], body.twist[2]];
            if io.slept > 0. {
                (last, unfelt) = (None, unfelt + io.slept);
            }
            unfelt += dt;
            if let Some(before) = last.replace(speed) {
                let falls = io.read(&pull).at(body.at, f64::INFINITY, over.from);
                let up = turned(body.turn, craft.up);
                let feels: f64 = (0..3)
                    .map(|k| ((speed[k] - before[k]) / dt - falls[k]) * up[k])
                    .sum();
                tanks.iter_mut().for_each(|k| k.slosh(feels, unfelt));
                unfelt = 0.;
            }
            let runs = engines.iter().any(|e| e.lit);
            let mut spent = io.write(&spent);
            for k in tanks.iter_mut() {
                spent.other += k.step(dt + io.slept, runs);
            }

            let middle = craft.weigh(&tanks, &engines).1;
            let mut blasts = io.write(&blasts);
            let mut pushes = io.give(&pushes);
            let mut show = Vec::with_capacity(n);
            for (i, m) in craft.mounts.iter().enumerate() {
                let e = &mut engines[i];
                let ran = e.step(
                    &m.design,
                    &mut tanks,
                    m.from,
                    order(i).throttle,
                    air.pressure,
                    dt,
                );
                let arm = turned(body.turn, std::array::from_fn(|k| m.at[k] - middle[k]));
                let way = turned(body.turn, leaning(m, order(i).lean));
                let jet = e.jet;
                if ran.push > 0. {
                    let j = way.map(|v| -v * ran.push);
                    pushes.give(on, 0, Push::at(body.at.chart, arm, j), over);
                }
                book(&mut spent, e, ran.kg, air.temperature);
                show.push(Blast {
                    from: body.at.translated(arm),
                    way,
                    plume: Plume::of(&jet, m.design.nozzle.throat_d(), e.pc, &e.gas),
                });
            }
            let off = |(i, e): (usize, &Engine)| {
                e.rests() && (order(i).throttle <= 0. || spent_out(&craft.mounts[i], e, &tanks))
            };
            if engines.iter().enumerate().all(off) {
                blasts.set(slot, show);
                last = None;
                return Next::Sleep;
            }
            if let Some((_, after)) = blasts.step(slot, over) {
                after.copy_from_slice(&show);
            }
            Next::Again
        }
    });
    let (orders, engines, tanks, blasts, spent) = made;
    Rocket {
        node,
        orders,
        engines,
        tanks,
        blasts,
        slot,
        spent,
    }
}
/// Nothing is left that it could burn.
fn spent_out(m: &Mount, e: &Engine, tanks: &[Tank]) -> bool {
    match m.design.fuel {
        Fuel::Solid(..) => e.grain(&m.design) <= 0.,
        _ => m.from.iter().any(|&i| tanks[i].mass() <= 1e-6),
    }
}
/// The way of the exhaust of an engine that leans.
fn leaning(m: &Mount, lean: Vec3) -> Vec3 {
    let along: f64 = (0..3).map(|i| lean[i] * m.way[i]).sum();
    let side: Vec3 = std::array::from_fn(|i| lean[i] - along * m.way[i]);
    let size = side.iter().map(|v| v * v).sum::<f64>().sqrt();
    let far = m.leans.tan() / size.max(1.);
    let way: Vec3 = std::array::from_fn(|i| m.way[i] + side[i] * far);
    let long = way.iter().map(|v| v * v).sum::<f64>().sqrt();
    way.map(|v| v / long)
}
/// kg/kmol of [`GASES`].
const MASS: [f64; 6] = [18.015, 44.01, 28.01, 2.016, 17.007, 31.998];
fn book(spent: &mut Spent, e: &Engine, kg: f64, air: f64) {
    if kg <= 0. {
        return;
    }
    let part = |name: &str| {
        let i = GASES
            .iter()
            .position(|g| *g == name)
            .expect("one of the gases");
        if e.lit {
            e.gas.shares[i] * MASS[i] / e.gas.mass * kg
        } else {
            0.
        }
    };
    let [water, dioxide, monoxide, hydrogen] = ["H2O", "CO2", "CO", "H2"].map(part);
    *spent = oxel_systems::Linear::plus(
        *spent,
        Spent {
            water,
            dioxide,
            monoxide,
            hydrogen,
            other: kg - water - dioxide - monoxide - hydrogen,
            heat: kg * e.gas.gamma * e.gas.r() / (e.gas.gamma - 1.).max(0.05) * (e.gas.t - air),
        },
    );
}
