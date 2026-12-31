fn page_at(hit:RayIntersection,at:u32)->vec4f {
    let page=records[at+1]>>24u;
    let tiled=(records[at]>>24u)!=0u;
    if page==0u && !tiled { return vec4f(1.); }
    let b=hit.barycentrics;
    let uv=unpack2x16float(records[at+2])*(1.-b.x-b.y)
        +unpack2x16float(records[at+3])*b.x+unpack2x16float(records[at+4])*b.y;
    let size=textureDimensions(leaves);
    if tiled {
        // The last layers hold prefiltered tiles in reverse layer order.
        // Bark height is not alpha coverage. These faces stay solid.
        let mip=textureNumLevels(leaves)-1u;
        let width=size.x>>mip;
        let cell=min(width,256u);
        let row=width/cell;
        let layer=textureNumLayers(leaves)-1u-page/(row*row);
        let base=vec2u(page%row,(page/row)%row)*cell;
        let at_tile=base+vec2u(fract(uv)*f32(cell));
        return vec4f(textureLoad(leaves,vec2i(at_tile),i32(layer),i32(mip)).rgb,1.);
    }
    let pixel=clamp(vec2i(uv*vec2f(size)),vec2i(0),vec2i(size)-vec2i(1));
    return textureLoad(leaves,pixel,i32(page)-1,0);
}
fn accept(hit:RayIntersection)->bool {
    return page_at(hit,record_at(hit)).a>=0.5;
}
