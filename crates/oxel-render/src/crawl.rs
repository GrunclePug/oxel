//! The pixel-crawl metric (SPEC 8.4).
//!
//! For each canvas pixel on static geometry, reconstruct its world point,
//! project it into the previous frame's canvas, and compare colours there.
//! Crawl counts pixels that differ from the pixel the point moved from;
//! shimmer counts pixels that match none of the four pixels around it.

use oxel_core::glam::{DVec2, DVec3};

use crate::image::Image;
use crate::stabilize::Projection;

/// One frame's buffers for the metric, all canvas-sized.
#[derive(Clone, Debug)]
pub struct CrawlFrame {
    /// Exactly how the canvas was projected.
    pub projection: Projection,
    /// Colour before fog.
    pub color: Image,
    /// Distance from the eye along each pixel's ray, in metres (0 where nothing was drawn).
    pub dist: Vec<f32>,
    /// Bit 0: static geometry.
    pub mask: Vec<u8>,
    /// The presented image, if measuring at display resolution.
    pub display: Option<Image>,
}

/// The metric's result for one frame pair.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CrawlCount {
    /// Static, on-screen pixels visible in both frames.
    pub considered: u64,
    /// Pixels whose colour differs from where their point was a frame ago.
    pub crawl: u64,
    /// Pixels whose colour matches none of the four pixels around that point.
    pub shimmer: u64,
}

impl CrawlCount {
    /// Adds another count.
    pub fn add(&mut self, other: Self) {
        self.considered += other.considered;
        self.crawl += other.crawl;
        self.shimmer += other.shimmer;
    }

    /// Crawl as a percentage of considered pixels.
    pub fn crawl_pct(&self) -> f64 {
        pct(self.crawl, self.considered)
    }

    /// Shimmer as a percentage of considered pixels.
    pub fn shimmer_pct(&self) -> f64 {
        pct(self.shimmer, self.considered)
    }
}

fn pct(n: u64, d: u64) -> f64 {
    if d == 0 {
        return 0.0;
    }
    // Pixel counts stay far below 2^53.
    100.0 * n as f64 / d as f64
}

/// Relative distance tolerance for "the same surface point is still visible".
const DIST_TOLERANCE: f64 = 0.02;

/// Compares frame `curr` with the frame before it.
pub fn crawl(prev: &CrawlFrame, curr: &CrawlFrame) -> CrawlCount {
    measure(prev, curr, None)
}

/// Like [`crawl`], and also returns `curr`'s canvas darkened, with crawling
/// pixels in red and shimmering ones in magenta.
pub fn crawl_map(prev: &CrawlFrame, curr: &CrawlFrame) -> (CrawlCount, Image) {
    let mut map = curr.color.clone();
    for p in map.rgba.as_chunks_mut::<4>().0 {
        for c in &mut p[..3] {
            *c /= 3;
        }
    }
    let count = measure(prev, curr, Some(&mut map));
    (count, map)
}

fn measure(prev: &CrawlFrame, curr: &CrawlFrame, map: Option<&mut Image>) -> CrawlCount {
    let (cw, ch) = curr.projection.canvas;
    let grid = Grid {
        size: (cw, ch),
        prev_size: prev.projection.canvas,
        prev_color: &prev.color,
        curr_color: &curr.color,
    };
    grid.compare(
        map,
        |x, y| {
            let i = idx(x, y, cw);
            if curr.mask[i] & 1 == 0 || curr.dist[i] <= 0.0 {
                return None;
            }
            let c = DVec2::new(f64::from(x) + 0.5, f64::from(y) + 0.5);
            if !on_screen(&curr.projection, c) {
                return None;
            }
            Some(curr.projection.eye + curr.projection.canvas_dir(c) * f64::from(curr.dist[i]))
        },
        |point| {
            let q = prev.projection.world_to_canvas(point)?;
            Some((q, q))
        },
        |canvas_q| on_screen(&prev.projection, canvas_q),
        |canvas_q, point| visible_in(prev, canvas_q, point),
    )
}

/// Like [`crawl`], but on the presented images: each frame's `display` is the
/// screen scaled up `scale` times (no letterbox), shown through the display
/// transform. This is what the viewer sees, warp included (SPEC 8.4).
///
/// # Panics
///
/// Panics if either frame has no display image.
pub fn crawl_display(prev: &CrawlFrame, curr: &CrawlFrame, scale: u32) -> CrawlCount {
    let pd = prev.display.as_ref().expect("prev has a display image");
    let cd = curr.display.as_ref().expect("curr has a display image");
    let k = f64::from(scale);
    let (cw, _) = curr.projection.canvas;
    let grid = Grid {
        size: (cd.width, cd.height),
        prev_size: (pd.width, pd.height),
        prev_color: pd,
        curr_color: cd,
    };
    grid.compare(
        None,
        |x, y| {
            // The canvas pixel this display pixel shows, and that pixel's surface point.
            let s = DVec2::new((f64::from(x) + 0.5) / k, (f64::from(y) + 0.5) / k);
            let c = curr.projection.screen_to_canvas(s)?;
            let (px, py) = (libm_floor(c.x), libm_floor(c.y));
            let (cx, cy) = (u32::try_from(px).ok()?, u32::try_from(py).ok()?);
            let i = index_in(px, py, cw, curr.projection.canvas.1)?;
            if curr.mask[i] & 1 == 0 || curr.dist[i] <= 0.0 {
                return None;
            }
            let center = DVec2::new(f64::from(cx) + 0.5, f64::from(cy) + 0.5);
            Some(curr.projection.eye + curr.projection.canvas_dir(center) * f64::from(curr.dist[i]))
        },
        |point| {
            let q = prev.projection.world_to_canvas(point)?;
            let s = prev.projection.canvas_to_screen(q)?;
            Some((s * k, q))
        },
        |canvas_q| on_screen(&prev.projection, canvas_q),
        |canvas_q, point| visible_in(prev, canvas_q, point),
    )
}

/// Whether `point` was visible in `prev`: the static canvas pixel containing
/// its position `q` showed a surface at its distance from the previous eye.
///
/// Requiring the very pixel the point moved from (not just a neighbour) keeps
/// occlusion changes, such as a silhouette sliding over the background, out of
/// the crawl count: they're explained by the motion.
fn visible_in(prev: &CrawlFrame, q: DVec2, point: DVec3) -> bool {
    let want = (point - prev.projection.eye).length();
    let (pw, ph) = prev.projection.canvas;
    index_in(libm_floor(q.x), libm_floor(q.y), pw, ph).is_some_and(|j| {
        let d = f64::from(prev.dist[j]);
        prev.mask[j] & 1 != 0 && (d - want).abs() <= DIST_TOLERANCE * want
    })
}

/// Two consecutive images on some pixel grid, compared by reprojection.
struct Grid<'a> {
    size: (u32, u32),
    prev_size: (u32, u32),
    prev_color: &'a Image,
    curr_color: &'a Image,
}

impl Grid<'_> {
    /// `point(x, y)`: the static surface point a current pixel shows, if any.
    /// `locate(point)`: where it is on the previous grid, and on the previous canvas.
    /// `on_prev_screen` and `visible` test previous-canvas positions.
    fn compare(
        &self,
        mut map: Option<&mut Image>,
        point: impl Fn(u32, u32) -> Option<DVec3>,
        locate: impl Fn(DVec3) -> Option<(DVec2, DVec2)>,
        on_prev_screen: impl Fn(DVec2) -> bool,
        visible: impl Fn(DVec2, DVec3) -> bool,
    ) -> CrawlCount {
        let mut count = CrawlCount::default();
        let (w, h) = self.size;
        let (pw, ph) = self.prev_size;
        for y in 0..h {
            for x in 0..w {
                let Some(p) = point(x, y) else {
                    continue;
                };
                let Some((q, canvas_q)) = locate(p) else {
                    continue;
                };
                if !on_prev_screen(canvas_q) {
                    continue;
                }
                // The four previous pixels whose centres surround q; all must exist,
                // so pixels at the edge of the previous view aren't judged on a
                // partial neighbourhood (which would count them as shimmer more easily).
                let (bx, by) = (libm_floor(q.x - 0.5), libm_floor(q.y - 0.5));
                let Some(around) = [(0, 0), (1, 0), (0, 1), (1, 1)]
                    .iter()
                    .map(|&(dx, dy)| index_in(bx + dx, by + dy, pw, ph))
                    .collect::<Option<Vec<usize>>>()
                else {
                    continue;
                };
                if !visible(canvas_q, p) {
                    continue;
                }
                let i = idx(x, y, w);
                let color = self.curr_color.get_index(i);
                count.considered += 1;
                let from = index_in(libm_floor(q.x), libm_floor(q.y), pw, ph);
                let same = from.is_some_and(|j| self.prev_color.get_index(j) == color);
                let any_match = around
                    .iter()
                    .any(|&j| self.prev_color.get_index(j) == color);
                if !same {
                    count.crawl += 1;
                }
                if !any_match {
                    count.shimmer += 1;
                }
                if let Some(m) = map.as_deref_mut() {
                    if !any_match {
                        m.set(x, y, [255, 0, 255, 255]);
                    } else if !same {
                        m.set(x, y, [255, 40, 40, 255]);
                    }
                }
            }
        }
        count
    }
}

/// Whether canvas point `c` is inside the visible screen area.
fn on_screen(p: &Projection, c: DVec2) -> bool {
    let Some(s) = p.canvas_to_screen(c) else {
        return false;
    };
    s.x >= 0.0 && s.y >= 0.0 && s.x < f64::from(p.screen.0) && s.y < f64::from(p.screen.1)
}

fn libm_floor(v: f64) -> i64 {
    // Canvas coordinates are within a few thousand pixels.
    oxel_core::libm::floor(v) as i64
}

fn idx(x: u32, y: u32, w: u32) -> usize {
    usize::try_from(u64::from(y) * u64::from(w) + u64::from(x)).expect("canvas index fits in usize")
}

fn index_in(x: i64, y: i64, w: u32, h: u32) -> Option<usize> {
    let x = u32::try_from(x).ok().filter(|&x| x < w)?;
    let y = u32::try_from(y).ok().filter(|&y| y < h)?;
    Some(idx(x, y, w))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stabilize::{Stabilizer, StabilizerConfig, canvas_size};
    use oxel_core::CameraState;
    use oxel_core::glam::DVec3;

    const SCREEN: (u32, u32) = (64, 36);

    /// A synthetic frame: a wall at z = -10 seen from the origin, coloured by
    /// the wall's own 0.5 m grid, rendered by ray casting each canvas pixel.
    fn wall_frame(
        st: &mut Stabilizer,
        config: &StabilizerConfig,
        yaw_deg: f64,
        eye_x: f64,
    ) -> CrawlFrame {
        let camera = CameraState {
            pos: DVec3::new(eye_x, 0.0, 0.0),
            yaw: yaw_deg.to_radians(),
            ..Default::default()
        };
        let canvas = canvas_size(config, SCREEN, camera.vfov);
        let p = st.update(config, &camera, SCREEN, canvas).projection;
        let (cw, ch) = p.canvas;
        let n = usize::try_from(cw * ch).expect("small");
        let mut color = Image::new(cw, ch, [0, 0, 0, 255]);
        let mut dist = vec![0.0f32; n];
        let mask = vec![1u8; n];
        for y in 0..ch {
            for x in 0..cw {
                let d = p.canvas_dir(DVec2::new(f64::from(x) + 0.5, f64::from(y) + 0.5));
                if d.z >= 0.0 {
                    continue;
                }
                let t = -10.0 / d.z;
                let hit = p.eye + d * t;
                let cell = (oxel_core::libm::floor(hit.x * 2.0)
                    + oxel_core::libm::floor(hit.y * 2.0)) as i64;
                let shade = if cell.rem_euclid(2) == 0 { 60 } else { 200 };
                color.set(x, y, [shade, shade, shade, 255]);
                dist[idx(x, y, cw)] = (t * d.length()) as f32;
            }
        }
        CrawlFrame {
            projection: p,
            color,
            dist,
            mask,
            display: None,
        }
    }

    #[test]
    fn no_motion_means_no_crawl() {
        let config = StabilizerConfig::default();
        let mut st = Stabilizer::default();
        let a = wall_frame(&mut st, &config, 1.0, 0.0);
        let b = wall_frame(&mut st, &config, 1.0, 0.0);
        let c = crawl(&a, &b);
        assert!(c.considered > 1000, "{c:?}");
        assert_eq!((c.crawl, c.shimmer), (0, 0));
    }

    #[test]
    fn anchored_turning_is_crawl_free_and_naive_turning_is_not() {
        let anchored = StabilizerConfig::default();
        let naive = StabilizerConfig {
            enabled: false,
            ..Default::default()
        };
        let mut sa = Stabilizer::default();
        let mut sn = Stabilizer::default();
        let mut total_a = CrawlCount::default();
        let mut total_n = CrawlCount::default();
        let mut prev_a = wall_frame(&mut sa, &anchored, 0.2, 0.0);
        let mut prev_n = wall_frame(&mut sn, &naive, 0.2, 0.0);
        for i in 1..=10 {
            let yaw = 0.2 + f64::from(i) * 0.13;
            let a = wall_frame(&mut sa, &anchored, yaw, 0.0);
            let n = wall_frame(&mut sn, &naive, yaw, 0.0);
            total_a.add(crawl(&prev_a, &a));
            total_n.add(crawl(&prev_n, &n));
            prev_a = a;
            prev_n = n;
        }
        assert!(total_a.considered > 10_000);
        assert_eq!(total_a.crawl, 0, "{total_a:?}");
        assert!(
            total_n.crawl > 100,
            "naive turning should crawl: {total_n:?}"
        );
    }

    #[test]
    fn disoccluded_and_edge_pixels_are_not_judged() {
        let config = StabilizerConfig::default();
        let mut st = Stabilizer::default();
        let a = wall_frame(&mut st, &config, 1.0, 0.0);
        let mut b = wall_frame(&mut st, &config, 1.0, 0.0);
        let full = crawl(&a, &b).considered;
        // Something nearer covered the middle of the previous frame: those points
        // weren't visible then, so they're skipped rather than counted as crawl.
        let mut occluded = a.clone();
        let (cw, ch) = occluded.projection.canvas;
        for y in ch / 3..2 * ch / 3 {
            for x in cw / 3..2 * cw / 3 {
                occluded.dist[idx(x, y, cw)] = 1.0;
                occluded.color.set(x, y, [255, 0, 0, 255]);
            }
        }
        let c = crawl(&occluded, &b);
        assert!(c.considered < full * 9 / 10, "{c:?} vs {full}");
        assert_eq!((c.crawl, c.shimmer), (0, 0));
        // Non-static pixels are never judged.
        b.mask.fill(0);
        assert_eq!(crawl(&a, &b).considered, 0);
    }

    #[test]
    fn display_metric_is_zero_when_nothing_moves() {
        let config = StabilizerConfig::default();
        let mut st = Stabilizer::default();
        let mut a = wall_frame(&mut st, &config, 1.0, 0.0);
        let k = 2;
        let mut display = Image::new(SCREEN.0 * k, SCREEN.1 * k, [0; 4]);
        for y in 0..display.height {
            for x in 0..display.width {
                let s = DVec2::new((f64::from(x) + 0.5) / 2.0, (f64::from(y) + 0.5) / 2.0);
                let c = a.projection.screen_to_canvas(s).expect("in front");
                let px = (c.x as u32).min(a.projection.canvas.0 - 1);
                let py = (c.y as u32).min(a.projection.canvas.1 - 1);
                display.set(x, y, a.color.get(px, py));
            }
        }
        a.display = Some(display);
        let c = crawl_display(&a, &a.clone(), k);
        assert!(c.considered > 4000, "{c:?}");
        assert_eq!((c.crawl, c.shimmer), (0, 0));
    }

    #[test]
    fn counts_combine() {
        let mut a = CrawlCount {
            considered: 10,
            crawl: 1,
            shimmer: 0,
        };
        a.add(CrawlCount {
            considered: 30,
            crawl: 3,
            shimmer: 2,
        });
        assert_eq!(a.considered, 40);
        assert!((a.crawl_pct() - 10.0).abs() < 1e-12);
        assert!((a.shimmer_pct() - 5.0).abs() < 1e-12);
        assert_eq!(CrawlCount::default().crawl_pct(), 0.0);
    }
}
