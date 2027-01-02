//! The moving boundary between a hull and the water, sampled once per world tick.
//! This is a report of work already booked by the hull, never another push.
use oxel_ground::Location;

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default, PartialEq)]
pub struct HullContact {
    /// Wetted keel length at the last sample, m.
    pub length: f64,
    /// Duration of the world tick, s.
    pub dt: f64,
    /// Strictly increasing by `(side, station)`: starboard (-1) then port (+1),
    /// each from transom to bow. Break the line at side changes and station gaps.
    pub strips: Vec<Strip>,
    /// Total impulse received by the water from the hull, N s, in world axes.
    /// Includes buoyancy, sides, skin friction and transom as well as the strips.
    pub total: [f64; 3],
    /// All of that impulse except dynamic pressure on the bottom.
    pub other: [f64; 3],
}

/// A half-section of wetted bottom. Positions follow the hull at the end of the
/// tick. Rates are means over the entire tick, including any dry substeps.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct Strip {
    pub station: usize,
    /// +1 to port, -1 to starboard.
    pub side: i8,
    /// Wet endpoints, from the deeper edge to the stagnation line.
    pub inner: Location,
    pub root: Location,
    /// Where the sheet leaves the chine, typically aft of the root.
    pub chine: Location,
    /// Distance along the keel represented by this station, m.
    pub width: f64,
    /// Outgoing water velocity over ground, m/s, weighted by volume.
    pub velocity: [f64; 3],
    /// Sheet discharge before adhesion at the chine, m³/s, and thickness, m.
    pub flow: f64,
    pub thick: f64,
    /// Momentum gained by that sheet relative to the incident water, N s.
    pub impulse: [f64; 3],
    /// Dynamic pressure impulse on the water, N s. Includes `impulse`. What
    /// remains travels in the water under and beside the hull.
    pub load: [f64; 3],
}
