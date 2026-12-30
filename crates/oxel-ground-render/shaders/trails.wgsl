/// A ray gives up when so little gets through.
const BILLOWS_LEFT=0.015;
/// Width of the convection volume in m.
fn billows_wide()->f32 { return 1./frame.deck[0].z; }

/// What the wakes of engines do at a place on a ray. `groups` are those that it passes, one
/// bit for each.
struct Trail {
    dries:vec2f,  // water that is dried up in a cloud and beside one, kg/m3
    haze:vec2f,   // smoke and mineral extinction, 1/m
    shade:f32,    // optical depth toward the sun inside the puff
    away:f32,     // no puff is nearer than this, m
}
fn trail_at(groups:u32, p:vec3f, torn:f32)->Trail {
    var out=Trail(vec2f(0.),vec2f(0.),0.,1e6);
    let count=u32(frame.deck[12].y);
    var left=groups;
    for(var n=0u;n<16u;n++) {
        if left==0u { break; }
        let group=firstTrailingBit(left);
        left&=left-1u;
        let ball=frame.trail_groups[group];
        let to_ball=distance(p,ball.xyz)-ball.w;
        // Steps that get ever smaller would never come to the ball.
        if to_ball>0. { out.away=min(out.away,max(to_ball,0.5)); continue; }
        for(var i=8u*group;i<min(8u*group+8u,count);i++) {
            let a=frame.trail_puffs[2u*i];
            let has=frame.trail_puffs[2u*i+1u];
            var b=a;
            var other=has;
            if has.z>0. && i+1u<count { b=frame.trail_puffs[2u*i+2u]; other=frame.trail_puffs[2u*i+3u]; }
            let way=b.xyz-a.xyz;
            let s=saturate(dot(p-a.xyz,way)/max(dot(way,way),1.));
            let wide=max(mix(a.w,b.w,s),0.01);
            let offset=p-(a.xyz+way*s);
            let far=length(offset);
            let load=mix(has.w,other.w,s);
            // A dispersed plume must leave steps for the cloud behind it.
            // Sample in proportion to its radius even after it grows wide.
            let step=select(max(0.3*wide,4.),max(0.14*wide,0.2),load!=0.);
            out.away=min(out.away,max(step,0.7*(far-1.9*wide)));
            // Most in the middle, and next to nothing at twice the radius.
            let out_there=far/wide*torn;
            let share=exp(-out_there*out_there);
            let dries=mix(has.xy,other.xy,s)*share;
            out.dries=select(out.dries,dries,abs(dries)>abs(out.dries));
            if load!=0. && far<2.5*wide {
                // Multi-scale wind-advected billows matching plume width without
                // wrap seams (32, 80 and 160 m all divide 3200 m evenly).
                let at=deck_place(p.xz,p.y);
                let rise=select(16000.,6400.,load<0.)*frame.deck[3].z;
                let base_p=vec3f(at.xy*billows_wide(),p.y-rise);
                let w_hi=smoothstep(5.,18.,wide);
                let n_fine=textureSampleLevel(noise_volume,pack_sampler,base_p/32.,0.);
                let n_mid=textureSampleLevel(noise_volume,pack_sampler,base_p/80.,0.);
                let n_wide=textureSampleLevel(noise_volume,pack_sampler,base_p/160.,0.);
                let coarse=mix(n_mid,n_wide,w_hi);
                let detail=mix(n_fine,n_mid,w_hi);
                let shaped=select(offset,vec3f(offset.x,offset.y*1.25,offset.z),load<0.);
                let r=length(shaped)/wide;
                let turb=0.65*coarse.w+0.35*detail.w;
                let amp=select(0.58,0.72,load<0.);
                let d=max(0.,r+amp*turb);
                let edge=(1.-smoothstep(1.05,2.05,d))*(1.-smoothstep(2.1,2.5,r));
                let haze=load*exp(-1.15*d*d)*edge;
                if abs(haze)>1e-6 {
                    out.haze=max(out.haze,vec2f(haze,-haze));
                    // Rotate the analytic eddy gradient from wind (east, north, up) into
                    // world (x, y, z) so protruding billows catch direct sunlight.
                    let bearing=frame.deck[1].yz;
                    let grad=0.65*coarse.xyz+0.35*detail.xyz;
                    let grad_w=vec3f(grad.y*bearing.x-grad.x*bearing.y,grad.z,grad.x*bearing.x+grad.y*bearing.y);
                    let bump=grad_w/(length(grad_w)+2.5);
                    let along=dot(offset/wide+0.65*bump,frame.solar.xyz);
                    let column=abs(load)*wide*1.77245*exp(min(0.,along*along-d*d));
                    let crevice=max(0.,0.65*turb);
                    out.shade=max(out.shade,column*(1.-smoothstep(-1.3,1.3,along))+0.7*crevice);
                }
            }
        }
    }
    return out;
}

/// Light returned by the grains per unit of extinction. Coarse sand
/// scatters more red than blue. The surrounding cloud also shades it.
fn trail_light(trail:Trail, turns:vec3f, depth:f32, above:vec3f, below:vec3f)->vec3f {
    let tint=(trail.haze.x*vec3f(0.11,0.112,0.118)
             +trail.haze.y*vec3f(0.25,0.18,0.105))/(trail.haze.x+trail.haze.y);
    let shaft=frame.deck[4].rgb*deck_sunlit(turns,depth+trail.shade);
    let diffuse=(above+0.25*below)/(1.+0.45*trail.shade);
    return tint*(shaft+diffuse);
}

/// The opaque depth can be many metres behind a window, or absent
/// altogether. Stop the integral at the glass itself.
fn pane_plume(p:vec3f)->vec4f {
    let clear=vec4f(0.,0.,0.,1.);
    if frame.deck[12].y<=0. || frame.deck[2].w<=0. { return clear; }
    let to=p-frame.eye.xyz;
    let far=length(to);
    let ray=to/max(far,1e-6);
    let bounds=trail_bounds_on(ray);
    let start=max(0.,bounds.span.x);
    let end=min(far,bounds.span.y);
    if start>=end { return clear; }
    let eye=vec3f(0.,frame.deck[0].w,0.);
    let middle=eye+ray*(0.5*(start+end));
    let depth=deck_at(quilt_at(middle.xz,middle.y),deck_place(middle.xz,middle.y)).g;
    let turns=deck_turns(dot(ray,frame.solar.xyz));
    let above=frame.deck[5].rgb*(0.318309886*deck_sky());
    let below=frame.deck[6].rgb*0.318309886;
    var through=1.;
    var light=vec3f(0.);
    let step=(end-start)/8.;
    for(var i=0;i<8;i++) {
        let at=eye+ray*(start+step*(f32(i)+0.5));
        let trail=trail_at(bounds.groups,at,1.);
        let haze=trail.haze.x+trail.haze.y;
        if haze<=0. { continue; }
        let next=max(BILLOWS_LEFT,through*exp(-haze*step));
        light+=(through-next)*trail_light(trail,turns,depth,above,below);
        through=next;
        if through<=BILLOWS_LEFT { break; }
    }
    return vec4f(light,through-BILLOWS_LEFT)/(1.-BILLOWS_LEFT);
}

/// Keep the motion of a pane only if it still covers half the pixel.
fn pane_moves(p:vec3f, alpha:f32)->bool {
    return alpha>=0.5 && alpha*pane_plume(p).a>=0.5;
}

/// Premultiplied glass over a background that already includes the plume.
/// As the pane disappears, leave the ray marched for the background alone.
fn veiled_pane(p:vec3f, pane:vec4f)->vec4f {
    let cloud=pane_plume(p);
    if cloud.a>=1. { return pane; }
    if cloud.a<=0. { return vec4f(0.); }
    let ray=normalize(p-frame.eye.xyz);
    let light=style_clouds(ray,pane.rgb,vec4f(pane.a*cloud.rgb,cloud.a));
    return vec4f(light,pane.a)*smoothstep(0.,0.10,cloud.a);
}
