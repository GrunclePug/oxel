//! Temporal reconstruction on a fixed pixel grid. Only the ray moves within
//! each pixel. Both motion and the resolved image refer to unjittered centres.

/// Sixteen stratified subpixel offsets, in pixels relative to the centre.
pub fn jitter(picture: u64) -> [f32; 2] {
    let phase = (picture % 16) as u32;
    let x = phase * 5 % 16;
    let y = phase * 9 % 16;
    // Scramble one low bit so a 16-cell checkerboard sees both parities.
    [x, y ^ (y >> 3)].map(|rank| (rank as f32 + 0.5) / 16.0 - 0.5)
}

/// Where the same point was in the last drawn picture, even across many ticks.
#[derive(Clone, Copy)]
pub struct Reprojection {
    /// Current minus previous position in pixels, excluding both jitters.
    pub motion: [f32; 2],
    /// Predicted depth in the previous view, in the same units as Sample::depth.
    pub depth: f32,
    /// Maximum absolute depth error to accept from a neighbour.
    pub tolerance: f32,
}

#[derive(Clone, Copy)]
pub struct Sample {
    /// Linear light.
    pub rgb: [f32; 3],
    pub depth: f32,
    /// Stable surface and revision key. Texture variations share a key.
    pub surface: u64,
    /// None on cuts, newly visible geometry or unknown deformation.
    pub previous: Option<Reprojection>,
}

#[derive(Clone, Copy, Default)]
pub struct Resolved {
    pub rgb: [f32; 3],
    depth: f32,
    surface: u64,
    weight: f32,
}

/// One per view. Allocate again on resize.
pub struct History {
    width: u32,
    height: u32,
    picture: u64,
    last: Vec<Resolved>,
    next: Vec<Resolved>,
}

impl History {
    pub fn new(width: u32, height: u32) -> Self {
        let buffer = || vec![Resolved::default(); width as usize * height as usize];
        Self {
            width,
            height,
            picture: 0,
            last: buffer(),
            next: buffer(),
        }
    }

    /// Resolve once after drawing all views. The callback receives (x, y,
    /// jitter), and the returned slice is row-major. No scratch allocation.
    pub fn draw(&mut self, mut sample: impl FnMut(u32, u32, [f32; 2]) -> Sample) -> &[Resolved] {
        let shift = jitter(self.picture);
        for y in 0..self.height {
            for x in 0..self.width {
                let s = sample(x, y, shift);
                let i = y as usize * self.width as usize + x as usize;
                self.next[i] = self.resolve(x, y, s);
            }
        }
        std::mem::swap(&mut self.last, &mut self.next);
        self.picture = self.picture.wrapping_add(1);
        &self.last
    }

    fn resolve(&self, x: u32, y: u32, s: Sample) -> Resolved {
        let mut out = Resolved {
            rgb: s.rgb,
            depth: s.depth,
            surface: s.surface,
            weight: 1.0,
        };
        let Some(p) = s.previous else { return out };
        let u = x as f32 + 0.5 - p.motion[0];
        let v = y as f32 + 0.5 - p.motion[1];
        if !(0.0..self.width as f32).contains(&u) || !(0.0..self.height as f32).contains(&v) {
            return out;
        }
        let tap = |i: i64, j: i64| {
            if !(0..i64::from(self.width)).contains(&i) || !(0..i64::from(self.height)).contains(&j)
            {
                return None;
            }
            let old = self.last[j as usize * self.width as usize + i as usize];
            (old.surface == s.surface && (old.depth - p.depth).abs() <= p.tolerance).then_some(old)
        };
        // A matching neighbour cannot vouch for an occluded centre.
        if tap(u as i64, v as i64).is_none() {
            return out;
        }
        let taps = |coord: f32| {
            let base = (coord - 0.5).floor();
            let t = coord - 0.5 - base;
            [(base as i64, 1.0 - t), (base as i64 + 1, t)]
        };
        for (j, wy) in taps(v) {
            for (i, wx) in taps(u) {
                if let Some(old) = tap(i, j) {
                    // Ramp to a rolling estimate with at least 1/16 fresh light.
                    let w = wx * wy * old.weight.min(15.0);
                    out.weight += w;
                    for (sum, channel) in out.rgb.iter_mut().zip(old.rgb) {
                        *sum += w * channel;
                    }
                }
            }
        }
        out.rgb = out.rgb.map(|sum| sum / out.weight);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(light: f32, dx: f32) -> Sample {
        Sample {
            rgb: [light; 3],
            depth: 10.0,
            surface: 1,
            previous: Some(Reprojection {
                motion: [dx, 0.0],
                depth: 10.0,
                tolerance: 0.1,
            }),
        }
    }

    #[test]
    fn jitter_visits_each_quarter_pixel_stratum() {
        let mut strata = [false; 16];
        for i in 0..16 {
            let [x, y] = jitter(i).map(|v| ((v + 0.5) * 4.0) as usize);
            strata[4 * y + x] = true;
        }
        assert!(strata.into_iter().all(|visited| visited));
    }

    #[test]
    fn stationary_average_then_bounded_weight() {
        let mut history = History::new(1, 1);
        for i in 0..16 {
            let pixels = history.draw(|_, _, shift| {
                assert_eq!(shift, jitter(i));
                sample(if shift[0] > 0.0 { 1.0 } else { 0.0 }, 0.0)
            });
            assert_eq!(pixels[0].weight, (i + 1) as f32);
        }
        // Each intermediate average rounds to f32, including thirds.
        for v in history.last[0].rgb {
            assert!((v - 0.5).abs() <= f32::EPSILON);
        }
        for v in history.draw(|_, _, _| sample(1.0, 0.0))[0].rgb {
            assert!((v - 0.53125).abs() <= f32::EPSILON);
        }
    }

    #[test]
    fn reprojects_a_frozen_picture_without_crossing_rows() {
        let mut history = History::new(3, 2);
        history.draw(|x, _, _| sample(x as f32, 0.0));
        let pixels = history.draw(|x, _, _| sample(0.0, if x == 2 { 0.5 } else { 1.0 }));
        assert_eq!(pixels[3].weight, 1.0);
        assert_eq!(pixels[5].rgb, [0.75; 3]);
    }

    #[test]
    fn rejects_cuts_changed_surfaces_and_occlusions_even_beside_a_match() {
        let mut history = History::new(4, 1);
        history.draw(|x, _, _| Sample {
            depth: if x == 2 { 9.0 } else { 10.0 },
            ..sample(1.0, 0.0)
        });
        let pixels = history.draw(|x, _, _| {
            let mut s = sample(0.0, 0.25);
            match x {
                0 => s.previous = None,
                1 => s.surface += 1,
                3 => s.depth = 11.0, // The point moved away from the camera.
                _ => {}
            }
            s
        });
        assert!(pixels[..3].iter().all(|p| p.rgb == [0.0; 3]));
        assert_eq!(pixels[3].rgb, [3.0 / 7.0; 3]);
    }
}
