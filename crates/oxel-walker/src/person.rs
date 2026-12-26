//! One person: what they want, what they are doing and what they can be asked.
use crate::{
    deck::Deck,
    effort::{Way, Wind},
    footing::Bed,
    swim::{Breaks, EDGES, PARTS, Swim},
    water::CLOTHES,
};
use oxel_ground::Location;
use oxel_systems::{GRAVITY, math::*};

/// What the player asks for. Set it whenever it changes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Intent {
    /// Where to go in world x and z, with a length up to 1.
    pub go: [f64; 2],
    pub run: bool,
    pub crouch: bool,
    /// Held down. A longer press before the feet leave the ground jumps higher.
    /// In water it swims up.
    pub jump: bool,
    /// Yaw to face, radians from +Z towards +X. None faces the way that is gone.
    pub face: Option<f64>,
    /// Pitch of the eyes, up is positive.
    pub gaze: f64,
}

impl Intent {
    /// From a stick and a view: `ahead` and `aside` to the left, each from -1 to
    /// 1, and yaw and pitch of the eyes or the camera. Set `face` as well where
    /// the body should turn with the view, as in first person.
    pub fn from_view(ahead: f64, aside: f64, [yaw, pitch]: [f64; 2]) -> Self {
        let (sin, cos) = yaw.sin_cos();
        let go = [ahead * sin + aside * cos, ahead * cos - aside * sin];
        Self {
            go,
            gaze: pitch,
            ..Self::default()
        }
    }
}

/// The body. The default is an ordinary adult in outdoor clothes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Build {
    /// kg with clothes and boots.
    pub mass: f64,
    /// kg carried on top of that.
    pub load: f64,
    /// Most that both legs push with, N. One leg has 0.6 of it.
    pub legs: f64,
    /// Forward force at rest per kg, and the speed at which none is left.
    pub drive: [f64; 2],
    /// Preferred walk and fastest run on firm level ground, m/s.
    pub pace: [f64; 2],
    /// Drag of the clothes in water over that of a swimsuit.
    pub clothes: f64,
}
impl Default for Build {
    fn default() -> Self {
        Self {
            mass: 80.,
            load: 0.,
            legs: 3900.,
            drive: [7., 8.],
            pace: [1.6, 5.8],
            clothes: CLOTHES,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Foot {
    /// Centre of the sole at its lower side, metres from the person's origin.
    pub at: Vec3,
    pub yaw: f64,
    pub normal: Vec3,
    /// How far the swing is, 0 to 1, and how high the hips may be for it to land.
    pub part: f64,
    pub meets: f64,
    /// Heel up is positive, radians.
    pub pitch: f64,
    pub down: bool,
    /// Seconds since it landed or left.
    pub time: f64,
    /// Where it left, in the world and seen from the hips.
    pub from: Vec3,
    pub trail: [f64; 2],
    pub from_yaw: f64,
    pub sink: f64,
    /// The ground as it was before this foot, and how high it is now.
    pub bed: Bed,
    pub seen: f64,
    /// Newtons across the ground at the moment, and what the leg asks for.
    pub load: f64,
    pub push: Vec3,
    pub asks: f64,
    /// Velocity over the ground while it slips, and how far it slid since it landed.
    pub slip: Vec3,
    pub slid: f64,
    /// The deck it stands on, and where there.
    pub deck: Option<(usize, Vec3)>,
    /// What it gave the ground in this tick: N s, and N s across the ground.
    pub given: Vec3,
    pub pressed: f64,
}

/// A jump from the dip to the moment the feet leave.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Spring {
    pub time: f64,
    pub dip: f64,
    pub push: f64,
    pub speed: f64,
}

/// On the way to the ground, lying, or getting up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Fall {
    /// Horizontal unit vector to the side the body tips to.
    pub way: [f64; 2],
    /// Height of the hips over the ground when it began.
    pub from: f64,
    /// 0 upright, 1 lying.
    pub tilt: f64,
    pub rate: f64,
    pub time: f64,
    /// Seconds since getting up began.
    pub rise: Option<f64>,
}

pub struct Person {
    pub build: Build,
    pub intent: Intent,
    /// Metres per second squared, straight down.
    pub gravity: f64,
    /// Velocity of the air at the height of the chest, and its density in kg/m³.
    pub wind: Vec3,
    pub air: f64,
    /// What else there is to stand on near this person.
    pub decks: Vec<Deck>,
    /// The first of four numbers that tell the prints of this person from those
    /// of others and from wheels: heel and toes, left and right.
    pub prints: usize,

    /// All positions are metres from here. It follows the person.
    pub(crate) origin: Location,
    /// The middle between the hips.
    pub(crate) hip: Vec3,
    pub(crate) velocity: Vec3,
    pub(crate) yaw: f64,
    pub(crate) feet: [Foot; 2],
    pub(crate) run: bool,
    /// Where the feet are in their cycle, one turn for two steps. Drives arms and hips.
    pub(crate) phase: f64,
    pub(crate) spring: Option<Spring>,
    pub(crate) jumped: bool,
    pub(crate) fall: Option<Fall>,
    /// Metres by which the weight is out of the reach of the feet.
    pub(crate) sway: [f64; 2],
    /// Acceleration of late, for the lean of the trunk.
    pub(crate) pull: [f64; 2],
    pub(crate) wind_left: Wind,
    /// Speed over the ground that is wanted now, and by how much the steps of late
    /// went beyond it.
    pub(crate) wish: [f64; 2],
    pub(crate) drift: [f64; 2],
    /// Slowly followed grade of the way and the drag on it.
    pub(crate) way: Way,
    pub(crate) wet: Wet,
    pub(crate) swim: Swim,
    pub(crate) placed: bool,
    /// How long a foot stays on the ground now, s.
    pub(crate) stay: f64,
    /// Seconds since anything changed, and since the start.
    pub(crate) still: f64,
    pub(crate) idle: f64,
    /// 1 for who wants to go nowhere, and for who stands at ease. Both go there and
    /// back over some time.
    pub(crate) halts: f64,
    pub(crate) rest: f64,
    pub(crate) heard: Intent,
    /// The yaw that the body turns to.
    pub(crate) aim: f64,
    /// Smoothed elevation of what carries the person.
    pub(crate) level: f64,
    /// Velocity of what they stood on last.
    pub(crate) carried: Vec3,
    /// The legs are stopping a fall from high up.
    pub(crate) hard: bool,
    pub(crate) floating: bool,
    /// 0 on the feet, 1 once the body has let go of the ground.
    pub(crate) afloat: f64,
    /// Below the surface, and the height of the hips to keep there for who dived.
    pub(crate) below: bool,
    pub(crate) kept: Option<f64>,
    /// What each part of a swimmer gave the water in this tick, N s, and where:
    /// the sum of the places times their size, and the sum of the sizes.
    pub(crate) washed: [(Vec3, Vec3, f64); PARTS],
    /// Where hands and feet go through the surface in this tick, and how many ticks
    /// there have been, by which the sheets of water that they throw hang together.
    pub(crate) breaks: [Breaks; EDGES],
    pub(crate) ticks: u32,
    /// Length of the last tick, s.
    pub(crate) span: f64,
    /// How well the soles hold, as friction.
    pub(crate) hold: f64,
    /// Offset of the weight that wind and current ask for, m.
    pub(crate) tip: [f64; 2],
    /// Work in J on the ground since `gone` metres, and N of drag in water.
    pub(crate) crushed: f64,
    pub(crate) gone: f64,
    pub(crate) wading: f64,
    pub(crate) strides: u64,
    /// Horizontal N s that the water has to get.
    pub(crate) stirred: Vec3,
    /// Where the body itself touched the ground: place, normal, N s on the ground.
    pub(crate) laid: Vec<(Vec3, Vec3, Vec3)>,
    pub(crate) books: Books,
}

/// The water around the body in this tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Wet {
    /// Elevation of the surface over the origin. Meaningless without depth.
    pub top: f64,
    pub depth: f64,
    pub flow: [f64; 2],
}

/// What a sole does, for sounds, films and measurements.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sole {
    /// Middle of its lower side.
    pub at: Location,
    pub yaw: f64,
    /// On the ground. The rest is 0 in the air.
    pub down: bool,
    /// Force of the ground on it, N.
    pub push: Vec3,
    /// Depth below the surface, m, and speed over it, m/s.
    pub sunk: f64,
    pub slip: f64,
}

/// Somebody in deep water, for sounds, films and measurements.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swimming {
    /// Of the spine, radians: 0 upright, a quarter turn flat on the chest.
    pub tilt: f64,
    /// Where arms and legs are in their cycles, 0 to 1. The left arm goes in at 0.
    pub stroke: f64,
    pub kick: f64,
    /// 0 at the surface, 1 below it.
    pub below: f64,
    /// Force of the water on the trunk, the left and the right arm, and the left
    /// and the right leg, without the lift, N. A mean over the last tick.
    pub pushes: [Vec3; PARTS],
}

/// Sums since the start, for whoever checks.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Books {
    /// Impulse from the feet, water, wind and weight on this person, N s.
    pub feet: Vec3,
    pub water: Vec3,
    pub wind: Vec3,
    pub weight: Vec3,
    /// Burned energy, J.
    pub burned: f64,
    /// Work done on the ground and in lifting the feet out of it, J.
    pub ground: f64,
    pub steps: u64,
    pub falls: u64,
}

impl Person {
    /// Somebody who stands at a place and faces `yaw`. Their height is found when
    /// they first meet the ground.
    pub fn new(at: Location, yaw: f64) -> Self {
        let mut person = Self {
            build: Build::default(),
            intent: Intent::default(),
            gravity: GRAVITY,
            wind: [0.; 3],
            air: 1.225,
            decks: Vec::new(),
            prints: 1000,
            origin: at,
            hip: [0., STAND, 0.],
            velocity: [0.; 3],
            yaw,
            feet: [Foot::default(); 2],
            run: false,
            phase: 0.,
            spring: None,
            jumped: false,
            fall: None,
            sway: [0.; 2],
            pull: [0.; 2],
            wind_left: Wind::default(),
            wish: [0.; 2],
            drift: [0.; 2],
            way: Way {
                weight: 1.,
                ..Way::default()
            },
            wet: Wet::default(),
            swim: Swim::default(),
            placed: false,
            stay: 0.6,
            still: 0.,
            idle: 0.,
            halts: 0.,
            rest: 0.,
            heard: Intent::default(),
            aim: yaw,
            level: 0.,
            carried: [0.; 3],
            hard: false,
            floating: false,
            afloat: 0.,
            below: false,
            kept: None,
            washed: [([0.; 3], [0.; 3], 0.); PARTS],
            breaks: [Breaks::default(); EDGES],
            ticks: 0,
            span: 1.,
            hold: 0.7,
            tip: [0.; 2],
            crushed: 0.,
            gone: 0.,
            wading: 0.,
            strides: 0,
            stirred: [0.; 3],
            laid: Vec::new(),
            books: Books::default(),
        };
        person.plant();
        person
    }
    /// Put the feet side by side under the hips.
    pub(crate) fn plant(&mut self) {
        for i in 0..2 {
            let out = side(self.yaw, i);
            self.feet[i] = Foot {
                at: [
                    self.hip[0] + HALF * out[0],
                    self.hip[1] - STAND,
                    self.hip[2] + HALF * out[1],
                ],
                yaw: self.yaw,
                normal: Y,
                down: true,
                time: 1.,
                ..Foot::default()
            };
        }
    }
    /// Put this person somewhere else, at rest.
    pub fn relocate(&mut self, at: Location, yaw: f64) {
        let old = std::mem::replace(self, Self::new(at, yaw));
        self.build = old.build;
        self.gravity = old.gravity;
        (self.wind, self.air) = (old.wind, old.air);
        self.decks = old.decks;
        self.prints = old.prints;
        self.wind_left = old.wind_left;
        self.books = old.books;
    }
    /// Between the feet. The world simulates the ground around it in full.
    pub fn at(&self) -> Location {
        self.origin
            .translated([self.hip[0], self.hip[1] - STAND, self.hip[2]])
    }
    /// The middle between the hips.
    pub fn hips(&self) -> Location {
        self.origin.translated(self.hip)
    }
    pub fn velocity(&self) -> Vec3 {
        self.velocity
    }
    pub fn yaw(&self) -> f64 {
        self.yaw
    }
    pub fn mass(&self) -> f64 {
        self.build.mass + self.build.load
    }
    /// 1 fresh, 0 spent.
    pub fn stamina(&self) -> f64 {
        self.wind_left.left
    }
    /// Metabolic power of the last seconds, W per kg.
    pub fn power(&self) -> f64 {
        self.wind_left.power
    }
    pub fn runs(&self) -> bool {
        self.run
    }
    pub fn lies(&self) -> bool {
        self.fall.is_some()
    }
    pub fn swims(&self) -> bool {
        self.floating && self.fall.is_none()
    }
    /// How they lie in the water and what it does to them, while they swim.
    pub fn swimming(&self) -> Option<Swimming> {
        self.swims().then(|| Swimming {
            tilt: self.swim.tilt,
            stroke: self.swim.arms,
            kick: self.swim.legs,
            below: self.swim.dive,
            pushes: self.washed.map(|(_, j, _)| scale(j, -1. / self.span)),
        })
    }
    /// Whether a sole is on the ground.
    pub fn grounded(&self) -> bool {
        self.feet.iter().any(|f| f.down)
    }
    /// The left and the right sole.
    pub fn soles(&self) -> [Sole; 2] {
        self.feet.map(|f| Sole {
            at: self.origin.translated(f.at),
            yaw: f.yaw,
            down: f.down,
            push: if f.down { f.push } else { [0.; 3] },
            sunk: if f.down { f.sink } else { 0. },
            slip: if f.down { norm(f.slip) } else { 0. },
        })
    }
    /// How well the ground holds, as friction, and how far the weight is out of
    /// balance, m.
    pub fn footing(&self) -> [f64; 2] {
        [self.hold, self.sway[0].hypot(self.sway[1])]
    }
    /// Sums since the start.
    pub fn books(&self) -> Books {
        self.books
    }
    /// A blow, in N s at a height over the hips. It can knock the person over.
    pub fn shove(&mut self, impulse: Vec3, height: f64) {
        self.still = 0.;
        self.velocity = add(self.velocity, scale(impulse, 1. / self.mass()));
        let turn = (self.gravity.max(0.5) / STAND).sqrt() * self.mass();
        let arm = 1. + height / STAND;
        self.sway[0] += impulse[0] * arm / turn;
        self.sway[1] += impulse[2] * arm / turn;
    }
}

/// Height of the hips over the soles of somebody who stands at ease.
pub(crate) const STAND: f64 = 0.95;
/// Longest distance from hip to ankle, and the ankle over the sole.
pub(crate) const LEG: f64 = 0.867;
pub(crate) const ANKLE: f64 = 0.099;
/// Half the distance between the feet across the way.
pub(crate) const HALF: f64 = 0.055;

/// Seconds from lying to a squat. With the start and the end it takes 2.6 s, as
/// measured for adults who get up from their back (Cattuzzo et al. 2020).
pub(crate) const RISE: f64 = 2.3;

/// Unit vector to the left for foot 0 and to the right for foot 1.
pub(crate) fn side(yaw: f64, foot: usize) -> [f64; 2] {
    let sign = if foot == 0 { 1. } else { -1. };
    [sign * yaw.cos(), -sign * yaw.sin()]
}
pub(crate) fn heading(yaw: f64) -> [f64; 2] {
    [yaw.sin(), yaw.cos()]
}
/// The signed angle from `a` to `b`, the short way.
pub(crate) fn between(a: f64, b: f64) -> f64 {
    use std::f64::consts::{PI, TAU};
    (b - a + PI).rem_euclid(TAU) - PI
}
/// The ankle is this far behind the middle of the sole.
pub(crate) const BEHIND: f64 = 0.0745;
/// The most that the foot tips up on its ball, radians. That lifts the ankle by
/// 0.053 m and brings it forward by 0.181 m.
pub(crate) const TIPTOE: f64 = 1.25;

/// Height of the hips over a sole that is `aside` metres in front of them.
#[expect(
    clippy::manual_clamp,
    reason = "takes no number for 0, which clamp does not"
)]
pub(crate) fn reach(aside: f64) -> f64 {
    let d = (aside - BEHIND).max(0.).min(LEG);
    ANKLE + (LEG * LEG - d * d).sqrt()
}
/// The other way round: how far in front the sole can be when the hips are this
/// high over it.
pub(crate) fn span(tall: f64) -> f64 {
    let up = (tall - ANKLE).clamp(0., LEG);
    BEHIND + (LEG * LEG - up * up).sqrt()
}
/// Height of the hips over a sole behind them, which tips up on its ball.
#[expect(
    clippy::manual_clamp,
    reason = "takes no number for 0, which clamp does not"
)]
pub(crate) fn reach_back(aside: f64) -> f64 {
    let t = (aside / 0.4).clamp(0., 1.);
    let t = t * t * (3. - 2. * t);
    let d = (aside + BEHIND - 0.181 * t).max(0.).min(LEG);
    ANKLE + 0.053 * t + (LEG * LEG - d * d).sqrt()
}
