//! GPU pass timings from timestamp queries, for `--profile` (SPEC 2).

use std::time::Duration;

use crate::gpu::Gpu;

/// Timestamps written between passes, read back after the work completes.
///
/// Reading back waits for the GPU, so a profiled run loses CPU and GPU overlap;
/// the pass times themselves are unaffected.
pub(crate) struct GpuTimer {
    set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    read: wgpu::Buffer,
    slots: u32,
    period_ns: f64,
}

impl GpuTimer {
    /// A timer with `slots` timestamps, or `None` when the device can't write
    /// timestamps between passes.
    pub(crate) fn new(gpu: &Gpu, slots: u32) -> Option<Self> {
        let needed =
            wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
        if !gpu.device.features().contains(needed) {
            return None;
        }
        let size = u64::from(slots) * u64::from(wgpu::QUERY_SIZE);
        let set = gpu.device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("timestamps"),
            ty: wgpu::QueryType::Timestamp,
            count: slots,
        });
        let resolve = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("timestamp resolve"),
            size,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let read = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("timestamp read"),
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Some(Self {
            set,
            resolve,
            read,
            slots,
            period_ns: f64::from(gpu.queue.get_timestamp_period()),
        })
    }

    /// Writes timestamp `slot` at this point in `encoder`.
    pub(crate) fn mark(&self, encoder: &mut wgpu::CommandEncoder, slot: u32) {
        encoder.write_timestamp(&self.set, slot);
    }

    /// Writes within a pass; the caller enables TIMESTAMP_QUERY_INSIDE_PASSES.
    pub(crate) fn mark_pass(&self, pass: &mut wgpu::RenderPass<'_>, slot: u32) {
        pass.write_timestamp(&self.set, slot);
    }

    /// Copies the timestamps out; call after the last mark, before submitting.
    pub(crate) fn finish(&self, encoder: &mut wgpu::CommandEncoder) {
        encoder.resolve_query_set(&self.set, 0..self.slots, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.read, 0, self.read.size());
    }

    /// Waits for the submitted work and returns the time between each pair of
    /// consecutive marks, or `None` if the read back failed.
    pub(crate) fn read(&self, gpu: &Gpu) -> Option<Vec<Duration>> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.read
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| {
                let _ = tx.send(r);
            });
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
        rx.recv().ok()?.ok()?;
        let ticks: Option<Vec<u64>> = self.read.slice(..).get_mapped_range().ok().map(|data| {
            data.as_chunks::<8>()
                .0
                .iter()
                .map(|b| u64::from_le_bytes(*b))
                .collect()
        });
        // Unmapped even when the range couldn't be read, so the next frame can copy into it.
        self.read.unmap();
        let ticks = ticks?;
        Some(
            ticks
                .windows(2)
                .map(|w| {
                    // Tick counts between passes are far below 2^52, exact in f64.
                    let ns = w[1].saturating_sub(w[0]) as f64 * self.period_ns;
                    Duration::from_secs_f64(ns / 1e9)
                })
                .collect(),
        )
    }
}
