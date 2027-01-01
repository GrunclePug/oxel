//! Sample rocket engines for a small reusable lander, ready to bolt on. Sizes
//! are design choices; thrust and impulse follow from the laws.
use crate::burn::engine::{Design, Pump};
use crate::burn::table::Table;
use std::sync::Arc;

/// 250 kN in a vacuum from methane and oxygen behind pumps, 364 s. With 220 bar
/// its nozzle runs full at sea level down to 37 % of its thrust. The ship lands on
/// Earth at 39 %. With 200 bar and an area ratio of 60 it would do so only above
/// half throttle.
pub fn main_engine(methane: &Arc<Table>) -> Design {
    let d = Design::liquid(methane.clone(), 250e3, 220e5, 3.6, 50.);
    let pump = Pump {
        inertia: 0.25,
        bottle: 0.3,
    };
    Design {
        floor: 0.3,
        ..d.pumped(pump, 3e5)
    }
}
/// 12 kN, pushed by its tanks, for the last metres of a landing.
pub fn landing_engine(methane: &Arc<Table>) -> Design {
    Design::liquid(methane.clone(), 12e3, 10e5, 3., 60.)
}
