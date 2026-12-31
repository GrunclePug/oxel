//! Temporal history, depth prepass, and reprojection for half-resolution volumetric clouds.
//!
//! On steady frames only a 2x2 sub-pixel quarter-resolution grid is raymarched (1/16 of full
//! resolution), and the half-resolution cloud buffer reprojects previous history with depth
//! validation and neighborhood clamping (Nubis 2015, Hillaire 2016). Cuts, fast turns,
//! disocclusions, resize, weather resets, and lighting jumps reject stale history cleanly.
use crate::{
    gpu::*,
    meter::Meter,
    targets::{Coverage, Layer},
};
use bytemuck::{Pod, Zeroable};
use glam::{DVec3, Vec3, Vec4};
use wgpu::*;

/// Half-res depth texture format holding (min_z, max_z) in reversed-Z.
const HALF_DEPTH: TextureFormat = TextureFormat::Rg32Float;
/// Camera turns above this cosine (about 25 deg in one frame) refresh at full half-res.
const TURN_CUT_COS: f64 = 0.90;
/// Field-of-view jump (rad) that invalidates cloud history.
const FOV_CUT_RAD: f64 = 0.15;
/// Single-frame sun direction dot below this (~3.6 deg) invalidates cloud history.
const SUN_CUT_COS: f32 = 0.998;
/// Relative lighting shift above this invalidates cloud history.
const LIGHT_CUT_REL: f32 = 0.20;
/// Single-frame cloud wind drift above this (m) invalidates history (clock jump).
const DRIFT_CUT_M: f64 = 400.0;

/// Uniform parameters shared by the cloud march and temporal resolve passes.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct CloudReproj {
    /// World wind drift since the previous frame (x, 0, z) in m, and `over_land` (0 or 1) in w.
    pub drift_and_over: Vec4,
    /// Frame beat counter, history valid flag (0 or 1), dynamic change boost (0..1),
    /// and camera turn angle (rad).
    pub state: Vec4,
    /// Half-resolution dimensions: width, height, 1/width, 1/height.
    pub half_size: Vec4,
    /// Quarter-resolution dimensions: width, height, 1/width, 1/height.
    pub quarter_size: Vec4,
}

/// Dynamic motion and state signals exported by [`super::Deck`] each frame.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CloudMotion {
    /// `-moved` in metres (east, north) of the drifting cloud pattern.
    pub origin: [f64; 2],
    /// `[sin, cos]` of north from +Z towards +X.
    pub north: [f64; 2],
    /// Blend state `(share, left)` between the two cloud volumes.
    pub blend: [f32; 2],
    /// Incremented whenever an unrelated cloud state replaces the old one.
    pub reset_gen: u64,
    /// Active rocket wake puff count.
    pub puffs: usize,
    /// Whether rain is active in the cloud box.
    pub rainy: bool,
}

/// Snapshot of the current frame's camera, cloud, and lighting state for temporal tracking.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FrameInput {
    pub size: [u32; 2],
    pub forward: DVec3,
    pub fov: f64,
    pub prev_camera_valid: bool,
    pub over_land: bool,
    pub view: u8,
    pub sun: Vec3,
    pub aloft: Vec3,
    pub above: Vec3,
    pub deck_cover: f32,
    pub deck_boils: f32,
    pub deck_look: [Vec4; 4],
    pub wisps: f32,
    pub ice: (f32, u64),
    pub motion: CloudMotion,
}

/// Decision produced by [`Tracker::step`] for one frame.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Step {
    pub uniform: CloudReproj,
    pub drift_known: bool,
    /// When false, the renderer runs a crisp half-resolution march instead of quarter-res + resolve.
    pub use_history: bool,
}

#[derive(Clone, Copy, Debug)]
struct PrevState {
    size: [u32; 2],
    forward: DVec3,
    fov: f64,
    over_land: bool,
    view: u8,
    sun: Vec3,
    aloft: Vec3,
    above: Vec3,
    deck_cover: f32,
    deck_boils: f32,
    deck_look: [Vec4; 4],
    wisps: f32,
    ice: (f32, u64),
    motion: CloudMotion,
}

/// CPU-side temporal validity, wind-drift, and dynamic-change tracker for cloud history.
#[derive(Default)]
pub(crate) struct Tracker {
    prev: Option<PrevState>,
    beat: u32,
}

fn rel_diff(a: Vec3, b: Vec3) -> f32 {
    let scale = a.length().max(b.length()).max(1e-3);
    a.distance(b) / scale
}

fn same_look(mut last: [Vec4; 4], mut now: [Vec4; 4]) -> bool {
    // Range follows the eye's height and the upper cover fades between volumes.
    let range = (last[1].y - now[1].y).abs();
    let cover = (last[3].z - now[3].z).abs();
    last[1].y = 0.;
    now[1].y = 0.;
    last[3].z = 0.;
    now[3].z = 0.;
    last == now && range <= 400. && cover <= 0.05
}

impl Tracker {
    /// Drop history so the next cloudy frame marches at full half-resolution.
    pub fn invalidate(&mut self) {
        self.prev = None;
    }

    /// Advance one cloudy frame and decide whether history may be reprojected.
    pub fn step(&mut self, input: FrameInput) -> Step {
        let half = input.size.map(|s| s.div_ceil(2).max(1));
        let quarter = half.map(|s| s.div_ceil(2).max(1));
        let half_size = Vec4::new(
            half[0] as f32,
            half[1] as f32,
            1. / half[0] as f32,
            1. / half[1] as f32,
        );
        let quarter_size = Vec4::new(
            quarter[0] as f32,
            quarter[1] as f32,
            1. / quarter[0] as f32,
            1. / quarter[1] as f32,
        );

        let mut use_history = false;
        let mut drift = Vec3::ZERO;
        let mut drift_known = false;
        let mut change_boost = 0.0_f32;
        let mut turn_rad = 0.0_f32;

        if input.prev_camera_valid
            && let Some(prev) = self.prev
            && prev.size == input.size
            && prev.over_land == input.over_land
            && prev.view == input.view
            && prev.motion.rainy == input.motion.rainy
            && prev.motion.reset_gen == input.motion.reset_gen
            && same_look(prev.deck_look, input.deck_look)
            && prev.ice == input.ice
            && (prev.wisps - input.wisps).abs() < 1e-5
            && (prev.fov - input.fov).abs() <= FOV_CUT_RAD
            && (prev.deck_cover - input.deck_cover).abs() <= 0.05
            && (prev.motion.blend[1] - input.motion.blend[1]).abs() <= 0.10
        {
            let fwd_dot = prev.forward.dot(input.forward).clamp(-1.0, 1.0);
            let sun_dot = prev.sun.dot(input.sun);
            let light_delta =
                rel_diff(prev.aloft, input.aloft).max(rel_diff(prev.above, input.above));
            let boils_delta = {
                let d = (input.deck_boils - prev.deck_boils).abs();
                d.min((1.0 - d).abs())
            };
            // `origin` is `-moved` in metres east/north, so `prev - now` is how far clouds moved.
            let drift_en = [
                prev.motion.origin[0] - input.motion.origin[0],
                prev.motion.origin[1] - input.motion.origin[1],
            ];
            let drift_m = (drift_en[0] * drift_en[0] + drift_en[1] * drift_en[1]).sqrt();

            // A lighting change or fast turn forces a fresh march, but the wind still
            // carries the same cloud from the previous picture.
            if boils_delta <= 0.02 && drift_m <= DRIFT_CUT_M {
                drift_known = true;
                // Convert cloud drift (east, north) back to world (x, z), matching `Deck::trail`.
                let [sine, cosine] = input.motion.north;
                let dx = drift_en[1] * sine - drift_en[0] * cosine;
                let dz = drift_en[0] * sine + drift_en[1] * cosine;
                drift = Vec3::new(dx as f32, 0., dz as f32);
            }
            if fwd_dot >= TURN_CUT_COS
                && sun_dot >= SUN_CUT_COS
                && light_delta <= LIGHT_CUT_REL
                && drift_known
            {
                use_history = true;
                // 2 * sin(theta / 2) matches theta accurately across 0..25 deg without libm.
                turn_rad = (2.0 * (1.0 - fwd_dot).max(0.0)).sqrt() as f32;
                let left_delta = (input.motion.blend[1] - prev.motion.blend[1]).abs();
                let wake_delta = if input.motion.puffs != prev.motion.puffs {
                    0.20
                } else {
                    0.0
                };
                change_boost = (light_delta * 3.0)
                    .max(left_delta * 4.0)
                    .max(boils_delta * 20.0)
                    .max((drift_m / 80.0).min(0.4) as f32)
                    .max(wake_delta)
                    .clamp(0.0, 0.75);
            }
        }

        let beat = if use_history {
            self.beat = self.beat.wrapping_add(1);
            self.beat
        } else {
            self.beat = 0;
            0
        };

        self.prev = Some(PrevState {
            size: input.size,
            forward: input.forward,
            fov: input.fov,
            over_land: input.over_land,
            view: input.view,
            sun: input.sun,
            aloft: input.aloft,
            above: input.above,
            deck_cover: input.deck_cover,
            deck_boils: input.deck_boils,
            deck_look: input.deck_look,
            wisps: input.wisps,
            ice: input.ice,
            motion: input.motion,
        });

        Step {
            uniform: CloudReproj {
                drift_and_over: drift.extend(f32::from(u8::from(input.over_land))),
                state: Vec4::new(
                    (beat & 255) as f32,
                    f32::from(u8::from(use_history)),
                    change_boost,
                    turn_rad,
                ),
                half_size,
                quarter_size,
            },
            drift_known,
            use_history,
        }
    }
}

/// Bind group layout for group 1 of `billows_march_fs` and `billows_full_fs`.
pub(crate) fn march_layout(device: &Device) -> BindGroupLayout {
    device.create_bind_group_layout(&BindGroupLayoutDescriptor {
        label: Some("Cloud march inputs"),
        entries: &[
            texture_entry(
                0,
                TextureSampleType::Float { filterable: false },
                TextureViewDimension::D2,
            ),
            BindGroupLayoutEntry {
                visibility: ShaderStages::FRAGMENT,
                ..uniform_entry(1)
            },
        ],
    })
}

/// Style-independent pipelines for half-res depth reduction and temporal cloud resolve.
pub(crate) struct Pipelines {
    depth_msaa_layout: BindGroupLayout,
    depth_single_layout: BindGroupLayout,
    resolve_layout: BindGroupLayout,
    depth_msaa: RenderPipeline,
    depth_single: RenderPipeline,
    resolve: RenderPipeline,
    pub(crate) frame_group: BindGroup,
    uniform: Buffer,
}

/// Inputs to one frame of cloud depth reduction, marching, and temporal resolve.
pub(crate) struct Draw<'a> {
    pub targets: &'a Targets,
    pub billows_tex: &'a Texture,
    pub billows_view: &'a TextureView,
    pub plain_light: &'a BindGroup,
    pub cloud_cells: &'a BindGroup,
    pub march_pipeline: &'a RenderPipeline,
    pub full_pipeline: &'a RenderPipeline,
    pub msaa_depth: bool,
    pub use_history: bool,
}

/// The screen passes that only need the frame, without all the scene textures.
pub(crate) fn frame_layout(device: &Device) -> BindGroupLayout {
    device.create_bind_group_layout(&BindGroupLayoutDescriptor {
        label: Some("Frame for clouds and sample resolve"),
        entries: &[BindGroupLayoutEntry {
            visibility: ShaderStages::FRAGMENT | ShaderStages::COMPUTE,
            ..uniform_entry(0)
        }],
    })
}

impl Pipelines {
    pub fn new(device: &Device, frame_uniform: &Buffer, frame_layout: &BindGroupLayout) -> Self {
        let depth_msaa_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("Cloud MSAA depth"),
            entries: &[BindGroupLayoutEntry {
                binding: 0,
                visibility: ShaderStages::FRAGMENT,
                ty: BindingType::Texture {
                    sample_type: TextureSampleType::Depth,
                    view_dimension: TextureViewDimension::D2,
                    multisampled: true,
                },
                count: None,
            }],
        });
        let depth_single_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("Cloud single depth"),
            entries: &[texture_entry(
                0,
                TextureSampleType::Depth,
                TextureViewDimension::D2,
            )],
        });
        let unfilterable = TextureSampleType::Float { filterable: false };
        let resolve_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("Cloud temporal resolve"),
            entries: &[
                BindGroupLayoutEntry {
                    visibility: ShaderStages::FRAGMENT,
                    ..uniform_entry(0)
                },
                texture_entry(1, unfilterable, TextureViewDimension::D2),
                texture_entry(2, unfilterable, TextureViewDimension::D2),
                texture_entry(3, unfilterable, TextureViewDimension::D2),
                texture_entry(4, unfilterable, TextureViewDimension::D2),
                texture_entry(5, unfilterable, TextureViewDimension::D2),
            ],
        });
        let picture = crate::picture::wgsl();
        let module = shader(
            device,
            "Cloud reprojection",
            &[
                &picture,
                include_str!("../../shaders/frame.wgsl"),
                include_str!("../../shaders/deck_reproject.wgsl"),
            ],
        );
        let depth_msaa = Pipeline {
            label: "Cloud depth (MSAA)",
            shader: &module,
            layouts: &[Some(frame_layout), Some(&depth_msaa_layout)],
            buffers: &[],
            vertex: "reproj_vs",
            fragment: Some("depth_msaa_fs"),
            format: HALF_DEPTH,
            depth: None,
            blend: None,
            cull: None,
            samples: 1,
        }
        .create(device);
        let depth_single = Pipeline {
            label: "Cloud depth",
            shader: &module,
            layouts: &[Some(frame_layout), Some(&depth_single_layout)],
            buffers: &[],
            vertex: "reproj_vs",
            fragment: Some("depth_single_fs"),
            format: HALF_DEPTH,
            depth: None,
            blend: None,
            cull: None,
            samples: 1,
        }
        .create(device);
        let resolve = Pipeline {
            label: "Clouds reproject",
            shader: &module,
            layouts: &[Some(frame_layout), Some(&resolve_layout)],
            buffers: &[],
            vertex: "reproj_vs",
            fragment: Some("resolve_fs"),
            format: HDR,
            depth: None,
            blend: None,
            cull: None,
            samples: 1,
        }
        .create_for(device, &[(HDR, None), (HDR, None)]);
        let frame_group = group(device, frame_layout, &[frame_uniform.as_entire_binding()]);
        let uniform = device.create_buffer(&BufferDescriptor {
            label: Some("Cloud reprojection parameters"),
            size: size_of::<CloudReproj>() as u64,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            depth_msaa_layout,
            depth_single_layout,
            resolve_layout,
            depth_msaa,
            depth_single,
            resolve,
            frame_group,
            uniform,
        }
    }

    pub fn upload(&self, gpu: &Gpu, reproj: &CloudReproj) {
        gpu.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(reproj));
    }

    pub fn targets(
        &self,
        device: &Device,
        march_layout: &BindGroupLayout,
        size: [u32; 2],
        covered: &Coverage,
        opaque: &Layer,
    ) -> Targets {
        let half = size.map(|s| s.div_ceil(2).max(1));
        let quarter = half.map(|s| s.div_ceil(2).max(1));
        let attach = TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING;
        let half_depth = texture(device, "Cloud half depth", half, HALF_DEPTH, attach)
            .create_view(&Default::default());
        let march_color = texture(device, "Cloud quarter march", quarter, HDR, attach)
            .create_view(&Default::default());
        let march_meta = texture(device, "Cloud quarter meta", quarter, HDR, attach)
            .create_view(&Default::default());
        let cur_meta_tex = texture(
            device,
            "Cloud metadata",
            half,
            HDR,
            attach | TextureUsages::COPY_SRC,
        );
        let cur_meta = cur_meta_tex.create_view(&Default::default());
        let prev_color_tex = texture(
            device,
            "Cloud history colour",
            half,
            HDR,
            TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        );
        let prev_color = prev_color_tex.create_view(&Default::default());
        let prev_meta_tex = texture(
            device,
            "Cloud history metadata",
            half,
            HDR,
            TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        );
        let prev_meta = prev_meta_tex.create_view(&Default::default());
        let depth_msaa = group(
            device,
            &self.depth_msaa_layout,
            &[BindingResource::TextureView(&covered.depth)],
        );
        let depth_single = group(
            device,
            &self.depth_single_layout,
            &[BindingResource::TextureView(&opaque.z)],
        );
        let march = group(
            device,
            march_layout,
            &[
                BindingResource::TextureView(&half_depth),
                self.uniform.as_entire_binding(),
            ],
        );
        let resolve = group(
            device,
            &self.resolve_layout,
            &[
                self.uniform.as_entire_binding(),
                BindingResource::TextureView(&half_depth),
                BindingResource::TextureView(&march_color),
                BindingResource::TextureView(&march_meta),
                BindingResource::TextureView(&prev_color),
                BindingResource::TextureView(&prev_meta),
            ],
        );
        Targets {
            half_depth,
            march_color,
            march_meta,
            cur_meta_tex,
            cur_meta,
            prev_color_tex,
            prev_meta_tex,
            depth_msaa,
            depth_single,
            march,
            resolve,
        }
    }

    /// Run half-res depth prepass, quarter-res or full half-res march, temporal resolve,
    /// and update the history textures for the next frame.
    pub fn record(&self, cmd: &mut CommandEncoder, meter: &mut Meter, draw: Draw<'_>) {
        let Draw {
            targets,
            billows_tex,
            billows_view,
            plain_light,
            cloud_cells,
            march_pipeline,
            full_pipeline,
            msaa_depth,
            use_history,
        } = draw;
        // 1. Reduce opaque scene depth to half-res (min_z, max_z).
        {
            let label = if msaa_depth {
                "Cloud depth (MSAA)"
            } else {
                "Cloud depth"
            };
            let mut p =
                crate::targets::pass(cmd, meter, label, Some(&targets.half_depth), None, true);
            p.set_bind_group(0, &self.frame_group, &[]);
            p.set_bind_group(
                1,
                if msaa_depth {
                    &targets.depth_msaa
                } else {
                    &targets.depth_single
                },
                &[],
            );
            p.set_pipeline(if msaa_depth {
                &self.depth_msaa
            } else {
                &self.depth_single
            });
            p.draw(0..3, 0..1);
        }

        if use_history {
            // 2a. March 1/4 of half-res pixels (1/16 of full-res) into compact quarter-res buffers.
            mrt_pass(
                cmd,
                meter,
                "Clouds",
                [&targets.march_color, &targets.march_meta],
                |p| {
                    p.set_bind_group(0, plain_light, &[]);
                    p.set_bind_group(1, &targets.march, &[]);
                    p.set_bind_group(3, cloud_cells, &[]);
                    p.set_pipeline(march_pipeline);
                    p.draw(0..3, 0..1);
                },
            );
            // 2b. Reproject previous half-res history and resolve with fresh quarter-res samples.
            mrt_pass(
                cmd,
                meter,
                "Clouds reproject",
                [billows_view, &targets.cur_meta],
                |p| {
                    p.set_bind_group(0, &self.frame_group, &[]);
                    p.set_bind_group(1, &targets.resolve, &[]);
                    p.set_pipeline(&self.resolve);
                    p.draw(0..3, 0..1);
                },
            );
        } else {
            // First frame, cut, resize, or major change: crisp half-res march directly into output.
            mrt_pass(
                cmd,
                meter,
                "Clouds",
                [billows_view, &targets.cur_meta],
                |p| {
                    p.set_bind_group(0, plain_light, &[]);
                    p.set_bind_group(1, &targets.march, &[]);
                    p.set_bind_group(3, cloud_cells, &[]);
                    p.set_pipeline(full_pipeline);
                    p.draw(0..3, 0..1);
                },
            );
        }

        // 3. Copy resolved current half-res clouds and metadata into history for the next frame.
        cmd.copy_texture_to_texture(
            billows_tex.as_image_copy(),
            targets.prev_color_tex.as_image_copy(),
            billows_tex.size(),
        );
        cmd.copy_texture_to_texture(
            targets.cur_meta_tex.as_image_copy(),
            targets.prev_meta_tex.as_image_copy(),
            targets.cur_meta_tex.size(),
        );
    }
}

fn mrt_pass(
    cmd: &mut CommandEncoder,
    meter: &mut Meter,
    label: &'static str,
    views: [&TextureView; 2],
    draw: impl FnOnce(&mut RenderPass<'_>),
) {
    let colors = views.map(|view| {
        Some(RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: Operations {
                load: LoadOp::Clear(Color::TRANSPARENT),
                store: StoreOp::Store,
            },
        })
    });
    let mut p = cmd.begin_render_pass(&RenderPassDescriptor {
        label: Some(label),
        color_attachments: &colors,
        timestamp_writes: meter.pass(label),
        ..Default::default()
    });
    draw(&mut p);
}

/// Per-viewport targets for depth-aware temporal cloud rendering.
pub(crate) struct Targets {
    half_depth: TextureView,
    march_color: TextureView,
    march_meta: TextureView,
    cur_meta_tex: Texture,
    pub cur_meta: TextureView,
    prev_color_tex: Texture,
    prev_meta_tex: Texture,
    depth_msaa: BindGroup,
    depth_single: BindGroup,
    march: BindGroup,
    resolve: BindGroup,
}

/// Confirm the Rust struct layout matches `Frame`'s usage expectations (64 bytes, 16-byte aligned).
const _: () = assert!(size_of::<CloudReproj>() == 64);

#[cfg(test)]
mod tests {
    use super::*;

    fn base_input() -> FrameInput {
        FrameInput {
            size: [1920, 1080],
            forward: DVec3::Z,
            fov: 0.84,
            prev_camera_valid: true,
            over_land: false,
            view: 0,
            sun: Vec3::new(0.0, 0.6, 0.8).normalize(),
            aloft: Vec3::splat(10.0),
            above: Vec3::splat(3.0),
            deck_cover: 0.5,
            deck_boils: 0.1,
            deck_look: [Vec4::ONE; 4],
            wisps: 1.0,
            ice: (0., 0),
            motion: CloudMotion {
                origin: [100.0, 200.0],
                north: [0.0, 1.0],
                blend: [0.5, 1.0],
                reset_gen: 1,
                puffs: 0,
                rainy: false,
            },
        }
    }

    #[test]
    fn first_frame_and_steady_frames_advance_beat() {
        let mut tracker = Tracker::default();
        let a = tracker.step(base_input());
        assert!(!a.use_history);
        assert_eq!(a.uniform.state.x, 0.0);
        assert_eq!(a.uniform.state.y, 0.0);

        let b = tracker.step(base_input());
        assert!(b.use_history);
        assert_eq!(b.uniform.state.x, 1.0);
        assert_eq!(b.uniform.state.y, 1.0);
        assert_eq!(b.uniform.state.w, 0.0);

        let c = tracker.step(base_input());
        assert!(c.use_history);
        assert_eq!(c.uniform.state.x, 2.0);
    }

    #[test]
    fn climbing_and_a_fading_layer_keep_history() {
        let mut tracker = Tracker::default();
        let mut view = base_input();
        view.deck_look[1].y = 80_000.;
        view.deck_look[3].z = 0.2;
        assert!(!tracker.step(view).use_history);
        for _ in 0..4 {
            view.deck_look[1].y += 8.;
            view.deck_look[3].z += 0.01;
            assert!(tracker.step(view).use_history);
        }
        view.deck_look[1].z += 2.;
        assert!(!tracker.step(view).use_history);
    }

    #[test]
    fn cuts_fast_turns_and_state_jumps_reject_history() {
        let mut tracker = Tracker::default();
        tracker.step(base_input());

        // Camera cut (prev_camera_valid = false).
        let cut = tracker.step(FrameInput {
            prev_camera_valid: false,
            ..base_input()
        });
        assert!(!cut.use_history);

        // Recover on steady frame.
        assert!(tracker.step(base_input()).use_history);

        // Fast turn beyond ~25 degrees rejects history.
        let fast = tracker.step(FrameInput {
            forward: DVec3::new(0.55, 0.0, 0.835).normalize(),
            ..base_input()
        });
        assert!(!fast.use_history);
        assert!(fast.drift_known && !cut.drift_known);

        // Moderate turn (~8 degrees) keeps history with nonzero turn_rad.
        let moderate = tracker.step(FrameInput {
            forward: DVec3::new(0.42, 0.0, 0.907).normalize(),
            ..base_input()
        });
        assert!(moderate.use_history);
        assert!(moderate.uniform.state.w > 0.1 && moderate.uniform.state.w < 0.25);

        // Toggling over_land, rain, CloudLook, or sun jump rejects history.
        for changed in [
            FrameInput {
                over_land: true,
                ..base_input()
            },
            FrameInput {
                motion: CloudMotion {
                    rainy: true,
                    ..base_input().motion
                },
                ..base_input()
            },
            FrameInput {
                motion: CloudMotion {
                    reset_gen: 2,
                    ..base_input().motion
                },
                ..base_input()
            },
            FrameInput {
                sun: Vec3::new(0.3, 0.6, 0.74).normalize(),
                ..base_input()
            },
            FrameInput {
                aloft: Vec3::splat(20.0),
                ..base_input()
            },
            FrameInput {
                size: [1280, 720],
                ..base_input()
            },
        ] {
            tracker.invalidate();
            tracker.step(base_input());
            assert!(!tracker.step(changed).use_history);
        }
    }

    #[test]
    fn wind_drift_projects_from_east_north_to_world_xz() {
        let mut tracker = Tracker::default();
        let mut input = base_input();
        // North pointing along +X (sin = 1, cos = 0): east is +Z, north is +X.
        input.motion.north = [1.0, 0.0];
        tracker.step(input);

        // Cloud moved +10 m east and +3 m north -> origin (-moved) decreased by (10, 3).
        input.motion.origin = [90.0, 197.0];
        let step = tracker.step(input);
        assert!(step.use_history);
        assert!((step.uniform.drift_and_over.x - 3.0).abs() < 1e-4);
        assert!((step.uniform.drift_and_over.z - 10.0).abs() < 1e-4);
    }
}
