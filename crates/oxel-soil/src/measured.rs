// Calibrated discrete-element quartz grain properties from heap repose,
// impact rebound, and constrained triaxial force-fabric measurements.
pub const QUARTZ_DENSITY: f64 = 2648.572459187976;
pub const DIAMETER_M: f64 = 0.004;
pub const ROLL: f64 = 0.3;
pub const SLIDE: f64 = 0.5;
pub const WALL_MODULUS_PA: f64 = 175000000.0;
pub const DRY_SAND_TAN: f64 = 0.6482285679509515;
pub const PAIR_REBOUND: f64 = 0.510248944344977;
pub const WALL_REBOUND: f64 = 0.5102678221582533;
// (mean compression in Pa, axial Hertz + tangential stress divided by mean).
pub const PRESSURE_NODES: [(f64, f64); 3] = [
    (14331.761238211071, 1.2660759984737884),
    (37092.67947705408, 1.4207295848017376),
    (69767.64625254503, 1.4593795120513244),
];
