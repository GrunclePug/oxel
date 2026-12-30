//! Objects drawn by the application inside the terrain's image: vehicles,
//! characters, props. They share its light, shadows, water and haze.
use super::{Scene, crowd_floor::Growth, gpu::Gpu, rays::Casters};
use crate::targets::CASCADES;
use anyhow::Result;
use glam::{Mat4, Quat};
use oxel_ground::Location;
use wgpu::*;

/// One body and four wheels can darken the ground around them.
pub const OCCLUDERS: usize = 5;

/// A pose of one of the baked ambient occluder volumes. Slot zero uses the
/// body volume and the others the wheel volume.
#[derive(Clone, Copy, Debug)]
pub struct Occluder {
    pub position: Location,
    pub rotation: Quat,
    pub scale: f32,
}
impl Occluder {
    /// From here to where it `was`, in the axes of a scene around `anchor`.
    pub(crate) fn back_to(&self, was: &Self, anchor: Location) -> Mat4 {
        let [now, then] = [self, was].map(|o| {
            let at = o.position.relative_to(anchor).map(|v| v as f32);
            Mat4::from_rotation_translation(o.rotation, at.into())
        });
        then * now.inverse()
    }
}

/// What an actor needs to build pipelines that fit the renderer's passes.
pub struct Kit<'a> {
    pub gpu: &'a Gpu,
    /// WGSL to put before the actor's own code. It declares `frame`,
    /// `Material`, `material`, `light_material`, `shade_solid` for the colour and alpha
    /// of whatever `opaque` draws, and the style's hooks.
    pub prelude: &'a str,
    /// Bind group 0 of the opaque and transparent passes.
    pub scene: &'a BindGroupLayout,
    /// Bind group 0 of the shadow passes. `shadow_clip` puts a point of the scene
    /// into the map that is drawn.
    pub cascade: &'a BindGroupLayout,
    /// Height of the drawn ground under `Actors::support`, for tyres.
    pub support: &'a TextureView,
    /// Whether the current shaders follow rays. Release cached casters when this turns off.
    pub rays: bool,
}

#[expect(
    unused_variables,
    reason = "the names tell an implementer what each default leaves out"
)]
pub trait Actors {
    /// Baked visibility for the occluders, when building a landscape.
    fn access(&self) -> Option<&'static [u8]> {
        None
    }
    /// Build pipelines. Runs once and again for every style. On an error,
    /// for example from [`checked`](super::checked), keep the previous ones:
    /// the renderer then keeps its previous style too.
    fn restyle(&mut self, kit: &Kit<'_>) -> Result<()> {
        Ok(())
    }
    /// Upload this frame's state.
    fn prepare(&mut self, gpu: &Gpu, scene: &Scene<'_>) {}
    /// Compute maps shared by the shadow, ray and raster passes, after `prepare`.
    fn resolve(&mut self, cmd: &mut CommandEncoder, meter: &mut crate::Meter) {}
    /// Comes after `prepare` with the way from the scene to each shadow map, for
    /// those with so many parts that they leave out what a map does not see.
    fn light(&mut self, gpu: &Gpu, scene: &Scene<'_>, maps: &[Mat4; CASCADES]) {}
    /// Put everything that throws a shadow in the way of the light, if the card finds that by
    /// rays. Comes after `light`, in frames with [`Settings::rays`](super::Settings::rays).
    /// Passes in `cmd` come before the rays.
    fn cast(
        &mut self,
        gpu: &Gpu,
        cmd: &mut CommandEncoder,
        scene: &Scene<'_>,
        casters: &mut Casters,
    ) {
    }
    /// Submissions and omissions in the current picture, after `light`.
    fn counts(&self) -> crate::Visibility {
        crate::Visibility::default()
    }
    fn occluders(&self) -> [Option<Occluder>; OCCLUDERS] {
        [None; OCCLUDERS]
    }
    /// Local lights shining from this actor (headlights, lamps, beacons).
    fn lights(&self, out: &mut Vec<crate::Light>) {}
    /// Where to rasterise the drawn ground into the support height map.
    fn support(&self) -> Option<Location> {
        None
    }
    /// Whether there are plants on the ground, which want to know how it lies and what touches
    /// them. Then `touch` and `grow` run in each frame.
    fn floored(&self) -> bool {
        false
    }
    /// Whether any laid floor tiles hold bendable or leafy plants (as opposed to rigid stones
    /// alone), which need body underside contact maps and press tracking.
    fn floor_pressed(&self) -> bool {
        self.floored()
    }
    /// Draw everything that presses plants down, as `shadow` does, seen from below the ground.
    /// Once for near by and once for a wide map, `far`, which only needs what leaves tracks.
    fn touch(&self, pass: &mut RenderPass<'_>, far: bool) {}
    /// Comes before all passes that draw actors, and after `light`.
    fn grow(
        &mut self,
        gpu: &Gpu,
        cmd: &mut CommandEncoder,
        scene: &Scene<'_>,
        on: &mut Growth<'_>,
    ) {
    }
    /// Depth only, [`super::DEPTH`], one sample, into one of the maps.
    fn shadow(&self, pass: &mut RenderPass<'_>, cascade: usize) {}
    /// The same with nothing but the crowns of plants, in frames where `cast` has called
    /// [`Casters::crowned`]. The shade of leaves is as fine as grain, and a few rays would show
    /// it as that, so rays towards the sun leave them out. An actor with a
    /// [`Crowd`](super::Crowd) inside passes this on to it like `shadow` and `cast`.
    fn crowns(&self, pass: &mut RenderPass<'_>, cascade: usize) {
        unimplemented!(
            "`cast` said that there are crowns, so pass `Actors::crowns` on to the crowd as well"
        )
    }
    /// [`super::HDR`] and [`super::DEPTH`], [`super::SAMPLES`] samples.
    fn opaque(&self, pass: &mut RenderPass<'_>) {}
    /// Same opaque shapes writing [`super::GBUFFER_TARGETS`] and [`super::DEPTH`], 1 sample.
    fn opaque_gbuffer(&self, pass: &mut RenderPass<'_>) {}
    /// The crowd whose cut-outs can show a fraction of the sky behind them.
    /// Forward this alongside `opaque_gbuffer` to keep fine edges in a single sample.
    fn foliage(&mut self) -> Option<&mut crate::Crowd> {
        None
    }
    /// GPU totals of camera and shadow instances and triangles after picking.
    fn picked_totals(&self) -> Option<&Buffer> {
        None
    }
    /// Register occludable draws before drawing the first opaque pass.
    fn candidates(&self, list: &mut crate::Candidates) {}
    /// Consume candidates in registration order on each pass. Objects without
    /// conservative bounds draw only in the first pass.
    fn selected(&self, pass: &mut RenderPass<'_>, draws: &mut crate::Indirect<'_>, gbuffer: bool) {
        if !draws.late {
            if gbuffer {
                self.opaque_gbuffer(pass)
            } else {
                self.opaque(pass)
            }
        }
    }
    /// Replace motion at visible transparent surfaces, using resolved depth.
    fn transparent_motion(&self, pass: &mut RenderPass<'_>) {}
    /// Commit geometry once, after the final view, including a held pose.
    fn finish_picture(&mut self, encoder: &mut CommandEncoder) {}
    /// Glass, after water and before the finish. One sample, no depth write.
    fn transparent(&self, pass: &mut RenderPass<'_>) {}
}
impl Actors for () {}
