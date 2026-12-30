// Debug views for the G-buffer targets: motion, normal, base colour, roughness and depth.
@group(0) @binding(0) var dbg_motion: texture_2d<f32>;
@group(0) @binding(1) var dbg_normal: texture_2d<f32>;
@group(0) @binding(2) var dbg_albedo: texture_2d<f32>;
@group(0) @binding(3) var dbg_depth: texture_depth_2d;
@group(0) @binding(4) var<uniform> dbg_params: vec4f; // view mode, near plane, 0, 0

@vertex fn debug_vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let uv = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4f(uv * vec2f(2., -2.) + vec2f(-1., 1.), 0., 1.);
}

fn debug_colour(at: vec2i) -> vec3f {
    let mode = i32(dbg_params.x + 0.5);
    if mode == 3 {
        let m = textureLoad(dbg_motion, at, 0).xy;
        if abs(m.x) > 1e20 || abs(m.y) > 1e20 {
            return vec3f(0.85, 0.05, 0.55);
        }
        let speed = length(m);
        if speed < 1e-4 { return vec3f(0.08); }
        let angle = atan2(m.y, m.x);
        let hue = vec3f(
            0.5 + 0.5 * cos(angle),
            0.5 + 0.5 * cos(angle - 2.0943951),
            0.5 + 0.5 * cos(angle + 2.0943951),
        );
        let strength = saturate(log2(1. + speed) / 5.);
        return mix(vec3f(0.08), hue, strength);
    }
    let n = textureLoad(dbg_normal, at, 0);
    // A surface can have no previous depth after a cut. Sky has no normal.
    let surface = dot(n.xyz,n.xyz) > 0.5;
    if mode == 4 {
        return select(vec3f(0.), n.xyz * 0.5 + 0.5, surface);
    }
    let alb = textureLoad(dbg_albedo, at, 0);
    if mode == 5 {
        return select(vec3f(0.), saturate(alb.rgb), surface);
    }
    if mode == 6 {
        return select(vec3f(0.), vec3f(saturate(alb.a)), surface);
    }
    let z = textureLoad(dbg_depth, at, 0);
    if z <= 0. { return vec3f(0.); }
    let metres = dbg_params.y / z;
    return vec3f(1. - saturate(log2(max(metres, 0.05) / 0.05) / 14.));
}

@fragment fn debug_linear_fs(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    return vec4f(debug_colour(vec2i(pos.xy)), 1.);
}

@fragment fn debug_gamma_fs(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let c = saturate(debug_colour(vec2i(pos.xy)));
    let srgb = select(1.055 * pow(c, vec3f(1. / 2.4)) - 0.055, 12.92 * c, c <= vec3f(0.0031308));
    return vec4f(srgb, 1.);
}
