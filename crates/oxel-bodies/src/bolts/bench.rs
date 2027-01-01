//! A bench that a player can work at: which nut, which tool, how hard. It is a
//! system in the graph of a world, and what comes off it is thrown into that
//! world. It knows no key, no window and no renderer.
use crate::bolts::assembly::{Assembly, Loose};
use crate::bolts::carry::Carried;
use crate::bolts::part::{Mass, first, last, six, speed_at, times};
use crate::bolts::reach::{Reach, Spot, Stage, wrap};
use crate::bolts::scene::{Exhibit, Thing};
use crate::bolts::tool::{Tool, fingers};
use crate::bolts::tuning::Tuning;
use glam::{DQuat as Q, DVec3 as V};
use crate::{Bodies, Pose, Solid};
use oxel_ground::{Domain, Location};
use oxel_systems::params::{Params, Tuned, Walk};
use oxel_systems::{Body, Io, Keep, Next, Port, Push, Slot, Span, Step, Tape};
use std::sync::{Arc, Mutex};

/// What the player wants. Hand it over before every tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hands {
    /// Somebody stands here. The tool waits beside the nut, and without anybody
    /// it lies where it belongs.
    pub there: bool,
    /// 1 tightens, -1 loosens, and less is a slower finger on the trigger or a
    /// weaker arm.
    pub turn: f64,
    /// Both arms.
    pub hard: bool,
    /// How far fingers lean the nut, rad, about two axes across the bolt.
    pub lean: [f64; 2],
    /// Pull the plate off, once all nuts are gone.
    pub pull: bool,
    /// These count for one tick. The nut so many places further round, the tool
    /// so many places further in the box, and: put a nut on the bolt that has
    /// none, or the plate on its base.
    pub next: i32,
    pub tool: i32,
    pub put: bool,
}

/// Contact while a hand draws the nut clear of the exposed bolt. It
/// continues with the same twist in the world, where it can already hit
/// the flange. The hand can only pull as hard as its grip.
struct Taking {
    slot: Slot,
    way: V,
    start: V,
    left: f64,
}
impl Taking {
    fn draw(&mut self, nut: &Body, stand: &Body, dt: f64, speed: f64, grip: f64, arm: f64) -> Push {
        let h = self.left.min(dt);
        self.left -= h;
        let turn = Q::from_array(stand.turn);
        let away = turn * self.way;
        let at = V::from_array(nut.at.relative_to(stand.at));
        // The fingers can follow a nut for about two widths. A nut
        // flung beyond their reach no longer feels a pull or braking.
        if at.distance(turn * self.start) > 4. * arm {
            self.left = 0.;
            return Push {
                axes: nut.at.chart,
                six: [0.; 6],
            };
        }
        let v = first(&nut.twist) - speed_at(&stand.twist, at);
        let inverse = nut.mobility[0][0].max(1e-9);
        let pull = ((speed - v.dot(away)) / inverse).clamp(0., grip * h);
        // Friction on the flats takes spin out through the hand. Bound
        // the impulse by the available grip and by what would stop it.
        let spin = last(&nut.twist) - last(&stand.twist);
        let axis = spin.normalize_or_zero();
        let inverse = axis.dot(last(&times(&nut.mobility, &six(V::ZERO, axis))));
        let drag = (spin.length() / inverse.max(1e-9)).min(grip * arm * h);
        Push {
            axes: nut.at.chart,
            six: six(away * pull, -axis * drag),
        }
    }
}

/// The work on one bench. It lives in a port of the world.
pub struct Bench {
    pub kind: Exhibit,
    pub on: Carried,
    pub nut: usize,
    pub tool: usize,
    hands: Hands,
    taking: Option<Taking>,
    tuning: Tuning,
    /// Force of the arm now, N. It takes a while to pull hard.
    force: f64,
    /// The way of each tool, first of all that of the fingers, which have none.
    reach: [Reach; 4],
    /// The angle at which the handle began this stroke, while the hand pulls.
    from: Option<f64>,
    /// How long the tool has been stuck at a neighbour, s.
    stuck: f64,
    /// A nut or the plate is to go on as soon as the ring is up.
    puts: bool,
    /// Since when nobody has done anything, s.
    idle: f64,
    /// Most torque of this pull, N m, for the reading.
    most: f64,
}
/// Its place in the box.
const DRIVER: usize = 3;
/// A tool stays on the nut for this long after the last push, s.
const LINGER: f64 = 0.6;
/// So close is a tool where the hand wants it: m, m along the bolt, and rad.
const NEAR: [f64; 3] = [1.5e-3, 2.5e-3, 0.04];
/// A hand that gets no further tries again after this long, s.
const TRIES: f64 = 0.4;
/// The lower flange is up when it is this close below its lip, m.
const UP: f64 = 1.5e-3;
/// And so slow that a nut stays on its bolt, m/s.
const STILL: f64 = 0.02;
/// So fast do hands lift a plate, m/s. The engine for loose bodies presses out
/// about 2 mm a tick, and nuts that lie on the plate have to keep up.
const LIFT: f64 = 0.1;
/// They put it right within about this long, s.
const STEADY: f64 = 0.06;
/// A push of fingers along the bolt, N.
const PRESS: f64 = 5.;

impl Keep for Bench {
    fn keep(&mut self, tape: &mut Tape) {
        tape.refuse("the bench of a Domain cannot be saved yet");
    }
}
impl Bench {
    fn new(kind: Exhibit, on: Carried) -> Self {
        Self {
            kind,
            on,
            nut: 0,
            tool: 1,
            hands: Hands::default(),
            taking: None,
            tuning: kind.tuning(),
            force: 0.,
            reach: [0, 1, 2, 3].map(|k| Reach::new(kind.rack(k))),
            from: None,
            stuck: 0.,
            puts: false,
            idle: LINGER,
            most: 0.,
        }
    }
    /// From now on it works with these.
    fn tune(&mut self, to: &Tuning) {
        let all = &mut self.on.all;
        all.rubs(to.rub);
        all.fingers = [to.hand.grip, to.hand.spin];
        all.draw = to.hand.draw;
        all.tune_driver(&to.driver);
        self.on.max_lag = to.driver.max_lag;
        self.on.fall_pace = to.driver.fall_pace;
        self.tuning = to.clone();
    }
    /// The hands do their part of a tick.
    fn work(&mut self, dt: f64) {
        let bare = self.on.all.is_bare() || self.on.all.nuts[self.nut].gone;
        let works = self.hands.turn != 0. && !bare;
        self.idle = if works { 0. } else { self.idle + dt };
        if !works {
            self.force = 0.;
        }
        if self.tool == 0 {
            self.finger(works);
        }
        for k in 1..4 {
            self.carry(k, works, bare, dt);
        }
        self.raise(dt);
        self.most = self.most.max(self.on.all.torque().abs());
    }
    /// Bare fingers on the nut.
    fn finger(&mut self, works: bool) {
        let (i, Hands { turn, lean, .. }) = (self.nut, self.hands);
        let all = &mut self.on.all;
        if !works {
            all.squeeze(0.);
            if self.idle > LINGER || all.is_bare() || all.nuts[i].gone {
                all.leave();
            }
            return;
        }
        if all.tool().is_none_or(|t| t.nut != i) {
            all.take(Tool::Fingers, i, 0.);
            self.most = 0.;
        }
        all.press(
            if turn > 0. { PRESS } else { -0.2 * PRESS },
            V::new(lean[0], 0., lean[1]),
        );
        all.squeeze(-turn);
    }
    /// Whether tool `k` is a body now, near its nut.
    fn is_out(&self, k: usize) -> bool {
        let all = &self.on.all;
        k > 0 && k == self.tool && all.tool().is_some_and(|t| !matches!(t.tool, Tool::Fingers))
    }
    /// The places on the way of tool `k` to its nut.
    fn spot(&self, k: usize) -> Spot {
        let (kind, reach) = (self.kind, self.reach[k]);
        let (rack, i) = (kind.rack(k), reach.nut);
        let base = &self.on.all.all.parts[self.on.all.base];
        let [wait, ready] = kind.waits(k);
        let out = kind.angle(i);
        // Outside of where the nut belongs, whatever became of it.
        let place = V::new(out.sin(), 0., out.cos()) * kind.circle();
        let high = kind.face() + 0.5 * kind.joint().height;
        let mut wait = Spot::new(place + V::Y * high, out).off(wait[0], wait[1]);
        let mut round = rack.round;
        if k == DRIVER {
            (wait.way, round) = (kind.hangs(i), kind.hangs(i));
        }
        match reach.stage {
            Stage::Rack => rack,
            // Off its peg first, and then to the height at which it goes in.
            Stage::Up => Spot {
                high: rack.high.max(wait.high - kind.drop()),
                // The handle points away from the stand, all the way round it.
                way: round,
                ..rack
            },
            Stage::Out => wait,
            Stage::Over | Stage::On => {
                let way = if k == DRIVER {
                    kind.hangs(i)
                } else if let (Stage::On, Some((_, way))) = (reach.stage, self.on.all.jaws()) {
                    // The hand feels which flats it is on.
                    self.on.all.fits(i, way)
                } else if let Some(way) = reach.grip {
                    // Straight off first. Turned on the nut it would jam.
                    way
                } else {
                    let ahead = 0.5 * self.tuning.hand.stroke * self.way();
                    self.on.all.fits(i, out + ahead)
                };
                // A bolt without its nut may be falling, and no hand goes along.
                let (at, leans) = if self.on.all.nuts[i].gone {
                    (place + V::Y * high, Q::IDENTITY)
                } else {
                    (base.own(self.on.all.nut(i).0), self.on.all.leans(i))
                };
                match reach.stage {
                    Stage::On => Spot::new(at, way),
                    _ => {
                        // Off along the bolt, which may lean.
                        let off = Q::from_rotation_y(way) * V::new(0., ready[1], ready[0]);
                        Spot::new(at + leans * off, way)
                    }
                }
            }
        }
    }
    /// How the jaws of tool `k` have to turn. Those of a driver find the nearest
    /// flats, whichever way its handle points.
    fn aim(&self, k: usize) -> (V, f64) {
        let Reach { spot, nut, .. } = self.reach[k];
        let way = if k == DRIVER {
            let now = self.on.all.jaws().map_or(spot.way, |j| j.1);
            self.on.all.fits(nut, now)
        } else {
            spot.way
        };
        (spot.at(), way)
    }
    /// Which way the handle starts ahead of the middle of its stroke.
    fn way(&self) -> f64 {
        if self.hands.turn < 0. { -1. } else { 1. }
    }
    /// Tool `k` goes to work, waits, or goes back to where it lies.
    fn carry(&mut self, k: usize, works: bool, bare: bool, dt: f64) {
        let mine = k == self.tool;
        let same = self.reach[k].nut == self.nut && !bare;
        // A wheel that has come off stands where the tool would wait.
        let away = self.on.all.is_bare();
        let wants = if away || !mine || !(self.hands.there || works || self.idle < LINGER) {
            Stage::Rack
        } else if works && same {
            Stage::On
        } else if same && self.idle < LINGER {
            // Whoever stops for a moment leaves it where it is.
            self.reach[k].stage.max(Stage::Out)
        } else {
            Stage::Out
        };
        // It is on the nut, and the hand pulls until it needs a new grip.
        if self.from.is_some() && mine {
            if wants == Stage::On && !self.pull(k, dt) {
                return;
            }
            self.let_go(k);
        }
        let now = self.reach[k].stage;
        // Whoever changed his mind has let go of it. It becomes a body again
        // outside the nut and nowhere else.
        let wants = if now > Stage::Out && !self.is_out(k) {
            wants.min(Stage::Out)
        } else {
            wants
        };
        if now < Stage::Out && mine {
            self.reach[k].nut = self.nut;
        }
        let goal = self.spot(k);
        let there = self.reach[k].go(&goal, self.tuning.hand.carries, dt);
        if self.is_out(k) {
            let aim = self.aim(k);
            self.on.all.guide(Some(aim));
        }
        if !there {
            return;
        }
        let near = !self.is_out(k) || self.is_near(k, &goal);
        if now == Stage::Over && near && self.reach[k].grip.take().is_some() && wants == Stage::On {
            // It is off the nut, and now it turns back for the next stroke.
            return;
        }
        if now == Stage::Out && now >= wants && (near || self.reach[k].late > TRIES) {
            // Out here it touches nothing, and its body may rest.
            if self.is_out(k) {
                self.on.all.leave();
            }
            if mine {
                self.reach[k].nut = self.nut;
            }
        }
        match now {
            Stage::On if near && wants == Stage::On => {
                self.on.all.guide(None);
                self.from = self.on.all.jaws().map(|j| j.1);
                self.stuck = 0.;
            }
            // It does not fit on like this. Off again, and once more.
            Stage::On if near || self.reach[k].late > TRIES => self.reach[k].to(Stage::Over),
            Stage::On => {}
            _ if now < wants && near => {
                if now == Stage::Out {
                    let (at, way) = self.aim(k);
                    let mut tool = self.kind.tools()[k].1;
                    if let Tool::Driver(d) = &mut tool {
                        *d = crate::bolts::Driver::configured(d.wide, &self.tuning.driver);
                    }
                    self.on.all.bring(tool, self.nut, at, way);
                    self.most = 0.;
                }
                self.reach[k].to(now.next());
            }
            _ if now > wants && (near || self.reach[k].late > TRIES) => {
                self.reach[k].to(now.before());
            }
            _ => {}
        }
    }
    /// The body of the tool is where the hand wants it.
    fn is_near(&self, k: usize, goal: &Spot) -> bool {
        let Some((at, way)) = self.on.all.jaws() else {
            return true;
        };
        let off = at - goal.at();
        off.x.hypot(off.z) < NEAR[0]
            && off.y.abs() < NEAR[1]
            && (k == DRIVER || wrap(way - goal.way).abs() < NEAR[2])
    }
    /// The hand works with tool `k` on the nut. Returns whether it has to take
    /// a new grip.
    fn pull(&mut self, k: usize, dt: f64) -> bool {
        let Hands { turn, hard, .. } = self.hands;
        self.feel(k);
        let all = &mut self.on.all;
        let Tool::Spanner(_) = self.kind.tools()[k].1 else {
            all.squeeze(-turn);
            return false;
        };
        let hand = &self.tuning.hand;
        let most = hand.arm * if hard { 2. } else { 1. };
        self.force = (self.force + most * dt / hand.swells).min(most * turn.abs());
        all.push(-self.force * turn.signum(), hand.swing);
        self.stuck = if all.is_blocked() {
            self.stuck + dt
        } else {
            0.
        };
        let way = all.jaws().map_or(0., |j| j.1);
        let gone = self.from.map_or(0., |from| wrap(way - from));
        gone.abs() > hand.stroke || self.stuck > 0.15
    }
    /// The hand is where the tool has gone.
    fn feel(&mut self, k: usize) {
        if let Some((at, way)) = self.on.all.jaws() {
            let spot = &mut self.reach[k].spot;
            *spot = Spot::new(at, if k == DRIVER { spot.way } else { way });
        }
    }
    /// The hand stops, wherever the tool is now.
    fn let_go(&mut self, k: usize) {
        let all = &mut self.on.all;
        all.push(0., 0.);
        all.squeeze(0.);
        self.feel(k);
        self.from = None;
        self.reach[k].to(Stage::Over);
        self.reach[k].grip = Some(self.reach[k].spot.way);
    }
    /// The other hand holds the lower flange up while fingers start a nut, and
    /// brings it up for one. Then it lets go.
    fn raise(&mut self, dt: f64) {
        let fingers = self.tool == 0 && self.idle < LINGER && !self.on.all.is_bare();
        let holds = self.puts || fingers && (self.on.all.is_lifted() || self.nuts() <= 1);
        self.on
            .all
            .lift(holds.then_some(self.tuning.hand.raise), dt);
    }
    /// Nobody does anything, and nothing moves.
    fn rests(&self) -> bool {
        let none = Hands {
            there: self.hands.there,
            lean: self.hands.lean,
            hard: self.hands.hard,
            ..Hands::default()
        };
        let lie = |k: usize| {
            let (reach, out) = (&self.reach[k], self.hands.there && k == self.tool);
            let out = out && !self.on.all.is_bare();
            let wants = if out { Stage::Out } else { Stage::Rack };
            reach.stage == wants && reach.spot == self.spot(k) && (!out || reach.nut == self.nut)
        };
        self.hands == none
            && self.taking.is_none()
            && !self.puts
            && self.on.all.is_asleep()
            && !self.on.is_landing()
            && self.on.all.tool().is_none()
            && !self.on.all.is_lifted()
            && (1..4).all(lie)
    }
    /// Nuts that are on their bolts.
    fn nuts(&self) -> usize {
        self.on.all.nuts.iter().filter(|n| !n.gone).count()
    }
    /// Three short facts: the pull of this bolt, the torque, and what comes of
    /// it all.
    pub fn gauges(&self) -> Vec<(&'static str, String)> {
        let all = &self.on.all;
        let pull = all.tension(self.nut);
        // A loaded bolt can have no wrench on it at all. Peak contact
        // torque includes the short blows that a driver transmits.
        let torque = self.most.max(all.torque().abs());
        let whole = if all.is_bare() {
            "off".into()
        } else {
            match (self.kind, all.gasket()) {
                (Exhibit::Flange, Some(bed)) => format!("{:.1} MPa", bed.weakest() * 1e-6),
                _ => {
                    let at = all.all.parts[all.plate].at;
                    format!("{:.2} mm", at.x.hypot(at.z) * 1e3)
                }
            }
        };
        vec![
            ("Pull", format!("{:.1} kN", pull.max(0.) * 1e-3 + 0.)),
            ("Peak torque", format!("{torque:.0} N m")),
            (
                if self.kind == Exhibit::Wheel {
                    "Off centre"
                } else {
                    "Min stress"
                },
                whole,
            ),
        ]
    }
}
/// Something to draw: a place in [`crate::bolts::shapes()`], and where it is.
#[derive(Clone, Copy, Debug)]
pub struct Piece {
    pub shape: usize,
    pub at: Location,
    /// Its axes in the world, x, y, z, w.
    pub turn: [f64; 4],
}

/// Where one hand grips a tool, nut or plate at a bench.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grip {
    pub at: Location,
    /// Direction the palm faces, unit vector in world axes.
    pub palm: [f64; 3],
    /// Direction the fingers point, unit vector in world axes (or zero for auto).
    pub along: [f64; 3],
    /// 0 for an open/flat hold, 1 for a closed wrap around a handle.
    pub curl: f64,
}

/// Where a person stands to work at a bench and where both hands are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Worker {
    pub stands: Location,
    /// Yaw the person faces, from +Z toward +X, radians.
    pub heading: f64,
    /// Left and right hands.
    pub hands: [Option<Grip>; 2],
    /// Horizontal pull/push force the hands exert on the tool in world `[x, z]`, N.
    pub pull: [f64; 2],
}

/// A bench in a world.
pub struct Works {
    bench: Port<Bench>,
    bodies: Bodies,
    /// The body that carries it. The system looks at it too.
    stand: Arc<Mutex<Slot>>,
    /// What came off: the body, whether it is the plate, and its shape.
    thrown: Vec<(Slot, bool, usize)>,
    /// Where the stand's body has the plate and the ring. What lies on them goes
    /// along.
    plate: Option<V>,
    sunk: f64,
    /// Mass of the plate, of the ring and of one nut, kg.
    weighs: [f64; 3],
    kind: Exhibit,
    /// How often the whole bench was put somewhere. Nothing may be drawn on its
    /// way between the ticks before and after.
    pub placed: u64,
    tuning: Tuned<Tuning>,
    /// Up to which change of these the bench has them.
    tuned: u64,
}
/// So many loose nuts lie about at most. The oldest goes first.
const LITTER: usize = 24;

impl Works {
    /// Puts a bench on the ground at `at`, its front towards `heading`, from
    /// +Z towards +X.
    pub fn new(
        world: &mut Domain,
        bodies: &Bodies,
        kind: Exhibit,
        at: Location,
        heading: f64,
    ) -> Self {
        let ports = world.ports();
        let g = world
            .graph()
            .look(&ports.gravity)
            .down(at, world.graph().now());
        let all = kind.ready(g);
        let plate = plate(&all);
        let weighs = kind.weighs(&all);
        let solid = kind.stand(weighs, plate, all.sunk().max(0.), kind.bolts());
        let seat = kind.seat();
        let own = (seat.0 - V::from_array(solid.centre_of_mass()), seat.1);
        let bench = Bench::new(kind, Carried::new(all, own));
        let name = format!("bench {}", world.graph().systems().len());
        let bench = world.graph_mut().port(name.clone(), "", bench);
        let slot = bodies.add(world, solid, ground(world, at, heading));
        let stand = Arc::new(Mutex::new(slot));
        let (port, seen) = (bench.clone(), stand.clone());
        world.graph_mut().add(name, Step::new(0), move |w| {
            // The arm pushes before the bodies move.
            w.rank(Domain::TOUCH - 1);
            let bench = w.writes(&port);
            let sense = seen.clone();
            let bodies = w.senses(
                &ports.bodies,
                move |all| {
                    all.last(*sense.lock().expect("no holder of the lock panicked"))
                        .map(|b| b[0].twist)
                },
                |was, is| was != is,
            );
            let (gravity, pushes) = (w.reads(&ports.gravity), w.gives(&ports.pushes));
            move |io: &Io, over: Span| {
                let slot = *seen.lock().expect("no holder of the lock panicked");
                let Some(body) = io.read(&bodies).last(slot).map(|b| b[0]) else {
                    return Next::Sleep;
                };
                let mut bench = io.write(&bench);
                if let Some(mut take) = bench.taking.take()
                    && bench.hands.there
                    && let Some(nut) = io.read(&bodies).last(take.slot).map(|b| b[0])
                {
                    let hand = &bench.tuning.hand;
                    let speed = if bench.kind == Exhibit::Flange {
                        hand.aside
                    } else {
                        hand.carries
                    };
                    let push = take.draw(
                        &nut,
                        &body,
                        over.dt(),
                        speed,
                        hand.draw,
                        0.5 * bench.kind.joint().flats,
                    );
                    io.give(&pushes).give(take.slot, 0, push, over);
                    if take.left > 0. {
                        bench.taking = Some(take);
                    }
                }
                bench.work(over.dt());
                let down = io.read(&gravity).at(body.at, 0., over.from);
                let down = V::from_array(down);
                let own = bench.on.base(&body).1.conjugate() * down;
                bench.haul(own, over.dt());
                let push = bench.on.step(&body, down, over.dt());
                if let Some(push) = push {
                    io.give(&pushes).give(slot, 0, push, over);
                }
                if bench.rests() {
                    Next::Sleep
                } else {
                    Next::Again
                }
            }
        });
        Self {
            bench,
            bodies: bodies.clone(),
            stand,
            thrown: vec![],
            plate,
            sunk: 0.,
            weighs,
            kind,
            placed: 0,
            tuning: Tuned::new(kind.tuning()),
            tuned: 0,
        }
    }
    fn slot(&self) -> Slot {
        *self.stand.lock().expect("no holder of the lock panicked")
    }
    /// The body that carries it.
    pub fn body(&self, world: &Domain) -> Option<Body> {
        self.bodies.state(world, self.slot())
    }
    /// Everything as new, here.
    pub fn place(&mut self, world: &mut Domain, at: Location, heading: f64) {
        self.placed += 1;
        for (slot, ..) in self.thrown.drain(..) {
            self.bodies.remove(world, slot);
        }
        let g = world
            .graph()
            .look(&world.ports().gravity)
            .down(at, world.graph().now());
        let all = self.kind.ready(g);
        let own = self.bench(world).on.own;
        let mut bench = Bench::new(self.kind, Carried::new(all, own));
        bench.tune(&self.tuning);
        *world.graph_mut().edit(&self.bench) = bench;
        let pose = ground(world, at, heading);
        self.swap(world, pose, [[0.; 3]; 2]);
    }
    /// The stand gets the weight of what is on it now.
    fn swap(&mut self, world: &mut Domain, pose: Pose, [speed, spin]: [[f64; 3]; 2]) {
        let nuts = {
            let bench = self.bench(world);
            let all = &bench.on.all;
            let (plate, sunk, nuts) = (plate(all), all.sunk().max(0.), bench.nuts());
            drop(bench);
            (self.plate, self.sunk) = (plate, sunk);
            nuts
        };
        let solid = self.kind.stand(self.weighs, self.plate, self.sunk, nuts);
        let seat = self.kind.seat();
        let own = (seat.0 - V::from_array(solid.centre_of_mass()), seat.1);
        let was = std::mem::replace(&mut world.graph_mut().edit(&self.bench).on.own, own).0;
        // Its middle is elsewhere now, and that goes at a speed of its own.
        let shift = Q::from_array(pose.turn) * (was - own.0);
        let speed = V::from_array(speed) + V::from_array(spin).cross(shift);
        self.bodies.remove(world, self.slot());
        let slot = self
            .bodies
            .throw(world, solid, pose, speed.to_array(), spin);
        *self.stand.lock().expect("no holder of the lock panicked") = slot;
    }
    pub fn bench<'w>(&'w self, world: &'w Domain) -> impl std::ops::Deref<Target = Bench> + 'w {
        world.graph().look(&self.bench)
    }
    /// Before every tick, also when nobody works here. What came off in the
    /// last one is a body of the world from now on.
    pub fn hands(&mut self, world: &mut Domain, hands: Hands) {
        self.tidy(world);
        if self.tuning.news(&mut self.tuned) {
            world.graph_mut().edit(&self.bench).tune(&self.tuning);
        }
        let (rests, was) = {
            let bench = self.bench(world);
            (bench.rests(), bench.hands)
        };
        if rests && hands == was {
            return;
        }
        let mut found = None;
        let put = {
            let mut bench = world.graph_mut().edit(&self.bench);
            let bench = &mut *bench;
            bench.hands = hands;
            let nuts = bench.on.all.nuts.len() as i32;
            if hands.next != 0 || hands.tool != 0 {
                if bench.from.is_some() {
                    bench.let_go(bench.tool);
                }
                if hands.tool != 0 || bench.tool == 0 {
                    bench.on.all.leave();
                }
                (bench.force, bench.most, bench.puts) = (0., 0., false);
                bench.idle = bench.idle.max(LINGER);
                bench.nut = (bench.nut as i32 + hands.next).rem_euclid(nuts) as usize;
                bench.tool = (bench.tool as i32 + hands.tool).rem_euclid(4) as usize;
            }
            if !hands.there {
                bench.idle = bench.idle.max(LINGER);
            }
            // A hand that pulls the flange off, or goes away, puts nothing on.
            bench.puts &= hands.there && !hands.pull;
            let (all, i) = (&mut bench.on.all, bench.nut);
            let mut put = (hands.put || bench.puts) && (all.is_bare() || all.nuts[i].gone);
            // The bolts are down with the ring, so somebody has to lift it.
            let ring = all.all.parts[all.foot].speed().length();
            bench.puts = put && !all.is_bare() && (all.sunk() > UP || ring > STILL);
            put &= !bench.puts;
            if put {
                found = Some(all.is_bare());
                if all.is_bare() {
                    all.mount();
                } else {
                    all.fit(i);
                    // Only fingers start a nut.
                    if bench.tool != 0 {
                        all.leave();
                    }
                    (bench.tool, bench.from) = (0, None);
                    all.take(Tool::Fingers, i, 0.);
                    bench.idle = -4.;
                }
            }
            put
        };
        if !put {
            return;
        }
        // It is the last one that lies about, so that no other moves up a place.
        let whole = |t: &(Slot, bool, usize)| {
            t.1 == (found == Some(true)) && t.2 != Thing::Torn.shape(self.kind)
        };
        if let Some(k) = self.thrown.iter().rposition(whole) {
            let (slot, ..) = self.thrown.remove(k);
            self.bodies.remove(world, slot);
        }
        self.weigh(world);
    }
    /// The stand is as heavy as what is on it.
    fn weigh(&mut self, world: &mut Domain) {
        let (Some(pose), Some(body)) = (self.bodies.pose(world, self.slot()), self.body(world))
        else {
            return;
        };
        let [a, b, c, d, e, f] = body.twist;
        self.swap(world, pose, [[a, b, c], [d, e, f]]);
    }
    /// Throws what has come off into the world.
    fn tidy(&mut self, world: &mut Domain) {
        let (none, plate, sunk) = {
            let all = &self.bench(world).on.all;
            // A ring that falls is where it lands.
            let ring = &all.all.parts[all.foot];
            let falls = all.foot != all.base && ring.speed().length() > 0.02;
            let sunk = if falls { self.sunk } else { all.sunk().max(0.) };
            (all.loose.is_empty(), plate(all), sunk)
        };
        if none {
            let went = plate.zip(self.plate).map(|(is, was)| is.distance(was));
            if went > Some(1e-3) || (sunk - self.sunk).abs() > 2e-3 {
                self.weigh(world);
            }
            return;
        }
        let Some(body) = self.body(world) else { return };
        let loose = std::mem::take(&mut world.graph_mut().edit(&self.bench).on.all.loose);
        for loose in loose {
            let part = loose.part;
            let (thing, (at, turn), [speed, spin]) = {
                let on = &self.bench(world).on;
                let (place, axes) = (on.place(&body, part.at, part.turn), on.base(&body).1);
                let arm = V::from_array(place.0.relative_to(body.at));
                let speed = speed_at(&body.twist, arm) + axes * part.speed();
                let spin = last(&body.twist) + axes * part.spin();
                (self.bench(world).thing(&loose), place, [speed, spin])
            };
            let plate = loose.nut.is_none();
            let solid: Solid = self.kind.loose(plate, part.weight());
            let pose = Pose {
                at,
                turn: turn.to_array(),
            };
            let slot = self
                .bodies
                .throw(world, solid, pose, speed.to_array(), spin.to_array());
            // Only a nut actually taken off by the operator gets a pull.
            // A failed bolt and a nut shaken loose fall unaided.
            if loose.held && !loose.stub {
                let mut bench = world.graph_mut().edit(&self.bench);
                if bench.hands.there && bench.hands.turn < 0. && loose.nut == Some(bench.nut) {
                    let out = if self.kind == Exhibit::Flange {
                        part.at.with_y(0.).normalize_or_zero()
                    } else {
                        V::Y
                    };
                    let way = bench.on.own.1 * out;
                    let start = bench.on.own.0 + bench.on.own.1 * part.at;
                    bench.taking = Some(Taking {
                        slot,
                        way,
                        start,
                        left: 0.10,
                    });
                }
            }
            self.thrown.push((slot, plate, thing.shape(self.kind)));
        }
        while self.thrown.iter().filter(|t| !t.1).count() > LITTER {
            let old = self.thrown.iter().position(|t| !t.1).unwrap_or(0);
            let (slot, ..) = self.thrown.remove(old);
            self.bodies.remove(world, slot);
        }
        self.weigh(world);
    }
    /// Everything to draw, after a tick. A thing stays at its place in the list
    /// for as long as it has its shape, so two ticks can be blended by place.
    pub fn pieces(&self, world: &Domain) -> Vec<Piece> {
        let mut out = vec![];
        let mut put = |shape: usize, at: Location, turn: Q| {
            let turn = turn.to_array();
            out.push(Piece { shape, at, turn });
        };
        let (Some(pose), Some(body)) = (self.bodies.pose(world, self.slot()), self.body(world))
        else {
            return out;
        };
        put(
            Thing::Stand.shape(self.kind),
            pose.at,
            Q::from_array(pose.turn),
        );
        let bench = self.bench(world);
        let seen = |(thing, at, turn): (Thing, V, Q)| {
            let (at, turn) = bench.on.place(&body, at, turn);
            (thing.shape(self.kind), at, turn)
        };
        // The plate, then the nuts, on the bench or just off it or lying about.
        let on = bench.things().into_iter().map(&seen);
        let off = |plate: bool| {
            let lie = self.thrown.iter().filter(move |t| t.1 == plate);
            let lie = lie.filter_map(|(slot, _, shape)| {
                let pose = self.bodies.pose(world, *slot)?;
                Some((*shape, pose.at, Q::from_array(pose.turn)))
            });
            let fresh = bench.on.all.loose.iter();
            let fresh = fresh.filter(move |l| l.nut.is_none() == plate);
            lie.chain(fresh.map(|l| seen((bench.thing(l), l.part.at, l.part.turn))))
        };
        let tool = bench.tools_at().into_iter().map(seen);
        for (shape, at, turn) in off(true).chain(on).chain(off(false)).chain(tool) {
            put(shape, at, turn);
        }
        out
    }
    /// Where somebody stands to work at this bench and where both hands grip the
    /// active tool, nut or plate.
    pub fn worker(&self, world: &Domain) -> Option<Worker> {
        let body = self.body(world)?;
        let bench = self.bench(world);
        let all = &bench.on.all;
        let stand_turn = Q::from_array(body.turn);
        let stand_pos = |off: V| {
            let mut at = body.at.translated((stand_turn * off).to_array());
            at.local[1] = world.sample(at).height;
            at
        };
        let to_world = |at: V, turn: Q| bench.on.place(&body, at, turn);
        let active = bench.nut;

        // Where the person stands: clear of the stand and facing the active nut,
        // shifted slightly so the right shoulder lines up comfortably behind the handle.
        let (mut stands, mut face_target) = match self.kind {
            Exhibit::Wheel => {
                // Wheel axle runs along stand +Z; person stands in front of the wheel face.
                let (nut_at, _) = if all.nuts[active].gone {
                    (V::ZERO, Q::IDENTITY)
                } else {
                    all.nut(active)
                };
                let (nut_world, _) = to_world(nut_at, Q::IDENTITY);
                let stands = stand_pos(V::new(-0.08, 0., 0.68));
                (stands, nut_world)
            }
            Exhibit::Flange => {
                // Stand outside the active bolt, clear of the 0.30 m braces, with lateral
                // offset so stepping forward clears the pipe while keeping the spanner in reach.
                let a = self.kind.angle(active);
                let out = V::new(a.sin(), 0., a.cos());
                let left = V::new(-out.z, 0., out.x);
                let stands = stand_pos(out * 0.52 + left * 0.18);
                let (mid, _) = to_world(V::ZERO, Q::IDENTITY);
                (stands, mid)
            }
        };
        let mut to_bench = face_target.relative_to(stands);
        let mut heading = to_bench[0].atan2(to_bench[2]);

        let grip_on = |at: Location, palm: V, thumb: V, side: usize, curl: f64| {
            let palm = palm.normalize_or(V::Y);
            let thumb = thumb.normalize_or(V::Y);
            let along = if side == 0 {
                thumb.cross(palm)
            } else {
                palm.cross(thumb)
            }
            .normalize_or(V::Y);
            Grip {
                at,
                palm: palm.to_array(),
                along: along.to_array(),
                curl,
            }
        };

        let mut hands = [None; 2];
        let pulling_plate = bench.hands.pull && !all.is_bare() && all.nuts.iter().all(|n| n.gone);
        if pulling_plate {
            let plate = &all.all.parts[all.plate];
            let (p_at, p_turn) = to_world(plate.at, plate.turn);
            let rim = self.kind.rim();
            let left_world = Q::from_rotation_y(heading) * V::X;
            for (i, sign) in [(0, 1.), (1, -1.)] {
                let side_dir = (left_world * sign).normalize_or(V::X);
                let at = p_at.translated((side_dir * rim).to_array());
                let up_axis = (p_turn * V::Y).normalize_or(V::Y);
                hands[i] = Some(grip_on(at, -side_dir, up_axis, i, 0.85));
            }
            return Some(Worker {
                stands,
                heading,
                hands,
                pull: [0.; 2],
            });
        }

        let mut pull = [0.; 2];
        let k = bench.tool;
        let tools = bench.tools_at();
        match self.kind.tools()[k].1 {
            Tool::Fingers => {
                if !all.is_bare() && !all.nuts[active].gone {
                    let (n_at, n_turn) = all.nut(active);
                    let (at, turn) = to_world(
                        n_at + n_turn * (V::Y * (0.5 * self.kind.joint().height)),
                        n_turn,
                    );
                    let axis = turn * V::Y;
                    let back = Q::from_rotation_y(heading) * V::Z;
                    hands[1] = Some(grip_on(at, -axis, back, 1, 0.65));
                }
                if all.is_lifted() || bench.puts {
                    let ring = &all.all.parts[all.foot];
                    let (r_at, _) = to_world(ring.at, ring.turn);
                    let toward = Q::from_rotation_y(heading) * V::NEG_Z;
                    let at = r_at.translated((toward * self.kind.rim()).to_array());
                    hands[0] = Some(grip_on(at, V::Y, -toward, 0, 0.8));
                }
            }
            Tool::Spanner(s) => {
                if bench.reach[k].stage > Stage::Rack || bench.is_out(k) {
                    let (_, t_at, t_turn) = tools[k - 1];
                    let (w_at, w_turn) = to_world(t_at, t_turn);
                    let two_hands = k == 2 || bench.hands.hard;
                    // Torque about the bolt axis produces a tangential hand force along +X of
                    // the spanner; step around and brace opposite it when pulling hard.
                    let torque = all.torque();
                    let lever = (0.85 * s.length).max(0.2);
                    let force_n = torque / lever;
                    let effort = (force_n.abs() / 450.).clamp(0., 1.);
                    let push_world = w_turn * (V::X * force_n);
                    if bench.is_out(k) && two_hands && effort > 0.02 {
                        let push_stand = (bench.on.own.1 * (t_turn * V::X) * force_n).with_y(0.);
                        let horiz_effort = (push_stand.length() / 450.).clamp(0., 1.);
                        let push_local = push_stand.normalize_or_zero();
                        match self.kind {
                            Exhibit::Flange => {
                                let a = self.kind.angle(active);
                                let out = V::new(a.sin(), 0., a.cos());
                                let left = V::new(-out.z, 0., out.x);
                                let base = out * 0.52 + left * 0.18;
                                let grip_local =
                                    (t_at + t_turn * V::new(0., 0., 0.45 * s.length)).with_y(0.);
                                let follow = grip_local.normalize_or(out);
                                let brace = follow * 0.56 - push_local * (0.26 * horiz_effort);
                                let mix = 0.25 + 0.75 * horiz_effort;
                                let mut spot = base.lerp(brace, mix);
                                let r = spot.length().clamp(0.52, 0.72);
                                spot = spot.normalize_or(out) * r;
                                stands = stand_pos(spot);
                            }
                            Exhibit::Wheel => {
                                let spot = V::new(
                                    -0.08 - push_local.x * (0.22 * horiz_effort),
                                    0.,
                                    0.68 + 0.10 * effort,
                                );
                                stands = stand_pos(spot);
                            }
                        }
                        to_bench = face_target.relative_to(stands);
                        heading = to_bench[0].atan2(to_bench[2]);
                    }
                    // Handle runs along +Z at y = s.lift from -0.35*length to 0.71*length.
                    // Keep grips on the shaft within horizontal reach of the torso and avoid
                    // crossing the left and right arms as the spanner sweeps around the nut.
                    let shaft_dir = w_turn * V::Z;
                    let shaft_origin =
                        w_at.translated((w_turn * V::new(0., s.lift, 0.)).to_array());
                    let rel_o = V::from_array(shaft_origin.relative_to(stands));
                    let o_xz = V::new(rel_o.x, 0., rel_o.z);
                    let d_xz = V::new(shaft_dir.x, 0., shaft_dir.z);
                    let z_lo = -0.25 * s.length;
                    let z_hi = 0.62 * s.length;
                    let reach_max = 0.50;
                    // Closest shaft station within reach_max of `stands` in XZ.
                    let clamp_z = |want: f64| -> f64 {
                        let z = want.clamp(z_lo, z_hi);
                        if (o_xz + d_xz * z).length() <= reach_max {
                            return z;
                        }
                        let a = d_xz.length_squared();
                        if a < 1e-6 {
                            return z;
                        }
                        let b = 2. * o_xz.dot(d_xz);
                        let c = o_xz.length_squared() - reach_max * reach_max;
                        let disc = b * b - 4. * a * c;
                        if disc >= 0. {
                            let root = disc.sqrt();
                            let r0 = ((-b - root) / (2. * a)).clamp(z_lo, z_hi);
                            let r1 = ((-b + root) / (2. * a)).clamp(z_lo, z_hi);
                            if (r0 - z).abs() < (r1 - z).abs() {
                                r0
                            } else {
                                r1
                            }
                        } else {
                            (-b / (2. * a)).clamp(z_lo, z_hi)
                        }
                    };
                    let outer_z = clamp_z(0.50 * s.length);
                    let gap = (0.18 * s.length).min(0.11);
                    let inner_z = clamp_z((outer_z - gap).max(z_lo));
                    let left_axis = Q::from_rotation_y(heading) * V::X;
                    // Place the leftward hand at whichever station lies further left so arms never cross.
                    let (left_z, right_z) = if two_hands && shaft_dir.dot(left_axis) > 0. {
                        (outer_z, inner_z)
                    } else {
                        (inner_z, outer_z)
                    };
                    let handle_dir = w_turn * V::NEG_Z;
                    let palm_down = w_turn * V::NEG_Y;
                    let r_at = shaft_origin.translated((shaft_dir * right_z).to_array());
                    let r_rel = r_at.relative_to(stands);
                    if r_rel[1] > 0.45 && r_rel[0].hypot(r_rel[2]) < 0.64 {
                        hands[1] = Some(grip_on(r_at, palm_down, handle_dir, 1, 1.));
                        pull = [push_world.x, push_world.z];
                        if two_hands {
                            let l_at = shaft_origin.translated((shaft_dir * left_z).to_array());
                            let l_rel = l_at.relative_to(stands);
                            if l_rel[0].hypot(l_rel[2]) < 0.64 {
                                hands[0] = Some(grip_on(l_at, palm_down, handle_dir, 0, 1.));
                            }
                        }
                    }
                }
            }
            Tool::Driver(_) => {
                if bench.reach[k].stage > Stage::Rack || bench.is_out(k) {
                    let (_, m_at, m_turn) = tools[3];
                    let (w_at, w_turn) = to_world(m_at, m_turn);
                    let reach_y = if self.kind == Exhibit::Wheel {
                        0.13
                    } else {
                        0.052
                    };
                    let up = 0.5 * self.kind.joint().height + reach_y;
                    let grip_local = V::new(0., up + 0.108, 0.082);
                    let steady_local = V::new(0., up + 0.145, 0.005);
                    let r_at = w_at.translated((w_turn * grip_local).to_array());
                    if r_at.relative_to(stands)[1] > 0.45 {
                        hands[1] = Some(grip_on(r_at, w_turn * V::NEG_Y, w_turn * V::NEG_Z, 1, 1.));
                        if bench.hands.hard || bench.hands.turn != 0. {
                            let l_at = w_at.translated((w_turn * steady_local).to_array());
                            hands[0] =
                                Some(grip_on(l_at, w_turn * V::NEG_Y, w_turn * V::NEG_Z, 0, 0.8));
                        }
                    }
                }
            }
        }

        // Turn gently toward the active grip so the working arm never stretches across the chest.
        if let Some(primary) = hands[1].or(hands[0]) {
            let rel = primary.at.relative_to(stands);
            if rel[0].hypot(rel[2]) > 0.15 {
                face_target = primary.at;
                to_bench = face_target.relative_to(stands);
                heading = to_bench[0].atan2(to_bench[2]);
            }
        }
        let _ = &mut stands;

        Some(Worker {
            stands,
            heading,
            hands,
            pull,
        })
    }
}
/// Middle of the plate, seen from the base, while it is on.
fn plate(all: &Assembly) -> Option<V> {
    let [base, plate] = [all.base, all.plate].map(|i| all.all.parts[i]);
    (!plate.off).then(|| base.own(plate.at))
}
/// Where the stand stands if its middle is there.
fn ground(world: &Domain, at: Location, heading: f64) -> Pose {
    let mut at = at;
    at.local[1] = world.sample(at).height + 1e-3;
    Pose::at(at).turned([0., 1., 0.], heading)
}

impl Params for Works {
    fn params(&mut self, to: &mut Walk<'_>) {
        self.tuning.params(to);
    }
}
impl Bench {
    fn thing(&self, loose: &Loose) -> Thing {
        match loose.nut {
            None => Thing::Plate,
            Some(_) if loose.stub => Thing::Torn,
            Some(i) => self.nut_shape(i),
        }
    }
    fn nut_shape(&self, i: usize) -> Thing {
        let gone = self.on.all.nuts[i].worn;
        Thing::Nut(u8::from(gone > 0.25) + u8::from(gone > 0.75))
    }
    /// The plate and all that is on the bench, in the axes of its base.
    fn things(&self) -> Vec<(Thing, V, Q)> {
        let all = &self.on.all;
        let mut out = vec![];
        if !all.is_bare() {
            let plate = &all.all.parts[all.plate];
            out.push((Thing::Plate, plate.at, plate.turn));
        }
        if self.kind == Exhibit::Flange {
            let ring = &all.all.parts[all.foot];
            out.push((Thing::Ring, ring.at, ring.turn));
            out.push((Thing::Gasket, V::ZERO, Q::IDENTITY));
        }
        for (i, nut) in all.nuts.iter().enumerate() {
            let (end, round) = all.end(i);
            let torn = all.all.shank(&nut.bolt).metal.is_some_and(|m| m.broken());
            let thing = if torn { Thing::Stump } else { Thing::Bolt };
            let bolt = (thing, end, round);
            // Nothing to see keeps the place of a nut that is gone.
            let nut = if nut.gone {
                (Thing::Tool(0), end, round)
            } else {
                let (at, turn) = all.nut(i);
                (self.nut_shape(i), at, turn)
            };
            out.extend([bolt, nut]);
        }
        out
    }
    /// The three tools, in a hand or where they lie.
    fn tools_at(&self) -> [(Thing, V, Q); 4] {
        let all = &self.on.all;
        let base = &all.all.parts[all.base];
        let at = |k: usize| {
            if self.is_out(k)
                && let Some(held) = all.tool()
            {
                let part = &all.all.parts[held.part];
                return (part.at, part.turn);
            }
            let spot = self.reach[k].spot;
            let turn = Q::from_rotation_y(spot.way);
            let far = match self.kind.tools()[k].1 {
                Tool::Spanner(s) => V::Z * 0.35 * s.length,
                _ => V::ZERO,
            };
            (base.place(spot.at() + turn * far), base.turn * turn)
        };
        let [open, ring, socket] = [1, 2, 3].map(at);
        // Only the socket turns with the nut. The hand holds the rest.
        let way = self.reach[DRIVER].spot.way;
        let level = Q::from_rotation_arc(V::Y, socket.1 * V::Y);
        let machine = level * base.turn * Q::from_rotation_y(way);
        [
            (Thing::Tool(1), open.0, open.1),
            (Thing::Tool(2), ring.0, ring.1),
            (Thing::Tool(3), socket.0, socket.1),
            (Thing::Machine, socket.0, machine),
        ]
    }
    /// Two hands on the rim take the weight of the plate, hold it level and draw
    /// it off. Left to hang it would cant, and stick on its spigot.
    fn haul(&mut self, gravity: V, dt: f64) {
        let all = &mut self.on.all;
        let free = !all.is_bare() && all.nuts.iter().all(|n| n.gone);
        if !free || !self.hands.pull {
            // Whoever lets go does not lift any more.
            if !all.is_bare() && all.all.parts[all.plate].force != [0.; 6] {
                all.load([0.; 6]);
            }
            return;
        }
        let plate = all.all.parts[all.plate];
        let Mass::Own(mass, about) = plate.mass else {
            return;
        };
        let two = 2. * self.tuning.hand.arm;
        // As if the hands felt what they do within the step, however long.
        let draw = (LIFT - plate.speed().y) * mass / (STEADY + dt);
        let lift = V::Y * draw.clamp(-two, two) - gravity * mass;
        let level = (plate.turn * V::Y).cross(V::Y) - (2. * STEADY + dt) * plate.spin();
        let level = level * about.x / (STEADY + dt).powi(2);
        let level = level.clamp_length_max(two * self.kind.rim());
        all.load(six(lift, level));
    }
    /// The most that fingers put on this nut, N m.
    pub fn grip(&self) -> f64 {
        self.tuning.hand.grip * fingers(self.kind.joint().flats)
    }
}

#[cfg(test)]
mod driver_perturbation_tests {
    use super::*;
    use oxel_ground::Column;
    use oxel_systems::Field;

    /// Perturbed starts (1e-12..1e-6 in start heading, nut angle and nut/hammer
    /// spin) across gravities and 30/60/144 Hz must empty every nut within 8 s.
    fn run_variations(kind: Exhibit, gravity: f64, rates: &[f64], per_rate: usize, seed: usize) {
        let idle = Hands {
            there: true,
            ..Hands::default()
        };
        let (on, off) = (Hands { turn: 1., ..idle }, Hands { turn: -1., ..idle });
        for (ri, &hz) in rates.iter().enumerate() {
            for v in 0..per_rate {
                let k = seed + ri * per_rate + v;
                let ang_exp = -12 + ((k * 5) % 7) as i32;
                let spd_exp = -12 + ((k * 3 + 2) % 7) as i32;
                let sign = if k.is_multiple_of(2) { 1. } else { -1. };
                let eps_ang = sign * 10f64.powi(ang_exp) * (1. + 0.29 * (k % 5) as f64);
                let eps_spd = -sign * 10f64.powi(spd_exp) * (1. + 0.43 * (k % 4) as f64);

                let mut world =
                    Domain::new_box(|_: [f64; 2]| Column::default(), [[-3.; 2], [3.; 2]]);
                let port = world.ports().gravity;
                *world.graph_mut().edit(&port) = Field::new(move |_, _, _| [0., -gravity, 0.]);
                let bodies = Bodies::join(&mut world);
                let mut works =
                    Works::new(&mut world, &bodies, kind, Location::ZERO, 0.3 + eps_ang);
                let dt = 1. / hz;
                let go = |world: &mut Domain, works: &mut Works, hands: Hands, secs: f64| {
                    works.hands(world, hands);
                    let steady = Hands {
                        next: 0,
                        tool: 0,
                        put: false,
                        ..hands
                    };
                    for _ in 0..(secs * hz).round() as usize {
                        world.step_empty(dt, Location::ZERO);
                        works.hands(world, steady);
                    }
                };
                for nut in 0..kind.bolts() {
                    let [tool, next] = if nut == 0 { [2, 0] } else { [0, 1] };
                    go(&mut world, &mut works, Hands { tool, next, ..on }, 1.5);
                }
                go(&mut world, &mut works, Hands { next: 1, ..idle }, 0.5);
                for nut in 0..kind.bolts() {
                    let next = i32::from(nut > 0);
                    go(&mut world, &mut works, Hands { next, ..off }, 0.);
                    let max_ticks = (8. * hz).round() as usize;
                    let mut ticks = 0;
                    let mut perturbed = false;
                    while !works.bench(&world).on.all.nuts[nut].gone {
                        if !perturbed {
                            let ready = {
                                let b = works.bench(&world);
                                b.reach[DRIVER].stage == Stage::On
                                    && b.on.all.is_awake(nut)
                                    && b.on
                                        .all
                                        .held
                                        .as_ref()
                                        .is_some_and(|h| h.nut == nut && h.hammer.is_some())
                            };
                            if ready {
                                let mut b = world.graph_mut().edit(&works.bench);
                                let np = b.on.all.nuts[nut].bolt.nut;
                                let p = &mut b.on.all.all.parts[np];
                                let axis = p.turn * V::Y;
                                p.turn = (Q::from_axis_angle(axis, eps_ang) * p.turn).normalize();
                                let (vel, spin) = (p.speed(), p.spin() + axis * eps_spd);
                                p.set(vel, spin);
                                if let Some(ham) = b.on.all.held.as_ref().and_then(|h| h.hammer) {
                                    let hp = &mut b.on.all.all.parts[ham];
                                    let (hv, hw) = (hp.speed(), hp.spin() - axis * eps_spd);
                                    hp.set(hv, hw);
                                }
                                perturbed = true;
                            }
                        }
                        go(&mut world, &mut works, off, dt);
                        ticks += 1;
                        if ticks >= max_ticks {
                            let b = works.bench(&world);
                            let n = &b.on.all.nuts[nut];
                            let worn: f64 =
                                b.on.all
                                    .all
                                    .thread(&n.bolt)
                                    .pile
                                    .points
                                    .iter()
                                    .map(|p| p.worn)
                                    .fold(0., f64::max);
                            let mut dogs = String::new();
                            for l in &b.on.all.all.links {
                                if let crate::bolts::law::Law::Dogs(d) = &l.law {
                                    dogs = format!(
                                        "fl={} gp={:.4} sc={:.4} bl={}",
                                        d.flies, d.gap, d.since, d.blows
                                    );
                                }
                            }
                            panic!(
                                "{kind:?} g={gravity} hz={hz} k={k} eps=({eps_ang:e},{eps_spd:e}) nut={nut} stalled after 8 s (stage={:?} turned={:.3} tens={:.1} worn={worn:.2e} {dogs})",
                                b.reach[DRIVER].stage,
                                n.turned,
                                b.on.all.tension(nut)
                            );
                        }
                    }
                    assert!(
                        perturbed,
                        "{kind:?} g={gravity} hz={hz} k={k} nut={nut} never reached Stage::On for perturbation"
                    );
                }
            }
        }
    }

    #[test]
    fn wheel_moon_perturbed() {
        run_variations(Exhibit::Wheel, 1.62, &[30., 60., 144.], 3, 0);
    }
    #[test]
    fn wheel_earth_perturbed() {
        run_variations(Exhibit::Wheel, 9.81, &[30., 60., 144.], 3, 9);
    }
    #[test]
    fn wheel_heavy_perturbed() {
        run_variations(Exhibit::Wheel, 25., &[30., 60., 144.], 3, 18);
    }
    #[test]
    fn flange_moon_30_perturbed() {
        run_variations(Exhibit::Flange, 1.62, &[30.], 3, 27);
    }
    #[test]
    fn flange_moon_60_perturbed() {
        run_variations(Exhibit::Flange, 1.62, &[60.], 3, 30);
    }
    #[test]
    fn flange_moon_144_perturbed() {
        run_variations(Exhibit::Flange, 1.62, &[144.], 3, 33);
    }
    #[test]
    fn flange_earth_30_perturbed() {
        run_variations(Exhibit::Flange, 9.81, &[30.], 3, 36);
    }
    #[test]
    fn flange_earth_60_perturbed() {
        run_variations(Exhibit::Flange, 9.81, &[60.], 3, 39);
    }
    #[test]
    fn flange_earth_144_perturbed() {
        run_variations(Exhibit::Flange, 9.81, &[144.], 3, 42);
    }
    #[test]
    fn flange_heavy_30_perturbed() {
        run_variations(Exhibit::Flange, 25., &[30.], 3, 45);
    }
    #[test]
    fn flange_heavy_60_perturbed() {
        run_variations(Exhibit::Flange, 25., &[60.], 3, 48);
    }
    #[test]
    fn flange_heavy_144_perturbed() {
        run_variations(Exhibit::Flange, 25., &[144.], 3, 51);
    }
}
