// The solar disc is separate. Integrate the sky that mirrors see on level
// ground and four walls. The first five vectors go to Frame, level and
// the last four to oxel-path (Sources).
struct SkyLight {
    level: vec4f,
    sides: array<vec4f, 4>,
    scale: vec4f,
    along: vec4f,
    rise: vec4f,
    across: vec4f,
}
@group(1) @binding(0) var sky_image: texture_2d<f32>;
@group(1) @binding(1) var<storage, read_write> received: SkyLight;
var<workgroup> flux: array<array<vec4f, 64>, 5>;

fn changed_sky(a: vec3f, b: vec3f) -> bool {
    return any(abs(a - b) > 0.1 * max(a, b));
}

@compute @workgroup_size(8, 8)
fn sky_light(@builtin(local_invocation_id) tile: vec3u,
             @builtin(local_invocation_index) i: u32) {
    // The 48 × 48 level includes even small, bright rims. Undo the drift
    // exactly as in mirror_sky_fs. Each octahedron face is an affine plane,
    // so dΩ is a constant times |way|^-3. The fourth power includes the
    // cosine on the receiver. The constant cancels in the mean.
    const LEVEL = 5;
    let size = textureDimensions(sky_image, LEVEL);
    let at = frame.mirror_origin;
    let drift = at.xyz / max(at.w + at.y, 100.);
    var sum: array<vec4f, 5>;
    for (var y = tile.y; y < size.y; y += 8u) {
        for (var x = tile.x; x < size.x; x += 8u) {
            let pixel = vec2u(x, y);
            let q = 2. * (vec2f(pixel) + 0.5) / vec2f(size) - 1.;
            let up = 1. - max(abs(q.x), abs(q.y));
            let way = vec3f(0.5 * (q.x + q.y), up, 0.5 * (q.x - q.y)) - drift * up;
            let d2 = dot(way, way);
            let light = vec4f(textureLoad(sky_image, pixel, LEVEL).rgb, 1.) / (d2 * d2);
            sum[0] += light * way.y;
            sum[1] += light * max(way.x, 0.);
            sum[2] += light * max(-way.x, 0.);
            sum[3] += light * max(way.z, 0.);
            sum[4] += light * max(-way.z, 0.);
        }
    }
    for (var k = 0u; k < 5u; k++) { flux[k][i] = sum[k]; }
    for (var stride = 32u; stride > 0u; stride >>= 1u) {
        workgroupBarrier();
        if i < stride {
            for (var k = 0u; k < 5u; k++) { flux[k][i] += flux[k][i + stride]; }
        }
    }
    if i != 0u { return; }

    let sky = flux[0][0].rgb * (3.14159265 / flux[0][0].a);
    var valid = all(sky >= vec3f(0.)) && all(sky < vec3f(65504.));
    var sides: array<vec4f, 4>;
    for (var k = 0u; k < 4u; k++) {
        let wall = flux[k + 1u][0];
        let side = wall.rgb * (1.57079633 / wall.a);
        valid = valid && all(side >= vec3f(0.)) && all(side < vec3f(65504.));
        sides[k] = vec4f(side, 0.);
    }
    if !valid {
        received = SkyLight();
        received.level = frame.ambient;
        received.across.w = 2.;
        return;
    }
    // Above the layer the camera and ground no longer share a sky.
    let weight = frame.table_sky.w;
    let level = mix(frame.table_sky.rgb, sky, weight);
    // As in irradiance::dipole, invert the difference and sum of opposing
    // wall irradiances. Resolve both horizontal components so a bright
    // cloud need not coincide with the sun. Limit contrast to keep the
    // entire lobe nonnegative without changing the level irradiance.
    let h = frame.sun.xz;
    let h2 = dot(h, h);
    let axis = select(vec2f(1., 0.), h * inverseSqrt(max(h2, 1e-12)), h2 > 1e-8);
    let inverse = 1. / max(sky, vec3f(1e-6));
    let x = 1.5 * (sides[0].rgb - sides[1].rgb) * inverse;
    let z = 1.5 * (sides[2].rgb - sides[3].rgb) * inverse;
    let both = 0.5 * (sides[0].rgb + sides[1].rgb + sides[2].rgb + sides[3].rgb);
    let rise = (both - sky) * inverse / (2. * (2. / (3. * 3.14159265) - 1. / 3.));
    let bound = sqrt(x*x + z*z) + max(rise * (2./3.), -rise / 3.);
    let gain = 0.95 / max(vec3f(0.95), bound);

    // Blend radiances before factoring the dipole. This approaches the
    // analytic distribution continuously as the eye rises above the layer.
    let base = select(vec3f(1.), frame.dipole[0].rgb, any(frame.dipole[0].rgb > vec3f(0.)));
    let analytic = frame.table_sky.rgb * (1. - weight) * base;
    let measured = sky * weight;
    let total = max(analytic + measured, vec3f(1e-9));
    let scale = total / max(level, vec3f(1e-9));
    let mix_x = gain * (x * axis.x + z * axis.y);
    let mix_z = gain * (z * axis.x - x * axis.y);
    let along = (analytic * frame.dipole[1].rgb + measured * mix_x) / total;
    let vertical = (analytic * frame.dipole[2].rgb + measured * gain * rise) / total;
    let across = measured * mix_z / total;

    // A time skip can change the distribution at fixed total energy.
    // Compare the effective sky, including the observer's altitude blend.
    let changed = changed_sky(received.level.rgb, level)
        || changed_sky(received.scale.rgb, scale)
        || any(abs(received.along.rgb - along) > vec3f(0.1))
        || any(abs(received.rise.rgb - vertical) > vec3f(0.1))
        || any(abs(received.across.rgb - across) > vec3f(0.1));
    // Opposite walls can trade light with the other pair at fixed dipole.
    var changed_walls = changed;
    let old_weight = received.sides[0].w;
    for (var k = 0u; k < 4u; k++) {
        let old = old_weight * received.sides[k].rgb;
        changed_walls = changed_walls || changed_sky(old, weight * sides[k].rgb);
    }
    received.level = vec4f(level, frame.ambient.w);
    sides[0].w = weight;
    sides[1].w = select(0., 1., changed_walls);
    received.sides = sides;
    received.scale = vec4f(scale, weight);
    received.along = vec4f(along, 0.);
    received.rise = vec4f(vertical, 0.);
    received.across = vec4f(across, select(1., 2., changed));
}
