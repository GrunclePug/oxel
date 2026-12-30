//! Displacement, compression and crank inertia from the road and marine
//! designs. Estimated runner lengths and filling are in cylinder order.
//! Odd and even cylinders feed opposite collectors on split heads.

pub struct Engine {
    pub name: &'static str,
    pub litres: f64,
    pub compression: f64,
    pub inertia: f64,
    pub seconds: f64,
    pub speeds: &'static [u16],
    pub firing: &'static [usize],
    pub collectors: &'static [f64],
    pub primaries: &'static [f64],
    pub filling: &'static [f64],
}

impl Engine {
    /// A whole number of four-stroke cycles keeps the loop in phase.
    pub fn cycles(&self, rpm: u16) -> usize {
        (f64::from(rpm) * self.seconds / 120.).round() as usize
    }
}

pub const FLEET: [Engine; 7] = [
    Engine {
        name: "pickup",
        litres: 4.3,
        compression: 11.,
        inertia: 0.25,
        seconds: 1.5,
        speeds: &[600, 1000, 1500, 2100, 3000, 4000, 4900, 5600],
        firing: &[1, 6, 5, 4, 3, 2],
        collectors: &[0.93, 0.51],
        primaries: &[0.42, 0.37, 0.32, 0.29, 0.20, 0.22],
        filling: &[0.94, 1.04, 0.99, 1.06, 0.96, 1.01],
    },
    Engine {
        name: "sedan",
        litres: 1.998,
        compression: 13.,
        inertia: 0.16,
        seconds: 0.375,
        speeds: &[700, 1125, 1800, 2625, 3500, 4500, 5600, 6750],
        firing: &[1, 3, 4, 2],
        collectors: &[0.81],
        primaries: &[0.44, 0.38, 0.34, 0.42],
        filling: &[0.96, 1.03, 1.05, 0.96],
    },
    Engine {
        name: "rally",
        litres: 1.998,
        compression: 12.5,
        inertia: 0.07,
        seconds: 1.5,
        speeds: &[1500, 2100, 3000, 4000, 5400, 7000, 8400],
        firing: &[1, 3, 4, 2],
        collectors: &[0.54],
        primaries: &[0.57, 0.60, 0.65, 0.71],
        filling: &[0.92, 0.96, 1.04, 1.08],
    },
    Engine {
        name: "motorcycle",
        litres: 0.689,
        compression: 11.5,
        inertia: 0.035,
        seconds: 1.5,
        speeds: &[1350, 2000, 3000, 4200, 6000, 7350, 9800],
        firing: &[1, 2],
        collectors: &[0.28],
        primaries: &[0.55, 0.46],
        filling: &[0.96, 1.04],
    },
    Engine {
        name: "buggy",
        litres: 2.457,
        compression: 10.,
        inertia: 0.15,
        seconds: 1.5,
        speeds: &[800, 1200, 1800, 2700, 3600, 4900, 6300],
        firing: &[1, 3, 2, 4],
        collectors: &[0.33, 0.76],
        primaries: &[0.35, 0.37, 0.24, 0.26],
        filling: &[0.95, 1.02, 1.06, 0.97],
    },
    Engine {
        name: "sixwheeler",
        litres: 5.967,
        compression: 9.4,
        inertia: 0.32,
        seconds: 1.5,
        speeds: &[700, 1050, 1500, 2100, 3000, 4000, 5250],
        firing: &[1, 8, 7, 2, 6, 5, 4, 3],
        collectors: &[1.09, 0.61],
        primaries: &[0.51, 0.53, 0.38, 0.39, 0.26, 0.30, 0.18, 0.22],
        filling: &[0.95, 0.97, 1.03, 1.06, 1.04, 1.02, 0.94, 0.99],
    },
    Engine {
        name: "outboard",
        litres: 2.785,
        compression: 9.,
        inertia: 0.25 * 2.785 / 4.3,
        seconds: 1.5,
        speeds: &[700, 1050, 1500, 2250, 3150, 4500, 6000],
        firing: &[1, 3, 4, 2],
        collectors: &[0.35],
        primaries: &[0.34, 0.24, 0.16, 0.10],
        filling: &[0.97, 1.05, 1.02, 0.96],
    },
];
