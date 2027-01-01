//! How somebody sets their feet and keeps their balance.
use oxel_systems::{params, params::unit};

params! {
    /// Numbers that shape the steps. They may change while somebody walks.
    #[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
    pub struct Habit {
        /// The highest step taken without hands.
        pub step_up: f64 = 0.5, "highest step" [0.1..=0.8, unit::CENTIMETRE, 0.01];
        /// How low the hips go when the legs stop a fall, over the soles.
        pub squat: f64 = 0.42, "deepest squat" [0.3..=0.7, unit::CENTIMETRE, 0.01];
        /// How far they can bring their weight back under their feet against a wind or a
        /// current that does not end.
        pub catch: f64 = 0.28, "balance" [0.05..=0.6, unit::CENTIMETRE, 0.01];
        /// How far their weight has to be from over their feet for a fall.
        pub lost: f64 = 0.45, "falls beyond" [0.1..=2., unit::CENTIMETRE, 0.01];
        /// How far a blow puts the weight out of balance, over what it would without a
        /// step to catch it. People let go from a lean of 30 to 33 degrees still catch
        /// themselves (Thelen et al. 1997), 0.5 m at the hips or 1.6 m/s.
        pub caught: f64 = 0.56, "blows tip them" [0.0..=2., "", 0.02];
        /// What pushes them no harder than this they lean and step against.
        pub braces: f64 = 4., "withstands a push of" [0.0..=15., "m/s²", 0.5];
        /// Below this speed somebody who wants to go nowhere stands.
        pub stands: f64 = 0.45, "stands below" [0.1..=1., "m/s", 0.05];
        /// Between the middles of two feet side by side.
        pub beside: f64 = 0.17, "feet apart" [0.12..=0.4, unit::CENTIMETRE, 0.01];
        /// How far a foot of somebody who stands may be from that place.
        pub apart: f64 = 0.07, "closes the stride beyond" [0.03..=0.2, unit::CENTIMETRE, 0.01];
        /// How close to its mark a boot must land before both hands may work.
        pub working_gap: f64 = 0.045, "working stance tolerance" [0.015..=0.07, unit::CENTIMETRE, 0.005];
        /// A foot moving faster than this cannot support a steady tool.
        pub working_speed: f64 = 0.02, "working stance slip" [0.001..=0.06, "m/s", 0.001];
        /// Share of its time on the ground for which a foot is in front of the body. The
        /// heel of a walker comes down 0.3 m in front of the hips and the toes leave 0.4 m
        /// behind them at 1.3 m/s (CMU motion capture, 16_15 and 35_01).
        pub front: f64 = 0.48, "foot in front, walk" [0.35..=0.6, unit::PERCENT, 0.01];
        /// The same in a run.
        pub front_run: f64 = 0.45, "foot in front, run" [0.35..=0.55, unit::PERCENT, 0.01];
        /// How far a foot points outward.
        pub toe_out: f64 = 0.09, "toes out" [-0.2..=0.6, unit::DEGREE, 0.01];
        /// Room between the ankles when one goes past the other.
        pub past: f64 = 0.155, "room between ankles" [0.08..=0.3, unit::CENTIMETRE, 0.005];
        /// How fast a foot goes at most, seen from the hips of somebody who stands.
        pub leg: f64 = 5., "fastest foot" [2.0..=12., "m/s", 0.5];
        /// Angle between view and way from which people go backwards.
        pub backs: f64 = 1.95, "goes backwards from" [1.6..=3., unit::DEGREE, 0.05];
        /// How far the hips turn away from the view towards the way.
        pub yields: f64 = 1., "hips follow the way" [0.0..=1.3, unit::DEGREE, 0.05];
        /// How far a hip turns inward over a foot that stands.
        pub twist_in: f64 = 0.55, "hip turns in" [0.2..=1., unit::DEGREE, 0.05];
        /// How far a hip turns outward over a foot that stands.
        pub twist_out: f64 = 0.95, "hip turns out" [0.3..=1.4, unit::DEGREE, 0.05];
        /// Hardest that somebody who stands turns.
        pub turns: f64 = 7., "turns" [1.0..=20., unit::DEGREE_PER_SECOND, 0.2];
        /// Share of the friction that the feet found of late with which somebody pushes
        /// along the ground.
        pub margin: f64 = 0.93, "trusts the ground" [0.3..=1., unit::PERCENT, 0.01];
        /// Hardest stop out of a slow walk. The faster, the less of it is left (J Hum Kinet
        /// 2025, PMC11812162: on average 4.7 from 5.3 m/s and 4.2 from 7.7 m/s).
        pub brake: f64 = 5.8, "hardest stop" [2.0..=15., "m/s²", 0.1];
        /// How much of that is lost for each m/s.
        pub fades: f64 = 0.3, "stop lost with speed" [0.0..=1., "1/s", 0.02];
        /// A jump that is asked for in the air waits so long for the ground.
        pub waits: f64 = 0.15, "jump waits" [0.0..=0.5, "s", 0.01];
        /// From lying to standing. Adults need 2.6 s from their back (Cattuzzo et al. 2020).
        pub rise: f64 = 2.3, "gets up in" [0.5..=6., "s", 0.1];
        /// The same for who wants to go on at once.
        pub hurry: f64 = 1.6, "gets up in a hurry in" [0.5..=6., "s", 0.1];
    }
}
