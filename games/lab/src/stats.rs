//! A frame is counted when the window presents it. The world can contribute
//! zero or several steps to one frame, and the card answers a little later.
use serde::Serialize;
use std::time::Instant;

/// Microseconds. Compare before rounding to keep the budget boundaries exact.
pub const BUDGETS: [u32; 3] = [16_700, 33_000, 50_000];
pub const HISTORY: usize = 120;

/// Exact totals and maximum. The first 512 buckets are one microsecond
/// wide, then 256 per doubling (at most 0.4% wide). Use the actual mean
/// within a bucket, so even a lone long pause keeps its full duration.
const BITS: u32 = 8;
const BINS: usize = ((u64::BITS - BITS + 1) << BITS) as usize;

#[derive(Clone, Copy, Default)]
struct Total {
    count: u64,
    ms: f64,
}
impl Total {
    fn add(&mut self, ms: f64) {
        self.count += 1;
        self.ms += ms;
    }
    fn mean(self) -> f64 {
        self.ms / self.count.max(1) as f64
    }
}

struct Times {
    bins: Box<[Total]>,
    all: Total,
    worst: f64,
}
impl Default for Times {
    fn default() -> Self {
        Self {
            bins: vec![Total::default(); BINS].into_boxed_slice(),
            all: Total::default(),
            worst: 0.,
        }
    }
}

#[derive(Default, Clone, Copy, Debug, Serialize)]
pub struct Summary {
    pub samples: u64,
    pub mean: f64,
    pub median: f64,
    pub p95: f64,
    pub p99: f64,
    pub worst: f64,
}

impl Times {
    fn index(ms: f64) -> usize {
        let us = (ms * 1000.) as u64;
        let shift = (u64::BITS - us.leading_zeros()).saturating_sub(BITS + 1);
        ((shift << BITS) as usize) + (us >> shift) as usize
    }

    fn add(&mut self, ms: f64) {
        self.bins[Self::index(ms)].add(ms);
        self.all.add(ms);
        self.worst = self.worst.max(ms);
    }

    fn clear(&mut self) {
        self.bins.fill(Total::default());
        self.all = Total::default();
        self.worst = 0.;
    }

    /// Nearest ranks counting from the slow end. FPS over the slowest
    /// ceil(N / 100) frames uses their combined time, not the 99th percentile.
    fn read(&self) -> (Summary, f64) {
        let n = self.all.count;
        if n == 0 {
            return Default::default();
        }
        let ranks = [n / 100, n / 20, (n - 1) / 2, n / 2];
        let slow = n.div_ceil(100);
        let mut values = [0.; 4];
        let (mut at, mut total) = (0, 0.);
        for bin in self.bins[..=Self::index(self.worst)]
            .iter()
            .rev()
            .filter(|b| b.count != 0)
        {
            let end = at + bin.count;
            if at < slow {
                total += bin.mean() * (end.min(slow) - at) as f64;
            }
            for (rank, value) in ranks.into_iter().zip(&mut values) {
                if (at..end).contains(&rank) {
                    *value = bin.mean();
                }
            }
            if end > n / 2 {
                break;
            }
            at = end;
        }
        let [p99, p95, a, b] = values;
        if slow == 1 {
            total = self.worst;
        }
        let low = if total > 0. {
            1000. * slow as f64 / total
        } else {
            0.
        };
        (
            Summary {
                samples: n,
                mean: self.all.mean(),
                median: (a + b) * 0.5,
                p95,
                p99,
                worst: self.worst,
            },
            low,
        )
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Long {
    pub frame: u64,
    pub at_s: f64,
    pub ms: f64,
    pub pass: &'static str,
    pub pass_ms: f64,
}

#[derive(Clone, Copy, Default, Debug, Serialize)]
pub struct Motion {
    pub steps: usize,
    pub simulated_ms: f64,
    pub real_ms: f64,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Stats {
    pub frame_ms: Summary,
    pub step_cpu_ms: Summary,
    pub draw_cpu_ms: Summary,
    pub gpu_ms: Summary,
    pub low_1_fps: f64,
    pub over_ms: [u64; 3],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_long: Option<Long>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_gpu_long: Option<Long>,
    pub motion: Motion,
    pub elapsed_s: f64,
    pub steps_per_frame: f64,
    pub simulated_s: f64,
}

pub struct Timings {
    frames: Times,
    steps: Times,
    draw: Times,
    gpu: Times,
    previous: Option<Instant>,
    origin: Instant,
    sequence: u64,
    baseline: u64,
    over: [u64; 3],
    last: Option<Long>,
    last_gpu: Option<Long>,
    history: [Motion; HISTORY],
    simulated_ms: f64,
}
impl Default for Timings {
    fn default() -> Self {
        Self {
            frames: Times::default(),
            steps: Times::default(),
            draw: Times::default(),
            gpu: Times::default(),
            previous: None,
            origin: Instant::now(),
            sequence: 0,
            baseline: 0,
            over: [0; 3],
            last: None,
            last_gpu: None,
            history: [Motion::default(); HISTORY],
            simulated_ms: 0.,
        }
    }
}

impl Timings {
    pub fn reset(&mut self) {
        self.frames.clear();
        self.steps.clear();
        self.draw.clear();
        self.gpu.clear();
        self.previous = None;
        self.baseline = self.sequence;
        self.over.fill(0);
        self.last = None;
        self.last_gpu = None;
        self.history.fill(Motion::default());
        self.simulated_ms = 0.;
    }

    pub fn next(&self) -> u64 {
        self.sequence + 1
    }

    /// Actual work on the simulation thread, including all intermediate
    /// steps, and none of the paused polls.
    pub fn step(&mut self, ms: f64) {
        if self.previous.is_some() {
            self.steps.add(ms);
        }
    }

    pub fn present(
        &mut self,
        now: Instant,
        mut motion: Motion,
        cpu_ms: f64,
        pass: (&'static str, f64),
    ) {
        self.sequence += 1;
        let Some(then) = self.previous.replace(now) else {
            // There is no preceding picture at startup or after a reset.
            self.baseline = self.sequence;
            self.origin = now;
            return;
        };
        let dt = now.duration_since(then);
        let ms = dt.as_secs_f64() * 1000.;
        self.frames.add(ms);
        self.draw.add(cpu_ms);
        self.simulated_ms += motion.simulated_ms;
        motion.real_ms = ms;
        let at_s = self.frames.all.ms / 1000.;
        self.history[(self.frames.all.count as usize - 1) % HISTORY] = motion;
        for (over, us) in self.over.iter_mut().zip(BUDGETS) {
            *over += u64::from(dt.as_nanos() > u128::from(us) * 1000);
        }
        if dt.as_nanos() > u128::from(BUDGETS[0]) * 1000 {
            let (pass, pass_ms) = if pass.1 > ms * 0.5 { pass } else { ("", 0.) };
            self.last = Some(Long {
                frame: self.sequence,
                at_s,
                ms,
                pass,
                pass_ms,
            });
        }
    }

    pub fn gpu(&mut self, frame: u64, submitted: Instant, ms: f64, pass: (&'static str, f64)) {
        if frame <= self.baseline || frame > self.sequence {
            return;
        }
        self.gpu.add(ms);
        // A slow pass can stall a *later* present. Keep its own clock and
        // picture number, even if more long frames arrived in the meantime.
        if ms * 1000. > f64::from(BUDGETS[0]) && self.last_gpu.is_none_or(|l| frame > l.frame) {
            let at_s = submitted.duration_since(self.origin).as_secs_f64();
            let (pass, pass_ms) = pass;
            self.last_gpu = Some(Long {
                frame,
                at_s,
                ms,
                pass,
                pass_ms,
            });
        }
    }

    pub fn recent(&self) -> impl Iterator<Item = Motion> + '_ {
        let end = self.frames.all.count as usize;
        (end.saturating_sub(HISTORY)..end).map(|i| self.history[i % HISTORY])
    }

    pub fn stats(&self) -> Stats {
        let (frame_ms, low_1_fps) = self.frames.read();
        Stats {
            frame_ms,
            step_cpu_ms: self.steps.read().0,
            draw_cpu_ms: self.draw.read().0,
            gpu_ms: self.gpu.read().0,
            low_1_fps,
            over_ms: self.over,
            last_long: self.last,
            last_gpu_long: self.last_gpu,
            motion: self.history[(self.frames.all.count as usize + HISTORY - 1) % HISTORY],
            elapsed_s: self.frames.all.ms / 1000.,
            steps_per_frame: self.steps.all.count as f64 / self.frames.all.count.max(1) as f64,
            simulated_s: self.simulated_ms / 1000.,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn telemetry_keeps_the_tail_across_graph_wraps_and_discards_late_answers_after_reset() {
        let mut t = Timings::default();
        let mut now = Instant::now();
        let quiet = ("Scene", 1.);
        t.present(now, Motion::default(), 1., quiet);
        // A repeated picture, two fresh steps, then alternating zero and two.
        for i in 0..200 {
            let steps = 2 * (i % 2);
            for _ in 0..steps {
                t.step(4.);
            }
            let dt = [100, 60].get(i).copied().unwrap_or(10);
            now += Duration::from_millis(dt);
            let motion = Motion {
                steps,
                simulated_ms: 10.,
                ..Default::default()
            };
            let id = t.next();
            t.present(now, motion, 3., quiet);
            if i != 0 {
                t.gpu(id, now, 7., quiet);
            }
        }
        let s = t.stats();
        assert_eq!(s.frame_ms.samples, 200);
        assert_eq!(s.frame_ms.mean, 10.7);
        assert_eq!(s.frame_ms.median, 10.);
        assert_eq!(s.frame_ms.p95, 10.);
        assert_eq!(s.frame_ms.p99, 10.);
        assert_eq!(s.frame_ms.worst, 100.);
        assert_eq!(s.low_1_fps, 12.5);
        assert_eq!(s.over_ms, [2, 2, 2]);
        assert_eq!(s.last_long.unwrap().at_s, 0.16);
        assert_eq!(s.step_cpu_ms.samples, 200);
        assert_eq!(s.draw_cpu_ms.p95, 3.);
        assert_eq!(s.gpu_ms.samples, 199);
        assert_eq!(s.gpu_ms.mean, 7.);
        assert_eq!(s.steps_per_frame, 1.);
        assert_eq!(s.motion.steps, 2);
        assert_eq!(s.simulated_s, 2.);
        assert_eq!(s.elapsed_s, 2.14);
        assert_eq!(t.recent().count(), HISTORY);
        // Completed out of order, long after this interval left the graph.
        t.gpu(
            2,
            t.origin + Duration::from_millis(100),
            62.,
            ("Shadows", 48.),
        );
        assert_eq!(t.stats().gpu_ms.samples, 200);
        let event = t.stats().last_gpu_long.unwrap();
        assert_eq!((event.frame, event.at_s, event.pass), (2, 0.1, "Shadows"));
        let previous = t.next() - 1;
        t.reset();
        t.present(now + Duration::from_secs(10), Motion::default(), 3., quiet);
        t.gpu(previous, now, 45., ("Sky", 44.));
        let s = t.stats();
        assert!(s.last_long.is_none());
        assert!(s.last_gpu_long.is_none());
        assert_eq!(s.gpu_ms.samples, 0);
        assert_eq!(s.step_cpu_ms.samples, 0);
        assert_eq!(s.frame_ms.samples, 0);
        assert_eq!(s.over_ms, [0; 3]);
        assert_eq!(t.recent().count(), 0);
        assert!(crate::trace::finite(&serde_json::to_value(s).unwrap()));
    }

    #[test]
    fn telemetry_uses_strict_budgets_and_matches_only_the_same_picture() {
        let mut t = Timings::default();
        let mut now = Instant::now();
        for ns in [0, 16_700_000, 33_000_000, 50_000_000, 50_000_001] {
            now += Duration::from_nanos(ns);
            t.present(now, Motion::default(), 3., ("UI", 1.));
        }
        t.gpu(
            4,
            now - Duration::from_nanos(50_000_001),
            58.,
            ("Clouds", 45.),
        );
        let s = t.stats();
        assert_eq!(s.over_ms, [3, 2, 1]);
        assert_eq!(s.last_long.unwrap().pass, "");
        assert_eq!(s.last_gpu_long.unwrap().pass, "Clouds");
        assert_eq!(s.last_gpu_long.unwrap().frame, 4);
        assert!((s.last_gpu_long.unwrap().at_s - 0.0997).abs() < 1e-8);
        t.gpu(5, now, 51., ("Water", 39.));
        let s = t.stats();
        assert_eq!(s.last_long.unwrap().pass, "");
        assert_eq!(s.last_gpu_long.unwrap().pass, "Water");
        assert!((s.frame_ms.median - 41.5).abs() < 1e-6);
        // A single multi-hour pause may overflow a microsecond counter.
        let mut spikes = Times::default();
        spikes.add(2. * 3_600_000.);
        spikes.add(8. * 3_600_000.);
        let (s, low) = spikes.read();
        assert_eq!(s.p99, 28_800_000.);
        assert_eq!(low, 1000. / s.worst);
    }
}
