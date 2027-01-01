//! From a peg to a foothold. The choice of leg survives braking and a
//! change in spring load. The sole that bears is also the one drawn.
use super::*;
use crate::ways::Feet;
use oxel_systems::person::{
    ANKLE, BALL, HIP, PELVIS, Stature,
    boot::{self, Part, Soles},
};

/// The ball of a boot in the frame of the motorcycle. Interpolate from
/// the peg as the leg reaches out. The last few millimetres take load.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Foot {
    pub out: f64,
    pub pitch: f64,
    pub normal: Vec3,
    pub forward: Vec3,
}
impl Default for Foot {
    fn default() -> Self {
        Self {
            out: 0.,
            pitch: 0.,
            normal: Y,
            forward: Z,
        }
    }
}

/// Only a motorcycle needs this. The positions of the soles in a saved
/// rig let a rider take up the same stance on return.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Stance {
    #[serde(with = "Size")]
    pub person: Stature,
    pub(in crate::rigid) body: body::Body,
    pub(in crate::rigid) steps: Steps,
    pub(in crate::rigid) stand: stand::Stand,
    #[serde(skip)]
    pub(super) bars: Option<(f64, bool)>,
    pub(super) approach: unweight::Approach,
    pub(in crate::rigid) soil: [Option<[f64; 3]>; 2],
    pub feet: [Foot; 2],
    /// Hips to the left on the seat, m.
    pub shift: f64,
    side: f64,
    loaded: [f64; 2],
    rest: f64,
    level: f64,
    pub(super) slope: f64,
    clear: f64,
    /// Travel to and from the pegs before easing the two ends.
    travel: [f64; 2],
    #[serde(skip)]
    fitted: Option<Arc<Soles>>,
}

fn ease(t: f64) -> f64 {
    let t = t.clamp(0., 1.);
    t * t * (1. + 2. * (1. - t))
}

fn ready(out: f64) -> f64 {
    ease(1. - (1. - out) * 0.5 / (2. * boot::LUG))
}

const SIDES: [f64; 2] = [1., -1.];
const BALL_AHEAD: f64 = BALL[2] - ANKLE[2];
/// The ankle sits this far behind the middle of the sole.
const BEHIND: f64 = boot::BEHIND;

/// Road and posture state passed into [`Stance::lean_on`].
pub(super) struct Support {
    pub speed: f64,
    pub steer: f64,
    pub lean: f64,
    pub falling: f64,
    pub slope: f64,
    pub level: f64,
    pub clear: f64,
}

// Stature is shared with the walker, whose save format is independent.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(remote = "Stature")]
struct Size {
    height: f64,
}

impl Stance {
    // Keep the bearing foot and the measured shear curves across a restart.
    // Parallel-axis terms and boot moulds are always rebuilt from the rig.
    pub(crate) fn valid(&self) -> bool {
        let unit = |x: f64| (0. ..=1.).contains(&x);
        let steps = &self.steps;
        let body = &self.body;
        self.approach.valid()
            && unit(self.stand.out)
            && (0. ..=1e9).contains(&self.stand.load)
            && (self.stand.load == 0. || self.stand.out == 1.)
            && unit(norm(body.displacement))
            && (0. ..=500.).contains(&norm(body.velocity))
            && (!body.empty || (body.displacement == [0.; 3] && body.velocity == [0.; 3]))
            && (1. ..=2.5).contains(&self.person.height)
            && (0. ..1.).contains(&steps.phase)
            && [-1., 0., 1.].contains(&steps.direction)
            && unit(steps.ahead)
            && steps
                .plants
                .iter()
                .flatten()
                .flatten()
                .all(|x| x.is_finite())
            && self
                .soil
                .iter()
                .flatten()
                .flatten()
                .all(|x| (0. ..=100.).contains(x))
            && self.feet.iter().all(|f| {
                unit(f.out)
                    && f.pitch.is_finite()
                    && (0.99..=1.01).contains(&norm(f.normal))
                    && (0.99..=1.01).contains(&norm(f.forward))
            })
            && self.travel.into_iter().all(unit)
            && self.loaded.into_iter().all(|f| (0. ..=1e9).contains(&f))
            && [-1., 0., 1.].contains(&self.side)
            && [self.shift, self.rest, self.level, self.slope, self.clear]
                .into_iter()
                .all(f64::is_finite)
    }

    fn fit(&mut self, r: &Rider) {
        let size = [r.sole, r.boot];
        self.fitted = (size != boot::SOLE).then(|| Arc::new(Soles::new(size)));
    }

    /// The stand bears, or its shoe finds no ground as far down as the leg can let the bike.
    /// One that comes down too fast hits the ground with its shoe and goes on over it, unless
    /// somebody holds it until it rests.
    pub(super) fn over_stand(&self, how: &Feet, [lean, rate]: [f64; 2]) -> bool {
        let rests = rate.abs() < how.quiet;
        let stays = lean + 0.25 * rate < stand::TOUCHES + self.slope;
        let low = lean - self.level > how.lets_go * self.rest;
        self.stand.load > 0. && (stays || rests) || low && rests
    }

    pub(super) fn stow(&mut self) {
        self.feet = [Foot::default(); 2];
        self.shift = 0.;
        self.side = 0.;
        self.rest = 0.;
        self.slope = 0.;
        self.travel = [0.; 2];
        self.steps = Steps::default();
        self.approach = unweight::Approach::default();
        self.loaded = [0.; 2];
    }

    pub(super) fn braced(&self) -> f64 {
        ready(self.feet[0].out).max(ready(self.feet[1].out))
    }

    /// How much shorter the rider's leg is than the seat height demands.
    fn shortage(&self, r: &Rider, side: f64) -> f64 {
        let lift = if self.clear > 0. {
            (self.clear + r.foot[1]).max(0.)
        } else {
            0.
        };
        let drop = (side * r.foot[0] * self.slope.sin()).max(0.);
        (Stature::default().leg() - self.person.leg() + lift + drop).max(0.)
    }

    /// A shorter rider slides a hip towards the support side. The other
    /// thigh stays over the seat, keeping the machine between the legs.
    fn across(&self, r: &Rider, side: f64) -> f64 {
        (0.5 * r.boot + self.shortage(r, side)).min(HIP[0] + 0.5 * r.boot)
    }

    /// Plant near the peg with a short leg. A long one reaches farther
    /// forward and can stand farther out from the bike.
    fn place(&self, r: &Rider, side: f64) -> [f64; 2] {
        let short = self.shortage(r, side);
        let down = (side * self.slope.sin()).max(0.);
        let how = &r.ways.feet;
        [
            r.foot[0] - (short + how.closer * down).min(r.boot),
            r.foot[2] - (short + how.behind * down).min(0.5 * r.sole),
        ]
    }

    /// Drop the hip through the angle required by the leg and seat heights.
    /// Allow part of the shortage to be taken up by raising the heel.
    pub(super) fn lean_on(&mut self, r: &Rider, s: Support, falls: &Topples, seat: Vec3) -> f64 {
        self.level = s.level;
        self.slope = s.slope;
        self.clear = s.clear;
        let near = ease(2. * (1. - s.speed / r.stands));
        if near == 0. {
            self.side = 0.;
            self.rest = 0.;
            return 0.;
        }
        // Allow for the time needed to come off the peg. On a bank
        // start with the nearer (uphill) foot. Only change that choice
        // if the machine is already going away from its support.
        let ahead = s.lean - s.level + 0.25 * s.falling;
        if self.stand.down {
            // Push off the right boot before taking the weight on
            // the left. Both can bear until the old boot unloads.
            self.side = 1.;
        } else if ahead.abs() > r.tips && self.side * ahead <= 0. {
            self.side = ahead.signum();
        } else if s.slope.abs() > r.leans_on {
            if self.side == 0. || (s.slope * self.side > 0. && ahead.abs() < r.leans_on) {
                self.side = -s.slope.signum();
            }
        } else if s.steer.abs() > r.tips {
            self.side = s.steer.signum();
        } else if self.side == 0. {
            self.side = if ahead.abs() > r.leans_on {
                ahead.signum()
            } else {
                1.
            };
        }
        let scale = self.person.scale();
        let width = self.across(r, self.side) + HIP[0] * scale;
        let height = seat[1] + s.clear + (HIP[1] - PELVIS[1]) * scale;
        let [x, z] = self.place(r, self.side);
        let ahead = z - BALL_AHEAD - seat[2];
        let leg = self.person.leg();
        let span = (leg * leg - (x - width).powi(2) - ahead * ahead)
            .max(0.)
            .sqrt();
        let drop = height + self.side * x * s.slope.sin() - span - ANKLE[1];
        let lift = drop.min(BALL_AHEAD.hypot(ANKLE[1]) - ANKLE[1]);
        let down = (height - (drop - lift).max(0.)) / height.hypot(width);
        let angle = down.clamp(-1., 1.).acos() - width.atan2(height);
        // They let it down until the stand bears, which is out before the bike gets there. One
        // that fell on it from upright went on over it where the ground falls to that side.
        let (rest, most) = if self.stand.down {
            let shoe = stand::TOUCHES + s.slope;
            (shoe.max(r.leans_on), shoe.max(0.25 * r.falls))
        } else {
            (r.leans_on, 0.25 * r.falls)
        };
        let ask = angle.max(rest).min(most);
        let holdable = ((1. - 0.25) * r.leg * (x + ask.sin() * falls.high) / falls.weight.max(1.))
            .clamp(0., 1.)
            .asin();
        self.rest = near * self.side * ask.min(holdable);
        self.rest
    }

    /// Where to begin the next stroke. The same planted stride can
    /// also be shown to an observer who does not own the road.
    fn stride(&mut self, r: &Rider, direction: f64, speed: f64, dt: f64) -> f64 {
        self.steps.advance(r, direction, speed, self.side, dt);
        if direction != 0. {
            // Under the hip, with the ankle behind the ball of the boot.
            let below = crate::fleet::MOTORCYCLE_SEAT[2] + BALL_AHEAD - r.foot[2];
            below + direction * self.steps.ahead
        } else {
            0.
        }
    }

    fn move_feet(
        &mut self,
        r: &Rider,
        bore: [f64; 2],
        speed: f64,
        tips: f64,
        walking: bool,
        dt: f64,
    ) {
        let tip_gate = if self.side == 0. { r.tips } else { 2. * r.tips };
        for (i, side) in SIDES.into_iter().enumerate() {
            let catch = speed < r.dabs && side * tips > tip_gate;
            // A pivot on a loaded foot is possible. Picking it straight
            // up before the other one is down is not.
            let bears = bore[i] > 10. && speed < r.stands && self.feet[1 - i].out < 0.99;
            let target = if catch || bears || side == self.side || walking {
                1.
            } else {
                0.
            };
            let t = &mut self.travel[i];
            // About a quarter second to clear the peg and set a foot down.
            let step = dt / 0.25;
            *t += (target - *t).clamp(-step, step);
            self.feet[i].out = ease(*t);
        }
        let balance = self.feet[0].out - self.feet[1].out;
        self.shift = self.across(r, balance) * balance;
    }
}

/// Once the boot takes weight, its ball stays at this spot on the road.
/// The other leg folds and swings through for the next step.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(in crate::rigid) struct Steps {
    plants: [Option<Vec3>; 2],
    phase: f64,
    direction: f64,
    ahead: f64,
}

impl Steps {
    pub(in crate::rigid) fn translate(&mut self, offset: Vec3) {
        for at in self.plants.iter_mut().flatten() {
            *at = add(*at, offset);
        }
    }

    fn phase(&self, foot: usize) -> f64 {
        (self.phase + 0.5 * foot as f64).fract()
    }

    fn advance(&mut self, r: &Rider, direction: f64, speed: f64, side: f64, dt: f64) {
        if direction == 0. {
            *self = Self::default();
            return;
        }
        if direction != self.direction {
            *self = Self {
                direction,
                // Start the stride on the supporting side. Mirrored inputs
                // should not put the heavy first push on the same boot.
                phase: if side < 0. { 0.5 } else { 0. },
                ..Self::default()
            };
        }
        let how = &r.ways.feet;
        let period = (how.step - how.hurries * speed).max(how.quickest.min(how.step));
        // Aim half a stance ahead of the hip. Even a trapped wheel
        // needs another foothold for the next push.
        self.ahead = (0.5 * period * how.bears * speed + how.ahead).min(how.strides * r.stride);
        let advance = dt / period;
        for k in 0..2 {
            if self.phase(k) + advance >= 1. {
                self.plants[k] = None;
            }
        }
        self.phase = (self.phase + advance).fract();
    }

    fn bearing(&self, how: &Feet, foot: usize) -> f64 {
        let phase = self.phase(foot);
        ease(phase / how.takes) * ease((how.bears - phase) / how.takes)
    }

    fn foot(&mut self, how: &Feet, foot: usize, target: Vec3) -> (Vec3, f64) {
        let phase = self.phase(foot);
        let start = *self.plants[foot].get_or_insert(target);
        let t = ((phase - how.bears) / (1. - how.bears)).max(0.);
        let rise = if t > 0. {
            how.lifts * (std::f64::consts::PI * t).sin()
        } else {
            0.
        };
        (add(start, scale(sub(target, start), ease(t))), rise)
    }
}

/// In the plane of the ground, from the ankle towards the ball.
struct Landing {
    at: Vec3,
    up: Vec3,
    way: Vec3,
    pitch: f64,
    bed: Surface,
    // How far the ground can give before the leg can no longer bear.
    spare: f64,
    hip: Vec3,
    leg: f64,
}
impl Landing {
    /// Let the knee fold to take up spare reach. Otherwise extend it
    /// and rock forwards round the ball of the boot. The ankle turns
    /// on a circle about the ball. Project the hip onto its plane and
    /// intersect it with the end of the straight leg.
    fn lean(&mut self) {
        let arm = sub(sub(self.hip, self.at), scale(self.up, BALL[1]));
        let rise = ANKLE[1] - BALL[1];
        let (height, along) = (dot(arm, self.up), dot(arm, self.way));
        let a = height * rise - along * BALL_AHEAD;
        let b = height * BALL_AHEAD + along * rise;
        let radius = rise.hypot(BALL_AHEAD);
        let d = dot(arm, arm) + radius * radius;
        let h = a.hypot(b);
        self.spare = self.leg - (d - 2. * h).max(0.).sqrt();
        self.pitch = if d - 2. * a <= self.leg * self.leg {
            0.
        } else {
            let cosine =
                ((d - self.leg * self.leg) / (2. * h.max(f64::MIN_POSITIVE))).clamp(-1., 1.);
            (b.atan2(a) - cosine.acos()).max(0.)
        };
    }

    /// A heel lifts clear as soon as a row of lugs separates from the ground.
    fn press(&self, r: &Rider, soles: &Soles, ground: &impl Road) -> Option<(Part, f64)> {
        let fore = if self.pitch > 0.5 {
            Part::Toes
        } else {
            Part::Ball
        };
        // A boot can span a step or a rut. Check the ground under each
        // part before allocating its share of the force.
        let area = |part| {
            let [x, y, z] = self.half(part, r);
            soles.area(part) * ease(1. + (ground.height(x, z) - y) / boot::LUG)
        };
        let heel = if self.pitch.sin() * r.sole * 0.5 < boot::LUG {
            area(Part::Heel) * ease(1. - self.pitch.sin() * r.sole * 0.5 / boot::LUG)
        } else {
            0.
        };
        let total = heel + area(fore);
        if total > 0. {
            Some((fore, heel / total))
        } else {
            None
        }
    }

    fn half(&self, part: Part, r: &Rider) -> Vec3 {
        let [centre, _] = part.patch(r.sole);
        let ball = (BALL_AHEAD - BEHIND) * r.sole / boot::SOLE[0];
        add(self.at, scale(self.way, centre - ball))
    }
}

impl Vehicle {
    /// Request a steering angle (a fraction of lock) and brake while
    /// walking alongside an unpowered machine. None releases it.
    pub fn lead_bars(&mut self, input: Option<(f64, bool)>) {
        if let Some(s) = self.stance.as_deref_mut() {
            s.bars = input
                .filter(|(x, _)| x.is_finite())
                .map(|(x, brake)| (x.clamp(-1., 1.) * self.build.steering.lock, brake));
        }
    }

    fn grip(&self, side: f64) -> Vec3 {
        let front = &self.wheels[0];
        let fork = &front.mount;
        let bar = sub(
            [0.36 * side, 1.2552, 0.2765],
            crate::fleet::MOTORCYCLE_MIDDLE,
        );
        let steer = turn(fork.kingpin, front.steer);
        add(fork.pivot, rotate(steer, sub(bar, fork.pivot)))
    }

    /// Pelvis, grips and pegs on the motorcycle model, left then right.
    /// In frame axes. Grips follow the moving fork.
    pub fn saddle(&self) -> [Vec3; 5] {
        use crate::fleet::{MOTORCYCLE_MIDDLE as centre, MOTORCYCLE_SEAT};
        [
            MOTORCYCLE_SEAT,
            self.grip(1.),
            self.grip(-1.),
            sub([0.2, 0.385, -0.12], centre),
            sub([-0.2, 0.37, -0.12], centre),
        ]
    }

    /// Grip on the actual moving handlebar and handrail alongside the
    /// saddle. The offsets are from the motorcycle model, in metres.
    /// Returned from the frame origin in world axes, left hand first.
    pub fn handholds(&self, side: f64) -> [Vec3; 2] {
        let hand = self.grip(side);
        let rail = [0.12 * side, 0.137, -0.571];
        let order = if side > 0. {
            [hand, rail]
        } else {
            [rail, hand]
        };
        order.map(|p| rotate(self.orientation, p))
    }

    pub(crate) fn fit_rider(&mut self) {
        let Some(r) = self.build.rider else {
            self.stance = None;
            return;
        };
        // A live tuning change must not finish a foot's stroke. Only
        // infer a stance from the saved contacts when there is none.
        let mass = self.carries(&r);
        if let Some(stance) = &mut self.stance {
            stance.fit(&r);
            stance.body.weigh(&self.build, mass);
            return;
        }
        let mut stance = Box::<Stance>::default();
        stance.fit(&r);
        if self.velocity[0].hypot(self.velocity[2]) < r.stands {
            for (i, foot) in self.feels.soles.iter().enumerate() {
                if foot.is_some() {
                    stance.travel[i] = 1.;
                    stance.feet[i].out = 1.;
                }
            }
            stance.side = stance.travel[0] - stance.travel[1];
            stance.shift = stance.across(&r, stance.side) * stance.side;
        }
        self.stance = Some(stance);
    }

    /// From the foot peg to the ground, with no second decision in the artist's rig.
    pub fn feet(&self) -> [f64; 2] {
        self.stance
            .as_ref()
            .filter(|_| !self.fallen)
            .map_or([0.; 2], |s| s.feet.map(|f| f.out))
    }

    /// How far the heel has to rise before hip, knee, ankle and the
    /// contact under the ball can all be in the same place.
    fn landing(&self, r: &Rider, side: f64, step: f64, ground: &impl Road) -> Option<Landing> {
        let stance = self.stance.as_deref()?;
        let left = unit_or(cross(Y, self.forward()), X);
        let direction = cross(left, Y);
        let [mut x, z] = stance.place(r, side);
        if stance.steps.direction != 0. {
            // Bring the feet in closer during a stride to leave
            // fore-and-aft reach without rocking the whole bike.
            x = x.min(r.foot[0] - r.ways.feet.narrow * r.boot);
        }
        let size = stance.person.scale();
        let offset = [
            stance.shift + side * HIP[0] * size,
            (HIP[1] - PELVIS[1]) * size + stance.body.displacement[1],
            stance.body.displacement[2],
        ];
        let hip = add(
            self.position,
            rotate(self.orientation, add(crate::fleet::MOTORCYCLE_SEAT, offset)),
        );
        let leg = stance.person.leg();

        // While pushing, reach forward only as far as the leg allows.
        // Keep the knee a little bent for movement of the suspension.
        let point = |distance| {
            add(
                self.position,
                add(scale(left, side * x), scale(direction, z + distance)),
            )
        };
        let mut at = point(step);
        let mut bed = ground.sample(at[0], at[2]);
        if step > 0. {
            let arm = sub(hip, at);
            let reach = leg - 2. * boot::LUG;
            let high = hip[1] - bed.height - ANKLE[1];
            let ahead = (reach * reach - dot(arm, left).powi(2) - high * high)
                .max(0.)
                .sqrt()
                + BALL_AHEAD;
            let short = (-dot(arm, direction) - ahead).clamp(0., step);
            if short > 0. {
                at = point(step - short);
                bed = ground.sample(at[0], at[2]);
            }
        }
        if bed.height < at[1] + r.foot[1] - r.reach {
            return None;
        }
        at[1] = bed.height;
        let up = normal(bed);
        let way = unit_or(cross(left, up), direction);
        let mut land = Landing {
            at,
            up,
            way,
            bed,
            hip,
            leg,
            pitch: 0.,
            spare: 0.,
        };
        land.lean();
        Some(land)
    }
    /// A remote machine has its pose and velocity from the host. Its
    /// lean tells which foot came down. Nothing presses the ground here.
    pub fn follow_rider(&mut self, ground: &impl Road, dt: f64) {
        let Some(r) = self.build.rider else {
            return;
        };
        let speed = self.velocity[0].hypot(self.velocity[2]);
        let [lean, _] = self.lean();
        let ahead = dot(self.velocity, self.forward());
        let backs = speed < r.stands && ahead < -r.ways.feet.back && lean.abs() < r.falls;
        let Some(stance) = self.stance.as_deref_mut() else {
            return;
        };
        stance.level = 0.;
        stance.slope = 0.;
        if speed >= r.stands || lean.abs() > r.falls {
            stance.side = 0.;
        } else if lean.abs() > 0.5 * r.leans_on {
            stance.side = lean.signum();
        } else if stance.side == 0. {
            stance.side = 1.;
        }
        let bore = stance.loaded;
        stance.move_feet(&r, bore, speed, 0., backs, dt);
        let stride = stance.stride(&r, if backs { -1. } else { 0. }, speed, dt);
        for (foot, side) in SIDES.into_iter().enumerate() {
            if self.feet()[foot] == 0. {
                self.feels.soles[foot] = None;
            } else if let Some(mut land) = self.landing(&r, side, stride, ground) {
                if backs {
                    self.swing_boot(foot, &mut land, ground);
                }
                self.aim_boot(foot, &land);
            } else {
                self.feels.soles[foot] = None;
            }
        }
    }

    /// Bring an observer's copy to where the host has it. A planted sole
    /// stays behind on the bed, unless the whole machine has been moved.
    pub fn follow_to(&mut self, offset: Vec3) {
        self.translate(offset);
        if let (Some(s), Some(r)) = (self.stance.as_deref_mut(), &self.build.rider)
            && norm(offset) < r.stride
        {
            s.steps.translate(scale(offset, -1.));
        }
    }

    fn swing_boot(&mut self, foot: usize, land: &mut Landing, ground: &impl Road) {
        let left = unit_or(cross(Y, self.forward()), X);
        let how = &self.build.rider.as_ref().expect("a rider").ways.feet;
        let steps = &mut self.stance.as_mut().expect("mounted rider").steps;
        let (mut at, rise) = steps.foot(how, foot, land.at);
        // The knee can unfold only to the end of its reach. A
        // planted boot bears on the actual bed at its anchor.
        land.bed = ground.sample(at[0], at[2]);
        at[1] = land.bed.height + rise;
        land.at = at;
        land.up = normal(land.bed);
        land.way = unit_or(cross(left, land.up), land.way);
        land.lean();
    }

    fn aim_boot(&mut self, foot: usize, land: &Landing) {
        let pose = &mut self.stance.as_mut().expect("the rider is mounted").feet[foot];
        pose.normal = inverse(self.orientation, land.up);
        pose.forward = inverse(self.orientation, land.way);
        pose.pitch = land.pitch;
        self.feels.soles[foot] = Some(inverse(self.orientation, sub(land.at, self.position)));
    }

    pub(in crate::rigid) fn stands_by<const W: usize>(
        &mut self,
        r: &Rider,
        m: &mut Motion<W>,
        gas: f64,
        ground: &mut impl Road,
        dt: f64,
    ) {
        let speed = self.velocity[0].hypot(self.velocity[2]);
        let walks = self.feels.walks;
        let [lean, falling] = self.lean();
        // What the boots bore in the last step tells which of them may come up now.
        let stance = self.stance.as_deref_mut();
        let bore = stance.map_or([0.; 2], |s| std::mem::take(&mut s.loaded));
        if self.fallen
            || self.feels.down > 0.
            || lean.abs() > r.falls
            || (speed >= r.dabs.max(r.stands) && walks == 0. && self.feet() == [0.; 2])
        {
            return;
        }
        let tips = self.catch(lean);
        let lean_ahead = lean + 0.25 * falling;
        let how = &r.ways.feet;
        let walking =
            speed < r.stands && (walks > 0. || (gas > 0. && self.feels.aims.abs() > how.means));
        let Some(stance) = self.stance.as_deref_mut() else {
            return;
        };
        let loses = speed < r.stands && (lean_ahead - stance.level) * stance.side < -r.leans_on;
        stance.move_feet(r, bore, speed, tips, walking || loses, dt);
        let direction = if gas < 0. { -1. } else { 1. };
        let stepping = walks > how.means && speed < r.stands && gas.abs() > 0.;
        let stride = stance.stride(r, if stepping { direction } else { 0. }, speed, dt);
        let level = stance.level;
        let fitted = stance.fitted.clone();
        if stance.travel == [0.; 2] {
            self.feels.soles = [None; 2];
            return;
        }
        let soles = fitted.as_deref().unwrap_or(&boot::STOCK);
        let g = self.gravity;
        let falls = self.topples(g);
        let stiff = r.holds * falls.weight;
        let slows = 2. * (stiff * self.mass() * falls.high * falls.slow).sqrt();
        let near = ease(1. - speed / r.stands);
        let slow = ease(1. - speed / r.dabs);
        let walk = (2. - speed / r.crawls).clamp(0., 1.);
        let stands = near.max(walk)
            * (stiff * (lean - self.feels.wanted)
                + falls.weight * (lean - level).sin()
                + slows * falling);
        let beyond = tips - r.tips * tips.signum();
        // A short leg deliberately leans farther down than the threshold
        // for a dab. At a stand only the chosen rest angle matters.
        let dabs = (1. - near) * slow * (stiff * beyond + slows * falling);
        let couple = if tips.abs() > r.tips && dabs * tips > 0. && dabs.abs() > stands.abs() {
            dabs
        } else {
            stands
        };
        // The bearing line is under the tyres, not below the leaning
        // rider. A foot on the inside of a lean has the longer arm.
        let arm = r.foot[0] + (couple.signum() * lean.sin() * falls.high).max(0.);
        let supported = self.build.body.mass * g;
        let leg = r.leg.min(supported);
        let difference = (couple / arm).clamp(-leg, leg);
        let speed = dot(self.velocity, self.forward()) * direction;
        let pace = if gas < 0. { r.backs } else { r.pace };
        let effort = (gas.abs() / r.effort).min(1.) * (1. - speed / pace).clamp(0., 1.);
        let push = r.paddles * effort;
        let weight = self.carries(r) * g;
        let lift = (weight * effort + push).min(r.lift * supported);
        let total = (walks * lift).clamp(difference.abs(), 2. * r.leg - difference.abs());
        for (foot, side) in SIDES.into_iter().enumerate() {
            let out = self.feet()[foot];
            if out == 0. {
                self.feels.soles[foot] = None;
                continue;
            }
            let Some(mut land) = self.landing(r, side, stride, ground) else {
                // The ground is out of reach, so the boot has nowhere to stay.
                self.feels.soles[foot] = None;
                continue;
            };
            let mut bearing = 1.;
            let mut other = 1.;
            if stepping {
                self.swing_boot(foot, &mut land, ground);
                let steps = &self.stance.as_ref().expect("mounted rider").steps;
                bearing = steps.bearing(how, foot);
                other = steps.bearing(how, 1 - foot);
            }
            // The target is useful to the artist even where the boot
            // hangs over a drop. Load starts in the last two lug heights
            // of travel, and only where a straight leg actually reaches.
            self.aim_boot(foot, &land);
            let ready = ready(out) * ease((land.spare - 0.5 * boot::LUG) / (2. * boot::LUG));
            // Pick up part of the other leg's share as that foot
            // leaves the ground, without exceeding single-leg strength.
            let support = 0.5 * (total + side * difference);
            // Only transfer thrust to the planted foot when doing so
            // does not press the machine away from its needed support.
            let transfer = (total - difference.abs()) * 0.5;
            let support = support + how.hands_over * (1. - other) * transfer;
            let load = support.min(leg) * ready * bearing;
            if load <= 0. {
                continue;
            }
            // Paddling uses static grip along the stride; any sideways slide
            // or coasting contact drags and wears the ground.
            let propulsion = direction * walks * push * load / total;
            let force = add(scale(Y, load), scale(land.way, propulsion));
            let bears = dot(force, land.up).max(0.);
            let arm = sub(land.at, self.position);
            let v = add(
                self.velocity,
                cross(scale(Y, self.angular_velocity[1]), arm),
            );
            let velocity = sub(v, scale(land.up, dot(v, land.up)));
            let slip = if stepping {
                // A stride can cancel the motion along the bike. A
                // sideways skid beyond the ankle's reach takes the boot
                // with it, and moves its next support by the same slip.
                let left = cross(land.up, land.way);
                let lateral = dot(velocity, left);
                let ahead = dot(velocity, land.way);
                let slip = add(
                    scale(left, lateral - lateral.clamp(-how.ankle, how.ankle)),
                    scale(land.way, ahead - ahead.clamp(-pace, pace)),
                );
                let stance = self.stance.as_mut().expect("matching rider");
                if let Some(p) = &mut stance.steps.plants[foot] {
                    *p = add(*p, scale(slip, dt));
                }
                slip
            } else {
                velocity
            };
            let speed = norm(slip);
            let Some((fore, heel)) = land.press(r, soles, ground) else {
                continue;
            };
            let pressure =
                bears * ((1. - heel) / soles.area(fore)).max(heel / soles.area(Part::Heel));
            let [x, _, z] = land.at;
            let gives = |share| boot::sink(ground, land.bed, x, z, pressure * share, r.boot);
            let mut sink = gives(1.);
            let mut carried = 1.;
            if sink > land.spare {
                // The leg can extend only so far. On yielding ground find
                // the part of the load it can carry within that stroke.
                let mut high = 1.;
                carried = 0.;
                for _ in 0..6 {
                    let mid = 0.5 * (high + carried);
                    if gives(mid) > land.spare {
                        high = mid;
                    } else {
                        carried = mid;
                    }
                }
                if carried == 0. {
                    continue;
                }
                sink = gives(carried);
            }
            if sink > 0. {
                land.at[1] -= sink;
                land.lean();
                self.aim_boot(foot, &land);
            }
            let Some((fore, heel)) = land.press(r, soles, ground) else {
                continue;
            };
            self.stance.as_mut().expect("matching rider").loaded[foot] = load * carried;
            let force = scale(force, carried);
            let bears = bears * carried;
            let [grip, _] = holds(
                &self.build.grips,
                TyreKind::OffRoad,
                &self.wheels[0].mount.tyre,
                &land.bed,
                0.,
            );
            let drag = scale(slip, -grip * bears / norm(slip).max(r.crawls));
            let across = add(sub(force, scale(land.up, bears)), drag);
            let share = (grip * bears / norm(across).max(f64::MIN_POSITIVE)).min(1.);
            let j = scale(add(scale(land.up, bears), scale(across, share)), dt);
            let work = (-dot(slip, j)).max(0.);
            for (part, portion) in [(fore, 1. - heel), (Part::Heel, heel)] {
                if portion <= 0. {
                    continue;
                }
                let point = land.half(part, r);
                let impulse = scale(j, portion);
                let turn = cross(sub(point, self.position), impulse);
                m.impulse(&body_row(
                    inverse(self.orientation, impulse),
                    inverse(self.orientation, turn),
                ));
                let [_, length] = part.patch(r.sole);
                let contact = Contact {
                    // As on foot, keep the heel and forefoot distinct from each
                    // other and from the bike's own tyres.
                    wheel: self.first.checked_add(
                        self.wheels.len() + 2 * foot + usize::from(part != Part::Heel),
                    ),
                    point,
                    normal: land.up,
                    forward: land.way,
                    impulse: scale(impulse, -1.),
                    moment: [0.; 3],
                    normal_load: bears * portion,
                    pressure: bears * portion / soles.area(part),
                    length,
                    width: r.boot,
                    slip_speed: dot(slip, land.way),
                    lateral_speed: dot(slip, cross(land.up, land.way)),
                    hub_speed: speed,
                    sinkage: sink,
                    target_sinkage: None,
                    work: work * portion,
                    dt,
                };
                ground.apply_shape(contact, soles.get(foot == 0, part));
            }
        }
    }
}
