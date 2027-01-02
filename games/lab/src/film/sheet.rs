//! Captions and layout of a lab film.
use super::Take;
use crate::{
    display::Display,
    hud::{AMBER, DIM, INK, PAPER, bold, text},
};
use anyhow::Result;
use egui::{Align2, Color32, ColorImage, Pos2, Rect, TextureOptions, pos2, vec2};
use image::RgbaImage;
use oxel_camera::capture::sheet::{CROP, GAP};
use oxel_ground_render::{Gpu, offscreen};

const MARGIN: usize = 150;
/// Writes captions in the hand of the lab.
pub struct Sheet<'a> {
    gpu: &'a Gpu,
    display: Display,
}
impl<'a> Sheet<'a> {
    pub fn new(gpu: &'a Gpu) -> Self {
        Self {
            gpu,
            display: Display::new(gpu, wgpu::TextureFormat::Rgba8Unorm),
        }
    }
    pub fn draw(&mut self, name: &str, caption: &str, takes: &[Take]) -> Result<RgbaImage> {
        const TOP: usize = 64;
        let strip = takes.first().map_or([0, 0], |t| {
            [t.strips.width(), t.strips.height()].map(|n| n as usize)
        });
        let step = strip[1] + 24;
        let size = [MARGIN + strip[0] + 16, TOP + takes.len() * step];
        let ctx = self.display.ctx.clone();
        let images: Vec<_> = (takes.iter())
            .map(|take| {
                let image = ColorImage::from_rgba_unmultiplied(strip, take.strips.as_raw());
                ctx.load_texture(&take.name, image, TextureOptions::NEAREST)
            })
            .collect();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                vec2(size[0] as f32, size[1] as f32),
            )),
            max_texture_side: Some(8192),
            ..Default::default()
        };
        let out = ctx.run_ui(input, |ui| {
            let p = ui.painter();
            p.rect_filled(ui.ctx().content_rect(), 0, INK);
            bold(p, pos2(20., 22.), Align2::LEFT_CENTER, name, 22., PAPER);
            text(p, pos2(20., 46.), Align2::LEFT_CENTER, caption, 13., DIM);
            for (i, (take, image)) in takes.iter().zip(&images).enumerate() {
                let y = (TOP + i * step) as f32;
                bold(
                    p,
                    pos2(20., y + 14.),
                    Align2::LEFT_CENTER,
                    &take.name,
                    16.,
                    AMBER,
                );
                let numbers = [
                    ("changes", take.flicker.change),
                    ("jitters", take.flicker.jitter),
                ];
                for (k, (what, share)) in numbers.into_iter().enumerate() {
                    let line = format!("{what} {:.1} %", 100. * share);
                    text(
                        p,
                        pos2(20., y + 38. + 18. * k as f32),
                        Align2::LEFT_CENTER,
                        line,
                        13.,
                        PAPER,
                    );
                }
                let rows = ["picture", "effect alone", "left over, 4 times"];
                for (k, row) in rows.into_iter().enumerate() {
                    let at = y + (k * (CROP[1] + GAP) + CROP[1] - 10) as f32;
                    text(p, pos2(20., at), Align2::LEFT_CENTER, row, 12., DIM);
                }
                let place = Rect::from_min_size(
                    pos2(MARGIN as f32, y),
                    vec2(strip[0] as f32, strip[1] as f32),
                );
                p.image(
                    image.id(),
                    place,
                    Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                    Color32::WHITE,
                );
            }
        });
        let size = size.map(|n| n as u32);
        let target = offscreen(&self.gpu.device, size);
        let view = target.create_view(&Default::default());
        let commands = self.gpu.device.create_command_encoder(&Default::default());
        self.display.paint(self.gpu, commands, &view, size, out);
        self.gpu.screenshot(&target)
    }
}
