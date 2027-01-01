fn uv_at(hit:RayIntersection,at:u32)->vec2f {
    let b=hit.barycentrics;
    return unpack2x16float(records[at+2])*(1.-b.x-b.y)
        +unpack2x16float(records[at+3])*b.x+unpack2x16float(records[at+4])*b.y;
}
// The fourth signed byte of the normal is positive for tiled bark,
// zero for an opaque cutout and negative for a transmitting cutout.
fn tile_kind(at:u32)->i32 {
    return bitcast<i32>(records[at])>>24u;
}
// Colour of a face, with what its picture has there.
fn painted(hit:RayIntersection,at:u32)->vec3f {
    let solid=tile_kind(at);
    if solid==127 { return bark_at(hit,at); }
    // A twig among cutouts is short. It has one bark.
    if solid>0 { return tile_at(records[at+1],uv_at(hit,at)); }
    let root=unpack4x8unorm(records[at+1]).rgb;
    return root*root*page_at(hit,at).rgb;
}
// One face can be metres high, so each point of it finds its own bark as crowd_bark does.
fn bark_at(hit:RayIntersection,at:u32)->vec3f {
    let b=hit.barycentrics;
    let last=unpack2x16float(records[at+8]);
    let highs=vec3f(unpack2x16float(records[at+7]),last.x);
    // The bark changes at metres along the trunk, and a tree may be taller than its shape. One
    // that stands leans by a shear, which leaves the height of its axis as it is. One that
    // lies has been turned, which leaves its length. A bent one is in its place already, and
    // its record knows how tall it is.
    let way=hit.object_to_world;
    let sides=vec2f(way[0].y,way[2].y);
    let stands=dot(sides,sides)<=1e-6*dot(way[0],way[0]);
    let tall=last.y*select(length(way[1]),way[1].y,stands);
    let high=dot(highs,vec3f(1.-b.x-b.y,b.x,b.y))*tall;
    let turns=unpack2x16float(records[at+9]);
    let turned=saturate((high-turns.x)/max(turns.y-turns.x,0.01));
    let wide=unpack2x16float(records[at+6]);
    let uv=uv_at(hit,at)*vec2f(1.,-1.);
    var foot=vec3f(0.);
    var stem=vec3f(0.);
    let blend=smoothstep(0.25,0.75,turned);
    if blend<1. { foot=tile_at(records[at+1],uv*wide.x); }
    if blend>0. { stem=tile_at(records[at+5],uv*wide.y); }
    return mix(foot,stem,blend);
}
// The last layers hold prefiltered tiles in reverse layer order. Bark
// height is not alpha coverage. These faces stay solid.
fn tile_at(paint:u32,uv:vec2f)->vec3f {
    let page=paint>>24u;
    let root=unpack4x8unorm(paint).rgb;
    let mip=textureNumLevels(leaves)-1u;
    let width=textureDimensions(leaves).x>>mip;
    let cell=min(width,256u);
    let row=width/cell;
    let layer=textureNumLayers(leaves)-1u-page/(row*row);
    let base=vec2u(page%row,(page/row)%row)*cell;
    let at_tile=base+vec2u(fract(uv)*f32(cell));
    return root*root*textureLoad(leaves,vec2i(at_tile),i32(layer),i32(mip)).rgb;
}
fn page_at(hit:RayIntersection,at:u32)->vec4f {
    let page=records[at+1]>>24u;
    if page==0u || tile_kind(at)>0 { return vec4f(1.); }
    let uv=uv_at(hit,at);
    let size=textureDimensions(leaves);
    let pixel=clamp(vec2i(uv*vec2f(size)),vec2i(0),vec2i(size)-vec2i(1));
    return textureLoad(leaves,pixel,i32(page)-1,0);
}
fn accept(hit:RayIntersection)->bool {
    return page_at(hit,record_at(hit)).a>=0.5;
}
