//! Somebody on two wheels, who keeps them upright with what a real one has for it. On
//! the move that is the handlebar alone: they turn it to the side to which they fall, so
//! the wheels run back under them. To lean into a bend they let go of that balance and
//! first steer the other way, which nobody has to tell them: it follows from the same
//! law. Near a stand they put a foot down, and a leg only bears so much.
use super::contact::holds;
use super::dynamics::*;
use super::geometry::normal;
use super::*;
use crate::build::Rider;

/// What a rider feels of the machine and the ground, and keeps in mind.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Feels {
    /// How far the hand lets the throttle open, 0 to 1.
    pub eased: f64,
    /// How many times as hard as the ground should hold they dare to pull, from 1.
    pub dares: f64,
    /// How rough it is: the share of the last moments that a wheel was in the air.
    pub rough: f64,
}
impl Default for Feels {
    fn default() -> Self {
        Self {
            eased: 1.,
            dares: 1.,
            rough: 0.,
        }
    }
}
/// What reaches the machine of what the driver asks for.
#[derive(Clone, Copy)]
pub(super) struct Hands {
    pub controls: Controls,
    /// Where the steering turns to, rad.
    pub angle: f64,
    /// Share of the brakes, and of the throttle.
    pub brakes: f64,
    pub eases: f64,
    /// N m on the rear wheel up to which the clutch bites.
    pub bears: f64,
}
/// Below this speed in m/s a turn of the handlebar moves the wheels sideways too little
/// to count on. The slower it is, the more they just turn it where they want to go.
const CRAWLS: f64 = 2.;
/// Lean to the left at which somebody stands on one foot, rad. Nobody stops a motorcycle
/// upright.
const LEANS_ON: f64 = 0.025;
/// How much more than the weight that topples it a leg pushes back, and how far below
/// the foot it still finds ground, m.
const HOLDS: f64 = 3.;
const REACHES: f64 = 0.3;
/// How far in rad it tips over before a foot goes out for it on the move.
const TIPS: f64 = 0.06;
/// Share of the grip that the rear wheel may use for the throttle, and how fast the hand
/// opens and closes it, 1/s.
const PULLS: f64 = 0.85;
const OPENS: [f64; 2] = [3., 12.];
/// How fast they dare to pull harder than the ground should hold while the wheel does not
/// spin, how fast they stop that, 1/s, and how many times as hard at most.
const DARES: [f64; 2] = [1.5, 6.];
const BOLDEST: f64 = 4.;
/// Share of the grip that they use for the throttle at a stand, whatever else needs it.
const TRIES: f64 = 0.5;
/// How many times as fast as it has to the engine may turn while the clutch slips: from the
/// first on they close the throttle, until it is shut at the second.
const SCREAMS: [f64; 2] = [1.2, 1.6];
/// Seconds over which they judge how rough it is, and what that takes of their trust.
const ROUGH: f64 = 1.;
const MINDS: f64 = 0.8;
/// The speed in m/s at which it is on its way.
const GOES: f64 = 4.;
/// Below this speed in m/s they push along with their feet.
const PADDLES: f64 = 1.5;
/// Share of its weight that the front wheel keeps while they lean, or it could not steer,
/// and the lean in rad from which on they care.
const STEERS: f64 = 0.7;
const CARES: f64 = 0.25;
/// Share of the grip left over that they count on to stop a lean.
const STOPS: f64 = 0.25;
/// What a rad by which the rear wheel slides out counts beside a wheel that spins.
const SWINGS: f64 = 1.5;
/// Below this speed in m/s the share by which a wheel spins says nothing.
const ROLLS: f64 = 3.;
/// Share of the brakes that drags on the wheels of one that lies on its side.
const DRAGS: f64 = 0.03;
/// Length and width of a sole, m.
const SOLE: [f64; 2] = [0.27, 0.1];

/// How it falls over: about the line between its wheels.
struct Topples {
    /// Height over the ground of a mass in one point that would fall as slowly, m.
    slow: f64,
    /// N m for each rad of lean.
    weight: f64,
}

impl Vehicle {
    /// Lean to the left from upright in rad, and how fast it grows in rad/s.
    pub fn lean(&self) -> [f64; 2] {
        let left = rotate(self.orientation, X);
        let [x, _, z] = self.forward();
        let ahead = unit_or([x, 0., z], Z);
        [
            (-left[1]).atan2(self.up()[1]),
            -dot(self.angular_velocity, ahead),
        ]
    }
    /// Lean in rad beyond that which the bend holds up.
    pub fn tips(&self) -> f64 {
        let held = self.angular_velocity[1] * dot(self.velocity, self.forward()) / GRAVITY;
        self.lean()[0] - held.atan()
    }
    fn topples(&self) -> Topples {
        let middle = self.local_com()[1];
        let high = self.build.height() + middle;
        let own = self.wheels.iter().map(|w| {
            let y = w.local_position()[1] - middle;
            w.mass() * y * y
        });
        let body = &self.build.body;
        let spread = body.inertia[2] + body.mass * middle * middle + own.sum::<f64>();
        let mass = self.mass();
        Topples {
            slow: high + spread / (mass * high),
            weight: mass * GRAVITY * high,
        }
    }
    /// What the hands of its rider do with what the driver asks for: a turn is a lean.
    pub(super) fn rides(
        &mut self,
        rider: &Rider,
        hands: Hands,
        ground: &impl Road,
        dt: f64,
    ) -> Hands {
        let input = hands.controls;
        let [lean, falling] = self.lean();
        self.fallen |= lean.abs() > rider.falls;
        let (front, rear) = (&self.wheels[0], &self.wheels[self.wheels.len() - 1]);
        if self.fallen {
            return Hands {
                controls: Controls {
                    throttle: 0.,
                    brake: true,
                    ..input
                },
                angle: front.steer,
                brakes: DRAGS,
                eases: 0.,
                bears: f64::INFINITY,
            };
        }
        let steering = self.build.steering;
        let base = front.mount.at[2] - rear.mount.at[2];
        let ahead = dot(self.velocity, self.forward());
        let speed = ahead.max(0.);
        let bed = ground.sample(front.position[0], front.position[2]);
        let [grip, _] = holds(&self.build.grips, self.tyre, &front.mount.tyre, &bed);
        // They know what the ground holds and how tight they can turn.
        let tightest = (0.8 * steering.lock).tan() / base;
        // A wheel in the air holds nothing, so on rough ground they lean less.
        let flies = f64::from(u8::from(!(front.grounded && rear.grounded)));
        let rough = self.feels.rough;
        let rough = rough + (flies - rough) * (dt / ROUGH).min(1.);
        let trusts = rider.trusts * (1. - MINDS * rough);
        let most = (trusts * grip)
            .min(speed * speed * tightest / GRAVITY)
            .atan()
            .min(rider.leans);
        // Across a slope the ground pushes to one side already. Where that is all it holds,
        // they let it run downhill.
        let level = unit_or(cross(Y, self.forward()), X);
        let slope = {
            let tilts = |w: &Wheel| dot(ground.sample(w.position[0], w.position[2]).normal, level);
            (0.5 * (tilts(front) + tilts(rear))).clamp(-1., 1.).asin()
        };
        let reach = (trusts * grip).atan();
        let wanted = (input.steer.clamp(-1., 1.) * most).clamp(slope - reach, slope + reach);
        let falls = self.topples();
        // They lean over only as fast as what is left of the grip can stop it again.
        let left = (grip - (wanted - slope).abs().tan()).max(0.1 * grip) * GRAVITY / falls.slow;
        let most = (2. * STOPS * left * (wanted - lean).abs()).sqrt();
        let swings = rider.quick / (2. * rider.calm) * (wanted - lean);
        let swings = swings.clamp(-most, most);
        // The bend under which it swings there like a spring with a damper.
        let sway = 2. * rider.calm * rider.quick * (falling - swings);
        // What the ground holds to either side, and more on the side to which it falls.
        let holds = |side: f64| {
            let falls = (side * slope).max(0.);
            side * GRAVITY * (falls + grip.atan()).min(1.4).tan()
        };
        let aside = (GRAVITY * lean.sin() + falls.slow * sway).clamp(holds(-1.), holds(1.));
        let bend = aside / speed.max(CRAWLS).powi(2);
        // Its axle says which way it rolls: with the nose up and a lean that is not where
        // the nose points.
        let [x, _, z] = rotate(self.orientation, X);
        let level = unit_or([x, 0., z], X);
        let slides = |w: &Wheel| {
            let aside = dot(w.velocity, level) - falling * w.mount.tyre.radius;
            aside.atan2(speed.max(CRAWLS))
        };
        // A fork that leans turns its wheel further on the ground.
        let turns = lean.cos() / front.mount.kingpin[1];
        let angle = if front.grounded {
            // Where the rear wheel slides to one side the front one has to follow.
            let turned = (bend * base * turns).atan() + slides(rear);
            let balances = (speed / CRAWLS).min(1.).powi(2);
            let points = input.steer.clamp(-1., 1.) * steering.lock;
            (points + (turned - points) * balances).clamp(-steering.lock, steering.lock)
        } else {
            // In the air they hold it the way it goes, so that it lands rolling.
            slides(front) * turns
        };
        // What the lean takes of the grip is gone for the throttle and the brakes.
        let leant = ((lean - slope).tan() / grip.max(0.05)).clamp(-1., 1.);
        let eases = (1. - leant * leant).sqrt();
        // The hand on the throttle feels when the engine asks for more than the rest.
        // The harder it pulls the more of the weight goes to the rear wheel.
        // To get going they try it even where the slope alone seems to take all.
        let slow = (1. - speed / GOES).clamp(0., 1.);
        let holds = PULLS * eases.max(TRIES * slow) * grip;
        let high = falls.weight / (self.mass() * GRAVITY * base);
        let spare = holds * rear.mount.load() / (1. - holds * high).max(0.3);
        let cares = (lean.abs().max(wanted.abs()) / CARES).min(1.);
        let spare = spare.min((1. - STEERS * cares) * front.mount.load() / high);
        // Knowing the ground is one thing. To get going they dare more as long as the wheel
        // holds, and less once it spins.
        let spare = spare * (1. + (self.feels.dares - 1.) * slow);
        let pulls = self.power.pulls().max(0.) / rear.mount.tyre.radius;
        let [opens, closes] = OPENS;
        // While the clutch is out the hand waits.
        let turns = if pulls > 0. {
            (opens * (1. - pulls / (0.9 * spare).max(1.))).max(-closes) * dt
        } else {
            0.
        };
        let mut gas = (self.feels.eased + turns).clamp(0.05, 1.);
        let eased = gas;
        if !front.grounded {
            let level = if rear.grounded { rear.normal } else { Y };
            let rises = -dot(self.angular_velocity, rotate(self.orientation, X));
            let nose = dot(self.forward(), level).clamp(-1., 1.).asin();
            gas *= (1. - (nose + 0.2 * rises) / rider.lifts).clamp(0., 1.);
        }
        // In a jump too, or it would kick as it lands.
        let rolls = rear.omega * (rear.mount.tyre.radius - rear.deflection);
        let spin = (rolls - ahead) / ahead.max(ROLLS);
        let loose = spin.max(SWINGS * slides(rear).abs());
        let [some, all] = rider.spins;
        let holds = ((all - loose) / (all - some)).clamp(0., 1.);
        gas *= holds;
        let [more, less] = DARES;
        let dares = if loose > some {
            -less
        } else if rear.grounded && pulls > 0.6 * spare {
            more
        } else {
            0.
        };
        let dares = (self.feels.dares + dares * dt).clamp(1., BOLDEST);
        // They hear it when it screams behind a clutch that slips.
        gas *= ((SCREAMS[1] - self.power.flares()) / (SCREAMS[1] - SCREAMS[0])).clamp(0., 1.);
        // An engine at idle pushes on, so they pull the clutch as well.
        let mut bears = spare * rear.mount.tyre.radius * holds;
        if input.throttle < 0. {
            // They walk it back, and pull the clutch where the engine would run faster.
            let walks = (2. * (rider.backs + ahead)).clamp(0., 1.);
            gas *= walks;
            bears *= walks;
        }
        let brakes = eases * if rear.grounded { 1. } else { 0.5 };
        self.feels = Feels {
            eased,
            dares,
            rough,
        };
        Hands {
            controls: input,
            angle,
            eases: gas,
            bears,
            // With the rear wheel up nobody pulls harder.
            brakes,
        }
    }
    /// A foot on the ground beside it, as long as it is slow.
    pub(super) fn stands_by<const W: usize>(
        &self,
        rider: &Rider,
        m: &mut Motion<W>,
        ground: &mut impl Road,
        dt: f64,
    ) {
        let fades = |below: f64| {
            let t = (1. - norm(self.velocity) / below).clamp(0., 1.);
            t * t * (3. - 2. * t)
        };
        let (near, slow) = (fades(rider.stands), fades(rider.dabs));
        if self.fallen || near.max(slow) <= 0. {
            return;
        }
        let [lean, falling] = self.lean();
        let falls = self.topples();
        let stiff = HOLDS * falls.weight;
        let slows = 2. * (stiff * falls.weight / GRAVITY * falls.slow).sqrt();
        let stands = near * (stiff * (lean - near * LEANS_ON) + slows * falling);
        // On the move it goes out to the side to which the machine tips over.
        let tips = self.tips();
        let beyond = tips - TIPS * tips.signum();
        let dabs = slow * (stiff * beyond + slows * falling);
        let dabs = if tips.abs() > TIPS && dabs * tips > 0. {
            dabs
        } else {
            0.
        };
        let couple = if near > 0. && stands.abs() > dabs.abs() {
            stands
        } else {
            dabs
        };
        // It stands beside the machine however far that leans.
        let [x, y, z] = rider.foot;
        let ahead = self.forward();
        let level = scale(unit_or(cross(Y, ahead), X), x * couple.signum());
        let ahead = scale(unit_or([ahead[0], 0., ahead[2]], Z), z);
        let foot = add(self.position, add(level, add(ahead, [0., y, 0.])));
        let bed = ground.height(foot[0], foot[2]);
        if bed < foot[1] - REACHES {
            return;
        }
        let load = (couple.abs() / x).min(rider.leg);
        let point = [foot[0], bed, foot[2]];
        let j = [0., load * dt, 0.];
        let [push, turn] = [j, cross(sub(point, self.position), j)];
        m.impulse(&body_row(
            inverse(self.orientation, push),
            inverse(self.orientation, turn),
        ));
        self.sole(ground, point, scale(j, -1.), load, dt);
    }
    /// How far the left and the right foot of its rider are out to the ground, from 0 for on
    /// its peg up to 1. At a stand it is the left one.
    pub fn feet(&self) -> [f64; 2] {
        let Some(rider) = self.build.rider.filter(|_| !self.fallen) else {
            return [0.; 2];
        };
        let eases = |t: f64| {
            let t = t.clamp(0., 1.);
            t * t * (3. - 2. * t)
        };
        let speed = self.speed();
        let stands = eases(1. - speed / (0.6 * rider.stands));
        let slow = eases(2. * (1. - speed / rider.dabs));
        let tips = self.tips() / TIPS;
        let out = |side: f64| slow * eases(side * tips - 0.5);
        [out(1.).max(stands), out(-1.)]
    }
    /// At walking pace they push along with their feet, if they want to go.
    pub(super) fn paddles<const W: usize>(
        &self,
        rider: &Rider,
        m: &mut Motion<W>,
        gas: f64,
        ground: &mut impl Road,
        dt: f64,
    ) {
        let ahead = dot(self.velocity, self.forward());
        let push = rider.paddles * gas * (1. - ahead / PADDLES).clamp(0., 1.);
        if self.fallen || push <= 0. {
            return;
        }
        let [_, y, z] = rider.foot;
        let foot = add(self.position, rotate(self.orientation, [0., y, z]));
        let bed = ground.sample(foot[0], foot[2]);
        if bed.height < foot[1] - REACHES {
            return;
        }
        let way = cross(rotate(self.orientation, X), normal(bed));
        let j = scale(unit_or(way, Z), push * dt);
        let point = [foot[0], bed.height, foot[2]];
        // Their arms hold on, so it does not turn the machine up.
        m.impulse(&body_row(inverse(self.orientation, j), [0.; 3]));
        self.sole(ground, point, scale(j, -1.), push, dt);
    }
    /// What a foot does to the ground.
    fn sole(&self, ground: &mut impl Road, point: Vec3, impulse: Vec3, load: f64, dt: f64) {
        let [length, width] = SOLE;
        let [ahead, _, aside] = self.forward();
        ground.apply(Contact {
            wheel: None,
            point,
            normal: Y,
            forward: unit_or([ahead, 0., aside], Z),
            impulse,
            moment: [0.; 3],
            normal_load: load,
            pressure: load / (length * width),
            length,
            width,
            slip_speed: 0.,
            lateral_speed: 0.,
            hub_speed: norm(self.velocity),
            sinkage: 0.,
            target_sinkage: None,
            work: 0.,
            dt,
        });
    }
}
