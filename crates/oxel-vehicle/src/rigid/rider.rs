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
use oxel_systems::ground::Underside;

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
    /// The soles that touched ground in the last step, in the frame of the machine.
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
    /// Roll impulse on the machine at midstep, N m s.
    pub leans: f64,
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
    /// Its inertia about its own middle, kg m².
    own: f64,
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
            own: spread,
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
        if self.fallen || down {
            self.feels.soles = [None; 2];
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
                leans: 0.,
            };
        }
        let steering = self.build.steering;
        let base = front.mount.at[2] - rear.mount.at[2];
        let ahead = dot(self.velocity, self.forward());
        let speed = ahead.max(0.);
        let bed = ground.sample(front.position[0], front.position[2]);
        let [grip, _] = holds(
            &self.build.grips,
            self.tyre,
            &front.mount.tyre,
            &bed,
            front.coverage,
        );
        // They know what the ground holds and how tight they can turn.
        let tightest = (0.8 * steering.lock).tan() / base;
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
        let most = bank(
            (trusts * trail * grip)
                .min(speed * speed * tightest / g)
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
        // On a cross-slope a round tyre touches on its uphill shoulder, so
        // straight-ahead balance leans slightly uphill.
        let level_lean = slope + bank(-slope);
        let reach = bank((trusts * grip).atan());
        let steer = input.steer.clamp(-1., 1.);
        let aims = self.feels.aims
            + (steer - self.feels.aims).clamp(-steering.rate * dt, steering.rate * dt);
        let wanted = (level_lean + steer * most).clamp(slope - reach, slope + reach);
        let force = |bank: f64| {
            let (side, up) = bank.sin_cos();
            (side * arm).atan2(up * arm + radius)
        };
        let balanced = force(lean - slope);
        // They lean over only as fast as what is left of the grip can stop it again.
        let left = (grip - steep(force(wanted - slope)).abs()).max(0.1 * grip) * g / falls.slow;
        let most = (2. * rider.stops * left * (wanted - lean).abs()).sqrt();
        // Set the roll in motion with a short press. The contact line
        // can move out under the rider at roughly speed × 2.6 degrees.
        // As the weight goes over, catch it with the bars. Then let the
        // roll build at part of the rate of a free fall from upright.
        let entering = wanted * (wanted - lean) > 0.;
        let most = if entering && speed >= rider.stands {
            let start = speed.max(rider.crawls) * 0.045 / falls.slow;
            // On a change of side take the old lean back out first.
            let roll = 0.45 * (g / falls.slow).sqrt() * lean * wanted.signum();
            most.min((start - 3. * roll).max(roll))
        } else {
            most
        };
        // Ask for a quicker roll on entry. Damping it harder too left a
        // light stick turning the bars out for much of the first bend.
        let quick = if entering {
            1.6 * rider.quick
        } else {
            rider.quick
        };
        let swings = quick / (2. * rider.calm) * (wanted - lean);
        let swings = swings.clamp(-most, most);
        // The bend under which it swings there like a spring with a damper.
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
            } else if (1..=4).contains(&front.material) {
                // Loose soil has to move before it can hold a lateral force.
                rider.shear_angle * holds / grip.max(0.05)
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
            let balances = ((speed - rider.crawls) / rider.crawls).clamp(0., 1.);
            let points = steer * steering.lock;
            (points + (turned - points) * balances).clamp(-steering.lock, steering.lock)
        } else {
            // In the air they hold it the way it goes, so that it lands rolling.
            slides(front) * turns
        };
        // What the lean takes of the grip is gone for the throttle and the brakes.
        let leant = (steep(balanced) / grip.max(0.05)).clamp(-1., 1.);
        let eases = (1. - leant * leant).sqrt();
        // The hand on the throttle feels when the engine asks for more than the rest.
        // The harder it pulls the more of the weight goes to the rear wheel.
        // To get going they try it even where the slope alone seems to take all.
        let slow = (1. - speed / rider.goes).clamp(0., 1.);
        let holds = rider.pulls * eases.max(rider.tries * slow) * grip;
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
        let lifts = if front.grounded {
            1.
        } else {
            let level = if rear.grounded { rear.normal } else { Y };
            let rises = -dot(self.angular_velocity, rotate(self.orientation, X));
            let nose = dot(self.forward(), level).clamp(-1., 1.).asin();
            (1. - (nose + rider.anticipation * rises) / rider.lifts).clamp(0., 1.)
        };
        gas *= lifts;
        // In a jump too, or it would kick as it lands.
        // The shoulder rolls on a smaller circle. The solver already
        // knows how fast the tread slips there, including the hub motion.
        let spin = if rear.grounded {
            rear.patch_speed.slip / rear.patch_speed.hub.abs().max(rider.rolls)
        } else {
            (rear.omega * rear.mount.tyre.radius - ahead) / ahead.max(rider.rolls)
        };
        let loose = spin.max(rider.swings * slides(rear).abs());
        let [some, all] = rider.spins;
        let holds = ((all - loose) / (all - some)).clamp(0., 1.);
        gas *= holds;
        let [more, less] = [rider.tries_harder, rider.lets_go];
        let dares = if loose > some {
            -less
        } else if rear.grounded && pulls > 0.6 * spare {
            more
        } else {
            0.
        };
        let dares = (self.feels.dares + dares * dt).clamp(1., rider.boldest);
        // Where the wheels are more in the air than on the ground they go slower, once they go.
        gas *= (1. - rider.minds * rough * (1. - slow)).max(0.2);
        // They hear it when it screams behind a clutch that slips.
        gas *= ((rider.flares + rider.flare_span - self.power.flares()) / rider.flare_span)
            .clamp(0., 1.);
        // An engine at idle pushes on, so they pull the clutch as well.
        let bears = spare * rear.mount.tyre.radius * holds * lifts;
        // Brakes are built for the weight on Earth. Where it is less, less of them throws it
        // over its front wheel.
        let brakes = eases * earth.min(1.) * if rear.grounded { 1. } else { 0.5 };
        let wants = if input.throttle < 0. && !input.brake {
            1.
        } else if input.throttle > 0. && !input.brake {
            2. * (1. - ahead / rider.pace).clamp(0., 0.5)
        } else {
            0.
        };
        let [up, down] = [rider.stands_up, rider.sits_down];
        let walks = self.feels.walks;
        let walks = walks + (wants - walks).clamp(-down * dt, up * dt);
        // The trunk swings against the machine. Return that momentum
        // through the wheels once the rider catches the lean. Returning
        // it during the push fights the start of the bend.
        let swing = self.feels.swing;
        let back = if flies > 0. || entering {
            0.
        } else {
            swing / rider.rights
        };
        let shoulders = self.carries(rider) * falls.high * falls.slow;
        let turns = swing + ((falls.own + shoulders) * sway - back) * dt;
        let push = turns.clamp(-rider.throws, rider.throws) - swing;
        let push = push.clamp(-rider.trunk * dt, rider.trunk * dt);
        self.feels = Feels {
            eased,
            dares,
            rough,
            walks,
            aims,
            wanted,
            swing,
            down: self.feels.down,
            soles: [None; 2],
        };
        // Balance, steering by lean and walking are the rider's body. With
        // direct pedals the rider never meters the player's throttle or brakes.
        let (gas, bears, brakes) = match input.help {
            super::DrivingHelp::Full => (gas, bears, brakes),
            super::DrivingHelp::Some => {
                // The player has no clutch lever. Feed it in up to
                // the static tipping torque. Nothing senses or limits spin.
                let tip = front.mount.load() * earth / high;
                (1., rider.reserve * tip * rear.mount.tyre.radius, 1.)
            }
            super::DrivingHelp::Off => (1., f64::INFINITY, 1.),
        };
        Hands {
            controls: input,
            angle,
            eases: gas,
            bears,
            // With the rear wheel up nobody pulls harder.
            brakes,
            leans: push,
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

    /// A foot on the ground beside it, as long as it is slow.
    pub(super) fn stands_by<const W: usize>(
        &mut self,
        rider: &Rider,
        m: &mut Motion<W>,
        gas: f64,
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
        let g = self.gravity;
        let falls = self.topples(g);
        let stiff = rider.holds * falls.weight;
        let slows = 2. * (stiff * self.mass() * falls.high * falls.slow).sqrt();
        // At a walk the rider can push off with one boot to roll into
        // the turn. Use the other when stopping on that side.
        let wanted = self.feels.wanted;
        let aim = self.feels.aims;
        let rest = near * rider.leans_on * if aim < 0. { -1. } else { 1. };
        let walk = (2. - norm(self.velocity) / rider.crawls).clamp(0., 1.);
        let stands = near.max(walk) * (stiff * (lean - wanted - rest) + slows * falling);
        let tips = self.catch(lean);
        let beyond = tips - rider.tips * tips.signum();
        let dabs = slow * (stiff * beyond + slows * falling);
        let dabs = if tips.abs() > rider.tips && dabs * tips > 0. {
            dabs
        } else {
            0.
        };
        let couple = if stands.abs() > dabs.abs() {
            stands
        } else {
            dabs
        };
        // Share the vertical reaction between the two boots. The difference
        // balances roll. The sum takes the rider's weight off the springs.
        let [x, y, z] = rider.foot;
        // The legs unload the sprung mass. They cannot lift the hubs directly.
        let supported = self.build.body.mass * g;
        let leg = rider.leg.min(supported);
        let difference = (couple / x).clamp(-leg, leg);
        let walks = self.feels.walks;
        let direction = if gas < 0. { -1. } else { 1. };
        let speed = dot(self.velocity, self.forward()) * direction;
        let pace = if gas < 0. { rider.backs } else { rider.pace };
        let effort = (gas.abs() / rider.effort).min(1.) * (1. - speed / pace).clamp(0., 1.);
        let push = rider.paddles * effort;
        let weight = self.carries(rider) * g;
        let lift = (weight + push).min(rider.lift * supported);
        let total = (walks * lift).clamp(difference.abs(), 2. * rider.leg - difference.abs());
        let [a, _, b] = self.forward();
        let ahead = unit_or([a, 0., b], Z);
        let left = cross(Y, ahead);
        for (foot, side) in [1., -1.].into_iter().enumerate() {
            let load = 0.5 * (total + side * difference);
            if load <= 0. {
                continue;
            }
            let arm = add(
                scale(left, x * side),
                scale(ahead, z + rider.stride * walks),
            );
            let mut point = add(self.position, arm);
            let bed = ground.sample(point[0], point[2]);
            if bed.height < point[1] + y - rider.reach {
                continue;
            }
            point[1] = bed.height;
            self.feels.soles[foot] = Some(inverse(self.orientation, sub(point, self.position)));
            // The same friction cone has to hold them on a slope and
            // propel the bike. A boot out of reach gives no impulse.
            let up = normal(bed);
            let way = unit_or(cross(left, up), ahead);
            let [grip, _] = holds(
                &self.build.grips,
                TyreKind::OffRoad,
                &self.wheels[0].mount.tyre,
                &bed,
                0.,
            );
            let force = add(
                scale(Y, load),
                scale(way, direction * walks * push * load / total),
            );
            let bears = dot(force, up).max(0.);
            let across = sub(force, scale(up, bears));
            let share = (grip * bears / norm(across).max(f64::MIN_POSITIVE)).min(1.);
            let j = scale(add(scale(up, bears), scale(across, share)), dt);
            let turn = cross(sub(point, self.position), j);
            m.impulse(&body_row(
                inverse(self.orientation, j),
                inverse(self.orientation, turn),
            ));
            let (length, width) = (rider.sole, rider.boot);
            let contact = Contact {
                wheel: None,
                point,
                normal: up,
                forward: way,
                impulse: scale(j, -1.),
                moment: [0.; 3],
                normal_load: bears,
                pressure: bears / (length * width),
                length,
                width,
                slip_speed: 0.,
                lateral_speed: 0.,
                hub_speed: self.speed(),
                sinkage: 0.,
                target_sinkage: None,
                work: 0.,
                dt,
            };
            ground.apply_shape(contact, &Underside::block(length, width));
        }
    }
    /// How far the left and the right foot of its rider are out to the ground, from 0 for on
    /// its peg up to 1. At a stand they prop up the low side.
    pub fn feet(&self) -> [f64; 2] {
        let Some(rider) = self.build.rider.filter(|_| !self.fallen) else {
            return [0.; 2];
        };
        let eases = |t: f64| {
            let t = t.clamp(0., 1.);
            t * t * (3. - 2. * t)
        };
        let speed = self.speed();
        let stands = eases(1. - speed / rider.stands);
        let slow = eases(2. * (1. - speed / rider.dabs));
        let lean = self.lean()[0];
        let tips = self.catch(lean) / rider.tips;
        let walks = eases(self.feels.walks);
        // Both boots come down while the rider changes supporting sides.
        [1., -1.].map(|side| {
            let rest = stands * eases(1. + side * lean / rider.leans_on.max(0.005));
            let dab = slow * eases(side * tips - 0.5);
            rest.max(dab).max(walks)
        })
    }
    /// What of its mass is that of the rider, kg.
    fn carries(&self, rider: &Rider) -> f64 {
        rider.weighs.min(0.8 * self.build.body.mass)
    }
}
