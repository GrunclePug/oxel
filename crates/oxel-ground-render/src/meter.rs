//! Time each pass takes on the graphics card, for measurements only.
use super::gpu::Gpu;
use anyhow::{Context, Result};
use wgpu::*;

/// Passes in one frame, at most.
const SLOTS: u32 = 64;

struct Queries {
    set: QuerySet,
    resolved: Buffer,
    readable: Buffer,
}

/// Does nothing until it is switched on.
#[derive(Default)]
pub struct Meter {
    queries: Option<Queries>,
    labels: Vec<&'static str>,
}

impl Meter {
    pub fn start(gpu: &Gpu) -> Result<Self> {
        let device = &gpu.device;
        anyhow::ensure!(
            device.features().contains(Features::TIMESTAMP_QUERY),
            "this graphics card has no timestamp queries"
        );
        let size = u64::from(2 * SLOTS) * 8;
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
                    count: 2 * SLOTS,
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
            labels: Vec::new(),
        })
    }
    pub(crate) fn begin_frame(&mut self) {
        self.labels.clear();
    }
    /// The clock and the two slots for the times of the next pass.
    fn slots(&mut self, label: &'static str) -> Option<(&QuerySet, [Option<u32>; 2])> {
        let queries = self.queries.as_ref()?;
        let at = 2 * self.labels.len() as u32;
        // One that is left out would make the frame look cheaper than it is.
        assert!(
            at < 2 * SLOTS,
            "the meter has no room for {label}, raise SLOTS"
        );
        self.labels.push(label);
        Some((&queries.set, [Some(at), Some(at + 1)]))
    }
    pub(crate) fn pass(&mut self, label: &'static str) -> Option<RenderPassTimestampWrites<'_>> {
        let (query_set, [begin, end]) = self.slots(label)?;
        Some(RenderPassTimestampWrites {
            query_set,
            beginning_of_pass_write_index: begin,
            end_of_pass_write_index: end,
        })
    }
    pub(crate) fn compute(
        &mut self,
        label: &'static str,
    ) -> Option<ComputePassTimestampWrites<'_>> {
        let (query_set, [begin, end]) = self.slots(label)?;
        Some(ComputePassTimestampWrites {
            query_set,
            beginning_of_pass_write_index: begin,
            end_of_pass_write_index: end,
        })
    }
    pub(crate) fn end_frame(&self, cmd: &mut CommandEncoder) {
        if let Some(q) = &self.queries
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
