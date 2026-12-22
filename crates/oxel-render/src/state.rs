//! Render state that carries from one frame to the next.
//!
//! Most of a frame is a function of its snapshots alone. A few choices hold
//! from frame to frame on purpose, so a value near a threshold doesn't flip
//! back and forth: the stabilizer's anchor, the grid point each light keeps,
//! which lights are drawn, which hold shadow slots, each instance's level of
//! detail and each body's animation band. A run loaded from a save starts
//! without that history, so a save keeps it as an optional render section
//! ([`oxel_core::save::with_render`]) and the loaded run's renderer resumes
//! from it ([`crate::Renderer::resume`]), drawing the frames a straight run
//! draws.

use oxel_core::EntityKey;
use oxel_core::glam::{DQuat, DVec3};
use serde::{Deserialize, Serialize};

use crate::RenderError;

/// The render section's format. A save with another one loads without it,
/// as though it had none.
pub const VERSION: u32 = 1;

/// The renderer's frame-to-frame state after a frame, in key order.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename = "Render")]
pub struct RenderState {
    /// The section's format ([`VERSION`]).
    pub version: u32,
    /// The stabilizer's anchor; `None` with the stabilizer off or before the first frame.
    pub anchor: Option<DQuat>,
    /// The grid point each light is drawn at.
    pub light_grid: Vec<(EntityKey, DVec3)>,
    /// The lights drawn, for their hold margin.
    pub lit: Vec<EntityKey>,
    /// The light holding each shadow slot.
    pub shadow_slots: Vec<Option<EntityKey>>,
    /// Each drawn instance's level of detail.
    pub lods: Vec<(EntityKey, usize)>,
    /// Each posed body's animation band.
    pub bands: Vec<(EntityKey, usize)>,
    /// Active ray-traced ring radius and its tick, for easing across saves
    /// (`None` in the raster tier).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rt_ring: Option<(f32, u64)>,
    /// Active ray-traced AO ring radius and its tick, for easing across saves
    /// (`None` in the raster tier).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rt_ao_ring: Option<(f32, u64)>,
}

/// Just the version, read before the rest.
#[derive(Deserialize)]
#[serde(rename = "Render")]
struct Header {
    version: u32,
}

impl RenderState {
    /// The state as one line of RON.
    ///
    /// # Errors
    ///
    /// Returns [`RenderError::Format`] if it can't be written, which a
    /// state of keys, indices and finite numbers never is.
    pub fn to_ron(&self) -> Result<String, RenderError> {
        ron::to_string(self).map_err(|e| RenderError::Format(format!("write render state: {e}")))
    }

    /// Reads a state written by [`RenderState::to_ron`]. Returns `None` for
    /// a state of another [`VERSION`]: a loaded run then starts afresh.
    ///
    /// # Errors
    ///
    /// Returns [`RenderError::Format`] for text that isn't a render state.
    pub fn from_ron(text: &str) -> Result<Option<Self>, RenderError> {
        let bad =
            |e: ron::error::SpannedError| RenderError::Format(format!("read render state: {e}"));
        let header: Header = ron::from_str(text).map_err(bad)?;
        if header.version != VERSION {
            return Ok(None);
        }
        ron::from_str(text).map(Some).map_err(bad)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_exactly() {
        let state = RenderState {
            version: VERSION,
            // Values that print with many digits, and a negative zero.
            anchor: Some(DQuat::from_xyzw(0.1, -0.0, 1.0 / 3.0, 0.9).normalize()),
            light_grid: vec![(EntityKey(3), DVec3::new(1.0 / 16.0, -2.3e-7, 1e12 + 0.5))],
            lit: vec![EntityKey(3), EntityKey(9)],
            shadow_slots: vec![None, Some(EntityKey(9)), None, Some(EntityKey(3))],
            lods: vec![(EntityKey(1), 2)],
            bands: vec![(EntityKey(4), 1)],
            rt_ring: None,
            rt_ao_ring: None,
        };
        let text = state.to_ron().expect("write");
        assert!(!text.contains("rt_ring"), "raster saves omit rt_ring");
        assert!(!text.contains("rt_ao_ring"), "raster saves omit rt_ao_ring");
        let back = RenderState::from_ron(&text)
            .expect("read")
            .expect("this version");
        assert_eq!(back, state);
        let bits = |q: DQuat| q.to_array().map(f64::to_bits);
        assert_eq!(
            back.anchor.map(bits),
            state.anchor.map(bits),
            "bit for bit, signed zero included"
        );
        let rt_state = RenderState {
            rt_ring: Some((42.5, 17)),
            rt_ao_ring: Some((31.25, 17)),
            ..state
        };
        let rt_text = rt_state.to_ron().expect("write rt");
        assert_eq!(
            RenderState::from_ron(&rt_text)
                .expect("read rt")
                .expect("this version"),
            rt_state
        );
    }

    #[test]
    fn another_version_reads_as_none() {
        let text = RenderState {
            version: VERSION + 1,
            ..RenderState::default()
        }
        .to_ron()
        .expect("write");
        assert_eq!(RenderState::from_ron(&text).expect("read"), None);
        assert!(RenderState::from_ron("Render(nonsense)").is_err());
    }
}
