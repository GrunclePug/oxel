//! What can be tuned on the landing craft while it runs.
use crate::{
    Controls,
    designs::{INCH, PIN, RPM},
    hull,
    prop::Law,
    vessel::{GEARS, Vessel},
};
use glam::{DVec3, dvec3};
use oxel_ground::{
    burn::piston::Make,
    systems::{params, params::unit},
};

params! {
    /// Everything on the boat that has a name in the menu.
    #[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
    pub struct Tuning {
        /// All outboards are alike.
        pub engine: Engine = Engine::default(), "engine";
        /// All propellers are alike.
        pub propeller: Propeller = Propeller::default(), "propeller";
        /// How the outboards hang on the transom.
        pub mount: Mount = Mount::default(), "mount";
        /// Weight and drag of the boat without what stands on it.
        pub hull: Hull = Hull::default(), "hull";
        /// How wheel, levers and tilt answer the hands.
        pub helm: Helm = Helm::default(), "helm";
        /// What the hull slides on when it runs ashore.
        pub slip: Slip = Slip::default(), "slipway";
        /// When the hull and its patch of water may stop stepping.
        pub sleep: Sleep = Sleep::default(), "sleep";
        /// How the sums are done.
        pub steps: Steps = Steps::default(), "steps";
    }
}
params! {
    /// The outboards. As they are made they are two F150 of Yamaha.
    #[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
    pub struct Engine {
        /// Of all engines together at their propellers, at the rated speed. 100 kW are 134
        /// hp. More power comes from larger engines, and then from more of them.
        pub total: f64 = 2. * MADE, "total power" [10e3..=10e6, unit::KILOWATT];
        /// Outboards on the transom, side by side. More hang there when so many cannot give
        /// the total power.
        pub number: usize = 2, "number" [1.0..=MOST as f64, "", 1.];
        /// The most that one engine gives. 450 kW, 600 hp, are those of the strongest
        /// outboard that is sold. Only once six hang there do they give more, and then
        /// they look no larger.
        pub most: f64 = 450e3, "largest engine" [20e3..=2e6, unit::KILOWATT];
        /// Turns of the engine at which it gives that power.
        pub rated: f64 = 5500. * RPM, "rated speed" [1000. * RPM..=12e3 * RPM, unit::RPM, 100. * RPM];
        /// The engine never turns faster than this.
        pub limit: f64 = 6200. * RPM, "speed limit" [1000. * RPM..=15e3 * RPM, unit::RPM, 100. * RPM];
        /// Turns of the engine out of gear and with the lever in the middle.
        pub idle: f64 = 700. * RPM, "idle speed" [400. * RPM..=2000. * RPM, unit::RPM, 10. * RPM];
        /// Turns of the engine for one of the propeller.
        pub ratio: f64 = 2., "gear ratio" [0.5..=6., "", 0.05];
        /// Share of the torque that comes through the gear, by assumption.
        pub gears: f64 = GEARS, "gear efficiency" [0.5..=1., unit::PERCENT, 0.01];
        /// Drag of the oil in the gearcase on a shaft that nothing drives, by
        /// assumption. It stops one in the air within ten seconds.
        pub oil: f64 = 2., "drag of the oil" [0.0..=100., "N m", 0.1];
        /// In the hub, where cooling water has joined it, by assumption. Hotter gas
        /// takes more room behind the blades.
        pub exhaust: f64 = unit::celsius(80.), "exhaust temperature" [unit::celsius(5.)..=unit::celsius(930.), unit::CELSIUS, 5.];
    }
}
params! {
    /// A propeller of the Wageningen B-series.
    #[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
    pub struct Propeller {
        /// Diameter and pitch grow with the power, or a stronger engine would only
        /// reach its speed limit sooner.
        pub grows: bool = true, "grows with the power";
        /// How much the diameter grows with the power, as an exponent. What a propeller takes
        /// at one speed goes with the fifth power of its size.
        pub wider: f64 = 0.2, "growth of the diameter" [0.0..=0.5, "", 0.01];
        /// How much the pitch grows with the power, as an exponent. A boat with more power
        /// goes faster, and would leave blades of the same shape without a bite.
        pub longer: f64 = 0.35, "growth of the pitch" [0.0..=0.6, "", 0.01];
        /// From tip to tip, before it grows.
        pub diameter: f64 = 15.25 * INCH, "diameter" [0.15..=1.5, unit::CENTIMETRE, 0.01];
        /// The way that one turn would take it through something solid, before it grows.
        /// 17 inches keep the engines just under their limit.
        pub pitch: f64 = 17. * INCH, "pitch" [0.1..=2., unit::CENTIMETRE, 0.01];
        /// How many each propeller has.
        pub blades: usize = 3, "blades" [3.0..=7., "", 1.];
        /// Area of the blades over that of the circle they sweep.
        pub area: f64 = 0.65, "blade area" [0.3..=1.1, unit::PERCENT, 0.01];
        /// The way that the blades take over the top. Torques of two that turn apart cancel.
        pub turning: Turning = Turning::Outwards, "turning";
        /// How its blades push, stall and draw air.
        pub law: Law = Law::default(), "blades in the water";
    }
}
params! {
    /// Seen from behind, over the top.
    #[derive(serde::Serialize, serde::Deserialize, Debug)]
    pub enum Turning {
        Outwards = "outwards",
        Inwards = "inwards",
        Alike = "both clockwise",
    }
}
params! {
    /// How an outboard hangs on the transom, and what it weighs there.
    #[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
    pub struct Mount {
        /// Under way. Swung out, the propellers lift the bow, swung in, they press it down.
        pub trim: f64 = 3. * unit::DEGREE.one, "trim" [LOWEST_TRIM..=30. * unit::DEGREE.one, unit::DEGREE, 0.5 * unit::DEGREE.one];
        /// Of the plate over the propeller, below the keel.
        pub depth: f64 = 0., "depth" [-0.4..=1., unit::CENTIMETRE, 0.01];
        /// Of the pin that the leg swings on, over the keel.
        pub pin: f64 = 0.55, "height of the pin" [0.1..=1.5, unit::CENTIMETRE, 0.01];
        /// Behind the transom, on a bracket that floats, so that they can swing all the way
        /// up.
        pub back: f64 = 0.5, "set back" [0.0..=2., unit::CENTIMETRE, 0.01];
        /// Between the outermost two. They stand further apart where they would touch.
        pub apart: f64 = 1.1, "apart" [0.0..=6., unit::CENTIMETRE, 0.05];
        /// Free at least between two propellers or two cowlings.
        pub gap: f64 = 0.02, "gap" [0.0..=1., unit::CENTIMETRE, 0.01];
        /// Of one outboard of 110 kW. It keeps the leg down when the ground kicks it up.
        pub weight: f64 = 230., "weight" [20.0..=2000., "kg", 5.];
        /// How much the weight grows with the power, as an exponent, and with it the size of
        /// the cowling. So 450 kW weigh 570 kg, as the V12 of Mercury does (2021), and
        /// 37 kW weigh 113 kg, as the F50 of Yamaha does.
        pub heavier: f64 = 0.65, "growth of the weight" [0.0..=1., "", 0.01];
        /// From the pin that the leg swings on, aft to its centre of mass.
        pub lever: f64 = 0.35, "lever" [0.05..=1., unit::CENTIMETRE, 0.01];
        /// About that pin, for 110 kW like the lever.
        pub inertia: f64 = 60., "inertia" [5.0..=2000., "kg m²", 1.];
        /// Of the shock absorber that lets a kicked leg down.
        pub damper: f64 = 400., "damper" [0.0..=10e3, "N m s", 10.];
        /// Opening above the water through which exhaust leaves while it is less than the
        /// water holds back in the hub, for 110 kW. An idling engine leaves the water clear.
        pub relief: f64 = 2e-4, "idle exhaust" [0.0..=0.02, "m²", 1e-5];
        /// Of a gearcase over its frontal area: a streamlined body with the blunt end that
        /// the exhaust leaves through (Hoerner 1965).
        pub case: f64 = 0.2, "drag of the gearcase" [0.0..=2., "", 0.01];
        /// Of a strut that pierces the surface, over its thickness squared (Hoerner 1965).
        pub spray: f64 = 0.24, "drag of its spray" [0.0..=2., "", 0.01];
    }
}
params! {
    /// The hull without what stands on it.
    #[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
    pub struct Hull {
        /// Of the boat without its engines.
        pub mass: f64 = 3240., "mass without engines" [500.0..=20e3, "kg", 50.];
        /// Of the centre of that mass over the keel.
        pub height: f64 = 0.66, "centre without engines, height" [0.0..=3., unit::CENTIMETRE, 0.01];
        /// Of the centre of that mass before the transom.
        pub ahead: f64 = 3.68, "centre without engines, ahead" [1.0..=8., unit::CENTIMETRE, 0.05];
        /// How much of what larger or more engines weigh beyond the two that the boat is made
        /// with counts for the hull. Turn down to compare engines at equal displacement.
        pub burden: f64 = 1., "burden of larger engines" [0.0..=1., unit::PERCENT, 0.05];
        /// Ballast in the bow holds this share of what larger engines weigh aft of the centre.
        /// It never weighs more than they do beyond the two that the boat is made with.
        /// Without it five of 440 kW press the stern under.
        pub ballast: f64 = 1., "ballast against the engines" [0.0..=1.5, unit::PERCENT, 0.05];
        /// Of that ballast before the transom.
        pub bow: f64 = 9.2, "ballast, ahead" [4.0..=9.5, unit::CENTIMETRE, 0.05];
        /// Of that ballast over the keel. High up it would throw a fast boat over in a turn.
        pub low: f64 = 0.35, "ballast, height" [0.0..=2., unit::CENTIMETRE, 0.05];
        /// Radius of gyration for pitch and yaw. More makes the bow slower to rise.
        pub pitches: f64 = 2.22, "gyration without engines, pitch" [0.5..=8., unit::CENTIMETRE, 0.05];
        /// Radius of gyration for roll.
        pub rolls: f64 = 1.06, "gyration without engines, roll" [0.2..=4., unit::CENTIMETRE, 0.05];
        /// Area of the scuppers, through which water on deck runs off while it stands higher
        /// than the lake.
        pub scuppers: f64 = 0.02, "scuppers" [0.0..=0.5, "m²", 0.005];
        /// Added to the friction of a smooth plate: paint, weld seams and a season in the
        /// water (ITTC 1978). Growth on the bottom takes ten times that.
        pub rough: f64 = 0.0004, "roughness" [0.0..=0.02, "", 0.0001];
        /// Area times drag coefficient above the water, from ahead.
        pub air: f64 = 4., "air drag ahead" [0.0..=50., "m²", 0.5];
        /// Area times drag coefficient above the water, from the side.
        pub abeam: f64 = 11., "air drag abeam" [0.0..=100., "m²", 0.5];
        /// How it carries the water beside it along.
        pub law: hull::Law = hull::Law::default(), "hull in the water";
    }
}
params! {
    #[derive(serde::Serialize, serde::Deserialize, Debug)]
    pub enum Surface {
        Concrete = "concrete",
        Wood = "wood",
        Ice = "ice"
    }
}
params! {
    /// Assumed friction of the smooth painted bottom. Sand on the slipway
    /// covers it where it lies. Engines and blades still cut into the bed.
    #[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
    pub struct Slip {
        /// Use the sliding properties of the paint on hard surfaces and sand.
        pub enabled: bool = true, "smooth hull";
        /// Material where there is no loose ground over the slipway.
        pub surface: Surface = Surface::Concrete, "hard surface";
        /// Depth of water for full lubrication.
        pub film: f64 = 0.001, "water film" [0.0001..=0.02, "m", 0.0001];
        /// Sliding friction on dry concrete.
        pub concrete: f64 = 0.55, "concrete dry" [0.0..=1., "", 0.01];
        /// Sliding friction on flooded concrete.
        pub concrete_wet: f64 = 0.40, "concrete wet" [0.0..=1., "", 0.01];
        /// Sliding friction on dry timber.
        pub wood: f64 = 0.35, "wood dry" [0.0..=1., "", 0.01];
        /// Sliding friction on flooded timber.
        pub wood_wet: f64 = 0.20, "wood wet" [0.0..=1., "", 0.01];
        /// Sliding friction on dry ice below freezing.
        pub ice: f64 = 0.08, "ice dry" [0.0..=1., "", 0.01];
        /// Sliding friction on ice under meltwater.
        pub ice_wet: f64 = 0.03, "ice wet" [0.0..=1., "", 0.01];
        /// Sliding friction on uncovered sand. Calibrated with the bank and
        /// outboards in together/run-ashore, which add to the freeing force.
        pub sand: f64 = 0.22, "sand dry" [0.0..=1., "", 0.01];
        /// Sliding friction on sand under water, before ploughing.
        pub sand_wet: f64 = 0.17, "sand wet" [0.0..=1., "", 0.01];
    }
}
impl Slip {
    pub fn sliding(&self) -> oxel_ground::systems::ground::Sliding {
        use oxel_ground::systems::ground::Sliding;
        Sliding {
            hard: match self.surface {
                Surface::Concrete => [self.concrete, self.concrete_wet],
                Surface::Wood => [self.wood, self.wood_wet],
                Surface::Ice => [self.ice, self.ice_wet],
            },
            sand: [self.sand, self.sand_wet],
            film: self.film,
        }
    }
}
params! {
    /// Sleep thresholds. An impulse or a change at the controls wakes the boat.
    #[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
    pub struct Sleep {
        /// Let a quiet hull hand its waves back to the world and stop moving.
        pub enabled: bool = true, "enabled";
        /// How long the hull and its water have to stay quiet together.
        pub delay: f64 = 1., "time at rest" [0.1..=10., "s", 0.1];
        /// Maximum speed of the centre of mass.
        pub speed: f64 = 0.012, "speed below" [0.001..=0.05, "m/s", 0.001];
        /// Maximum angular speed of the hull.
        pub spin: f64 = 0.006, "rotation below" [0.001..=0.05, unit::DEGREE_PER_SECOND, 0.001];
        /// Wake after this much change of immersion or bed height.
        pub level: f64 = 0.003, "change in level" [0.001..=0.05, unit::CENTIMETRE, 0.001];
        /// Wake after this much change of water speed along either axis.
        pub current: f64 = 0.03, "change in current" [0.001..=0.2, "m/s", 0.001];
        /// Wave height that wakes the boat.
        pub wave: f64 = 0.005, "incoming wave" [0.001..=0.1, unit::CENTIMETRE, 0.001];
        /// Let the waves around the hull die down this far before sleeping.
        pub wake: f64 = 0.012, "own wave" [0.001..=0.1, unit::CENTIMETRE, 0.001];
        /// Share of the weight the ground has to carry before passing waves no longer matter.
        pub ashore: f64 = 0.8, "weight on land to ignore waves" [0.1..=1., unit::PERCENT, 0.05];
        /// Change in the share of the weight carried by the bed that wakes the boat.
        pub support: f64 = 0.01, "change in support" [0.001..=0.1, unit::PERCENT, 0.001];
        /// Wait for the propellers to come down to this speed.
        pub shaft: f64 = 1., "propeller speed below" [0.1..=5., unit::RPM, 0.1];
    }
}
params! {
    /// Steps and limits of the sums, for power that no boat of this size ever had.
    #[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
    pub struct Steps {
        /// Of hull, engines and propellers in a second.
        pub rate: f64 = 120., "of the hull" [30.0..=2000., "Hz", 30.];
        /// Up to this depth all of the push of the propellers goes into the current of the
        /// lake. No measurement stands behind it: it is twice the depth of the propellers.
        pub shallow: f64 = 1., "shallow water" [0.1..=10., "m", 0.1];
        /// From this depth on it whirls near the surface and calms down there.
        pub deep: f64 = 2.5, "deep water" [0.2..=30., "m", 0.1];
    }
}
params! {
    /// Hydraulics and levers.
    #[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
    pub struct Helm {
        /// Lever travel on either side of the centre before the gearbox engages.
        pub neutral: f64 = 0.05, "neutral travel" [0.01..=0.1, unit::PERCENT, 0.01];
        /// How far the engines turn to each side.
        pub stop: f64 = 0.6, "steering angle" [0.1..=1.2, unit::DEGREE, unit::DEGREE.one];
        /// How fast they turn there.
        pub steers: f64 = 0.8, "steering speed" [0.05..=5., unit::DEGREE_PER_SECOND, unit::DEGREE.one];
        /// Beyond this lean somebody at the helm turns the wheel back, and at twice the lean all
        /// the way, or much power would throw the boat over in a turn. The boat as it is made
        /// hardly leans as far.
        pub lean: f64 = 15. * unit::DEGREE.one, "eases the wheel from a lean of" [5.0 * unit::DEGREE.one..=180. * unit::DEGREE.one, unit::DEGREE, unit::DEGREE.one];
        /// How long before it leans that far they feel it.
        pub feels: f64 = 0.3, "feels a lean ahead by" [0.0..=2., "s", 0.05];
        /// Help the helmsman keep a powerful boat on the water during takeoff and turns.
        pub assist: bool = true, "assist under power";
        /// When the bow rises beyond this under power, the engines trim in, reaching full
        /// tuck at twice the angle. The thrust then pushes the bow down.
        pub rises: f64 = 3. * unit::DEGREE.one, "trims in from a bow up by" [3.0 * unit::DEGREE.one..=180. * unit::DEGREE.one, unit::DEGREE, 0.5 * unit::DEGREE.one];
        /// How far in from the trim they are set to.
        pub tucks: f64 = 12. * unit::DEGREE.one, "trims in by" [0.0..=20. * unit::DEGREE.one, unit::DEGREE, 0.5 * unit::DEGREE.one];
        /// When the bow rises beyond this all the same, they close the throttle, down to a
        /// tenth at twice as much.
        pub rears: f64 = 8. * unit::DEGREE.one, "eases the throttle from a bow up by" [4.0 * unit::DEGREE.one..=180. * unit::DEGREE.one, unit::DEGREE, unit::DEGREE.one];
        /// The target for sideways propeller thrust, as a share of the boat's weight.
        /// The helm asks for less steering when the propellers push harder.
        pub aside: f64 = 0.15, "pushes the stern aside with" [0.05..=5., unit::PERCENT, 0.05];
        /// Start helping at this much installed power, fully at twice this much.
        pub steer_from: f64 = 2. * MADE, "assist from a power of" [10e3..=10e6, unit::KILOWATT];
        /// Planing speed on Earth. Elsewhere the launch limit lets go at the same Froude number.
        pub plane: f64 = 18., "free of launch limit at" [1.0..=50., "m/s", 1.];
        /// Available engine power per unit mass at full wheel, before losses at the propellers.
        pub corner: f64 = 120., "power in a tight turn" [50.0..=3000., "W/kg", 10.];
        /// At greater speeds build up the steering angle as the craft slows down.
        pub fast: f64 = 30., "full lock below" [5.0..=100., "m/s", 1.];
        /// Give the hull time to bank before asking the legs for full side force.
        pub attack: f64 = 0.4, "turn the wheel into a bend at" [0.1..=1., unit::PERCENT, 0.05];
        /// How far they swing up out of the water.
        pub raised: f64 = 1.1, "tilted up" [0.1..=1.3, unit::DEGREE, unit::DEGREE.one];
        /// How fast they swing there.
        pub tilts: f64 = 0.35, "tilt speed" [0.05..=3., unit::DEGREE_PER_SECOND, unit::DEGREE.one];
        /// Speed of the engine that goes with the propeller, below which the gear takes hold
        /// the other way. The water keeps blades turning that nothing drives.
        pub shift: f64 = 3500. * RPM, "shifts below" [200. * RPM..=6000. * RPM, unit::RPM, 100. * RPM];
        /// How fast the throttle opens, in full strokes.
        pub opens: f64 = 2.5, "throttle opens" [0.1..=20., "1/s", 0.1];
        /// Against blades that the water turns the wrong way, the engine comes up to so many
        /// times their speed first, or they would stall it.
        pub revs: f64 = 1.2, "revs up against the water" [0.5..=2., "", 0.05];
        /// How fast the throttle closes, in full strokes.
        pub closes: f64 = 4., "throttle closes" [0.1..=20., "1/s", 0.1];
    }
}

/// Width of the cowling of that engine, m.
pub(crate) const COWLING: f64 = 0.486;
/// Outboards that find a place on the transom.
pub const MOST: usize = 6;
/// Power of the engine that all others are scaled from.
const MADE: f64 = 110e3;
const LOWEST_TRIM: f64 = -15. * unit::DEGREE.one;

impl Helm {
    /// How far the engines may turn to each side given the heel, rad.
    pub fn most(&self, v: &Vessel) -> f64 {
        let lean = v.heel().to_radians() + self.feels * v.body.spin.dot(v.ahead());
        self.stop * (2. - lean.abs() / self.lean).clamp(0., 1.)
    }
    /// How far the bow will have risen when they feel it, rad.
    fn bow(&self, v: &Vessel, travel: f64) -> f64 {
        // A rate-limited change of trim takes effect halfway through the stroke.
        // Without this lead the motors can still be lifting a rising bow.
        let ahead = self.feels + 0.5 * travel / self.tilts;
        v.trim().to_radians() + ahead * v.body.spin.cross(v.ahead()).y
    }
}
impl Engine {
    /// Those that hang on the transom.
    pub fn count(&self) -> usize {
        // A little more than the largest engines have is no reason for another.
        let need = (self.total / self.most - 1e-6).ceil() as usize;
        self.number.max(need).clamp(1, MOST)
    }
    /// Power of one of them at its propeller, W.
    pub fn each(&self) -> f64 {
        self.total / self.count() as f64
    }
    /// How many times as strong one is as the one it is scaled from.
    pub(crate) fn strength(&self) -> f64 {
        self.each() / MADE
    }
    /// `like` is the engine that has 110 kW.
    pub(crate) fn make(&self, like: &Make) -> Make {
        let k = self.strength();
        let [grip, fades] = like.starter;
        Make {
            size: k * like.size,
            manifold: k * like.manifold,
            inertia: k * like.inertia,
            starter: [k * grip, fades],
            block: k * like.block,
            cooler: k * like.cooler,
            idle: self.idle,
            limit: self.limit,
            ..like.clone()
        }
        .rated(self.each() / GEARS, self.rated)
    }
}
impl Tuning {
    /// Move the actual controls, leaving the forces to the propellers and hull.
    /// The trial tank and the game both use this helm.
    pub fn steer(&self, v: &mut Vessel, controls: Controls, dt: f64) {
        let helm = &self.helm;
        let wheel = controls.wheel.clamp(-1., 1.);
        let mut wanted = wheel * helm.most(v);
        let mut lever = controls.throttle;
        let mut tilt = helm.raised * controls.tilt.clamp(0., 1.);
        let mut rate = helm.steers;
        let share = (self.engine.total / helm.steer_from - 1.).clamp(0., 1.);
        if helm.assist && share > 0. && lever >= helm.neutral {
            let room = (self.mount.trim - LOWEST_TRIM).max(0.);
            let travel = if tilt == 0. {
                share * helm.tucks.min(room)
            } else {
                0.
            };
            let bow = helm.bow(v, travel);
            if tilt == 0. {
                let tuck = helm.tucks * (bow / helm.rises - 1.).clamp(0., 1.);
                tilt -= share * tuck.min(room);
            }
            // A low thrust line raises the bow before the bottom starts carrying
            // the load. Leave the gearbox engaged even when the bow gets away.
            let pitch = (2. - bow / helm.rears).clamp(0.1, 1.);
            // The engine's open throttle area goes as the square of the lever.
            // Ease power under hard helm instead of holding the wheel near centre.
            let power = self.engine.total * wheel.abs();
            let available = helm.corner * v.mass();
            let corner = (available / power.max(available)).sqrt().max(0.1);
            let eased = lever.min(pitch).min(corner);
            lever = ((1. - share) * lever + share * eased).max(helm.neutral);

            // Limit the sideways component of thrust at launch. Release the
            // limit progressively between half and full planing speed.
            let speed = v.speed().max(0.);
            let plane = helm.plane * v.body.pace();
            let launch = (2. - 2. * speed / plane).clamp(0., 1.);
            let thrust = v.drives.iter().map(|d| d.thrust).sum::<f64>();
            let aside = (helm.aside * v.mass() * v.body.gravity / thrust.max(1.))
                .min(1.)
                .asin();
            let stop = 1. - launch * (1. - aside / helm.stop).max(0.);
            // Side force on a leg grows with speed squared, its power with the cube.
            let high = (helm.fast / speed.max(helm.fast)).powi(3);
            wanted *= 1. + share * (stop * high - 1.);
            if wanted.abs() > v.wheel.abs() {
                rate *= 1. + share * (helm.attack - 1.);
            }
        }
        v.wheel += (wanted - v.wheel).clamp(-rate * dt, rate * dt);
        for d in &mut v.drives {
            d.lever(lever, dt);
            d.tilt += (tilt - d.tilt).clamp(-helm.tilts * dt, helm.tilts * dt);
        }
    }

    /// How many times as heavy an engine is as the one it is scaled from. Nobody builds one
    /// that is heavier than the largest.
    fn heavy(&self) -> f64 {
        let most = self.engine.each().min(self.engine.most);
        (most / MADE).powf(self.mount.heavier)
    }
    /// How much longer, wider and higher its cowling is.
    pub(crate) fn size(&self) -> f64 {
        self.heavy().cbrt()
    }
    /// How one of them hangs.
    pub(crate) fn hangs(&self) -> Mount {
        let own = &self.mount;
        let (heavy, size) = (self.heavy(), self.size());
        Mount {
            weight: own.weight * heavy,
            lever: own.lever * size,
            inertia: own.inertia * heavy * size * size,
            relief: own.relief * self.engine.strength(),
            ..own.clone()
        }
    }
    /// Mass of the engines, their centre in axes of the hull, and what their distance from
    /// the middle adds to the inertia. They hang at the height of their pins, by assumption.
    fn engines(&self) -> (f64, DVec3, f64) {
        let (n, mount) = (self.engine.count(), self.hangs());
        let wide = (0..n).map(|i| self.place(i).powi(2)).sum::<f64>();
        let at = dvec3(0., mount.pin, -PIN - mount.back - mount.lever);
        (n as f64 * mount.weight, at, wide * mount.weight)
    }
    /// Mass of the boat with engines and ballast, its centre and the inertia about that.
    pub(crate) fn weighs(&self) -> (f64, DVec3, DVec3) {
        let hull = &self.hull;
        let own = dvec3(0., hull.height, hull.ahead);
        let ((all, at, wide), (made, was, _)) = (self.engines(), Self::default().engines());
        let new = all.min(made + hull.burden * (all - made).max(0.));
        let wide = wide * new / all;
        // Of the whole as it would be with the two engines alone.
        let middle = (hull.mass * own + made * was) / (hull.mass + made);
        let lever = hull.bow - middle.z;
        let more = (new * (middle.z - at.z) - made * (middle.z - was.z)).max(0.);
        let ballast = if lever > 0. {
            (hull.ballast * more / lever).min((new - made).max(0.))
        } else {
            0.
        };
        let parts = [
            (hull.mass, own),
            (new, at),
            (ballast, dvec3(0., hull.low, hull.bow)),
        ];
        let mass = parts.iter().map(|p| p.0).sum::<f64>();
        let centre = parts.iter().map(|(m, at)| *m * *at).sum::<DVec3>() / mass;
        let [pitch, roll] = [hull.pitches, hull.rolls].map(|r| hull.mass * r * r);
        let mut inertia = dvec3(pitch, pitch + wide, roll + wide);
        for (m, at) in parts {
            let arm = (at - centre) * (at - centre);
            inertia += m * dvec3(arm.y + arm.z, arm.z, arm.y);
        }
        (mass, centre, inertia)
    }
    /// Diameter and pitch as they turn in the water.
    pub fn screw(&self) -> [f64; 2] {
        let own = &self.propeller;
        let by = |exponent: f64| {
            if own.grows {
                self.engine.strength().powf(exponent)
            } else {
                1.
            }
        };
        [own.diameter * by(own.wider), own.pitch * by(own.longer)]
    }
    /// How far to port of the middle an engine stands, counted from the outermost one to
    /// port.
    pub(crate) fn place(&self, i: usize) -> f64 {
        let n = self.engine.count();
        if n < 2 {
            return 0.;
        }
        let need = self.screw()[0].max(COWLING * self.size()) + self.mount.gap;
        let step = (self.mount.apart / (n - 1) as f64).max(need);
        step * ((n - 1) as f64 / 2. - i as f64)
    }
}
