//! Optional Vulkan device and per-camera NVIDIA Ray Reconstruction.
mod guides;
#[cfg(test)]
mod tests;
use crate::{
    Gpu, HDR, Lens, Meter, Screen, Settings, Upscale, camera, gpu::texture, targets::Gbuffer,
};
use anyhow::{Result, ensure};
use dlss_wgpu::{
    DlssFeatureFlags as Flags, DlssPerfQualityMode as Quality, DlssSdk, FeatureSupport,
    ray_reconstruction::{
        DlssRayReconstruction as RayReconstruction, DlssRayReconstructionDepthMode as Depth,
        DlssRayReconstructionRenderParameters as Parameters,
        DlssRayReconstructionRoughnessMode as Roughness,
        DlssRayReconstructionSpecularGuide as Specular,
    },
};
use glam::DMat4;
use std::sync::{Arc, Mutex, OnceLock};
use uuid::Uuid;
use wgpu::*;

// A stable project GUID for Oxel. All three NGX entry points need the same one.
const PROJECT: Uuid = uuid::uuid!("d26b80d0-754a-4632-9ab8-bbb731dbba07");

/// What a device has of DLSS for all its cameras.
pub(crate) struct Runtime {
    sdk: Arc<Mutex<DlssSdk>>,
    guides: OnceLock<RenderPipeline>,
    /// Held by whoever compiles them.
    making: Mutex<()>,
}

impl Runtime {
    /// The pipeline of the guides, from the thread that prepares the others, or else when
    /// the first camera asks.
    pub fn guides(&self, gpu: &Gpu) -> Result<&RenderPipeline> {
        if let Some(ready) = self.guides.get() {
            return Ok(ready);
        }
        // Whoever comes second waits for the first one, and does not compile them again.
        let _one = self.making.lock().expect("nobody fails in here");
        if let Some(ready) = self.guides.get() {
            return Ok(ready);
        }
        let made = crate::checked(gpu, "DLSS guides", || guides::pipeline(&gpu.device))?;
        Ok(self.guides.get_or_init(|| made))
    }
}

pub(crate) fn instance() -> Option<Instance> {
    let mut support = FeatureSupport::default();
    let descriptor = InstanceDescriptor::new_without_display_handle();
    match dlss_wgpu::create_instance(PROJECT, &descriptor, &mut support) {
        Ok(instance) if support.ray_reconstruction_supported => Some(instance),
        Ok(_) => None,
        Err(e) => {
            eprintln!("DLSS Ray Reconstruction unavailable on this system ({e})");
            None
        }
    }
}

pub(crate) fn device(
    adapter: &Adapter,
    desc: &DeviceDescriptor<'_>,
) -> (Option<(Device, Queue)>, Option<Runtime>) {
    let info = adapter.get_info();
    if info.backend != Backend::Vulkan || info.vendor != 0x10de {
        return (None, None);
    }
    let mut support = FeatureSupport::default();
    let limits = Some(desc.required_limits.clone());
    let pair = match dlss_wgpu::request_device(PROJECT, adapter, desc, &mut support, limits) {
        Ok(pair) => pair,
        Err(e) => {
            eprintln!("DLSS Ray Reconstruction unavailable on this card ({e})");
            return (None, None);
        }
    };
    let sdk = if support.ray_reconstruction_supported {
        match DlssSdk::new(PROJECT, pair.0.clone()) {
            Ok(sdk) => Some(Runtime {
                sdk,
                guides: OnceLock::new(),
                making: Mutex::new(()),
            }),
            Err(e) => {
                eprintln!("DLSS initialization failed ({e})");
                None
            }
        }
    } else {
        None
    };
    (Some(pair), sdk)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Mode {
    output: [u32; 2],
    quality: Quality,
}

impl Mode {
    fn requested(settings: &Settings, output: [u32; 2]) -> Option<Self> {
        if !settings.rays || settings.view != 0 || settings.picture.bounce == 0 {
            return None;
        }
        let quality = match settings.picture.upscale {
            Upscale::DlssQuality => Quality::Quality,
            Upscale::DlssBalanced => Quality::Balanced,
            Upscale::DlssPerformance => Quality::Performance,
            _ => return None,
        };
        Some(Self { output, quality })
    }
}

/// One context per renderer. A failed mode falls back for the rest of its
/// lifetime, without allocating new GPU resources on every frame.
#[derive(Default)]
pub(crate) struct Reconstruction {
    mode: Option<Mode>,
    camera: Option<Camera>,
    /// The whole lens is under water. What it sees there has neither the depth nor the motion of
    /// the opaque scene, so the temporal resolve takes the picture until it is up again.
    rests: bool,
}

impl Reconstruction {
    /// The camera for a picture, also for one that it does not draw since no part of the lens
    /// is `above` the water.
    pub fn prepare(
        &mut self,
        gpu: &Gpu,
        settings: &Settings,
        output: [u32; 2],
        above: bool,
    ) -> Option<&Camera> {
        self.rests = !above;
        let requested = Mode::requested(settings, output);
        if requested != self.mode {
            self.camera = None;
            self.mode = requested;
            if let (Some(mode), Some(runtime)) = (requested, &gpu.dlss) {
                match Camera::new(gpu, runtime, mode) {
                    Ok(camera) => self.camera = Some(camera),
                    Err(e) => eprintln!(
                        "DLSS Ray Reconstruction unavailable ({e}), using temporal upscaling"
                    ),
                }
            }
        }
        let camera = self.camera.as_mut()?;
        camera.stale |= !above;
        Some(camera)
    }

    /// The one that this picture is drawn for.
    pub fn camera(&self) -> Option<&Camera> {
        self.camera.as_ref().filter(|_| !self.rests)
    }

    pub fn render(
        &mut self,
        gpu: &Gpu,
        cmd: &mut CommandEncoder,
        meter: &mut Meter,
        frame: Frame<'_>,
    ) -> Option<TextureView> {
        let camera = self.camera.as_mut().filter(|_| !self.rests)?;
        match camera.render(gpu, cmd, meter, frame) {
            Ok(()) => Some(camera.reconstructed.clone()),
            Err(e) => {
                eprintln!("DLSS Ray Reconstruction failed ({e}), using temporal upscaling");
                self.camera = None;
                None
            }
        }
    }
}

pub(crate) struct Camera {
    rr: RayReconstruction,
    guides: guides::Guides,
    opaque: TextureView,
    reconstructed: TextureView,
    first: bool,
    /// Pictures went by that it has not seen.
    stale: bool,
}

/// Where the lens was in the last picture, seen from the one of this one.
pub(crate) type Before = Option<DMat4>;

pub(crate) struct Frame<'a> {
    pub lens: &'a Lens,
    pub colour: &'a TextureView,
    pub depth: &'a TextureView,
    pub jitter: [f32; 2],
    pub reset: bool,
}

impl Camera {
    fn new(gpu: &Gpu, runtime: &Runtime, mode: Mode) -> Result<Self> {
        let device = &gpu.device;
        let rr = RayReconstruction::new(
            mode.output,
            mode.quality,
            Flags::InvertedDepth
                | Flags::LowResolutionMotionVectors
                | Flags::HighDynamicRange
                | Flags::AlphaUpscaling,
            Roughness::Packed,
            Depth::Hardware,
            runtime.sdk.clone(),
            device,
            &gpu.queue,
        )?;
        let size = rr.render_resolution();
        ensure!(
            size.into_iter()
                .zip(mode.output)
                .all(|(n, m)| n > 0 && n <= m),
            "invalid input resolution {size:?}"
        );
        let pipeline = runtime.guides(gpu)?.clone();
        let guides = guides::Guides::new(device, pipeline, size);
        let image = |name, size, usage| {
            texture(
                device,
                name,
                size,
                HDR,
                TextureUsages::TEXTURE_BINDING | usage,
            )
            .create_view(&Default::default())
        };
        let opaque = image("DLSS opaque light", size, TextureUsages::COPY_DST);
        let reconstructed = image(
            "Reconstructed HDR",
            mode.output,
            TextureUsages::STORAGE_BINDING | TextureUsages::RENDER_ATTACHMENT,
        );
        Ok(Self {
            rr,
            guides,
            opaque,
            reconstructed,
            first: true,
            stale: false,
        })
    }

    pub fn size(&self) -> [u32; 2] {
        self.rr.render_resolution()
    }

    pub fn jitter(&self, phase: u32) -> [f32; 2] {
        self.rr.suggested_jitter(phase, self.size())
    }

    pub fn surfaces(
        &self,
        gpu: &Gpu,
        cmd: &mut CommandEncoder,
        meter: &mut Meter,
        (lens, jitter, before): (&Lens, [f32; 2], Before),
        [combined, traced]: [bool; 2],
        (screen, gbuf, reflectance): (&Screen, &Gbuffer, &TextureView),
    ) {
        let view = guides::View {
            inverse: lens.inverse.as_mat4().to_cols_array(),
            before: before
                .map_or(DMat4::IDENTITY, |last| last * lens.inverse)
                .as_mat4()
                .to_cols_array(),
            jitter,
            output: self.rr.upscaled_resolution().map(|n| n as f32),
            traced: u32::from(traced),
            combined: u32::from(combined),
            known: u32::from(before.is_some()),
            unused: 0,
        };
        let surfaces = [
            &screen.opaque.z,
            &gbuf.normal_view,
            &gbuf.albedo_view,
            &gbuf.motion_view,
            &gbuf.mirror_view,
            &screen.resolved.view,
            reflectance,
        ];
        self.guides.draw(gpu, cmd, meter, view, surfaces);
    }

    pub fn before_transparency(&self, cmd: &mut CommandEncoder, light: &Texture) {
        cmd.copy_texture_to_texture(
            light.as_image_copy(),
            self.opaque.texture().as_image_copy(),
            light.size(),
        );
    }

    fn render(
        &mut self,
        gpu: &Gpu,
        cmd: &mut CommandEncoder,
        meter: &mut Meter,
        f: Frame<'_>,
    ) -> Result<()> {
        let [diffuse, specular, normal, distance, motion] = &self.guides.targets;
        let output = self.rr.upscaled_resolution();
        let (view, projection) = matrices(f.lens, output);
        let [w, h] = self.size();
        let params = Parameters {
            diffuse_albedo: diffuse,
            specular_albedo: specular,
            normals: normal,
            roughness: None,
            color: f.colour,
            depth: f.depth,
            motion_vectors: motion,
            specular_guide: Specular::SpecularHitDistance {
                texture_view: distance,
                world_to_view_rows_array: view,
                view_to_clip_rows_array: projection,
            },
            transparency_overlay: None,
            color_before_transparency: Some(&self.opaque),
            screen_space_subsurface_scattering_guide: None,
            depth_of_field_guide: None,
            responsivity_mask: None,
            alpha: None,
            dlss_output_alpha: None,
            dlss_output: &self.reconstructed,
            reset: f.reset || self.first || self.stale,
            // Both count how the lens shifts the picture right and down, in input pixels.
            jitter_offset: f.jitter,
            partial_texture_size: None,
            // From now to where it was, in input pixels.
            motion_vector_scale: Some([
                -(w as f32) / output[0] as f32,
                -(h as f32) / output[1] as f32,
            ]),
        };
        if self.first {
            // NGX writes through Vulkan, outside wgpu's initialization tracking.
            // Otherwise the first wgpu read clears the just-reconstructed image.
            drop(crate::targets::pass(
                cmd,
                meter,
                "Initialize DLSS output",
                Some(&self.reconstructed),
                None,
                true,
            ));
        }
        let end = meter.start_commands(gpu, cmd, "DLSS Ray Reconstruction");
        let commands = match self.rr.render(params, cmd, &gpu.adapter) {
            Ok(commands) => commands,
            Err(e) => {
                meter.end_commands(cmd, end);
                return Err(e.into());
            }
        };
        // dlss_wgpu records barriers in the caller's encoder. Its Vulkan
        // commands must follow that encoder immediately in the same submit.
        let after = gpu
            .device
            .create_command_encoder(&CommandEncoderDescriptor {
                label: Some("After DLSS Ray Reconstruction"),
            });
        let before = std::mem::replace(cmd, after);
        gpu.queue.submit([before.finish(), commands]);
        meter.end_commands(cmd, end);
        if self.first {
            eprintln!(
                "DLSS Ray Reconstruction active, {w}×{h} to {}×{}",
                output[0], output[1]
            );
        }
        (self.first, self.stale) = (false, false);
        Ok(())
    }
}

// Recover the world-to-view transform from the unjittered lens, retaining
// roll and the floating origin. The lens was built at the output aspect.
fn matrices(lens: &Lens, [w, h]: [u32; 2]) -> ([f32; 16], [f32; 16]) {
    let projection = glam::dcamera::rh::proj::directx::perspective_infinite_reverse(
        lens.fov,
        f64::from(w) / f64::from(h),
        camera::NEAR,
    );
    let view = projection.inverse() * lens.view_proj_f64;
    let rows = |m: DMat4| m.as_mat4().transpose().to_cols_array();
    (rows(view), rows(projection))
}
