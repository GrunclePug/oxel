//! What happens in a tick of a [`Domain`], as the systems of one graph. Each
//! has the step of a tick, opens what it changes, and runs in this order:
//!
//! | Rank | System | Does |
//! | --- | --- | --- |
//! | 10 | `detail` | Resolves the ground near the pickup and the camera |
//! | 15 | | What bodies do to each other, from where all of them are before the tick |
//! | 20 | `pickup` | Takes what it got there, drives, presses, digs and wades |
//! | 25 | `guests` | The same for what the project simulates itself, and right after them systems of its own |
//! | 26 | `skins` | The ground meets every body with a skin |
//! | 30 | `detail for the pickup` | The same again where the pickup went |
//! | 40 | `thrown` | Moves what flies, and lands it |
//! | 50 | `murk` | Bubbles rise, and silt that wheels stirred up drifts and sinks |
//! | 60 | `surface` | Waves run on, foam drifts and bursts, and fine air under it comes up |
//! | 70 | `detail for landings` | And where something landed |
//! | 80 | `slides` | Soil and snow that are too steep give way |
//! | 90 | `water` | Flows, carries and presses |
//! | 100 | `sources` | Rain, thaw, seepage, erosion and settling |
//! | 110 | `pressure` | Corrects the pickup by what the water really did |
//! | 120 | `prints` | Tyre prints, and the sums of the tick |
//!
//! All of them write the ground, so none of them overlap yet.
//!
//! Whoever moves by itself, as the pickup and the guests do, takes what others
//! gave it at the start of its turn. So whatever runs into it has its turn before,
//! at [`Domain::TOUCH`](crate::Domain::TOUCH), or the two would be in each other for
//! a tick, which at 240 km/h is a metre.
//!
//! The domain hands out plain references to its ground and its pickup, so it
//! keeps both at hand. For its ticks they change places with stand-ins that
//! lie in the ports.
mod fleet;
mod relay;
use crate::{
    CELL, Location,
    atlas::tile,
    contact::Coupling,
    dynamics::{Dynamics, Environment},
    recenter,
};
use oxel_hydro::Forcing;
use oxel_systems::{
    Body, Graph, Io, Keep, Linear, Next, Node, Port, Ports, Push, Slot, Span, Step, Tape, Time,
    Wires, Write,
    ground::{Ground, Reaction},
};
use oxel_vehicle::{Controls, Detail, Road, Vehicle, rigid::GRAVITY};
use std::ops::{Deref, DerefMut};

/// Something that you simulate yourself and that meets the ground and the water
/// of a [`Domain`](crate::Domain) once a tick: a boat, a person, a crate.
pub trait Guest {
    /// Where it is. Its forces are best given within a few metres of here.
    fn at(&self) -> Location;
    /// Stable identity of an ordinary vehicle, including while parked. Give
    /// its first wheel number, unique within the world. Consecutive vehicles
    /// take their turns in wheel order. A custom guest keeps its place and
    /// separates the vehicles before it from those after it.
    fn first_wheel(&self) -> Option<usize> {
        None
    }
    /// Keep the tile under each support and its neighbours in full detail.
    /// A long vehicle can name its axles, a craft in flight can name none.
    fn supports(&self, hold: &mut dyn FnMut(Location)) {
        hold(self.at());
    }
    /// Whether nothing needs to be integrated this tick. Check for new
    /// loads and changes in the ground before saying yes.
    fn undisturbed(&mut self, _road: &dyn Road, _origin: Location) -> bool {
        false
    }
    /// Move on by `dt` seconds. Read heights, strength and water from `ground`,
    /// in metres from `origin`, and give back every load with [`Ground::apply`]
    /// and [`Ground::stir`], so that ruts, spray and currents follow from it.
    /// Beside the pickup, wheels count from 4.
    fn meet(&mut self, ground: &mut dyn Ground, origin: Location, dt: f64);
    /// Lend an ordinary vehicle, already in metres from `origin`, for the ground
    /// to step in place of [`Guest::drive`]. Its wheels can then look for support
    /// in parallel. As with [`Guest::drive`], this comes after [`Guest::undisturbed`].
    /// Give each guest four distinct wheel numbers starting at `Vehicle::first`.
    /// The first four belong to the pickup, even in a world without one.
    fn vehicle(&mut self, _origin: Location) -> Option<(&mut Vehicle, crate::VehicleControls)> {
        None
    }
    /// What is asked of it instead of [`Guest::meet`]. Only something on tyres of its
    /// own needs it, to press treads into the ground and to throw what sticks to them.
    fn drive(&mut self, road: &mut dyn Road, origin: Location, dt: f64) {
        self.meet(road, origin, dt)
    }
}

/// The ground of a [`Domain`](crate::Domain), its water and snow and what flies
/// over it, for a system that opens [`Domain::ground`](crate::Domain::ground).
pub struct Land(pub(crate) Coupling);
impl Land {
    /// Give wheels the rigid surfaces of this tick, before vehicles take their turn.
    pub fn set_obstacles(&mut self, pieces: Option<Box<dyn oxel_vehicle::rigid::Obstacles>>) {
        self.0.obstacles.0.clear();
        if let Some(o) = pieces {
            self.add_obstacles(std::sync::Arc::from(o));
        }
    }
    /// Keep the pieces that another system has already offered this tick.
    pub fn add_obstacles(&mut self, pieces: std::sync::Arc<dyn crate::Obstacles>) {
        self.0.obstacles.0.push(pieces);
    }
    pub fn sample(&self, at: Location) -> crate::TerrainSample {
        self.0.map.look(at)
    }
    /// The same from cells of [`CELL`](crate::CELL) metres alone, without the finer ones of
    /// tracks. For whoever looks at many places, as it costs a small part of the other.
    pub fn glance(&self, at: Location) -> crate::TerrainSample {
        self.0.map.sample(at)
    }
    /// As [`Domain::snow_at`](crate::Domain::snow_at).
    pub fn snow_at(&self, at: Location) -> oxel_soil::snow::Snow {
        self.0.map.full(at.cell).env.snow(self.0.map.now)
    }
    /// As [`Domain::soil_at`](crate::Domain::soil_at).
    pub fn soil_at(&self, at: Location) -> oxel_soil::Profile {
        self.0.map.full(at.cell).profile()
    }
    /// Meet the ground and the water around a place, as a [`Guest`] does: in
    /// metres from the location that you get. Your forces are best given within
    /// a few metres of it. Do it once a tick, at the rank
    /// [`Domain::MEET`](crate::Domain::MEET), and take shorter steps inside.
    pub fn meet<R>(
        &mut self,
        at: Location,
        contact: impl FnOnce(&mut dyn Ground, Location) -> R,
    ) -> R {
        self.drive(at, |road, origin| contact(road, origin))
    }
    /// The same for something on tyres, see [`Guest::drive`].
    pub fn drive<R>(
        &mut self,
        at: Location,
        contact: impl FnOnce(&mut dyn Road, Location) -> R,
    ) -> R {
        self.on_road(at, |road, origin| contact(road, origin))
    }
    fn on_road<R>(
        &mut self,
        at: Location,
        contact: impl FnOnce(&mut Coupling, Location) -> R,
    ) -> R {
        let bed = &mut self.0;
        // The pickup lives in its own frame and goes on from there.
        let home = (bed.origin, bed.elapsed, bed.wet_near, bed.guest, bed.party);
        let gravity = bed.gravity;
        if let Some((field, now)) = &bed.gravity_field {
            bed.gravity = field.down(at, *now);
        }
        let place = tile(at.cell);
        (bed.origin, bed.elapsed) = (chart(at), 0.);
        (bed.wet_near, bed.guest) = (bed.wet_around(place), Some(place));
        let result = contact(bed, chart(at));
        bed.gravity = gravity;
        (bed.origin, bed.elapsed, bed.wet_near, bed.guest, bed.party) = home;
        result
    }
}
impl Keep for Land {
    fn keep(&mut self, tape: &mut Tape) {
        tape.refuse("save the enclosing ground with Domain::checkpoint")
    }
}

/// Before anybody moves by themselves.
pub(crate) const TOUCH: i32 = 15;
/// The rank of the guests, and right after it that of systems that meet the
/// ground. Without a pickup the turn of the guests lets go of the water that
/// was held back in the last tick.
const GUESTS: i32 = 25;
pub(crate) const MEET: i32 = GUESTS + 1;

/// The slot of the reference pickup.
pub(crate) const PICKUP: Slot = Slot::fixed(0);

/// Ports whose real state the enclosing Domain saves separately.
#[derive(Clone, PartialEq)]
pub(crate) struct Held<T>(pub T);
impl<T: Send + Sync + 'static> Keep for Held<T> {
    fn keep(&mut self, tape: &mut Tape) {
        tape.refuse("save the enclosing ground with Domain::checkpoint")
    }
}
impl<T> Deref for Held<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}
impl<T> DerefMut for Held<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.0
    }
}

/// What holds for a tick.
#[derive(Clone, PartialEq)]
pub(crate) struct Orders {
    /// Seconds, 0 while no tick runs.
    pub dt: f64,
    pub controls: Controls,
    pub detail: Detail,
    /// Where the ground is simulated in full when there is no pickup.
    pub centre: Option<Location>,
    /// Another place where it is, for whatever the player is in.
    pub focus: Option<Location>,
    pub forcing: Forcing,
    pub tide: bool,
}
impl Orders {
    /// Where whatever drives is.
    pub fn driver(&self, bed: &Coupling, truck: &Vehicle) -> Location {
        self.centre
            .unwrap_or_else(|| bed.origin.translated(truck.position))
    }
    pub fn activate(&self, bed: &mut Coupling, truck: &Vehicle) {
        // Keep both patches through the handover and on any solver fallback.
        let (p, focus) = match self.focus {
            Some(player)
                if self.detail == Detail::Far
                    && (truck.detail() == Detail::Far
                        || bed.trace.pickup_asleep && bed.trace.displaced_m3 == 0.) =>
            {
                (player, None)
            }
            _ => (self.driver(bed, truck), self.focus),
        };
        bed.map.set_focus(focus);
        bed.map.activate_around(p);
    }
}

pub(crate) struct Tick {
    pub graph: Graph,
    pub orders: Port<Held<Orders>>,
    pub ground: Port<Land>,
    pub truck: Port<Held<Vehicle>>,
    pub dynamics: Port<Held<Dynamics>>,
    water: Option<[Node; 2]>,
    surface_rank: i32,
    water_rank: i32,
    pub ports: Ports,
    /// The turn of what the project simulates itself.
    guests: (Node, Write<Land>),
    order: Vec<(Option<usize>, usize)>,
    pub guest_steps: usize,
    #[cfg(test)]
    pub(crate) serial: bool,
    #[cfg(test)]
    pub(crate) widest: usize,
    pickup: bool,
}
type Pass = Box<dyn FnMut(&Io, Span) -> Next + Send>;

impl Tick {
    /// The systems of a world with the pickup or without one, and stand-ins
    /// for its ground and its pickup.
    pub fn new(pickup: bool, ground: Coupling, truck: Vehicle) -> Self {
        let mut graph = Graph::new(Time(0));
        let nobody = Orders {
            dt: 0.,
            controls: Controls::default(),
            detail: Detail::Full,
            centre: None,
            focus: None,
            forcing: Forcing::default(),
            tide: false,
        };
        let orders = graph.port("orders", "", Held(nobody));
        let ground = graph.port("ground", "", Land(ground));
        let truck = graph.port("pickup", "", Held(truck));
        let dynamics = graph.port("faces", "", Held(Dynamics::default()));
        // Where the pickup stood in its own chart when it had met the water.
        let waded = graph.port("waded", "m", [0.; 3]);
        let ports = Ports::new(&mut graph);
        // The slot of the pickup is taken, or nobody's for good.
        let mut bodies = graph.edit(&ports.bodies);
        bodies.set(PICKUP, vec![Body::default()]);
        if !pickup {
            bodies.leave(PICKUP);
        }
        drop(bodies);
        if pickup {
            graph
                .edit(&ports.pieces)
                .set(PICKUP, oxel_vehicle::rigid::pieces());
        }
        let mut count = 0;
        let pass =
            |graph: &mut Graph, count: &mut i32, name: &str, build: &dyn Fn(&mut Wires) -> Pass| {
                *count += 1;
                graph.add(name, Step::new(0), |w| {
                    w.rank(10 * *count);
                    build(w)
                });
            };

        pass(&mut graph, &mut count, "detail", &|w| {
            let (orders, ground, truck) = (w.reads(&orders), w.writes(&ground), w.reads(&truck));
            let gravity = w.reads(&ports.gravity);
            Box::new(move |io, over| {
                let (orders, mut land) = (io.read(&orders), io.write(&ground));
                let bed = &mut land.0;
                assert!(
                    orders.dt > 0.,
                    "advance the graph of a Domain with step, step_with or step_empty"
                );
                let field = io.read(&gravity);
                bed.gravity = field.down(orders.driver(bed, &io.read(&truck)), over.from);
                bed.gravity_field = Some(((*field).clone(), over.from));
                bed.map.serial += 1;
                bed.map.now = bed.trace.time;
                bed.map.pass_wake(bed.gravity);
                (bed.elapsed, bed.debris.emission_offset) = (0., 0.);
                bed.map.prepare_climate(orders.forcing, orders.dt);
                let truck = io.read(&truck);
                orders.activate(bed, &truck);
                let focus = orders.focus.unwrap_or_else(|| orders.driver(bed, &truck));
                let g = field.down(focus, over.from);
                bed.sync_wind_sea(focus, g);
                Next::Again
            })
        });
        if pickup {
            pass(&mut graph, &mut count, "pickup", &|w| {
                let (orders, ground, truck) =
                    (w.reads(&orders), w.writes(&ground), w.writes(&truck));
                let (waded, pushes, air) = (
                    w.writes(&waded),
                    w.takes(&ports.pushes),
                    w.reads(&ports.air),
                );
                Box::new(move |io, over| {
                    let (orders, mut land, mut truck) =
                        (io.read(&orders), io.write(&ground), io.write(&truck));
                    let mut push = Push::default();
                    io.take(&pushes)
                        .take(PICKUP, over, |_, more| push = push.plus(more));
                    if push != Push::default() {
                        let [x, y, z, a, b, c] = push.six;
                        truck.apply_wrench([x, y, z], [a, b, c]);
                    }
                    let (bed, dt, controls) = (&mut land.0, orders.dt, orders.controls);
                    bed.elapsed = 0.;
                    let mut parked = std::mem::take(&mut bed.map.parked);
                    // Previous guests can still be holding water. Keep the
                    // pickup's search local too, even when parked and wading.
                    if !bed.map.guests.is_empty() || bed.map.holders.len() > 1 {
                        bed.start_vehicles();
                    }
                    // The map can follow somebody else. Check water at the truck itself.
                    if orders.detail == Detail::Far || truck.detail() == Detail::Far {
                        bed.guest = Some(tile(bed.origin.translated(truck.position).cell));
                    }
                    let asleep = parked.asleep();
                    if !parked.stays(bed, &mut truck, controls, dt) {
                        let road = tile(bed.origin.translated(truck.position).cell);
                        bed.map.prepare_roads(std::iter::once(road));
                        bed.map.select_road(Some(road));
                        let at = truck.position;
                        let above = (at[1] - bed.sample(at[0], at[2]).height).max(0.);
                        truck.air = io
                            .read(&air)
                            .at(bed.origin.translated(at), above, over.from);
                        let detail = if asleep || push.six != [0.; 6] {
                            Detail::Full
                        } else {
                            orders.detail
                        };
                        let before = truck.detail();
                        truck.step_at(detail, dt, controls, bed);
                        if truck.detail() == Detail::Far {
                            // Guests release their water automatically when absent.
                            // Clear the pickup's holder once and reset the shared gauge every tick.
                            if before == Detail::Full {
                                bed.leave_water();
                            }
                            bed.trace.displaced_m3 = 0.;
                        }
                        parked.watch(bed, &mut truck, controls, dt);
                        bed.map.select_road(None);
                    }
                    bed.guest = None;
                    bed.trace.pickup_asleep = parked.asleep();
                    bed.map.parked = parked;
                    bed.end_vehicles();
                    *io.write(&waded) = truck.position;
                    Next::Again
                })
            });
        }
        let guests = graph.guest("guests", Step::new(0), |w| {
            w.rank(GUESTS);
            w.writes(&ground)
        });
        if !pickup {
            count += 1;
        }
        pass(&mut graph, &mut count, "detail for the pickup", &|w| {
            let (orders, ground, truck) = (w.reads(&orders), w.writes(&ground), w.writes(&truck));
            Box::new(move |io, _| {
                let (orders, mut land, mut truck) =
                    (io.read(&orders), io.write(&ground), io.write(&truck));
                if pickup {
                    rebase(&mut land.0, &mut truck);
                }
                orders.activate(&mut land.0, &truck);
                Next::Again
            })
        });
        pass(&mut graph, &mut count, "thrown", &|w| {
            let (orders, ground, truck) = (w.reads(&orders), w.writes(&ground), w.writes(&truck));
            let (bodies, solids, pushes) = (
                w.reads(&ports.bodies),
                w.reads(&ports.pieces),
                w.gives(&ports.pushes),
            );
            Box::new(move |io, over| {
                let (mut land, mut truck, dt) =
                    (io.write(&ground), io.write(&truck), io.read(&orders).dt);
                let b = &mut land.0;
                b.debris
                    .others
                    .look(&io.read(&solids), &io.read(&bodies), PICKUP, (over.to, dt));
                b.debris.step(
                    &mut b.map,
                    dt,
                    b.origin,
                    &mut truck,
                    &mut b.trace,
                    io.read(&orders).centre,
                );
                let mut pushes = io.give(&pushes);
                for (slot, blow) in b.debris.others.blows.drain(..) {
                    pushes.give(slot, 0, blow, over);
                }
                Next::Again
            })
        });
        pass(&mut graph, &mut count, "murk", &|w| {
            let (orders, ground) = (w.reads(&orders), w.writes(&ground));
            Box::new(move |io, _| {
                let b = &mut io.write(&ground).0;
                b.murk
                    .step(&mut b.map, io.read(&orders).dt, &mut b.debris.particles);
                Next::Again
            })
        });
        count += 1;
        let surface_rank = 10 * count;
        pass(&mut graph, &mut count, "detail for landings", &|w| {
            let (orders, ground, truck) = (w.reads(&orders), w.writes(&ground), w.reads(&truck));
            Box::new(move |io, _| {
                let bed = &mut io.write(&ground).0;
                if bed.map.replan {
                    io.read(&orders).activate(bed, &io.read(&truck));
                }
                Next::Again
            })
        });
        pass(&mut graph, &mut count, "slides", &|w| {
            let (orders, ground, dynamics) =
                (w.reads(&orders), w.writes(&ground), w.writes(&dynamics));
            Box::new(move |io, _| {
                let (dt, mut land, mut dynamics) =
                    (io.read(&orders).dt, io.write(&ground), io.write(&dynamics));
                let (b, dynamics): (_, &mut Dynamics) = (&mut land.0, &mut dynamics);
                crate::workers::inside(|| dynamics.slide(&mut b.map, dt, &mut b.trace));
                Next::Again
            })
        });
        // Reserve its place even in a world that switches flow off and on.
        count += 1;
        let water_rank = 10 * count;
        pass(&mut graph, &mut count, "sources", &|w| {
            let (orders, ground, truck) = (w.reads(&orders), w.writes(&ground), w.reads(&truck));
            let dynamics = w.writes(&dynamics);
            Box::new(move |io, _| {
                let (orders, mut land, mut dynamics) =
                    (io.read(&orders), io.write(&ground), io.write(&dynamics));
                let forcing = Forcing {
                    wind_mps: land.0.debris.flow.wind().speed,
                    ..orders.forcing
                };
                let env = Environment {
                    truck: orders
                        .focus
                        .unwrap_or_else(|| orders.driver(&land.0, &io.read(&truck))),
                    forcing,
                    tide: orders.tide,
                };
                let (b, dynamics, dt): (_, &mut Dynamics, _) =
                    (&mut land.0, &mut dynamics, orders.dt);
                crate::workers::inside(|| {
                    dynamics.sources_in(&mut b.map, env, dt, &mut b.trace, b.gravity)
                });
                Next::Again
            })
        });
        if pickup {
            pass(&mut graph, &mut count, "pressure", &|w| {
                let (ground, truck, waded) = (w.writes(&ground), w.writes(&truck), w.reads(&waded));
                let orders = w.reads(&orders);
                let bodies = w.writes(&ports.bodies);
                Box::new(move |io, over| {
                    let (mut land, mut truck) = (io.write(&ground), io.write(&truck));
                    let b = &mut land.0;
                    let pressure = Reaction {
                        impulse: b.trace.pressure_impulse_ns,
                        moment: b.trace.pressure_couple_nms,
                    };
                    for (j, v) in b
                        .trace
                        .immersion_impulse_ns
                        .iter_mut()
                        .zip(pressure.impulse)
                    {
                        *j += v;
                    }
                    let rest = b.pressure.reconcile(*io.read(&waded), pressure);
                    if rest != Reaction::default() {
                        truck.apply_wrench(rest.impulse, rest.moment);
                    }
                    b.trace.speed = truck.speed();
                    if let Some((_, now)) = io.write(&bodies).step(PICKUP, over) {
                        now[0] = body(b, &truck, io.read(&orders).dt);
                    }
                    Next::Again
                })
            });
        }
        pass(&mut graph, &mut count, "prints", &|w| {
            let (orders, ground, truck) = (w.reads(&orders), w.writes(&ground), w.reads(&truck));
            Box::new(move |io, _| {
                let (orders, mut land, truck) =
                    (io.read(&orders), io.write(&ground), io.read(&truck));
                let (b, dt) = (&mut land.0, orders.dt);
                b.let_go_of_the_absent();
                b.trace.tick += 1;
                b.trace.time += dt;
                b.debris.flow.pass(dt);
                b.map.mend();
                // Whoever looks between two ticks sees one ground.
                b.map.hand_down_in_turn();
                crate::imprint::flush(
                    &mut b.map,
                    pickup.then_some(&**truck),
                    b.trace.time,
                    dt,
                    orders.forcing.rain_mps,
                );
                b.trace.particles = b.debris.particles.len();
                b.trace.aloft = b.debris.aloft;
                b.trace.refreshed_cells = std::mem::take(&mut b.map.refreshed);
                Next::Again
            })
        });
        graph.add("skins", Step::new(0), |w| {
            w.rank(MEET);
            let (orders, ground, skins) =
                (w.reads(&orders), w.writes(&ground), w.reads(&ports.skins));
            let (bodies, pushes) = (w.reads(&ports.bodies), w.gives(&ports.pushes));
            move |io: &Io, over: Span| {
                let (dt, bed) = (io.read(&orders).dt, &mut io.write(&ground).0);
                bed.leave_skins();
                let (bodies, mut pushes) = (io.read(&bodies), io.give(&pushes));
                for (slot, skin) in io.read(&skins).iter().filter(|s| s.1.asks.ground) {
                    let Some(places) = bodies.last(slot).filter(|b| b.len() >= skin.parts.len())
                    else {
                        continue;
                    };
                    let due: Vec<Push> = (0..skin.parts.len())
                        .map(|k| pushes.due(slot, k, over.to))
                        .collect();
                    for (k, push) in bed
                        .press_slot(slot, skin, places, &due, dt)
                        .into_iter()
                        .enumerate()
                    {
                        // What sleeps must not be woken for nothing.
                        if push.six != [0.; 6] {
                            pushes.give(slot, k, push, over);
                        }
                    }
                }
                Next::Again
            }
        });
        let mut tick = Self {
            graph,
            water_rank,
            surface_rank,
            water: None,
            orders,
            ground,
            truck,
            dynamics,
            ports,
            guests,
            order: Vec::new(),
            guest_steps: 0,
            #[cfg(test)]
            serial: false,
            #[cfg(test)]
            widest: 0,
            pickup,
        };
        tick.flow(true);
        tick
    }
    /// An absent water system owns no solver and has no turn in the graph.
    pub fn flow(&mut self, on: bool) {
        if !on {
            if let Some(nodes) = self.water.take() {
                for node in nodes {
                    self.graph.remove(node);
                }
                self.graph.edit(&self.dynamics).stop_flow();
            }
        } else if self.water.is_none() {
            let surface = self.graph.add("surface", Step::new(0), |w| {
                w.rank(self.surface_rank);
                let (orders, ground) = (w.reads(&self.orders), w.writes(&self.ground));
                move |io: &Io, _: Span| {
                    let Coupling {
                        map,
                        foam,
                        swell,
                        gravity,
                        gravity_field,
                        ..
                    } = &mut io.write(&ground).0;
                    let dt = io.read(&orders).dt;
                    let down = |at| {
                        gravity_field
                            .as_ref()
                            .map_or(*gravity, |(field, now)| field.down(at, *now))
                    };
                    relay::relay(map, swell, &down);
                    // They look at thousands of places a second and need no slopes.
                    let water = |at: Location| {
                        let e = map.full(at.cell).env;
                        [
                            e.water.vx,
                            e.water.vz,
                            (e.water.depth + e.displacement).max(0.),
                        ]
                    };
                    swell.follow_in(dt, &|at| water(at)[2], &down);
                    foam.follow(dt, &water);
                    Next::Again
                }
            });
            let flow = self.graph.add("water", Step::new(0), |w| {
                w.rank(self.water_rank);
                let (orders, ground, truck) = (
                    w.reads(&self.orders),
                    w.writes(&self.ground),
                    w.reads(&self.truck),
                );
                let dynamics = w.writes(&self.dynamics);
                move |io: &Io, _: Span| {
                    let (orders, mut land, mut dynamics) =
                        (io.read(&orders), io.write(&ground), io.write(&dynamics));
                    let (dt, at) = (orders.dt, orders.driver(&land.0, &io.read(&truck)));
                    let (b, dynamics): (_, &mut Dynamics) = (&mut land.0, &mut dynamics);
                    crate::workers::inside(|| dynamics.flow(&mut b.map, at, dt, &mut b.trace));
                    Next::Again
                }
            });
            self.water = Some([surface, flow]);
        }
    }
    /// Lend the ports the ground and the pickup, or take them back.
    pub fn swap(&mut self, bed: &mut Coupling, truck: &mut Vehicle) {
        std::mem::swap(bed, &mut self.graph.edit(&self.ground).0);
        std::mem::swap(truck, &mut **self.graph.edit(&self.truck));
    }
    /// The land is planned before anybody moves. Keep the same buffer across
    /// ticks, and replan only when a support crosses a tile or comes or goes.
    pub fn visit<G: Guest + ?Sized>(&mut self, dt: f64, guests: &mut [&mut G]) {
        // Sort indices, never the caller's slice. The support plan, water
        // holders, contact writes and particle births must all see one order.
        let order = &mut self.order;
        order.clear();
        order.extend(guests.iter().enumerate().map(|(i, g)| (g.first_wheel(), i)));
        for vehicles in order.split_mut(|(wheel, _)| wheel.is_none()) {
            vehicles.sort_unstable();
        }
        {
            let map = &mut self.graph.edit(&self.ground).0.map;
            let mut n = 0;
            let mut hold = |at: Location| {
                let key = tile(at.cell);
                if map.guests.get(n) != Some(&key) {
                    map.guests.truncate(n);
                    map.guests.push(key);
                    map.replan = true;
                }
                n += 1;
            };
            for &(_, i) in order.iter() {
                guests[i].supports(&mut hold);
            }
            if n < map.guests.len() {
                map.guests.truncate(n);
                map.replan = true;
            }
        }
        self.guest_steps = 0;
        #[cfg(test)]
        {
            self.widest = 0;
        }
        if self.pickup && guests.is_empty() {
            self.graph.advance();
            return;
        }
        #[cfg(test)]
        let serial = self.serial;
        #[cfg(not(test))]
        let serial = false;
        let ((node, ground), pickup) = (&self.guests, self.pickup);
        self.graph.advance_with(*node, &mut |io, _| {
            let mut land = io.write(ground);
            if !pickup {
                land.0.begin_guests();
            }
            land.0.map.prepare_roads(
                order
                    .iter()
                    .filter_map(|&(first, i)| first.map(|_| tile(guests[i].at().cell))),
            );
            fleet::visit_guests(
                &mut land,
                order,
                guests,
                dt,
                serial,
                &mut self.guest_steps,
                #[cfg(test)]
                &mut self.widest,
            );
            land.0.map.select_road(None);
            land.0.end_vehicles();
        });
    }
}

/// The origin of the local frame around a place.
pub(crate) fn chart(p: Location) -> Location {
    Location::at_cell(p.cell[0] & !15, p.cell[1] & !15)
}
/// Move the local frame along once the pickup is far from its origin.
pub(crate) fn rebase(bed: &mut Coupling, truck: &mut Vehicle) {
    let dx = recenter(truck.position[0]);
    let dz = recenter(truck.position[2]);
    if dx == 0 && dz == 0 {
        return;
    }
    bed.origin.cell[0] += i128::from(dx);
    bed.origin.cell[1] += i128::from(dz);
    truck.translate([-f64::from(dx) * CELL, 0., -f64::from(dz) * CELL]);
    bed.trace.crossings += 1;
}
/// The pickup as others see it: its sprung body, about the centre of that.
/// Ground, springs and engine work within the tick, so only a fall is known
/// in advance, over a step of `dt` seconds.
pub(crate) fn body(bed: &Coupling, truck: &Vehicle, dt: f64) -> Body {
    let ([x, y, z], [a, b, c]) = (truck.velocity, truck.angular_velocity);
    let falls = !truck.chassis_grounded && truck.wheels.iter().all(|w| !w.grounded);
    Body {
        at: bed.origin.translated(truck.position),
        turn: truck.orientation,
        twist: [x, y, z, a, b, c],
        mobility: truck.mobility(),
        free: [0., if falls { -GRAVITY * dt } else { 0. }, 0., 0., 0., 0.],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone)]
    struct Driver(Location, Vehicle, Controls);

    impl Guest for Driver {
        fn first_wheel(&self) -> Option<usize> {
            Some(self.1.first)
        }
        fn at(&self) -> Location {
            self.0.translated(self.1.position)
        }
        fn supports(&self, hold: &mut dyn FnMut(Location)) {
            for wheel in &self.1.wheels {
                hold(self.0.translated(wheel.position));
            }
        }
        fn meet(&mut self, _: &mut dyn Ground, _: Location, _: f64) {
            unreachable!()
        }
        fn vehicle(&mut self, origin: Location) -> Option<(&mut Vehicle, Controls)> {
            self.1.translate(self.0.relative_to(origin));
            self.0 = origin;
            Some((&mut self.1, self.2))
        }
    }

    #[test]
    fn sleeping_vehicle_keeps_its_turn_and_custom_guests_keep_their_place() {
        struct Visitor<'a>(Option<usize>, &'a std::sync::Mutex<Vec<Option<usize>>>);
        impl Guest for Visitor<'_> {
            fn first_wheel(&self) -> Option<usize> {
                self.0
            }
            fn at(&self) -> Location {
                Location::ZERO
            }
            fn undisturbed(&mut self, _: &dyn Road, _: Location) -> bool {
                self.1.lock().unwrap().push(self.0);
                self.0 == Some(12)
            }
            fn meet(&mut self, _: &mut dyn Ground, _: Location, _: f64) {
                assert_ne!(self.0, Some(12));
            }
        }
        let calls = std::sync::Mutex::new(Vec::new());
        let input = [Some(16), Some(8), Some(12), None, Some(4)];
        let mut visitors = input.map(|n| Visitor(n, &calls));
        let mut guests = visitors.each_mut().map(|v| v as &mut (dyn Guest + Send));
        let mut world = crate::Domain::new_empty(crate::TestBed::default());
        world.step_among(1. / 60., crate::Controls::default(), None, &mut guests);
        assert_eq!(guests.map(|g| g.first_wheel()), input);
        assert_eq!(
            *calls.lock().unwrap(),
            [Some(8), Some(12), Some(16), None, Some(4)]
        );
    }

    #[test]
    fn trucks_sharing_wet_mud_keep_their_turn() {
        let world = || {
            crate::Domain::new_empty(crate::TestBed {
                material: crate::Material::Mud,
                depth: 0.3,
                moisture: 0.85,
                water: 0.12,
                ..Default::default()
            })
        };
        let (mut a, mut b) = (world(), world());
        let mut drivers = std::array::from_fn::<_, 3, _>(|i| {
            Driver(
                Location::at_cell([1, 7, 14][i], 8),
                Vehicle {
                    first: 4 + i * 4,
                    velocity: [0., 0., [2., -1., 0.][i]],
                    ..Vehicle::default()
                },
                Controls {
                    throttle: [0.8, -0.4, 0.][i],
                    brake: i == 2,
                    ..Controls::default()
                },
            )
        });
        assert!(
            drivers
                .iter()
                .all(|d| tile(d.at().cell) == tile(drivers[0].at().cell))
        );
        let mut others = drivers.clone();
        let mut wet = [false; 2];
        for tick in 0..12 {
            let mut forward = drivers.each_mut().map(|d| d as &mut (dyn Guest + Send));
            let mut mixed = others.each_mut().map(|d| d as &mut (dyn Guest + Send));
            mixed.rotate_left(1 + tick % 2);
            a.step_among(1. / 60., crate::Controls::default(), None, &mut forward);
            b.step_among(1. / 60., crate::Controls::default(), None, &mut mixed);
            for (touched, driver) in wet.iter_mut().zip(&drivers) {
                let first = driver.1.first;
                *touched |= a.bed.memory[first..first + 4]
                    .iter()
                    .any(|m| *m != Default::default());
            }
            for (x, y) in drivers.iter().zip(&others) {
                assert_eq!(x.at(), y.at());
                assert!(x.1 == y.1, "different truck {} at tick {tick}", x.1.first);
            }
        }
        assert!(
            drivers
                .iter()
                .all(|d| d.1.wheels.iter().any(|w| w.normal_load > 0.))
        );
        assert_eq!(wet, [true; 2]);
        for driver in &drivers[..2] {
            let first = driver.1.first;
            assert!((first..first + 4).any(|w| a.bed.map.imprints.has_track(w)));
        }
        assert_eq!(a.bed.map.holders.len(), 3);
        assert!(a.bed.map.patches.iter().any(|p| p.contacted));
        assert!(!a.bed.map.imprints.is_empty());
        assert!(a.checkpoint().unwrap() == b.checkpoint().unwrap());
    }

    #[test]
    fn disjoint_mud_drivers_share_the_solve_and_keep_serial_effects() {
        let mud = || {
            crate::Domain::new_empty(crate::TestBed {
                material: crate::Material::Mud,
                depth: 0.8,
                moisture: 0.85,
                ..Default::default()
            })
        };
        let mut fleet = std::array::from_fn::<_, 8, _>(|i| {
            let x = if i % 2 == 0 { -1.8 } else { 1.8 };
            let at = Location::new(x, 0., 24. + (i / 2) as f64 * 8.);
            Driver(
                at,
                Vehicle {
                    first: 4 + 4 * i,
                    velocity: [0., 0., 2.],
                    ..Vehicle::default()
                },
                Controls {
                    throttle: 0.65,
                    ..Controls::default()
                },
            )
        });
        let (mut together, mut serial) = (mud(), mud());
        serial.tick.serial = true;
        let mut others = fleet.clone();
        let mut widest = 0;
        for i in 0..18 {
            let mut shuffled = fleet.each_mut().map(|d| d as &mut (dyn Guest + Send));
            shuffled.rotate_left(1 + i % 7);
            let mut in_order = others.each_mut().map(|d| d as &mut (dyn Guest + Send));
            let dt = 1. / [60., 144., 30.][i % 3];
            together.step_among(dt, Default::default(), None, &mut shuffled);
            serial.step_among(dt, Default::default(), None, &mut in_order);
            widest = widest.max(together.tick.widest);
            for (a, b) in fleet.iter().zip(&others) {
                assert_eq!(a.at(), b.at());
                assert!(a.1 == b.1, "wheel {} at turn {i}", a.1.first);
            }
        }
        assert!(!together.imprints().is_empty());
        assert!(together.checkpoint().unwrap() == serial.checkpoint().unwrap());
        #[cfg(not(target_arch = "wasm32"))]
        if crate::workers::pool().is_some() {
            assert!(widest >= 2, "all eight trucks waited for each other");
        }
    }

    #[test]
    fn dry_guest_prints_match_immediate_loads_on_mud_and_snow() {
        struct Immediate(Driver);
        impl Guest for Immediate {
            fn at(&self) -> Location {
                self.0.at()
            }
            fn supports(&self, hold: &mut dyn FnMut(Location)) {
                self.0.supports(hold);
            }
            fn meet(&mut self, _: &mut dyn Ground, _: Location, _: f64) {
                unreachable!()
            }
            fn drive(&mut self, road: &mut dyn Road, origin: Location, dt: f64) {
                let (vehicle, controls) = self.0.vehicle(origin).unwrap();
                vehicle.step(dt, controls, &mut oxel_vehicle::rigid::Lent(road));
            }
        }

        for material in [crate::Material::Mud, crate::Material::Snow] {
            let world = || {
                crate::Domain::new_empty(crate::TestBed {
                    material,
                    depth: 0.3,
                    moisture: 0.85,
                    snow_density: 200.,
                    ..Default::default()
                })
            };
            let (mut a, mut b) = (world(), world());
            let mut car = Driver(
                Location::at_cell(-1, 16),
                Vehicle {
                    first: 4,
                    velocity: [0., 0., 3.],
                    ..Default::default()
                },
                Controls {
                    throttle: 0.7,
                    steer: 0.3,
                    ..Default::default()
                },
            );
            let mut immediate = Immediate(car.clone());
            for _ in 0..12 {
                a.step_among(1. / 60., Default::default(), None, &mut [&mut car]);
                b.step_among(1. / 60., Default::default(), None, &mut [&mut immediate]);
                assert!(car.1 == immediate.0.1);
            }
            assert!(!a.bed.map.imprints.is_empty());
            assert!(a.checkpoint().unwrap() == b.checkpoint().unwrap());
        }
    }

    #[test]
    fn regions_at_the_same_coordinates_match_serial_steps() {
        let worlds = || {
            [0., 0.3].map(|water| {
                crate::Domain::new_with_pickup(crate::TestBed {
                    water,
                    ..Default::default()
                })
            })
        };
        let (mut serial, mut together) = (worlds(), worlds());
        let step = |world: &mut crate::Domain| world.step(1. / 60., crate::Controls::default());
        for _ in 0..3 {
            serial.iter_mut().for_each(step);
            crate::Domain::step_regions(&mut together, step);
            for (a, b) in serial.iter().zip(&together) {
                assert_eq!(a.truck, b.truck);
                assert_eq!(a.inventory(), b.inventory());
            }
        }
    }

    #[test]
    fn a_dry_fleet_checks_for_displaced_water_once() {
        let mut world = crate::Domain::new_empty(crate::TestBed::default());
        let mut cars: [_; 8] = std::array::from_fn(|i| {
            Driver(
                Location::at_cell(1024 * i as i128, 0),
                Vehicle {
                    first: 4 + 4 * i,
                    ..Vehicle::default()
                },
                Controls::default(),
            )
        });
        let mut guests = cars.each_mut().map(|car| car as &mut (dyn Guest + Send));
        world.step_among(1. / 60., crate::Controls::default(), None, &mut guests);
        let bed = &world.bed;
        assert_eq!(bed.map.holders.len(), cars.len());
        // Once when the previous tick lets go, once when the first car comes.
        assert!(bed.searched > 0 && bed.searched <= 2 * bed.map.patches.len());
    }

    #[test]
    fn wet_fleet_rebuilds_its_search_after_restore() {
        let world = || {
            crate::Domain::new_with_pickup(crate::TestBed {
                water: 0.3,
                ..Default::default()
            })
        };
        let step = |w: &mut crate::Domain, guest: &mut Driver| {
            w.step_among(1. / 60., crate::Controls::default(), None, &mut [guest]);
        };
        let mut running = world();
        let mut car = Driver(
            Location::at_cell(128, 0),
            Vehicle {
                first: 4,
                ..Vehicle::default()
            },
            Controls::default(),
        );
        step(&mut running, &mut car);
        assert_eq!(running.bed.map.holders.len(), 2);
        assert!(running.bed.map.patches.iter().any(|t| t.contacted));
        // Drivers outside the domain save their own state at the same tick.
        let mut resumed = world();
        resumed.restore(&running.checkpoint().unwrap()).unwrap();
        let mut other = car.clone();
        step(&mut running, &mut car);
        step(&mut resumed, &mut other);
        assert_eq!(car.at(), other.at());
        assert_eq!(car.1, other.1);
        assert!(running.checkpoint().unwrap() == resumed.checkpoint().unwrap());
    }

    #[test]
    fn distant_cars_in_water_visit_only_nearby_contacts() {
        for (n, pickup) in [1, 2, 4, 8]
            .into_iter()
            .flat_map(|n| [(n, true), (n, false)])
        {
            let site = crate::TestBed {
                water: 0.3,
                ..Default::default()
            };
            let mut world = if pickup {
                crate::Domain::new_with_pickup(site)
            } else {
                crate::Domain::new_empty(site)
            };
            let mut cars: Vec<_> = (0..n)
                .map(|i| {
                    Driver(
                        Location::at_cell(1024 * (i + 1) as i128, 0),
                        Vehicle {
                            first: 4 + 4 * i,
                            ..Vehicle::default()
                        },
                        Controls::default(),
                    )
                })
                .collect();
            let mut guests: Vec<_> = cars
                .iter_mut()
                .map(|car| car as &mut (dyn Guest + Send))
                .collect();
            for tick in 0..3 {
                // Departed guests still hold water until the end of the tick.
                if tick == 2 {
                    guests.truncate(1);
                }
                let n = guests.len();
                world.bed.searched = 0;
                world.step_among(1. / 60., crate::Controls::default(), None, &mut guests);
                let bed = &world.bed;
                let held = bed.map.patches.iter().filter(|t| t.contacted).count();
                assert!(held >= n, "only {held} wet tiles for {n} cars");
                // At this spacing every wet cell has just one candidate.
                // Even the pickup must never compare two holders.
                assert_eq!(
                    bed.fleet
                        .comparisons
                        .load(std::sync::atomic::Ordering::Relaxed),
                    0,
                    "{n} guests, pickup {pickup}"
                );
                let vehicles = n + usize::from(pickup);
                let limit = 2 * bed.map.patches.len() + vehicles * 4 * 2 * 9;
                assert!(
                    bed.searched <= limit,
                    "{n} guests, pickup {pickup} visited {} tiles, limit {limit}",
                    bed.searched
                );
            }
        }
    }
}
