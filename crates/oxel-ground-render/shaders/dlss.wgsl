// DLSS uses the opaque surface together with the colour before transparency.
// Only an opaque reflection has matching depth, motion and world normal here.
struct View {
    inverse: mat4x4f,
    jitter: vec2f,
    traced: u32,
}
@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var depth: texture_depth_2d;
@group(0) @binding(2) var normals: texture_2d<f32>;
@group(0) @binding(3) var albedo: texture_2d<f32>;
@group(0) @binding(4) var movement: texture_2d<f32>;
@group(0) @binding(5) var mirror: texture_2d<f32>;
@group(0) @binding(6) var reflected: texture_2d<f32>;
@group(0) @binding(7) var reflectance: texture_2d<f32>;

@vertex fn full(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(vec2f(f32((i << 1u) & 2u), f32(i & 2u)) * 2. - 1., 0., 1.);
}

struct Guides {
    @location(0) diffuse: vec4f,
    @location(1) specular: vec4f,
    @location(2) normal_roughness: vec4f,
    @location(3) distance_m: f32,
    @location(4) motion: vec2f,
}

@fragment fn guides(@builtin(position) pos: vec4f) -> Guides {
    let p = vec2i(pos.xy);
    let v = textureLoad(movement, p, 0).xy;
    // Unknown motion is 1e30, outside the range of binary16.
    let motion = select(vec2f(0.), v, all(abs(v) <= vec2f(65504.)));
    let n = textureLoad(normals, p, 0).xyz;
    let z = textureLoad(depth, p, 0);
    if z <= 0. || !(dot(n,n) > 1e-8) {
        return Guides(vec4f(0.5, 0.5, 0.5, 1.), vec4f(0.), vec4f(0.), 65504., motion);
    }
    let normal = normalize(n);
    let base = textureLoad(albedo, p, 0);
    let m = textureLoad(mirror, p, 0);
    let r = select(saturate(base.a), 0.06, m.a == 1.);
    // Reuse the renderer's GGX integral at the actual view angle. The mirror
    // pass also knows the coloured lobe of glossy metal and the outer coat.
    let uv = (pos.xy - view.jitter) / vec2f(textureDimensions(depth));
    let at = view.inverse * vec4f(uv * vec2f(2.,-2.) + vec2f(-1.,1.), 0., 1.);
    let nv = saturate(dot(normal, -normalize(at.xyz)));
    let uv_lut = vec2f(sqrt(nv), saturate((r - 0.06) / 0.94));
    let cell = vec2i(round(uv_lut * vec2f(textureDimensions(reflectance) - 1u)));
    let lut = textureLoad(reflectance, cell, 0);
    let w = (lut.rb * 256. + lut.ga) / 257.;
    let spec = max(vec3f(0.04 * w.x + w.y), m.rgb);
    var distance_m = 0.;
    // Inactive tiles have no reflection write and may hold an older frame.
    if view.traced != 0u && m.a > 0. && any(m.rgb > vec3f(0.)) {
        distance_m = textureLoad(reflected, p, 0).a;
    }
    return Guides(vec4f(base.rgb * (1. - spec), 1.), vec4f(spec, 1.),
                  vec4f(normal, r), distance_m, motion);
}
