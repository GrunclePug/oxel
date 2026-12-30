//! How ground gives way under a plate, asked from the depth.
//!
//! [`Layer::strength`](super::Layer::strength) says how deep a pressure presses a plate.
//! Whoever comes down on the ground asks the other way round, step after step: what holds
//! me at this depth? One mineral answers with a power of the depth (Bekker), and so does a
//! mix, near enough, between two pressures at which the law was asked.

/// Ground under a plate of one width.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Plate {
    /// Pa that press the plate a metre deep, and the power of the depth.
    pub stiff: f64,
    pub power: f64,
    /// The highest pressure at which the law was asked, Pa.
    pub most: f64,
}

/// A foot that goes fast throws the ground aside besides, and that holds it with so many
/// times friction and density and the square of its speed: Katsuragi and Durian 2013, Phys.
/// Rev. E 87, 052208, eq. 5 for a ball, over the area of its shadow. With the bulk density
/// of the ground it held for balls of 0.3 to 15 g/cm³ and 6 to 25 mm.
pub const THROWS: f64 = 8. / 3.;

impl Plate {
    /// `sinks` says how deep in m a pressure in Pa presses the plate, and `end` where
    /// the soil ends. It is asked at up to `most` Pa, or as much as the soil bears before
    /// that. Nothing for ground that gives way at no pressure.
    pub fn of(most: f64, end: f64, sinks: impl Fn(f64) -> f64) -> Option<Self> {
        let mut high = most;
        while high > 1e3 && sinks(high) > 0.9 * end {
            high *= 0.3;
        }
        let [soft, firm] = [0.1 * high, high].map(sinks);
        let power = 10_f64.ln() / (firm / soft).ln();
        (power.is_finite() && power > 0.).then(|| Self {
            stiff: high / firm.powf(power),
            power,
            most: high,
        })
    }
    /// Of ground of which only one point is known, with the power of dirt.
    pub fn through(pressure: f64, depth: f64) -> Self {
        const POWER: f64 = 0.7;
        Self {
            stiff: pressure / depth.powf(POWER),
            power: POWER,
            most: pressure,
        }
    }
    /// Pa that hold the plate at a depth in m.
    pub fn pressure(&self, depth: f64) -> f64 {
        self.stiff * depth.max(0.).powf(self.power)
    }
    /// The depth in m to which a pressure in Pa presses it.
    pub fn depth(&self, pressure: f64) -> f64 {
        (pressure.max(0.) / self.stiff).powf(1. / self.power)
    }
}
