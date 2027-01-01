//! One person: what they want, what they are doing and what they can be asked.
use crate::{
    deck::Deck,
    effort::{Effort, Exertion, Way, Wind},
    fall::Fall,
    footing::Bed,
    habit::Habit,
    limbs::{Limbs, Manner},
    swim::{Breaks, CRAWL, EDGES, PARTS, Swim},
    water::WaterBody,
};
use oxel_ground::Location;
use oxel_systems::{
    GRAVITY,
    math::*,
    params,
    params::{Params, Part, Spec, Walk, unit},
};

/// What the player asks for. Set it whenever it changes.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq)]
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
    /// 1, and yaw and pitch of the eyes or the camera, up being positive. Set
    /// `face` as well where the body should turn with the view, as in first person.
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

params! {
    /// The body. The default is an ordinary adult in outdoor clothes. All of it may change
    /// while somebody walks.
    #[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
    pub struct Build {
        /// Their weight with clothes and boots.
        pub mass: f64 = 80., "mass" [40.0..=160., "kg", 1.];
        /// Weight that they carry on top of it.
        pub load: f64 = 0., "pack" [0.0..=60., "kg", 1.];
        /// Most that both legs push with. One leg has 0.6 of it. It decides how high they
        /// jump: 35 cm as it is.
        pub legs: f64 = 3900., "strength of the legs" [1500.0..=12e3, unit::KILONEWTON, 100.];
        /// Force forward for each kg with which they start to run.
        pub drive: f64 = 7., "push" [2.0..=30., "m/s²", 0.5];
        /// At this speed no push forward is left, or at their running speed if that is more.
        pub fades: f64 = 8., "push ends at" [3.0..=15., unit::KMH, 0.1];
        /// Their walk on firm level ground without hurry.
        pub walk: f64 = 1.6, "walking speed" [0.5..=3., unit::KMH, 0.05];
        /// Their fastest run or sprint on firm level ground.
        pub run: f64 = 5.8, "running speed" [2.0..=12., unit::KMH, 0.1];
        /// How quickly each arm goes when they swim a crawl at an easy pace.
        pub strokes: f64 = CRAWL[0], "swims, strokes" [0.2..=1.5, "1/s", 0.01];
        /// The same as hard as they can, with the key for running.
        pub strokes_run: f64 = CRAWL[1], "swims, strokes in a hurry" [0.2..=2., "1/s", 0.01];
        /// Drag of the clothes in water over that of a swimsuit.
        pub clothes: f64 = WaterBody::default().clothes, "drag of clothes in water" [1.0..=3., "", 0.02];
    }
}
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq)]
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
    pub trail: Vec3,
    pub from_yaw: f64,
    pub from_pitch: f64,
    /// How far it is on its way through the air, 0 to 1, by when it will land.
    pub gone: f64,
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
    /// The deck it stands on, and where there.
    pub deck: Option<(usize, Vec3)>,
    /// What it gave the ground in this tick: N s, and N s across the ground.
    pub given: Vec3,
    pub pressed: f64,
    /// Excess normal impulse at the heel, N s.
    #[serde(skip)]
    pub heel: f64,
}

/// A jump from the dip to the moment the feet leave.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub(crate) struct Spring {
    pub time: f64,
    pub dip: f64,
    pub push: f64,
    pub speed: f64,
}

/// Where a hand is on something that it holds.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct Touch {
    /// From the middle between the hips, in the axes of the world, m.
    pub at: Vec3,
    /// Which way the palm faces, of unit length.
    pub palm: Vec3,
    /// Direction the fingers point (unit vector), or zero to derive from heading and palm.
    pub along: Vec3,
    /// Finger closure: 0 for a light/flat hold, 1 for a closed wrap around a handle.
    pub curl: f64,
}
impl Touch {
    /// A flat or open hold at a surface point.
    pub fn new(at: Vec3, palm: Vec3) -> Self {
        Self {
            at,
            palm,
            along: [0.; 3],
            curl: 0.,
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone)]
pub struct Person {
    pub build: Build,
    /// The stature used to fit this skeleton, on foot or in the saddle.
    #[serde(skip)]
    pub stature: crate::skeleton::Stature,
    /// How the upper body moves on top of the steps.
    pub manner: Manner,
    /// How they set their feet and keep their balance.
    pub habit: Habit,
    /// How they walk beside a motorcycle.
    #[serde(skip)]
    pub leads: crate::motorcycle::Leads,
    /// How they get up after a fall.
    #[serde(skip)]
    pub gets_up: crate::fall::plan::GetsUp,
    /// How they get out from under something.
    #[serde(skip)]
    pub gets_free: crate::fall::free::GetsFree,
    /// Metabolic power limits and sprint reserve.
    pub effort: Effort,
    /// Buoyancy and hydrodynamic drag properties of the body in water.
    pub water_body: WaterBody,
    /// Trunk lean, knee bend and hand-grip posture adaptation parameters.
    pub reach: crate::pose::ReachPose,
    pub intent: Intent,
    /// Metres per second squared, straight down.
    pub gravity: f64,
    /// Velocity of the air at the height of the chest, and its density in kg/m³.
    pub wind: Vec3,
    pub air: f64,
    /// Where the hands hold something, the left and the right one. None lets an arm swing.
    pub hands: [Option<Touch>; 2],
    /// Horizontal hand effort exerted on a tool or bench in world `[x, z]`, N.
    pub brace: [f64; 2],
    /// To lift something in the next tick: how far the hips are to go down, m, and how far
    /// the straight back bows, rad. Gone after that tick.
    #[serde(skip)]
    pub heave: Option<[f64; 2]>,
    /// Desired landing places for the next tick when closing a step
    /// into a working stance. The boot on the ground still bears weight.
    #[serde(skip)]
    pub stance: Option<[Location; 2]>,
    /// Shovel held in the hands, relative to the hips, when using one.
    pub shovel: Option<crate::skeleton::Placed>,
    /// Signed [min, max] relative hip yaw while carrying, in radians. Unset for free turning.
    pub hip_turn: Option<[f64; 2]>,
    /// What else there is to stand on near this person.
    pub decks: Vec<Deck>,
    /// The first of four numbers that tell the prints of this person from those
    /// of others and from wheels: heel and toes, left and right.
    pub prints: usize,

    /// Smoothly filtered horizontal brace force for torso lean and knee bend, N.
    pub(crate) brace_now: [f64; 2],
    /// How far they are in the posture of [`Self::heave`], 0 to 1, and its bow, with the rate
    /// of each.
    #[serde(skip)]
    pub(crate) heaves: [[f64; 2]; 2],
    /// For how long they have been off their feet, s.
    #[serde(skip)]
    pub(crate) down: f64,
    /// How far each hand is on its way to what it holds, 0 to 1, and where that is or was.
    pub(crate) grasps: [(f64, Touch); 2],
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
    /// A hand on the lip of a high step.
    #[serde(skip)]
    pub(crate) mount: Option<crate::climb::Mount>,
    /// How far the roof above makes them stoop.
    #[serde(skip)]
    pub(crate) roof: f64,
    pub(crate) jumped: bool,
    /// Seconds since they last wanted to jump and could not yet.
    pub(crate) asked: f64,
    /// Every step goes in up to the knee.
    pub(crate) wades: bool,
    /// Seconds for which something that is no floor has carried them.
    pub(crate) perched: f64,
    /// Seconds for which something has kept them from going on, at most 0.6.
    pub(crate) held: f64,
    #[serde(skip)]
    pub(crate) prep: crate::step::Preparation,
    #[serde(with = "crate::fall::old")]
    pub(crate) fall: Option<Box<Fall>>,
    #[serde(skip)]
    pub(crate) printed: Vec<crate::fall::Print>,
    #[serde(skip)]
    pub(crate) following_fall: bool,
    #[serde(skip)]
    pub(crate) muscle_work: f64,
    #[serde(skip)]
    pub(crate) last: Option<Box<crate::fall::Stride>>,
    /// Metres by which the weight is out of the reach of the feet.
    pub(crate) sway: [f64; 2],
    /// Acceleration of late, for the lean of the trunk.
    pub(crate) pull: [f64; 2],
    pub(crate) wind_left: Wind,
    #[serde(skip)]
    pub(crate) exertion: Exertion,
    /// Speed over the ground that is wanted now, and by how much the steps of late
    /// went beyond it.
    pub(crate) wish: [f64; 2],
    pub(crate) drift: [f64; 2],
    /// Slowly followed grade of the way and the drag on it.
    pub(crate) way: Way,
    pub(crate) wet: Wet,
    pub(crate) swim: Swim,
    pub(crate) placed: bool,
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
    // At most an exit, a submerged stroke and an entry per boot in
    // one swing. These are reports, never part of the next step.
    #[serde(skip)]
    pub(crate) boot_water: [Option<BootWater>; 6],
    /// Where the trunk enters the surface in this tick.
    #[serde(skip)]
    pub(crate) body_entry: Breaks,
    /// Vertical water-entry impulse (N s), impact energy (J) and footprint area (m²)
    /// accumulated in this tick for surface ring waves and foam.
    #[serde(skip)]
    pub(crate) plunge: [f64; 3],
    pub(crate) ticks: u32,
    /// Length of the last tick, s.
    pub(crate) span: f64,
    /// How well the soles hold, as friction.
    pub(crate) hold: f64,
    /// The share of that which [`Person::brace`] has used up in this tick.
    pub(crate) leant: f64,
    /// Offset of the weight that wind and current ask for, m.
    pub(crate) tip: [f64; 2],
    /// Work in J on the ground during the last `gone` steps, and N of drag in water.
    pub(crate) crushed: f64,
    /// What the ground took of the last two steps, J.
    #[serde(skip)]
    pub(crate) took: Option<[f64; 2]>,
    pub(crate) gone: f64,
    pub(crate) wading: f64,
    /// Horizontal N s that the water has to get.
    pub(crate) stirred: Vec3,
    /// Where the body itself touched the ground: place, normal, N s on the ground.
    pub(crate) laid: Option<(Vec3, Vec3, Vec3)>,
    /// The moment that goes with it about that place, N m s. Nothing is left of it after a
    /// tick.
    #[serde(skip)]
    pub(crate) laid_turn: Vec3,
    pub(crate) books: Books,
    pub(crate) limbs: Limbs,
    /// Neither foot was on the ground at the end of the last step of time.
    pub(crate) airborne: bool,
    /// Extra coat mass (kg), first moment (kg m) and added inertia (kg m²) about the hips
    /// in the person's own facing axes (+X left, +Y up, +Z ahead).
    pub(crate) coat_kg: f64,
    pub(crate) coat_first: Vec3,
    pub(crate) coat_inertia: Vec3,
}

/// The water around the body in this tick.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Wet {
    /// Elevation of the surface over the origin. Meaningless without depth.
    pub top: f64,
    pub depth: f64,
    pub flow: [f64; 2],
}

/// A level boot can enter or leave through the side of a puddle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootMotion {
    Enter,
    Leave,
    Stride,
}

/// A boot crossing the surface, or passing the middle of its swing
/// below it. A submerged stroke pushes a wave without breaking the seal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BootWater {
    /// Which sole and how many seconds into the last step.
    pub foot: usize,
    pub when: f64,
    /// Place on the free surface, directly above a submerged stroke.
    pub at: Location,
    /// Horizontal velocity relative to the flow, m/s. The vertical
    /// component is the rate of separation from the local waterline.
    pub velocity: Vec3,
    /// Area projected across that flow, m², and water depth, m.
    pub area: f64,
    pub depth: f64,
    /// How fast the water rises that a boot throws up as it comes in, m/s. It goes out as
    /// steeply as it goes up, see [`Sole::spray`].
    pub spray: f64,
    pub motion: BootMotion,
}

/// What a sole does, for sounds, films and measurements.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sole {
    /// Middle of its lower side.
    pub at: Location,
    pub yaw: f64,
    /// On the ground. Push, sinkage and slip are zero in the air.
    pub down: bool,
    /// On a deck, whatever the ground below that is.
    pub deck: bool,
    /// Force of the ground on it, N.
    pub push: Vec3,
    /// Depth below the surface, m, and speed over it, m/s.
    pub sunk: f64,
    pub slip: f64,
    /// Speed down through the surface, weighted by entrained air, m/s.
    pub entry_speed: f64,
    /// Upward component of the two jets, m/s, and projected area
    /// of the boot that threw them, m². Both zero without spray.
    pub spray: f64,
    pub area: f64,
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
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct Books {
    /// Impulse from the feet and supporting hands, water, wind and weight, N s.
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

/// What of a person can be turned in the menu.
impl Params for Person {
    fn params(&mut self, to: &mut Walk<'_>) {
        static GROUP: Spec = Spec::new("", "");
        to.group("body", |to| {
            self.build.walk(&Build::default(), &GROUP, to);
            self.stature
                .walk(&crate::skeleton::Stature::default(), &GROUP, to);
        });
        to.group("steps", |to| {
            self.habit.walk(&Habit::default(), &GROUP, to);
        });
        to.group("beside a motorcycle", |to| {
            self.leads
                .walk(&crate::motorcycle::Leads::default(), &GROUP, to);
        });
        to.group("getting up", |to| {
            self.gets_up
                .walk(&crate::fall::plan::GetsUp::default(), &GROUP, to);
        });
        to.group("getting free", |to| {
            self.gets_free
                .walk(&crate::fall::free::GetsFree::default(), &GROUP, to);
        });
        to.group("posture", |to| {
            self.manner.walk(&Manner::default(), &GROUP, to);
        });
        to.group("effort", |to| {
            self.effort.walk(&Effort::default(), &GROUP, to);
        });
        to.group("water", |to| {
            self.water_body.walk(&WaterBody::default(), &GROUP, to);
        });
        to.group("reach", |to| {
            self.reach
                .walk(&crate::pose::ReachPose::default(), &GROUP, to);
        });
    }
}
impl Person {
    /// Somebody who stands at a place and faces `yaw`. Their height is found when
    /// they first meet the ground.
    pub fn new(at: Location, yaw: f64) -> Self {
        let mut person = Self {
            build: Build::default(),
            stature: crate::skeleton::Stature::default(),
            manner: Manner::default(),
            habit: Habit::default(),
            leads: Default::default(),
            gets_up: Default::default(),
            gets_free: Default::default(),
            effort: Effort::default(),
            water_body: WaterBody::default(),
            reach: crate::pose::ReachPose::default(),
            intent: Intent::default(),
            gravity: GRAVITY,
            wind: [0.; 3],
            air: 1.225,
            hands: [None; 2],
            brace: [0.; 2],
            heave: None,
            stance: None,
            shovel: None,
            hip_turn: None,
            decks: Vec::new(),
            prints: 1000,
            brace_now: [0.; 2],
            heaves: [[0.; 2]; 2],
            down: 0.,
            grasps: [(0., Touch::default()); 2],
            origin: at,
            hip: [0., STAND, 0.],
            velocity: [0.; 3],
            yaw,
            feet: [Foot::default(); 2],
            run: false,
            phase: 0.,
            spring: None,
            mount: None,
            roof: 0.,
            jumped: false,
            asked: f64::INFINITY,
            wades: false,
            perched: 0.,
            held: 0.,
            prep: Default::default(),
            fall: None,
            printed: Vec::new(),
            following_fall: false,
            muscle_work: 0.,
            last: None,
            sway: [0.; 2],
            pull: [0.; 2],
            wind_left: Wind::default(),
            exertion: Exertion::default(),
            wish: [0.; 2],
            drift: [0.; 2],
            way: Way {
                weight: 1.,
                ..Way::default()
            },
            wet: Wet::default(),
            swim: Swim::default(),
            placed: false,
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
            boot_water: [None; 6],
            body_entry: Breaks::default(),
            plunge: [0.; 3],
            ticks: 0,
            span: 0.,
            hold: 0.7,
            leant: 0.,
            tip: [0.; 2],
            crushed: 0.,
            took: None,
            gone: 0.,
            wading: 0.,
            stirred: [0.; 3],
            laid: None,
            laid_turn: [0.; 3],
            books: Books::default(),
            limbs: Limbs::default(),
            airborne: false,
            coat_kg: 0.,
            coat_first: [0.; 3],
            coat_inertia: [0.; 3],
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
                    self.hip[0] + 0.5 * self.habit.beside * out[0],
                    self.hip[1] - STAND,
                    self.hip[2] + 0.5 * self.habit.beside * out[1],
                ],
                yaw: self.yaw
                    + if i == 0 {
                        self.habit.toe_out
                    } else {
                        -self.habit.toe_out
                    },
                normal: Y,
                down: true,
                time: 1.,
                ..Foot::default()
            };
        }
    }
    /// Shift a predicted pose toward an authoritative one without restarting
    /// the gait or losing the current foot placements relative to the hips.
    pub fn correct_pose(&mut self, by: Vec3, yaw: f64, velocity: Vec3) {
        self.origin = self.origin.translated(by);
        self.yaw = yaw;
        self.velocity = velocity;
    }

    /// Put this person somewhere else, at rest.
    pub fn relocate(&mut self, at: Location, yaw: f64) {
        let old = std::mem::replace(self, Self::new(at, yaw));
        (self.build, self.manner, self.habit) = (old.build, old.manner, old.habit);
        (self.leads, self.gets_up) = (old.leads, old.gets_up);
        self.gets_free = old.gets_free;
        self.gravity = old.gravity;
        self.stature = old.stature;
        (self.wind, self.air) = (old.wind, old.air);
        self.decks = old.decks;
        self.prints = old.prints;
        self.wind_left = old.wind_left;
        self.exertion = old.exertion;
        self.idle = old.idle;
        self.books = old.books;
    }

    /// Release this person already in motion (e.g. falling overboard or off a deck)
    /// without snapping them to the ground or water surface.
    pub fn release(&mut self, at: Location, yaw: f64, velocity: Vec3, turn: Quat, spin: Vec3) {
        let tuning = (self.effort, self.water_body, self.reach);
        let coat = (self.coat_kg, self.coat_first, self.coat_inertia);
        self.relocate(at, yaw);
        (self.effort, self.water_body, self.reach) = tuning;
        (self.coat_kg, self.coat_first, self.coat_inertia) = coat;
        self.placed = true;
        self.hip = [0.; 3];
        self.plant();
        self.velocity = velocity;
        self.fall = Some(Box::new(Fall::free(turn, spin, yaw)));
        self.books.falls += 1;
        for f in &mut self.feet {
            f.down = false;
        }
        self.body_entry = Breaks::dry();
    }

    /// Release a rider in the complete displayed pose. Use world axes,
    /// with linear velocity at the pelvis in m/s and angular velocity in rad/s.
    pub fn release_pose(&mut self, pose: &crate::skeleton::Pose, velocity: Vec3, spin: Vec3) {
        use crate::skeleton::Joint;
        let root = pose.joints[Joint::Pelvis as usize];
        // Fit a horizontal yaw to both axes. Looking at the nose
        // alone would reverse the heading as it dips through vertical
        // over a handlebar or a gunwale.
        let [fx, _, fz] = rotate(root.turn, Z);
        let [lx, _, lz] = rotate(root.turn, X);
        let (sin, cos) = (fx - lz, fz + lx);
        let yaw = if sin.hypot(cos) > 1e-6 {
            sin.atan2(cos)
        } else {
            self.yaw
        };
        self.release(
            pose.place.translated(root.at),
            yaw,
            velocity,
            root.turn,
            spin,
        );
        self.fall = Some(Box::new(Fall::from_pose(pose, spin, yaw)));
        for (foot, joint) in self.feet.iter_mut().zip([Joint::FootL, Joint::FootR]) {
            let boot = pose.joints[joint as usize];
            let sole = rotate(boot.turn, [0., -ANKLE, BEHIND]);
            foot.at = add(sub(boot.at, root.at), sole);
        }
    }

    /// The hands go to what they hold, and back.
    pub(crate) fn grasp(&mut self, dt: f64, ahead: f64) {
        let mut hands = self.hands;
        if let Some((i, touch)) = self.helping_hand(ahead) {
            hands[i] = Some(touch);
        }
        for (hold, (share, touch)) in hands.iter().zip(&mut self.grasps) {
            let to = f64::from(u8::from(hold.is_some()));
            *share += (to - *share).clamp(-dt / GRASP, dt / GRASP);
            *touch = hold.unwrap_or(*touch);
        }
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
        self.build.mass + self.build.load + self.coat_kg
    }
    /// Set what sticks to this person's clothes and boots: mass in kg, first moment in kg m
    /// and added moments of inertia in kg m² about the hips in person axes (+X left, +Y up, +Z ahead).
    pub fn wear(&mut self, kg: f64, first: Vec3, inertia: Vec3) {
        let (kg, first, inertia) = if kg > 0. {
            (kg, first, inertia)
        } else {
            (0., [0.; 3], [0.; 3])
        };
        let changed = (kg - self.coat_kg).abs() > 1e-4
            || norm(sub(first, self.coat_first)) > 1e-4
            || norm(sub(inertia, self.coat_inertia)) > 1e-4;
        (self.coat_kg, self.coat_first, self.coat_inertia) = (kg, first, inertia);
        if changed {
            self.still = 0.;
        }
    }
    /// Observe the run button before a load in the hands can suppress
    /// running. A tap can start and end between two samples.
    pub fn run_button(&mut self, held: bool, tapped: bool) {
        self.exertion
            .button(held, tapped, self.idle, &self.effort.tires);
    }

    /// The requested pace can be sent even if a short release of Shift was missed.
    pub fn run_mode(&self) -> crate::effort::Run {
        self.exertion.mode()
    }

    /// Accept the pace already chosen by a remote player.
    pub fn request_run(&mut self, mode: crate::effort::Run) {
        self.exertion.request(mode);
        self.intent.run = mode != crate::effort::Run::Walk;
    }

    /// 1 fresh, 0 spent. Limited by both the short burst and lasting fatigue.
    pub fn stamina(&self) -> f64 {
        1. - self.exertion.fatigue(self.wind_left)
    }
    /// Metabolic power of the last seconds, W per kg.
    pub fn power(&self) -> f64 {
        self.wind_left.power
    }
    pub fn crouches(&self) -> bool {
        self.limbs.crouches() > 0.5
    }
    pub fn runs(&self) -> bool {
        self.run
    }
    pub fn lies(&self) -> bool {
        self.fall.is_some()
    }
    /// They have tried to get up for a while and are still down.
    pub fn stuck(&self) -> bool {
        self.lies() && !self.swims() && self.down > self.gets_free.asks
    }
    /// How far down their hips are to lift something, m, and how far the back bows, rad.
    pub fn heaving(&self) -> Option<[f64; 2]> {
        let [[share, _], [bow, _]] = self.heaves;
        (share > 0.02).then(|| [SQUAT * self.limbs.stoop[0], bow])
    }
    /// Whether somebody who fell is on the way up again.
    pub fn rises(&self) -> bool {
        self.fall.as_ref().is_some_and(|f| f.rises())
    }
    pub fn swims(&self) -> bool {
        self.floating && self.fall.as_ref().is_none_or(|f| f.supported())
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
    /// Motion through the water during the last step, in substep order.
    pub fn boot_water(&self) -> impl Iterator<Item = &BootWater> {
        self.boot_water.iter().flatten()
    }
    /// The left and the right sole.
    pub fn soles(&self) -> [Sole; 2] {
        std::array::from_fn(|i| {
            let f = &self.feet[i];
            let b = &self.breaks[i + 2];
            let (spray, area) = if b.thrown > 0. {
                let radius = b.wide / b.thrown;
                (
                    b.up / b.thrown * std::f64::consts::FRAC_1_SQRT_2,
                    std::f64::consts::PI * radius * radius,
                )
            } else {
                (0., 0.)
            };
            Sole {
                entry_speed: if b.air > 0. {
                    (-b.left[1][1] / b.air).max(0.)
                } else {
                    0.
                },
                spray,
                area,
                at: self.origin.translated(f.at),
                yaw: f.yaw,
                down: f.down,
                deck: f.deck.is_some(),
                push: if f.down { f.push } else { [0.; 3] },
                sunk: if f.down { f.sink } else { 0. },
                slip: if f.down { norm(f.slip) } else { 0. },
            }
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
    /// The push along the ground that their feet can hold against for so many s, N s.
    pub fn withstands(&self, long: f64) -> f64 {
        if self.grounded() && !self.lies() {
            self.hold * self.mass() * self.gravity * long
        } else {
            0.
        }
    }
    /// Lean against a push, in N s, that comes over so many s. What they stand on gets as
    /// much of it as the feet hold, and all that presses down. The answer is the rest.
    pub fn brace(&mut self, push: Vec3, long: f64) -> Vec3 {
        let [x, y, z] = push;
        // What presses them down holds their feet as well.
        let most = self.withstands(long) + self.hold * (-y).max(0.);
        if self.withstands(long) <= 0. {
            return push;
        }
        let share = (most / x.hypot(z).max(1e-9)).min(1.);
        let held = [x * share, y.min(0.), z * share];
        let down = self.feet.iter().filter(|f| f.down).count();
        let each = scale(held, 1. / down as f64);
        let now = (self.span / long).min(1.);
        self.leant = (self.leant + share * norm([x, 0., z]) / most).min(1.);
        for f in self.feet.iter_mut().filter(|f| f.down) {
            match f.deck {
                Some((d, _)) => self.decks[d].push(f.at, each, self.origin, 0.),
                // The ground feels it as the load that it is for all of that time.
                None => {
                    f.given = add(f.given, scale(each, now));
                    f.pressed -= each[1] * now;
                }
            }
        }
        self.still = 0.;
        self.books.feet = sub(self.books.feet, held);
        sub(push, held)
    }
    /// A blow, in N s at a height over the hips. It can knock the person over. What only
    /// stops their own way does not, nor what pushes back when they walk against it: they
    /// see it and brace.
    pub fn shove(&mut self, impulse: Vec3, height: f64) {
        self.knock(impulse, cross([0., height, 0.], impulse), height);
    }

    pub(crate) fn knock(&mut self, impulse: Vec3, moment: Vec3, height: f64) {
        if self.stands() && self.keeps_footing(impulse, height) {
            return;
        }
        if !self.lies() {
            let from = self.hips();
            self.topple();
            let shift = self.hips().relative_to(from);
            self.hit_at_hips(impulse, sub(moment, cross(shift, impulse)));
        } else {
            self.hit_at_hips(impulse, moment);
        }
    }

    /// Whether their legs carry them, if only just again after a fall.
    pub(crate) fn stands(&self) -> bool {
        self.fall
            .as_ref()
            .is_none_or(|f| f.supported() && !self.floating)
    }

    /// Take a blow with the legs, unless it knocks them over.
    pub(crate) fn keeps_footing(&mut self, impulse: Vec3, height: f64) -> bool {
        self.still = 0.;
        let more = scale(impulse, 1. / self.mass());
        let own = sub(self.velocity, self.carried);
        let fast = more[0].hypot(more[2]);
        if fast > 0. {
            let way = [more[0] / fast, more[2] / fast];
            let against = |v: [f64; 2]| -(v[0] * way[0] + v[1] * way[1]).min(0.);
            let braced = against([own[0], own[2]]) + against(self.wish);
            let leant = self.habit.braces * self.span;
            let added = (fast - braced - leant).max(0.);
            let turn = (self.gravity.max(0.5) / STAND).sqrt();
            let tips = self.habit.caught * added * (1. + height / STAND) / turn;
            let sway = [self.sway[0] + tips * way[0], self.sway[1] + tips * way[1]];
            if self.placed && !self.floating && sway[0].hypot(sway[1]) > self.habit.lost {
                return false;
            }
            self.sway = sway;
        }
        self.velocity = add(self.velocity, more);
        true
    }
}

/// Height of the hips over the soles of somebody who stands at ease.
pub(crate) const STAND: f64 = 0.95;
/// How far down the hips go in a full crouch, m. Whoever squats to lift goes deeper.
pub(crate) const SQUAT: f64 = 0.34;
/// Longest distance from hip to ankle, and the ankle over the sole.
pub(crate) const LEG: f64 = 0.867;
/// The same with the knee bent as far as people do on a high step.
pub(crate) const FOLDED: f64 = 0.366;
pub(crate) const ANKLE: f64 = oxel_systems::person::ANKLE[1];
/// Half the distance between the feet across the way.
pub(crate) const HALF: f64 = 0.066;

/// Seconds that a hand takes to a thing.
const GRASP: f64 = 0.2;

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
pub(crate) const BEHIND: f64 = oxel_systems::person::boot::BEHIND;
/// The most that the foot tips up on its ball, radians. That lifts the ankle by
/// 0.053 m and brings it forward by 0.181 m.
pub(crate) const TIPTOE: f64 = 1.25;

/// The ankle over the middle of a flat sole that tips up on its ball, or on its heel when
/// `pitch` is negative: metres up, and ahead.
pub(crate) fn ankle_over(pitch: f64) -> [f64; 2] {
    // From the ankle of the skeleton down to the sole, and to the ball and the heel.
    const BALL: f64 = 0.127;
    const HEEL: f64 = -0.060;
    let pivot = if pitch > 0. { BALL } else { HEEL };
    let (sin, cos) = pitch.sin_cos();
    [
        ANKLE * cos + pivot * sin,
        pivot - BEHIND + ANKLE * sin - pivot * cos,
    ]
}

/// How a foot far in front comes down on its heel with the toes 20 degrees up: the ankle
/// is farther back and higher than over a flat sole, m.
const HEEL_FIRST: [f64; 2] = [0.038, 0.015];
fn heel_first(aside: f64) -> [f64; 2] {
    let t = (aside / 0.4).clamp(0., 1.);
    HEEL_FIRST.map(|v| v * t * t * (3. - 2. * t))
}
/// Height of the hips over a sole that is `aside` metres in front of them.
#[expect(
    clippy::manual_clamp,
    reason = "takes no number for 0, which clamp does not"
)]
pub(crate) fn reach(aside: f64) -> f64 {
    let [back, up] = heel_first(aside);
    let d = (aside - BEHIND - back).max(0.).min(LEG);
    ANKLE + up + (LEG * LEG - d * d).sqrt()
}
/// The other way round: how far in front the sole can be when the hips are this
/// high over it.
pub(crate) fn span(tall: f64) -> f64 {
    let far = |[back, up]: [f64; 2]| {
        let up = (tall - ANKLE - up).clamp(0., LEG);
        BEHIND + back + (LEG * LEG - up * up).sqrt()
    };
    far(heel_first(far([0.; 2])))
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
/// Which way a sole tips under a leg that is too short: 1 onto the ball, and -1 onto the heel
/// for a foot that comes down on it.
pub(crate) fn tips_toward(pitch: f64) -> f64 {
    (20. * (pitch + 0.1)).clamp(-1., 1.)
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_ground::{Column, Domain};

    #[test]
    fn a_rider_leaves_the_saddle_at_the_pelvis_with_its_velocity() {
        use crate::skeleton::Joint;
        let mut rider = Person::new(Location::new(10., 4., -30.), 1.2);
        rider.stature.height = 1.92;
        let mut pose = rider.shown().pose();
        let offset = [1., 3., -0.4];
        pose.place = pose.place.translated(offset);
        for j in &mut pose.joints {
            j.at = sub(j.at, offset);
        }
        let root = pose.joints[Joint::Pelvis as usize];
        let at = pose.place.translated(root.at);
        let (velocity, spin) = ([8., 2., -6.], [1., -2., 3.]);
        rider.release_pose(&pose, velocity, spin);
        assert_eq!(rider.hips(), at);
        assert_eq!(rider.stature.height, 1.92);
        assert_eq!(rider.velocity(), velocity);
        assert_eq!(rider.tumbles(), Some((root.turn, spin)));
        assert!(rider.lies() && !rider.grounded());
        assert_eq!(rider.books().falls, 1);
        for (foot, j) in rider.soles().iter().zip([Joint::FootL, Joint::FootR]) {
            let boot = pose.joints[j as usize];
            let tip = add(boot.at, rotate(boot.turn, [0., -ANKLE, BEHIND]));
            assert!(norm(foot.at.relative_to(pose.place.translated(tip))) < 1e-8);
        }
    }

    #[test]
    fn release_starts_with_trailing_feet_and_the_given_tilt() {
        let mut person = Person::new(Location::ZERO, 0.);
        let tilt = turn(X, 1.);
        person.release(Location::ZERO, 0., [0.; 3], tilt, [0.; 3]);
        let saved = crate::state::encode(&person).unwrap();
        let person = crate::state::decode(&saved).unwrap();
        assert_eq!(person.body_entry, Breaks::dry());
        assert_eq!(person.tumbles(), Some((tilt, [0.; 3])));
        let pose = person.shown().pose();
        for ankle in [crate::skeleton::Joint::FootL, crate::skeleton::Joint::FootR] {
            assert!(inverse(tilt, pose.joints[ankle as usize].at)[1] < -0.8);
        }
        assert!(
            person
                .feet
                .iter()
                .all(|f| !f.down && f.at[1] < person.hip[1])
        );
    }

    #[test]
    fn coat_weight_increases_mass_inertia_sinkage_and_lean() {
        let mud = |_: [f64; 2]| Column {
            soil: [0., 0., 0., 0.5],
            moisture: 0.9,
            ..Column::default()
        };
        let mut world_clean = Domain::new_empty(mud);
        let mut world_muddy = Domain::new_empty(mud);
        let mut clean = Person::new(Location::ZERO, 0.);
        let mut muddy = Person::new(Location::ZERO, 0.);
        muddy.wear(20., [4., -10., 0.], [6., 2., 6.]);
        assert!((muddy.mass() - (clean.mass() + 20.)).abs() < 1e-9);
        assert!(muddy.inertia()[0] > clean.inertia()[0] + 5.);
        for _ in 0..30 {
            world_clean.step_with(1. / 60., Location::ZERO, |g, o, dt| clean.meet(g, o, dt));
            world_muddy.step_with(1. / 60., Location::ZERO, |g, o, dt| muddy.meet(g, o, dt));
        }
        assert!(
            muddy.soles()[0].sunk > clean.soles()[0].sunk,
            "mud-laden person should sink deeper: clean={}, muddy={}",
            clean.soles()[0].sunk,
            muddy.soles()[0].sunk
        );
        assert!(
            muddy.tip[0].abs() > clean.tip[0].abs() + 0.02,
            "asymmetric coat should shift balance tip: clean={:?}, muddy={:?}",
            clean.tip,
            muddy.tip
        );
    }
}
