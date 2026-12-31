//! Beside a motorcycle. Whoever picks one up walks round to the saddle, squats with a
//! straight back to the lower grip and the rail behind the saddle, drives up with the legs
//! and walks in under it. The hands pull on the bike and the boots give the ground what the
//! hands got. The same grip pushes it along and lets it down onto its stand.
use crate::{Intent, Person, Touch, person::STAND, pose::shoulders};
use glam::{DQuat, DVec3};
use oxel_ground::{Location, Vehicle, VehicleControls};
use oxel_systems::{params, params::unit};
use std::f64::consts::FRAC_PI_2;

params! {
    /// How somebody walks beside a motorcycle, picks it up and pushes it.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Leads {
        /// They go to it from this far away.
        pub from: f64 = 3.6, "goes to it from" [0.5..=8., "m", 0.1];
        /// Room that they leave between themselves and what of it is nearest.
        pub room: f64 = 0.08, "stands clear of it by" [0.0..=0.4, unit::CENTIMETRE, 0.01];
        /// How much further back the hips are in the deepest squat, with the knees ahead.
        pub sits: f64 = 0.14, "sits back in a squat by" [0.0..=0.4, unit::CENTIMETRE, 0.01];
        /// How far behind the middle of its grips they walk when they push it ahead. They are
        /// turned to the way then, and the arm at the handrail would not reach.
        pub behind: f64 = 0.04, "walks behind the middle by" [0.0..=0.3, unit::CENTIMETRE, 0.01];
        /// How wide they walk around it.
        pub clears: f64 = 0.4, "walks around it at" [0.2..=1., unit::CENTIMETRE, 0.05];
        /// Nobody squats to it with more water than this over them.
        pub wades: f64 = 0.7, "picks it up in water up to" [0.2..=1.4, unit::CENTIMETRE, 0.05];
        /// Of one that rolls no faster.
        pub catches: f64 = 3., "holds on up to" [0.5..=8., unit::KMH, 0.1];
        /// Down into the squat, with the hands on the grips and the bar turned to its stop.
        pub grasps: f64 = 0.8, "takes hold in" [0.05..=2., "s", 0.05];
        /// Who gets no nearer to it goes round the other way after this long, and who gets it
        /// no higher sets their feet again.
        pub patience: f64 = 1.4, "tries it differently after" [0.2..=10., "s", 0.1];
        /// How often they do.
        pub tries: f64 = 3., "tries" [1.0..=10., "", 1.];
        /// How eagerly they go to their place beside it.
        pub goes: f64 = 4., "goes to it" [0.5..=12., "1/s", 0.1];
        /// No faster than this with their hands on it.
        pub steps: f64 = 1.55, "walks beside it at" [0.3..=3., unit::KMH, 0.05];
        /// Hips over the soles in the deepest squat, for a person of ordinary height.
        pub squats: f64 = 0.5, "squats to" [0.45..=0.8, unit::CENTIMETRE, 0.01];
        /// Hands over the soles with straight knees and hanging arms.
        pub hangs: f64 = 0.8, "straight legs from hands at" [0.4..=1.1, unit::CENTIMETRE, 0.01];
        /// Beyond this lean it lies.
        pub lies: f64 = 0.6, "lies from a lean of" [0.1..=1.4, unit::DEGREE, 0.05];
        /// How fast it comes up at first.
        pub heaves: f64 = 0.24, "comes up at first by" [0.1..=2., "rad/s", 0.02];
        /// And past the middle, where it gets lighter.
        pub follows: f64 = 0.62, "comes up by" [0.1..=3., "rad/s", 0.05];
        /// Time until legs and back pull with all that they have.
        pub strains: f64 = 0.5, "strains within" [0.05..=2., "s", 0.05];
        /// It stands once it leans less than this from where they want it.
        pub steadies: f64 = 0.1, "holds it steady within" [0.02..=0.4, unit::DEGREE, 0.01];
        /// Share of the steering that they use.
        pub steers: f64 = 0.85, "steers" [0.1..=1., unit::PERCENT, 0.05];
        /// How far they tilt it towards themselves to push it.
        pub tilts: f64 = 0.025, "tilts it towards them" [0.0..=0.3, unit::DEGREE, 0.005];
        /// Who parks it where no stand holds it takes it back after this long.
        pub gives_up: f64 = 6., "parks it for at most" [1.0..=20., "s", 0.5];
        /// Time in which they hand its weight over to the stand once the shoe bears.
        pub eases: f64 = 0.7, "hands it to the stand in" [0.05..=3., "s", 0.05];
        /// They let go when it has not moved for so long.
        pub watches: f64 = 0.7, "watches the stand for" [0.0..=3., "s", 0.1];
        /// Further over than this no stand holds it for long.
        pub leans: f64 = 0.52, "takes it back from a lean of" [0.2..=1., unit::DEGREE, 0.01];
        /// How far they tilt it while the stand comes out.
        pub waits: f64 = 0.1, "tilts it for the stand" [0.0..=0.3, unit::DEGREE, 0.005];
        /// How fast they let it down, as the lean ahead of the present one.
        pub lowers: f64 = 0.12, "lets it down" [0.01..=0.5, unit::DEGREE, 0.01];
        /// How eagerly they bring it to the lean that they want.
        pub rights: f64 = 3.5, "rights it" [0.5..=12., "1/s", 0.1];
        /// How well they damp that.
        pub damps: f64 = 5., "steadies it" [0.5..=20., "1/s", 0.5];
        /// Over this last part of their reach they pull less and less.
        pub gives: f64 = 0.03, "gives near the end of the reach" [0.01..=0.5, unit::CENTIMETRE, 0.01];
        /// What they lift, in their own weights.
        pub lifts: f64 = 1.9, "lifts" [0.2..=3., "× weight", 0.1];
        /// They push it sideways no harder than tyres hold that keep this share of what they
        /// bear.
        pub trusts: f64 = 0.45, "trusts the tyres with" [0.1..=1.2, unit::PERCENT, 0.05];
        /// How fast they push it.
        pub pushes: f64 = 1.25, "pushes it at" [0.3..=3., unit::KMH, 0.05];
        /// How eagerly they bring it to that speed.
        pub eager: f64 = 2.5, "gets it going" [0.2..=10., "1/s", 0.1];
        /// How far the hips may fall behind their place beside it before the arms are
        /// straight.
        pub lag: f64 = 0.48, "may fall behind by" [0.1..=1., unit::CENTIMETRE, 0.02];
        /// The hardest they push and pull along the ground.
        pub force: f64 = 600., "pushes with" [100.0..=1500., "N", 10.];
    }
}

/// What somebody beside a motorcycle is at.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Stage {
    #[default]
    Away,
    /// Round to their place beside it.
    Walks,
    /// Down to the grips.
    Takes,
    /// Up with it, then steady or along.
    Holds,
    /// Down onto its stand.
    Parks,
    /// Down onto the ground, where no stand holds.
    Lowers,
}

/// The walker owns this grip. Letting go never deploys a hidden support.
#[derive(Clone, Copy, Debug, Default)]
pub struct Hold {
    /// 1 on its left and -1 on its right.
    side: f64,
    stage: Stage,
    /// For how long they have been at it, s.
    since: f64,
    /// Round which end of it they go: 1 the front, -1 the rear.
    round: f64,
    /// The best so far of what they are at: m of way that are left, or rad of lean.
    best: Option<f64>,
    waits: f64,
    tries: f64,
    /// It lay there, so it goes onto its stand by itself once it is up.
    lifted: bool,
    /// It stands on its bars. They push it over onto its side first.
    flipped: bool,
    /// The stand did not hold where it is now.
    unheld: bool,
    /// They have tried in vain to pick it up here.
    beaten: bool,
    /// For how long it has been steady, s.
    calm: f64,
    /// Share of its weight that they have handed over to the stand.
    eased: f64,
    /// Why they let go, and for how long that is still to be read, s.
    says: Option<(Why, f64)>,
}

/// It is upside down when its own up points down by this much.
const FLIPPED: f64 = -0.35;
/// The tubes under the engine, in the frame, m.
const CRADLE: [DVec3; 2] = [DVec3::new(0., -0.5, 0.3), DVec3::new(0., -0.5, -0.3)];

/// Why it did not work.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Blocked,
    TooMuch,
    TooDeep,
    LiftIt,
    NoStand,
}
impl Why {
    pub fn line(self) -> &'static str {
        match self {
            Self::Blocked => "Nobody gets to the saddle here. R brings it out.",
            Self::TooMuch => "It will not come up here. R brings it out.",
            Self::TooDeep => "Too deep to pick it up. R brings it ashore.",
            Self::LiftIt => "It lies on its side. Step up to it and press F.",
            Self::NoStand => "The stand does not hold here. E gets on, F lays it down.",
        }
    }
}

/// A bike on its stand that has leaned over by more than this still sinks in, rad.
const SINKS: f64 = 0.004;
/// How long a line stays, s.
const READS: f64 = 5.;
/// Whoever swims over it is so much farther from it, m.
const DEEP: f64 = 6.;
/// Nobody can take hold of a grip with less than this under it, m.
const LOWEST: f64 = 0.12;
/// How far a straight back bows in the deepest squat, rad.
const SQUAT_BOW: f64 = 1.1;

fn smooth(t: f64) -> f64 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// The bike as it lies or stands there, seen from above. All from its middle.
struct Lies {
    ahead: DVec3,
    /// Towards the side on which they stand.
    out: DVec3,
    lean: f64,
    fall: f64,
    grips: [DVec3; 2],
    /// How far its frame comes out to that side, and the velocity of that edge.
    edge: f64,
    drift: DVec3,
    /// Least and greatest extent to that side and ahead.
    spans: [[f64; 2]; 2],
}
impl Lies {
    fn new(bike: &Vehicle, side: f64, flipped: bool) -> Self {
        let [lean, fall] = bike.lean();
        let (s, c) = bike.yaw().sin_cos();
        let ahead = DVec3::new(s, 0., c);
        let out = DVec3::new(c, 0., -s) * side;
        let turn = DQuat::from_array(bike.orientation);
        let [low, high] = bike.build.body.shell[0].map(DVec3::from);
        let corners = [low.y, high.y].map(|y| turn * DVec3::new(high.x * side, y, 0.));
        let corner = if corners[0].dot(out) > corners[1].dot(out) {
            corners[0]
        } else {
            corners[1]
        };
        let spin = DVec3::from(bike.angular_velocity);
        let drift = DVec3::from(bike.velocity) + spin.cross(corner);
        let mut spans = [[f64::MAX, f64::MIN]; 2];
        let mut cover = |at: DVec3, wide: [f64; 2]| {
            for ((span, way), wide) in spans.iter_mut().zip([out, ahead]).zip(wide) {
                let v = at.dot(way);
                *span = [span[0].min(v - wide), span[1].max(v + wide)];
            }
        };
        for &p in &bike.build.body.points {
            cover(turn * DVec3::from(p), [0.; 2]);
        }
        let from = DVec3::from(bike.position);
        for w in &bike.wheels {
            let axle = DQuat::from_array(w.orientation) * DVec3::X;
            let wide = [out, ahead].map(|way| {
                let along = axle.dot(way).abs().min(1.);
                w.mount.tyre.radius * (1. - along * along).sqrt() + 0.5 * w.width * along
            });
            cover(DVec3::from(w.position) - from, wide);
        }
        Self {
            ahead,
            out,
            lean,
            fall,
            grips: if flipped {
                let [front, rear] = CRADLE.map(|p| turn * p);
                if side > 0. {
                    [front, rear]
                } else {
                    [rear, front]
                }
            } else {
                bike.handholds(side).map(DVec3::from)
            },
            edge: corner.dot(out),
            drift: drift - DVec3::Y * drift.y,
            spans,
        }
    }
    /// Where the hips belong: `deep` in a squat, from 0 to 1.
    fn place(&self, how: &Leads, deep: f64, pushes: f64) -> DVec3 {
        let off = self.edge + crate::solid::GIRTH + how.room + how.sits * deep;
        let along = 0.5 * (self.grips[0] + self.grips[1]).dot(self.ahead);
        self.out * off + self.ahead * (along - how.behind * pushes)
    }
    /// Across a slope one grip is lower than the other. How far along it both arms reach
    /// equally far, for shoulders that are at `ends` in the squat, and what they lack there, m.
    fn even(&self, ends: [DVec3; 2], scale: f64) -> (f64, f64) {
        let far = |s: f64| {
            let gap = |i: usize| ends[i] + self.ahead * s - self.grips[i];
            gap(0).length().max(gap(1).length())
        };
        let (mut a, mut b) = (-0.3, 0.3);
        for _ in 0..16 {
            let (u, v) = (a + (b - a) / 3., b - (b - a) / 3.);
            if far(u) < far(v) { b = v } else { a = u }
        }
        let s = 0.5 * (a + b);
        (s, (far(s) - crate::pose::ARM[0] * scale).max(0.))
    }
    /// The next point on the way to `goal` round the bike, and how far it is in all. `round`
    /// is the end to go by, or 0 for whichever is nearer.
    fn way(&self, from: DVec3, goal: DVec3, round: f64, wide: f64) -> (DVec3, f64, f64) {
        let flat = |v: DVec3| [v.dot(self.out), v.dot(self.ahead)];
        let [[left, _], ends] = self.spans;
        let ([gx, gz], [x, z]) = (flat(goal), flat(from));
        let near = gx - 0.1;
        let block = [
            [left - 0.6 * wide, near],
            [ends[0] - 0.6 * wide, ends[1] + 0.6 * wide],
        ];
        // Whether the line between two places crosses the bike.
        let crosses = |a: [f64; 2], b: [f64; 2]| {
            let (mut t0, mut t1) = (0_f64, 1_f64);
            for k in 0..2 {
                let d = b[k] - a[k];
                let [lo, hi] = block[k];
                if d.abs() < 1e-9 {
                    if a[k] <= lo || a[k] >= hi {
                        return false;
                    }
                    continue;
                }
                let (u, v) = ((lo - a[k]) / d, (hi - a[k]) / d);
                (t0, t1) = (t0.max(u.min(v)), t1.min(u.max(v)));
            }
            t1 - t0 > 1e-6
        };
        let far = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
        let at = |[x, z]: [f64; 2]| self.out * x + self.ahead * z;
        let (from, goal) = ([x, z], [gx, gz]);
        if !crosses(from, goal) {
            return (at(goal), far(from, goal), round);
        }
        if [x, z]
            .iter()
            .zip(&block)
            .all(|(v, [lo, hi])| lo < v && v < hi)
        {
            // They stand over it. Off it first, by the nearest edge.
            let [[a, b], [c, d]] = block;
            let edges = [[a - 0.05, z], [b + 0.05, z], [x, c - 0.05], [x, d + 0.05]];
            let long = |p: [f64; 2]| far(from, p) + 0.5 * far(p, goal);
            let edge = edges
                .into_iter()
                .min_by(|p, q| long(*p).total_cmp(&long(*q)));
            let edge = edge.expect("it has four edges");
            return (at(edge), far(from, edge) + far(edge, goal), round);
        }
        let by = |end: f64| {
            let z = if end > 0. {
                ends[1] + wide
            } else {
                ends[0] - wide
            };
            let last = [gx + 0.3, z];
            let first = [left - wide, z];
            if crosses(from, last) {
                let all = far(from, first) + far(first, last) + far(last, goal);
                (at(first), all, end)
            } else {
                (at(last), far(from, last) + far(last, goal), end)
            }
        };
        if round != 0. {
            return by(round);
        }
        let (a, b) = (by(1.), by(-1.));
        if a.1 < b.1 { a } else { b }
    }
}

/// The least bow of a straight back that brings both hands to the grips, rad, and what is
/// left of the arms then, m. Grips are from the hips.
fn bows(grips: [DVec3; 2], yaw: f64, scale: f64) -> (f64, f64) {
    let far = |bow: f64| {
        let ends = shoulders(yaw, bow, scale).map(DVec3::from);
        ends[0].distance(grips[0]).max(ends[1].distance(grips[1]))
    };
    let [easy, whole] = crate::pose::ARM.map(|v| v * scale);
    let (mut bow, mut least) = (LEAST_BOW, far(LEAST_BOW));
    let mut k = 0;
    while least > easy && k < 60 {
        k += 1;
        let next = LEAST_BOW + 0.02 * f64::from(k);
        let there = far(next);
        if there < least {
            (bow, least) = (next, there);
        }
    }
    (bow, whole - least)
}
const LEAST_BOW: f64 = 0.06;

impl Hold {
    pub fn active(&self) -> bool {
        self.stage != Stage::Away
    }

    /// Why it did not work, for a few seconds.
    pub fn says(&self) -> Option<Why> {
        self.says.filter(|(_, left)| *left > 0.).map(|(why, _)| why)
    }

    /// Whether it lies where nobody can pick it up: under this much water, or where they have
    /// tried in vain.
    pub fn lost(&self, bike: &Vehicle, water: f64) -> bool {
        bike.needs_lift() && (self.beaten || water > Leads::default().wades)
    }

    /// Somebody wants it upright without picking it up.
    pub fn refuse(&mut self) {
        self.says = Some((Why::LiftIt, READS));
    }

    /// Nobody is there to hold it for this long.
    pub fn rest(&mut self, bike: &mut Vehicle, dt: f64) {
        self.leave(bike, None);
        self.read(dt);
    }

    /// Somebody rides it, so nothing of this is left but the line that they still read.
    pub fn ridden(&mut self, dt: f64) {
        *self = Self {
            says: self.says,
            ..Self::default()
        };
        self.read(dt);
    }

    fn read(&mut self, dt: f64) {
        if let Some((_, left)) = &mut self.says {
            *left -= dt;
        }
    }

    fn turn_to(&mut self, stage: Stage) {
        *self = Self {
            stage,
            since: 0.,
            best: None,
            waits: 0.,
            calm: 0.,
            eased: 0.,
            ..*self
        };
    }

    /// Let go of it, with a line for the player if they did not ask for that.
    fn leave(&mut self, bike: &mut Vehicle, why: Option<Why>) {
        if self.stage != Stage::Away {
            bike.lead_bars(None);
            if self.stage != Stage::Parks || why.is_some() {
                bike.side_stand(false);
            }
        }
        *self = Self {
            says: why.map(|why| (why, READS)).or(self.says),
            beaten: self.beaten,
            ..Self::default()
        };
    }

    /// Whether they have come no further with `now` for as long as their patience lasts.
    fn stuck(&mut self, now: f64, step: f64, how: &Leads, dt: f64) -> bool {
        if self.best.is_none_or(|best| now < best - step) {
            (self.best, self.waits) = (Some(now), 0.);
        } else {
            self.waits += dt;
        }
        self.waits > how.patience
    }

    /// Lean over to their side at which they want it now, rad.
    fn wants(&self, bike: &Vehicle, lies: &Lies, how: &Leads) -> f64 {
        match self.stage {
            Stage::Parks if bike.stand_shoe().is_none() => how.waits,
            // On until the stand bears. How far that is depends on the ground below it.
            Stage::Parks => lies.lean + how.lowers,
            Stage::Lowers => lies.lean + self.side * 3. * how.lowers,
            _ => self.side * how.tilts,
        }
    }

    /// One tick before the bike and the walker step. The walker goes to it, takes hold and
    /// works with both feet on the ground. `take` is the key, `input` what the player wants
    /// of a bike that they hold. Places are from `here`, forces in N.
    pub fn guide(
        &mut self,
        who: &mut Person,
        bike: &mut Vehicle,
        here: Location,
        input: VehicleControls,
        take: bool,
        dt: f64,
    ) {
        let Some(rider) = bike.build.rider else {
            return;
        };
        let how = who.leads;
        self.since += dt;
        self.read(dt);
        // The hips from the middle of the bike.
        let hips = DVec3::from(who.hips().relative_to(here));
        let busy = who.shovel.is_some() || who.hands.iter().any(Option::is_some);
        let away = hips.x.hypot(hips.z);
        if who.lies() || who.swims() || busy || bike.speed() > how.catches || away > 2. * how.from {
            self.leave(bike, None);
            if take && bike.needs_lift() && who.swims() && away < how.from + DEEP {
                self.says = Some((Why::TooDeep, READS));
            }
        } else if take && who.wet.depth > how.wades && bike.needs_lift() {
            self.leave(bike, Some(Why::TooDeep));
        } else if take {
            self.press(bike, hips, away, &how);
        }
        if self.stage == Stage::Away {
            return;
        }
        if self.flipped && bike.up()[1] > FLIPPED + 0.1 {
            // Over the edge it goes by itself. They stand back until it lies.
            self.calm = if bike.lean()[1].abs() < 0.3 && bike.chassis_grounded {
                self.calm + dt
            } else {
                0.
            };
            if self.calm > 0.3 {
                (self.flipped, self.side) = (false, bike.lean()[0].signum());
                self.turn_to(Stage::Walks);
            }
            return;
        }
        let lies = Lies::new(bike, self.side, self.flipped);
        let scale = who.stature.scale();
        let pushes = if self.stage != Stage::Holds || self.lifted || bike.fallen || input.brake {
            0.
        } else {
            input.throttle.clamp(-1., 1.)
        };
        // Hands low down call for a squat. The knees straighten as the grips come up.
        let grips = lies.grips.map(|g| g - hips);
        let floor = 0.5
            * who
                .soles()
                .map(|s| s.at.relative_to(who.hips())[1])
                .iter()
                .sum::<f64>();
        let hands = 0.5 * (grips[0].y + grips[1].y) - floor;
        let low = ((how.hangs * scale - hands) / (how.hangs * scale - LOWEST)).clamp(0., 1.);
        let face = lies.out.x.atan2(lies.out.z) + std::f64::consts::PI;
        let mut goal = lies.place(&how, low, pushes.max(0.));
        let sits = hips.y + floor + (STAND - (STAND - how.squats) * low) * scale;
        let squat = shoulders(face, SQUAT_BOW, scale)
            .map(|v| DVec3::from(v) + DVec3::new(goal.x, sits, goal.z));
        let (shift, lacks) = lies.even(squat, scale);
        goal += (lies.ahead * shift + lies.out * lacks.min(0.12)) * low;
        // Where the arms fall short they go down further.
        let low = (low + 3. * lacks * low).min(1.);
        if self.stage == Stage::Walks {
            self.walk(who, bike, &lies, [hips, goal], face, dt);
            return;
        }
        let goes = if self.stage == Stage::Takes {
            smooth(self.since / (0.7 * how.grasps))
        } else {
            1.
        };
        let deep = low * goes;
        let (bow, slack) = bows(grips, who.yaw(), scale);
        who.heave = Some([(STAND - how.squats) * deep, bow * goes]);
        // In the squat both boots stay where they are. Then they walk in under it.
        let mut gap = goal - hips;
        gap.y = 0.;
        let steps = 1. - smooth((deep - 0.45) / 0.3) * f64::from(u8::from(gap.length() < 0.3));
        let walking = ((how.goes * gap + lies.drift) * steps).clamp_length_max(how.steps);
        who.intent = Intent {
            go: [walking.x, walking.z].map(|v| v / who.build.walk),
            // Square to the bike to lift it. To push, they turn halfway
            // into the way they go: nobody keeps up with a sidestep.
            face: Some(face + self.side * 0.5 * FRAC_PI_2 * pushes.max(0.)),
            gaze: -0.4 * deep,
            ..Default::default()
        };
        if self.stage == Stage::Takes && self.since < 0.3 * how.grasps {
            return;
        }
        let ends = shoulders(who.yaw(), bow, scale).map(DVec3::from);
        who.hands = std::array::from_fn(|i| Some(self.touch(&lies, grips[i], ends[i], i)));
        // The lower grip comes to them when the bar is at its stop. Up there it points ahead.
        // The stand wants it straight.
        let lays = f64::from(u8::from(self.stage != Stage::Parks));
        let turned = smooth((lies.lean.abs() - 0.3) / 0.3) * self.side * lays;
        let steer = (input.steer * how.steers).clamp(-1., 1.) * (1. - turned.abs());
        bike.lead_bars(Some((turned + steer, pushes == 0.)));
        if self.stage == Stage::Takes {
            if slack < 0. && self.stuck(-slack, 0.02, &how, dt) {
                self.again(bike, how.tries, Why::Blocked);
            } else if slack >= 0. && self.since >= how.grasps && who.grounded() {
                self.turn_to(Stage::Holds);
            }
            return;
        }
        if slack < -0.35 * scale {
            // It got away from them.
            self.leave(bike, None);
            return;
        }
        let strong = [rider.leg, rider.paddles];
        self.work(who, bike, &lies, strong, [hips, gap], [slack, pushes], dt);
    }
}

impl Hold {
    /// The key was pressed.
    fn press(&mut self, bike: &mut Vehicle, hips: DVec3, away: f64, how: &Leads) {
        let lean = bike.lean()[0];
        let lies = bike.needs_lift() || lean.abs() > how.lies;
        let flipped = bike.up()[1] < FLIPPED;
        match self.stage {
            Stage::Away if away > how.from => {}
            Stage::Away => {
                let left = DVec3::new(bike.yaw().cos(), 0., -bike.yaw().sin());
                *self = Self {
                    stage: Stage::Walks,
                    side: if lies && !flipped {
                        lean
                    } else {
                        hips.dot(left)
                    }
                    .signum(),
                    lifted: lies,
                    flipped,
                    ..Self::default()
                };
            }
            Stage::Holds if !lies && bike.speed() < 0.8 => {
                self.turn_to(if self.unheld {
                    Stage::Lowers
                } else {
                    Stage::Parks
                });
                self.lifted = false;
            }
            Stage::Parks => self.turn_to(Stage::Holds),
            _ => self.leave(bike, None),
        }
    }

    /// Set the feet anew and try once more, or give it up.
    fn again(&mut self, bike: &mut Vehicle, tries: f64, why: Why) {
        if self.tries + 1. >= tries {
            self.beaten = true;
            self.leave(bike, Some(why));
            return;
        }
        bike.lead_bars(None);
        self.turn_to(Stage::Walks);
        self.tries += 1.;
    }

    fn walk(
        &mut self,
        who: &mut Person,
        bike: &mut Vehicle,
        lies: &Lies,
        [hips, goal]: [DVec3; 2],
        face: f64,
        dt: f64,
    ) {
        let how = who.leads;
        let (next, left, round) = lies.way(hips, goal, self.round, how.clears);
        self.round = round;
        let mut gap = next - hips;
        gap.y = 0.;
        let near = left < 0.6;
        let most = if near { how.steps } else { who.build.walk };
        let walking = (how.goes * gap).clamp_length_max(most);
        who.intent = Intent {
            go: [walking.x, walking.z].map(|v| v / who.build.walk),
            face: near.then_some(face),
            ..Default::default()
        };
        let turned = (who.yaw() - face).cos();
        if left < 0.1 && turned > 0.93 && who.grounded() {
            self.turn_to(Stage::Takes);
        } else if self.stuck(left + 0.3 * (1. - turned), 0.02, &how, dt) {
            let round = if self.round == 0. { 1. } else { -self.round };
            self.again(bike, how.tries, Why::Blocked);
            self.round = round;
        }
    }

    /// A hand on a grip that is so far from the hips, for a shoulder there.
    fn touch(&self, lies: &Lies, grip: DVec3, shoulder: DVec3, hand: usize) -> Touch {
        // Over the bar and around it, in the plane across the bike, as the arm comes down.
        let arm = grip - shoulder;
        let mut along = (arm - lies.ahead * arm.dot(lies.ahead)).normalize_or(-DVec3::Y);
        let mut palm = -self.side * along.cross(lies.ahead);
        let bar = (hand == 0) == (self.side > 0.);
        let up = 1. - smooth((lies.lean.abs() - 0.2) / 0.5);
        if bar && up > 0. {
            along = (along * (1. - 0.6 * up) + lies.ahead * (0.6 * up)).normalize_or(along);
            palm = (palm - along * palm.dot(along)).normalize_or(-DVec3::Y);
        }
        Touch {
            at: grip.to_array(),
            palm: palm.to_array(),
            along: along.to_array(),
            curl: 1.,
        }
    }

    /// Both hands bear: pick it up, hold it, push it or let it down.
    #[expect(clippy::too_many_arguments, reason = "one moment of two bodies")]
    fn work(
        &mut self,
        who: &mut Person,
        bike: &mut Vehicle,
        lies: &Lies,
        [leg, paddles]: [f64; 2],
        [hips, gap]: [DVec3; 2],
        [slack, pushes]: [f64; 2],
        dt: f64,
    ) {
        if !who.grounded() {
            return;
        }
        let how = who.leads;
        let up = DVec3::Y;
        if self.flipped {
            // Against the engine that is up there now, until it falls over to the far side.
            let brace = 0.9 * who.withstands(dt) / dt;
            let force = how.force.min(brace) * smooth(self.since / how.strains);
            let j = -lies.out * force * dt;
            let origin = DVec3::from(bike.position);
            for grip in lies.grips {
                bike.apply_impulse_at_point((0.5 * j).to_array(), (grip + origin).to_array());
            }
            who.brace = [-lies.out.x * force, -lies.out.z * force];
            let rest = who.brace((-j).to_array(), dt);
            who.shove(rest, lies.grips[0].y - hips.y);
            if self.stuck(bike.up()[1].abs(), 0.02, &how, dt) {
                self.again(bike, how.tries, Why::TooMuch);
            }
            return;
        }
        let left = lies.out * self.side;
        bike.side_stand(self.stage == Stage::Parks);
        // About the line of tyre contacts, the effort needed to pick up
        // the weight changes with both the bank and the hand position.
        let origin = DVec3::from(bike.position);
        // While it lies on its side a tyre can be clear of the
        // ground. Locate the rolling line of the unloaded rubber there.
        let foot = |i: usize| {
            let w = &bike.wheels[i];
            if w.grounded {
                return DVec3::from(w.point);
            }
            let axle = DQuat::from_array(w.orientation) * DVec3::X;
            let down = bike.moulds[i].support(axle.to_array(), (-up).to_array());
            DVec3::from(w.position) + DVec3::from(down)
        };
        let bottom = 0.5 * (foot(0) + foot(1)) - origin;
        let com = DVec3::from(bike.center_of_mass()) - origin - bottom;
        let centre = 0.5 * (lies.grips[0] + lies.grips[1]);
        let reach = centre - bottom;
        let towards = self.wants(bike, lies, &how);
        let over = lies.lean - towards;
        // Heavy at first, and quicker once it is past the middle. Never faster than the arms
        // can follow. Down it goes evenly.
        let up_from = f64::from(u8::from(self.stage != Stage::Lowers));
        let deep = smooth((lies.lean.abs() - 0.5) / 0.6) * up_from;
        let fast = how.follows + (how.heaves - how.follows) * deep;
        let follows = (slack / how.gives).clamp(0., 1.);
        let rate = (how.rights * over).clamp(-fast, fast) * follows;
        let mass = bike.mass();
        let height = com.dot(up);
        let inertia = bike.build.body.inertia[2] + mass * (height * height + com.dot(left).powi(2));
        // What the stand bears they need not. They let go of it little by little.
        let left_over = 1. - smooth(self.eased);
        let lift = mass * bike.gravity * com.dot(left) * left_over
            + how.damps * inertia * (lies.fall + rate * left_over);
        let across = reach.dot(left);
        let force = lift / (across * across + reach.y * reach.y).max(0.2);
        // What presses the boots down lets them push harder along the ground.
        let strength = leg.min(how.lifts * who.mass() * who.gravity);
        let strength = strength * smooth(self.since / how.strains + 0.1);
        let bears = (force * across).clamp(0., strength);
        let brace = 0.95 * (who.withstands(dt) / dt + who.footing()[0] * bears);
        let aside = (-force * reach.y).clamp(-brace, brace);
        // It must not slip away from under their hands. On a slope the tyres hold more to one
        // side than to the other.
        let normal: DVec3 = bike.wheels[..2]
            .iter()
            .filter(|w| w.grounded)
            .map(|w| DVec3::from(w.normal))
            .sum();
        let steep = (-normal.dot(left)).atan2(normal.y.max(0.1));
        let rests = (mass * bike.gravity - bears).max(0.);
        let [low, high] = [-1., 1.].map(|s| rests * (steep + s * how.trusts.atan()).tan());
        let aside = aside.clamp(low, high);
        // Where the boots hold less than that, the arms lift the more.
        let press = if across.abs() > 0.3 {
            ((lift + aside * reach.y) / across).clamp(0., strength)
        } else {
            bears
        };
        let speed = lies.ahead.dot(DVec3::from(bike.velocity));
        let stride = (pushes * how.pushes - speed) * mass * how.eager;
        // Arms push no further than they reach. A walker whom the bike
        // leaves behind pushes less and less, until both go as fast.
        let lag = gap.dot(lies.ahead) * stride.signum();
        let push = stride.clamp(-paddles, paddles) * (1. - lag / how.lag).clamp(0., 1.);
        let push = push.clamp(-how.force, how.force);
        let along = (left * aside + lies.ahead * push).clamp_length_max(brace);
        let effort = along + up * press;
        let j = effort * dt;
        for grip in lies.grips {
            bike.apply_impulse_at_point((0.5 * j).to_array(), (grip + origin).to_array());
        }
        who.brace = [effort.x, effort.z];
        let rest = who.brace((-j).to_array(), dt);
        who.shove(rest, centre.y - hips.y);
        self.judge(who, bike, [lies.lean, lies.fall, over], pushes, dt);
    }

    /// What comes next, once the hands have pulled.
    fn judge(
        &mut self,
        who: &Person,
        bike: &mut Vehicle,
        [lean, fall, over]: [f64; 3],
        pushes: f64,
        dt: f64,
    ) {
        let how = who.leads;
        if bike.fallen && lean.abs() < 0.6 * how.lies && !bike.chassis_grounded {
            bike.fallen = false;
        }
        match self.stage {
            Stage::Holds => {
                let steady = over.abs() < how.steadies && fall.abs() < 0.25;
                self.calm = if steady && !bike.chassis_grounded {
                    self.calm + dt
                } else {
                    0.
                };
                self.beaten &= self.calm == 0.;
                if pushes != 0. && self.calm > 0. {
                    (self.lifted, self.unheld) = (false, false);
                } else if self.lifted && self.calm > 0.35 {
                    self.lifted = false;
                    self.turn_to(Stage::Parks);
                } else if over.abs() > how.lies && self.stuck(over.abs(), 0.03, &how, dt) {
                    self.again(bike, how.tries, Why::TooMuch);
                }
            }
            Stage::Parks => {
                if bike.stand_load() > 0. {
                    self.eased = (self.eased + dt / how.eases).min(1.);
                }
                // One that still sinks in does so slowly. They see how far it has come.
                let sinks = self.best.is_none_or(|was| (lean - was).abs() > SINKS);
                if self.eased < 1. || !bike.rests_on_stand() || sinks {
                    (self.best, self.calm) = (Some(lean), 0.);
                } else {
                    self.calm += dt;
                }
                if self.calm > how.watches {
                    bike.lead_bars(None);
                    *self = Self::default();
                } else if self.since > how.gives_up || lean > how.leans {
                    // Over a ditch, in mud or on too steep a slope no stand bears. They take
                    // it back and keep hold of it.
                    self.turn_to(Stage::Holds);
                    self.unheld = true;
                    self.says = Some((Why::NoStand, READS));
                }
            }
            // It lies, or the arms reach no lower. The last bit it falls.
            Stage::Lowers => {
                let ends = bike.chassis_grounded || self.stuck(-lean.abs(), 0.03, &how, dt);
                if ends && lean.abs() > 0.5 * how.lies {
                    self.leave(bike, None);
                }
            }
            _ => {}
        }
    }
}

/// World position and turn of one hand. The palm faces forward and
/// the curled fingers point down in the local grip frame.
pub type Grip = (Location, [f64; 4]);

impl Hold {
    /// Both hands of somebody who has hold of it, for visitors.
    pub fn grips(&self, bike: &Vehicle, at: Location, who: &Person) -> Option<[Grip; 2]> {
        if matches!(self.stage, Stage::Away | Stage::Walks | Stage::Takes) {
            return None;
        }
        let holds = bike.handholds(self.side);
        let [left, right] = who.hands;
        let turn = |t: Touch| {
            let (z, y) = (DVec3::from(t.palm), -DVec3::from(t.along));
            DQuat::from_mat3(&glam::DMat3::from_cols(y.cross(z), y, z)).to_array()
        };
        Some([
            (at.translated(holds[0]), turn(left?)),
            (at.translated(holds[1]), turn(right?)),
        ])
    }
}

impl crate::Shown {
    /// Receive a complete pair. An ordinary gait or a fall has its own pose.
    pub fn remote_grips(&mut self, hands: &[Grip; 2]) {
        self.grasps = hands.map(|(at, turn)| {
            let q = DQuat::from_array(turn);
            (
                1.,
                Touch {
                    at: at.relative_to(self.place),
                    palm: (q * DVec3::Z).to_array(),
                    along: (q * -DVec3::Y).to_array(),
                    curl: 1.,
                },
            )
        });
    }
}

/// The last seated pose is needed even on a host with no renderer.
pub fn astride(v: &Vehicle) -> crate::seat::Seat {
    let [lean, _] = v.lean();
    let [hips, left, right, peg_l, peg_r] = v.saddle().map(DVec3::from);
    let steer = v.wheels[0].steer;
    let vec = DVec3::from_array;
    let turn = DQuat::from_axis_angle(vec(v.wheels[0].mount.kingpin), steer);
    let mut feet = [peg_l, peg_r];
    let out = v.feet();
    for (i, goal) in v.feels.soles.into_iter().enumerate() {
        if let Some(sole) = goal {
            feet[i] = feet[i].lerp(vec(sole), out[i]);
        }
    }
    let shift = v.stance.as_deref().map_or(0., |s| s.shift);
    let size = v.stance.as_deref().map_or(1., |s| s.person.scale());
    let [across, rise, ahead] = v.stance.as_deref().map_or([0.; 3], |s| s.rider_offset());
    let speed = v.speed();
    let ways = v.build.rider.map_or_else(Default::default, |r| r.ways);
    let how = &ways.seat;
    // The hands follow the real bar, even for the brief press
    // away from the bend. The eyes and shoulders lead into it.
    let lead = v.feels.aims;
    let free = (1. - steer.abs() / v.build.steering.lock).max(0.);
    crate::seat::Seat {
        hips: hips + DVec3::new(shift, rise, ahead),
        // They duck from the wind, keep their head up in a bend, and follow
        // bars that they turn far, or one of them would be out of reach.
        // When sliding a hip off the saddle at a stop, counter-lean the
        // shoulders back over the bars so both hands stay on the grips.
        leans: [
            how.stoops
                + how.ducks * speed.min(how.fast)
                + how.follows * steer.abs()
                + (1. - size).max(0.) * how.reaches,
            // The measured weight shift includes the hips. Keep the
            // remaining upper-body reach within the span of the bars.
            how.leads * free * lead - how.turns * steer
                + (across - shift) / (ways.trunk.high * size),
        ],
        hands: [left, right],
        palms: [turn * -DVec3::Y; 2],
        feet,
        toes: [0.; 2],
        gaze: DQuat::from_rotation_z(how.head * lean)
            * DQuat::from_rotation_y(how.looks * lead + how.sees * lean)
            * DVec3::Z,
    }
}

mod impact;
pub use impact::{Impact, Spill};
