//! Keep the endpoints on the card. In one queue write send a small list
//! of changed places followed by just the endpoint tiles missing there.
use super::*;
use snapshot::{EMPTY, Tile};

const LABEL: &str = "Blend coat tiles";
const _: () = assert!(TILE == 8 && TEXELS == 64 && LAYERS == 3);
const BYTES: usize = size_of::<[[Texel; LAYERS as usize]; TEXELS]>();

/// Intrusive lists in the unused atlas spots. The high bit distinguishes
/// a gutter from its owner, so only one lane writes each destination.
pub(super) fn aliases(surface: &Surface) -> Vec<u32> {
    const GUTTER: u32 = 1 << 31;
    let mut next: Vec<_> = surface
        .spots
        .iter()
        .map(|s| if s.area > 0. { GUTTER - 1 } else { u32::MAX })
        .collect();
    for &(to, source) in &surface.aliases {
        debug_assert_eq!(next[source as usize] & GUTTER, 0);
        debug_assert!(surface.spots[to as usize].area == 0.);
        next[to as usize] = next[source as usize] | GUTTER;
        next[source as usize] = to;
    }
    next
}

#[derive(Default)]
pub(super) struct Layer {
    history: Option<Buffer>,
    group: Option<BindGroup>,
    // Until the compute pass is recorded, this is the last pair of
    // endpoints actually on the card. A later upload replaces the packet.
    previous: Option<Sample>,
    count: u32,
}

#[derive(Default)]
pub(super) struct Batch {
    pub pending: bool,
    pipeline: Option<ComputePipeline>,
    buffer: Option<Buffer>,
    due: Vec<u32>,
    headers: Vec<u32>,
    #[cfg(test)]
    sent: usize,
}

/// 0 clears, 1 and 2 refer to the last picture, 3 and up index the
/// new words. A set high bit asks the card to zero the last five planes.
fn endpoint<'a>(tile: &'a Tile, old: [&Tile; 2], send: &mut Vec<&'a [u8]>, words: &mut u32) -> u32 {
    if std::ptr::eq(tile, &EMPTY) {
        0
    } else if std::ptr::eq(tile, old[0]) {
        1
    } else if std::ptr::eq(tile, old[1]) {
        2
    } else {
        let data = tile.bytes();
        let start = *words + 3;
        *words += (data.len() / 4) as u32;
        send.push(data);
        start | (u32::from(data.len() < BYTES) << 31)
    }
}

impl Batch {
    pub fn follow(&mut self, donor: &Self, device: &Device) {
        if self.pipeline.is_none() {
            if let Some(pipeline) = &donor.pipeline {
                self.pipeline = Some(pipeline.clone());
            } else {
                self.init(device);
            }
        }
    }

    pub fn init(&mut self, device: &Device) {
        self.pipeline.get_or_insert_with(|| {
            let module = Gpu::shader(device, LABEL, &[include_str!("blend.wgsl")]);
            Gpu::compute_pipeline(
                device,
                &ComputePipelineDescriptor {
                    label: Some(LABEL),
                    layout: None,
                    module: &module,
                    entry_point: Some("blend"),
                    compilation_options: Default::default(),
                    cache: None,
                },
            )
        });
    }

    pub fn upload(&mut self, gpu: &Gpu, shapes: &[Option<Shape>], things: &mut [Option<Thing>]) {
        self.pending = false;
        let mut send = vec![];
        let mut words = 0;
        let headers = &mut self.headers;
        // Word 0 points to the pixels, the others to each part's commands.
        headers.clear();
        let prefix = 1 + things.len();
        headers.resize(prefix, 0);
        for (i, thing) in things.iter_mut().enumerate() {
            let Some(thing) = thing else { continue };
            let old = match (thing.blend.previous.take(), thing.next.take()) {
                (None, None) => continue,
                (Some(last), None) => last,
                (last, Some(next)) => {
                    let shown = std::mem::replace(&mut thing.shown, next);
                    last.unwrap_or(shown)
                }
            };
            thing.blend.count = 0;
            let sample = &thing.shown;
            self.due.clear();
            sample.changes(&old, &mut self.due);
            thing.lift = sample.lift();
            if self.due.is_empty() {
                continue;
            }
            thing.changed = true;
            if let Some(raised) = &mut thing.raised {
                raised.dirty = true;
            }
            thing.blend.count = self.due.len() as u32;
            headers[1 + i] = headers.len() as u32;
            for &place in &self.due {
                let previous = old.tiles(place);
                let [a, b] = sample.tiles(place);
                let from = endpoint(a, previous, &mut send, &mut words);
                let to = if std::ptr::eq(a, b) {
                    from
                } else {
                    endpoint(b, previous, &mut send, &mut words)
                };
                headers.extend([place, from, to, sample.t.to_bits()]);
            }
            thing.blend.previous = Some(old);
        }
        #[cfg(test)]
        {
            self.sent = send.len();
        }
        if headers.len() == prefix {
            return;
        }
        headers[0] = headers.len() as u32;
        let header_bytes: &[u8] = bytemuck::cast_slice(headers);
        let size = header_bytes.len() as u64 + 4 * u64::from(words);
        let grew = self.buffer.as_ref().is_none_or(|b| b.size() < size);
        if grew {
            self.buffer = Some(gpu.device.create_buffer(&BufferDescriptor {
                label: Some(LABEL),
                size: size.next_power_of_two().max(4096),
                usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        let packet = self.buffer.as_ref().expect("room for the updates");
        let mut view = gpu
            .queue
            .write_buffer_with(packet, 0, BufferSize::new(size).expect("a header"))
            .expect("allocated the packet");
        view.slice(..header_bytes.len())
            .copy_from_slice(header_bytes);
        let mut at = header_bytes.len();
        for data in send {
            view.slice(at..at + data.len()).copy_from_slice(data);
            at += data.len();
        }
        drop(view);
        self.init(&gpu.device);
        let pipeline = self.pipeline.as_ref().expect("coat compute");
        let packet = self.buffer.as_ref().expect("the updates");
        for thing in things.iter_mut().flatten() {
            let layer = &mut thing.blend;
            if grew {
                layer.group = None;
            }
            if layer.count == 0 || layer.group.is_some() {
                continue;
            }
            let shape = shapes[thing.shape].as_ref().expect(KNOWN);
            let history = layer.history.get_or_insert_with(|| {
                gpu.device.create_buffer(&BufferDescriptor {
                    label: Some("Coat endpoints"),
                    size: (2 * shape.surface.tiles() * BYTES) as u64,
                    usage: BufferUsages::STORAGE,
                    mapped_at_creation: false,
                })
            });
            let maps = thing.maps.create_view(&TextureViewDescriptor {
                dimension: Some(TextureViewDimension::D2Array),
                array_layer_count: Some(LAYERS),
                usage: Some(TextureUsages::STORAGE_BINDING),
                ..Default::default()
            });
            let entries = [
                packet.as_entire_binding(),
                history.as_entire_binding(),
                shape.aliases.as_entire_binding(),
                BindingResource::TextureView(&maps),
                thing.paint.as_entire_binding(),
            ];
            let mut i = 0;
            let entries = entries.map(|resource| {
                let binding = i;
                i += 1;
                BindGroupEntry { binding, resource }
            });
            layer.group = Some(gpu.device.create_bind_group(&BindGroupDescriptor {
                label: Some(LABEL),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &entries,
            }));
        }
    }

    pub fn resolve(
        &self,
        cmd: &mut CommandEncoder,
        meter: &mut Meter,
        things: &mut [Option<Thing>],
    ) {
        let Some(pipeline) = self.pipeline.as_ref() else {
            return;
        };
        let mut active = things
            .iter_mut()
            .flatten()
            .map(|t| &mut t.blend)
            .filter(|l| l.count > 0)
            .peekable();
        if active.peek().is_none() {
            return;
        }
        let mut pass = cmd.begin_compute_pass(&ComputePassDescriptor {
            label: Some(LABEL),
            timestamp_writes: meter.compute(LABEL),
        });
        pass.set_pipeline(pipeline);
        for layer in active {
            pass.set_bind_group(0, &layer.group, &[]);
            pass.dispatch_workgroups(std::mem::take(&mut layer.count), 1, 1);
            layer.previous = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_coat::{Base, Stuff};

    #[test]
    fn the_card_keeps_both_endpoints_and_writes_all_gutters() {
        let gpu = Gpu::new(&Instance::default(), None).expect("a graphics driver");
        let mesh = Mesh::block([0.23; 3], 0.1);
        let surface = Arc::new(Surface::new(&mesh.corners, &mesh.triangles, 0.03));
        let mut coats = Coats::default();
        let shape = coats.shape(&gpu, &mesh, &surface);
        let layers: [_; 3] = std::array::from_fn(|_| coats.layer(&gpu, shape));
        let mut coat = Coat::new(surface.clone(), Base::PAINT);
        let clean = Snapshot::default();
        coat.spread(Stuff::Water, 0.1, 1., |_| true);
        let water = clean.next(&coat);
        let sample = water.sample();
        assert!(!sample.clean());
        assert!(
            (0..surface.tiles() as u32)
                .all(|place| sample.tiles(place)[0].bytes().len() == 4 * TEXELS)
        );
        coat.spread(Stuff::Dirt, 0.4, 0.3, |p| p[1] < 0.);
        let damp = clean.next(&coat);
        coat.spread(Stuff::Snow, 4., 0.3, |p| p[0] < 0.);
        let wet = damp.next(&coat);
        let mut owner: Vec<_> = (0..surface.spots.len() as u32).collect();
        for &(spot, real) in &surface.aliases {
            owner[spot as usize] = real;
        }
        let [width, height] = surface.texels();
        let size = Extent3d {
            width: width as u32,
            height: height as u32,
            depth_or_array_layers: 1,
        };
        let read = gpu.device.create_texture(&TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba16Float,
            usage: TextureUsages::COPY_DST | TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        // Timing a partial upload and then changing a part again
        // before rendering must not refer to uncomputed endpoints.
        coats.show_sample(
            &gpu,
            layers[0],
            damp.sample(),
            Location::ZERO,
            [0., 0., 0., 1.],
        );
        coats.upload(&gpu);
        for (sample, sends) in [
            (damp.towards(&wet, 0.25), true),
            (damp.towards(&wet, 0.75), false),
            (wet.towards(&damp, 0.5), false),
            (damp.sample(), false),
            (clean.sample(), false),
            (wet.sample(), true),
            (water.sample(), true),
            (water.towards(&wet, 0.5), true),
        ] {
            for layer in layers {
                coats.show_sample(
                    &gpu,
                    layer,
                    sample.clone(),
                    Location::ZERO,
                    [0., 0., 0., 1.],
                );
            }
            coats.upload(&gpu);
            assert_eq!(coats.blend.sent > 0, sends);
            let mut cmd = gpu.device.create_command_encoder(&Default::default());
            coats.resolve(&mut cmd, &mut Meter::default());
            gpu.queue.submit([cmd.finish()]);
            for (layer, channel) in layers.into_iter().zip([0, 1, 2]) {
                let mut cmd = gpu.device.create_command_encoder(&Default::default());
                let image = &coats.things[layer].as_ref().unwrap().maps;
                let mut src = image.as_image_copy();
                src.origin.z = channel;
                cmd.copy_texture_to_texture(src, read.as_image_copy(), size);
                gpu.queue.submit([cmd.finish()]);
                let bytes = gpu.read_pixels(&read).unwrap();
                let texels: &[Texel] = bytemuck::cast_slice(&bytes);
                for (i, &source) in owner.iter().enumerate() {
                    let (tile, lane) = (i / TEXELS, i % TEXELS);
                    let x = tile % surface.size[0] * TILE + lane % TILE;
                    let y = tile / surface.size[0] * TILE + lane / TILE;
                    let expected = sample.pixel(source)[channel as usize];
                    let found = texels[y * width + x];
                    for (a, b) in found.into_iter().zip(expected) {
                        assert!(
                            a.to_bits().abs_diff(b.to_bits()) <= 1,
                            "layer {channel}, {i} from {source}: {found:?} instead of {expected:?}"
                        );
                    }
                }
            }
        }
    }
}
