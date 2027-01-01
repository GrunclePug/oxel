//! Somebody on two wheels, who keeps them upright with what a real one has for it. On
//! the move that is the handlebar: they turn it to the side to which they fall, so
//! the wheels run back under them. To lean into a bend they let go of that balance and
//! first steer the other way, which nobody has to tell them: it follows from the same
//! law. Their weight goes forward as it pulls and back as it brakes, and near a stand
//! they put a foot down, and a leg only bears so much. The throttle and the brakes belong
//! to the player: nothing here takes any of them away.
use super::contact::holds;
use super::dynamics::*;
use super::geometry::normal;
use super::rubber::Rubber;
use super::*;
use crate::build::Rider;
mod body;
mod looks;
mod stance;
mod stand;
mod steps;
pub(crate) use stance::Tenth;
pub use stance::{Foot, Stance};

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
    /// How far their right foot presses the rear brake against a nose that comes up, over what
    /// it does for a stop.
    pub covers: f64,
    /// How far their right hand pulls the front lever as they brake, 0 to 1.
    pub lever: f64,
}
/// What the ground under the rear wheel holds, over its load, where it does not give way.
fn under_grip(v: &Vehicle) -> f64 {
    let w = &v.wheels[1];
    if w.material == 0 { 1. } else { 0.6 }
}
impl Wheel {
    /// How high its tyre would hang over the ground if nothing pressed it in, m.
    fn clear(&self, ground: &impl Road) -> f64 {
        let [x, y, z] = self.position;
        y - self.mount.tyre.radius - ground.height(x, z)
    }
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
/// The ground under both wheels, as far as somebody in the saddle knows it.
struct Under {
    /// What it holds to the side, over the load.
    grip: f64,
    /// How far it falls away to the left, rad.
    slope: f64,
    /// Lean at which it goes straight on across that, rad.
    level: f64,
    /// The middle of the frame over it, m.
    clear: f64,
    /// Either wheel sinks in.
    soft: bool,
    /// The front one is on asphalt or rock.
    firm: bool,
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
    fn under(&mut self, crown: Crown, ground: &impl Road) -> Under {
        let (front, rear) = (&self.wheels[0], &self.wheels[1]);
        let beds = [front, rear].map(|w| ground.sample(w.position[0], w.position[2]));
        let [bed, behind] = &beds;
        let [surface, _] = holds(
            &self.build.grips,
            self.tyre,
            &front.mount.tyre,
            bed,
            front.coverage,
        );
        let level = unit_or(cross(Y, self.forward()), X);
        let slope = (0.5 * (dot(bed.normal, level) + dot(behind.normal, level)))
            .clamp(-1., 1.)
            .asin();
        let floor = 0.5 * (bed.height + behind.height);
        let clear = (self.position[1] - floor).clamp(0.4, 1.5);
        let mut grip = surface;
        let mut soft = false;
        if let Some(s) = self.stance.as_deref_mut() {
            for ((known, fresh), bed) in s.knows.iter_mut().zip(s.soil).zip(&beds) {
                if fresh.is_some() || bed.material == 0 {
                    *known = fresh;
                }
                if let Some([.., most]) = *known {
                    grip = grip.min(most);
                    soft = true;
                }
            }
        }
        Under {
            grip,
            slope,
            // On a cross-slope a round tyre touches on its uphill shoulder, so
            // straight-ahead balance leans slightly uphill.
            level: slope + crown.bank(-slope),
            clear,
            soft,
            firm: bed.material == 0,
        }
    }
    /// Which share of its grip a wheel has left to hold to the side, with as much of a slide
    /// as they let it have. One that spins or drags pushes along the way that it slips.
    fn spare(&self, i: usize, speed: f64, most: f64) -> f64 {
        let aside = speed * most.sin();
        let along = self.stance.as_deref().map_or(0., |s| s.slips[i]);
        aside / aside.hypot(along).max(f64::MIN_POSITIVE)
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
        // A bank-angle switch responds to the resultant, which is nearly
        // upright in a balanced bend. Wait for weight on the frame as well.
        let down = self.chassis_grounded && lean.abs() > rider.falls;
        self.feels.down = if down { self.feels.down + dt } else { 0. };
        self.fallen |= self.feels.down >= 0.5;
        let front = &self.wheels[0];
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
                ..hands
            };
        }
        if self.fallen || down {
            let angle = front.steer;
            self.feels.soles = [None; 2];
            self.feels.gas = 0.;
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
                angle,
                brakes: rider.drags,
                ..hands
            };
        }
        let ways = &rider.ways;
        let ahead = dot(self.velocity, self.forward());
        // To go back they stop first. Boots that push while it still rolls on get left behind.
        let input = if input.throttle < 0. && ahead > ways.feet.back {
            Controls {
                throttle: 0.,
                brake: true,
                ..input
            }
        } else {
            input
        };
        // The wrist turns the grip as far as the player asks, whatever the machine does.
        let wrist = ways.hand.wrist * dt;
        let asked = input.throttle.max(0.) - self.feels.gas;
        self.feels.gas += asked.clamp(-wrist, wrist);
        let throttle = if input.throttle < 0. {
            input.throttle
        } else {
            self.feels.gas
        };
        let angle = self.steers(rider, input, ground, dt);
        let sees = self.looks(ground, dt);
        self.walks(rider, input, ground, dt);
        // Nobody lets it roll back down a slope: they hold it until they are asked to go.
        let still = input.throttle.abs() <= ways.feet.means;
        let brake = input.brake
            || self.stance.as_deref_mut().is_some_and(|s| {
                s.holds = still && (s.holds || ahead < -ways.feet.back) && ahead < ways.feet.back;
                s.holds
            });
        let posture = self.places_weight(rider, sees, falling);
        let lever = self.squeezes(rider, brake, ground, dt);
        Hands {
            controls: Controls {
                throttle,
                brake,
                ..input
            },
            angle,
            posture,
            bears: self.lets_in(rider),
            covers: self.covers(rider, ground),
            lever,
            ..hands
        }
    }

    /// How fast the rear wheel would turn if it rolled, as far as the rider lets it spin before
    /// they take the next gear, rad/s.
    pub(super) fn rolls(&self, rider: &Rider) -> f64 {
        let radius = self.wheels[1].mount.tyre.radius;
        rider.ways.hand.spins * dot(self.velocity, self.forward()).max(0.) / radius
    }

    /// Nobody changes gear as the machine is thrown about, on a ramp or in the air.
    pub(super) fn shaken(&self, rider: &Rider) -> bool {
        let pitches = dot(self.angular_velocity, rotate(self.orientation, X)).abs();
        pitches > rider.ways.hand.shakes || !self.wheels[1].grounded
    }

    /// N m on the rear wheel up to which the clutch bites. They let it in gently where that
    /// wheel has to turn a crank that is slower, or it would drag along. What the engine gives
    /// goes through whole.
    fn lets_in(&self, rider: &Rider) -> f64 {
        let rear = &self.wheels[1];
        let drive = &self.power.drive;
        if drive.crank >= rear.omega * drive.ratio(&self.build.gears, false) {
            return f64::INFINITY;
        }
        rider.ways.hand.drags * self.holds_behind() * rear.normal_load * rear.mount.tyre.radius
    }

    /// The throttle stays where the player has it. They know the pull that lifts the front wheel
    /// off the ground from where their weight is, and the foot on the rear brake holds what the
    /// engine gives beyond that.
    fn covers(&self, rider: &Rider, ground: &impl Road) -> f64 {
        let (front, rear) = (&self.wheels[0], &self.wheels[1]);
        if !rear.grounded || self.feels.gas == 0. {
            return 0.;
        }
        let how = &rider.ways.hand;
        let radius = rear.mount.tyre.radius;
        let up = rear.normal;
        let ahead = unit_or(cross(rotate(self.orientation, X), up), Z);
        let foot = sub(rear.position, scale(up, radius));
        let middle = sub(self.center_of_mass(), foot);
        let (along, high) = (dot(middle, ahead), dot(middle, up).max(0.1));
        let mass = self.mass();
        let base = front.mount.at[2] - rear.mount.at[2];
        let nose = (front.clear(ground) - rear.clear(ground)) / base;
        let rises = -dot(self.angular_velocity, unit_or(cross(up, ahead), X));
        // And bring it back down as fast as they can press.
        let turns = self.build.body.inertia[0] + mass * dot(middle, middle);
        let sinks = turns * how.lowers * (how.lowers * nose.max(0.) + 2. * rises);
        // More of it has to stay there to steer.
        let keeps = 1. - how.light - how.bends * self.feels.aims.abs();
        let lifts = (keeps * mass * self.gravity * up[1] * along - sinks) / high;
        let pulls = (self.power.pulls() / radius).min(self.holds_behind() * rear.normal_load);
        ((pulls - lifts) * radius / rear.mount.brake.max(1.)).clamp(0., how.presses)
    }

    /// How hard the hand pulls the front lever, 0 to 1: so far that the rear wheel stays on the
    /// ground, and less as soon as the front one slips more than its tread can hold.
    fn squeezes(&mut self, rider: &Rider, brakes: bool, ground: &impl Road, dt: f64) -> f64 {
        let how = &rider.ways.hand;
        let (front, rear) = (&self.wheels[0], &self.wheels[1]);
        let speed = dot(self.velocity, self.forward()).max(0.);
        let up = front.normal;
        let ahead = unit_or(cross(rotate(self.orientation, X), up), Z);
        let radius = front.mount.tyre.radius;
        let middle = sub(
            self.center_of_mass(),
            sub(front.position, scale(up, radius)),
        );
        let (along, high) = (-dot(middle, ahead), dot(middle, up).max(0.1));
        let mass = self.mass();
        let tail =
            (rear.clear(ground) - front.clear(ground)) / (front.mount.at[2] - rear.mount.at[2]);
        let rises = dot(self.angular_velocity, unit_or(cross(up, ahead), X));
        let turns = self.build.body.inertia[0] + mass * dot(middle, middle);
        let sinks = turns * how.lowers * (how.lowers * tail.max(0.) + 2. * rises);
        let lifts = ((1. - how.light) * mass * self.gravity * up[1] * along - sinks) / high;
        let most = (lifts * radius / front.mount.brake.max(1.)).clamp(0., 1.);
        let slips = -front.patch_speed.slip / speed.max(rider.crawls);
        let grounded = front.grounded;
        let Some(s) = self.stance.as_deref_mut() else {
            return 1.;
        };
        if !brakes {
            s.lever = how.first;
        } else if grounded {
            let eases = (1. - slips / how.skids).clamp(-2., 1.);
            let rate = if eases < 0. { how.releases } else { how.pulls };
            s.lever = (s.lever + eases * rate * dt).clamp(0.05, 1.);
        }
        s.lever.min(most)
    }

    /// What share of its grip the rear wheel needs for the pull of the engine.
    fn drives_with(&self) -> f64 {
        let rear = &self.wheels[1];
        let holds = self.holds_behind() * rear.normal_load;
        (rear.tractive_force / holds.max(1.)).clamp(0., 1.)
    }

    /// What the ground under the rear wheel holds at the most, over the load, as they know it.
    fn holds_behind(&self) -> f64 {
        let knows = self.stance.as_deref().and_then(|s| s.knows[1]);
        knows.map_or(under_grip(self), |[.., most]| most)
    }

    /// Where the bars go: to the bend in which the machine rolls as the rider wants, and round
    /// so far that the front tyre holds it.
    fn steers(&mut self, rider: &Rider, input: Controls, ground: &impl Road, dt: f64) -> f64 {
        let g = self.gravity;
        let [lean, falling] = self.lean();
        let falls = self.topples(g);
        let crown = self.crown(&falls);
        let under = self.under(crown, ground);
        let ways = &rider.ways;
        let bars = &ways.bars;
        let steering = self.build.steering;
        let speed = dot(self.velocity, self.forward()).max(0.);
        let quickly = speed.max(rider.crawls);
        let held = self.held();
        let drives = self.drives_with();
        if let Some(s) = self.stance.as_deref_mut() {
            let feels = (dt / bars.feels).min(1.);
            s.held += (held - s.held) * feels;
            // While a wheel is in the air for a moment they go by what it did before.
            let [front, rear] = [&self.wheels[0], &self.wheels[1]];
            if rear.grounded {
                let holds = quickly * bars.lets.sin();
                let slips = rear.patch_speed.slip.hypot(rear.patch_speed.lateral);
                let loose = 1. - holds / holds.hypot(slips);
                s.loose += (loose - s.loose) * feels;
                s.drives += (drives - s.drives) * feels;
            }
            let load = front.mount.load() * g / STANDARD_GRAVITY;
            let light = 1. - (front.normal_load / (bars.needs * load).max(1.)).min(1.);
            s.light += (light - s.light) * feels;
            for (slips, w) in s.slips.iter_mut().zip(&self.wheels) {
                *slips += (w.patch_speed.slip.abs() - *slips) * feels;
            }
            s.aside += (self.wheels[1].patch_speed.lateral.abs() - s.aside) * feels;
        }
        let (front, rear) = (&self.wheels[0], &self.wheels[1]);
        let base = front.mount.at[2] - rear.mount.at[2];
        // They know what the ground holds and how tight they can turn. A wheel that spins or
        // brakes leaves less to lean on.
        let tightest = (bars.locks * steering.lock).tan() / base;
        let mut left = [0, 1].map(|i| self.spare(i, quickly, bars.slides));
        let (loose, light) = self.stance.as_deref().map_or((0., 0.), |s| {
            // What pulls at the rear wheel is not there to hold it in a bend, and a front one
            // that hardly touches the ground does not steer.
            left[1] = left[1].min((1. - s.drives.powi(2)).max(0.).sqrt().max(bars.least_left));
            (s.loose, s.light)
        });
        let trail = if under.firm { 1. } else { rider.trail };
        // The bank takes time to establish. When driving out of a slow
        // turn, look ahead by a fraction of a second at the thrust that
        // has actually reached the road.
        let picks_up = (rear.tractive_force / self.mass()).clamp(0., g);
        let entering = speed + bars.foresees * picks_up * (2. - speed / rider.crawls).clamp(0., 1.);
        let most = crown
            .bank(
                (rider.trusts * trail * under.grip * left[0].min(left[1]))
                    .min(entering * entering * tightest / g)
                    .atan(),
            )
            .min(rider.leans)
            * (1. - light);
        // Across a slope the ground pushes to one side already. Where that is all it holds,
        // they let it run downhill.
        let reach = crown.bank((rider.trusts * under.grip).atan());
        let steer = input.steer.clamp(-1., 1.);
        let turned = steering.rate * dt;
        self.feels.aims += (steer - self.feels.aims).clamp(-turned, turned);
        let rest = self.stance.as_mut().map_or(0., |s| {
            s.lean_on(
                rider,
                stance::Support {
                    speed: self.velocity[0].hypot(self.velocity[2]),
                    steer,
                    lean,
                    falling,
                    slope: under.slope,
                    level: under.level,
                    clear: under.clear,
                    stands: front.grounded && rear.grounded,
                },
                &falls,
                crate::fleet::MOTORCYCLE_SEAT,
            )
        });
        // A rear wheel that spins holds nothing to the side, and only the front one steers and
        // balances. What brings the lean about turns the nose as well. So they stop a nose that
        // comes round faster than the bend, or a tail that hangs out farther than they want it
        // to in a bend, by the opposite lean.
        let [x, _, z] = rotate(self.orientation, X);
        let level = unit_or([x, 0., z], X);
        let goes = |w: &Wheel| dot(w.velocity, level) - falling * w.mount.tyre.radius;
        let [walks, rolls] = bars.balances;
        let balances = ((speed - walks) / (rolls - walks).max(0.01)).clamp(0., 1.);
        let slides = |w: &Wheel| goes(w).atan2(quickly);
        let held = self.stance.as_deref().map_or(0., |s| s.held);
        let strays = self.angular_velocity[1] - held / quickly;
        let hangs = slides(rear) + bars.hangs * steer;
        let picks = balances * loose * (bars.trails * hangs - bars.picks * strays);
        let picks = picks.clamp(-bars.picks_most, bars.picks_most);
        let wanted = (under.level + steer * most + rest + picks)
            .clamp(under.slope - reach, under.slope + reach);
        self.feels.wanted = wanted;
        let balanced = crown.force(lean - under.slope);
        // The bars must catch the roll before reaching the requested bank.
        // Estimate the available angular deceleration across the remaining arc.
        // On a reversal gravity initially helps it stop.
        let delta = wanted - lean;
        let average = 0.5 * (steep(balanced) + steep(crown.force(wanted - under.slope)));
        let reserve = (under.grip - delta.signum() * average).max(bars.least * under.grip);
        let reserve = if under.soft {
            bars.soft * reserve
        } else {
            reserve
        };
        let catch = (2. * rider.stops * reserve * g / falls.slow * delta.abs()).sqrt();
        let quick = rider.quick / (2. * rider.calm);
        let rapid = (bars.rolls + bars.rolls_more * speed).min(bars.rolls_most);
        let mut rate = catch.min(rapid);
        if wanted * delta > 0. && lean * wanted >= 0. {
            // An initial press sends the contact line briefly outwards. Let
            // gravity build the roll from there. On a reversal first pick
            // up the previous lean while the tyres still have purchase.
            // At the handover from pointing the wheel to pressing
            // the bar, there is little forward motion to start the roll.
            let start = quickly * bars.press / falls.slow
                * (1. + bars.presses * (bars.until - quickly / rider.crawls).clamp(0., 1.));
            let fall = bars.drops * (g / falls.slow).sqrt() * lean;
            rate = rate.min(start.hypot(fall));
        }
        let swings = (bars.eager * quick * delta).clamp(-rate, rate);
        if let Some(s) = self.stance.as_deref_mut() {
            s.swings = swings;
        }
        let sway = 2. * rider.calm * rider.quick * (falling - swings);
        // What the ground holds to either side, and more on the side to which it falls.
        let holds = |side: f64| {
            let falls = (side * under.slope).max(0.);
            side * g * (falls + under.grip.atan()).min(1.4).tan()
        };
        let aside =
            (g * steep(under.slope + balanced) + falls.slow * sway).clamp(holds(-1.), holds(1.));
        let bend = aside / quickly.powi(2);
        // Its axle says which way it rolls: with the nose up and a lean that is not where
        // the nose points.
        if !front.grounded {
            // In the air they hold it the way it goes, so that it lands rolling. A fork that
            // leans turns its wheel further on the ground.
            return (slides(front) * lean.cos() / front.mount.kingpin[1])
                .clamp(-steering.lock, steering.lock);
        }
        // Where the rear wheel slides to one side the front one has to follow. And a
        // tyre needs an angle to hold, they know how much.
        let holds = steep(aside.atan2(g) - under.slope);
        let holds = holds.clamp(-rider.most * under.grip, rider.most * under.grip);
        let known = self.stance.as_deref().and_then(|s| s.knows[0]);
        let free = if under.firm && self.build.grips.compliant {
            Rubber::angle(
                &front.mount.tyre,
                holds,
                steep(lean - under.slope),
                under.grip,
            )
        } else if let Some([low, mid, high]) = known {
            // Invert the measured lateral force curve. Match only
            // what the tread can mobilise in a finite contact patch.
            let force = holds.abs();
            let [first, second, third] = bars.shears;
            let between = |a: f64, b: f64| ((force - a) / (b - a).max(0.001)).clamp(0., 1.);
            (first * between(0., low) + second * between(low, mid) + third * between(mid, high))
                .copysign(holds)
        } else if !under.firm {
            // Loose soil has to move before it can hold a lateral force.
            rider.shear_angle * holds / under.grip.max(bars.least)
        } else {
            0.
        };
        // One that brakes slips along as well, and needs more of an angle for the same force.
        let share = (holds / under.grip.max(bars.least)).clamp(-0.95, 0.95);
        let along = self.stance.as_deref().map_or(0., |s| s.slips[0]) / quickly;
        let more = along * share / (1. - share * share).sqrt();
        let needs = free + more.clamp(-bars.brakes, bars.brakes);
        // Both the bend and the required tyre slip are angles on
        // the road. Turn the raked fork until its axle is perpendicular
        // to that rolling direction.
        let course = (bend * base + slides(rear).tan()).atan() + needs;
        // A tyre that stands across the way it goes by more than it can hold only ploughs, and
        // one that brakes pushes the wheels out from under them.
        let way = goes(front).atan2(speed.max(bars.balances[0]));
        let pressed = -front.tractive_force / (under.grip * front.normal_load).max(1.);
        let [free, braked] = bars.bites;
        let bites = free + (braked - free) * pressed.clamp(0., 1.);
        let course = course.clamp(way - bites, way + bites);
        let (left, forward) = course.sin_cos();
        let (sine, cosine) = lean.sin_cos();
        let [_, up, back] = front.mount.kingpin;
        let turned = (left * cosine).atan2(forward * up - left * sine * back);
        // Hardly rolling the bars cannot balance it. They point into the bend then, and the
        // boots hold it up.
        // Once it rolls they let it lean to that side first. Bars that point there under an
        // upright machine throw it over to the other one.
        let leans = (steer.signum() * (lean - under.level) / rider.tips).clamp(0., 1.);
        let leans = 1. - (1. - leans) * (speed / walks.max(0.1)).min(1.);
        let points = steer * leans * steering.lock / (1. + speed / rider.crawls);
        (points + (turned - points) * balances).clamp(-steering.lock, steering.lock)
    }

    /// Where the weight of the rider goes from the middle of the saddle, in frame axes: over
    /// the bars as it pulls or climbs, back as it brakes, and into the bend.
    fn places_weight(&self, rider: &Rider, sees: looks::Sees, falling: f64) -> Vec3 {
        let Some(s) = self.stance.as_deref() else {
            return [0.; 3];
        };
        let trunk = &rider.ways.trunk;
        let g = self.gravity;
        let (front, rear) = (&self.wheels[0], &self.wheels[1]);
        let [lean, _] = self.lean();
        let speed = dot(self.velocity, self.forward()).max(0.);
        let steer = self.feels.aims;
        let across = {
            // At a walking turn a rider counterweights the bike, moving
            // their torso out so the frame can roll in beneath them.
            let upright = (2. - speed / rider.crawls).clamp(0., 1.);
            let moving = ((trunk.into - trunk.under * upright) * steer - trunk.stays * lean
                + trunk.damps * (falling - s.swings))
                .clamp(-trunk.most, trunk.most);
            // While they walk it, it has to rock over from boot to boot.
            let rocks = if s.steps.walks() { s.swings } else { 0. };
            // And until a boot finds the ground they throw their weight to its side.
            let standing = ((self.feels.wanted - lean) * trunk.balances
                + trunk.goes * self.goes_over(rider)
                - trunk.settles * (falling - rocks)
                - trunk.uphill * s.slope)
                .clamp(-0.5, 0.5);
            let flies = f64::from(u8::from(!(front.grounded && rear.grounded)));
            // At a stand turned bars make no bend.
            let rolls = (speed / rider.crawls).clamp(0., 1.) * (1. + steer.abs());
            let rolls = rolls.min(1.).max(flies);
            standing + (moving - standing) * rolls
        };
        // What presses them back or forward shifts the load of the wheels as well, on a climb
        // too. They bring back so much of it that both keep a part of theirs.
        let mass = self.mass();
        let own = self.carries(rider);
        let high = self.build.height() + self.local_com()[1];
        let base = front.mount.at[2] - rear.mount.at[2];
        // They know the pull of an engine that they open up, and are over the bars before it
        // comes, as far as the ground holds.
        let gears = &self.build.gears;
        let gear = self.power.drive.gear.max(1);
        let expects =
            self.feels.gas * trunk.expects * gears.ratio(gear, false) / gears.ratio(1, false);
        let pulls = expects.min(self.holds_behind() * rear.normal_load / mass);
        let shoves = if self.braking > 0. {
            s.body.shoves()
        } else {
            s.body.shoves().max(pulls)
        };
        let shifts = mass * shoves * high / base;
        let keeps = 1. - trunk.keeps;
        let light = |w: &Wheel| keeps * w.mount.load() * g / STANDARD_GRAVITY;
        let ahead = (shifts - light(front)).max(0.) - (-shifts - light(rear)).max(0.);
        let ahead = ahead * base / (own * g).max(1.);
        // The nose comes up: as far over the bars as they get.
        let lifts = !front.grounded && rear.grounded;
        // And back over a rear wheel that spins, which gives it more to hold on to.
        let spins = 1. - self.spare(1, speed.max(rider.crawls), rider.ways.bars.slides);
        let back = if self.feels.gas > 0. && ahead == 0. {
            trunk.behind * spins
        } else {
            0.
        };
        let ahead = if lifts { trunk.over } else { ahead - back } + sees.fore;
        let ahead = ahead + (sees.back - ahead) * sees.fast;
        // They hang back from a nose that drops with the rear wheel in the air, so that their
        // arms have a way to go once the front one lands.
        let ahead = if rear.grounded {
            ahead
        } else {
            // A rear wheel that races in the air shoots the machine ahead as it lands. They
            // hear the engine, and lean into that.
            let races = rear.omega * rear.mount.tyre.radius - speed;
            let nose = self.forward()[1].clamp(-1., 1.).asin();
            ahead.min(trunk.drops * nose) + trunk.lands * races.max(0.)
        };
        let ahead = ahead.clamp(-trunk.behind, trunk.over);
        // The tank is in the way of the hips.
        let rise = sees.rise.max(trunk.clears * (ahead - trunk.folds));
        // To heave it out of a hole they get off the saddle and over the bars.
        let (rise, ahead) = self.gets_up(rider).unwrap_or((rise, ahead));
        [trunk.hips * s.shift + trunk.high * across, rise, ahead]
    }

    /// What of its mass is that of the rider, kg.
    fn carries(&self, rider: &Rider) -> f64 {
        rider.weighs.min(0.8 * self.build.body.mass)
    }
}
