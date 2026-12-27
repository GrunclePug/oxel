// First and second luminance moments of the incident light, following
// Schied et al., Spatiotemporal Variance-Guided Filtering (2017), §4.
// Keep the spatial estimate out of this feedback path.
fn unpack_normal(g:vec4f)->vec3f {
    if g.w==0. { return vec3f(0.); }
    let z=1.-abs(g.x)-abs(g.y);
    let oct=g.xy+select(vec2f(-1.),vec2f(1.),g.xy>=vec2f(0.))*min(z,0.);
    return normalize(vec3f(oct,z));
}

struct Estimate {
    @location(0) light: vec4f,
    @location(1) normal: vec4f,
}
fn luminance(rgb:vec3f)->f32 { return dot(rgb,vec3f(0.2126,0.7152,0.0722)); }

// Schied, Peters & Dachsbacher (2018). Replay one path per 4x4 group
// with its previous random numbers. A change in its light is evidence
// of motion of a *caster*, even when the receiving surface stands still.
// Rotate the probe so it always follows an independent observation.
fn probe(pixel:vec2i,frame:u32)->vec2i {
    let tile=pixel/4;
    let slot=(frame*7u+u32(tile.x)*5u+u32(tile.y)*3u)&15u;
    return tile*4+vec2i(i32(slot&3u),i32(slot>>2u));
}

// Low 16 bits of z store depth. Above it are age minus one (5 bits),
// owner (4 bits, zero is invalid), the change flag and radiance (6 bits).
fn owner_of(word:u32)->u32 {return (word>>21u)&15u;}
fn radiance_code(y:f32,limit:vec3f)->u32 {
    return u32(round(63.*sqrt(saturate(y/max(luminance(limit),1e-6)))));
}
fn changed_near(pixel:vec2i,size:vec2u,z:f32,actor:u32)->bool {
    let at=probe(pixel,prev.frame-1u);
    if any(at>=vec2i(size)) {return false;}
    let h=was[u32(at.y)*size.x+u32(at.x)].z;
    return (h&0x02000000u)!=0u && owner_of(h)==actor && abs(unpack2x16float(h).x-z)<0.04*z;
}

@fragment fn bounce(@builtin(position) xy:vec4f)->Estimate {
    let pixel=vec2i(xy.xy);
    let size=textureDimensions(depth);
    let index=u32(pixel.y)*size.x+u32(pixel.x);
    let z=textureLoad(depth,pixel,0);
    let g=textureLoad(normals,pixel,0);
    let n=unpack_normal(g);
    let guide=vec4f(n,g.z);
    let seam=edge(pixel,z,g.w);
    let p=position(pixel,max(z,1e-8));
    if z<=0. || fract(abs(g.w))==0. || seam.a>=1. || distance(p,view.eye)>view.reach {
        next_samples[index]=vec4u(0u);
        // Negative alpha is resolved coverage, zero means no diffuse light.
        return Estimate(vec4f(seam.rgb,-seam.a),guide);
    }
    let actor=u32(abs(g.w));
    let base=textureLoad(albedo,pixel,0);
    let rough=base.w;
    // A passive surface cannot return more than all of both sources.
    let limit=min(vec3f(65000.),(view.diffuse+view.direct)*INV_PI);
    let velocity=textureLoad(motion,pixel,0).xy*prev.sampling.zw;
    let at=xy.xy+prev.sampling.xy-velocity;
    let replay=prev.frame>=4u && prev.valid!=0u && g.z>0. && all(pixel==probe(pixel,prev.frame))
        && dot(velocity,velocity)<1e-4 && all(abs(prev.sampling.xy)<vec2f(1e-4));
    let sample_frame=select(prev.frame,prev.frame-1u,replay);
    let fresh=clamp(integrate(pixel,p,n,0u,sample_frame%4096u),vec3f(0.),limit);
    let y=luminance(fresh);
    var mean=fresh;
    var m2=y*y;
    var count=1.;
    var changed=false;
    let code=radiance_code(y,limit);
    if prev.valid!=0u && g.z>0. && all(at>=vec2f(0.)) && all(at<vec2f(size)) {
        // Validate each tap before interpolation. A foreground depth at
        // one corner must neither reject the floor nor colour its history.
        let facing=max(0.2,abs(dot(n,normalize(view.eye-p))));
        let start=vec2i(floor(at-0.5));
        let f=fract(at-0.5);
        var history=vec4f(0.);
        var age=0.;
        var weights=0.;
        for(var i=0u;i<4u;i++) {
            let corner=vec2i(i32(i&1u),i32(i>>1u));
            let q=start+corner;
            let w=select(1.-f,f,corner==vec2i(1));
            let weight=w.x*w.y;
            if weight>0.001 && all(q>=vec2i(0)) && all(q<vec2i(size)) {
                let old=was[u32(q.y)*size.x+u32(q.x)];
                let surface=unpack4x8unorm(old.w);
                if owner_of(old.z)==actor && abs(unpack2x16float(old.z).x-g.z)*facing<0.003*g.z &&
                    dot(n,2.*surface.xyz-1.)>0.93 && abs(rough-surface.w)<0.1 {
                    let b_rms=unpack2x16float(old.y);
                    history+=weight*vec4f(unpack2x16float(old.x),b_rms.x,b_rms.y*b_rms.y);
                    age+=weight*(1.+f32((old.z>>16u)&31u));
                    weights+=weight;
                    if replay && all(q==pixel) { changed=abs(i32(code)-i32(old.z>>26u))>4; }
                }
            }
        }
        if weights>0.25 && !changed {
            // A pan moves every pixel. Only motion relative to the previous
            // camera projection indicates that the receiver itself moved.
            let camera=prev.clip*vec4f(p,1.);
            let projected=(camera.xy/max(camera.w,1e-5)*vec2f(0.5,-0.5)+0.5)*vec2f(size)+prev.jitter;
            let moving=camera.w<=0. || distance(at,projected)>0.5;
            let reactive=moving || changed_near(vec2i(at),size,g.z,actor);
            let repeat=replay && !reactive;
            count=min(round(age/weights)+select(1.,0.,repeat),select(32.,2.,reactive));
            let alpha=select(1./count,0.,repeat);
            mean=mix(history.rgb/weights,fresh,alpha);
            m2=mix(history.w/weights,m2,alpha);
        }
    }
    let state=pack2x16float(vec2f(z,0.))|((u32(count)-1u)<<16u)|((actor&15u)<<21u)
        |(u32(changed)<<25u)|(code<<26u);
    next_samples[index]=vec4u(pack2x16float(mean.rg),pack2x16float(vec2f(mean.b,sqrt(m2))),
        state,pack4x8unorm(vec4f(n*0.5+0.5,rough)));
    if seam.a>0. {
        // Keep the centre contribution in the uncovered part of this pixel.
        let uncovered=(1.-seam.a)*2.*fract(abs(g.w));
        return Estimate(vec4f(seam.rgb+uncovered*base.rgb*mean,-seam.a),guide);
    }
    let l=luminance(mean);
    // Bootstrap variance on reveals and when all observations missed.
    let variance=max(m2-l*l,0.);
    let sigma=max(sqrt(variance/count),max(l,luminance(view.diffuse)*INV_PI)*0.3/count);
    return Estimate(vec4f(mean,max(sigma,1e-5)),guide);
}
