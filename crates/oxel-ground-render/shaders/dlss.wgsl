// DLSS uses the opaque surface together with the colour before transparency.
// Only an opaque reflection has matching depth, motion and world normal here.
struct View {
    inverse: mat4x4f,
    jitter: vec2f,
    traced: u32,
    combined: u32,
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

struct Finish { rough: f32, metal: f32, coated: bool }
// See packed_finish. Until the scene for rays is complete, the surfaces are drawn
// without it, and their normals carry a depth instead of the slot.
fn finish(tag: f32, packed: f32) -> Finish {
    let rough = clamp(packed, 0.06, 1.);
    if view.combined == 0u { return Finish(rough, 0., false); }
    let slot = 1u + ((pack2x16float(vec2f(abs(tag), 0.)) - 1024u) >> 11u);
    if tag > 0. && slot == 11u { return Finish(rough, 0., false); }
    let bits = u32(packed * 2048.) & 15u;
    return Finish(rough, f32(bits & 7u) / 7., (bits & 8u) != 0u);
}
// The renderer's GGX integral, a factor for the reflectance at normal incidence and a term.
fn integral(nv: f32, rough: f32) -> vec2f {
    let uv = vec2f(sqrt(nv), saturate((rough - 0.06) / 0.94));
    let cell = vec2i(round(uv * vec2f(textureDimensions(reflectance) - 1u)));
    let lut = textureLoad(reflectance, cell, 0);
    return (lut.rb * 256. + lut.ga) / 257.;
}

@fragment fn guides(@builtin(position) pos: vec4f) -> Guides {
    let p = vec2i(pos.xy);
    let v = textureLoad(movement, p, 0).xy;
    // Unknown motion is 1e30, outside the range of binary16.
    let motion = select(vec2f(0.), v, all(abs(v) <= vec2f(65504.)));
    let g = textureLoad(normals, p, 0);
    let n = g.xyz;
    let z = textureLoad(depth, p, 0);
    if z <= 0. || !(dot(n,n) > 1e-8) {
        return Guides(vec4f(0.5, 0.5, 0.5, 1.), vec4f(0.), vec4f(0.), 65504., motion);
    }
    let normal = normalize(n);
    let base = textureLoad(albedo, p, 0);
    let made = finish(g.w, base.a);
    let uv = (pos.xy - view.jitter) / vec2f(textureDimensions(depth));
    let at = view.inverse * vec4f(uv * vec2f(2.,-2.) + vec2f(-1.,1.), 0., 1.);
    let nv = saturate(dot(normal, -normalize(at.xyz)));
    // From the material alone. The weights of the mirror pass fade with air and distance.
    let w = integral(nv, made.rough);
    var spec = saturate(mix(vec3f(0.04), base.rgb, made.metal) * w.x + w.y);
    var diffuse = base.rgb * (1. - made.metal) * (1. - spec);
    var r = made.rough;
    if made.coated {
        // The coat mirrors first, and what is below it gets the rest.
        r = 0.06;
        let c = integral(nv, r);
        let coat = saturate(0.04 * c.x + c.y);
        spec = mix(spec, vec3f(1.), coat);
        diffuse *= 1. - coat;
    }
    var distance_m = 0.;
    // Inactive tiles have no reflection write and may hold an older frame.
    let m = textureLoad(mirror, p, 0);
    if view.traced != 0u && m.a > 0. && any(m.rgb > vec3f(0.)) {
        distance_m = textureLoad(reflected, p, 0).a;
    }
    return Guides(vec4f(diffuse, 1.), vec4f(spec, 1.), vec4f(normal, r), distance_m, motion);
}
