//! Somebody on two wheels, who keeps them upright with what a real one has for it. On
//! the move that is the handlebar alone: they turn it to the side to which they fall, so
//! the wheels run back under them. To lean into a bend they let go of that balance and
//! first steer the other way, which nobody has to tell them: it follows from the same
//! law. Near a stand they put a foot down, and a leg only bears so much.
use super::contact::holds;
use super::dynamics::*;
use super::geometry::normal;
use super::rubber::Rubber;
use super::*;
use crate::build::Rider;
mod body;
mod stance;
mod stand;
mod unweight;
pub use stance::{Foot, Stance};

/// What a rider feels of the machine and the ground, and keeps in mind.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Feels {
    /// How far the hand lets the throttle open, 0 to 1.
    pub eased: f64,
    /// How many times as hard as the ground should hold they dare to pull, from 1.
    pub dares: f64,
    /// How rough it is: the share of the last moments that a wheel was in the air.
    pub rough: f64,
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
    #[serde(skip)]
    down: f64,
}
impl Default for Feels {
    fn default() -> Self {
        Self {
            eased: 1.,
            dares: 1.,
            rough: 0.,
            walks: 0.,
            aims: 0.,
            wanted: 0.,
            swing: 0.,
            down: 0.,
            soles: [None; 2],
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
    /// Where the rider is moving their weight, in frame axes.
    pub posture: Vec3,
}
/// Slope of an angle, up to nearly upright.
fn steep(angle: f64) -> f64 {
    angle.clamp(-1.5, 1.5).tan()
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
        let held = self.angular_velocity[1] * dot(self.velocity, self.forward());
        self.lean()[0] - held.atan2(self.gravity)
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
    /// What the hands of its rider do with what the driver asks for: a turn is a lean.
    pub(super) fn rides(
        &mut self,
        rider: &Rider,
        hands: Hands,
        ground: &impl Road,
        dt: f64,
    ) -> Hands {
        let input = hands.controls;
        let g = self.gravity;
        let earth = g / STANDARD_GRAVITY;
        let [lean, falling] = self.lean();
        // A bank-angle switch responds to the resultant, which is nearly
        // upright in a balanced bend. Wait for weight on the frame as well.
        let down = self.chassis_grounded && lean.abs() > rider.falls;
        self.feels.down = if down { self.feels.down + dt } else { 0. };
        self.fallen |= self.feels.down >= 0.5;
        let (front, rear) = (&self.wheels[0], &self.wheels[self.wheels.len() - 1]);
        if input.engine_off {
            // Only a walker within reach can turn the fork or squeeze
            // the brake. Otherwise let go wherever the fork was left. Whoever
            // parks leaves it in gear, which holds the rear wheel alone.
            let bars = self.stance.as_deref().and_then(|s| s.bars);
            let (angle, brake) = bars.unwrap_or((front.steer, false));
            return Hands {
                controls: Controls {
                    throttle: 0.,
                    brake,
                    handbrake: bars.is_none() && self.stand_shoe().is_some(),
                    ..input
                },
                angle,
                eases: 0.,
                ..hands
            };
        }
        if self.fallen || down {
            self.feels.soles = [None; 2];
            if let Some(stance) = &mut self.stance {
                stance.stow();
            }
            return Hands {
                controls: Controls {
                    throttle: 0.,
                    brake: true,
                    // The tip-over switch is independent of the air inlet.
                    engine_off: self.fallen || input.engine_off,
                    ..input
                },
                angle: front.steer,
                brakes: rider.drags,
                eases: 0.,
                bears: f64::INFINITY,
                posture: [0.; 3],
            };
        }
        let steering = self.build.steering;
        let base = front.mount.at[2] - rear.mount.at[2];
        let ahead = dot(self.velocity, self.forward());
        let speed = ahead.max(0.);
        let bed = ground.sample(front.position[0], front.position[2]);
        let [surface, _] = holds(
            &self.build.grips,
            self.tyre,
            &front.mount.tyre,
            &bed,
            front.coverage,
        );
        let [front_soil, rear_soil] = self.stance.as_ref().map_or([None; 2], |s| s.soil);
        let soil = front_soil.is_some() || rear_soil.is_some();
        let grip = [front_soil, rear_soil]
            .into_iter()
            .flatten()
            .fold(surface, |mu, values| mu.min(values[2]));
        let ways = &rider.ways;
        let least = ways.bars.least;
        // They know what the ground holds and how tight they can turn.
        let tightest = (ways.bars.locks * steering.lock).tan() / base;
        // A wheel in the air holds nothing, so on rough ground they lean less.
        let flies = f64::from(u8::from(!(front.grounded && rear.grounded)));
        let rough = self.feels.rough;
        let rough = rough + (flies - rough) * (dt / rider.rough).min(1.);
        let trusts = rider.trusts * (1. - rider.caution * rough);
        let trail = if front.material == 0 { 1. } else { rider.trail };
        let falls = self.topples(g);
        // As a round tyre rolls onto its shoulder the contact line moves
        // into the bend. From there the centre of mass is a crown radius
        // straight up, then the rest of its height along the leaning bike.
        let crown = |w: &Wheel| w.mount.tyre.radius - w.mount.tyre.core;
        let radius = 0.5 * (crown(front) + crown(rear));
        let arm = (falls.high - radius).max(radius);
        let bank = |angle: f64| angle + (angle.sin() * radius / arm).clamp(-1., 1.).asin();
        // The bank takes time to establish. When driving out of a slow
        // turn, look ahead by a fraction of a second at the thrust that
        // has actually reached the road.
        let picks_up = (rear.tractive_force / self.mass()).clamp(0., g);
        let entering =
            speed + ways.bars.foresees * picks_up * (2. - speed / rider.crawls).clamp(0., 1.);
        let most = bank(
            (trusts * trail * grip)
                .min(entering * entering * tightest / g)
                .atan(),
        )
        .min(rider.leans);
        // Across a slope the ground pushes to one side already. Where that is all it holds,
        // they let it run downhill.
        let level = unit_or(cross(Y, self.forward()), X);
        let rear_bed = ground.sample(rear.position[0], rear.position[2]);
        let slope = (0.5 * (dot(bed.normal, level) + dot(rear_bed.normal, level)))
            .clamp(-1., 1.)
            .asin();
        let floor = 0.5 * (bed.height + rear_bed.height);
        let clear = (self.position[1] - floor).clamp(0.4, 1.5);
        // On a cross-slope a round tyre touches on its uphill shoulder, so
        // straight-ahead balance leans slightly uphill.
        let level_lean = slope + bank(-slope);
        let reach = bank((trusts * grip).atan());
        let steer = input.steer.clamp(-1., 1.);
        let aims = self.feels.aims
            + (steer - self.feels.aims).clamp(-steering.rate * dt, steering.rate * dt);
        let rest = self.stance.as_mut().map_or(0., |s| {
            s.lean_on(
                rider,
                stance::Support {
                    speed: self.velocity[0].hypot(self.velocity[2]),
                    steer,
                    lean,
                    falling,
                    slope,
                    level: level_lean,
                    clear,
                },
                &falls,
                crate::fleet::MOTORCYCLE_SEAT,
            )
        });
        let wanted = (level_lean + steer * most + rest).clamp(slope - reach, slope + reach);
        let force = |bank: f64| {
            let (side, up) = bank.sin_cos();
            (side * arm).atan2(up * arm + radius)
        };
        let balanced = force(lean - slope);
        // The bars must catch the roll before reaching the requested bank.
        // Estimate the available angular deceleration across the remaining arc.
        // On a reversal gravity initially helps it stop. Only the fork receives
        // this request, through its angle, rate and actual front tyre contact.
        let delta = wanted - lean;
        let average = 0.5 * (steep(balanced) + steep(force(wanted - slope)));
        let reserve = (grip - delta.signum() * average).max(least * grip);
        let reserve = if soil {
            ways.bars.soft * reserve
        } else {
            reserve
        };
        let catch = (2. * rider.stops * reserve * g / falls.slow * delta.abs()).sqrt();
        let quick = rider.quick / (2. * rider.calm);
        let rapid = (ways.bars.rolls + ways.bars.rolls_more * speed).min(ways.bars.rolls_most);
        let mut rate = catch.min(rapid);
        if wanted * delta > 0. && lean * wanted >= 0. && speed > rider.crawls {
            // An initial press sends the contact line briefly outwards. Let
            // gravity build the roll from there. On a reversal first pick
            // up the previous lean while the tyres still have purchase.
            // At the handover from pointing the wheel to pressing
            // the bar, there is little forward motion to start the roll.
            let start = speed * ways.bars.press / falls.slow
                * (1. + ways.bars.presses * (ways.bars.until - speed / rider.crawls).clamp(0., 1.));
            let fall = ways.bars.drops * (g / falls.slow).sqrt() * lean;
            rate = rate.min(start.hypot(fall));
        }
        let swings = (ways.bars.eager * quick * delta).clamp(-rate, rate);
        let sway = 2. * rider.calm * rider.quick * (falling - swings);
        // What the ground holds to either side, and more on the side to which it falls.
        let holds = |side: f64| {
            let falls = (side * slope).max(0.);
            side * g * (falls + grip.atan()).min(1.4).tan()
        };
        let aside = (g * steep(slope + balanced) + falls.slow * sway).clamp(holds(-1.), holds(1.));
        let bend = aside / speed.max(rider.crawls).powi(2);
        // Its axle says which way it rolls: with the nose up and a lean that is not where
        // the nose points.
        let [x, _, z] = rotate(self.orientation, X);
        let level = unit_or([x, 0., z], X);
        let slides = |w: &Wheel| {
            let aside = dot(w.velocity, level) - falling * w.mount.tyre.radius;
            aside.atan2(speed.max(rider.crawls))
        };
        // A fork that leans turns its wheel further on the ground.
        let turns = lean.cos() / front.mount.kingpin[1];
        let angle = if front.grounded {
            // Where the rear wheel slides to one side the front one has to follow. And a
            // tyre needs an angle to hold, they know how much.
            let holds = steep(aside.atan2(g) - slope);
            let holds = holds.clamp(-rider.most * grip, rider.most * grip);
            let needs = if front.material == 0 && self.build.grips.compliant {
                Rubber::angle(&front.mount.tyre, holds, steep(lean - slope), grip)
            } else if let Some([low, mid, high]) = front_soil {
                // Invert the measured lateral force curve. Match only
                // what the tread can mobilise in a finite contact patch.
                let force = holds.abs();
                let [first, second, third] = ways.bars.shears;
                let between = |a: f64, b: f64| ((force - a) / (b - a).max(0.001)).clamp(0., 1.);
                (first * between(0., low) + second * between(low, mid) + third * between(mid, high))
                    .copysign(holds)
            } else if (1..=4).contains(&front.material) {
                // Loose soil has to move before it can hold a lateral force.
                rider.shear_angle * holds / grip.max(least)
            } else {
                0.
            };
            // Both the bend and the required tyre slip are angles on
            // the road. Turn the raked fork until its axle is perpendicular
            // to that rolling direction.
            let course = (bend * base + slides(rear).tan()).atan() + needs;
            let (left, forward) = course.sin_cos();
            let (sine, cosine) = lean.sin_cos();
            let [_, up, back] = front.mount.kingpin;
            let turned = (left * cosine).atan2(forward * up - left * sine * back);
            let turn_in = (steer.abs() / rider.tips).min(1.);
            let points = ways.bars.points;
            let balances = ((speed - turn_in * rider.crawls * points)
                / ((2. - points) * rider.crawls))
                .clamp(0., 1.);
            let braced = self.stance.as_deref().map_or(0., Stance::braced);
            let still = (1. - speed / rider.backs).clamp(0., 1.);
            let on_pegs =
                ((speed - rider.stands - rider.backs) / (0.25 * rider.backs)).clamp(0., 1.);
            let points = steer
                * steering.lock
                * (braced.max(balances) / (1. + speed / rider.crawls))
                    .max(still)
                    .max(on_pegs);
            // While crossing from one lean to the other the front wheel
            // has to come under the old lean first. Pointing it straight
            // into the new bend works against that roll.
            let pressing = balances.powf(ways.bars.late);
            let pick_up = (-steer * lean / 0.25).clamp(0., 1.) * balances;
            let mixing = pressing + (1. - pressing) * pick_up;
            (points + (turned - points) * mixing).clamp(-steering.lock, steering.lock)
        } else {
            // In the air they hold it the way it goes, so that it lands rolling.
            slides(front) * turns
        };
        // What the lean takes of the grip is gone for the throttle and the brakes.
        let leant = (steep(balanced) / grip.max(least)).clamp(-1., 1.);
        let eases = (1. - leant * leant).sqrt();
        // The hand on the throttle feels when the engine asks for more than the rest.
        // The harder it pulls the more of the weight goes to the rear wheel.
        // To get going they try it even where the slope alone seems to take all.
        let slow = (1. - speed / rider.goes).clamp(0., 1.);
        // Rear drive and lateral thrust share the same patch. Give
        // the tread time to bite before the rider commits to the bank.
        let bend = (wanted.abs().max(lean.abs()) / rider.cares).min(1.);
        let drive = if soil {
            // A spinning rear can mobilise more shear in a straight
            // launch than the front can use at a moderate slip angle.
            surface + (ways.hand.bends * grip - surface) * bend
        } else {
            grip
        };
        let holds = rider.pulls * eases.max(rider.tries * slow) * drive;
        let high = falls.high / base;
        let sits = 1. - self.feels.walks * self.carries(rider) / self.mass();
        let torque = self.power.pulls();
        let load = rear.mount.load() * earth * sits;
        // When the clutch spins the engine up, its drag transfers weight
        // to the front. Solve F = holds * (load - F * high) and respect
        // the smaller load if the rear has already gone light.
        let spare = if torque < 0. {
            holds * rear.normal_load.min(load / (1. + holds * high))
        } else {
            holds * load / (1. - holds * high).max(0.3)
        };
        let cares = (lean.abs().max(wanted.abs()) / rider.cares).min(1.);
        let spare = spare.min((1. - rider.steers * cares) * front.mount.load() * earth / high);
        // Knowing the ground is one thing. To get going they dare more as long as the wheel
        // holds, and less once it spins.
        let spare = spare * (1. + (self.feels.dares - 1.) * slow);
        let pulls = torque.max(0.) / rear.mount.tyre.radius;
        let [opens, closes] = [rider.opens, rider.closes];
        // While the clutch is out the hand waits.
        let turns = if pulls > 0. {
            (opens * (1. - pulls / (rider.reserve * spare).max(1.))).max(-closes) * dt
        } else {
            0.
        };
        let mut gas = (self.feels.eased + turns).clamp(rider.opening, 1.);
        let eased = gas;
        let pitch = |level| {
            let rises = -dot(self.angular_velocity, rotate(self.orientation, X));
            let nose = dot(self.forward(), level).clamp(-1., 1.).asin();
            (nose + rider.anticipation * rises) / rider.lifts
        };
        let lifts = if front.grounded {
            1.
        } else {
            (1. - pitch(if rear.grounded { rear.normal } else { Y })).clamp(0., 1.)
        };
        gas *= lifts;
        // In a jump too, or it would kick as it lands.
        // The shoulder rolls on a smaller circle. The solver already
        // knows how fast the tread slips there, including the hub motion.
        let spin = if rear.grounded {
            let patch = rear.patch_speed;
            let reference = if rear.material == 0 {
                patch.hub.abs()
            } else {
                // The lugs have to shear a loose surface to build thrust.
                (patch.hub + patch.slip).abs().max(patch.hub.abs())
            };
            patch.slip / reference.max(rider.rolls)
        } else {
            (rear.omega * rear.mount.tyre.radius - ahead) / ahead.max(rider.rolls)
        };
        let loose = spin.max(rider.swings * slides(rear).abs());
        let [some, all] = rider.spins;
        let some = if rear.material == 0 {
            some
        } else {
            (ways.hand.spins * some).min(ways.hand.closes * all)
        };
        let [some, all] = if soil {
            [
                (ways.hand.digs * some).min(all * ways.hand.dug) * (1. - ways.hand.sooner * bend),
                (all + 0.1) * (1. - ways.hand.closed * bend),
            ]
        } else {
            [some, all]
        };
        let holds = ((all - loose) / (all - some)).clamp(0., 1.);
        gas *= holds;
        let [more, less] = [rider.tries_harder, rider.lets_go];
        let dares = if loose > some {
            -less
        } else if rear.grounded && pulls > ways.hand.more * spare {
            more
        } else {
            0.
        };
        let dares = (self.feels.dares + dares * dt).clamp(1., rider.boldest);
        // Where the wheels are more in the air than on the ground they go slower, once they go.
        gas *= (1. - rider.minds * rough * (1. - slow)).max(ways.hand.floor);
        // They hear it when it screams behind a clutch that slips.
        gas *= ((rider.flares + rider.flare_span - self.power.flares()) / rider.flare_span)
            .clamp(0., 1.);
        // An engine at idle pushes on, so they pull the clutch as well.
        let bears = spare * rear.mount.tyre.radius * holds * lifts;
        // Brakes are built for the weight on Earth. Where it is less, less of them throws it
        // over its front wheel.
        // On both brakes the back can lift even with ABS. Ease the
        // front lever as the nose pitches down, until the rear lands.
        let on_front = if rear.grounded {
            1.
        } else if front.grounded {
            0.5 * (1. + pitch(front.normal)).clamp(0., 1.)
        } else {
            0.5
        };
        // On loose ground the fork may need a large steering angle to
        // stand the bike up. Braking that wheel hard makes the braking
        // force pull sideways *against* the turn. Squeeze progressively
        // as the wheel comes back in line and the rider catches the roll.
        let mut brakes = eases * earth.min(1.) * on_front;
        if soil && (input.brake || self.braking > 0.) {
            let force = |w: &Wheel| w.mount.brake / w.mount.tyre.radius;
            let full = force(front) + force(rear);
            // In the catch, leave room for as much lateral as longitudinal
            // force in the available friction circle. Once straight the
            // whole lever travel is available again.
            let each = rider.trusts * grip * std::f64::consts::FRAC_1_SQRT_2;
            let limit = each * self.mass() * g / full.max(1.);
            let bank = lean.abs() + ways.hand.tips * self.tips().abs() + 0.25 * front.steer.abs();
            let loading = bank.max(ways.hand.rolls * falling.abs());
            let turning = (loading / (ways.hand.cares * rider.cares)).min(1.);
            let rolling = (speed / (ways.hand.free * rider.crawls) - 1.).clamp(0., 1.);
            brakes *= 1. - turning * rolling * (1. - limit.min(1.));
        }
        let wants = if input.throttle < 0. && !input.brake {
            1.
        } else if input.throttle > 0.
            && !input.brake
            && (input.throttle < rider.effort
                || rear.sinkage > ways.feet.sunk
                // In a rut even a few tenths of a metre a second of
                // tread motion can be all spin and no progress.
                || (spin > ways.feet.spun && ahead < ways.feet.spun_below)
                || (ahead < 0.5 && (front.sinkage > ways.feet.sunk
                    || (rear.material != 0 && rear.patch_speed.slip > ways.feet.slipped)))
                || (self.feels.walks > ways.feet.goes_on && ahead < ways.feet.on_below))
        {
            2. * (1. - ahead / rider.pace).clamp(0., 0.5)
        } else {
            0.
        };
        let [up, down] = [rider.stands_up, rider.sits_down];
        let walks = self.feels.walks;
        let walks = walks + (wants - walks).clamp(-down * dt, up * dt);
        let shift = self.stance.as_deref().map_or(0., |s| s.shift);
        let moving = (speed / rider.crawls).clamp(0., 1.);
        // At a walking turn a rider counterweights the bike, moving
        // their torso out so the frame can roll in beneath them.
        let upright = (2. - speed / rider.crawls).clamp(0., 1.);
        let trunk = &ways.trunk;
        let across = ((trunk.into - trunk.under * upright) * aims - trunk.stays * lean
            + trunk.damps * (falling - swings))
            .clamp(-trunk.most, trunk.most);
        let towards =
            (wanted - lean) * trunk.balances - trunk.settles * falling - trunk.uphill * slope;
        let towards = towards.clamp(-0.5, 0.5);
        let moving = (moving + 0.5 * steer.abs().min(1.)).min(1.).max(flies);
        let body = across * moving + (1. - moving) * towards;
        let [rise, fore] = self.unweight(speed, ground, dt);
        let posture = [trunk.hips * shift + trunk.high * body, rise, fore];
        self.feels = Feels {
            eased,
            dares,
            rough,
            walks,
            aims,
            wanted,
            ..self.feels
        };
        Hands {
            controls: input,
            angle,
            eases: gas,
            bears,
            // With the rear wheel up nobody pulls harder.
            brakes,
            posture,
        }
    }
    // A dab catches an unintended fall. The opposite bar pressure
    // used to enter a turn temporarily puts the lean outside the
    // current bend. Catching it there fights the rider's own hands.
    fn catch(&self, lean: f64) -> f64 {
        let tips = self.tips();
        if tips * (self.feels.wanted - lean) > 0. {
            0.
        } else {
            tips
        }
    }

    /// What of its mass is that of the rider, kg.
    fn carries(&self, rider: &Rider) -> f64 {
        rider.weighs.min(0.8 * self.build.body.mass)
    }
}
