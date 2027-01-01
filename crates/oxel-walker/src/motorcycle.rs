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
        /// How far they step back from it once its stand has it. Whoever stands close to it on a
        /// slope leans against it when they let go.
        pub backs: f64 = 0.15, "steps back from it by" [0.0..=0.4, unit::CENTIMETRE, 0.01];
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
        pub heaves: f64 = 0.2, "comes up at first by" [0.1..=2., "rad/s", 0.02];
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
        /// Across a steeper slope the stand holds it badly, uphill as well as downhill. They
        /// turn it round first.
        pub across: f64 = 0.11, "parks it across slopes of up to" [0.0..=0.5, unit::DEGREE, 0.01];
        /// Where it is steeper than this it would pull them along.
        pub steep: f64 = 0.22, "turns it round on slopes of up to" [0.0..=0.6, unit::DEGREE, 0.01];
        /// How fast they let it down, as the lean ahead of the present one.
        pub lowers: f64 = 0.12, "lets it down" [0.01..=0.5, unit::DEGREE, 0.01];
        /// How eagerly they bring it to the lean that they want.
        pub rights: f64 = 3.5, "rights it" [0.5..=12., "1/s", 0.1];
        /// How well they damp that.
        pub damps: f64 = 5., "steadies it" [0.5..=20., "1/s", 0.5];
        /// How quickly they pull harder while it comes up too slowly.
        pub digs: f64 = 20., "pulls harder by" [0.0..=100., "1/s²", 1.];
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

/// Somebody in the saddle who wants to get off. They wait for the stand, but not for good.
#[derive(Clone, Copy, Debug, Default)]
pub struct Parting {
    /// For how long they have wanted to, and for how long it has stood since, s.
    wants: f64,
    still: f64,
}
impl Parting {
    /// Below this it stands, m/s.
    const SLOW: f64 = 0.3;
    /// Nobody holds one that goes faster, m/s.
    const CATCHES: f64 = 3.;
    /// They wait for the stand for so long once it stands, s.
    const PATIENCE: f64 = 1.5;
    /// And for no longer than this where it does not come to rest, s.
    const AT_MOST: f64 = 5.;

    pub fn step(&mut self, wants: bool, bike: &Vehicle, dt: f64) {
        if !wants {
            *self = Self::default();
            return;
        }
        self.wants += dt;
        self.still = if bike.speed() < Self::SLOW {
            self.still + dt
        } else {
            0.
        };
    }

    /// They can get off it now, with their hands on it if its stand does not bear it yet.
    pub fn lets_go(&self, bike: &Vehicle) -> bool {
        let slow = bike.speed() < Self::CATCHES;
        let tips = self.wants > 0. && bike.lean()[0].abs() > TIPS;
        let hands = self.still > Self::PATIENCE || (self.wants > Self::AT_MOST || tips) && slow;
        bike.can_dismount() || bike.stance.is_some() && hands
    }
}

/// On the way to where its stand holds.
#[derive(Clone, Copy, Debug)]
struct Goes {
    /// 1 ahead and -1 back.
    way: f64,
    /// So much time is left for it, s.
    time: f64,
    /// How far they still roll it straight on, m. Without this they turn it until the ground is
    /// level across it.
    on: Option<f64>,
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
    /// They got off it and want nothing else of it.
    parts: bool,
    /// Where they roll it so that its stand holds, and whether they have turned it round
    /// already.
    turns: Option<Goes>,
    turned: bool,
    /// How often they have rolled it on to other ground.
    rolled: u8,
    /// They have tried in vain to pick it up here.
    beaten: bool,
    /// What they pull on top of what its weight takes, as long as it comes up too slowly, N m.
    strain: f64,
    /// How far it has rolled on its stand since they let go of the brake, m.
    crept: f64,
    /// For how long it has been steady, s.
    calm: f64,
    /// Share of its weight that they have handed over to the stand.
    eased: f64,
    /// The stand was out since they began to park it.
    out: bool,
    /// How the hill lies as far as they have seen it: the level part of its normal, in the axes
    /// of the world.
    hill: Option<[f64; 2]>,
    /// Why they let go, and for how long that is still to be read, s.
    says: Option<(Why, f64)>,
}

/// It is upside down when its own up points down by this much.
const FLIPPED: f64 = -0.35;
/// The tubes under the engine, in the frame, m.
const CRADLE: [DVec3; 2] = [DVec3::new(0.2, -0.45, 0.3), DVec3::new(0.2, -0.45, -0.3)];

/// Why it did not work.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Blocked,
    TooMuch,
    TooDeep,
    LiftIt,
    NoStand,
    /// They lie under something, or across it.
    Stuck,
    NoWay,
    LaysDown,
    Slipped,
    TurnsIt,
    RollsOn,
    NoRoom,
}
impl Why {
    pub fn line(self) -> &'static str {
        match self {
            Self::Blocked => "Nobody gets to the saddle here. R brings it out.",
            Self::TooMuch => "It will not come up here. R brings it out.",
            Self::TooDeep => "Too deep to pick it up. R brings it ashore.",
            Self::LiftIt => "It lies on its side. Step up to it and press F.",
            Self::NoStand => "The stand does not hold here. E gets on, F lays it down.",
            Self::Stuck => "Stuck? R puts you on your feet.",
            Self::NoWay => "No way round to its bars from here.",
            Self::LaysDown => "The stand does not hold here, so the bike goes down on its side.",
            Self::Slipped => "It slipped out of their hands. F tries it again.",
            Self::TurnsIt => "The stand holds badly this way round. They turn the bike first.",
            Self::RollsOn => "The stand sinks in here. They roll the bike on a bit.",
            Self::NoRoom => "No room to get off here. Roll on a little.",
        }
    }
}

/// A bike on its stand that has leaned over by more than this still sinks in, rad.
const SINKS: f64 = 0.004;
/// And that it has rolled this far, m.
const CREEPS: f64 = 0.003;
/// How long a line stays, s.
pub const READS: f64 = 5.;
/// A swimmer asks for one that lies on the bed from this much farther away, m.
const DEEP: f64 = 6.;
/// The middle of one that lies there is this high over the ground, m.
const LYING: f64 = 0.3;
/// Nobody can take hold of a grip with less than this under it, m.
const LOWEST: f64 = 0.12;
/// How far a hand guard reaches past the middle of its end, and some room to walk by, m.
const BAR: f64 = 0.15;
/// They face it this squarely before they take hold of it, as a cosine.
const FACING: f64 = 0.93;
/// What falls less than this to either side is level enough, rad.
const LEVEL: f64 = 0.05;
/// Nobody rolls it along that leans further, rad.
const UPRIGHT: f64 = 0.15;
/// Whoever turns it round on a slope gives up after so long, s.
const ROUND: f64 = 7.;
/// How far they roll it on from where the stand sank in, m.
const FRESH: f64 = 0.5;
/// And in how many other places they try it.
const SPOTS: u8 = 2;
/// How much of the way tells them how the hill lies, m.
const LOOKS: f64 = 1.;
/// A rider does not bring one back up by themselves that leans further than this, rad.
const TIPS: f64 = 0.4;
/// What moves on its stand faster than this rolls off it, m/s.
const ROLLS: f64 = 0.25;

/// The level part of the normal of the ground under its tyres. It points down the slope.
fn falls_to(bike: &Vehicle) -> Option<[f64; 2]> {
    let tyres = bike.wheels[..2].iter().filter(|w| w.grounded);
    let n: DVec3 = tyres.map(|w| DVec3::from(w.normal)).sum();
    (n.y > 0.1).then_some([n.x / n.y, n.z / n.y])
}

/// How steeply a hill falls to its left, and how steeply it rises ahead, rad.
fn slopes(bike: &Vehicle, [x, z]: [f64; 2]) -> [f64; 2] {
    let (s, c) = bike.yaw().sin_cos();
    [x * c - z * s, -(x * s + z * c)]
}

/// How far a straight back bows in the deepest squat, rad.
const SQUAT_BOW: f64 = 1.1;

/// What is steeper than this under a tyre is no ground but the side of a kerb or a wall, rad.
const STEEPEST: f64 = 0.6;

/// How hard tyres that bear `rests` N may be pushed sideways, N: least and most, on ground that
/// falls so steeply to the other side.
fn tyres_hold(steep: f64, trusts: f64, rests: f64) -> [f64; 2] {
    let steep = steep.clamp(-STEEPEST, STEEPEST);
    [-1., 1.].map(|s| rests * (steep + s * trusts.atan()).tan())
}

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
        // Upside down its left is on the other side.
        let corners = [[1., low.y], [1., high.y], [-1., low.y], [-1., high.y]];
        let corner = corners
            .map(|[s, y]| turn * DVec3::new(high.x * s, y, 0.))
            .into_iter()
            .max_by(|a, b| a.dot(out).total_cmp(&b.dot(out)))
            .expect("it has four corners");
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
                // Upside down its left is on the other side, and they take the edge near them.
                let near = (turn * DVec3::X).dot(out).signum();
                let [front, rear] = CRADLE.map(|p| turn * DVec3::new(near * p.x, p.y, p.z));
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
        let [[left, right], ends] = self.spans;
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
        // Somebody who brushes the end of the bar tips a bike off its stand. They go along
        // beside one that stands and step up to it there.
        let beside = [(right + BAR + crate::solid::GIRTH).max(gx), gz];
        let along = self.lean.abs() < 0.5 && (z - gz).abs() > 0.25;
        if along && !crosses(from, beside) {
            return (at(beside), far(from, beside) + far(beside, goal), round);
        }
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
            // All the way, or they take the long way round for no way at all and turn back.
            let (_, rest, end) = self.way(at(edge), at(goal), round, wide);
            return (at(edge), far(from, edge) + rest, end);
        }
        let by = |end: f64| {
            let z = if end > 0. {
                ends[1] + wide
            } else {
                ends[0] - wide
            };
            let last = [beside[0].max(gx + 0.3), z];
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
    /// Whether somebody can ask for a bike there with the key.
    pub fn reaches(who: &Person, bike: Location) -> bool {
        let [x, _, z] = who.hips().relative_to(bike);
        x.hypot(z) < who.leads.from + if who.swims() { DEEP } else { 0. }
    }

    pub fn active(&self) -> bool {
        self.stage != Stage::Away
    }

    /// The side on which they get off, 1 for its left: below one that tips over, uphill where
    /// the ground falls across it, and beside the stand elsewhere.
    pub fn off(&self, bike: &Vehicle) -> f64 {
        let lean = bike.lean()[0];
        if lean.abs() > TIPS {
            lean.signum()
        } else if self.slopes(bike)[0] > 0.03 {
            -1.
        } else {
            1.
        }
    }

    /// They got off it to that side, with both hands on the bar and the rail until it stands by
    /// itself. Where the stand does not hold they lay it down.
    pub fn steps_off(&mut self, bike: &Vehicle, side: f64) {
        *self = Self {
            stage: if bike.stand_load() > 0. {
                Stage::Parks
            } else {
                Stage::Holds
            },
            side,
            // The arms already have it.
            since: 1.,
            lifted: true,
            parts: true,
            says: self.says,
            hill: self.hill,
            ..Self::default()
        };
    }

    /// They went off in something else before it stood.
    pub fn drops(&mut self) {
        *self = Self {
            says: Some((Why::LaysDown, READS)),
            ..Self::default()
        };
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

    /// They stay in the saddle, with no place beside it or behind it to get off to.
    pub fn keeps(&mut self) {
        self.says = Some((Why::NoRoom, READS));
    }

    /// They ride on. Whoever asks again gets an answer of its own.
    pub fn rides_on(&mut self) {
        self.says = self.says.filter(|(why, _)| *why != Why::NoRoom);
    }

    /// Nobody is there to hold it for this long.
    pub fn rest(&mut self, bike: &mut Vehicle, dt: f64) {
        self.leave(bike, None);
        self.read(dt);
    }

    /// Somebody rides it, so nothing of this is left but the line that they still read and the
    /// hill that they see.
    pub fn ridden(&mut self, bike: &Vehicle, dt: f64) {
        *self = Self {
            says: self.says,
            hill: self.hill,
            ..Self::default()
        };
        self.looks(bike, dt);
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
            strain: 0.,
            crept: 0.,
            out: false,
            ..*self
        };
    }

    /// Let go of it, with a line for the player if they did not ask for that.
    fn leave(&mut self, bike: &mut Vehicle, why: Option<Why>) {
        if self.stage != Stage::Away {
            bike.lead_bars(None);
            if !bike.rests_on_stand() && (self.stage != Stage::Parks || why.is_some()) {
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

    /// The lean at which they want it now, rad. To its left it is positive, where the stand is.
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
            let pulled = matches!(self.stage, Stage::Takes | Stage::Holds) && bike.needs_lift();
            self.leave(bike, pulled.then_some(Why::Slipped));
            // Only what lies deep itself, not one on the beach.
            let over = who.wet.top - (who.hip[1] - hips.y);
            let sunk = bike.needs_lift() && over > how.wades - LYING;
            if take && sunk && who.swims() && Self::reaches(who, here) {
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
            self.calm = if bike.lean()[1].abs() < 0.3 && bike.speed() < 0.3 {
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
        self.looks(bike, dt);
        let input = self.turns_round(bike, input, how.pushes, dt);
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
        if self.stage == Stage::Parks {
            goal += lies.out * how.backs * smooth(self.eased);
        }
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
        let ends = shoulders(who.yaw(), bow, scale).map(DVec3::from);
        // Where the arms still do not reach that far they step up to it, or the bike stays where
        // it is.
        let bent = self.stage == Stage::Takes && self.since > how.grasps;
        let short = if bent || self.stage == Stage::Parks {
            (0.02 - slack).max(0.)
        } else {
            0.
        };
        let mut reach = grips[0] + grips[1] - ends[0] - ends[1];
        reach.y = 0.;
        gap += reach.normalize_or_zero() * 6. * short;
        let squats = short == 0. && gap.length() < 0.3;
        let steps = 1. - smooth((deep - 0.45) / 0.3) * f64::from(u8::from(squats));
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
        who.hands = std::array::from_fn(|i| Some(self.touch(&lies, grips[i], ends[i], i)));
        // The lower grip comes to them when the bar is at its stop. Up there it points ahead.
        // The stand wants it straight.
        let lays = f64::from(u8::from(self.stage != Stage::Parks));
        let turned = smooth((lies.lean.abs() - 0.3) / 0.3) * self.side * lays;
        let steer = (input.steer * how.steers).clamp(-1., 1.) * (1. - turned.abs());
        // Before they let go of it they see what the gear holds without the brake.
        let tries = self.stage == Stage::Parks && self.eased == 1.;
        bike.lead_bars((!tries).then_some((turned + steer, pushes == 0.)));
        if self.stage == Stage::Takes {
            if slack < 0. && self.stuck(-slack, 0.02, &how, dt) {
                self.again(bike, &how, Why::Blocked);
            } else if slack >= 0. && self.since >= how.grasps && who.grounded() {
                self.turn_to(Stage::Holds);
            }
            return;
        }
        if slack < -0.35 * scale {
            // It got away from them. Who only pushed it lets it go.
            if self.parts {
                self.leave(bike, Some(Why::LaysDown));
            } else if self.lifted || self.turns.is_some() || lies.lean.abs() > how.lies {
                self.lifted = true;
                self.again(bike, &how, Why::TooMuch);
            } else {
                self.leave(bike, None);
            }
            return;
        }
        let strong = [rider.leg, rider.paddles];
        self.work(who, bike, &lies, strong, [hips, gap], [slack, pushes], dt);
    }
}

impl Hold {
    /// What they want of it, or what it takes to roll it round until the slope hardly falls to
    /// either side of it any more. It always rolls down: back with the nose coming up the
    /// slope, or ahead with the nose going down.
    fn turns_round(
        &mut self,
        bike: &Vehicle,
        input: VehicleControls,
        pace: f64,
        dt: f64,
    ) -> VehicleControls {
        let [falls, _] = self.slopes(bike);
        let wants = !self.parts && (input.throttle != 0. || input.steer != 0.);
        let Some(goes) = &mut self.turns else {
            return input;
        };
        goes.time -= dt;
        // First it has to stand upright in their hands. Until then the tyres hardly bear and
        // what moves is not the way that it goes.
        let upright = bike.lean()[0].abs() < UPRIGHT;
        let there = upright
            && match &mut goes.on {
                Some(left) => {
                    let (s, c) = bike.yaw().sin_cos();
                    let [x, _, z] = bike.velocity;
                    *left -= goes.way * (x * s + z * c) * dt;
                    *left < 0.
                }
                // With the nose down the weight is nearer to the front tyre, where the stand
                // holds less.
                None if goes.way > 0. && falls > 0. => falls < 0.1 * LEVEL,
                None => falls.abs() < LEVEL,
            };
        if wants || there || goes.time < 0. || self.stage != Stage::Holds {
            self.turns = None;
            self.lifted = !wants;
            return input;
        }
        // Where the slope pulls it along they squeeze the brake.
        let rolls = upright && bike.speed() < pace;
        VehicleControls {
            throttle: if rolls { goes.way } else { 0. },
            steer: if goes.on.is_some() {
                0.
            } else {
                falls.signum()
            },
            brake: false,
            ..input
        }
    }

    /// What lies right under a tyre is a rut or a heap as often as the slope of the hill. They
    /// go by the last stretch of the way. Whoever lifts it from the ground sees it only once
    /// both tyres bear.
    fn looks(&mut self, bike: &Vehicle, dt: f64) {
        if let Some(now) = falls_to(bike) {
            let lifts = self.lifted && !self.parts && bike.lean()[0].abs() > UPRIGHT;
            let was = self.hill.filter(|_| !lifts).unwrap_or(now);
            let share = -(-bike.speed() * dt / LOOKS).exp_m1();
            self.hill = Some(std::array::from_fn(|i| was[i] + (now[i] - was[i]) * share));
        }
    }

    /// How steeply the hill falls to its left the way it stands now, and how steeply it rises
    /// ahead, rad.
    fn slopes(&self, bike: &Vehicle) -> [f64; 2] {
        slopes(bike, self.hill.unwrap_or_default())
    }

    /// Whether they have to turn it round before they park it, and can.
    fn can_turn(&mut self, bike: &Vehicle, across: f64, how: &Leads) -> bool {
        let [falls, rises] = self.slopes(bike);
        let can = !self.turned && falls.abs() > across && falls.hypot(rises) < how.steep;
        if can {
            self.turns = Some(Goes {
                way: if rises >= 0. { -1. } else { 1. },
                time: ROUND,
                on: None,
            });
            (self.turned, self.lifted) = (true, false);
            self.says = Some((Why::TurnsIt, READS));
        }
        can
    }

    /// Whether the stand may hold a bit further on. A boot or a wheel has dug a hole here, or the
    /// ground is soft.
    fn can_roll_on(&mut self, bike: &Vehicle, how: &Leads) -> bool {
        let [falls, rises] = self.slopes(bike);
        let can = self.rolled < SPOTS && falls.hypot(rises) < how.steep;
        if can {
            self.turns = Some(Goes {
                way: if rises >= 0. { -1. } else { 1. },
                time: ROUND,
                on: Some(FRESH),
            });
            self.rolled += 1;
            self.lifted = false;
            self.says = Some((Why::RollsOn, READS));
        }
        can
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
            // They want to keep hold of it instead.
            Stage::Holds | Stage::Parks | Stage::Lowers if self.parts => {
                (self.parts, self.lifted, self.turns) = (false, false, None);
                self.turn_to(Stage::Holds);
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
    fn again(&mut self, bike: &mut Vehicle, how: &Leads, why: Why) {
        if self.tries + 1. >= how.tries {
            // One that stands is not lost: they get to it from elsewhere.
            self.beaten = bike.needs_lift();
            let why = if self.beaten { why } else { Why::NoWay };
            self.leave(bike, Some(why));
            return;
        }
        let lean = bike.lean()[0];
        if !self.flipped && lean.abs() > how.lies {
            // It may have gone over to the other side.
            self.side = lean.signum();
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
        let turned = (who.yaw() - face).cos();
        let walking = (how.goes * gap).clamp_length_max(most);
        who.intent = Intent {
            go: [walking.x, walking.z].map(|v| v / who.build.walk),
            face: near.then_some(face),
            ..Default::default()
        };
        // Who stands there and gets no further round makes do with that.
        let square = turned > FACING - 0.3 * (self.waits / how.patience);
        if left < 0.12 && square && who.grounded() {
            self.turn_to(Stage::Takes);
        } else if self.stuck(left + 0.3 * (1. - turned), 0.02, &how, dt) {
            let round = if self.round == 0. { 1. } else { -self.round };
            self.again(bike, &how, Why::Blocked);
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
            // Against the engine that is up there now and up with the near edge of the frame,
            // until it falls over to the far side.
            let eager = smooth(self.since / how.strains);
            let strength = leg.min(how.lifts * who.mass() * who.gravity);
            let rises = DVec3::from(bike.angular_velocity).dot(lies.out.cross(up));
            let eager = eager * (1. - rises / how.follows).clamp(0., 1.);
            let lift = strength * eager;
            let brace = 0.9 * (who.withstands(dt) / dt + who.footing()[0] * lift);
            // No harder than what still lies on the ground holds, or it slides away.
            let holds = 0.8 * how.trusts * (bike.mass() * bike.gravity - lift).max(0.);
            let force = (how.force * eager).min(brace).min(holds);
            let j = (up * lift - lies.out * force) * dt;
            let origin = DVec3::from(bike.position);
            for grip in lies.grips {
                bike.apply_impulse_at_point((0.5 * j).to_array(), (grip + origin).to_array());
            }
            who.brace = [-lies.out.x * force, -lies.out.z * force];
            let rest = who.brace((-j).to_array(), dt);
            who.shove(rest, lies.grips[0].y - hips.y);
            if self.stuck(bike.up()[1].abs(), 0.02, &how, dt) {
                self.again(bike, &how, Why::TooMuch);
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
        let lags = lies.fall + rate * left_over;
        // Mud and a rut hold on to it. Whoever gets it no higher pulls harder.
        let side = lies.lean.signum();
        let pulls = self.since > 2. * how.strains && up_from > 0.;
        self.strain = if over.abs() > 0.3 && pulls {
            (self.strain * side + how.digs * inertia * lags * side * dt).max(0.) * side
        } else {
            self.strain * (-5. * dt).exp()
        };
        let lift = mass * bike.gravity * com.dot(left) * left_over
            + how.damps * inertia * lags
            + self.strain;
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
        let [low, high] = tyres_hold(steep, how.trusts, rests);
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
        let push = push.clamp(-how.force, how.force) * left_over;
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
                    self.unheld = false;
                    if self.turns.is_none() {
                        (self.turned, self.rolled) = (false, 0);
                    }
                } else if self.lifted && self.calm > 0.35 {
                    if self.can_turn(bike, how.across, &how) {
                        return;
                    }
                    self.lifted = false;
                    self.turn_to(Stage::Parks);
                } else if over.abs() > how.lies {
                    if self.stuck(over.abs(), 0.03, &how, dt) {
                        self.again(bike, &how, Why::TooMuch);
                    }
                } else if self.lifted && self.calm == 0. && self.stuck(over.abs(), 0.03, &how, dt) {
                    // On a ridge or in a rut it finds no rest in their hands. The stand may
                    // hold it all the same.
                    self.lifted = false;
                    self.turn_to(Stage::Parks);
                }
            }
            Stage::Parks => {
                if bike.stand_load() > 0. {
                    self.eased = (self.eased + dt / how.eases).min(1.);
                }
                // It folds again where it is too steep for it, or over a hole.
                let out = bike.stand_shoe().is_some();
                let folds = self.out && !out;
                self.out = out;
                // One that still sinks in does so slowly. They see how far it has come.
                let (s, c) = bike.yaw().sin_cos();
                self.crept += (s * bike.velocity[0] + c * bike.velocity[2]) * dt;
                let sinks = self.best.is_none_or(|was| (lean - was).abs() > SINKS)
                    || self.crept.abs() > CREEPS;
                let rests = bike.rests_on_stand();
                if self.eased < 1. || !rests || sinks {
                    (self.best, self.calm, self.crept) = (Some(lean), 0., 0.);
                } else {
                    self.calm += dt;
                }
                self.waits = if self.eased < 1. || rests {
                    0.
                } else {
                    self.waits + dt
                };
                // With the nose down only the gear holds it, and in dirt that creeps.
                let down = if self.slopes(bike)[1] < -how.across {
                    4.
                } else {
                    1.
                };
                if self.calm > how.watches * down {
                    bike.lead_bars(None);
                    *self = Self::default();
                } else if folds
                    || self.since > how.gives_up
                    || self.waits > 2. * how.watches
                    || lean > how.leans
                    || self.eased == 1. && bike.speed() > ROLLS
                {
                    // Over a ditch, in mud or on too steep a slope no stand bears. They take
                    // it back and turn it round, or keep hold of it.
                    if self.can_turn(bike, 1.5 * LEVEL, &how) || self.can_roll_on(bike, &how) {
                        self.turn_to(Stage::Holds);
                        return;
                    }
                    self.unheld = true;
                    if self.parts {
                        self.turn_to(Stage::Lowers);
                        self.says = Some((Why::LaysDown, READS));
                    } else {
                        self.turn_to(Stage::Holds);
                        self.says = Some((Why::NoStand, READS));
                    }
                }
            }
            // It lies, or the arms reach no lower. The last bit it falls.
            Stage::Lowers => {
                let lies = bike.chassis_grounded && lean.abs() > 0.5 * how.lies;
                if lies || self.stuck(-lean * self.side, 0.03, &how, dt) {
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
        let holds = Lies::new(bike, self.side, self.flipped).grips;
        let [left, right] = who.hands;
        let turn = |t: Touch| {
            let (z, y) = (DVec3::from(t.palm), -DVec3::from(t.along));
            DQuat::from_mat3(&glam::DMat3::from_cols(y.cross(z), y, z)).to_array()
        };
        Some([
            (at.translated(holds[0].to_array()), turn(left?)),
            (at.translated(holds[1].to_array()), turn(right?)),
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
    let [across, ..] = v.stance.as_deref().map_or([0.; 3], |s| s.rider_offset());
    let (offset, folds) = v.hips();
    let speed = v.speed();
    let ways = v.build.rider.map_or_else(Default::default, |r| r.ways);
    let how = &ways.seat;
    // The hands follow the real bar, even for the brief press
    // away from the bend. The eyes and shoulders lead into it.
    let lead = v.feels.aims;
    let free = (1. - steer.abs() / v.build.steering.lock).max(0.);
    crate::seat::Seat {
        hips: hips + vec(offset),
        // They duck from the wind, keep their head up in a bend, and follow
        // bars that they turn far, or one of them would be out of reach.
        // When sliding a hip off the saddle at a stop, counter-lean the
        // shoulders back over the bars so both hands stay on the grips.
        leans: [
            how.stoops
                + how.ducks * speed.min(how.fast)
                + how.follows * steer.abs()
                + folds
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

/// A tyre against the side of a kerb turned the least push into more than the most, and that
/// ended the game.
#[test]
fn whatever_a_tyre_stands_against_the_hands_have_a_push_to_choose() {
    for k in -157..=157 {
        for trusts in [0.1, 0.45, 1.2] {
            let [low, high] = tyres_hold(f64::from(k) * 0.01, trusts, 1500.);
            assert!(
                low < high && low.is_finite() && high.is_finite(),
                "{k}: {low} {high}"
            );
        }
    }
    // On level ground as much to one side as to the other.
    let [low, high] = tyres_hold(0., 0.45, 1000.);
    assert!((low + 450.).abs() < 1e-6 && (high - 450.).abs() < 1e-6);
}

mod impact;
pub use impact::{Impact, Spill};
