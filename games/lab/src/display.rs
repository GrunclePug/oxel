//! A separate UI layer for live controls and for reproducible captures.
use crate::{
    game::Game,
    hud::{self, Hud},
    making::{Place, Steps},
};
use egui::{Context, FullOutput, RawInput};
use egui_wgpu::{Renderer, ScreenDescriptor};
use oxel_ground_render::Gpu;
use std::time::Duration;

pub struct Display {
    pub ctx: Context,
    pub hud: Hud,
    renderer: Renderer,
}
impl Display {
    pub fn new(gpu: &Gpu, format: wgpu::TextureFormat) -> Self {
        let ctx = Context::default();
        let hud = Hud::new(&ctx);
        let renderer = Renderer::new(&gpu.device, format, Default::default());
        Self { ctx, hud, renderer }
    }
    pub fn ui(&mut self, input: RawInput, game: &mut Game, elapsed: Option<f64>) -> FullOutput {
        self.ctx
            .run_ui(input, |ui| self.hud.draw(ui, game, elapsed))
    }
    /// What there is to see before the world.
    pub fn opening(
        &self,
        input: RawInput,
        place: Place,
        steps: &Steps,
        compiled: (u32, u32, Duration),
    ) -> FullOutput {
        self.ctx
            .run_ui(input, |ui| hud::opening(ui, place, steps, compiled))
    }
    pub fn paint(
        &mut self,
        gpu: &Gpu,
        encoder: wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        size: [u32; 2],
        out: FullOutput,
    ) {
        self.paint_timed(gpu, encoder, view, size, out, None);
    }
    pub fn paint_timed(
        &mut self,
        gpu: &Gpu,
        mut encoder: wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        size: [u32; 2],
        out: FullOutput,
        mut meter: Option<&mut oxel_ground_render::Meter>,
    ) -> Duration {
        let FullOutput {
            shapes,
            pixels_per_point,
            mut textures_delta,
            ..
        } = out;
        let scene = self.ctx.tessellate(shapes, pixels_per_point);
        let screen = ScreenDescriptor {
            size_in_pixels: size,
            pixels_per_point,
        };
        for (id, images) in textures_delta.set.drain() {
            for image in images {
                self.renderer
                    .update_texture(&gpu.device, &gpu.queue, id, &image);
            }
        }
        let extra =
            self.renderer
                .update_buffers(&gpu.device, &gpu.queue, &mut encoder, &scene, &screen);
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Instruments"),
                timestamp_writes: meter
                    .as_deref_mut()
                    .and_then(|m| m.last_pass("Instruments")),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            self.renderer
                .render(&mut pass.forget_lifetime(), &scene, &screen);
        }
        if let Some(meter) = meter {
            meter.end_live(&mut encoder);
        }
        let commands = extra.into_iter().chain([encoder.finish()]);
        let before = std::time::Instant::now();
        gpu.queue.submit(commands);
        let submission = before.elapsed();
        for id in textures_delta.free.drain() {
            self.renderer.free_texture(&id);
        }
        submission
    }
}
