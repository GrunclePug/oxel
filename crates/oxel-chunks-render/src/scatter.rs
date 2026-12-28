//! Stream sparse changes via one write and one dispatch per batch.
//! Publishing on the scene queue orders reuse after the preceding draw.
use super::*;
use oxel_chunks::{horizon::Horizon, surface::Pages};

/// One reusable packet. Move it to the render thread for submission and
/// return it when the queue has consumed the changes.
pub struct Publisher {
    device: Device,
    queue: Queue,
    ids: usize,
    bytes: u64,
    nodes: usize,
    pipeline: ComputePipeline,
    group: BindGroup,
    changes: Buffer,
    spans: Vec<[u32; 3]>,
    payload: Vec<u32>,
}

impl SurfaceBuffer {
    pub fn publisher(&self, batch: usize) -> io::Result<Publisher> {
        if !(1..=16384).contains(&batch) {
            return Err(io::Error::other("invalid upload batch"));
        }
        let device = &self.device;
        let pipeline = pipeline(device, include_str!("scatter.wgsl"), "publish")?;
        // Three header words. Each page has at most three spans, 256
        // samples, two directory words and 21 changed bounds up to root.
        let nodes = self.index.size() as usize / 32;
        let words = 3 + batch * (258 + 3 * 3) + 3 * nodes.min(21 * batch);
        let changes = device.create_buffer(&BufferDescriptor {
            label: Some("Surface changes"),
            size: (4 * words) as u64,
            usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group = device.create_bind_group(&BindGroupDescriptor {
            label: Some("Publish surface changes"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: [(0, &changes), (1, &self.buffer), (2, &self.index)]
                .map(|(binding, buf)| BindGroupEntry {
                    binding,
                    resource: buf.as_entire_binding(),
                })
                .as_slice(),
        });
        Ok(Publisher {
            device: device.clone(),
            queue: self.queue.clone(),
            ids: self.ids,
            nodes,
            bytes: self.buffer.size(),
            pipeline,
            group,
            changes,
            spans: Vec::with_capacity(3 * batch),
            payload: Vec::with_capacity(words),
        })
    }
}

impl Publisher {
    /// Convenience path for an arbitrary window, including cold starts
    /// that need multiple dispatches. Returns bytes including commands.
    pub fn upload(&mut self, pages: &mut Pages) -> usize {
        let bytes = self.pack(pages, true, None);
        self.submit();
        bytes
    }

    /// Stage at most the configured batch of detail changes after the
    /// prefix has been uploaded. No driver calls. Submit before reusing it.
    pub fn stage(&mut self, pages: &mut Pages) -> usize {
        self.pack(pages, false, None)
    }

    /// Co-publish newly measured bounds in the same dispatch. Each node
    /// is written once even if several children arrived together.
    pub fn stage_with_bounds(
        &mut self,
        pages: &mut Pages,
        view: &Horizon,
        changed: &mut [usize],
    ) -> usize {
        assert_eq!(self.nodes, view.nodes().len());
        changed.sort_unstable();
        self.pack(pages, false, Some((view, changed)))
    }

    fn pack(
        &mut self,
        pages: &mut Pages,
        split: bool,
        bounds: Option<(&Horizon, &[usize])>,
    ) -> usize {
        assert_eq!(self.ids, pages.directory_len());
        assert_eq!(self.bytes, size_of_val(pages.words()) as u64);
        self.reset();
        let mut bytes = 0;
        pages.flush(|mut dst, mut words| {
            while !words.is_empty() {
                let len = words.len().min(256);
                if self.spans.len() == self.spans.capacity()
                    || self.payload.len() + len + 3 * (self.spans.len() + 1)
                        > self.payload.capacity()
                {
                    assert!(split, "staging exceeds configured publication batch");
                    bytes += self.finish(None);
                    self.submit();
                    self.reset();
                }
                self.spans
                    .push([self.payload.len() as u32, dst as u32, len as u32]);
                self.payload.extend_from_slice(&words[..len]);
                dst += len;
                words = &words[len..];
            }
        });
        bytes + self.finish(bounds)
    }

    fn reset(&mut self) {
        self.spans.clear();
        self.payload.clear();
        self.payload.extend_from_slice(&[0; 3]);
    }

    fn finish(&mut self, bounds: Option<(&Horizon, &[usize])>) -> usize {
        self.payload[0] = self.payload.len() as u32;
        if let Some((view, changes)) = bounds {
            for same in changes.chunk_by(|a, b| a == b) {
                let i = same[0];
                let node = view.nodes()[i];
                self.payload
                    .extend_from_slice(&[i as u32, node[4], node[5]]);
            }
        }
        self.payload[1] = self.payload.len() as u32;
        self.payload[2] = self.spans.len() as u32;
        if self.spans.is_empty() && self.payload[0] == self.payload[1] {
            return 0;
        }
        assert!(self.payload.len() + 3 * self.spans.len() <= self.changes.size() as usize / 4);
        self.payload
            .extend_from_slice(bytemuck::cast_slice(&self.spans));
        self.payload.len() * 4
    }

    pub fn submit(&self) {
        if self.payload.is_empty() {
            return;
        }
        let groups =
            (self.spans.len() as u32).max((self.payload[1] - self.payload[0]).div_ceil(3 * 64));
        if groups == 0 {
            return;
        }
        self.queue
            .write_buffer(&self.changes, 0, bytemuck::cast_slice(&self.payload));
        let mut cmd = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = cmd.begin_compute_pass(&ComputePassDescriptor {
                label: Some("Publish"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.group, &[]);
            pass.dispatch_workgroups(groups, 1, 1);
        }
        self.queue.submit([cmd.finish()]);
    }
}
