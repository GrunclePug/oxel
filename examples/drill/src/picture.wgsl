// Runs once per box, finest first. A pixel keeps the distance it has come so
// far until its ray meets something.
struct View {
    eye: vec3f, pitch: f32,
    forward: vec3f, level: u32,
    right: vec3f, marks: u32,
    down: vec3f, depth: f32,
    low: vec3f, cone: f32,
    base: vec3i, first: u32,
    size: vec2u, pad: vec2u,
}
@group(0) @binding(4) var<uniform> view: View;
@group(0) @binding(5) var<storage, read_write> image: array<vec4f>;

const SUN = vec3f(0.42, 0.28, 0.86);
const WIDTH = 576.;

fn paint(material: u32) -> vec3f {
    var paints = array<vec3f, 10>(
        vec3f(0.), vec3f(0.13, 0.24, 0.05), vec3f(0.24, 0.13, 0.065),
        vec3f(0.42, 0.27, 0.15), vec3f(0.33, 0.32, 0.29), vec3f(0.12, 0.13, 0.16),
        vec3f(0.34, 0.20, 0.17), vec3f(0.80, 0.50, 0.08), vec3f(0.10, 0.42, 0.36),
        vec3f(0.36, 0.22, 0.72));
    return paints[min(material, 9u)];
}

fn hash(p: vec3i) -> f32 {
    var h = bitcast<vec3u>(p) * vec3u(1597334673u, 3812015801u, 2798796415u);
    var x = h.x ^ h.y ^ h.z;
    x = (x ^ (x >> 15u)) * 2246822519u;
    return f32((x ^ (x >> 13u)) >> 8u) / 16777216.;
}

// How much of a pixel lies on a line of this width around whole numbers.
fn line(p: vec2f, width: f32, blur: f32) -> f32 {
    let near = min(fract(p), 1. - fract(p));
    let on = 1. - smoothstep(vec2f(width), vec2f(width + blur), near);
    return max(on.x, on.y);
}

fn leave(start: vec3f, dir: vec3f) -> f32 {
    let bound = select(view.low, view.low + WIDTH, dir > vec3f(0.));
    let t = select((bound - start) / dir, vec3f(1e30), abs(dir) < vec3f(1e-12));
    return min(t.x, min(t.y, t.z));
}

@compute @workgroup_size(8, 8)
fn trace(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= view.size) { return; }
    let i = id.x + id.y * view.size.x;
    var past = 0.;
    if view.first == 0u { past = image[i].w; }
    if past < 0. { return; }
    let uv = (vec2f(id.xy) + 0.5) / vec2f(view.size) * 2. - 1.;
    let dir = normalize(view.forward + uv.x * view.right + uv.y * view.down);
    // Cells from here on. Distances along the ray stay in metres outside.
    let out = leave(view.eye, dir) * view.pitch;
    if out <= past { image[i] = vec4f(vec3f(0.), past); return; }
    let start = view.eye + dir * (past / view.pitch);
    let r = walk(Ray(start, 0., dir, (out - past) / view.pitch));
    if r.hit.x == 0u { image[i] = vec4f(vec3f(0.), out); return; }

    let at = start + dir * r.distance;
    let far = past + r.distance * view.pitch;
    var normals = array<vec3f, 7>(vec3f(1.,0.,0.), vec3f(0.,1.,0.), vec3f(-1.,0.,0.),
        vec3f(0.,-1.,0.), vec3f(0.,0.,1.), vec3f(0.,0.,-1.), -dir);
    let normal = normals[min(r.hit.w, 6u)];
    let cell = vec3i(floor(at - normal * 0.5));
    let world = cell + view.base;
    // Size of a pixel on the surface, in cells.
    let blur = far * view.cone / view.pitch / max(0.08, abs(dot(dir, normal)));
    let calm = clamp(1. - blur, 0., 1.);

    var colour = paint(r.hit.z) * (1. + calm * 0.45 * (hash(world) - 0.5));
    let face = select(select(at.xy, at.xz, abs(normal.y) > 0.5), at.yz, abs(normal.x) > 0.5);
    if view.level < 3u && r.hit.w < 6u {
        colour *= 1. - 0.35 * calm * line(face, 0.02, max(blur, 0.02));
    }

    let deep = (view.depth - dot(dir, vec3f(0., 0., 1.)) * far);
    let sky = exp(-max(deep, 0.) / 5.);
    var sun = max(dot(normal, SUN), 0.);
    if sun > 0. && view.level < 4u && deep > -0.1 {
        let up = at + normal * 0.02;
        if walk(Ray(up, 0., SUN, leave(up, SUN))).hit.x != 0u { sun = 0.; }
    }
    let day = vec3f(1.55, 1.42, 1.2) * sun
        + vec3f(0.42, 0.52, 0.68) * sky * (0.7 + 0.3 * normal.z);
    let lamp = vec3f(1.5, 1.3, 1.05) * (0.25 + 0.75 * max(dot(normal, -dir), 0.))
        * smoothstep(-2., 6., deep) / (1. + far * far / 60.);
    var light = colour * (day + lamp + vec3f(0.012, 0.014, 0.018));
    if r.hit.z == 9u { light += colour * 0.5; }

    if (view.marks & 1u) != 0u {
        var hues = array<vec3f, 6>(vec3f(1.,0.75,0.2), vec3f(0.2,0.9,1.), vec3f(1.,0.3,0.7),
            vec3f(0.4,1.,0.35), vec3f(0.6,0.5,1.), vec3f(1.,0.45,0.25));
        let on = line(face / 16., 0.006, max(blur / 16., 0.004)) * clamp(1.5 - blur / 8., 0., 1.);
        light = mix(light, hues[view.level % 6u], 0.85 * on);
    }
    image[i] = vec4f(light, -max(far, 1e-4));
}
