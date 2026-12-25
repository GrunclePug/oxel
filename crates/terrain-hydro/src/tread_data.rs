// Mean-diameter Weber scaling (anchored at 18 m/s, D10 = 300 µm) and two-node
// Gaussian quadrature (matching number moments 0 to 3) fitted to the tyre-spray
// drop-size measurements of Radovich (2010) via ANL/ESD/13-1, §3.5 and Fig. 3.9.
pub(super) const WE_EXPONENT: f64 = -0.4162438916829666;
pub(super) const HIGH_SPEED_MPS: f64 = 18.0;
pub(super) const HIGH_D10_M: f64 = 0.0003;
pub(super) const FINE_VOLUME_FRACTION: f64 = 0.042252321069305335;
pub(super) const RELATIVE_DIAMETERS: [f64; 2] = [0.6619690363623874, 3.78279434221668];
