// GPU frustum culling and indirect instancing for distant standing trees (beyond `woods.far`).
// Emits the exact `Instance` (136 B) and `PrevInstance` (96 B) records consumed by `crowd.wgsl`.
const MAX_FAR_SHAPES: u32 = 1024u;
const MAX_STEPS: u32 = 16u;
const MIN_RADIUS_PX: f32 = 0.25;

struct FarView {
    sides: array<vec4f, 4>,
    // eye.x, eye.z, yaw_scale (TAU / 255), far horizon m
    eye_range: vec4f,
    // eye.y, pixel_at_1m * coarser, tile_side m, chunk_count
    eye_more: vec4f,
    // collective wind bend.xz (m) and breeze.xz (m/s)
    wind: vec4f,
    // previous frame's collective wind bend.xz and breeze.xz
    prev_wind: vec4f,
    // laden snow (0..1), previous_origin.xyz
    prev_origin: vec4f,
    // has_prev (0/1), max_visible, num_shapes, fade_start
    flags: vec4f,
}

struct FarChunk {
    // tile corner xz relative to anchor, first tree index, tree count
    origin: vec2f,
    first: u32,
    count: u32,
    // Middle elevation, half-height and extra horizontal reach of crowns.
    bounds: vec4f,
    // Worst reach from changing size, bending, dropping and limb motion.
    motion: vec4f,
}

struct FarTree {
    // x_u16 | (z_u16 << 16)
    xz: u32,
    // ground elevation at foot, m
    ground_y: f32,
    // pack2x16float(across, up)
    stretch: u32,
    // shape (0..10) | yaw (10..18) | tint (18..26) | sky (26..32)
    packed: u32,
}

struct FarShape {
    // middle, radius, high, whole (distant level)
    size: vec4f,
    // least, 0, 0, 0
    lod: vec4f,
    // solid_count, solid_first, leaf_count, leaf_first
    indices: vec4u,
    // base_vertex (i32 bitcast), page, 0, 0
    mesh: vec4u,
}

struct FarCounts {
    all: atomic<u32>,
    per_shape: array<atomic<u32>, 1024>,
    next: atomic<u32>,
    cursor: array<atomic<u32>, 1024>,
}

struct PickedFar {
    chunk_idx: u32,
    tree_idx: u32,
    keep: f32,
    grows: f32,
}

struct DrawArgs {
    index_count: u32,
    instance_count: u32,
    first_index: u32,
    base_vertex: i32,
    first_instance: u32,
}

struct FarPrevInstance {
    turn: vec4f,
    offset: vec4f,
    show: vec4f,
    sway: vec4f,
    more: vec4f,
    breeze: vec4f,
}

@group(0) @binding(0) var<uniform> far_view: FarView;
@group(0) @binding(1) var<storage, read> far_chunks: array<FarChunk>;
@group(0) @binding(2) var<storage, read> far_trees: array<FarTree>;
@group(0) @binding(3) var<storage, read> far_shapes: array<FarShape>;
@group(0) @binding(4) var<storage, read_write> far_counts: FarCounts;
@group(0) @binding(5) var<storage, read_write> far_picked: array<PickedFar>;
@group(0) @binding(6) var<storage, read_write> far_indirect: array<DrawArgs>;
@group(0) @binding(7) var<storage, read_write> far_instances: array<f32>;
@group(0) @binding(8) var<storage, read_write> far_prev_instances: array<FarPrevInstance>;

var<workgroup> chunk_visible: u32;
var<workgroup> extra: f32;

@compute @workgroup_size(64)
fn far_pick(
    @builtin(workgroup_id) wg: vec3u,
    @builtin(local_invocation_index) lid: u32,
) {
    let chunk_idx = wg.x + wg.y * 32768u;
    let total_chunks = u32(far_view.eye_more.w);
    if chunk_idx >= total_chunks {
        return;
    }
    let chunk = far_chunks[chunk_idx];
    if lid == 0u {
        let side = far_view.eye_more.z;
        let half = 0.5 * side;
        let center_xz = chunk.origin + vec2f(half, half);
        let eye_xz = far_view.eye_range.xy;
        let d = length(center_xz - eye_xz);
        let far_lim = far_view.eye_range.w + side;
        var vis = select(0u, 1u, chunk.count > 0u && d <= far_lim);
        if vis != 0u {
            if chunk.motion.x < 0. {
                extra = -1.;
            } else {
                let center = vec3f(center_xz.x, chunk.bounds.x, center_xz.y);
                let sway2 = dot(far_view.wind.xy, far_view.wind.xy);
                let wind2 = dot(far_view.wind.zw, far_view.wind.zw);
                let w2 = wind2 * 0.01;
                // Bound the moving tips at both stages, including flutter and rounding.
                let factors = vec4f(1., sqrt(sway2), sway2, w2 / (w2 + 2.));
                extra = dot(chunk.motion, factors) + 2. * 0.01 * sqrt(wind2) + 0.01;
                let wide = half + chunk.bounds.z;
                let extent = vec3f(wide, chunk.bounds.y, wide) + extra;
                for (var p = 0u; p < 4u; p++) {
                    let plane = far_view.sides[p];
                    if dot(plane.xyz,center) + plane.w < -dot(abs(plane.xyz),extent) {
                        vis = 0u;
                    }
                }
            }
        }
        chunk_visible = vis;
    }
    workgroupBarrier();
    if chunk_visible == 0u {
        return;
    }
    let side = far_view.eye_more.z;
    let eye = vec3f(far_view.eye_range.x, far_view.eye_more.x, far_view.eye_range.y);
    let far_lim = far_view.eye_range.w;
    let fade_start = far_view.flags.w;
    let max_vis = u32(far_view.flags.y);
    let num_shapes = u32(far_view.flags.z);
    let inv_u16 = 1. / f32(65535);
    let px_at_1 = far_view.eye_more.y;

    for (var step = 0u; step < MAX_STEPS; step++) {
        let k = lid + step * 64u;
        if k >= chunk.count {
            break;
        }
        let tree_idx = chunk.first + k;
        let t = far_trees[tree_idx];
        let shape_id = t.packed & 1023u;
        if shape_id >= num_shapes {
            continue;
        }
        let sh = far_shapes[shape_id];
        let lx = f32(t.xz & 65535u) * inv_u16 * side;
        let lz = f32(t.xz >> 16u) * inv_u16 * side;
        let foot = vec3f(chunk.origin.x + lx, t.ground_y, chunk.origin.y + lz);
        let horiz = length(foot.xz - eye.xz);
        if horiz > far_lim {
            continue;
        }
        let stretch = unpack2x16float(t.stretch);
        let across = stretch.x;
        let up = stretch.y;
        if min(across, up) <= 0. {
            continue;
        }
        let scale = max(across, up);
        let mid = foot + vec3f(0., sh.size.x * up, 0.);
        if extra >= 0. {
            let rad = sh.size.y * scale + extra;
            var in_view = true;
            for (var p = 0u; p < 4u; p++) {
                let plane = far_view.sides[p];
                if dot(plane.xyz, mid) + plane.w < -rad {
                    in_view = false;
                    break;
                }
            }
            if !in_view {
                continue;
            }
        }
        let dist = max(length(mid - eye), 1.);
        let pixel = px_at_1 * dist / max(scale, 1e-4);
        if sh.size.y < MIN_RADIUS_PX * pixel {
            continue;
        }
        let fade = 1. - smoothstep(fade_start, far_lim, horiz);
        if fade <= 0. {
            continue;
        }
        let ratio = sh.size.w / max(pixel, 1e-4);
        let keep = clamp(ratio * ratio, sh.lod.x, 1.);
        if keep <= 0. {
            continue;
        }
        let grows = 1. / sqrt(keep);
        let kept = keep * fade;
        let slot = atomicAdd(&far_counts.all, 1u);
        if slot >= max_vis {
            continue;
        }
        atomicAdd(&far_counts.per_shape[shape_id], 1u);
        far_picked[slot] = PickedFar(chunk_idx, tree_idx, kept, grows);
    }
}

// The draw order is fixed by the shape index. Only the storage order of
// disjoint instance ranges is immaterial. Never clear the unused draws.
@compute @workgroup_size(64)
fn far_offsets(@builtin(global_invocation_id) gid: vec3u) {
    let s = gid.x;
    if s >= min(u32(far_view.flags.z), MAX_FAR_SHAPES) {
        return;
    }
    let count = atomicLoad(&far_counts.per_shape[s]);
    let offset = atomicAdd(&far_counts.next, count);
    atomicStore(&far_counts.cursor[s], offset);
    let sh = far_shapes[s];
    let base_v = bitcast<i32>(sh.mesh.x);
    far_indirect[2u * s] = DrawArgs(sh.indices.x, count, sh.indices.y, base_v, offset);
    far_indirect[2u * s + 1u] = DrawArgs(sh.indices.z, count, sh.indices.w, base_v, offset);
}

@compute @workgroup_size(64)
fn far_sort(@builtin(global_invocation_id) gid: vec3u) {
    let idx = gid.x;
    let total = min(atomicLoad(&far_counts.all), u32(far_view.flags.y));
    if idx >= total {
        return;
    }
    let pick = far_picked[idx];
    let chunk = far_chunks[pick.chunk_idx];
    let t = far_trees[pick.tree_idx];
    let shape_id = t.packed & 1023u;
    let sh = far_shapes[shape_id];
    let dst = atomicAdd(&far_counts.cursor[shape_id], 1u);

    let side = far_view.eye_more.z;
    let inv_u16 = 1. / f32(65535);
    let lx = f32(t.xz & 65535u) * inv_u16 * side;
    let lz = f32(t.xz >> 16u) * inv_u16 * side;
    let foot = vec3f(chunk.origin.x + lx, t.ground_y, chunk.origin.y + lz);

    let stretch = unpack2x16float(t.stretch);
    let across = stretch.x;
    let up = stretch.y;
    let high = max(sh.size.z * up, 1e-3);

    let yaw = f32((t.packed >> 10u) & 255u) * far_view.eye_range.z;
    let half_yaw = 0.5 * yaw;
    let turn = vec4f(0., sin(half_yaw), 0., cos(half_yaw));

    let tint = f32((t.packed >> 18u) & 255u) / f32(255);
    let sky = f32((t.packed >> 26u) & 63u) / f32(63);
    let laden = far_view.prev_origin.x;

    let offset = vec4f(foot, up);
    let show = vec4f(across, pick.keep, pick.grows, laden);
    let sway = vec4f(far_view.wind.x, far_view.wind.y, 1. / high, 2.);
    // A negative first joint identifies a standing tree in this band.
    // It has no joints and its leaves resolve against the sky.
    let more = vec4f(-1., 0., tint, sky);
    let breeze = far_view.wind.zw;

    // Pack 34 floats (136 bytes) matching `Instance` vertex stride exactly.
    let base = dst * 34u;
    far_instances[base + 0u] = turn.x;
    far_instances[base + 1u] = turn.y;
    far_instances[base + 2u] = turn.z;
    far_instances[base + 3u] = turn.w;
    far_instances[base + 4u] = offset.x;
    far_instances[base + 5u] = offset.y;
    far_instances[base + 6u] = offset.z;
    far_instances[base + 7u] = offset.w;
    far_instances[base + 8u] = show.x;
    far_instances[base + 9u] = show.y;
    far_instances[base + 10u] = show.z;
    far_instances[base + 11u] = show.w;
    far_instances[base + 12u] = sway.x;
    far_instances[base + 13u] = sway.y;
    far_instances[base + 14u] = sway.z;
    far_instances[base + 15u] = sway.w;
    far_instances[base + 16u] = more.x;
    far_instances[base + 17u] = more.y;
    far_instances[base + 18u] = more.z;
    far_instances[base + 19u] = more.w;
    far_instances[base + 20u] = breeze.x;
    far_instances[base + 21u] = breeze.y;
    for (var k = 22u; k < 34u; k++) {
        far_instances[base + k] = 0.;
    }

    let prev_foot = foot - far_view.prev_origin.yzw;
    let prev_sway = vec4f(far_view.prev_wind.x, far_view.prev_wind.y, 1. / high, 2.);
    let has_prev = far_view.flags.x;
    far_prev_instances[dst] = FarPrevInstance(
        turn,
        vec4f(prev_foot, up),
        show,
        prev_sway,
        more,
        vec4f(far_view.prev_wind.z, far_view.prev_wind.w, has_prev, 0.),
    );
}
