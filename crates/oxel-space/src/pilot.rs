//! What makes orders for engines, jets and wheels out of the wishes of a
//! person. It moves nothing by itself: all it has is what the ship has.
use crate::{Kind, PilotParams, Set, Ship, ship::Running};
use glam::{DQuat, DVec3};
use oxel_systems::STANDARD_GRAVITY;

/// What hands do in this moment, each from -1 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Controls {
    /// The stick. X leans the nose ahead, Y turns it left, Z leans it right.
    pub turn: DVec3,
    /// Push without a turn, by the jets: left, up, ahead.
    pub shift: DVec3,
}

/// Where the nose should be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Point {
    /// The stick gives a turn rate, and the ship stays as it is when let go.
    Free,
    /// Along this, in the axes of simulation. Give it anew when it moves.
    Along(DVec3),
    /// It stands over one spot of the ground, and the stick shifts that.
    Hover,
}

/// What the engines should do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Power {
    Off,
    /// A share of the full thrust of a set.
    Share(Set, f64),
    /// Climb with so many m/s over the ground, sink when below 0.
    Climb(f64),
}

/// What the pilot knows of the world, in the axes of simulation.
#[derive(Clone, Copy, Debug)]
pub struct Sense {
    pub up: DVec3,
    /// m/s² that hold it down here.
    pub weight: f64,
    /// Speed against the ground.
    pub v: DVec3,
    /// Pa outside.
    pub outside: f64,
    /// It stands on its feet, or floats.
    pub stands: bool,
    /// m from its lowest end to the ground.
    pub clear: f64,
}

/// Fastest turn that the stick gives, rad/s. Flown on six landings of Apollo.
pub const FASTEST: f64 = 20. * std::f64::consts::PI / 180.;
/// Sideways, a ship that hovers near the ground goes no faster, m/s.
pub const CREEP: f64 = 1.5;
/// Share of the thrust it should give at which an engine counts as started.
const STARTED: f64 = 0.95;

#[derive(Clone, Debug)]
pub struct Pilot {
    pub params: PilotParams,
    pub point: Point,
    pub power: Power,
    /// m/s sideways that the stick asks for at most in a hover.
    pub creep: f64,
    /// How the ship is held while nobody touches the stick.
    hold: Option<DQuat>,
    /// m/s² sideways that hovering needs all the time, against engines that do
    /// not push straight up.
    aside: DVec3,
    /// What a set gives of what it should, learnt while it runs.
    worth: f64,
    /// Orders of the jets a step ago. The seconds of full thrust that each motor is
    /// owed, and those that a push it has begun still lasts.
    jets: Vec<f64>,
    owed: Vec<f64>,
    fires: Vec<f64>,
    swing: Vec<f64>,
    /// Which way its engines push, in the axes of the ship. This is what points
    /// along a marker.
    pub line: DVec3,
    /// Only these two engines run, across from each other: all of them would
    /// push too much even at their least.
    pair: Option<[usize; 2]>,
    /// These two ran alone, and carry the ship until the others have started.
    leads: Option<[usize; 2]>,
}
impl Default for Pilot {
    fn default() -> Self {
        let params = PilotParams::default();
        Self {
            params,
            point: Point::Free,
            power: Power::Off,
            creep: params.creep,
            hold: None,
            aside: DVec3::ZERO,
            worth: 1.,
            jets: vec![],
            owed: vec![],
            fires: vec![],
            swing: vec![],
            line: DVec3::Y,
            pair: None,
            leads: None,
        }
    }
}

/// One thing that can push, as force and moment for each unit of it.
struct Lever {
    motor: usize,
    pull: [f64; 6],
    low: f64,
    high: f64,
    cost: f64,
}
fn six(force: DVec3, moment: DVec3) -> [f64; 6] {
    [force.x, force.y, force.z, moment.x, moment.y, moment.z]
}

/// How much of each lever comes closest to what is wanted. `weigh` says how much
/// a miss counts. It goes on from the last answer, so few rounds are enough.
fn share(levers: &[Lever], want: [f64; 6], weigh: [f64; 6], u: &mut Vec<f64>) {
    u.resize(levers.len(), 0.);
    for (u, l) in u.iter_mut().zip(levers) {
        *u = u.clamp(l.low, l.high);
    }
    let mut left: [f64; 6] = std::array::from_fn(|k| {
        want[k]
            - levers
                .iter()
                .zip(&*u)
                .map(|(l, u)| l.pull[k] * u)
                .sum::<f64>()
    });
    for _ in 0..12 {
        for (l, u) in levers.iter().zip(u.iter_mut()) {
            let (mut top, mut below) = (
                -l.cost * u.signum() * f64::from(*u != 0. || l.low >= 0.),
                1e-12,
            );
            for k in 0..6 {
                top += weigh[k] * weigh[k] * l.pull[k] * left[k];
                below += weigh[k] * weigh[k] * l.pull[k] * l.pull[k];
            }
            let next = (*u + top / below).clamp(l.low, l.high);
            for (left, pull) in left.iter_mut().zip(l.pull) {
                *left -= pull * (next - *u);
            }
            *u = next;
        }
    }
}

impl Pilot {
    /// Holds the ship as it is from now on.
    pub fn freeze(&mut self) {
        (self.point, self.hold) = (Point::Free, None);
    }
    /// The same in other axes, `turn` from the old ones.
    pub(crate) fn carry(&mut self, turn: DQuat) {
        self.freeze();
        self.aside = turn * self.aside;
    }
    /// Gives all orders for a step of `dt` seconds.
    pub fn steer(&mut self, ship: &mut Ship, controls: &Controls, sense: &Sense, dt: f64) {
        for m in &mut ship.motors {
            (m.order, m.aim) = (0., [0.; 2]);
        }
        ship.wring = DVec3::ZERO;
        if ship.asleep && self.power == Power::Off && *controls == Controls::default() {
            self.hold = None;
            return;
        }
        let back = ship.at.q.inverse();
        let (set, thrust) = self.thrust(ship, sense);
        let large = if ship
            .motors
            .iter()
            .any(|m| m.set == Set::Booster && ship.has[m.part])
        {
            Set::Booster
        } else {
            Set::Main
        };
        self.line = if set == Some(Set::Landing) || set.is_none() && self.point == Point::Hover {
            DVec3::Y
        } else {
            ship.line(large)
        };
        // On the ground the feet hold it until it has left. Who steers before that
        // leans against them, and then it slides off sideways.
        let rests = sense.stands && (set.is_none() || sense.v.dot(sense.up) < self.params.lifted);
        let want = if rests {
            DVec3::ZERO
        } else {
            self.spin(ship, controls, sense, dt)
        };
        let (mass, inertia) = (ship.weighed.mass, ship.weighed.inertia);
        let strong = self.grip(ship);
        let w = back * ship.at.w;
        let correct = if self.point == Point::Hover {
            self.params.steady
        } else {
            self.params.correct
        };
        let faster = ((want - w) * correct).clamp(-strong, strong);
        let mut moment = if rests {
            DVec3::ZERO
        } else {
            inertia * faster + w.cross(inertia * w + ship.wheels) - ship.blown[1]
        };
        let weigh: [f64; 6] = std::array::from_fn(|k| {
            if k < 3 {
                1. / mass
            } else {
                4. / inertia.col(k - 3)[k - 3]
            }
        });
        if let Some(set) = set {
            moment -= self.drive(ship, set, thrust, moment, weigh, dt);
        }
        if rests {
            moment = DVec3::ZERO;
            for m in &mut ship.motors {
                m.aim = [0.; 2];
            }
        }
        // Small corrections cost no fuel.
        let wheels = ship
            .design
            .parts
            .iter()
            .zip(&ship.has)
            .find_map(|(p, has)| match p.kind {
                Kind::Wheels { torque, hold } if *has => Some((torque, hold)),
                _ => None,
            });
        if let Some((torque, hold)) = wheels.filter(|_| !rests) {
            // A wheel that is nearly as fast as it can be only slows down.
            let can = |k: usize| {
                if ship.wheels[k].abs() < 0.9 * hold || ship.wheels[k] * moment[k] > 0. {
                    torque
                } else {
                    0.
                }
            };
            let given =
                DVec3::from_array(std::array::from_fn(|k| moment[k].clamp(-can(k), can(k))));
            ship.wring = given;
            moment -= given;
        }
        // The jets wait until a tenth of what they can do is missing.
        let small = moment.abs().cmplt(inertia * strong * 0.02).all();
        if small && controls.shift == DVec3::ZERO {
            moment = DVec3::ZERO;
        }
        self.puff(ship, controls.shift, moment, weigh, dt);
    }

    /// The turn rate that it should have, in the axes of the ship.
    fn spin(&mut self, ship: &Ship, controls: &Controls, sense: &Sense, dt: f64) -> DVec3 {
        let q = ship.at.q;
        let dead = self.params.dead;
        let stick = controls.turn.clamp(DVec3::splat(-1.), DVec3::splat(1.)) * self.params.fastest;
        let stick = stick
            * DVec3::select(
                stick.abs().cmpge(DVec3::splat(dead)),
                DVec3::ONE,
                DVec3::ZERO,
            );
        let line = self.line;
        let toward = |way: DVec3| {
            // The shortest turn of what pushes, about its own axes.
            let own = q.inverse() * way.normalize_or(DVec3::Y);
            let (axis, angle) = DQuat::from_rotation_arc(line, own).to_axis_angle();
            axis * angle
        };
        let (miss, stick) = match self.point {
            Point::Free => {
                let hold = self.hold.get_or_insert(q);
                let turning = (q.inverse() * ship.at.w).length() > 2. * dead;
                if stick != DVec3::ZERO || (turning && hold.angle_between(q) < 1e-3) {
                    *hold = q;
                } else if turning && hold.angle_between(q) > 0.5 {
                    // Something knocked it far off. It stays where it comes to rest.
                    *hold = q;
                }
                let (axis, angle) = near(q.inverse() * *hold);
                (axis * angle, stick)
            }
            Point::Along(way) => {
                self.hold = None;
                (toward(way), DVec3::Y * stick.y)
            }
            Point::Hover => {
                self.hold = None;
                // Ahead on the ground is where the top leans when the stick is pushed.
                let flat = |v: DVec3| v - sense.up * v.dot(sense.up);
                let ahead = flat(q * DVec3::Z).normalize_or_zero();
                let left = sense.up.cross(ahead);
                let wish = (ahead * controls.turn.x - left * controls.turn.z).clamp_length_max(1.)
                    * self.creep;
                let p = self.params;
                let miss = wish - flat(sense.v);
                // From 0 at the first height to 1 at the second.
                let above = |low: f64, high: f64| {
                    ((sense.clear - low) / (high - low).max(1e-3)).clamp(0., 1.)
                };
                let mix = |near: f64, far: f64, share: f64| near + (far - near) * share;
                let high = above(p.near_low, p.near_high);
                // Under weak gravity it takes longer to slow down. As fast a learner would
                // take that for a steady drift, lean against it and swing back.
                let learn = p.learn * (sense.weight / STANDARD_GRAVITY).clamp(0., 1.);
                if miss.length() < mix(p.trim_low, p.trim_high, high) {
                    self.aside =
                        flat(self.aside + miss * (learn * dt)).clamp_length_max(0.1 * sense.weight);
                }
                let most = sense.weight
                    * mix(p.lean_low, p.lean_high, above(p.clear_low, p.clear_high)).tan();
                // What its lean gives now counts as if it went on for a while.
                let pushes = q * line;
                let gives = (flat(pushes) * sense.weight / pushes.dot(sense.up).max(0.5)
                    - self.aside)
                    .clamp_length_max(most);
                let least = |turns: DVec3| turns.x.min(turns.z).max(1e-3);
                // Seconds in which this ship leans over half of the way.
                let takes = (most / sense.weight / least(self.grip(ship))).sqrt();
                // Engines swing too slowly to count so low.
                let calm =
                    (p.agile * least(self.jet_grip(ship))).clamp(p.calm.min(p.hurry), p.hurry);
                let hurry = mix(calm, p.hurry, high);
                let pull = ((miss - gives * (p.foresee * takes * high)) * hurry + self.aside)
                    .clamp_length_max(most);
                (toward(sense.up * sense.weight + pull), DVec3::Y * stick.y)
            }
        };
        let strong = self.grip(ship);
        let angle = miss.length();
        if angle < 1e-9 {
            return stick;
        }
        let axis = miss / angle;
        // As fast as it can still stop, with half of what it has.
        let brake = (axis.abs().dot(strong) / axis.abs().element_sum()).max(1e-9);
        let fast = (angle * 0.8)
            .min((brake * angle).sqrt())
            .min(self.params.fastest);
        axis * fast + stick
    }
    /// rad/s² that jets, engines and wheels can give about each axis.
    fn grip(&self, ship: &Ship) -> DVec3 {
        let mut sum = DVec3::ZERO;
        for m in ship.motors.iter().filter(|m| ship.has[m.part]) {
            let p = &ship.design.parts[m.part];
            let Kind::Motor(k) = p.kind else { continue };
            let arm = p.at - ship.weighed.centre;
            if k.swing > 0. {
                sum += DVec3::new(arm.y.abs(), arm.x.hypot(arm.z), arm.y.abs())
                    * m.engine.jet.thrust
                    * k.swing.sin();
            }
        }
        sum / swings(ship) + self.jet_grip(ship)
    }
    /// The same of jets and wheels alone.
    fn jet_grip(&self, ship: &Ship) -> DVec3 {
        let mut sum = DVec3::ZERO;
        for (p, _) in ship
            .design
            .parts
            .iter()
            .zip(&ship.has)
            .filter(|(_, has)| **has)
        {
            match p.kind {
                // Half of them push the other way.
                Kind::Motor(k) if k.set == Set::Jets => {
                    let arm = p.at - ship.weighed.centre;
                    sum += arm.cross(k.way).abs() * k.thrust / 2.;
                }
                // Slow as they are, they are all it has once the jets are gone.
                Kind::Wheels { torque, .. } => sum += DVec3::splat(torque),
                _ => {}
            }
        }
        sum / swings(ship)
    }

    /// N that are wanted, and from whom.
    fn thrust(&mut self, ship: &Ship, sense: &Sense) -> (Option<Set>, f64) {
        let mass = ship.weighed.mass;
        match self.power {
            Power::Off => {
                self.leads = None;
                (None, 0.)
            }
            Power::Share(set, share) => {
                let on = share > 0. && ship.motors.iter().any(|m| m.set == set && ship.has[m.part]);
                (self.pair, self.leads) = (None, None);
                self.settle(ship, on.then_some(set), share * ship.strength(set, 0.)[0])
            }
            Power::Climb(rate) => {
                if sense.stands && rate <= 0. {
                    return (None, 0.);
                }
                let runs = |s: Set| {
                    ship.motors
                        .iter()
                        .any(|m| m.set == s && m.engine.jet.thrust > 0.)
                };
                let slow = rate - sense.v.dot(sense.up);
                let lean = (ship.at.q * self.line).dot(sense.up);
                // Tilted by more than 60 degrees, it would mostly throw itself sideways.
                // The jets turn it upright first.
                if lean < 0.5 {
                    self.leads = None;
                    return (None, 0.);
                }
                let faster = slow.clamp(-0.5 * sense.weight, sense.weight.max(2.));
                let (hang, need) = (
                    mass * sense.weight / lean,
                    mass * (sense.weight + faster) / lean,
                );
                // The small engines are the ones to hover with, where they carry
                // the ship. They are no help against a fast fall.
                let gives = |set: Set| {
                    if ship.ready(set) {
                        ship.strength(set, sense.outside)[0]
                    } else {
                        0.
                    }
                };
                let (small, main) = (gives(Set::Landing), gives(Set::Main));
                let carries = small > hang * if runs(Set::Landing) { 1.05 } else { 1.3 };
                // Small ones that have hardly anything to spare are none either.
                let spares = small > 1.2 * hang;
                let falls = slow > if runs(Set::Main) || !spares { 3. } else { 10. };
                // Where even the least that they give is too much, they go on and off.
                let on = |set: Set, most: f64| {
                    let motor = ship.motors.iter().find(|m| m.set == set);
                    let least = motor.map_or(0., |m| m.plan().floor);
                    least * most < hang || slow > if runs(set) { -0.2 } else { 0.2 }
                };
                if main <= 0. || carries && !falls {
                    self.leads = None;
                    let on = small > 0. && on(Set::Landing, small);
                    return (on.then_some(Set::Landing), need);
                }
                let across = Self::across(ship);
                let two = main / 2.;
                let was = self.pair;
                self.pair = across.filter(|_| need < two * if was.is_some() { 1. } else { 0.8 });
                if was.is_some() || self.pair.is_some() {
                    self.leads = was.filter(|_| self.pair.is_none());
                }
                self.settle(ship, on(Set::Main, two).then_some(Set::Main), need)
            }
        }
    }
    /// Before pumps start after a coast, the small engines push the liquid down.
    fn settle(&mut self, ship: &Ship, set: Option<Set>, thrust: f64) -> (Option<Set>, f64) {
        let small = ship.strength(Set::Landing, 0.)[0];
        match set {
            Some(set) if set != Set::Landing && small > 0. && !ship.settled(set) => {
                (Some(Set::Landing), small)
            }
            set => (set, thrust),
        }
    }
    /// Two of four or more main engines that lie across from each other.
    fn across(ship: &Ship) -> Option<[usize; 2]> {
        let at = |i: usize| ship.design.parts[ship.motors[i].part].at;
        let all: Vec<usize> = (0..ship.motors.len())
            .filter(|&i| ship.motors[i].set == Set::Main && ship.has[ship.motors[i].part])
            .collect();
        let first = *all.first().filter(|_| all.len() >= 4)?;
        let far = all.iter().copied().max_by(|&a, &b| {
            at(a)
                .distance(at(first))
                .total_cmp(&at(b).distance(at(first)))
        })?;
        Some([first, far])
    }

    /// Orders for the engines of a set. Returns the moment they give.
    fn drive(
        &mut self,
        ship: &mut Ship,
        set: Set,
        thrust: f64,
        moment: DVec3,
        weigh: [f64; 6],
        dt: f64,
    ) -> DVec3 {
        let middle = ship.weighed.centre;
        let exact = matches!(self.power, Power::Climb(_));
        let pair = self.pair.filter(|_| set == Set::Main);
        let runs = |i: usize, m: &Running| {
            m.set == set && ship.has[m.part] && pair.is_none_or(|p| p.contains(&i))
        };
        let running: Vec<usize> = ship
            .motors
            .iter()
            .enumerate()
            .filter(|(i, m)| runs(*i, m))
            .map(|(i, _)| i)
            .collect();
        // While two of them carry the ship, the others only start.
        let leads = self.leads.filter(|_| set == Set::Main && exact);
        let starts = |i: usize| leads.is_some_and(|l| !l.contains(&i));
        let mut levers = vec![];
        let mut base = DVec3::ZERO;
        // Thrust that is there, and that this pressure takes from it.
        let (mut had, mut told) = (0., 0.);
        for (i, m) in running.iter().map(|&i| (i, &ship.motors[i])) {
            let p = &ship.design.parts[m.part];
            let Kind::Motor(k) = p.kind else { continue };
            let arm = p.at - middle;
            if m.engine.lit && m.engine.throttle > 0. && !starts(i) {
                let nozzle = m.plan().nozzle;
                had += m.engine.jet.thrust + lost(nozzle.throat * nozzle.area, ship.outside);
                told += k.thrust * m.engine.throttle;
            }
            if k.swing > 0. {
                let now = m.engine.jet.thrust;
                base += arm.cross(k.way * now);
                for axis in [DVec3::X, DVec3::Z] {
                    let push = axis.cross(k.way) * now;
                    levers.push(Lever {
                        motor: i,
                        pull: six(DVec3::ZERO, arm.cross(push)),
                        low: -k.swing,
                        high: k.swing,
                        cost: 0.,
                    });
                }
            }
        }
        if told > 0. && had > 0.3 * told {
            self.worth += (had / told - self.worth).clamp(-1.2 * dt, 1.2 * dt);
        }
        let all = ship
            .motors
            .iter()
            .filter(|m| m.set == set && ship.has[m.part])
            .count() as f64;
        let (count, full) = (running.len() as f64, ship.strength(set, 0.)[0] / all);
        let area = ship
            .motors
            .iter()
            .find(|m| m.set == set)
            .map_or(0., |m| m.plan().nozzle.throat * m.plan().nozzle.area);
        let mean = if exact {
            (thrust / count + lost(area, ship.outside)) / (full * self.worth)
        } else {
            thrust / count / full
        };
        let mean = mean.clamp(0.001, 1.);
        // What those that start do not give yet, the two have to.
        let each = mean * full * self.worth;
        let short: f64 = running
            .iter()
            .filter(|&&i| starts(i))
            .map(|&i| (each - ship.motors[i].engine.jet.thrust - lost(area, ship.outside)).max(0.))
            .sum();
        if short < (1. - STARTED) * each * count {
            self.leads = None;
        }
        let lead = (mean + short / 2. / (full * self.worth)).min(1.);
        let mut given = base;
        if levers.is_empty() {
            // Fixed engines make up for a middle that is not between them.
            let fixed: Vec<Lever> = running
                .iter()
                .map(|&i| (i, &ship.motors[i]))
                .map(|(i, m)| {
                    let p = &ship.design.parts[m.part];
                    let Kind::Motor(k) = p.kind else {
                        unreachable!("a motor is a motor")
                    };
                    let push = k.way * full * self.worth;
                    Lever {
                        motor: i,
                        pull: six(push, (p.at - middle).cross(push)),
                        low: 0.6 * mean,
                        high: (1.4 * mean).min(1.),
                        cost: 0.,
                    }
                })
                .collect();
            let total: f64 = mean * fixed.iter().map(|l| l.pull[1]).sum::<f64>();
            let mut u = std::mem::take(&mut self.swing);
            // They are slow, so they only hold what stays: the jets do the rest.
            // They also slow the wheels down, so that these can go on turning.
            let steady = -ship.blown[1] - ship.wheels * 0.1;
            share(&fixed, six(DVec3::Y * total, steady), weigh, &mut u);
            for (l, u) in fixed.iter().zip(&u) {
                ship.motors[l.motor].order = *u;
                let m = &ship.motors[l.motor];
                let p = &ship.design.parts[m.part];
                let Kind::Motor(k) = p.kind else { continue };
                given += (p.at - middle).cross(k.way * m.engine.jet.thrust);
            }
            self.swing = u;
            return given;
        }
        let mut u = std::mem::take(&mut self.swing);
        share(&levers, six(DVec3::ZERO, moment - base), weigh, &mut u);
        for (n, (l, u)) in levers.iter().zip(&u).enumerate() {
            let m = &mut ship.motors[l.motor];
            m.order = if leads.is_some_and(|two| two.contains(&l.motor)) {
                lead
            } else {
                mean
            };
            m.aim[n % 2] = *u;
            // What it gives now, not what it will once it has swung there.
            for k in 0..3 {
                given[k] += l.pull[k + 3] * m.swung[n % 2];
            }
        }
        self.swing = u;
        given
    }
    /// Short pushes of the jets. The smallest one is a tenth of the full thrust for as
    /// long as valves need, whatever the step is. What is less than that adds up until it
    /// is one, and a push that has begun goes on to its end.
    fn puff(&mut self, ship: &mut Ship, shift: DVec3, moment: DVec3, weigh: [f64; 6], dt: f64) {
        let shift = shift.clamp(DVec3::splat(-1.), DVec3::splat(1.));
        self.owed.resize(ship.motors.len(), 0.);
        self.fires.resize(ship.motors.len(), 0.);
        if shift == DVec3::ZERO && moment == DVec3::ZERO {
            self.jets.fill(0.);
            for (i, m) in ship.motors.iter_mut().enumerate() {
                self.fire(i, m, dt);
            }
            return;
        }
        let middle = ship.weighed.centre;
        let mut levers = vec![];
        let mut most = DVec3::ZERO;
        for (i, m) in ship
            .motors
            .iter()
            .enumerate()
            .filter(|(_, m)| m.set == Set::Jets && ship.has[m.part])
        {
            let p = &ship.design.parts[m.part];
            let Kind::Motor(k) = p.kind else { continue };
            let push = k.way * k.thrust;
            most += push.max(DVec3::ZERO);
            levers.push(Lever {
                motor: i,
                pull: six(push, (p.at - middle).cross(push)),
                low: 0.,
                high: 1.,
                cost: 1e-4,
            });
        }
        let mut u = std::mem::take(&mut self.jets);
        share(&levers, six(shift * most, moment), weigh, &mut u);
        for (l, u) in levers.iter().zip(&u) {
            let (i, m) = (l.motor, &mut ship.motors[l.motor]);
            let floor = m.plan().floor;
            if *u >= floor {
                (m.order, self.owed[i], self.fires[i]) = (*u, 0., 0.);
                continue;
            }
            self.owed[i] += *u * dt;
            if self.fires[i] <= 0. && self.owed[i] >= floor * self.params.pulse {
                self.fires[i] = self.params.pulse.max(dt);
            }
            self.fire(i, m, dt);
        }
        self.jets = u;
    }
    /// Goes on with a short push that a jet has begun, to the nearest step. The account
    /// of what it is owed takes the rest.
    fn fire(&mut self, i: usize, m: &mut Running, dt: f64) {
        if self.fires[i] > 0.5 * dt {
            m.order = m.plan().floor;
            self.owed[i] -= m.order * dt;
            self.fires[i] -= dt;
        } else {
            self.fires[i] = 0.;
        }
    }
}

/// kg m² about each axis.
fn swings(ship: &Ship) -> DVec3 {
    let i = ship.weighed.inertia;
    DVec3::new(i.x_axis.x, i.y_axis.y, i.z_axis.z)
}

/// N that air of a pressure takes from an engine with an exit of so many m².
fn lost(exit: f64, outside: f64) -> f64 {
    exit * outside
}

/// The shorter way around.
fn near(q: DQuat) -> (DVec3, f64) {
    let q = if q.w < 0. { -q } else { q };
    q.to_axis_angle()
}
