//! The parallax march (shaders/pom.wgsl) against a hand-built height field:
//! steps along u, read from a buffer instead of a height map, on lavapipe.

use oxel_render::{AdapterChoice, Gpu};

/// The field's heights per mip-0 texel along u (1 at the surface): a pit at
/// the full depth, a plateau at 0.75, the pit again, then the surface.
fn field() -> Vec<f32> {
    (0..64)
        .map(|u| match u {
            0..10 => 0.0,
            10..20 => 0.75,
            20..30 => 0.0,
            30..40 => 1.0,
            _ => 0.0,
        })
        .collect()
}

const SHADER: &str = r"
@group(0) @binding(0) var<storage, read> field: array<f32>;
// x: start u, y: offset in u, z: 0 for the view march, 1 for the shadow
// (then w is its scale), at lod 0, along v = 0.5.
@group(0) @binding(1) var<storage, read> cases: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read_write> results: array<vec4<f32>>;

fn pom_height(uv: vec2<f32>, layer: u32, lod: u32) -> f32 {
    let cell = f32(1u << lod);
    let i = clamp(i32(floor(uv.x / cell) * cell), 0, 63);
    return field[i];
}

@compute @workgroup_size(1)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let c = cases[id.x];
    if c.z == 0.0 {
        results[id.x] = vec4<f32>(pom_march(vec2<f32>(c.x, 0.5), vec2<f32>(c.y, 0.0), 0u, 0u), 0.0);
    } else {
        let s = 1.0 - pom_height(vec2<f32>(c.x, 0.5), 0u, 0u);
        results[id.x] = vec4<f32>(pom_shadow(vec2<f32>(c.x, 0.5), s, vec2<f32>(c.y, 0.0), c.w, 0u, 0u), 0.0, 0.0, 0.0);
    }
}
";

fn run(cases: &[[f32; 4]]) -> Vec<[f32; 4]> {
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap_or_else(|e| panic!("{e}"));
    let device = &gpu.device;
    let source = [SHADER, include_str!("../../src/shaders/pom.wgsl")].concat();
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("pom test"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("pom test"),
        layout: None,
        module: &module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    let storage = |label, bytes: &[u8], usage| {
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: bytes.len() as u64,
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        gpu.queue.write_buffer(&buf, 0, bytes);
        buf
    };
    let field = storage(
        "field",
        bytemuck::cast_slice(&field()),
        wgpu::BufferUsages::STORAGE,
    );
    let input = storage(
        "cases",
        bytemuck::cast_slice(cases),
        wgpu::BufferUsages::STORAGE,
    );
    let size = std::mem::size_of_val(cases) as u64;
    let results = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("results"),
        size,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let read = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("read"),
        size,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("pom test"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: field.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: input.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: results.as_entire_binding(),
            },
        ],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(u32::try_from(cases.len()).expect("a few cases"), 1, 1);
    }
    encoder.copy_buffer_to_buffer(&results, 0, &read, 0, size);
    gpu.queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    read.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll");
    rx.recv().expect("map callback").expect("map");
    let data = read.slice(..).get_mapped_range().expect("mapped");
    bytemuck::cast_slice::<u8, [f32; 4]>(&data).to_vec()
}

#[test]
fn march_finds_the_step_by_hand() {
    // (start u, offset, want hit u, want hit depth s), each worked by hand.
    let cases = [
        // From the pit toward the plateau's wall at u = 10: 5 steps of 0.8
        // texels (k += 0.2). k 0.2 at u 9.3 is above the pit's floor (s 1);
        // k 0.4 at u 10.1 is below the plateau (s 0.25). The refinement
        // k = 0.2 + 0.2 * 0.8 / (0.8 + 0.15) = 0.3684 lands at u 9.974, in
        // the pit, above its floor: not a hit, so the step at u 10.1 stands.
        // (The true ray meets the wall at k 0.375, in texel 10.)
        (8.5, 4.0, 10.1, 0.25),
        // Across the plateau: 9 steps of 8/9 texels. k 2/9 at u 13.78 is
        // above it, k 3/9 at u 14.67 below; the refinement is exact on a
        // flat top: k 0.25, u 12 + 8 * 0.25 = 14.
        (12.0, 8.0, 14.0, 0.25),
        // On the surface itself: the march stops where it starts.
        (35.0, 6.0, 35.0, 0.0),
        // Down the pit at u 29.5, heading -u: its floor is the full depth,
        // so the ray only meets it at k 1, u 25.5, and the refinement
        // between k 0.8 (0.2 above) and k 1 (on it) agrees.
        (29.5, -4.0, 25.5, 1.0),
    ];
    let input: Vec<[f32; 4]> = cases.iter().map(|c| [c.0, c.1, 0.0, 0.0]).collect();
    let out = run(&input);
    for (c, o) in cases.iter().zip(&out) {
        assert!(
            (o[0] - c.2).abs() < 1e-4 && (o[2] - c.3).abs() < 1e-5,
            "from u {} by {}: hit u {} s {}, want u {} s {}",
            c.0,
            c.1,
            o[0],
            o[2],
            c.2,
            c.3
        );
        assert_eq!(o[1], 0.5, "v doesn't move");
    }
}

#[test]
fn self_shadow_marches_toward_the_light() {
    // From the pit's floor at u 8.5 (s 1). Toward +u, 4 texels per unit of
    // depth climbed, 5 steps of 0.2: at climbed 0.4 (u 10.1, k 0.6) the
    // plateau (s 0.25) is 0.35 above the ray. With scale 100 the light is
    // blocked; with scale 1 the worst step is 0.35 / 0.4 = 0.875, so
    // 0.5 - 0.4375 = 0.0625 of it gets through. Toward -u the pit is open.
    let cases = [
        ([8.5, 4.0, 1.0, 100.0], 0.0),
        ([8.5, 4.0, 1.0, 1.0], 0.0625),
        ([8.5, -4.0, 1.0, 100.0], 1.0),
        // On the surface nothing is above.
        ([35.0, 4.0, 1.0, 1.0], 1.0),
    ];
    let input: Vec<[f32; 4]> = cases.iter().map(|c| c.0).collect();
    let out = run(&input);
    for (c, o) in cases.iter().zip(&out) {
        assert!(
            (o[0] - c.1).abs() < 1e-4,
            "{:?}: light {}, want {}",
            c.0,
            o[0],
            c.1
        );
    }
}
