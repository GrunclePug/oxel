//! Wall time on the processor and pass times on the graphics card, for measurements only.
mod stream;
use super::gpu::Gpu;
use anyhow::{Context, Result};
use std::time::Instant;
use wgpu::*;

/// Passes in one frame, at most.
const SLOTS: u32 = 82;

struct Queries {
    set: QuerySet,
    resolved: Buffer,
    readable: Buffer,
}

/// Does nothing until it is switched on.
#[derive(Default)]
pub struct Meter {
    queries: Option<Queries>,
    stream: Option<Box<stream::Stream>>,
    labels: Vec<&'static str>,
    mark: Option<Instant>,
    cpu: Vec<(&'static str, f64)>,
}

impl Meter {
    pub fn start(gpu: &Gpu) -> Result<Self> {
        Self::with_capacity(gpu, 1)
    }
    fn with_capacity(gpu: &Gpu, frames: u32) -> Result<Self> {
        let device = &gpu.device;
        anyhow::ensure!(
            device.features().contains(Features::TIMESTAMP_QUERY),
            "this graphics card has no timestamp queries"
        );
        let size = u64::from(2 * SLOTS * frames) * 8;
        let buffer = |label, usage| {
            device.create_buffer(&BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        Ok(Self {
            queries: Some(Queries {
                set: device.create_query_set(&QuerySetDescriptor {
                    label: Some("Pass times"),
                    ty: QueryType::Timestamp,
                    count: 2 * SLOTS * frames,
                }),
                resolved: buffer(
                    "Pass times",
                    BufferUsages::QUERY_RESOLVE | BufferUsages::COPY_SRC,
                ),
                readable: buffer(
                    "Read pass times",
                    BufferUsages::COPY_DST | BufferUsages::MAP_READ,
                ),
            }),
            ..Self::default()
        })
    }
    /// Start the wall clock before preparing the scene, when measuring a replay.
    pub fn begin_cpu(&mut self) {
        self.cpu.clear();
        self.mark = self.queries.as_ref().map(|_| Instant::now());
    }
    /// The desktop session log needs only the CPU laps, even on adapters
    /// without timestamp queries.
    pub fn record_cpu(&mut self) {
        self.cpu.clear();
        self.mark = Some(Instant::now());
    }
    /// Record time since the previous mark, including any wait on the driver.
    pub fn lap(&mut self, label: &'static str) {
        if let Some(last) = &mut self.mark {
            let now = Instant::now();
            self.cpu.push((label, (now - *last).as_secs_f64() * 1000.));
            *last = now;
        }
    }
    /// Stop at the last mark so idle time cannot enter the next sample.
    pub fn end_cpu(&mut self, label: &'static str) {
        self.lap(label);
        self.mark = None;
    }
    pub fn cpu_ms(&self) -> &[(&'static str, f64)] {
        &self.cpu
    }
    pub(crate) fn begin_frame(&mut self) {
        if self.stream.is_none() {
            self.labels.clear();
        }
    }
    /// The clock and the two slots for the times of the next pass.
    fn slots(&mut self, label: &'static str) -> Option<(&QuerySet, [Option<u32>; 2])> {
        if self
            .stream
            .as_ref()
            .is_some_and(|s| !s.active || !s.passes && (s.encoders || !self.labels.is_empty()))
        {
            return None;
        }
        let queries = self.queries.as_ref()?;
        let at = 2 * self.labels.len() as u32;
        // One that is left out would make the frame look cheaper than it is.
        assert!(
            at < 2 * SLOTS,
            "the meter has no room for {label}, raise SLOTS"
        );
        self.labels.push(label);
        let at = at + self.stream.as_ref().map_or(0, |s| s.first);
        Some((&queries.set, [Some(at), Some(at + 1)]))
    }
    /// Timestamp an application render pass in the same frame as the terrain.
    pub fn pass(&mut self, label: &'static str) -> Option<RenderPassTimestampWrites<'_>> {
        let (query_set, [begin, end]) = self.slots(label)?;
        Some(RenderPassTimestampWrites {
            query_set,
            beginning_of_pass_write_index: begin,
            end_of_pass_write_index: end,
        })
    }
    /// Timestamp an application compute pass in the same frame as the terrain.
    pub fn compute(&mut self, label: &'static str) -> Option<ComputePassTimestampWrites<'_>> {
        let (query_set, [begin, end]) = self.slots(label)?;
        Some(ComputePassTimestampWrites {
            query_set,
            beginning_of_pass_write_index: begin,
            end_of_pass_write_index: end,
        })
    }
    /// Time work outside render and compute passes, including external commands.
    pub(crate) fn start_commands(
        &mut self,
        gpu: &Gpu,
        cmd: &mut CommandEncoder,
        label: &'static str,
    ) -> Option<u32> {
        if !gpu
            .device
            .features()
            .contains(Features::TIMESTAMP_QUERY_INSIDE_ENCODERS)
        {
            return None;
        }
        let (set, [begin, end]) = self.slots(label)?;
        cmd.write_timestamp(set, begin?);
        end
    }

    pub(crate) fn end_commands(&self, cmd: &mut CommandEncoder, end: Option<u32>) {
        if let (Some(q), Some(end)) = (&self.queries, end) {
            cmd.write_timestamp(&q.set, end);
        }
    }

    pub(crate) fn end_frame(&self, cmd: &mut CommandEncoder) {
        if self.stream.is_none()
            && let Some(q) = &self.queries
            && !self.labels.is_empty()
        {
            let used = 2 * self.labels.len() as u32;
            cmd.resolve_query_set(&q.set, 0..used, &q.resolved, 0);
            cmd.copy_buffer_to_buffer(&q.resolved, 0, &q.readable, 0, u64::from(used) * 8);
        }
    }
    /// Milliseconds per pass of the latest submitted frame, then its whole
    /// span as "All". Waits for the card.
    pub fn read(&self, gpu: &Gpu) -> Result<Vec<(&'static str, f64)>> {
        let queries = self.queries.as_ref().context("the meter is off")?;
        let slice = queries.readable.slice(..);
        slice.map_async(MapMode::Read, |_| {});
        gpu.wait()?;
        let raw: Vec<u64> = slice
            .get_mapped_range()?
            .as_chunks::<8>()
            .0
            .iter()
            .map(|b| u64::from_le_bytes(*b))
            .collect();
        queries.readable.unmap();
        let used = &raw[..2 * self.labels.len()];
        let ms = |ticks: u64| ticks as f64 * f64::from(gpu.queue.get_timestamp_period()) * 1e-6;
        let mut out: Vec<_> = self
            .labels
            .iter()
            .zip(used.as_chunks::<2>().0)
            .map(|(label, [a, b])| (*label, ms(b.saturating_sub(*a))))
            .collect();
        if let (Some(a), Some(b)) = (used.iter().min(), used.iter().max()) {
            out.push(("All", ms(b - a)));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_pictures_do_not_start_the_clock() {
        let mut meter = Meter::default();
        meter.begin_cpu();
        meter.lap("scene");
        assert!(meter.cpu_ms().is_empty());
        assert_eq!(meter.cpu.capacity(), 0);
    }

    #[test]
    fn the_gpu_passes_do_not_reset_the_scene_clock() {
        let mut meter = Meter {
            mark: Some(Instant::now()),
            ..Meter::default()
        };
        meter.lap("scene");
        meter.begin_frame();
        meter.end_cpu("submit");
        meter.lap("idle");
        assert_eq!(
            meter.cpu_ms().iter().map(|m| m.0).collect::<Vec<_>>(),
            ["scene", "submit"]
        );
        meter.begin_cpu();
        assert!(meter.cpu_ms().is_empty());
    }
}
