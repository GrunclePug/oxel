//! The closed form for light in haze against light traced turn by turn.
use super::*;
use glam::Vec3Swizzles;

/// Extinction from `p` to infinity along `d` through a round Gaussian trail
/// along x, of unit deviation and extinction in its middle.
fn column(p: Vec3, d: Vec3) -> f32 {
    let steep = d.yz().length();
    let along = p.yz().dot(d.yz()) / steep;
    let off = p.yz().length_squared() - along * along;
    // Abramowitz and Stegun 7.1.27.
    let x = along.abs() * std::f32::consts::FRAC_1_SQRT_2;
    let series = 1. + x * (0.278393 + x * (0.230389 + x * (0.000972 + x * 0.078108)));
    let rest = series.powi(-4);
    let left = if along < 0. { 2. - rest } else { rest };
    (-0.5 * off).exp() * (0.5 * PI).sqrt() * left / steep
}
fn way(elevation: f32, azimuth: f32) -> Vec3 {
    let [(s, c), (t, k)] = [elevation, azimuth].map(|x| x.to_radians().sin_cos());
    Vec3::new(c * k, s, c * t)
}
/// Asymmetry of the light a speck turns, the part it turns evenly, and what
/// it sends on.
struct Speck(f32, f32, f32);

/// Light in the eyes from a trail under a sun of unit irradiance: paths
/// that meet specks at random and look at every eye from each.
fn traced(Speck(g, even, left): Speck, peak: f32, sun: Vec3, eyes: &[Vec3]) -> Vec<f32> {
    const PATHS: usize = 20_000;
    const WIDE: f32 = 8.;
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut dice = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 40) as f32 / (1_u32 << 24) as f32
    };
    let lobe = |mu: f32| (1. - g * g) / (4. * PI * (1. + g * g - 2. * g * mu).powf(1.5));
    let steep = sun.yz().length();
    let side = Vec3::new(0., -sun.z, sun.y) / steep;
    let mut out = vec![0.; eyes.len()];
    for _ in 0..PATHS {
        let mut p = side * (WIDE * (dice() - 0.5)) + sun * (8. / steep);
        let mut d = -sun;
        let mut weight = left;
        while weight > 1e-3 {
            p -= d * ((1. - dice()).ln() / peak);
            let off = p.yz().length_squared();
            if off > 90. && p.yz().dot(d.yz()) > 0. {
                break;
            }
            if dice() >= (-0.5 * off).exp() {
                continue;
            }
            for (sum, eye) in out.iter_mut().zip(eyes) {
                let turned = even / (4. * PI) + (1. - even) * lobe(d.dot(*eye));
                *sum += weight * turned * (-peak * column(p, *eye)).exp();
            }
            let mu = if dice() < even {
                2. * dice() - 1.
            } else {
                let s = (1. - g * g) / (1. - g + 2. * g * dice());
                (1. + g * g - s * s) / (2. * g)
            };
            let (a, b) = d.any_orthonormal_pair();
            let (s, c) = (2. * PI * dice()).sin_cos();
            d = (d * mu + (a * c + b * s) * (1. - mu * mu).max(0.).sqrt()).normalize();
            weight *= left;
        }
    }
    let share = WIDE * steep / PATHS as f32;
    out.iter()
        .zip(eyes)
        .map(|(sum, eye)| sum * share / eye.yz().length())
        .collect()
}

#[test]
fn light_in_a_trail_follows_traced_light() {
    // The shader's own closed form, summed over the same trails.
    let gpu = Gpu::new(&Instance::default(), None)
        .expect("a graphics driver, which may be Mesa's lavapipe");
    let eyes = [
        (5., 90.),
        (5., -90.),
        (15., 60.),
        (15., -60.),
        (40., 150.),
        (40., -20.),
        (70., 90.),
    ]
    .map(|(e, a)| way(e, a));
    // Across the trail and along it. Low sun along it was far too bright.
    let suns = [5., 27., 60.].map(|e| [90., 25.].map(|a| way(e, a)));
    let snow = || (Speck(0.55, 0., 1.), 2);
    let dust = |left| (Speck(0.62, 0.4, left), 0);
    let mist = || (Speck(0.72, 0., 1.), 1);
    let mut cases = vec![];
    for sun in suns.into_iter().flatten().chain([way(5., 10.)]) {
        for through in [0.3, 1., 4.] {
            for kind in [snow(), dust(0.95), dust(0.7), mist()] {
                cases.push((kind, through, sun));
            }
        }
    }
    const STEPS: usize = 96;
    const RAYS: usize = 32;
    // Three numbers and the kind per place on a ray.
    let size = [(STEPS * RAYS) as u32, (eyes.len() * cases.len()) as u32];
    let mut spots = Vec::with_capacity((size[0] * size[1]) as usize);
    let mut weights = Vec::with_capacity(spots.capacity());
    let step = 14. / STEPS as f32;
    let gap = 7. / RAYS as f32;
    for ((_, kind), through, sun) in &cases {
        let peak = through / (2. * PI).sqrt();
        for eye in &eyes {
            let steep = eye.yz().length();
            let side = Vec3::new(0., -eye.z, eye.y) / steep;
            for ray in 0..RAYS {
                for k in 0..STEPS {
                    let t = (k as f32 + 0.5) * step - 7.;
                    let p = side * ((ray as f32 + 0.5) * gap - 3.5)
                        + Vec3::new(0., eye.y, eye.z) / steep * t;
                    let x = peak * column(p, *sun);
                    let all = x + peak * column(p, -*sun);
                    let here = peak * (-0.5 * p.yz().length_squared()).exp();
                    let out = sun.yz().length();
                    spots.push([[-sun.dot(*eye), x, all, out], [*kind as f32; 4]]);
                    weights.push(here * (-peak * column(p, *eye)).exp() * step * gap / steep);
                }
            }
        }
    }
    let turns = turns(&gpu, size, &spots);
    let row = STEPS * RAYS;
    let (mut worst, mut darkest) = ([[1_f32; 2]; 3], 1_f32);
    for (n, ((speck, kind), through, sun)) in cases.into_iter().enumerate() {
        let left = speck.2;
        let peak = through / (2. * PI).sqrt();
        for (e, light) in traced(speck, peak, sun, &eyes).into_iter().enumerate() {
            let from = (n * eyes.len() + e) * row;
            let sum = |f: &dyn Fn([f32; 4]) -> f32| -> f32 {
                (from..from + row).map(|i| weights[i] * f(turns[i])).sum()
            };
            let form = sum(&|[once, more, again, _]| {
                left * once + left * left / (1. - again * left) * more
            });
            let [low, high] = &mut worst[kind];
            *low = low.min(form / light);
            *high = high.max(form / light);
            darkest = darkest.min(sum(&|[once, ..]| left * once) / light);
        }
    }
    let [dust, mist, snow] = worst;
    for [low, high] in [dust, snow] {
        assert!(low > 0.7 && high < 1.35, "dust {dust:?} snow {snow:?}");
    }
    assert!(mist[0] > 0.63 && mist[1] < 1.55, "{mist:?}");
    assert!(darkest < 0.15, "{darkest} from a single turn");
}

/// What `haze_turns` gives for each place.
fn turns(gpu: &Gpu, size: [u32; 2], spots: &[[[f32; 4]; 2]]) -> Vec<[f32; 4]> {
    let usage = TextureUsages::RENDER_ATTACHMENT
        | TextureUsages::COPY_SRC
        | TextureUsages::COPY_DST
        | TextureUsages::TEXTURE_BINDING;
    let [from, to] = [("Places", 2), ("Turns", 1)].map(|(name, each)| {
        let size = [each * size[0], size[1]];
        texture(&gpu.device, name, size, TextureFormat::Rgba32Float, usage)
    });
    gpu.queue.write_texture(
        from.as_image_copy(),
        bytemuck::cast_slice(spots),
        TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(32 * size[0]),
            rows_per_image: None,
        },
        from.size(),
    );
    let source = concat!(
        include_str!("../../shaders/haze_light.wgsl"),
        "@group(0) @binding(0) var places:texture_2d<f32>;
        @vertex fn vs(@builtin(vertex_index) i:u32)->@builtin(position) vec4f {
            return vec4f(f32(i&1u)*4.-1.,f32(i&2u)*2.-1.,0.,1.);
        }
        @fragment fn fs(@builtin(position) at:vec4f)->@location(0) vec4f {
            let i=vec2u(at.xy)*vec2u(2u,1u);
            let q=textureLoad(places,i,0);
            let kinds=vec3f(vec3u(0u,1u,2u)==vec3u(textureLoad(places,i+vec2u(1u,0u),0).xyz));
            return vec4f(haze_turns(kinds,q.x,q.yzw),0.);
        }"
    );
    let module = gpu.device.create_shader_module(ShaderModuleDescriptor {
        label: Some("Turns"),
        source: ShaderSource::Wgsl(source.into()),
    });
    let pipeline = gpu
        .device
        .create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("Turns"),
            layout: None,
            vertex: VertexState {
                module: &module,
                entry_point: None,
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(FragmentState {
                module: &module,
                entry_point: None,
                compilation_options: Default::default(),
                targets: &[Some(TextureFormat::Rgba32Float.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
    let group = gpu.device.create_bind_group(&BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[BindGroupEntry {
            binding: 0,
            resource: BindingResource::TextureView(&from.create_view(&Default::default())),
        }],
    });
    let mut commands = gpu.device.create_command_encoder(&Default::default());
    let view = to.create_view(&Default::default());
    let mut pass = commands.begin_render_pass(&RenderPassDescriptor {
        color_attachments: &[Some(RenderPassColorAttachment {
            view: &view,
            depth_slice: None,
            resolve_target: None,
            ops: Default::default(),
        })],
        ..Default::default()
    });
    pass.set_pipeline(&pipeline);
    pass.set_bind_group(0, &group, &[]);
    pass.draw(0..3, 0..1);
    drop(pass);
    gpu.queue.submit([commands.finish()]);
    bytemuck::pod_collect_to_vec(&gpu.read_pixels(&to).unwrap())
}
