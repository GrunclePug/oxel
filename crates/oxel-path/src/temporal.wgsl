// First and second luminance moments of the incident light, following
// Schied et al., Spatiotemporal Variance-Guided Filtering (2017), §4.
// Keep the spatial estimate out of this feedback path.
fn unpack_normal(g:vec4f)->vec3f {
    return unpack_oct(g);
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
    let share=shares(g.w);
    let seam=edge(pixel,z,g.w);
    let p=position(pixel,max(z,1e-8));
    if z<=0. || share.y==0. || seam.a>=1. || distance(p,view.eye)>view.reach {
        next_samples[index]=Sample();
        save_pick(pixel,size,Pick());
        // Negative alpha is resolved coverage, zero means no diffuse light.
        // Tag 0.5 bypasses the crown shadow filter so skipped/seam/out-of-reach pixels never bleed.
        return finish_estimate(vec4f(seam.rgb,-seam.a),vec4f(0.),vec4f(0.,0.5,0.,0.));
    }
    let actor=u32(share.x);
    let base=textureLoad(albedo,pixel,0);
    let rough=base.w;
    // A passive surface cannot return more than all of both sources.
    let sky_limit=min(vec3f(65000.),(select(1.,1.25,FULL)*sky_peak()*view.diffuse+view.direct)*INV_PI);
    let limit=select(sky_limit,vec3f(65000.),view.sources.count!=0u);
    let velocity=textureLoad(motion,pixel,0).xy*prev.sampling.zw;
    let at=xy.xy+prev.sampling.xy-velocity;
    let replay=prev.frame>=4u && prev.valid!=0u && g.z>0. && all(pixel==probe(pixel,prev.frame))
        && dot(velocity,velocity)<1e-4 && all(abs(prev.sampling.xy)<vec2f(1e-4));
    let sample_frame=select(prev.frame,prev.frame-1u,replay);
    let origin=p+(view.bias+2e-4*distance(p,view.eye))*geometric(pixel,p,n);
    let key=index+(sample_frame%4096u)*0x9e3779b9u;
    let choices=choose(size,at,g.z,n,actor,key);
    var pick=choices.pick;
    var beam=vec4f(0.);
    var sun_vis=vec4f(0.);
    if FULL {
        let direct=primary(origin,n,share.z,choices,key,&pick);
        beam=vec4f(min(vec3f(65000.),share.y*base.rgb*direct.local),0.);
        sun_vis=vec4f(direct.vis,direct.tag,0.,0.);
    }
    save_pick(pixel,size,pick);
    // Cover the entire hemisphere within each 4x4 footprint, including
    // on the first draw after a reveal. Each 2x2 quad visits all four
    // quadrants. A per-tile rotation breaks repetition between tiles.
    let cell=vec2u(pixel)&vec2u(3);
    let strata=(cell&vec2u(1))*2u+(cell.yx>>vec2u(1));
    let tile=u32(pixel.y/4)*size.x+u32(pixel.x/4);
    let jitter=vec2f(dice(index),dice(index^0x8da6b343u));
    let shift=(vec2f(strata)+jitter)*0.25+sky_uv(tile);
    let uv=fract(shift+f32(sample_frame%4096u)*vec2f(0.754877666,0.569840296));
    let what=mask(dice(key^0xb5297a4du));
    let sky=vec2f(dice(key^0x68e31da4u),dice(key^0x1b56c4e9u));
    var incoming=incoming_light(origin,hemisphere(n,uv),what,key,sky);
    if FULL {
        let up=hemisphere(n,rotated(pick.seed,key^0x2d34u));
        if up.y>0. && open(origin,up,what) {incoming+=sky_light(up)*0.25;}
    }
    let fresh=clamp(incoming,vec3f(0.),limit);
    let y=luminance(fresh);
    var mean=fresh;
    var m2=y*y;
    var count=1.;
    var changed=false;
    let code=radiance_code(luminance(observation),sky_limit);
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
                let surface=old_surface(old);
                if owner_of(old.z)==actor && abs(unpack2x16float(old.z).x-g.z)*facing<0.003*g.z &&
                    dot(n,surface.xyz)>0.93 && abs(rough-surface.w)<0.1 {
                    history+=weight*old_light(old);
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
    next_samples[index]=encode(mean,sqrt(m2),state,n,rough);
    if seam.a>0. {
        // Keep the centre contribution in the uncovered part of this pixel.
        let uncovered=(1.-seam.a)*share.y;
        return finish_estimate(vec4f(seam.rgb+uncovered*base.rgb*mean,-seam.a),beam,sun_vis);
    }
    let l=luminance(mean);
    // Bootstrap variance on reveals and when all observations missed.
    let variance=max(m2-l*l,0.);
    let sigma=max(sqrt(variance/count),max(l,luminance(view.diffuse)*INV_PI)*0.3/count);
    return finish_estimate(vec4f(mean,max(sigma,1e-5)),beam,sun_vis);
}
