//! Somebody on two wheels, who keeps them upright with what a real one has for it. On
//! the move that is the handlebar: they turn it to the side to which they fall, so
//! the wheels run back under them. To lean into a bend they let go of that balance and
//! first steer the other way, which nobody has to tell them: it follows from the same
//! law. Their weight goes forward as it pulls and back as it brakes, and near a stand
//! they put a foot down, and a leg only bears so much. The hand controls
//! belong to the player. A boot on the right peg can catch a wheelie.
use super::contact::{SHEAR, holds};
use super::dynamics::*;
use super::geometry::normal;
use super::rubber::Rubber;
use super::*;
use crate::build::Rider;
mod balance;
mod body;
mod looks;
mod stance;
mod stand;
mod steps;
pub(crate) use stance::Tenth;
pub use stance::{Foot, Stance};

impl Wheel {
    /// How high its tyre would hang over the ground if nothing pressed it in, m.
    fn clear(&self, ground: &impl Road) -> f64 {
        let [x, y, z] = self.position;
        y - self.mount.tyre.radius - ground.height(x, z)
    }
}

/// What a rider feels of the machine and the ground, and keeps in mind.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(from = "Kept", into = "Kept")]
pub struct Feels {
    /// How far the wrist has opened the throttle, 0 to 1.
    pub gas: f64,
    /// How much of their weight they bear on their own feet, to walk a machine that does
    /// not get on.
    pub walks: f64,
    /// The turn the rider looks into, positive to the left, from -1 to 1.
    pub aims: f64,
    /// The lean that the rider means to take, rad.
    wanted: f64,
    /// The swing to the left that their trunk has taken from the machine, N m s.
    pub swing: f64,
    /// Landing points under the balls of the feet, in the frame of the machine.
    pub soles: [Option<Vec3>; 2],
    /// Seconds on the side of the machine. A brief scrape or a jump cannot
    /// trip its cut-off. A settled trip itself is saved in Vehicle::fallen.
    down: f64,
}
/// The places of a save. Two of them held what riders no longer do.
#[derive(serde::Serialize, serde::Deserialize)]
struct Kept([f64; 6], f64, [Option<Vec3>; 2]);
impl From<Feels> for Kept {
    fn from(f: Feels) -> Self {
        Self([f.gas, 1., 0., f.walks, f.aims, f.wanted], f.swing, f.soles)
    }
}
impl From<Kept> for Feels {
    fn from(Kept([gas, _, _, walks, aims, wanted], swing, soles): Kept) -> Self {
        Self {
            gas,
            walks,
            aims,
            wanted,
            swing,
            soles,
            down: 0.,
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
    /// N m on the driven wheels up to which the clutch bites.
    pub bears: f64,
    /// Where the rider is moving their weight, in frame axes.
    pub posture: Vec3,
    /// What to ask of the legs, subject to actual ground contact.
    pub leg: Leg,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Leg {
    /// Left normal force less right normal force, N.
    press: f64,
    /// How far it would go over against what they mean to do before the other boot can land, rad.
    catch: f64,
    /// The lean that nothing holds by then, whatever they mean to do, rad.
    falls: f64,
    /// Both boots should be ready.
    ready: bool,
    /// Keep the right boot on its peg within reach of the pedal.
    peg: bool,
    /// Rear brake torque from that boot, N m.
    pub(super) pedal: f64,
}

/// How it falls over: about the line between its wheels.
struct Topples {
    /// Height over the ground of a mass in one point that would fall as slowly, m.
    slow: f64,
    /// Height of its middle over the ground, m.
    high: f64,
    /// N m for each rad of lean.
    weight: f64,
}
/// The ground under both wheels, as far as somebody in the saddle knows it.
struct Under {
    /// How far it falls away to the left, rad.
    slope: f64,
    /// Lean at which it goes straight on across that, rad.
    level: f64,
    /// The middle of the frame over it, m.
    clear: f64,
}
/// The contact line of a leaning bike moves into the bend by the roundness of its tyres.
#[derive(Clone, Copy)]
struct Crown {
    radius: f64,
    arm: f64,
}
impl Crown {
    /// How far it leans where its weight pulls at such an angle.
    fn bank(self, angle: f64) -> f64 {
        angle + (angle.sin() * self.radius / self.arm).clamp(-1., 1.).asin()
    }
    /// The angle of that pull while it leans so far.
    fn force(self, bank: f64) -> f64 {
        let (side, up) = bank.sin_cos();
        (side * self.arm).atan2(up * self.arm + self.radius)
    }
}

impl Feels {
    /// The lean that the rider means to take, rad to the left.
    pub fn wants(&self) -> f64 {
        self.wanted
    }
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
    /// Lean in rad beyond that which its tyres hold up. How fast it turns does not tell: a
    /// rear wheel that spins goes round without a bend. At a stand there is no bend.
    fn tips(&self) -> f64 {
        let speed = self.velocity[0].hypot(self.velocity[2]);
        let held = self.stance.as_deref().map_or(0., |s| s.held) * speed.min(1.);
        self.lean()[0] - held.atan2(self.gravity)
    }
    /// How hard the ground pushes it to the left through its tyres, m/s².
    fn held(&self) -> f64 {
        let [x, _, z] = rotate(self.orientation, X);
        let level = unit_or([x, 0., z], X);
        let push = self.wheels.iter().map(|w| {
            let ahead = rotate(self.orientation, rotate(turn(w.mount.kingpin, w.steer), Z));
            let left = unit_or(cross(w.normal, ahead), X);
            let ahead = cross(left, w.normal);
            let up = scale(w.normal, w.normal_load);
            let along = add(scale(ahead, w.tractive_force), scale(left, w.lateral_force));
            dot(add(up, along), level)
        });
        push.sum::<f64>() / self.mass()
    }
    fn topples(&self, g: f64) -> Topples {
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
            high,
            weight: mass * g * high,
        }
    }
    fn crown(&self, falls: &Topples) -> Crown {
        // As a round tyre rolls onto its shoulder the contact line moves
        // into the bend. From there the centre of mass is a crown radius
        // straight up, then the rest of its height along the leaning bike.
        let crown = |w: &Wheel| w.mount.tyre.radius - w.mount.tyre.core;
        let radius = 0.5 * (crown(&self.wheels[0]) + crown(&self.wheels[1]));
        Crown {
            radius,
            arm: (falls.high - radius).max(radius),
        }
    }
    /// Look at the ground under the wheels. A stone that one of them hits, or a hop, does not
    /// change what they know of it.
    fn under(&self, crown: Crown, ground: &impl Road) -> Under {
        let (front, rear) = (&self.wheels[0], &self.wheels[1]);
        let beds = [front, rear].map(|w| ground.sample(w.position[0], w.position[2]));
        let [bed, behind] = &beds;
        let level = unit_or(cross(Y, self.forward()), X);
        let slope = (0.5 * (dot(bed.normal, level) + dot(behind.normal, level)))
            .clamp(-1., 1.)
            .asin();
        let floor = 0.5 * (bed.height + behind.height);
        let clear = (self.position[1] - floor).clamp(0.4, 1.5);
        Under {
            slope,
            // On a cross-slope a round tyre touches on its uphill shoulder, so
            // straight-ahead balance leans slightly uphill.
            level: slope + crown.bank(-slope),
            clear,
        }
    }
    /// Set the controls of a parked or fallen machine before turning
    /// the engine. A seated rider leaves the player's controls alone.
    pub(super) fn takes_bars(&mut self, rider: &Rider, hands: &mut Hands, dt: f64) -> bool {
        let input = hands.controls;
        let [lean, _] = self.lean();
        // A bank-angle switch responds to the resultant, which is nearly
        // upright in a balanced bend. Wait for weight on the frame as well.
        let down = self.chassis_grounded && lean.abs() > rider.falls;
        self.feels.down = if down { self.feels.down + dt } else { 0. };
        self.fallen |= self.feels.down >= 0.5;
        let front = &self.wheels[0];
        if let Some(s) = &mut self.stance {
            s.pedal = 0.;
        }
        if input.engine_off {
            // Only a walker within reach can turn the fork or squeeze
            // the brake. Otherwise let go wherever the fork was left. Whoever
            // parks leaves it in gear, which holds the rear wheel alone.
            let bars = self.stance.as_deref().and_then(|s| s.bars);
            let (angle, brake) = bars.unwrap_or((front.steer, false));
            hands.angle = angle;
            hands.controls.throttle = 0.;
            hands.controls.brake = brake;
            hands.controls.handbrake = bars.is_none() && self.stand_shoe().is_some();
            return false;
        }
        if down && !self.fallen {
            // While riding over a guard, leave both hand controls to
            // the player until the bank-angle switch actually trips.
            self.feels.gas = input.throttle.max(0.);
            hands.angle = front.steer;
            return false;
        }
        if self.fallen {
            let angle = front.steer;
            self.feels.soles = [None; 2];
            self.feels.gas = 0.;
            if let Some(stance) = &mut self.stance {
                stance.stow();
            }
            hands.angle = angle;
            hands.brakes = rider.drags;
            hands.controls.throttle = 0.;
            hands.controls.brake = true;
            // The tip-over switch is independent of the air inlet.
            hands.controls.engine_off = self.fallen || input.engine_off;
            return false;
        }
        hands.controls = self.pedals(rider, input);
        hands.bears = self.clutch_drag(rider);
        self.feels.gas = hands.controls.throttle.max(0.);
        true
    }

    /// Take the current clutch and gear into account when catching a rise.
    pub(super) fn rides(
        &mut self,
        rider: &Rider,
        hands: Hands,
        ground: &impl Road,
        dt: f64,
    ) -> Hands {
        let input = hands.controls;
        let sees = self.looks(ground, dt);
        self.walks(rider, input, ground, dt);
        let (angle, posture, leg) = self.balance(rider, input, sees, ground, dt);
        Hands {
            angle,
            posture,
            leg,
            ..hands
        }
    }

    /// How fast the rear wheel would turn if it rolled, as far as the rider lets it spin before
    /// they take the next gear, rad/s.
    pub(super) fn rolls(&self, rider: &Rider) -> f64 {
        let radius = self.wheels[1].mount.tyre.radius;
        rider.ways.hand.spins * dot(self.velocity, self.forward()).max(0.) / radius
    }

    /// The back-up command means stop before pushing. On a hill the
    /// rider holds the lever at a standstill with a boot bearing. No
    /// throttle, however small, shares a step with that hold.
    fn pedals(&self, r: &Rider, mut input: Controls) -> Controls {
        let still = r.ways.feet.back;
        if input.throttle < 0. && dot(self.velocity, self.forward()) > still {
            input.throttle = 0.;
            input.brake = true;
        } else if input.throttle == 0.
            && self.velocity[0].hypot(self.velocity[2]) < still
            && self
                .stance
                .as_deref()
                .is_some_and(|s| s.boots().iter().any(|&load| load > 0.))
        {
            input.brake = true;
        }
        input
    }

    /// Hold the gear through rough ground, in flight and where an
    /// upshift would break the rear tyre loose in a bend.
    pub(super) fn shaken(&self, rider: &Rider, steer: f64) -> bool {
        let pitches = dot(self.angular_velocity, rotate(self.orientation, X)).abs();
        pitches > rider.ways.hand.shakes
            || !self.wheels[1].grounded
            || self.keeps_gear(rider, steer)
    }

    /// Torque the rear tyre can spare for spinning a slower crank.
    /// The clutch limits only negative torque, never the engine's pull.
    fn clutch_drag(&self, r: &Rider) -> f64 {
        let rear = &self.wheels[1];
        let curve = self
            .stance
            .as_deref()
            .and_then(|s| s.soil[1].or(s.knows[1]));
        let grip = curve
            .unwrap_or_default()
            .into_iter()
            .fold(r.ways.bars.least, f64::max);
        r.ways.hand.drags * grip * rear.normal_load * rear.mount.tyre.radius
    }

    /// What of its mass is that of the rider, kg.
    fn carries(&self, rider: &Rider) -> f64 {
        rider.weighs.min(0.8 * self.build.body.mass)
    }
}
