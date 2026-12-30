//! Orthographic views of the actual indexed models. A cutout contributes
//! only where its picture covers the sample. Depth picks the front colour.
use glam::{Vec2, Vec3, Vec4};
use image::{RgbImage, Rgba, RgbaImage};
use oxel_ground_render::crowd::Picture;

pub fn page(Picture { colour, relief }: Picture) -> RgbaImage {
    let (w, h) = colour.dimensions();
    RgbaImage::from_fn(w, h, |x, y| {
        let [r, g, b] = colour.get_pixel(x, y).0;
        Rgba([r, g, b, relief.get_pixel(x, y).0[2]])
    })
}

pub fn read(bytes: &[u8]) -> RgbImage {
    image::load_from_memory(bytes)
        .expect("embedded picture")
        .into_rgb8()
}

#[derive(Clone, Copy)]
pub struct Point {
    pub at: Vec3,
    pub uv: Vec2,
    pub tint: Vec3,
    pub texture: Option<usize>,
}

pub struct Model {
    pub solid: bool,
    pub points: Vec<Point>,
    pub indices: Vec<u32>,
}

const SIDE: usize = 384;

#[derive(Clone, Copy)]
struct View {
    right: Vec3,
    up: Vec3,
    eye: Vec3,
    centre: Vec3,
    scale: f32,
    side: usize,
    ground: bool,
}

struct Mask {
    low: Vec2,
    high: Vec2,
    area: f32,
    colour: Vec3,
}

impl Model {
    fn views(&self, resolution: Option<f32>) -> [View; 5] {
        let low = self
            .points
            .iter()
            .map(|p| p.at)
            .fold(Vec3::INFINITY, Vec3::min);
        let high = self
            .points
            .iter()
            .map(|p| p.at)
            .fold(Vec3::NEG_INFINITY, Vec3::max);
        let centre = (low + high) * 0.5;
        let radius = self
            .points
            .iter()
            .map(|p| p.at.distance(centre))
            .fold(0., f32::max);
        // The end of a branch is sometimes a single leaf. Keep more
        // than two samples across a display pixel on large cutouts.
        let side = match resolution {
            Some(metres) => ((5. * radius / metres).ceil() as usize).clamp(SIDE, 2048),
            None => SIDE,
        };
        let scale = (side as f32 * 0.46) / radius;
        [
            (0_f32, 0_f32),
            (1.57, 0.),
            (0.68, 0.2),
            (2.35, 0.5),
            (3.75, 1.25),
        ]
        .map(|(yaw, pitch)| {
            let (s, c) = yaw.sin_cos();
            let (v, h) = pitch.sin_cos();
            let right = Vec3::new(c, 0., -s);
            let eye = Vec3::new(h * s, v, h * c);
            View {
                centre,
                ground: resolution.is_some(),
                scale,
                side,
                right,
                eye,
                up: eye.cross(right),
            }
        })
    }

    fn render(&self, textures: &[RgbaImage], view: &View) -> Mask {
        let side = view.side;
        let mut pixels = vec![Vec4::new(0., 0., 0., f32::NEG_INFINITY); side * side];
        let projected: Vec<_> = self
            .points
            .iter()
            .map(|v| {
                let p = (v.at - view.centre) * view.scale;
                Vec3::new(p.dot(view.right), p.dot(view.up), p.dot(view.eye))
                    + Vec3::new(0.5 * side as f32, 0.5 * side as f32, 0.)
            })
            .collect();
        for face in self.indices.as_chunks::<3>().0 {
            let [a, b, c] = face.map(|i| projected[i as usize]);
            let [x, y, z] = face.map(|i| self.points[i as usize]);
            let (u, v) = ((b - a).truncate(), (c - a).truncate());
            let det = u.perp_dot(v);
            if det.abs() < 1e-7 {
                continue;
            }
            let first = a.min(b).min(c).max(Vec3::ZERO);
            let end = a.max(b).max(c).ceil().min(Vec3::splat(side as f32));
            for j in first.y as usize..end.y as usize {
                for i in first.x as usize..end.x as usize {
                    let r = Vec2::new(i as f32 + 0.5, j as f32 + 0.5) - a.truncate();
                    let (s, t) = (r.perp_dot(v) / det, u.perp_dot(r) / det);
                    if s < 0. || t < 0. || s + t > 1. {
                        continue;
                    }
                    let pixel = &mut pixels[j * side + i];
                    let w = 1. - s - t;
                    // Only that part of a standing tree above the soil
                    // can contribute to the silhouette, including exposed roots.
                    if view.ground && w * x.at.y + s * y.at.y + t * z.at.y < 0. {
                        continue;
                    }
                    let depth = w * a.z + s * b.z + t * c.z;
                    if depth <= pixel.w {
                        continue;
                    }
                    let mut colour = w * x.tint + s * y.tint + t * z.tint;
                    if let Some(k) = x.texture {
                        let page = &textures[k];
                        let uv = w * x.uv + s * y.uv + t * z.uv;
                        let texel =
                            |p: f32, n: u32| ((p.rem_euclid(1.) * n as f32) as u32).min(n - 1);
                        let [r, g, b, alpha] = page
                            .get_pixel(texel(uv.x, page.width()), texel(uv.y, page.height()))
                            .0;
                        if alpha < 128 {
                            continue;
                        }
                        let srgb = Vec3::new(f32::from(r), f32::from(g), f32::from(b)) / 255.;
                        colour *= srgb * srgb;
                    }
                    *pixel = colour.extend(depth);
                }
            }
        }
        let mut low = Vec2::INFINITY;
        let mut high = Vec2::NEG_INFINITY;
        let (mut sum, mut area) = (Vec3::ZERO, 0.);
        for (i, p) in pixels
            .into_iter()
            .enumerate()
            .filter(|(_, p)| p.w.is_finite())
        {
            let at = Vec2::new((i % side) as f32, (i / side) as f32);
            low = low.min(at);
            high = high.max(at + Vec2::ONE);
            area += 1.;
            sum += p.truncate();
        }
        // At this resolution a log may be smaller than it is on screen.
        // A raster bound can miss its tip by several display pixels. For
        // opaque models use the exact support of the indexed vertices.
        if self.solid {
            low = Vec2::INFINITY;
            high = Vec2::NEG_INFINITY;
            for &i in &self.indices {
                let v = projected[i as usize].truncate();
                low = low.min(v);
                high = high.max(v);
            }
        }
        assert!(area > 0., "empty projection");
        Mask {
            low,
            high,
            area,
            colour: sum / area,
        }
    }
}

#[derive(Default)]
pub struct Report {
    misses: Vec<String>,
}

impl Report {
    /// Compare each detail to the original at the first pixel size at
    /// which it may show. Measure both edges, both spans, visible area and
    /// mean linear albedo from five directions, including from above.
    pub fn compare(
        &mut self,
        name: &str,
        near: &Model,
        rest: &[(Model, f32)],
        textures: &[RgbaImage],
    ) {
        self.compare_at(name, near, rest, textures, None);
    }

    pub fn compare_at(
        &mut self,
        name: &str,
        near: &Model,
        rest: &[(Model, f32)],
        textures: &[RgbaImage],
        resolution: Option<f32>,
    ) {
        let views = near.views(resolution);
        let full = views.map(|v| near.render(textures, &v));
        for (k, (coarse, metres)) in rest.iter().enumerate() {
            let (mut width, mut height, mut edge, mut area, mut colour) =
                (0_f32, 0_f32, 0_f32, 0_f32, 0_f32);
            for (v, a) in views.iter().zip(&full) {
                let b = coarse.render(textures, v);
                let pixel = v.scale * metres;
                let span = a.high - a.low;
                let e = (span - (b.high - b.low)).abs() / pixel;
                width = width.max(e.x);
                height = height.max(e.y);
                edge = edge.max(
                    (a.low - b.low)
                        .abs()
                        .max((a.high - b.high).abs())
                        .max_element()
                        / pixel,
                );
                // A seedling may cover a fraction of a pixel in the
                // last band. Limit the change to 15% of one pixel in
                // that case, 15% of visible area everywhere else.
                let delta = (b.area - a.area) / a.area.max(pixel * pixel);
                if delta.abs() > area.abs() {
                    area = delta;
                }
                colour = colour.max((a.colour - b.colour).abs().max_element());
            }
            let line = format!(
                "{name} #{}  width {width:.2} height {height:.2} edge {edge:.2} px, area {area:.3} colour {colour:.3}",
                k + 1
            );
            println!("{line}");
            if width.max(height).max(edge) > 1.25 || area.abs() > 0.15 || colour > 0.06 {
                self.misses.push(line);
            }
        }
    }

    pub fn check(self) {
        assert!(self.misses.is_empty(), "{}", self.misses.join("\n"));
    }
}
