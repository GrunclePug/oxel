//! From a peg to a foothold. The choice of leg survives braking and a
//! change in spring load. The sole that bears is also the one drawn.
use super::steps::Steps;
use super::*;
use crate::ways::Feet;
use oxel_systems::person::{
    ANKLE, BALL, HIP, PELVIS, Stature,
    boot::{self, Part, Soles},
};

mod saved;
pub(crate) use saved::Tenth;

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
    pub(super) ahead: looks::Ahead,
    /// Side force over the load at three slip angles, for the soil under each wheel in the
    /// last step, and as the rider remembers it.
    pub(in crate::rigid) soil: [Option<[f64; 3]>; 2],
    pub(super) knows: [Option<[f64; 3]>; 2],
    /// How fast each tread slips along, m/s, as the rider feels it.
    pub(super) slips: [f64; 2],
    /// How fast the rear one slides aside, m/s.
    pub(super) aside: f64,
    /// How hard the tyres push it to the left, m/s², as they feel it.
    pub(super) held: f64,
    /// How far the rear wheel slides instead of leading the machine, how much of its grip the
    /// engine takes, and how much of its load the front wheel lacks to steer, each 0 to 1.
    pub(super) loose: f64,
    pub(super) drives: f64,
    pub(super) light: f64,
    /// How far they pull the front lever, 0 to 1.
    pub(super) lever: f64,
    /// How deep each boot sank in where it last stood, m.
    pub(super) sunk: [f64; 2],
    /// How far it has spun without getting on, m.
    pub(super) spun: f64,
    /// They hold the brake against a slope.
    pub(super) holds: bool,
    /// How fast they mean to roll, rad/s.
    pub(super) swings: f64,
    pub feet: [Foot; 2],
    /// Hips to the left on the seat, m.
    pub shift: f64,
    /// The foot on which they stand at a stop, or that is out in a slow bend: 1 for the left.
    pub(super) side: f64,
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

pub(super) fn ease(t: f64) -> f64 {
    let t = t.clamp(0., 1.);
    t * t * (1. + 2. * (1. - t))
}

fn ready(out: f64) -> f64 {
    ease(1. - (1. - out) * 0.5 / (2. * boot::LUG))
}

pub(super) const SIDES: [f64; 2] = [1., -1.];
pub(super) const BALL_AHEAD: f64 = BALL[2] - ANKLE[2];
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
    /// Both wheels are on the ground.
    pub stands: bool,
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
        let body = &self.body;
        let curves = self.soil.iter().chain(&self.knows).flatten().flatten();
        self.ahead.valid()
            && self.steps.valid()
            && [self.loose, self.drives, self.light, self.lever]
                .into_iter()
                .all(unit)
            && unit(self.stand.out)
            && (0. ..=1e9).contains(&self.stand.load)
            && (self.stand.load == 0. || self.stand.out == 1.)
            && unit(norm(body.displacement))
            && (0. ..=500.).contains(&norm(body.velocity))
            && (!body.empty || (body.displacement == [0.; 3] && body.velocity == [0.; 3]))
            && (1. ..=2.5).contains(&self.person.height)
            && curves.into_iter().all(|x| (0. ..=100.).contains(x))
            && self
                .slips
                .into_iter()
                .chain(self.sunk)
                .chain([self.aside, self.spun])
                .all(|x| (0. ..=1e4).contains(&x))
            && self.feet.iter().all(|f| {
                unit(f.out)
                    && f.pitch.is_finite()
                    && (0.99..=1.01).contains(&norm(f.normal))
                    && (0.99..=1.01).contains(&norm(f.forward))
            })
            && self.travel.into_iter().all(unit)
            && self.loaded.into_iter().all(|f| (0. ..=1e9).contains(&f))
            && [-1., 0., 1.].contains(&self.side)
            && [
                self.shift,
                self.rest,
                self.level,
                self.slope,
                self.clear,
                self.swings,
                self.held,
            ]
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
        let stays = lean + 0.4 * rate < stand::TOUCHES + self.slope;
        let low = lean - self.level > how.lets_go * self.rest;
        self.stand.load > 0. && (stays || rests) || low && rests
    }

    /// The lean at which it goes straight on across the slope, rad.
    pub(super) fn level(&self) -> f64 {
        self.level
    }

    /// What each boot bore in the last step, N.
    pub fn boots(&self) -> [f64; 2] {
        self.loaded
    }

    pub(super) fn stow(&mut self) {
        self.feet = [Foot::default(); 2];
        self.shift = 0.;
        self.side = 0.;
        self.rest = 0.;
        self.slope = 0.;
        self.travel = [0.; 2];
        self.steps = Steps::default();
        self.ahead = looks::Ahead::default();
        self.swings = 0.;
        (self.aside, self.held, self.spun, self.holds) = (0., 0., 0., false);
        (self.loose, self.drives, self.light, self.lever) = (0., 0., 0., 0.);
        self.loaded = [0.; 2];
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

    /// The lean at which that leg reaches the ground, rad. Allow part of the shortage to be
    /// taken up by raising the heel.
    fn reaches_at(&self, r: &Rider, side: f64, seat: Vec3) -> f64 {
        let scale = self.person.scale();
        let width = self.across(r, side) + HIP[0] * scale;
        let height = seat[1] + self.clear + (HIP[1] - PELVIS[1]) * scale;
        let [x, z] = self.place(r, side);
        let ahead = z - BALL_AHEAD - seat[2];
        let leg = self.person.leg();
        let span = (leg * leg - (x - width).powi(2) - ahead * ahead)
            .max(0.)
            .sqrt();
        // The ground falls away from under the tyres to where the boot stands, and it sinks in.
        // They count on the same on the other side.
        let out = x + self.clear * self.rest.abs().sin();
        let [left, right] = self.sunk;
        let deep = left.max(right) + boot::LUG;
        let drop = height + side * out * self.slope.sin() + deep - span - ANKLE[1];
        let lift = drop.min(BALL_AHEAD.hypot(ANKLE[1]) - ANKLE[1]);
        let down = (height - (drop - lift).max(0.)) / height.hypot(width);
        down.clamp(-1., 1.).acos() - width.atan2(height)
    }

    /// Pick the foot for a stop or a slow bend, and say how far they lean onto it.
    pub(super) fn lean_on(&mut self, r: &Rider, s: Support, falls: &Topples, seat: Vec3) -> f64 {
        self.level = s.level;
        self.slope = s.slope;
        // With a wheel up in the air they still know how far it is to the ground.
        if s.stands || self.clear == 0. {
            self.clear = s.clear;
        }
        let how = &r.ways.feet;
        let near = ease(2. * (1. - s.speed / r.stands));
        let turns = s.steer.abs() > how.turns;
        if self.steps.walks() {
            // They rock over to the boot that pushes, and stand on both of them to heave.
            self.side = self.steps.leads();
            self.rest = self.side * how.rocks;
            return self.rest;
        }
        // Whoever has a foot down keeps it there until something throws them over to the other
        // side, they turn that way, or the ground is out of its reach.
        let ahead = s.lean - s.level + how.feels * s.falling;
        let far = |s: &Self, side: f64| s.reaches_at(r, side, seat);
        let over = how.over * r.tips;
        if self.stand.down {
            // Push off the right boot before taking the weight on
            // the left. Both can bear until the old boot unloads.
            self.side = 1.;
        } else if near == 0. {
            // In a bend that slow the inside foot goes out, ready to push the bike back up.
            let until = if self.side == 0. { 1. } else { how.until };
            let out = s.speed < until * r.dabs || self.skids(r, s.speed) > 0.;
            self.side = if out && turns { s.steer.signum() } else { 0. };
        } else if turns {
            self.side = s.steer.signum();
        } else if self.side == 0. {
            let nearer = far(self, -1.) - far(self, 1.);
            self.side = if ahead.abs() > over {
                ahead.signum()
            } else if nearer.abs() > how.level {
                nearer.signum()
            } else if ahead.abs() > r.leans_on {
                ahead.signum()
            } else {
                1.
            };
        } else if self.side * ahead < -over {
            self.side = -self.side;
        }
        if near > 0.
            && !self.stand.down
            && far(self, self.side) > how.farthest.max(far(self, -self.side) + how.level)
        {
            self.side = -self.side;
        }
        if near == 0. {
            self.rest = 0.;
            return 0.;
        }
        let angle = far(self, self.side);
        // They let it down until the stand bears, which is out before the bike gets there. One
        // that fell on it from upright went on over it where the ground falls to that side.
        let (rest, most) = if self.stand.down {
            let shoe = stand::TOUCHES + s.slope;
            (shoe.max(r.leans_on), shoe.max(0.25 * r.falls))
        } else {
            (r.leans_on, 0.25 * r.falls)
        };
        let ask = angle.max(rest).min(most);
        let [x, _] = self.place(r, self.side);
        let holdable = ((1. - 0.25) * r.leg * (x + ask.sin() * falls.high) / falls.weight.max(1.))
            .clamp(0., 1.)
            .asin();
        self.rest = near * self.side * ask.min(holdable);
        self.rest
    }

    /// How much a slide of the rear wheel calls for a foot on the ground, 0 to 1. One that is
    /// out stays out until the slide has nearly ended.
    fn skids(&self, r: &Rider, speed: f64) -> f64 {
        let how = &r.ways.feet;
        let from = if self.side == 0. { 1. } else { 0.3 };
        if speed > how.fast {
            return 0.;
        }
        ((self.aside / how.slides - from) / 0.3).clamp(0., 1.)
    }

    /// Boots come off the pegs and go back there. `strays` is how far it goes over against what
    /// they mean to do, and `tips` the lean that nothing holds.
    fn move_feet(
        &mut self,
        r: &Rider,
        bore: [f64; 2],
        speed: f64,
        [strays, tips]: [f64; 2],
        dt: f64,
    ) {
        let walks = self.steps.walks();
        let how = &r.ways.feet;
        let slow = speed < how.until * r.dabs || self.skids(r, speed) > 0.;
        // Both of them while the rear wheel spins and has not got it going yet.
        let spins = speed < r.dabs && self.slips[1] > how.spins;
        for (i, side) in SIDES.into_iter().enumerate() {
            // A foot goes out on the side to which it falls, and nobody lifts one that bears.
            let catch = slow && side * strays > r.tips;
            let bears = slow && bore[i] > 50.;
            let out = catch || bears || spins || side == self.side || walks;
            let target = f64::from(u8::from(out));
            let t = &mut self.travel[i];
            let step = dt / how.reaches[usize::from(catch)];
            *t += (target - *t).clamp(-step, step);
            self.feet[i].out = ease(*t);
        }
        let [left, right] = self.feet.map(|f| f.out);
        let balance = if walks {
            how.sways * self.steps.leads()
        } else {
            // The hips go to the foot on which they mean to stand, unless it falls to the other
            // side, or neither would reach the ground.
            let to = if self.side * tips < -r.tips || self.side == 0. {
                (tips / r.tips).clamp(-1., 1.)
            } else {
                self.side
            };
            to * if to > 0. { left } else { right }
        };
        let to = self.across(r, balance) * balance;
        let step = dt / how.reaches[usize::from(left.min(right) > 0.)] * HIP[0];
        self.shift += (to - self.shift).clamp(-step, step);
    }
}

/// In the plane of the ground, from the ankle towards the ball.
pub(super) struct Landing {
    pub at: Vec3,
    up: Vec3,
    way: Vec3,
    pitch: f64,
    bed: Surface,
    // How far the ground can give before the leg can no longer bear.
    pub spare: f64,
    pub hip: Vec3,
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

    /// How much of its strength a leg that is nearly straight still has to give, 0 to 1. The
    /// last of it goes over the height of two rows of lugs.
    pub fn bears(&self) -> f64 {
        ease((self.spare - 0.5 * boot::LUG) / (2. * boot::LUG))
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

    /// The side to which they still have to go over at a stop, until the foot bears on which they
    /// mean to stand, and how far, -1 to 1.
    pub(super) fn goes_over(&self, r: &Rider) -> f64 {
        let Some(s) = self.stance.as_deref() else {
            return 0.;
        };
        let speed = self.velocity[0].hypot(self.velocity[2]);
        let stays = (1. - speed / r.ways.feet.stays).max(0.);
        let bears = s.loaded[usize::from(s.side < 0.)] > 0.;
        if s.stand.down || s.steps.walks() || bears || self.feels.gas > 0. {
            return 0.;
        }
        stays * s.side * (1. - s.side * (self.tips() - s.level) / r.tips).clamp(0., 1.)
    }

    /// From the foot peg to the ground, with no second decision in the artist's rig.
    pub fn feet(&self) -> [f64; 2] {
        self.stance
            .as_ref()
            .filter(|_| !self.fallen)
            .map_or([0.; 2], |s| s.feet.map(|f| f.out))
    }

    /// Where the ball of that boot comes down next, if the ground is within reach there.
    pub(super) fn foothold(&self, r: &Rider, side: f64, ground: &impl Road) -> Option<Vec3> {
        let stance = self.stance.as_deref()?;
        let how = &r.ways.feet;
        let [mut x, mut z] = stance.place(r, side);
        if stance.steps.walks() {
            // Close beside the machine, which leaves the leg more of its reach along it. One
            // that has to catch a fall goes farther out, and below the hip.
            let falls = (side * (self.tips() - stance.level) / r.tips - 1.).clamp(0., 1.);
            x = x.min(r.foot[0] - how.narrow * r.boot * (1. - falls));
            let ([_, _, along], _) = self.hips();
            let ahead = if stance.steps.heaves() {
                -how.heaves[0]
            } else {
                how.backs[0]
            };
            z = crate::fleet::MOTORCYCLE_SEAT[2] + along + BALL_AHEAD + ahead * (1. - falls);
        } else {
            // In a slow bend the leg goes out ahead of the peg, and the boot skims along. One
            // that has to catch a fall comes down closer to the hip, which may have gone back.
            let speed = dot(self.velocity, self.forward()).max(0.);
            let falls = side * (self.tips() - stance.level) / r.tips;
            let ([_, _, along], _) = self.hips();
            z += how.skims * (speed / r.stands).min(1.) * (1. - falls.clamp(0., 1.)) + along;
            // At a stop it goes closer if it leans further than they mean to, so that the leg
            // still reaches it from there. One that is about to go over needs the longer arm.
            let near = ease(2. * (1. - speed / r.stands));
            let further = (side * (self.lean()[0] - stance.rest)).clamp(0., how.props);
            x -= near * stance.clear * further * (1. - further / how.props);
        }
        let left = unit_or(cross(Y, self.forward()), X);
        let ahead = cross(left, Y);
        let mut at = add(self.position, add(scale(left, side * x), scale(ahead, z)));
        let bed = ground.height(at[0], at[2]);
        if bed < at[1] + r.foot[1] - r.reach {
            return None;
        }
        at[1] = bed;
        Some(at)
    }

    /// How far the heel has to rise before hip, knee, ankle and the
    /// contact under the ball can all be in the same place.
    pub(super) fn land(&self, side: f64, at: Vec3, rise: f64, ground: &impl Road) -> Landing {
        let stance = self.stance.as_deref().expect("somebody rides");
        let left = unit_or(cross(Y, self.forward()), X);
        let size = stance.person.scale();
        let [shift, up, along] = self.hips().0;
        let offset = [
            shift + side * HIP[0] * size,
            (HIP[1] - PELVIS[1]) * size + up,
            along,
        ];
        let hip = add(
            self.position,
            rotate(self.orientation, add(crate::fleet::MOTORCYCLE_SEAT, offset)),
        );
        let bed = ground.sample(at[0], at[2]);
        let up = normal(bed);
        let mut land = Landing {
            at: [at[0], bed.height + rise, at[2]],
            up,
            way: unit_or(cross(left, up), Z),
            bed,
            hip,
            leg: stance.person.leg(),
            pitch: 0.,
            spare: 0.,
        };
        land.lean();
        land
    }

    /// Where a boot is that does not walk the machine: at its foothold, or on its way there.
    fn landing(&self, r: &Rider, side: f64, ground: &impl Road) -> Option<Landing> {
        let at = self.foothold(r, side, ground)?;
        Some(self.land(side, at, 0., ground))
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
        let input = Controls {
            throttle: if backs { -1. } else { 0. },
            ..Controls::default()
        };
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
        self.walks(&r, input, ground, dt);
        if let Some(stance) = self.stance.as_deref_mut() {
            stance.move_feet(&r, [0.; 2], speed, [0.; 2], dt);
        }
        if backs {
            // It leans to the boot that bears.
            let bore = SIDES.map(|side| if side * lean > 0. { r.leg } else { 0. });
            self.step_on(&r, bore, 0., ground, dt);
        }
        for (foot, side) in SIDES.into_iter().enumerate() {
            let land = if self.feet()[foot] == 0. {
                None
            } else if backs {
                self.stride_at(&r, foot, ground).map(|(land, _)| land)
            } else {
                self.landing(&r, side, ground)
            };
            match land {
                Some(land) => self.aim_boot(foot, &land),
                None => self.feels.soles[foot] = None,
            }
        }
    }

    /// Bring an observer's copy to where the host has it. A planted sole
    /// stays behind on the bed, unless the whole machine has been moved.
    pub fn follow_to(&mut self, offset: Vec3) {
        self.translate(offset);
        if let (Some(s), Some(r)) = (self.stance.as_deref_mut(), &self.build.rider)
            && norm(offset) < r.ways.feet.backs[1]
        {
            s.steps.translate(scale(offset, -1.));
        }
    }

    fn aim_boot(&mut self, foot: usize, land: &Landing) {
        let pose = &mut self.stance.as_mut().expect("the rider is mounted").feet[foot];
        pose.normal = inverse(self.orientation, land.up);
        pose.forward = inverse(self.orientation, land.way);
        pose.pitch = land.pitch;
        self.feels.soles[foot] = Some(inverse(self.orientation, sub(land.at, self.position)));
    }

    /// Set the boots, and let their legs push. Down and along the ground they give what the
    /// machine needs to stay up or to get on, as far as legs are strong and the soles hold.
    pub(in crate::rigid) fn stands_by<const W: usize>(
        &mut self,
        r: &Rider,
        m: &mut Motion<W>,
        gas: f64,
        ground: &mut impl Road,
        dt: f64,
    ) {
        let speed = self.velocity[0].hypot(self.velocity[2]);
        let [lean, falling] = self.lean();
        // What the boots bore in the last step tells which of them may come up now.
        let Some(stance) = self.stance.as_deref_mut() else {
            return;
        };
        let bore = std::mem::take(&mut stance.loaded);
        if self.fallen || self.feels.down > 0. || lean.abs() > r.falls {
            return;
        }
        let level = stance.level;
        let swings = stance.swings;
        // The lean that neither the slope nor the bend holds up.
        let tips = self.tips() - level;
        let moves = 1. - ease(2. * (1. - speed / r.stands));
        let Some(stance) = self.stance.as_deref_mut() else {
            return;
        };
        // Whoever goes over to one side pushes off the other boot, until one of them bears or it
        // leans there by itself.
        let plans = if stance.stand.down {
            1.
        } else if bore == [0.; 2] {
            moves.max(1. - (stance.side * tips / r.tips).clamp(0., 1.))
        } else {
            moves
        };
        let feels = [plans * swings, 0.].map(|plan| tips + r.ways.feet.feels * (falling - plan));
        stance.move_feet(r, bore, speed, feels, dt);
        if stance.travel == [0.; 2] {
            self.feels.soles = [None; 2];
            return;
        }
        let walks = stance.steps.walks();
        let fitted = stance.fitted.clone();
        if walks {
            self.step_on(r, bore, tips, ground, dt);
        }
        let soles = fitted.as_deref().unwrap_or(&boot::STOCK);
        let how = &r.ways.feet;
        let g = self.gravity;
        let falls = self.topples(g);
        // Which way it has to be pushed: against the weight that nothing holds, back to the
        // lean that they want, and against a fall. On the move the bars do most of that, and a
        // leg only what goes beyond.
        let beyond = lean - self.feels.wanted;
        let stiff = r.holds * falls.weight;
        let slows = 2. * (stiff * self.mass() * falls.high * falls.slow).sqrt();
        let skids = self.stance.as_deref().map_or(0., |s| s.skids(r, speed));
        let keeps =
            ease((how.until * r.dabs - speed) / ((how.until - 1.) * r.dabs).max(0.1)).max(skids);
        let stands = falls.weight * tips.sin() + stiff * beyond + slows * falling;
        // That is only for what tips over. To go to another lean is up to the bars, and what is
        // left to the one they asked for is no fall: a leg that pushed against that kept the
        // bike from turning at all.
        let ahead = (-beyond * tips.signum()).max(0.);
        let tipped = tips - tips.clamp(-ahead, ahead);
        let over = tipped - tipped.clamp(-r.tips, r.tips);
        let plan = if swings * falling > 0. { swings } else { 0. };
        let catches =
            falls.weight * tipped.sin() + how.eases * (stiff * over + slows * (falling - plan));
        let catches = if over * catches > 0. { catches } else { 0. };
        let couple = keeps * (stands + (catches - stands) * moves);
        // The bearing line is under the tyres, not below the leaning
        // rider. A foot on the inside of a lean has the longer arm.
        let arm = r.foot[0] + (couple.signum() * lean.sin() * falls.high).max(0.);
        let supported = self.build.body.mass * g;
        let leg = (r.leg + (how.dabs - r.leg) * moves).min(supported);
        let difference = (couple / arm).clamp(-leg, leg);
        let steps = self
            .stance
            .as_deref()
            .map_or_else(Steps::default, |s| s.steps);
        let (way, heaves) = (gas.signum(), steps.heaves());
        let ahead = dot(self.velocity, self.forward()) * way;
        let pace = if heaves { r.pace } else { r.backs };
        let effort = if walks {
            // A leg pushes nearly as hard until it goes as fast as they walk.
            (gas.abs() / r.effort).min(1.)
                * (3. * (1. - ahead / pace)).clamp(0., 1.)
                * steps.builds(how)
        } else {
            0.
        };
        // To heave they get off the saddle and pull at the bars, so both boots bear them and
        // some of the machine.
        let own = self.carries(r) * g;
        let lifted = if heaves {
            // Not so hard that they lift it off the ground.
            own + how.hauls.min(r.lift * (self.mass() * g - own)) * effort
        } else if walks {
            // Backwards they stay in the saddle, and stand on their boots with a part of it.
            how.bears * own
        } else {
            0.
        };
        let lifted = lifted.min(r.lift * supported) * self.feels.walks;
        let pushes = effort * if heaves { 2. * r.paddles } else { r.paddles };
        let mut both = lifted.max(difference.abs());
        let mut one = [0.; 2];
        if walks && !heaves && steps.stand() != [true; 2] {
            // On one boot it goes over to the other side, where the next one comes down.
            for (one, side) in one.iter_mut().zip(SIDES) {
                let over = side * (tips + how.feels * falling) / r.tips;
                *one = lifted * (1. + over).clamp(0., 1.);
            }
            both = difference.abs();
        }
        for (foot, side) in SIDES.into_iter().enumerate() {
            let out = self.feet()[foot];
            let still = speed < how.stays && out > 0.99 && bore[foot] > 0.;
            let landing = if out == 0. {
                let s = self.stance.as_deref_mut().expect("somebody rides");
                s.steps.raise(foot);
                None
            } else if walks {
                self.stride_at(r, foot, ground)
            } else {
                self.foothold(r, side, ground).map(|at| {
                    let s = self.stance.as_deref_mut().expect("somebody rides");
                    let far = still.then_some(0.5 * r.boot + how.gives);
                    let share = dt / how.reaches[1];
                    let at = s.steps.keep(foot, self.position, at, far, share);
                    (self.land(side, at, 0., ground), true)
                })
            };
            let Some((mut land, bears)) = landing else {
                // On its peg, or the ground is out of reach and the boot has nowhere to stay.
                self.feels.soles[foot] = None;
                continue;
            };
            // The target is useful to the artist even where the boot
            // hangs over a drop. Load starts in the last two lug heights
            // of travel, and only where a straight leg actually reaches.
            self.aim_boot(foot, &land);
            let ready = ready(out) * land.bears();
            // Between them the boots bear the lift and turn it upright. One alone does the latter.
            let load = (0.5 * (both + side * difference)).max(one[foot]);
            let load = load.clamp(0., leg) * ready;
            if !bears || load <= 0. {
                continue;
            }
            // The leg that pushes does it along the machine, as far as the sole holds.
            let share = load / lifted.max(load);
            let force = add(scale(Y, load), scale(land.way, way * pushes * share));
            let bears = dot(force, land.up).max(0.);
            let arm = sub(land.at, self.position);
            let v = add(
                self.velocity,
                cross(scale(Y, self.angular_velocity[1]), arm),
            );
            let velocity = sub(v, scale(land.up, dot(v, land.up)));
            let slip = if walks {
                // The leg goes along with the machine over a boot that stands. Beyond what an
                // ankle gives to the side the boot comes along.
                let left = cross(land.up, land.way);
                let aside = dot(velocity, left);
                let slip = scale(left, aside - aside.clamp(-how.ankle, how.ankle));
                let s = self.stance.as_deref_mut().expect("somebody rides");
                s.steps.drag(foot, scale(slip, dt));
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
            let stance = self.stance.as_mut().expect("matching rider");
            stance.loaded[foot] = load * carried;
            stance.sunk[foot] += (sink - stance.sunk[foot]) * (dt / how.feels).min(1.);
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
