//! The contact sheet of an effect: neighbouring frames side by side, what the
//! effect adds to each, and what is left over once the movement is taken out.
use super::{Judge, KEPT, Layer, Take};
use crate::{
    display::Display,
    hud::{AMBER, DIM, INK, PAPER, bold, text},
};
use anyhow::Result;
use egui::{Align2, Color32, ColorImage, Pos2, Rect, TextureOptions, pos2, vec2};
use glam::{DVec3, DVec4};
use image::{Rgba, RgbaImage};
use oxel_ground::Location;
use oxel_ground_render::{Gpu, camera::NEAR, offscreen};
use std::collections::VecDeque;

const SHOWN: usize = KEPT - 1;
const CROP: [usize; 2] = [300, 190];
const GAP: usize = 4;
const MARGIN: usize = 150;
/// What is left over is drawn this much stronger, around grey.
const GAIN: f32 = 4.;

/// Where most is left over, as a place in the world.
fn worst(layer: &Layer, rest: &[f32]) -> Location {
    const BLOCK: usize = 48;
    let [wide, high] = layer.size;
    let across = wide.div_ceil(BLOCK);
    let mut sums = vec![0.; across * high.div_ceil(BLOCK)];
    for (k, v) in rest
        .iter()
        .enumerate()
        .filter(|(k, v)| v.is_finite() && layer.weight[*k] > 0.)
    {
        sums[k / wide / BLOCK * across + k % wide / BLOCK] += v.abs();
    }
    // Nothing left over anywhere gives the middle.
    let middle = (high / 2 / BLOCK) * across + wide / 2 / BLOCK;
    let found = (0..sums.len())
        .max_by(|&a, &b| sums[a].total_cmp(&sums[b]))
        .filter(|&b| sums[b] > 0.);
    let block = found.unwrap_or(middle);
    let pixel = |n: usize, size: usize| (n * BLOCK + BLOCK / 2).min(size - 1);
    let (x, y) = (pixel(block % across, wide), pixel(block / across, high));
    let depth = f64::from(layer.depth[y * wide + x]);
    let depth = if depth > 0. {
        depth
    } else {
        f64::from(layer.lens.range)
    };
    let ndc = [
        2. * (x as f64 + 0.5) / wide as f64 - 1.,
        1. - 2. * (y as f64 + 0.5) / high as f64,
    ];
    let at = layer
        .lens
        .inverse
        .project_point3(DVec3::new(ndc[0], ndc[1], NEAR / depth));
    layer.lens.anchor.translated(at.to_array())
}

/// The three rows of one movement, cut out around the worst place in the middle of the
/// frames that are kept. Of those the newest is first.
pub fn strips(pictures: &VecDeque<RgbaImage>, Judge { frames, next, .. }: &Judge) -> RgbaImage {
    let [wide, high] = frames[0].size;
    // The newest frame has no next one yet.
    let shown = || pictures.iter().zip(frames).skip(1).zip(next).rev();
    let ((_, layer), rest) = shown()
        .nth(SHOWN / 2)
        .expect("as many frames as a sheet shows");
    let place = worst(layer, rest);
    let size = [SHOWN * (CROP[0] + GAP) - GAP, 3 * (CROP[1] + GAP) - GAP];
    let mut out = RgbaImage::from_pixel(size[0] as u32, size[1] as u32, Rgba([15, 22, 25, 255]));
    for (column, ((picture, layer), next)) in shown().enumerate() {
        let lens = &layer.lens;
        let p = DVec3::from_array(place.relative_to(lens.anchor));
        let clip = lens.view_proj.as_dmat4() * DVec4::from((p, 1.));
        let at = |ndc: f64, size: usize, crop: usize| {
            let centre = (ndc * 0.5 + 0.5) * size as f64;
            (centre - crop as f64 / 2.).clamp(0., size.saturating_sub(crop) as f64) as usize
        };
        let corner = [
            at(clip.x / clip.w, wide, CROP[0]),
            at(-clip.y / clip.w, high, CROP[1]),
        ];
        for y in 0..CROP[1].min(high) {
            for x in 0..CROP[0].min(wide) {
                let k = (corner[1] + y) * wide + corner[0] + x;
                let grey = |v: f32| {
                    let v = if v.is_finite() { (128. + v) as u8 } else { 128 };
                    Rgba([v, v, v, 255])
                };
                // A surface is the picture itself, so show the detail it is judged by.
                let part = if layer.surface {
                    layer.value[k] - 128.
                } else {
                    layer.value[k]
                };
                let rest = if layer.weight[k] > 0. {
                    GAIN * next[k]
                } else {
                    0.
                };
                let left = (column * (CROP[0] + GAP) + x) as u32;
                for (row, colour) in [
                    picture[((corner[0] + x) as u32, (corner[1] + y) as u32)],
                    grey(part),
                    grey(rest),
                ]
                .into_iter()
                .enumerate()
                {
                    out.put_pixel(left, (row * (CROP[1] + GAP) + y) as u32, colour);
                }
            }
        }
    }
    out
}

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
