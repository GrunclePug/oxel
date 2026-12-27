// Reprojection and neighbour selection after Bevy Solari 0.20. See NOTICE.
// Diffuse samples here share the same cosine distribution. Carry their
// mean and effective count, before multiplying by the receiving albedo.
struct Previous {
    clip: mat4x4f,
    sampling: vec4f, // change in jitter, then render pixels per output pixel
    frame: u32, valid: u32, jitter: vec2f,
}
@group(0) @binding(10) var motion: texture_2d<f32>;
@group(0) @binding(11) var<uniform> prev: Previous;
@group(0) @binding(12) var<storage,read> was: array<vec4u>;
@group(0) @binding(13) var<storage,read_write> next_samples: array<vec4u>;

// One writer per 2x2 tile, rotating among its four sample positions.
fn tile_id(tile:vec2i)->u32 {
    return u32(tile.y)*((textureDimensions(depth).x+1u)/2u)+u32(tile.x);
}
fn writer(pixel:vec2i)->bool {
    // Clamp onto the last row or column in partial tiles at odd extents.
    let corner=vec2i(i32(prev.frame&1u),i32((prev.frame>>1u)&1u));
    let end=vec2i(textureDimensions(depth))-vec2i(1);
    return all(pixel==min(2*(pixel/2)+corner,end));
}
fn clear_sample(pixel:vec2i) {
    if writer(pixel) { next_samples[tile_id(pixel/2)]=vec4u(0u); }
}
fn read_sample(tile:vec2i, z:f32,n:vec3f,albedo:vec4f,tolerance:f32)->vec4f {
    let extent=(vec2i(textureDimensions(depth))+vec2i(1))/2;
    if any(tile<vec2i(0)) || any(tile>=extent) { return vec4f(0.); }
    let h=was[tile_id(tile)];
    let bz=unpack2x16float(h.y);
    let guide=unpack4x8unorm(h.z);
    let surface=unpack4x8unorm(h.w);
    // In particular reject a held transform on newly deformed geometry
    // when the previous depth disagrees, even if its velocity is zero.
    if guide.w==0. || abs(z-bz.y)>tolerance
        || dot(n,guide.xyz*2.-1.)<0.96 || any(abs(surface-albedo)>vec4f(0.12,0.12,0.12,0.04)) {
        return vec4f(0.);
    }
    return vec4f(unpack2x16float(h.x),bz.x,round(guide.w*255.));
}
fn collect(pixel:vec2i,p:vec3f,n:vec3f,fresh:vec3f)->vec3f {
    let velocity=textureLoad(motion,pixel,0).xy;
    let previous=prev.clip*vec4f(p,1.);
    let here=(view.clip*vec4f(p,1.)).w;
    let base=textureLoad(albedo,pixel,0);
    var sum=fresh;
    var count=1.;
    var spatial=vec4f(0.);
    if prev.valid!=0u && previous.w>0. && all(abs(velocity)<vec2f(1e20)) {
        let at=vec2f(pixel)+0.5+prev.sampling.xy-velocity*prev.sampling.zw;
        if all(at>=vec2f(0.)) && all(at<vec2f(textureDimensions(depth))) {
            let tile=vec2i(at)/2;
            // A tilted surface spans a larger depth interval per pixel.
            // Compare the motion of the vertex to that of the camera alone.
            // The motion target gives previous XY but no previous Z. Allow
            // a small extra interval for moving points and shorten their stay.
            let projected=(previous.xy/previous.w*vec2f(0.5,-0.5)+0.5)
                *vec2f(textureDimensions(depth))+prev.jitter;
            let travel=length(at-projected);
            let facing=abs(dot(n,normalize(view.eye-p)));
            let slope=max(0.005,0.003*previous.w)/max(facing,0.2);
            let tolerance=slope+min(travel,8.)*0.0015*previous.w;
            let old=read_sample(tile,previous.w,n,base,tolerance);
            // Shorten history during travel and on the edges of reveals.
            let amount=min(old.w,select(7.,2.,length(velocity)>2. || travel>0.5));
            sum+=old.rgb*amount;
            count+=amount;
            for(var i=0u;i<4u;i++) {
                let side=array<vec2i,4>(vec2i(-1,0),vec2i(1,0),vec2i(0,-1),vec2i(0,1))[i];
                let near=read_sample(tile+side,previous.w,n,base,tolerance);
                let weight=min(near.w,1.);
                spatial+=vec4f(near.rgb,1.)*weight;
            }
        }
    }
    if writer(pixel) {
        // Never feed the neighbours' result back into history.
        let avg=min(sum/count,vec3f(65000.));
        next_samples[tile_id(pixel/2)]=vec4u(pack2x16float(avg.rg),
            pack2x16float(vec2f(avg.b,here)),
            pack4x8unorm(vec4f(n*0.5+0.5,count/255.)),pack4x8unorm(base));
    }
    return (sum+spatial.rgb)/(count+spatial.w);
}
