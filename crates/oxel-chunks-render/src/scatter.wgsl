// One command describes up to one page of consecutive changed words.
// Spans are disjoint after Pages::flush, so no workgroups race.
@group(0) @binding(0) var<storage, read> changes: array<u32>;
@group(0) @binding(1) var<storage, read_write> resident: array<u32>;
@group(0) @binding(2) var<storage, read_write> tree: array<u32>;
@compute @workgroup_size(64)
fn publish(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) lane:u32) {
    let bound = changes[0] + (group.x*64u + lane) * 3u;
    if bound < changes[1] {
        let node = changes[bound] * 8u;
        tree[node+4u] = changes[bound+1u];
        tree[node+5u] = changes[bound+2u];
    }
    if group.x >= changes[2] { return; }
    let span = changes[1] + group.x * 3u;
    let start = changes[span];
    let dst = changes[span + 1u];
    let count = changes[span + 2u];
    for(var k=0u;k<4u;k++) {
        let i=lane+64u*k;
        if i<count {resident[dst+i]=changes[start+i];}
    }
}
