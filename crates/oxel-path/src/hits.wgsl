// Packed by the renderer in primitive order. The upper bits distinguish
// the ground, cutouts and duplicate winding. The remaining offset counts
// groups of four words.
@group(0) @binding(6) var<storage,read> records:array<u32>;
@group(0) @binding(7) var leaves:texture_2d_array<f32>;

fn record_at(hit:RayIntersection)->u32 {
    let key=hit.instance_custom_data;
    let face=hit.primitive_index>>((key>>21u)&1u);
    return (key&0x1fffffu)*4u + face*select(2u,5u,(key&0x400000u)!=0u);
}
fn page_at(hit:RayIntersection,at:u32)->vec4f {
    let page=records[at+1]>>24u;
    if page==0u { return vec4f(1.); }
    let b=hit.barycentrics;
    let uv=unpack2x16float(records[at+2])*(1.-b.x-b.y)
        +unpack2x16float(records[at+3])*b.x+unpack2x16float(records[at+4])*b.y;
    let size=textureDimensions(leaves);
    let pixel=clamp(vec2i(uv*vec2f(size)),vec2i(0),vec2i(size)-vec2i(1));
    return textureLoad(leaves,pixel,i32(page)-1,0);
}
fn accept(hit:RayIntersection)->bool {
    return page_at(hit,record_at(hit)).a>=0.5;
}
fn actor(hit:RayIntersection,p:vec3f, incoming:vec3f)->Surface {
    if hit.instance_custom_data==0u {
        return visible_surface(p,incoming,Surface(-incoming,vec3f(0.18)));
    }
    let at=record_at(hit);
    let local=unpack4x8snorm(records[at]).xyz;
    let face=(transpose(hit.world_to_object)*local).xyz;
    let n=face*inverseSqrt(max(dot(face,face),1e-20));
    let root=unpack4x8unorm(records[at+1]).rgb;
    let tint=root*root*page_at(hit,at).rgb;
    // The visible material also knows instance paint, grime and snow.
    return Surface(n,visible_surface(p,incoming,Surface(n,tint)).colour);
}
