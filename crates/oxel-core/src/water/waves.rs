//! Deterministic wave heights, shared with the water vertex and fragment shaders.

use std::f64::consts::TAU;

use glam::DVec2;
use serde::{Deserialize, Serialize};

const CLOCK_PERIOD: f64 = 4_294_967_296.0;

/// Spectrum and coordinates used by a water surface.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[repr(u32)]
pub enum WaterWaveKind {
    /// Broad directional swell with narrow crests.
    Ocean = 1,
    /// Short wind-driven chop in world xz.
    Lake = 2,
    /// Ripples in downstream/across-course coordinates.
    River = 3,
}

/// A rendering-only wave profile. An amplitude of zero makes it flat.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WaterWaves {
    /// The profile's spectrum and motion.
    pub kind: WaterWaveKind,
    /// Displacement scale in metres. The crest profile can exceed this by 12%.
    pub amplitude: f32,
}

impl WaterWaves {
    /// Open sea defaults.
    pub const OCEAN: Self = Self {
        kind: WaterWaveKind::Ocean,
        amplitude: 0.56,
    };
    /// Inland still water defaults.
    pub const LAKE: Self = Self {
        kind: WaterWaveKind::Lake,
        amplitude: 0.065,
    };
    /// Flowing water defaults.
    pub const RIVER: Self = Self {
        kind: WaterWaveKind::River,
        amplitude: 0.085,
    };

    /// Returns the displacement in metres for world xz (ocean and lake) or
    /// downstream/across-course metres (river), a fractional 60 Hz tick,
    /// horizontal eye distance in metres and current speed in m/s.
    pub fn displacement(self, uv: DVec2, tick: f64, distance: f64, flow: f64) -> f64 {
        let (whole, fraction) = Self::clock(tick);
        let (components, crest, start, end) = match self.kind {
            WaterWaveKind::Ocean => (OCEAN, 0.24, 28.0, 112.0),
            WaterWaveKind::Lake => (LAKE, 0.10, 12.0, 42.0),
            WaterWaveKind::River => (RIVER, 0.12, 14.0, 48.0),
        };
        let t = ((distance - start) / (end - start)).clamp(0.0, 1.0);
        let fade = 1.0 - t * t * (3.0 - 2.0 * t);
        let uv = DVec2::new(uv.x.rem_euclid(128.0), uv.y.rem_euclid(128.0)) / 128.0;
        let flow = Self::flow_step(flow);
        let mut height = 0.0;
        for [x, z, rate, weight] in components {
            let step = if self.kind == WaterWaveKind::River {
                flow.wrapping_mul(x as u32)
            } else {
                rate as u32
            };
            let travel = (f64::from(whole.wrapping_mul(step)) + f64::from(step as i32) * fraction)
                / CLOCK_PERIOD;
            let phase = (x * uv.x + z * uv.y - travel).rem_euclid(1.0) * TAU;
            let s = libm::sin(phase);
            height += weight * (s + crest * (s * s - 0.5));
        }
        f64::from(self.amplitude.max(0.0)) * fade * height
    }

    /// Integer and fractional parts of the shared render clock. A wrapping
    /// phase accumulator keeps motion precise through long-running saves.
    pub fn clock(tick: f64) -> (u32, f64) {
        let whole = tick.floor();
        (whole.rem_euclid(CLOCK_PERIOD) as u32, tick - whole)
    }

    /// River travel per tick in units of 128 metres divided by 2^32.
    pub fn flow_step(flow: f64) -> u32 {
        (flow * (CLOCK_PERIOD / (128.0 * 60.0)))
            .round()
            .rem_euclid(CLOCK_PERIOD) as u32
    }
}

// Integers in x and z are cycles per 128 m. Column three is phase per tick
// (one cycle is 2^32). Keep the coefficients in shaders/waves.wgsl in sync.
const OCEAN: [[f64; 4]; 3] = [
    [5.0, 1.0, 17_895_697.0, 0.65],
    [8.0, -3.0, 22_369_621.0, 0.24],
    [11.0, 7.0, 29_826_162.0, 0.11],
];
const LAKE: [[f64; 4]; 3] = [
    [19.0, 13.0, 30_422_685.0, 0.58],
    [26.0, 24.0, 43_546_544.0, 0.28],
    [34.0, -11.0, 50_704_475.0, 0.14],
];
const RIVER: [[f64; 4]; 3] = [
    [21.0, 4.0, 0.0, 0.54],
    [33.0, -8.0, 0.0, 0.31],
    [43.0, 11.0, 0.0, 0.15],
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn travel_wraps_and_river_ripples_follow_the_current() {
        let uv = DVec2::new(-173.25, 74.32);
        let tick = 48.375;
        for waves in [WaterWaves::OCEAN, WaterWaves::LAKE, WaterWaves::RIVER] {
            let height = waves.displacement(uv, tick, 3.0, 2.0);
            assert_eq!(
                height.to_bits(),
                waves.displacement(uv, tick, 3.0, 2.0).to_bits()
            );
            assert_eq!(
                height,
                waves.displacement(uv, tick + CLOCK_PERIOD, 3.0, 2.0)
            );
            assert_ne!(height, waves.displacement(uv, tick + 19.0, 3.0, 2.0));
            assert_eq!(waves.displacement(uv, tick, 120.0, 2.0), 0.0);
        }
        let waves = WaterWaves::RIVER;
        let height = waves.displacement(uv, tick, 3.0, 2.0);
        let float_downstream = waves.displacement(uv + DVec2::X * 2.0, tick + 60.0, 3.0, 2.0);
        assert!((height - float_downstream).abs() < 1e-6);
        let faster = waves.displacement(uv + DVec2::X * 4.0, (tick + 60.0) * 0.5, 3.0, 4.0);
        assert!(
            (faster - waves.displacement(uv + DVec2::X * 4.0, tick + 60.0, 3.0, 2.0)).abs() < 1e-6
        );
    }
}
