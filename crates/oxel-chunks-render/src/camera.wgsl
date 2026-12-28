// The explicit-ray entry point owns bindings 2 and 3. Only the resources
// reached from this entry point are bound for a camera dispatch.
struct Camera {
    eye: vec3f, cone: f32,
    forward: vec3f, far: f32,
    right: vec4f, down: vec4f,
}
@group(0) @binding(4) var<uniform> camera: Camera;
@group(0) @binding(5) var image: texture_storage_2d<rgba32uint, write>;

@compute @workgroup_size(8,8)
fn render(@builtin(global_invocation_id) pixel: vec3u) {
    let size = textureDimensions(image);
    if any(pixel.xy >= size) { return; }
    let uv = (vec2f(pixel.xy) + 0.5 - 0.5 * vec2f(size)) * camera.cone;
    let d = camera.forward + uv.y * camera.down.xyz + uv.x * camera.right.xyz;
    let r = walk(Ray(camera.eye, camera.cone, d, camera.far));
    let packed = pack_hit(r);
    let water = u32(r.hit.w == 255u) << 31u;
    textureStore(image, pixel.xy, vec4u(packed.x | water, packed.y, bitcast<u32>(r.distance), r.steps));
}
