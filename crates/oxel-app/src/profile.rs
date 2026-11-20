//! `--profile`: per-stage timings against the frame budget (SPEC 2).

use std::fmt::Write as _;
use std::time::Duration;

use oxel_render::FrameInfo;

/// A stage, its budget on the development machine, and what it covers.
struct Stage {
    name: &'static str,
    budget_ms: Option<f64>,
    note: &'static str,
}

const STAGES: [Stage; 9] = [
    Stage {
        name: "tick",
        budget_ms: Some(2.0),
        note: "one simulation tick and its snapshot extract",
    },
    Stage {
        name: "interpolate",
        budget_ms: Some(0.5),
        note: "interpolate snapshots",
    },
    Stage {
        name: "prepare",
        budget_ms: Some(0.5),
        note: "stabilize, lights, cull, LODs",
    },
    Stage {
        name: "encode",
        budget_ms: Some(1.0),
        note: "write buffers, encode, submit",
    },
    Stage {
        name: "gpu shadows",
        budget_ms: Some(1.0),
        note: "cube shadow maps (cached ones skipped)",
    },
    Stage {
        name: "gpu world",
        budget_ms: Some(1.5),
        note: "world pass",
    },
    Stage {
        name: "gpu composite",
        budget_ms: None,
        note: "ambient occlusion, fog, tone map; budgeted with present",
    },
    Stage {
        name: "gpu present",
        budget_ms: None,
        note: "present at display resolution",
    },
    Stage {
        name: "cpu frame",
        budget_ms: None,
        note: "a frame's ticks and render, and the profiler's wait for GPU timestamps",
    },
];

/// The budget composite and present share.
const COMPOSITE_PRESENT_MS: f64 = 0.5;

/// Timing samples per stage.
#[derive(Clone, Debug, Default)]
pub struct Profile {
    samples: [Vec<Duration>; 9],
    offscreen_display: Option<String>,
    cpu_without_wait: Vec<Duration>,
    total_gpu: Vec<Duration>,
    water_cpu: Vec<Duration>,
    water_gpu: Vec<Duration>,
}

impl Profile {
    /// Notes that each frame also presents to an offscreen display of `size`,
    /// which the composite pass's time then includes.
    pub fn offscreen_display(&mut self, size: String) {
        self.offscreen_display = Some(size);
    }

    /// Adds one simulation tick's time.
    pub fn tick(&mut self, d: Duration) {
        self.samples[0].push(d);
    }

    /// Adds a rendered frame's stage times.
    pub fn frame(&mut self, info: &FrameInfo) {
        self.samples[1].push(info.cpu.interpolate);
        self.samples[2].push(info.cpu.prepare);
        self.samples[3].push(info.cpu.encode);
        if let Some(g) = info.gpu {
            self.samples[4].push(g.shadows);
            self.samples[5].push(g.world);
            self.samples[6].push(g.composite);
        }
    }

    /// Adds a present pass's GPU time.
    pub fn present(&mut self, d: Duration) {
        self.samples[7].push(d);
    }

    /// Adds a present pass's GPU time, if it was measured.
    pub fn present_opt(&mut self, d: Option<Duration>) {
        if let Some(d) = d {
            self.present(d);
        }
    }

    /// Adds the CPU time of a whole frame.
    pub fn cpu_frame(&mut self, d: Duration) {
        self.samples[8].push(d);
    }

    /// Records comparable headless frame and water costs without the
    /// profiler's own wait. The GPU total includes offscreen present.
    pub(crate) fn headless_costs(&mut self, info: &FrameInfo, input_ticks_and_ui: Duration) {
        self.cpu_without_wait
            .push(input_ticks_and_ui + info.cpu.interpolate + info.cpu.prepare + info.cpu.encode);
        self.water_cpu.push(info.cpu.water);
        if let Some(gpu) = info.gpu {
            self.total_gpu.push(gpu.shadows + gpu.world + gpu.composite);
        }
        if let Some([_, water]) = info.water_gpu {
            self.water_gpu.push(water);
        }
    }

    /// The report: per stage, the sample count, mean, 50th, 95th and 99th
    /// percentiles and maximum in milliseconds, and the budget. A stage is over
    /// budget when its 95th percentile is.
    pub fn report(&self, header: &str) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "# {header}");
        let _ = writeln!(
            out,
            "{:<14} {:>6} {:>8} {:>8} {:>8} {:>8} {:>8} {:>7}  note",
            "stage", "n", "mean", "p50", "p95", "p99", "max", "budget"
        );
        let mut p95 = [None; 9];
        for (i, (stage, samples)) in STAGES.iter().zip(&self.samples).enumerate() {
            let Some(s) = Stats::of(samples) else {
                let _ = writeln!(
                    out,
                    "{:<14} {:>6} {:>53}  {}",
                    stage.name, 0, "-", stage.note
                );
                continue;
            };
            p95[i] = Some(s.p95);
            let (budget, verdict) = match stage.budget_ms {
                Some(b) => (format!("{b:.1}"), if s.p95 > b { "  OVER" } else { "" }),
                None => ("-".to_string(), ""),
            };
            let _ = writeln!(
                out,
                "{:<14} {:>6} {:>8.3} {:>8.3} {:>8.3} {:>8.3} {:>8.3} {:>7}  {}{verdict}",
                stage.name, s.n, s.mean, s.p50, s.p95, s.p99, s.max, budget, stage.note
            );
        }
        let verdict = |total: f64| {
            if total > COMPOSITE_PRESENT_MS {
                "OVER"
            } else {
                "ok"
            }
        };
        match (p95[6], p95[7], &self.offscreen_display) {
            (Some(c), Some(p), _) => {
                let _ = writeln!(
                    out,
                    "gpu composite + present p95 {:.3} ms, budget {COMPOSITE_PRESENT_MS:.1}: {}",
                    c + p,
                    verdict(c + p)
                );
            }
            (Some(c), None, Some(size)) => {
                let _ = writeln!(
                    out,
                    "gpu composite (with present to {size}) p95 {c:.3} ms, budget {COMPOSITE_PRESENT_MS:.1}: {}",
                    verdict(c)
                );
            }
            (Some(_), None, None) => {
                let _ = writeln!(
                    out,
                    "gpu present not measured: run in a window, or headless with --display"
                );
            }
            _ => {}
        }
        for (name, samples) in [
            ("CPU frame without timestamp wait", &self.cpu_without_wait),
            ("GPU frame with offscreen present", &self.total_gpu),
            ("CPU water draws", &self.water_cpu),
            ("GPU water pass", &self.water_gpu),
        ] {
            if let Some(s) = Stats::of(samples) {
                let _ = writeln!(out, "{name}: p95 {:.3} ms, max {:.3} ms", s.p95, s.max);
            }
        }
        if let Some(after_second) = self.total_gpu.get(60..)
            && let Some(s) = Stats::of(after_second)
        {
            let _ = writeln!(out, "GPU frame after first second: max {:.3} ms", s.max);
        }
        out
    }
}

struct Stats {
    n: usize,
    mean: f64,
    p50: f64,
    p95: f64,
    p99: f64,
    max: f64,
}

impl Stats {
    fn of(samples: &[Duration]) -> Option<Self> {
        if samples.is_empty() {
            return None;
        }
        let mut ms: Vec<f64> = samples.iter().map(|d| d.as_secs_f64() * 1e3).collect();
        ms.sort_by(f64::total_cmp);
        let n = ms.len();
        // Nearest-rank percentile.
        let at = |p: usize| ms[(n * p).div_ceil(100).clamp(1, n) - 1];
        // Sample counts are far below 2^52, exact in f64.
        let mean = ms.iter().sum::<f64>() / n as f64;
        Some(Self {
            n,
            mean,
            p50: at(50),
            p95: at(95),
            p99: at(99),
            max: ms[n - 1],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_are_nearest_rank() {
        let samples: Vec<Duration> = (1..=100).map(Duration::from_millis).collect();
        let s = Stats::of(&samples).expect("samples");
        assert_eq!(
            (s.n, s.p50, s.p95, s.p99, s.max),
            (100, 50.0, 95.0, 99.0, 100.0)
        );
        assert!((s.mean - 50.5).abs() < 1e-9);
        let one = Stats::of(&[Duration::from_millis(3)]).expect("one");
        assert_eq!((one.p50, one.p95, one.max), (3.0, 3.0, 3.0));
        assert!(Stats::of(&[]).is_none());
    }

    #[test]
    fn reports_stages_over_budget() {
        let mut p = Profile::default();
        for _ in 0..20 {
            p.tick(Duration::from_millis(3));
        }
        p.present(Duration::from_micros(100));
        let report = p.report("test");
        let tick = report
            .lines()
            .find(|l| l.starts_with("tick"))
            .expect("tick row");
        assert!(tick.ends_with("OVER"), "{tick}");
        assert!(
            report
                .lines()
                .any(|l| l.starts_with("gpu world") && l.contains(" 0 "))
        );
    }
}
