// Runs once per box, finest first. A pixel keeps the distance it has come so
// far until its ray meets something.
// One box: what lies between the reach of the finer ones and its own.
struct View {
    eye: vec3f, pitch: f32,
    forward: vec3f, level: u32,
    right: vec3f, marks: u32,
    down: vec3f, depth: f32,
    low: vec3f, cone: f32,
    base: vec3i, first: u32,
    size: vec2u, jitter: vec2f,
    reach: f32, spare: vec3f,
}
@group(0) @binding(4) var<uniform> view: View;
@group(0) @binding(5) var<storage, read_write> image: array<vec4f>;

const SUN = vec3f(0.42, 0.28, 0.86);
const WIDTH = 2112.;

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

// Brightness that differs from cell to cell, in every size of cell. The sizes
// under a pixel fade one after another, so there is always a next one to see
// and no distance at which the pattern ends. `blur` is in smallest cells.
fn grain(at: vec3f, blur: f32) -> f32 {
    let x = log2(max(blur, 1e-3));
    let first = max(ceil(x), 0.);
    var sum = 0.;
    for (var o = first; o < first + 6.; o += 1.) {
        let up = i32(o) - i32(view.level);
        // The low bits agree in every box.
        var home = (vec3i(floor(at)) + view.base) >> vec3u(u32(max(up, 0)));
        if up < 0 {
            home = vec3i(floor(at * exp2(-f32(up)))) + (view.base << vec3u(u32(-up)));
        }
        let seen = (1. - smoothstep(0.25, 1., blur / exp2(o))) * clamp(x + 6. - o, 0., 1.);
        let shown = select(seen, 1. - smoothstep(0.25, 1., blur / exp2(o)), x < 0.);
        sum += 0.32 * pow(0.72, o) * shown * (hash((home & vec3i(0xffff)) + i32(o) * 70001) - 0.5);
    }
    return sum;
}

// Between 0 and 1, evenly spread over neighbours and over pictures.
fn scatter(p: vec2u) -> f32 {
    let q = vec2f(p) + 5.588238 * view.spare.x;
    return fract(52.9829189 * fract(dot(q, vec2f(0.06711056, 0.00583715))));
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
    let uv = (vec2f(id.xy) + 0.5 + view.jitter) / vec2f(view.size) * 2. - 1.;
    let dir = normalize(view.forward + uv.x * view.right + uv.y * view.down);
    // Neighbouring pixels change boxes at different distances, and settle into
    // a gradual blend of both. Cells from here on. Distances along the ray stay in metres outside.
    let out = min(leave(view.eye, dir) * view.pitch,
        view.reach * mix(0.55, 1., scatter(id.xy)));
    if out <= past { image[i] = vec4f(vec3f(0.), past); return; }
    let start = view.eye + dir * (past / view.pitch);
    let r = walk(Ray(start, 0., dir, (out - past) / view.pitch));
    if r.hit.x == 0u { image[i] = vec4f(vec3f(0.), out); return; }

    let at = start + dir * r.distance;
    let far = past + r.distance * view.pitch;
    var normals = array<vec3f, 6>(vec3f(1.,0.,0.), vec3f(0.,1.,0.), vec3f(-1.,0.,0.),
        vec3f(0.,-1.,0.), vec3f(0.,0.,1.), vec3f(0.,0.,-1.));
    // A coarser cell can begin around the start of its stretch of the ray.
    var side = r.hit.w;
    if side > 5u {
        let a = abs(dir);
        side = select(select(2u, 0u, dir.x < 0.), select(3u, 1u, dir.y < 0.), a.y > a.x);
        if a.z > max(a.x, a.y) { side = select(5u, 4u, dir.z < 0.); }
    }
    let normal = normals[side];
    // Size of a pixel on the surface, in cells.
    let blur = far * view.cone / view.pitch / max(0.08, abs(dot(dir, normal)));
    let edge = exp2(f32(view.level));
    var colour = paint(r.hit.z) * (1. + grain(at - normal * (0.5 / edge), blur * edge));
    let face = select(select(at.xy, at.xz, abs(normal.y) > 0.5), at.yz, abs(normal.x) > 0.5);
    // Lines thinner than a pixel leave the shade that they have on average.
    let seam = mix(line(face * edge, 0.02, max(blur * edge, 0.02)), 0.078, smoothstep(0.25, 1., blur * edge));
    colour *= 1. - 0.35 * seam;

    let deep = (view.depth - dot(dir, vec3f(0., 0., 1.)) * far);
    let sky = exp(-max(deep, 0.) / 5.);
    var sun = max(dot(normal, SUN), 0.);
    if sun > 0. && view.level < 6u && deep > -0.1 {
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
