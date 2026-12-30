//! The window cannot stop for timestamp queries. Copy a few pictures at a
//! time to a ring of readbacks. Submission of later frames runs the mapping
//! callbacks. A full ring costs a sample, never a wait or another buffer.
use super::{Gpu, Meter, SLOTS};
use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};
use std::time::{Duration, Instant};
use wgpu::*;

const BATCH: usize = 8;
const STRIDE: u64 = 2 * SLOTS as u64 * 8;

struct Frame {
    id: u64,
    submitted: Instant,
    labels: Vec<&'static str>,
}
struct Batch {
    buffer: Buffer,
    mapped: Arc<AtomicU8>,
    frames: [Frame; BATCH],
    count: usize,
}
impl Batch {
    fn new(device: &Device) -> Self {
        Self {
            buffer: device.create_buffer(&BufferDescriptor {
                label: Some("Frame times"),
                size: STRIDE * BATCH as u64,
                usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
                mapped_at_creation: false,
            }),
            mapped: Arc::default(),
            frames: std::array::from_fn(|_| Frame {
                id: 0,
                submitted: Instant::now(),
                labels: Vec::with_capacity(SLOTS as usize),
            }),
            count: 0,
        }
    }
}

pub(super) struct Stream {
    batches: [Batch; 3],
    index: usize,
    frame: u64,
    period_ms: f64,
    pub(super) encoders: bool,
    pub(super) first: u32,
    pub(super) passes: bool,
    named: bool,
    pub(super) active: bool,
}

impl Meter {
    /// Collect desktop timings on adapters with timestamp queries. A pair
    /// around the whole command buffer is sufficient when nobody needs laps.
    pub fn live(gpu: &Gpu) -> Self {
        let mut meter = Self::with_capacity(gpu, BATCH as u32).unwrap_or_default();
        meter.cpu.reserve(SLOTS as usize);
        if meter.queries.is_none() {
            return meter;
        }
        meter.labels.reserve(SLOTS as usize);
        meter.stream = Some(Box::new(Stream {
            batches: std::array::from_fn(|_| Batch::new(&gpu.device)),
            index: 0,
            frame: 0,
            period_ms: f64::from(gpu.queue.get_timestamp_period()) * 1e-6,
            encoders: gpu
                .device
                .features()
                .contains(Features::TIMESTAMP_QUERY_INSIDE_ENCODERS),
            first: 0,
            passes: false,
            named: false,
            active: false,
        }));
        meter
    }

    /// Before preparing the scene. Older adapters can only stamp whole
    /// passes. The span from the first pass to the last is then the total.
    pub fn begin_live(&mut self, cmd: &mut CommandEncoder, frame: u64, detailed: bool) {
        self.labels.clear();
        self.cpu.clear();
        self.mark = detailed.then(std::time::Instant::now);
        let (Some(stream), Some(q)) = (&mut self.stream, &self.queries) else {
            return;
        };
        stream.frame = frame;
        stream.active = stream.batches[stream.index].count < BATCH;
        stream.passes = detailed;
        stream.named = detailed;
        if stream.active && stream.encoders {
            self.labels.push("All");
            cmd.write_timestamp(&q.set, stream.first);
        }
    }

    /// On adapters without encoder timestamps, keep the two boundary
    /// passes, even when no per-pass timings were requested.
    pub fn last_pass(&mut self, label: &'static str) -> Option<RenderPassTimestampWrites<'_>> {
        if let Some(s) = &mut self.stream
            && !s.encoders
        {
            s.passes = true;
        }
        self.pass(label)
    }

    /// After drawing the instruments and before submitting the frame.
    pub fn end_live(&mut self, cmd: &mut CommandEncoder) {
        let (Some(stream), Some(q)) = (&mut self.stream, &self.queries) else {
            return;
        };
        let batch = &mut stream.batches[stream.index];
        if batch.count == BATCH || self.labels.is_empty() {
            return;
        }
        if stream.encoders {
            cmd.write_timestamp(&q.set, stream.first + 1);
        }
        // Pack consecutive frames together. Resolve only once per batch,
        // even across changes of detail or during a reset.
        stream.first += 2 * self.labels.len() as u32;
        let sample = &mut batch.frames[batch.count];
        sample.id = stream.frame;
        sample.submitted = Instant::now();
        std::mem::swap(&mut sample.labels, &mut self.labels);
        if !stream.named {
            // Boundary passes alone cannot identify the longest pass.
            sample.labels.fill("All");
        }
        batch.count += 1;
        if batch.count == BATCH {
            self.resolve_live(cmd);
        }
    }

    fn resolve_live(&mut self, cmd: &mut CommandEncoder) {
        let (Some(stream), Some(q)) = (&mut self.stream, &self.queries) else {
            return;
        };
        let batch = &mut stream.batches[stream.index];
        let used = std::mem::take(&mut stream.first);
        cmd.resolve_query_set(&q.set, 0..used, &q.resolved, 0);
        cmd.copy_buffer_to_buffer(&q.resolved, 0, &batch.buffer, 0, u64::from(used) * 8);
        let ready = batch.mapped.clone();
        cmd.map_buffer_on_submit(&batch.buffer, MapMode::Read, .., move |result| {
            ready.store(if result.is_ok() { 1 } else { 2 }, Ordering::Release);
        });
        stream.index = (stream.index + 1) % stream.batches.len();
    }

    /// Only on closing a logged window. Give the last few samples a
    /// chance to arrive, including when the session lasted under a batch.
    pub fn finish_live(&mut self, gpu: &Gpu) {
        let Some(stream) = &self.stream else { return };
        if stream.first != 0 {
            let mut cmd = gpu.device.create_command_encoder(&Default::default());
            self.resolve_live(&mut cmd);
            gpu.queue.submit([cmd.finish()]);
        }
        let _ = gpu.device.poll(PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_millis(100)),
        });
    }

    /// Completed frame numbers, GPU span and longest named pass in ms.
    /// A failed map is missing data, not a zero-duration picture.
    pub fn collect(&mut self, mut record: impl FnMut(u64, Instant, f64, Lap)) {
        let Some(stream) = &mut self.stream else {
            return;
        };
        for batch in &mut stream.batches {
            if batch.count == 0 || batch.mapped.load(Ordering::Acquire) == 0 {
                continue;
            }
            let status = batch.mapped.swap(0, Ordering::Acquire);
            if status == 1 {
                if let Ok(bytes) = batch.buffer.slice(..).get_mapped_range() {
                    let mut start = 0;
                    for frame in &batch.frames[..batch.count] {
                        let end = start + frame.labels.len() * 16;
                        if let Some((ms, pass)) =
                            span(&bytes[start..end], &frame.labels, stream.period_ms)
                        {
                            record(frame.id, frame.submitted, ms, pass);
                        }
                        start = end;
                    }
                }
                batch.buffer.unmap();
            }
            batch.count = 0;
        }
    }
}

type Lap = (&'static str, f64);

fn span(data: &[u8], labels: &[&'static str], period: f64) -> Option<(f64, Lap)> {
    let (mut lo, mut hi) = (u64::MAX, 0);
    let mut longest = ("", 0.);
    for (&label, pair) in labels.iter().zip(data.as_chunks::<16>().0) {
        let [start, end] = pair.as_chunks::<8>().0 else {
            unreachable!()
        };
        let (a, b) = (u64::from_le_bytes(*start), u64::from_le_bytes(*end));
        if b < a {
            return None;
        }
        lo = lo.min(a);
        hi = hi.max(b);
        let ms = (b - a) as f64 * period;
        if label != "All" && ms > longest.1 {
            longest = (label, ms);
        }
    }
    (hi > lo).then(|| ((hi - lo) as f64 * period, longest))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_gpu_time_spans_overlapping_passes_and_ignores_the_tail() {
        let times = [4u64, 44, 6, 28, 18, 30, 32, 1000].map(u64::to_le_bytes);
        let bytes = times.as_flattened();
        assert_eq!(
            span(bytes, &["All", "Sky", "Water"], 0.5),
            Some((20., ("Sky", 11.)))
        );
        assert_eq!(
            span(&bytes[16..], &["Sky", "Water"], 0.5),
            Some((12., ("Sky", 11.)))
        );
        assert!(span(bytes, &[], 1.).is_none());
        assert!(span(&bytes[8..], &["Sky"], 1.).is_none());
    }
}
