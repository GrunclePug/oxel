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
