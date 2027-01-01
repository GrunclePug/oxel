//! Tunable thresholds for body motion, sleeping, rolling, digging, grips, rods and water.
use oxel_systems::{params, params::unit};

params! {
    /// Thresholds that shape how rigid bodies sleep, roll, dig, bend and meet water.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Motion {
        /// Rolling resistance over normal load on firm ground.
        pub rolling: f64 = 0.015, "rolling resistance" [0.001..=0.2, "", 0.001];
        /// Speed below which a body on ground may fall asleep.
        pub sleep_speed: f64 = 0.04, "ground sleep speed" [0.005..=0.2, "m/s", 0.005];
        /// Quiet time before a body on ground sleeps.
        pub sleep_time: f64 = 0.5, "ground sleep delay" [0.1..=5.0, "s", 0.1];
        /// Speed below which a floating body may fall asleep.
        pub water_sleep_speed: f64 = 0.02, "water sleep speed" [0.005..=0.1, "m/s", 0.005];
        /// Quiet time before a floating body sleeps.
        pub water_sleep_time: f64 = 2.5, "water sleep delay" [0.5..=10.0, "s", 0.25];
        /// Water surface rise that wakes a sleeper.
        pub wake_swell: f64 = 4e-3, "water wake swell" [1e-3..=0.05, unit::MILLIMETRE, 1e-3];
        /// Water flow speed that wakes a sleeper.
        pub wake_drift: f64 = 0.03, "water wake flow" [0.005..=0.2, "m/s", 0.005];
        /// Separation below which a resting body counts as touching the ground.
        pub touch: f64 = 2e-3, "ground touch gap" [5e-4..=0.02, unit::MILLIMETRE, 5e-4];
        /// Height change worth rebuilding a floor slab while soil settles.
        pub floor_change: f64 = 2e-5, "floor height change" [1e-6..=1e-3, unit::MILLIMETRE, 1e-5];
        /// Bubble merge radius for nearby rigid bodies.
        pub bubble_near: f64 = 30., "bubble merge radius" [5.0..=100., "m", 1.];
        /// Distance at which moving guests enter a bubble.
        pub guest_close: f64 = 10., "guest wake distance" [2.0..=40., "m", 1.];
        /// Extra margin beyond a guest's size when joining a bubble.
        pub guest_margin: f64 = 5., "guest wake margin" [1.0..=20., "m", 0.5];
        /// Minimum impulse duration seen by the ground soil model.
        pub load_span: f64 = 1. / 60., "minimum load duration" [0.004..=0.1, "s", 0.002];
        /// Downward impact speed above which a body digs into soft ground.
        pub dig_entry: f64 = 0.5, "soil dig impact speed" [0.1..=2.0, "m/s", 0.05];
        /// Speed below which a digging body settles in its pit.
        pub dig_rest: f64 = 0.2, "soil dig settle speed" [0.05..=1.0, "m/s", 0.05];
        /// Linear hand-spring deflection at full arm force.
        pub grip_give: f64 = 0.06, "hand grip give" [0.01..=0.2, "m", 0.01];
        /// Angular hand-spring deflection at full arm torque.
        pub grip_twist: f64 = 0.3, "hand twist give" [0.05..=1.0, "rad", 0.05];
        /// Half-spacing between two hands gripping a rod.
        pub hand_span: f64 = 0.15, "half hand spacing" [0.05..=0.4, "m", 0.01];
        /// Cosine of lean angle at which a rooted pole pulls out of the ground.
        pub root_out: f64 = 0.7, "pole pullout cosine" [0.2..=0.95, "", 0.02];
        /// Minimum buried depth for a pole root to hold.
        pub root_loose: f64 = 0.03, "minimum root depth" [0.005..=0.2, "m", 0.005];
        /// Crease bend angle before a cracked rod yields further.
        pub crease_fold: f64 = 0.02, "rod crease fold" [0.005..=0.1, "rad", 0.005];
        /// Water film thickness squeezed out under a resting body.
        pub water_film: f64 = 2e-3, "squeezed water film" [5e-4..=0.02, unit::MILLIMETRE, 5e-4];
        /// Water shallower than this share of the deepest around a body says less about the
        /// level that it floats at.
        pub thin_water: f64 = 0.1, "thin water below" [0.01..=1., unit::PERCENT, 0.01];
        /// Bed proximity below which the water film squeezes out.
        pub bed_close: f64 = 0.05, "bed squeeze distance" [0.01..=0.2, "m", 0.01];
        /// Initial sink depth estimate on first ground contact.
        pub init_sink: f64 = 0.002, "initial sink estimate" [5e-4..=0.02, unit::MILLIMETRE, 5e-4];
        /// Initial soil shear-grip estimate before first measurement.
        pub init_grip: f64 = 0.6, "initial grip estimate" [0.1..=1.2, "", 0.05];
        /// Cosine threshold for grouping contact points onto one plane.
        pub plane_cos: f64 = 0.95, "contact plane cosine" [0.8..=0.999, "", 0.01];
    }
}
