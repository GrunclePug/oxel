// An undecimated 3x3 B-spline at increasing sample intervals. The
// independent variances add with *squared* weights (Schied et al., 2017).
@group(0) @binding(0) var incident: texture_2d<f32>;
@group(0) @binding(1) var depth: texture_depth_2d;
@group(0) @binding(2) var paint: texture_2d<f32>;
@group(0) @binding(3) var geometry: texture_2d<f32>;

@vertex fn triangle(@builtin(vertex_index) i:u32)->@builtin(position) vec4f {
    return vec4f(vec2f(f32(i & 1u), f32(i >> 1u))*4.-1.,0.,1.);
}
// Reverse depth varies linearly across a projected plane. Estimate the
// slope from the nearer continuation on either side of a possible edge.
fn slope(p:vec2i,z:f32,axis:vec2i,end:vec2i)->f32 {
    let a=z-textureLoad(depth,max(p-axis,vec2i(0)),0);
    let b=textureLoad(depth,min(p+axis,end),0)-z;
    return select(a,b,abs(b)<abs(a));
}
fn wave(pixel:vec2i,step:i32,last:bool)->vec4f {
    let center=textureLoad(incident,pixel,0);
    if center.w<=0. {
        return select(center,vec4f(center.rgb,-center.a),last);
    }
    let n=unpack_oct(textureLoad(geometry,pixel,0));
    let z=textureLoad(depth,pixel,0);
    let base=textureLoad(paint,pixel,0);
    let guide=textureLoad(geometry,pixel,0);
    let tag=shares(guide.w);
    // Adjacent panels on the same actor can be only millimetres apart.
    let spread=select(0.005,0.001,guide.w<0.);
    let end=vec2i(textureDimensions(depth))-1;
    let gradient=vec2f(slope(pixel,z,vec2i(1,0),end),slope(pixel,z,vec2i(0,1),end));
    var sum=center.rgb;
    var variance=center.w*center.w;
    var weights=1.;
    for(var i=0u;i<8u;i++){
        let offsets=array<vec2i,8>(vec2i(-1,0),vec2i(1,0),vec2i(0,-1),vec2i(0,1),
                                   vec2i(-1,-1),vec2i(1,-1),vec2i(-1,1),vec2i(1,1));
        let offset=offsets[i]*step;
        let at=pixel+offset;
        if all(at>=vec2i(0)) && all(at<=end) {
            let sample=textureLoad(incident,at,0);
            let owner=shares(textureLoad(geometry,at,0).w).x;
            let alignment=saturate(dot(n,unpack_oct(textureLoad(geometry,at,0))));
            let dz=abs(textureLoad(depth,at,0)-z-dot(gradient,vec2f(offset)));
            let dr=abs(textureLoad(paint,at,0).w-base.w);
            let diff=abs(dot(sample.rgb-center.rgb,vec3f(0.2126,0.7152,0.0722)));
            let sigma=max(center.w,sample.w);
            let range=exp2(-diff/(4.*sigma)-dz/(spread*z*sqrt(f32(step)))-dr*5.);
            let kernel=select(0.25,0.5,i<4u);
            let weight=select(0.,kernel*range*pow(alignment,16.),sample.w>0. && owner==tag.x);
            sum+=sample.rgb*weight;
            variance+=sample.w*sample.w*weight*weight;
            weights+=weight;
        }
    }
    let light=sum/weights;
    if last { return vec4f(light*base.rgb*tag.y,0.); }
    return vec4f(light,max(1e-5,sqrt(variance)/weights));
}
@fragment fn fine(@builtin(position) xy:vec4f)->@location(0) vec4f {
    return wave(vec2i(xy.xy),1,false);
}
@fragment fn medium(@builtin(position) xy:vec4f)->@location(0) vec4f {
    return wave(vec2i(xy.xy),2,false);
}
struct Finished { @location(0) colour:vec4f, @location(1) normal:vec4f }
@fragment fn finish(@builtin(position) xy:vec4f)->Finished {
    let pixel=vec2i(xy.xy);
    let g=textureLoad(geometry,pixel,0);
    return Finished(wave(pixel,4,true),vec4f(unpack_oct(g),g.z));
}
