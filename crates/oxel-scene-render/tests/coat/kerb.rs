//! Execute the same shader as the pickup tread and its coat. A valid track map
//! extends under the wheel stop, even though the concrete is bearing the load.
use oxel_scene_render::coat::RUBBER;
use oxel_ground_render::{Gpu, texture};
use wgpu::{TextureFormat, TextureUsages};

#[test]
fn the_track_below_a_kerb_cannot_pull_the_tread_through_it() {
    let gpu = Gpu::new(&wgpu::Instance::default(), None).expect("a graphics driver");
    let device = &gpu.device;
    let track = texture(
        device,
        "level road",
        [4; 2],
        TextureFormat::Rgba8Unorm,
        TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
    );
    gpu.queue.write_texture(
        track.as_image_copy(),
        bytemuck::cast_slice(&[[0u8, 255, 0, 0]; 16]),
        wgpu::TexelCopyBufferLayout {
            bytes_per_row: Some(16),
            ..Default::default()
        },
        track.size(),
    );
    let result = texture(
        device,
        "contact residuals",
        [2, 1],
        TextureFormat::Rgba32Float,
        TextureUsages::STORAGE_BINDING | TextureUsages::COPY_SRC,
    );
    let module = Gpu::shader(
        device,
        "contact with a raised plane",
        &[
            r#"
struct Frame { track: vec4f }
const frame = Frame(vec4f(0.,0.,1.,4.));
@group(0) @binding(0) var track_map:texture_2d<f32>;
@group(0) @binding(1) var result:texture_storage_2d<rgba32float,write>;
fn rotate_frame(v:vec3f, q:vec4f)->vec3f { return v; }
"#,
            oxel_ground_render::WheelPress::SHADER,
            RUBBER,
            r#"
// A 440 mm radius tyre compressed 19 mm on a 95 mm stop. Measure
// the tread on its crown, its leading edge and the tread on the road.
fn gap(n:vec3f,y:f32)->f32 {
    let p=-n*0.44;
    let a=Rubber(vec4f(0.,0.,0.,1.),vec4f(0.,y,0.,1.),vec4f(n,0.421),vec4f(0.),vec2f(0.019,0.));
    return dot(n,rubber_point(a,p,p))+a.contact.w;
}
@compute @workgroup_size(1)
fn test() {
    let up=vec3f(0.,1.,0.);
    let p=-up*0.26;
    let a=Rubber(vec4f(0.,0.,0.,1.),vec4f(0.,0.22,0.,1.),vec4f(up,0.22),vec4f(0.),vec2f(0.22,0.));
    textureStore(result,vec2i(0),vec4f(gap(up,0.516),gap(vec3f(0.,0.8,-0.6),0.432),gap(up,0.421),length(rubber_point(a,p,p)-p)));
    // A vertex that bears on both the road and the leading edge, 20 mm
    // behind each plane. Reversing their loads must preserve the corner.
    let q=vec3f(0.,-0.417,0.14);
    let road=vec4f(up,0.397);
    let edge=vec4f(0.,0.8,-0.6,0.3976);
    let b=Rubber(a.orientation,vec4f(0.,0.397,0.,1.),road,edge,vec2f(0.043,0.0424));
    let c=Rubber(a.orientation,b.offset,edge,road,b.pressed.yx);
    let end=rubber_point(b,q,q);
    let other=rubber_point(c,q,q);
    textureStore(result,vec2i(1,0),vec4f(dot(end,road.xyz)+road.w,dot(end,edge.xyz)+edge.w,
        distance(end,other),length(end-q)-length(vec2f(0.020,0.020/3.))));
}
"#,
        ],
    );
    let pipeline = Gpu::compute_pipeline(
        device,
        &wgpu::ComputePipelineDescriptor {
            label: None,
            layout: None,
            module: &module,
            entry_point: Some("test"),
            compilation_options: Default::default(),
            cache: None,
        },
    );
    let views = [&track, &result].map(|t| t.create_view(&Default::default()));
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[0, 1].map(|i| wgpu::BindGroupEntry {
            binding: i as u32,
            resource: wgpu::BindingResource::TextureView(&views[i]),
        }),
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(1, 1, 1);
    }
    gpu.queue.submit([encoder.finish()]);
    let bytes = gpu
        .read_pixels(&result)
        .expect("readback contact residuals");
    let errors: [f32; 8] = bytemuck::pod_read_unaligned(&bytes);
    assert!(
        errors.iter().all(|e| e.abs() < 0.0001),
        "crown, edge, road, rim and two-plane corner (m): {errors:?}"
    );
}
