use bytemuck::{Pod, Zeroable};

/// One finite emitter. Position is relative to the same origin as the TLAS.
/// Intensity is in scene units times square metres per steradian.
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Pod, Zeroable)]
pub struct Emitter {
    /// Position in metres and range.
    pub position: [f32; 4],
    /// RGB intensity and source radius in metres.
    pub intensity: [f32; 4],
    /// Unit direction and outer cone cosine, below -1 for a point light.
    pub aim: [f32; 4],
}

/// The brightest emitters submitted with the sun and sky for this draw.
/// Unused entries have zero range. Order can change between draws.
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Pod, Zeroable)]
pub struct Sources {
    pub lights: [Emitter; 8],
    pub count: u32,
    /// Nonzero if the origin changed since the previous draw.
    pub rebased: u32,
    /// Angular radius in radians. Zero for a directional light.
    pub radius: f32,
    /// Mean cloud transmission for secondary surfaces.
    pub clear: f32,
    /// Near and far height charts, each with XZ corner, reciprocal
    /// width and height datum in scene coordinates. Zero disables water.
    pub pools: [[f32; 4]; 2],
    /// Directional sky radiance relative to `View::diffuse / PI`:
    /// `max(1/20, 1 + sky_along * dot(way.xz, sun_h) + sky_across * dot(way.xz, perp_h) + sky_up * (way.y - 2/3)) * sky_scale`.
    /// Zero `sky_scale` leaves the sky uniform. W is the share of measured
    /// cloud light used for directional reflections in water.
    pub sky_scale: [f32; 4],
    pub sky_along: [f32; 4],
    pub sky_up: [f32; 4],
    /// Horizontal dipole perpendicular to the sun. W is reserved for
    /// measured sky history (0 = analytic, 1 = measured, 2 = changed).
    pub sky_across: [f32; 4],
    /// RGB tint times the gain of light passing through a leaf. W is the
    /// fraction of direct sunlight scattered through the sheet.
    pub leaf_light: [f32; 4],
}

impl Sources {
    pub(crate) fn discontinuous(&self, next: &Self) -> bool {
        if self.count != next.count
            || self.leaf_light != next.leaf_light
            || (self.clear - next.clear).abs() > 0.1
            || self.sky_across[3] != next.sky_across[3]
        {
            return true;
        }
        if self.sky_scale[..3]
            .iter()
            .zip(&next.sky_scale[..3])
            .any(|(&a, &b)| (a == 0.) != (b == 0.) || (a - b).abs() > 0.25 * a.max(b))
        {
            return true;
        }
        self.lights
            .iter()
            .zip(next.lights.iter())
            .take(self.count as usize)
            .any(|(a, b)| {
                // A switched or replaced light invalidates its bounced contribution.
                // Direct visibility and importance are always evaluated afresh.
                let changed = a
                    .intensity
                    .iter()
                    .zip(b.intensity)
                    .any(|(&x, y)| (x - y).abs() > 0.25 * x.max(y));
                let aim = a.aim.iter().zip(b.aim).any(|(&x, y)| (x - y).abs() > 0.1);
                changed || aim
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn toggling_measured_clouds_invalidates_bounced_light() {
        let clear = Sources::default();
        let mut sky = clear;
        sky.sky_across[3] = 1.;
        assert!(clear.discontinuous(&sky));
        assert!(sky.discontinuous(&clear));
        assert!(!sky.discontinuous(&sky));
    }

    #[test]
    fn small_lamp_motion_preserves_the_sky_history() {
        let mut sources = Sources {
            count: 1,
            ..Default::default()
        };
        sources.lights[0].intensity = [1.; 4];
        let mut next = sources;
        next.lights[0].position[1] += 0.002;
        assert!(!sources.discontinuous(&next));
        next.lights[0].position[0] = 128.;
        next.rebased = 1;
        assert!(!sources.discontinuous(&next));
        next.lights[0].intensity[0] = 0.;
        assert!(sources.discontinuous(&next));
        assert!(sources.discontinuous(&Sources::default()));
    }
}
