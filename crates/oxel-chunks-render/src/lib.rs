//! Headless Vulkan runner for cell parity and first-hit pass timings.

use std::{
    io,
    sync::{LazyLock, Mutex},
};
use wgpu::{util::DeviceExt, *};

pub struct Run {
    pub adapter: String,
    /// GPU time of each measured dispatch, excluding uploads and readback.
    pub samples_ms: Vec<f64>,
    /// Final dispatch, in input ray order.
    pub results: Vec<[u32; 8]>,
}

fn open(timed: bool) -> io::Result<(String, Device, Queue)> {
    // As in oxel-render, avoid concurrent Vulkan driver discovery and opening.
    static INSTANCE: LazyLock<Mutex<Instance>> = LazyLock::new(|| {
        Mutex::new(Instance::new(InstanceDescriptor {
            backends: Backends::VULKAN,
            ..InstanceDescriptor::new_without_display_handle()
        }))
    });
    let instance = INSTANCE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let adapter = pollster::block_on(instance.request_adapter(&RequestAdapterOptions {
        power_preference: PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .map_err(|e| io::Error::other(format!("no Vulkan adapter for ray dispatch: {e}")))?;
    let name = adapter.get_info().name;
    let mut features = Features::empty();
    if timed {
        if !adapter.features().contains(Features::TIMESTAMP_QUERY) {
            return Err(io::Error::other(format!(
                "{name} lacks GPU timestamp queries"
            )));
        }
        features |= Features::TIMESTAMP_QUERY;
    }
    let (device, queue) = pollster::block_on(adapter.request_device(&DeviceDescriptor {
        required_features: features,
        ..Default::default()
    }))
    .map_err(io::Error::other)?;
    Ok((name, device, queue))
}

fn pipeline(device: &Device, source: &'static str) -> io::Result<ComputePipeline> {
    let validation = device.push_error_scope(ErrorFilter::Validation);
    let module = device.create_shader_module(ShaderModuleDescriptor {
        label: Some("Sparse rays"),
        source: ShaderSource::Wgsl(source.into()),
    });
    let pipeline = device.create_compute_pipeline(&ComputePipelineDescriptor {
        label: Some("First hit"),
        layout: None,
        module: &module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    if let Some(error) = pollster::block_on(validation.pop()) {
        return Err(io::Error::other(error));
    }
    Ok(pipeline)
}

/// Run once for parity (`repeats == 0`), or warm up three times and measure
/// `repeats` passes. One query set holds up to 2,048 pairs of timestamps.
pub fn dispatch(
    nodes: &[[u32; 8]],
    words: &[u32],
    rays: &[[f32; 8]],
    repeats: u32,
) -> io::Result<Run> {
    trace(oxel_chunks::RAY_WGSL, nodes, words, rays, repeats, None)
}

pub fn orbit(view: &oxel_chunks::orbit::Orbit, rays: &[[f32; 8]], repeats: u32) -> io::Result<Run> {
    trace(
        oxel_chunks::orbit::ORBIT_WGSL,
        view.nodes(),
        view.words(),
        rays,
        repeats,
        None,
    )
}

fn trace(
    source: &'static str,
    nodes: &[[u32; 8]],
    words: &[u32],
    rays: &[[f32; 8]],
    repeats: u32,
    resident: Option<&SurfaceBuffer>,
) -> io::Result<Run> {
    let groups = rays.len().div_ceil(64);
    let limits = Limits::default();
    if groups == 0 || groups > limits.max_compute_workgroups_per_dimension as usize {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid ray count for one dispatch",
        ));
    }
    if repeats > QUERY_SET_MAX_QUERIES / 2 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "too many passes for one query set",
        ));
    }
    let nodes = if nodes.is_empty() {
        &[[0; 8]][..]
    } else {
        nodes
    };
    let words = if words.is_empty() { &[0][..] } else { words };
    let sizes = [size_of_val(nodes), size_of_val(words), size_of_val(rays)];
    if sizes
        .iter()
        .any(|&n| n as u64 > limits.max_storage_buffer_binding_size)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "ray storage buffer exceeds binding limit",
        ));
    }

    let (adapter, device, queue) = match resident {
        Some(g) => (g.name.clone(), g.device.clone(), g.queue.clone()),
        None => open(repeats != 0)?,
    };
    let pipeline = pipeline(&device, source)?;
    let storage = |label, contents| {
        device.create_buffer_init(&util::BufferInitDescriptor {
            label: Some(label),
            contents,
            usage: BufferUsages::STORAGE,
        })
    };
    let buffer = |label, size, usage| {
        device.create_buffer(&BufferDescriptor {
            label: Some(label),
            size,
            usage,
            mapped_at_creation: false,
        })
    };
    let hits_size = size_of_val(rays) as u64;
    let times_size = u64::from(2 * repeats * QUERY_SIZE);
    let (nodes, words) = if let Some(g) = resident {
        (g.index.clone(), g.buffer.clone())
    } else {
        (
            storage("Nodes", bytemuck::cast_slice(nodes)),
            storage("Words", bytemuck::cast_slice(words)),
        )
    };
    let rays = storage("Rays", bytemuck::cast_slice(rays));
    let hits = buffer(
        "Hits",
        hits_size,
        BufferUsages::STORAGE | BufferUsages::COPY_SRC,
    );
    let bindings = [(0, &nodes), (1, &words), (2, &rays), (3, &hits)];
    let group = device.create_bind_group(&BindGroupDescriptor {
        label: Some("Sparse rays"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &bindings.map(|(binding, buf)| BindGroupEntry {
            binding,
            resource: buf.as_entire_binding(),
        }),
    });
    let read = buffer(
        "Hits and times",
        hits_size + times_size,
        BufferUsages::MAP_READ | BufferUsages::COPY_DST,
    );
    let mut cmd = device.create_command_encoder(&Default::default());
    let mut trace = |timestamp_writes| {
        let mut pass = cmd.begin_compute_pass(&ComputePassDescriptor {
            label: Some("First hit"),
            timestamp_writes,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(groups as u32, 1, 1);
    };
    if repeats == 0 {
        trace(None);
    } else {
        let set = device.create_query_set(&QuerySetDescriptor {
            label: Some("First hit times"),
            ty: QueryType::Timestamp,
            count: 2 * repeats,
        });
        let resolved = buffer(
            "Times",
            times_size,
            BufferUsages::QUERY_RESOLVE | BufferUsages::COPY_SRC,
        );
        for _ in 0..3 {
            trace(None);
        }
        for i in 0..repeats {
            trace(Some(ComputePassTimestampWrites {
                query_set: &set,
                beginning_of_pass_write_index: Some(2 * i),
                end_of_pass_write_index: Some(2 * i + 1),
            }));
        }
        cmd.resolve_query_set(&set, 0..2 * repeats, &resolved, 0);
        cmd.copy_buffer_to_buffer(&resolved, 0, &read, hits_size, times_size);
    }
    cmd.copy_buffer_to_buffer(&hits, 0, &read, 0, hits_size);
    queue.submit([cmd.finish()]);

    let slice = read.slice(..);
    slice.map_async(MapMode::Read, |_| {});
    device
        .poll(PollType::wait_indefinitely())
        .map_err(io::Error::other)?;
    let data = slice.get_mapped_range().map_err(io::Error::other)?;
    let (hits, times) = data.split_at(hits_size as usize);
    let mut samples_ms = Vec::with_capacity(repeats as usize);
    if repeats != 0 {
        let ms_per_tick = f64::from(queue.get_timestamp_period()) * 1e-6;
        for &[begin, end] in bytemuck::cast_slice::<_, [u64; 2]>(times) {
            let ticks = end
                .checked_sub(begin)
                .ok_or_else(|| io::Error::other("GPU timestamps out of order"))?;
            samples_ms.push(ticks as f64 * ms_per_tick);
        }
    }
    Ok(Run {
        adapter,
        samples_ms,
        results: bytemuck::cast_slice(hits).to_vec(),
    })
}

/// One queue orders page-table writes after the preceding picture's reads.
pub struct SurfaceBuffer {
    name: String,
    index: Buffer,
    ids: usize,
    device: Device,
    queue: Queue,
    buffer: Buffer,
}

impl SurfaceBuffer {
    pub fn for_view(view: &oxel_chunks::horizon::Horizon, slots: usize) -> io::Result<Self> {
        let (name, device, queue) = open(true)?;
        let ids = view.tiles().len();
        let data = bytemuck::cast_slice(view.nodes());
        if data.len() as u64 > device.limits().max_storage_buffer_binding_size {
            return Err(io::Error::other(
                "terrain index exceeds storage binding limit",
            ));
        }
        let index = device.create_buffer_init(&util::BufferInitDescriptor {
            label: Some("Terrain index"),
            contents: data,
            usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
        });
        let size = (ids + slots * 256) as u64 * 4;
        if size == 0 || size > device.limits().max_storage_buffer_binding_size {
            return Err(io::Error::other(
                "surface arena exceeds storage binding limit",
            ));
        }
        let buffer = device.create_buffer(&BufferDescriptor {
            label: Some("Resident terrain pages"),
            size,
            usage: BufferUsages::COPY_DST | BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        Ok(Self {
            name,
            ids,
            index,
            device,
            queue,
            buffer,
        })
    }
    /// One diagnostic change of bounds on a frozen view. Leave all page
    /// addresses and samples in place. Streaming needs only upload().
    pub fn tighten(
        &self,
        view: &mut oxel_chunks::horizon::Horizon,
        pages: &oxel_chunks::surface::Pages,
    ) -> (usize, f64) {
        assert_eq!(view.tiles().len(), self.ids);
        assert_eq!(size_of_val(view.nodes()) as u64, self.index.size());
        let result = view.tighten(pages);
        self.queue
            .write_buffer(&self.index, 0, bytemuck::cast_slice(view.nodes()));
        result
    }
    pub fn first_hit(&self, rays: &[[f32; 8]], repeats: u32) -> io::Result<Run> {
        trace(
            oxel_chunks::horizon::HORIZON_WGSL,
            &[],
            &[],
            rays,
            repeats,
            Some(self),
        )
    }
    pub fn upload(&mut self, pages: &mut oxel_chunks::surface::Pages) -> usize {
        assert_eq!(pages.directory_len(), self.ids);
        assert_eq!(size_of_val(pages.words()) as u64, self.buffer.size());
        let changed = pages.flush(|i, data| {
            self.queue
                .write_buffer(&self.buffer, 4 * i as u64, bytemuck::cast_slice(data))
        });
        if changed > 0 {
            self.queue.submit([]);
        }
        changed
    }
    pub fn wait(&self) -> io::Result<()> {
        self.device
            .poll(PollType::wait_indefinitely())
            .map_err(io::Error::other)?;
        Ok(())
    }
}
