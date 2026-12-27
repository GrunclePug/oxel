//! How much of an effect changes from one frame to the next once the known
//! movement of the camera is taken out of both.
//!
//! What stands still in the world must look the same from a camera that has
//! moved a little. So each pixel of a frame is followed to where the next frame
//! shows the same place, and the two are compared there.
use glam::{DVec3, DVec4};
use oxel_ground_render::camera::{Lens, NEAR};
use std::{collections::VecDeque, thread};

/// What one effect adds to one frame.
pub struct Layer {
    pub size: [usize; 2],
    /// Display levels, from 0 to 255, that it adds to each pixel or takes away.
    pub value: Vec<f32>,
    /// Metres from the eye along the view to where it is, 0 for nowhere.
    pub depth: Vec<f32>,
    /// Levels that count as the whole of it. For a surface that fills the
    /// image this is its detail, for a cloud its value.
    pub weight: Vec<f32>,
    pub lens: Lens,
    /// Whether another surface may lie at the same place in the next frame.
    pub surface: bool,
}

/// Three passes of a mean over `width` pixels, an odd number, in both
/// directions. Close to a Gaussian of half that width.
pub fn blur(image: &[f32], [wide, high]: [usize; 2], width: usize) -> Vec<f32> {
    let reach = (width / 2) as isize;
    let mut out = image.to_vec();
    let mut line = vec![0.; wide.max(high)];
    let mut lines = |out: &mut [f32], starts: &[usize], length: usize, step: usize| {
        for start in starts {
            for _ in 0..3 {
                (line
                    .iter_mut()
                    .zip(out[*start..].iter().step_by(step))
                    .take(length))
                .for_each(|(l, o)| *l = *o);
                let at = |i: isize| f64::from(line[i.clamp(0, length as isize - 1) as usize]);
                let mut sum: f64 = (-reach..=reach).map(at).sum();
                for i in 0..length as isize {
                    out[start + i as usize * step] = (sum / width as f64) as f32;
                    sum += at(i + reach + 1) - at(i - reach);
                }
            }
        }
    };
    lines(
        &mut out,
        &(0..high).map(|j| j * wide).collect::<Vec<_>>(),
        wide,
        1,
    );
    lines(&mut out, &(0..wide).collect::<Vec<_>>(), high, wide);
    out
}

fn bilinear(image: &[f32], [wide, high]: [usize; 2], x: f64, y: f64) -> Option<f32> {
    let (i, j) = (x.floor(), y.floor());
    if i < 0. || j < 0. || i + 1. >= wide as f64 || j + 1. >= high as f64 {
        return None;
    }
    let (u, v) = ((x - i) as f32, (y - j) as f32);
    let k = j as usize * wide + i as usize;
    let row = |k: usize| image[k] + u * (image[k + 1] - image[k]);
    Some(row(k) + v * (row(k + wide) - row(k)))
}

/// Between four by four pixels. A straight line between two would smooth fine
/// grain whenever it moves by half a pixel, which looks just like flicker.
fn cubic(image: &[f32], [wide, high]: [usize; 2], x: f64, y: f64) -> Option<f32> {
    let (i, j) = (x.floor(), y.floor());
    if i < 1. || j < 1. || i + 2. >= wide as f64 || j + 2. >= high as f64 {
        return None;
    }
    // Catmull and Rom.
    let weights = |t: f32| {
        let (t2, t3) = (t * t, t * t * t);
        [
            t2 - 0.5 * (t3 + t),
            1.5 * t3 - 2.5 * t2 + 1.,
            2. * t2 - 1.5 * t3 + 0.5 * t,
            0.5 * (t3 - t2),
        ]
    };
    let (across, down) = (weights((x - i) as f32), weights((y - j) as f32));
    let corner = (j as usize - 1) * wide + i as usize - 1;
    Some(
        (0..4)
            .map(|r| {
                down[r]
                    * (0..4)
                        .map(|c| across[c] * image[corner + r * wide + c])
                        .sum::<f32>()
            })
            .sum(),
    )
}

/// For each pixel of `a`, what `b` shows at the same place in the world less
/// what `a` shows. Not a number where `b` does not show that place.
pub fn residual(a: &Layer, b: &Layer) -> Vec<f32> {
    let [wide, high] = a.size;
    let shift = DVec3::from_array(a.lens.anchor.relative_to(b.lens.anchor));
    let to = b.lens.view_proj.as_dmat4();
    let corner = |x: f64, y: f64| [2. * x / wide as f64 - 1., 1. - 2. * y / high as f64];
    let mut out = vec![f32::NAN; a.value.len()];
    for (k, out) in out.iter_mut().enumerate() {
        let depth = f64::from(a.depth[k]);
        if depth <= 0. {
            continue;
        }
        let [x, y] = corner((k % wide) as f64 + 0.5, (k / wide) as f64 + 0.5);
        let at = a
            .lens
            .inverse
            .project_point3(DVec3::new(x, y, NEAR / depth))
            + shift;
        let clip = to * DVec4::from((at, 1.));
        if clip.w <= NEAR {
            continue;
        }
        let px = (clip.x / clip.w + 1.) * 0.5 * wide as f64 - 0.5;
        let py = (1. - clip.y / clip.w) * 0.5 * high as f64 - 0.5;
        if a.surface {
            // Something nearer may hide it in the other frame.
            let there = bilinear(&b.depth, b.size, px, py).map_or(0., f64::from);
            if (there / clip.w - 1.).abs() > 0.015 {
                continue;
            }
        }
        if let Some(value) = cubic(&b.value, b.size, px, py) {
            *out = value - a.value[k];
        }
    }
    out
}

/// Shares of the effect, per frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Flicker {
    /// What is different in the next frame. In a frozen world all of it is
    /// wrong, but for what the depths inside a cloud do to its outline.
    pub change: f64,
    /// What is different from the mean of the frames before and after. Even
    /// motion does not count, so this is the one for a world that goes on.
    pub jitter: f64,
    /// Pixels that are more than [`LEAP`] levels different in the next frame, where
    /// there are most of them. A shadow that is another one all at once is
    /// lost in a mean over the film.
    pub leap: usize,
    /// The frame before that, from 0.
    pub at: usize,
}
/// Levels, from 0 to 255, that nobody misses in one frame.
const LEAP: f32 = 12.;

/// So many frames stay in memory, enough for a sheet.
pub const KEPT: usize = 7;

/// Measures a film while it comes in, frame by frame.
#[derive(Default)]
pub struct Judge {
    /// The last ones and what each differs by from the next, the newest first.
    pub frames: VecDeque<Layer>,
    pub next: VecDeque<Vec<f32>>,
    /// How many pixels leapt in each step and how much of the effect it changed, for those
    /// that are kept.
    steps: VecDeque<(usize, f64)>,
    /// Most of that in the middle of what was kept, so far.
    worst: Option<(usize, f64)>,
    /// Sums of the difference and of the whole effect.
    change: [f64; 2],
    jitter: [f64; 2],
    leap: usize,
    at: usize,
    /// Steps so far.
    count: usize,
}
impl Judge {
    /// Tells whether the middle of what is kept now is the worst place so far.
    pub fn add(&mut self, new: Layer) -> bool {
        if let Some(last) = self.frames.front() {
            let (next, back) = thread::scope(|threads| {
                let back = self
                    .frames
                    .get(1)
                    .map(|before| threads.spawn(|| residual(last, before)));
                (
                    residual(last, &new),
                    back.map(|b| b.join().expect("a comparison of two frames")),
                )
            });
            // Only where there is something to see of it.
            let share = |difference: &dyn Fn(usize) -> f32| {
                let (mut sum, mut whole) = (0., 0.);
                for (k, &weight) in last.weight.iter().enumerate() {
                    let d = difference(k);
                    if d.is_finite() && weight > 0. {
                        sum += f64::from(d.abs());
                        whole += f64::from(weight);
                    }
                }
                [sum, whole]
            };
            let add = |to: &mut [f64; 2], step: [f64; 2]| *to = [to[0] + step[0], to[1] + step[1]];
            let step = share(&|k| next[k]);
            add(&mut self.change, step);
            if let Some(back) = back {
                add(&mut self.jitter, share(&|k| 0.5 * (back[k] + next[k])));
            }
            let leap = next.iter().filter(|d| d.abs() > LEAP).count();
            if leap > self.leap {
                (self.leap, self.at) = (leap, self.count);
            }
            self.count += 1;
            self.steps.truncate(KEPT - 2);
            self.steps.push_front((leap, step[0]));
            self.next.truncate(KEPT - 2);
            self.next.push_front(next);
        }
        self.frames.truncate(KEPT - 1);
        self.frames.push_front(new);
        let middle = self
            .steps
            .get(KEPT / 2 - 1)
            .copied()
            .filter(|_| self.frames.len() == KEPT);
        let worse = middle.is_some_and(|step| self.worst.is_none_or(|worst| step > worst));
        if worse {
            self.worst = middle;
        }
        worse
    }
    pub fn flicker(&self) -> Flicker {
        let mean = |[sum, whole]: [f64; 2]| if whole > 0. { sum / whole } else { 0. };
        Flicker {
            change: mean(self.change),
            jitter: mean(self.jitter),
            leap: self.leap,
            at: self.at,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_ground::Location;
    use oxel_ground_render::camera::Orbit;

    const SIZE: [usize; 2] = [240, 135];

    /// A wall of soft stripes 8 m away, seen by a camera that glides past.
    /// `pattern` gives its paint from the place on the wall and the frame.
    /// Tells also before which frame most of it changed.
    fn long(length: usize, pattern: impl Fn(f64, f64, usize) -> f64) -> (Flicker, usize) {
        let mut judge = Judge::default();
        let mut worst = 0;
        for frame in 0..length {
            let camera = Orbit {
                target: Location::new(0.05 * frame as f64, 0., 0.),
                yaw: 0.,
                pitch: 0.,
                range: 8.,
                following: false,
                align: false,
                ..Orbit::default()
            };
            let lens = camera.lens(Location::ZERO, SIZE.map(|s| s as u32), -9.);
            let value: Vec<f32> = (0..SIZE[0] * SIZE[1])
                .map(|k| {
                    let [x, y] = [
                        2. * ((k % SIZE[0]) as f64 + 0.5) / SIZE[0] as f64 - 1.,
                        1. - 2. * ((k / SIZE[0]) as f64 + 0.5) / SIZE[1] as f64,
                    ];
                    let p = lens.inverse.project_point3(DVec3::new(x, y, NEAR / 8.));
                    pattern(p.x, p.y, frame) as f32
                })
                .collect();
            let weight = value.iter().map(|v| v.abs()).collect();
            if judge.add(Layer {
                size: SIZE,
                value,
                depth: vec![8.; SIZE[0] * SIZE[1]],
                weight,
                lens,
                surface: false,
            }) {
                worst = frame + 1 - KEPT / 2;
            }
            assert!(judge.frames.len() <= KEPT && judge.next.len() < KEPT);
        }
        (judge.flicker(), worst)
    }
    fn film(pattern: impl Fn(f64, f64, usize) -> f64) -> Flicker {
        long(8, pattern).0
    }

    #[test]
    fn a_leap_in_a_long_film_is_found_and_shown() {
        // A shade two metres wide that lies elsewhere from one frame to the next.
        let shade = |x: f64, from: f64| {
            if (from..from + 2.).contains(&x) {
                -60.
            } else {
                0.
            }
        };
        let (leaps, at) = long(40, |x, _, frame| {
            60. + shade(x, if frame < 23 { 0. } else { 0.5 })
        });
        let (stays, _) = long(40, |x, _, _| 60. + shade(x, 0.));
        assert!(
            leaps.change < 0.02 && at == 23 && leaps.at == 22,
            "{leaps:?} at {at}"
        );
        assert!(leaps.leap > 1_000 + stays.leap, "{leaps:?}, {stays:?}");
    }

    #[test]
    fn what_stands_still_in_the_world_does_not_flicker() {
        let still = film(|x, y, _| 60. * (2. * x).sin() * (1.7 * y).cos());
        assert!(still.change < 0.005 && still.jitter < 0.005, "{still:?}");
        // Nor do grains three pixels wide that move by fractions of one.
        let fine = film(|x, y, _| 60. * (20. * x).sin() * (20. * y).cos());
        assert!(fine.change < 0.03 && fine.jitter < 0.03, "{fine:?}");
    }

    #[test]
    fn what_sticks_to_the_screen_changes_and_what_redraws_itself_jitters() {
        // A pattern that keeps to the camera moves evenly over the wall.
        let sticks =
            film(|x, y, frame| 60. * (2. * (x - 0.05 * frame as f64)).sin() * (1.7 * y).cos());
        assert!(
            (0.05..0.2).contains(&sticks.change) && sticks.jitter < 0.01,
            "{sticks:?}"
        );
        // One that is somewhere else in every frame does both.
        let redrawn =
            film(|x, y, frame| 60. * (2. * x + 2.4 * frame as f64).sin() * (1.7 * y).cos());
        assert!(redrawn.change > 0.8 && redrawn.jitter > 0.8, "{redrawn:?}");
    }

    #[test]
    fn a_blur_keeps_the_sum_and_a_flat_image() {
        let mut image = vec![0.; 21 * 15];
        image[7 * 21 + 10] = 9.;
        let soft = blur(&image, [21, 15], 3);
        assert!((soft.iter().sum::<f32>() - 9.).abs() < 1e-3 && soft[7 * 21 + 10] < 1.);
        assert!(
            blur(&[3.; 21 * 15], [21, 15], 5)
                .iter()
                .all(|v| (v - 3.).abs() < 1e-4)
        );
    }
}
