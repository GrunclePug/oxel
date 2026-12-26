//! What can be tuned on the landing craft while it runs.
use crate::{
    designs::{FIRST, INCH, RPM},
    hull,
    prop::Law,
    vessel::GEARS,
};
use oxel_ground::{
    burn::piston::Make,
    systems::{params, params::unit},
};

params! {
    /// Everything on the boat that has a name in the menu.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Tuning {
        /// Both outboards are alike.
        pub engine: Engine = Engine::default(), "engine";
        /// Both propellers are alike.
        pub propeller: Propeller = Propeller::default(), "propeller";
        /// How the outboards hang on the transom.
        pub mount: Mount = Mount::default(), "mount";
        /// Weight and drag of the boat without what stands on it.
        pub hull: Hull = Hull::default(), "hull";
        /// How wheel, levers and tilt answer the hands.
        pub helm: Helm = Helm::default(), "helm";
        /// How the sums are done.
        pub steps: Steps = Steps::default(), "steps";
    }
}
params! {
    /// An outboard. As it is made it is the F150 of Yamaha.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Engine {
        /// How many outboards hang on the transom, side by side.
        pub number: usize = 2, "number" [1.0..=MOST as f64, "", 1.];
        /// Of each engine at its propeller, at the rated speed. More power comes from
        /// a larger engine, which is heavier to turn.
        pub power: f64 = MADE, "power" [5e3..=2e6, unit::KILOWATT];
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
        pub exhaust: f64 = 353., "exhaust temperature" [280.0..=1200., "K", 5.];
    }
}
params! {
    /// A propeller of the Wageningen B-series.
    #[derive(Clone, Debug, PartialEq)]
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
    #[derive(Debug)]
    pub enum Turning {
        Outwards = "outwards",
        Inwards = "inwards",
        Alike = "both clockwise",
    }
}
params! {
    /// How an outboard hangs on the transom, and what it weighs there.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Mount {
        /// Under way. Swung out, the propellers lift the bow, swung in, they press it down.
        pub trim: f64 = 3. * unit::DEGREE.one, "trim" [-15.0 * unit::DEGREE.one..=30. * unit::DEGREE.one, unit::DEGREE, 0.5 * unit::DEGREE.one];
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
        /// Of one outboard, which keeps its leg down when the ground kicks it up.
        pub weight: f64 = 230., "weight" [20.0..=2000., "kg", 5.];
        /// From the pin that the leg swings on, aft to its centre of mass.
        pub lever: f64 = 0.35, "lever" [0.05..=1., unit::CENTIMETRE, 0.01];
        /// About that pin.
        pub inertia: f64 = 60., "inertia" [5.0..=2000., "kg m²", 1.];
        /// Of the shock absorber that lets a kicked leg down.
        pub damper: f64 = 400., "damper" [0.0..=10e3, "N m s", 10.];
        /// Opening above the water through which exhaust leaves while it is less than the
        /// water holds back in the hub. An idling engine leaves the water clear.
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
    #[derive(Clone, Debug, PartialEq)]
    pub struct Hull {
        /// Of the whole boat, engines and all.
        pub mass: f64 = 3700., "mass" [500.0..=20e3, "kg", 50.];
        /// Of its centre of mass over the keel.
        pub height: f64 = 0.65, "centre of mass, height" [0.0..=3., unit::CENTIMETRE, 0.01];
        /// Of its centre of mass before the transom.
        pub ahead: f64 = 3.1, "centre of mass, ahead" [1.0..=8., unit::CENTIMETRE, 0.05];
        /// Radius of gyration for pitch and yaw. More makes the bow slower to rise.
        pub pitches: f64 = 0.27 * FIRST.length, "gyration, pitch" [0.5..=8., unit::CENTIMETRE, 0.05];
        /// Radius of gyration for roll.
        pub rolls: f64 = 0.36 * FIRST.beam, "gyration, roll" [0.2..=4., unit::CENTIMETRE, 0.05];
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
    /// Steps and limits of the sums, for power that no boat of this size ever had.
    #[derive(Clone, Debug, PartialEq)]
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
    #[derive(Clone, Debug, PartialEq)]
    pub struct Helm {
        /// How far the engines turn to each side.
        pub stop: f64 = 0.6, "steering angle" [0.1..=1.2, unit::DEGREE, unit::DEGREE.one];
        /// How fast they turn there.
        pub steers: f64 = 0.8, "steering speed" [0.05..=5., unit::DEGREE_PER_SECOND, unit::DEGREE.one];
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

impl Engine {
    /// How many times as strong it is as the one it is scaled from.
    fn strength(&self) -> f64 {
        self.power / MADE
    }
    /// How much longer, wider and higher its cowling is.
    pub(crate) fn size(&self) -> f64 {
        self.strength().cbrt()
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
        .rated(self.power / GEARS, self.rated)
    }
}
impl Tuning {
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
        let n = self.engine.number;
        if n < 2 {
            return 0.;
        }
        let need = self.screw()[0].max(COWLING * self.engine.size()) + self.mount.gap;
        let step = (self.mount.apart / (n - 1) as f64).max(need);
        step * ((n - 1) as f64 / 2. - i as f64)
    }
}
