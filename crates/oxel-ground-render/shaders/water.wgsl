// What hooks for water have in common: finding things in the picture behind a
// surface, ripples and foam. Distances are in metres. Native reversed Z. Only
// the exact far clear value (zero) is sky.
fn water_project(p:vec3f) -> vec3f {
    let q = frame.view_proj*vec4f(p,1.);
    return vec3f(q.xy/max(1e-5,q.w)*vec2f(0.5,-0.5)+0.5,q.w);
}

fn water_visible(uv:vec2f) -> f32 {
    let edge=min(uv,vec2f(1.)-uv);
    return smoothstep(0.,3.,min(edge.x*frame.viewport.x,edge.y*frame.viewport.y));
}

// Remove the eye-to-object atmosphere already present in the opaque
// pass. The host applies atmosphere once to the composite at the surface.
fn water_clears(seen:vec3f,point:vec3f) -> vec3f {
    let air=air_before(point-frame.eye.xyz);
    return max(vec3f(0.),(seen-air.light)/max(air.through,vec3f(0.04)));
}
fn water_radiance(uv:vec2f,point:vec3f) -> vec3f { return water_clears(behind_at(uv),point); }

/// How much rougher gusts make water in some places than in others: patches some 4 to 40 m
/// wide that come and go, dark where they mirror what is higher up.
fn water_gusts(p:vec3f)->f32 {
    let leg=p-frame.eye.xyz;
    let pixel=dot(leg,leg)*frame.focus.w*frame.viewport.w/max(abs(leg.y),0.1);
    var sum=0.;
    for(var k=5;k<=8;k++) {
        let seen=smoothstep(0.5,2.,CELL*exp2(f32(k))/pixel);
        if seen>0. { sum+=seen*noise_at(vec3f(p.x,0.,p.z),k,vec3f(0.,0.04*frame.settings.z,9.)).w; }
    }
    return exp(0.35*sum);
}
/// What the picture shows of a point that water mirrors, `smear` metres up and down of it:
/// clear solid radiance in `rgb` and the sky share in `a`.
fn water_smeared(h:vec3f,point:vec3f,smear:f32,clip_xy:vec2f,fast:bool)->vec4f {
    // In a gap one sees the sky.
    let solid=behind_depth(h.xy)>0.;
    let row=vec3f(frame.view_proj[0].y,frame.view_proj[1].y,frame.view_proj[2].y);
    var tall=smear*0.5*length(row)/h.z;
    let far=smoothstep(20.,60.,h.z);
    if h.z>30. { tall=max(tall,3.*frame.viewport.w); }
    if tall<1.5*frame.viewport.w {
        if solid { return vec4f(water_radiance(h.xy,point),0.); }
        return vec4f(0.,0.,0.,1.);
    }
    let half_taps=select(3,2,fast);
    let step_u=select(0.45,0.65,fast);
    var sum=vec4f(0.);
    var open_w=0.;
    var prev_sky=false;
    var prev_u=0.;
    var cross_a=0.;
    var cross_b=0.;
    var sky_above=true;
    var crossings=0;
    var seen_solid=false;
    for(var k=-half_taps;k<=half_taps;k++) {
        let u=step_u*f32(k);
        let w=exp(-0.5*u*u);
        let at=vec2f(clamp(h.x,frame.viewport.z,1.-frame.viewport.z),h.y+tall*u);
        let z=behind_depth(at);
        let is_sky=z<=0. && at.y>0.;
        if k>-half_taps && is_sky!=prev_sky {
            if crossings==0 {
                cross_a=prev_u;
                cross_b=u;
                sky_above=prev_sky;
            }
            crossings+=1;
        }
        prev_sky=is_sky;
        prev_u=u;
        if is_sky {
            // Suppress pinhole sky flecks inside distant reflected tree canopies while
            // keeping the true sky-horizon silhouette above the trees intact.
            if !(seen_solid && h.z>25.) { open_w+=w; }
        } else {
            seen_solid=true;
            let there=z*h.z/frame.phase.w;
            if z>0. && there>0.55 && there<1.8 && water_visible(at)>0.5 { sum+=vec4f(behind_at(at)*w,w); }
        }
    }
    if sum.w<1e-4 { return vec4f(0.,0.,0.,1.); }
    // About as much haze lies before all of them.
    let clear=water_clears(sum.rgb/sum.w,unproject(h.xy,frame.phase.w/h.z));
    if open_w<=0. { return vec4f(clear,0.); }
    var sky_share=open_w/(sum.w+open_w);
    if !fast && crossings==1 && tall>2.5*frame.viewport.w {
        // Pinpoint a single sky-land silhouette so wide blurs fade smoothly without ghost ridges.
        var lo=cross_a;
        var hi=cross_b;
        for(var b=0;b<2;b++) {
            let mid=0.5*(lo+hi);
            let mz=behind_depth(vec2f(h.x,h.y+tall*mid));
            if (mz<=0.)==sky_above { lo=mid; } else { hi=mid; }
        }
        let edge_u=0.5*(lo+hi);
        let cdf=0.5+0.5*tanh(edge_u*(0.7988+0.03528*edge_u*edge_u));
        sky_share=select(1.-cdf,cdf,sky_above);
    }
    return vec4f(clear,sky_share);
}
/// Where the picture shows what is so far along a mirrored ray. Far land goes on beyond both
/// sides of the picture as if folded over there, or its mirror image would end in a straight
/// line.
fn water_beside(uv:vec2f)->vec2f {
    let rim=3.5*frame.viewport.z;
    return vec2f(clamp(1.-abs(1.-abs(uv.x)),rim,1.-rim),uv.y);
}
/// Depth of what a mirrored ray may meet there, `far` metres on its way. Beyond the reach of
/// single steps check the center first and probe four neighbours only if it falls in a gap,
/// so distant trees do not tear while keeping solid land to a single fetch.
fn water_meets(uv:vec2f,far:f32)->f32 {
    if far<16. { return select(0.,behind_depth(uv),water_visible(uv)>0.); }
    let at=water_beside(uv);
    let center=behind_depth(at);
    if center>0. { return center; }
    var nearest=0.;
    let off=2.*frame.viewport.zw;
    for(var i=0;i<4;i++) {
        let s=select(-1.,1.,(i&1)==0);
        let d=select(vec2f(0.,s*off.y),vec2f(s*off.x,0.),i<2);
        let z=behind_depth(at+d);
        if z*30.<frame.phase.w { nearest=max(nearest,z); }
    }
    return nearest;
}
/// The sky that water at `p` mirrors along a ray. At a flat angle the picture shows that part
/// of it already, with every shape of its clouds.
fn water_sky(p:vec3f,ray:vec3f,hidden:f32,spread:f32,fast:bool)->vec3f {
    let h=water_project(p+ray*2e4);
    var gusts=1.;
    if hidden>0. && !fast { gusts=water_gusts(p); }
    let at=water_beside(h.xy);
    // Of the sun there is `water_glint`.
    let sun=smoothstep(0.9990,0.9997,dot(ray,frame.solar.xyz));
    let there=select(0.,smoothstep(0.,0.08,at.y)*(1.-sun),h.z>frame.phase.w && at.y<1. && behind_depth(at)<=0.);
    var fallback=vec3f(0.);
    if there<1. {
        // Pre-filtered cloud mips (`sky_smeared`) already integrate the ripple cone in one
        // pass; use unclamped `hidden` (not shore-clamped `spread`) so distant clouds blur
        // smoothly without coarse mip folds, reserving `sky_on_water` for dead-calm glass.
        if !fast && hidden<1e-4 {
            fallback=sky_on_water(p,ray,hidden,gusts);
        } else {
            let cloud_wide=max(2.*sqrt(hidden*gusts),select(0.03,0.05,fast));
            let leaned=water_leans(ray,min(hidden*gusts,0.015));
            fallback=sky_smeared(p,leaned,cloud_wide);
        }
    }
    if there<=0. { return fallback; }
    // As in `water_smeared`.
    let row=vec3f(frame.view_proj[0].y,frame.view_proj[1].y,frame.view_proj[2].y);
    let tall=max(spread*sqrt(gusts)*0.5*length(row),3.*frame.viewport.w);
    var sum=vec4f(behind_at(at),1.);
    for(var k=-1;k<=1;k+=2) {
        let q=at+vec2f(0.,0.8*tall*f32(k));
        if q.y>0. && q.y<1. && behind_depth(q)<=0. { sum+=vec4f(behind_at(q),1.); }
    }
    let seen=sum.rgb/sum.w;
    if there>=1. { return seen; }
    return mix(fallback,seen,there);
}
/// Fast sky-only reflection for `WaterLook::Simple`: screen-space sky if visible, else analytic sky.
fn water_sky_simple(p:vec3f,ray:vec3f)->vec3f {
    let h=water_project(p+ray*2e4);
    let at=water_beside(h.xy);
    let sun=smoothstep(0.9990,0.9997,dot(ray,frame.solar.xyz));
    let there=select(0.,smoothstep(0.,0.08,at.y)*(1.-sun),h.z>frame.phase.w && at.y<1. && behind_depth(at)<=0.);
    if there>=1. { return behind_at(at); }
    let base=mix(style_sky(ray),frame.cloud.rgb*0.31831,0.5*frame.deck[1].x*smoothstep(0.,0.25,ray.y));
    if there<=0. { return base; }
    return mix(base,behind_at(at),there);
}
// Reverse-Z crossing of the reflected ray and the opaque depth field.
// Wide steps only locate a bracket. Never shade from a march tap. `hidden` is the slope
// variance of ripples finer than a pixel. They smear a mirrored picture up and down.
fn water_reflect(p:vec3f,n:vec3f,toward:vec3f,hidden:f32,w_pixel:f32,clip_xy:vec2f) -> vec3f {
    let smears=min(hidden,MIRROR_SMEARS*frame.picture.water_blur_of_mirrors);
    let spread=2.*sqrt(smears);
    let ray=water_leans(toward,smears);
    // On a steep facet a ray may turn back into water. There is no
    // second interface in the opaque capture. Use the visible horizon,
    // excluding the submerged bed and the below-ground sky.
    let above=vec3f(toward.x,max(toward.y,0.),toward.z);
    let environment=above/max(length(above),1e-6);
    let level=frame.picture.water_mirrors_and_shadows;
    if level<=1u || frame.settings.y<=1.5 {
        return water_sky_simple(p,environment);
    }
    let fast=level==2u;
    if ray.y<=0. { return water_sky(p,environment,hidden,spread,fast); }
    // Start above a fraction of the surface pixel so distant water skips sub-pixel steps.
    var start=0.;
    var end=max(0.04,0.35*w_pixel);
    var weight=0.;
    var sky_weight=0.;
    var color=vec3f(0.);
    var was_front=true;
    var wall_hit=false;
    var wall_color=vec3f(0.);
    let near=frame.phase.w;
    let steps=select(36,20,fast);
    let refine=select(5,3,fast);
    // Full reaches ~1400 m; fast reaches ~250 m.
    for (var j=0; j<steps; j++) {
        let q=water_project(p+ray*end);
        if q.z<=near || water_visible(water_beside(q.xy))<=0. {break;}
        let scene=water_meets(q.xy,end);
        let front=scene*q.z<near;
        if j==0 && !front && scene>0. {
            let at0=water_beside(q.xy);
            let p0=unproject(q.xy,scene);
            if p0.y>=p.y-0.05 && water_visible(at0)>0. {
                wall_hit=true;
                wall_color=water_radiance(at0,p0);
            }
        }
        // A nearer silhouette can mask the ray and then uncover a
        // different surface. Resume the search after every rejection.
        if !front && (was_front || scene*(q.z-(end-start))<=near) {
            var lo=start;
            var hi=end;
            for (var i=0; i<refine; i++) {
                let mid=(lo+hi)*0.5;
                let v=water_project(p+ray*mid);
                let sample_z=water_meets(v.xy,end);
                // After an occlusion, the lower bound can still be
                // behind the nearer object. Enforce the same segment
                // on refinement as on the initial crossing.
                if sample_z*v.z>=near && (was_front || sample_z*(v.z-(end-start))<=near) {
                    hi=mid;
                } else {
                    lo=mid;
                }
            }
            let h=water_project(p+ray*hi);
            let at=water_beside(h.xy);
            let z=water_meets(h.xy,end);
            let sample_p=unproject(h.xy,max(z,1e-9));
            let hit=sample_p-p;
            let along=dot(hit,ray);
            let miss=length(hit-ray*along);
            // Resolve to a few screen pixels and the final depth interval.
            // Suppress jumps at silhouettes and at the finite ray horizon.
            let pixel=h.z*frame.focus.w*frame.viewport.w;
            // Projected pixels cover a longer depth interval on a
            // receding surface. Limit perpendicular error separately.
            let width=2.*(hi-lo)+3.*pixel;
            let err=max(miss,0.5*abs(along-hi));
            // Allow hits right at the foot of a wall or ramp while still rejecting the bed below.
            let above_water=smoothstep(-0.25*pixel,0.25*pixel,min(hit.y,dot(hit,n)));
            let coverage=(1.-smoothstep(0.4*width,width,err))*above_water;
            if z>0. && coverage>0. {
                // Fade the observable radiance only once. A solid
                // surface prevents all further intersections behind it.
                let fade=water_visible(at)*smoothstep(0.,0.05,at.y)*smoothstep(0.,0.04,ray.y);
                let hit_w=(1.-weight)*coverage;
                let smeared=water_smeared(vec3f(at,h.z),sample_p,spread*hi,clip_xy,fast);
                color+=hit_w*fade*(1.-smeared.a)*smeared.rgb;
                sky_weight+=hit_w*(1.-fade+fade*smeared.a);
                weight+=hit_w;
                if weight>=0.999 {break;}
            }
        }
        was_front=front;
        start=end;
        end+=select(
            select(min(0.05+0.28*end,0.28+0.42*max(0.,end-3.5)),0.08+0.42*end,fast),
            select(0.45*end,0.65*end,fast),
            end>16.
        );
    }
    var miss_w=1.-weight;
    if miss_w>0.001 && wall_hit && !was_front {
        color+=wall_color*miss_w;
        miss_w=0.;
    } else if miss_w>0.001 && !fast && end>16. {
        // Something before it hid the place where it ends. Then it shows what lies that way,
        // if that is land far off and no sky.
        let h=water_project(p+ray*1000.);
        let at=water_beside(h.xy);
        let z=water_meets(h.xy,1000.);
        if h.z>near && water_visible(at)>0. && z>0. && z*30.<near {
            let there=unproject(h.xy,z);
            let fade=smoothstep(0.,0.05,at.y)*smoothstep(0.,0.04,ray.y)*smoothstep(0.,0.5,there.y-p.y);
            let smeared=water_smeared(vec3f(at,near/z),there,spread*near/z,clip_xy,false);
            color+=miss_w*fade*(1.-smeared.a)*smeared.rgb;
            sky_weight+=miss_w*(1.-fade+fade*smeared.a);
            miss_w=0.;
        }
    }
    sky_weight+=miss_w;
    if sky_weight>1e-4 {
        color+=sky_weight*water_sky(p,environment,hidden,spread,fast);
    }
    return color;
}

// Exact unpolarized dielectric reflectance for air to water.
fn water_fresnel(c:f32) -> f32 {
    let eta=1.333;
    let ct=sqrt(max(0.,1.-(1.-c*c)/(eta*eta)));
    let rs=(c-eta*ct)/(c+eta*ct);
    let rp=(eta*c-ct)/(eta*c+ct);
    return (rs*rs+rp*rp)*0.5;
}


/// The same for water with ripples finer than a pixel, whose slopes vary by `variance`
/// along each axis. At a flat angle one sees the sides that lean to the eye, which mirror
/// less (Bruneton, Neyret and Holzschuch 2010).
fn water_mirrors(c:f32,variance:f32)->f32 {
    if variance<1e-5 { return water_fresnel(c); }
    let s=sqrt(variance);
    let rough=0.02+0.98*pow(1.-c,5.*exp(-2.69*s))/(1.+22.7*s*sqrt(s));
    return mix(water_fresnel(c),rough,smoothstep(1e-5,2e-3,variance));
}
/// Most slope variance that smears a mirrored picture. The few places of it that
/// `water_smeared` takes would show a wider smear as many skylines over each other. So water
/// far off in a wind mirrors more clearly than it should.
const MIRROR_SMEARS=0.0005;
/// Where such water looks on average: higher up, for the same reason.
fn water_leans(ray:vec3f,variance:f32)->vec3f {
    let up=max(ray.y,0.);
    return normalize(vec3f(ray.x,sqrt(up*up+1.5*variance),ray.z));
}

struct Ripples {
    slope:vec2f,
    hidden:f32, // slope variance finer than a pixel
}
/// How steep the wind makes ripples, over how steep they are in 3 m/s of it, after the
/// slopes that Cox and Munk (1954) saw in the glitter of the sea.
fn ripple_wind()->f32 {
    return sqrt((0.003+0.00512*length(vec2f(frame.falls[7].w,frame.falls[8].w)))*(1./0.0184));
}
/// Height of the ripples of octave `k` on water of this speed, as a share of
/// their width, CELL*2^k.
fn ripple_height(k:i32, speed:f32)->f32 {
    return (0.011*frame.picture.water_ripples*ripple_wind()+0.05*smoothstep(0.1,2.,speed))*exp2(0.22*f32(k));
}
/// Phase-continuous drift distance (m) of ripple octave `k` (`-3..=1`) under the place's gravity.
fn ripple_way(k:i32)->vec2f {
    switch k {
        case -3: { return frame.ripples[0].xy; }
        case -2: { return frame.ripples[0].zw; }
        case -1: { return frame.ripples[1].xy; }
        case 0: { return frame.ripples[1].zw; }
        default: { return frame.ripples[2].xy; }
    }
}
/// Slope and height of ripples of height one, as in `noise_at`, at a place in `fine`
/// coordinates. They run in two trains that cross each other, half a radian to each side
/// of the wind, at the speed of waves twice as long as an octave is wide under the place's gravity.
fn ripple_at(q:vec3f, k:i32)->vec4f {
    let l=CELL*exp2(f32(k));
    let way=ripple_way(k);
    let turn=vec2f(0.87758,0.47943);
    let a=way*turn.x+vec2f(-way.y,way.x)*turn.y;
    let b=way*turn.x-vec2f(-way.y,way.x)*turn.y;
    let shift=vec3f(7.*f32(k+5),0.,3.);
    return 0.70711*(textureSampleLevel(noise_volume,pack_sampler,(vec3f(q.x-a.x,0.,q.z-a.y)/l+shift)*(1./32.),0.)
        +textureSampleLevel(noise_volume,pack_sampler,(vec3f(q.x-b.x,0.37,q.z-b.y)/l+shift.zyx+vec3f(0.,11.,0.))*(1./32.),0.));
}
const RIPPLE_PERIOD=1.6;
/// Variance of the slope of `noise_at` along one axis, over that of its height.
const NOISE_STEEP=6.7;
// Wind and current wrinkle the surface. The pattern drifts with the flow. Two copies of it
// start again in turn, so that it never stretches or jumps. Where the water stands both are
// the same, and nothing starts again.
fn water_ripples(w:Water)->Ripples {
    let pace=length(w.flow);
    let speed=min(pace,4.);
    let calm=smoothstep(0.0008,0.018,w.depth);
    let phase=fract(frame.settings.z*(1./RIPPLE_PERIOD));
    let first=1.-abs(2.*phase-1.);
    let shares=vec2f(first,1.-first);
    let copies=select(1,2,pace>0.001);
    // At a flat angle a pixel is far longer than wide. What it is too long for would
    // sparkle, and blurs what the water mirrors instead.
    let pixel=max(w.pixel,0.85*max(length(w.steps[0]),length(w.steps[1])));
    // A film thinner than a couple of centimetres takes the micro-roughness of its bed
    // instead of turning into a dead-flat sky mirror along the waterline.
    var out=Ripples(vec2f(0.),(1.-calm)*0.005);
    for(var k=-3;k<=1;k++) {
        let l=CELL*exp2(f32(k));
        // Short waves live on moving water, long ones need open depth.
        let rough=calm*ripple_height(k,speed)*smoothstep(0.,2.5*l,w.depth+0.02);
        let seen=smoothstep(2.,7.,l/pixel);
        out.hidden+=NOISE_STEEP*rough*rough*(1.-seen*seen);
        if seen<=0. { continue; }
        if copies==1 { out.slope+=seen*rough*ripple_at(fine(w.p),k).xz; continue; }
        // Copies that no longer look alike take from each other's height where they mix.
        let apart=smoothstep(0.15,0.7,pace*0.5*RIPPLE_PERIOD/l);
        let keep=inverseSqrt(mix(1.,dot(shares,shares),apart));
        for(var i=0;i<2;i++) {
            let gone=(fract(phase+0.5*f32(i))-0.5)*RIPPLE_PERIOD;
            let carried=w.p-vec3f(w.flow.x,0.,w.flow.y)*gone;
            out.slope+=shares[i]*keep*seen*rough*ripple_at(fine(carried),k).xz;
        }
    }
    let rings=drops_ring(w.p,w.depth,w.pixel);
    return Ripples(out.slope+rings.slope,out.hidden+rings.hidden);
}
/// Rain leaves less water on the ground than its crumbs are high, by this much as on
/// fields that nobody tills (Zobeck and Onstad 1987).
const CRUMBS_M=0.006;
/// Share of the ground that shallow water hides: what fills the hollows of the ground's
/// sub-cell relief between vertices, from a quarter metre wide down to a centimetre.
/// On loose soil and sand this breaks up the cell-grid shoreline into organic contours;
/// on paved asphalt it activates only in rain.
fn water_stands(p:vec3f, depth:f32, pixel:f32, soil:f32, paved:f32)->f32 {
    let rain_crumbs=CRUMBS_M*frame.weather[2].z;
    let shore_crumbs=0.008*soil*(1.-paved);
    let crumbs=max(rain_crumbs,shore_crumbs);
    if crumbs<=1e-5 { return 1.; }
    let over=depth/crumbs;
    if over>3. { return 1.; }
    let share=1.-exp(-1.73*over);
    var n=0.;
    var known=0.;
    for(var k=1;k>=-4;k--) {
        let a=exp2(0.8*f32(k-1));
        let seen=smoothstep(0.7,1.6,CELL*exp2(f32(k))/pixel);
        if seen>0. { n+=a*seen*noise_at(vec3f(p.x,0.,p.z),k,vec3f(0.)).w; }
        known+=a*a*seen*seen;
    }
    const ALL=1.4903;
    known/=ALL;
    let level=0.6*log(max(share,1e-4)/max(1.-share,1e-4));
    let soft=mix(0.12,0.72,shore_crumbs/crumbs);
    let shore=smoothstep(-soft,soft,level-n/sqrt(ALL));
    return mix(share,shore,known);
}
/// Seconds in which one sees a ring, by assumption, and how fast it grows: the
/// slowest that waves on water go is 0.23 m/s.
const RING_S=0.375;
const RING_MPS=0.25;
/// From crest to crest of its two or three waves, m, and their steepest slope.
const RING_M=0.02;
const RING_STEEP=0.35;
/// Rings in the rain on water of some depth, and the variance of slopes along one axis
/// of those too fine to see.
fn drops_ring(p:vec3f, depth:f32, pixel:f32)->Ripples {
    var out=Ripples(vec2f(0.),0.);
    let rate=drops_land();
    if rate<=0. || fall_misses(p-frame.eye.xyz,frame.falls[2].w) { return out; }
    // A film as thin as the drops has no waves.
    let free=smoothstep(0.0005,0.003,depth);
    let g_root=clamp(frame.ripples[2].w,0.35,2.5);
    let ring_m=RING_M/g_root;
    let ring_mps=RING_MPS*sqrt(g_root);
    let seen=smoothstep(1.4,3.5,ring_m/pixel);
    const LAYERS=4;
    let odds=rate*DROPS_CELL*DROPS_CELL*RING_S/f32(LAYERS);
    if seen>0. {
        let q=fine(p).xz;
        let base=floor(q/DROPS_CELL-0.5);
        let spread=0.014/g_root;
        let reach=0.035/g_root;
        for(var layer=0;layer<LAYERS;layer++) { for(var k=0;k<4;k++) {
            let drop=drop_lands(base+vec2f(f32(k&1),f32(k>>1u)),u32(layer),RING_S,odds);
            if drop.w>=1. { continue; }
            let off=q-drop.xy;
            let r=length(off);
            let x=r-ring_mps*RING_S*drop.z;
            if abs(x)>reach { continue; }
            let left=1.-drop.z;
            let steep=RING_STEEP*left*sqrt(left)*smoothstep(0.,0.06,drop.z)*exp(-x*x/(spread*spread));
            out.slope+=(steep*cos(6.2832/ring_m*x)/max(r,1e-4))*off;
        } }
        out.slope*=free*seen;
    }
    // The mean square of the slopes above, over all places and all ages, for a drop per
    // m2 and s: 1.2e-5, half of it along each axis.
    out.hidden=0.6e-5*rate*free*(1.-seen*seen*min(1.,1./odds));
    return out;
}
/// The border nearest to a place between two cells of a net, as holes leave it
/// in a sheet of water or in foam.
struct Border {
    away:f32,       // metres to it
    round:f32,      // the same in a cell without corners
    toward:vec2f,   // unit way into the cell, in metres along both axes
    along:f32,      // metres along the border
    dice:f32,       // belongs to the cell
}
fn cell_dice(at:vec2f, seed:f32)->vec3f {
    let q=bitcast<vec2u>(vec2i(at));
    return body_dice(q.x*73u+u32(seed),q.y+7919u).xyz;
}
/// Voronoi cells of `q`, one wide on average, of which each shows `size`
/// metres wide.
fn border_at(q:vec2f, size:vec2f, seed:f32)->Border {
    let cell=floor(q);
    let f=q-cell;
    var best=vec2f(0.);
    var near=9.;
    var who=vec2f(0.);
    for(var j=-1;j<=1;j++) { for(var i=-1;i<=1;i++) {
        let g=vec2f(f32(i),f32(j));
        let r=g+0.1+0.8*cell_dice(cell+g,seed).xy-f;
        let d=dot(r,r);
        if d<near { near=d; best=r; who=g; }
    } }
    var out=Border(9.,9.,vec2f(1.,0.),0.,cell_dice(cell+who,seed).z);
    let soft=0.07*sqrt(size.x*size.y);
    var all=0.;
    for(var j=-1;j<=1;j++) { for(var i=-1;i<=1;i++) {
        let g=who+vec2f(f32(i),f32(j));
        let r=g+0.1+0.8*cell_dice(cell+g,seed).xy-f;
        let across=r-best;
        if dot(across,across)<1e-5 { continue; }
        // A straight border stays one where the sheet is stretched.
        let slope=across/size;
        let steep=length(slope);
        let away=dot(0.5*(best+r),across)/steep;
        all+=exp(-away/soft);
        if away<out.away {
            out.away=away;
            out.toward=-slope/steep;
            out.along=dot(q*size,vec2f(-slope.y,slope.x))/steep;
        }
    } }
    out.round=-soft*log(max(all,1e-20));
    return out;
}
/// Foam ends in single bubbles, so its cover comes to nothing over this much, or over
/// a third of the holes where these are small. By assumption.
const FOAM_ENDS_M=0.014;
/// Width of its holes. The last ones are single bubbles, which show close by. Each size
/// spreads by a factor of three around these, so that together they leave no gap. All by
/// assumption: beside a swimmer holes are a centimetre to a hand wide.
const FOAM_HOLES_M=vec3f(0.42,0.13,0.035);
/// Metres between two pixels where they are farthest apart, or a mean of both ways.
fn foam_pixel(apart:mat2x2f)->f32 {
    return max(sqrt(abs(determinant(apart))),0.4*sqrt(max(dot(apart[0],apart[0]),dot(apart[1],apart[1]))));
}
/// Holes as bubbles leave them: cells of a net in which some push the others aside
/// (a power diagram), so that wide ones lie beside narrow ones.
struct Hole {
    away:f32,       // metres to the nearest wall, in a cell without corners
    toward:vec2f,   // unit way into the cell
    dice:vec2f,     // of the cell, and of those behind its nearest walls
}
fn foam_hole(q:vec2f, cell:f32, seed:f32)->Hole {
    const PUSH=0.25;
    const ROUND=12.;
    let base=floor(q);
    let f=q-base;
    var best=vec3f(0.);
    var near=9.;
    var who=vec2f(0.);
    for(var j=-1;j<=1;j++) { for(var i=-1;i<=1;i++) {
        let g=vec2f(f32(i),f32(j));
        let r=vec3f(g+0.05-f,0.)+cell_dice(base+g,seed)*vec3f(0.9,0.9,1.);
        let d=dot(r.xy,r.xy)-PUSH*r.z*r.z;
        if d<near { near=d; best=r; who=g; }
    } }
    var out=Hole(9.,vec2f(1.,0.),best.zz);
    var all=1e-20;
    var beside=vec2f(0.,1e-20);
    for(var j=-1;j<=1;j++) { for(var i=-1;i<=1;i++) {
        let g=who+vec2f(f32(i),f32(j));
        let r=vec3f(g+0.05-f,0.)+cell_dice(base+g,seed)*vec3f(0.9,0.9,1.);
        let across=r.xy-best.xy;
        let wide=dot(across,across);
        if wide<1e-5 { continue; }
        let per=inverseSqrt(wide);
        let away=0.5*per*(dot(best.xy+r.xy,across)+PUSH*(best.z*best.z-r.z*r.z));
        let close=exp(-ROUND*away);
        all+=close;
        // Two that meet at a wall have to agree on it, so only the nearest counts.
        let nearest=close*close*close*close*close*close;
        beside+=nearest*vec2f(r.z,1.);
        if away<out.away { out.away=away; out.toward=-across*per; }
    } }
    // Where three cells meet this would lie beyond the wall.
    out.away=max(-log(all),0.)*(cell/ROUND);
    out.dice.y=beside.x/beside.y;
    return out;
}
/// Share of a net of holes that foam covers at a place, when it covers `share`
/// of the whole. `cell` is the width of the holes in metres, and threads are thinner
/// where they are `uneven` above 1. One thinner than a pixel, or than its bubbles, does
/// not get wider by that but paler.
fn foam_net(q:vec2f, cell:f32, share:f32, uneven:f32, apart:mat2x2f, pixel:f32, seed:f32)->f32 {
    let seen=smoothstep(3.,8.,cell/pixel);
    if seen<=0. || share>0.995 { return share; }
    let hole=foam_hole(q/cell,cell,seed);
    // Holes grow from the middle of each cell, at a pace of its own. Some stay closed for
    // long and are the last patches.
    let bare=clamp((1.-share)*(0.5+hole.dice),vec2f(0.),vec2f(1.));
    let wall=0.5*cell*pow(1.-sqrt(bare),vec2f(uneven));
    let blur=2.*length(vec3f(hole.toward*apart,0.5*min(FOAM_ENDS_M,0.35*cell)));
    let cover=clamp((min(hole.away+0.5*blur,wall.x)-max(hole.away-0.5*blur,-wall.y))/blur,0.,1.);
    return mix(share,mix(cover,1.,smoothstep(0.96,0.995,share)),seen);
}
/// How thick foam lies that covers so much, from 0 for one layer of bubbles to 1.
fn foam_thick(share:f32, churned:f32)->f32 { return smoothstep(-1.5,1.5,2.*share-1.4+0.2*churned); }
/// Share of the light that foam sends back, thin and thick. By eye: whitecaps of the sea
/// send back 0.22 over their life, less than half of what dense foam does (Koepke 1984).
const FOAM_WHITE=vec2f(0.34,0.6);
/// Metres from one raft of foam to the next.
const RAFTS=vec3f(0.23,0.7,2.3);
/// Metres by which the rim of a wash is torn out and in, at a place that goes with it. By
/// assumption. Much more would fold it over itself.
fn foam_frays(at:vec2f)->vec2f {
    let wide=textureSampleLevel(noise_volume,pack_sampler,vec3f(at/0.55,7.5)*(1./32.),0.).xz;
    let fine=textureSampleLevel(noise_volume,pack_sampler,vec3f(at/0.17,14.5)*(1./32.),0.).xz;
    return 0.055*wide+0.02*fine;
}
/// Foam at a place on the water it lies on: how much of it is covered, the slope of its
/// rough top along x and z, and how thick it is, from 0 for one layer of bubbles to 1. At a
/// share of 0.9 it is a closed raft with a few holes, at 0.4 lace, at 0.1 single threads
/// that one sees through. It is `calm` at 1, and torn into streaks at 0. What was churned
/// just now is no lace yet: its white is broken, and single bubbles float all over the
/// water between.
fn foam_at(at:vec2f, whole:f32, apart:mat2x2f, calm:f32, churned:f32)->vec4f {
    let pixel=foam_pixel(apart);
    // Small eddies gather it here and leave water bare there. Its odds vary, so
    // that a closed cover stays closed.
    let seen=smoothstep(vec3f(3.),vec3f(8.),RAFTS/pixel);
    let field=textureSampleLevel(noise_volume,pack_sampler,vec3f(at/RAFTS.z,21.5)*(1./32.),0.);
    let raft=textureSampleLevel(noise_volume,pack_sampler,vec3f((at+0.05*field.xz)/RAFTS.y,3.5)*(1./32.),0.);
    let shred=textureSampleLevel(noise_volume,pack_sampler,vec3f((at+0.02*raft.xz)/RAFTS.x,11.5)*(1./32.),0.);
    let fine=textureSampleLevel(noise_volume,pack_sampler,vec3f((at+0.006*shred.xz)/0.07,0.5)*(1./32.),0.);
    let near=smoothstep(3.,8.,0.07/pixel);
    let clumps=0.75*(field.w*seen.z+raft.w*seen.y)+(0.45+0.3*churned)*shred.w*seen.x+0.4*churned*fine.w*near;
    let haze=0.35*churned*whole*whole;
    let rest=(whole-haze)/(1.-haze);
    let odds=rest/(1.-rest)*exp(1.1*clumps);
    let share=odds/(1.+odds);
    // Its threads are bent at every size.
    let bend=(0.028*raft.xz+0.009*shred.xz+0.002*fine.xz);
    // Little foam is one layer of bubbles, and one sees through them: it lies on more
    // of the water and is paler for it. How much is an assumption.
    let dense=mix(0.4+0.2*churned,1.,smoothstep(0.,0.5,share));
    // Bubbles burst and leave ever larger holes: first small ones, then those as wide as
    // a hand, and the largest where it is thin and old. Which of them there are differs
    // from place to place.
    let place=0.5+0.5*clamp(raft.w*0.6-field.w*0.5,-1.,1.);
    let large=mix(0.5,(0.2+0.6*place)*(1.-0.8*smoothstep(0.1,0.6,share)*(1.-churned))*(1.-0.4*churned),calm);
    let small=mix(0.5,0.6*(1.-large)*(1.-0.6*smoothstep(0.4,0.9,share)),calm);
    let part=pow(vec3f(share/dense),vec3f(large,small,1.-large-small));
    let q=at+bend;
    let uneven=clamp(1.+0.45*shred.w,0.4,2.);
    var cover=dense*foam_net(q,FOAM_HOLES_M.x,part.x,uneven,apart,pixel,3.);
    if cover>0.004 { cover*=foam_net(q,FOAM_HOLES_M.y,part.y,uneven,apart,pixel,11.); }
    if cover>0.004 { cover*=foam_net(q,FOAM_HOLES_M.z,part.z,1.,apart,pixel,21.); }
    // It is thick where it was gathered, and its top is rough at every size.
    let thick=foam_thick(share+0.5*(raft.w*seen.y+shred.w*seen.x+fine.w*near),churned);
    let slope=0.05*seen.y*raft.xz+0.08*seen.x*shred.xz+0.1*near*fine.xz;
    return vec4f(1.-(1.-clamp(cover,0.,1.))*(1.-haze),slope,thick);
}
// Foam moves with the water under it. Where the flow alone is known, two
// copies start again in turn, so that none is ever stretched far.
const FOAM_PERIOD=2.4;
/// Water that turns draws foam out along its way, but not for ever: once it was drawn out
/// by this much of its length it tears, and what is left lies as the water around it on
/// average has moved it. By assumption.
const FOAM_TEARS=vec2f(0.5,1.2);
/// Air in deep, slow water was stirred just now, by something small, and the water a hand
/// beside it flows another way. So its foam tears after this many metres of its way. In
/// water that shoots over its bed foam is drawn into streaks instead, from the first to
/// the second of these Froude numbers. By assumption.
const FOAM_WAY_M=0.05;
const FOAM_SHOOTS=vec2f(0.2,0.45);
/// Bubbles that hang below foam while it is churned up, in areas of those on top of it.
/// By assumption.
const FOAM_HANGS=2.;
/// Cross section over area of the bubbles below a place that are not in the cells of the
/// water: those of a race, and those under what was churned.
fn water_milk(w:Water)->f32 { return w.milk+FOAM_HANGS*w.churned*w.foam; }
/// How far down a wash carries them, by assumption: a wheel's radius and some.
const BUBBLES_DEEP_M=0.5;
/// Volume share of bubbles that are still below the surface.
fn water_bubbles(w:Water)->f32 { return w.air*(1.-exp(-max(w.depth,0.)/BUBBLES_HANG_M)); }
/// Clouds of air and silt that lie under a place of the surface: their light, and
/// the share that they let through of what comes from below them.
fn water_clouds(w:Water, n:vec3f)->vec4f {
    // They are drawn as if the surface were level. Its waves shift them by as much
    // as they bend a ray on the first half metre.
    let level=refract(-w.view,vec3f(0.,1.,0.),1./1.333);
    let ray=refract(-w.view,n,1./1.333);
    let shift=(level.xz/level.y-ray.xz/min(ray.y,-0.2))*min(max(w.depth,0.),0.5);
    return textureSampleLevel(behind_clouds,behind_sampler,water_project(w.p+vec3f(shift.x,0.,shift.y)).xy,0.);
}
/// Two foams of which neither knows of the other: how much both cover, and the look of
/// whichever has more.
fn foam_over(a:vec4f, b:vec4f)->vec4f {
    return vec4f(a.x+b.x-a.x*b.x,(a.x*a.yzw+b.x*b.yzw)/max(a.x+b.x,1e-6));
}
/// Foam that somebody keeps, who knows how far it has come. It covers `share` of the water.
fn foam_kept(l:Lace, share:f32, w:Water)->vec4f {
    // Some always burst, so that it never closes for good, least of all while it is churned.
    let most=min(share,mix(0.88,0.84,l.churned));
    if most<0.004 { return vec4f(0.); }
    let torn=smoothstep(FOAM_TEARS.x,FOAM_TEARS.y,l.drawn);
    var sum=vec4f(0.);
    if torn<1. { sum+=(1.-torn)*foam_at(w.p.xz-l.come,most,l.apart,1.,l.churned); }
    if torn>0. { sum+=torn*foam_at(w.p.xz-l.around+5.1,most,w.steps,1.,l.churned); }
    return sum;
}
/// Foam on the water at a point, as `foam_at` has it.
fn water_foam(w:Water)->vec4f {
    // Bubbles below the surface, of which a fifth has come up as foam.
    let risen=1.-exp(-0.2*1.5*w.air*max(w.depth,0.)/BUBBLE_M);
    if RAFTS.z<3.*w.pixel {
        let share=min(1.-(1.-w.foam)*(1.-risen),0.94);
        return vec4f(share,0.,0.,foam_thick(share,w.churned));
    }
    // Where both have some it is one foam, and looks like that of whoever has more. Two
    // patterns on each other would close all of their holes.
    var kept=vec4f(0.);
    let fine=smoothstep(0.3,0.7,w.stirred.share/max(w.stirred.share+w.lies.share,1e-6));
    if fine<1. { kept+=(1.-fine)*foam_kept(w.lies,w.foam,w); }
    if fine>0. { kept+=fine*foam_kept(w.stirred,w.foam,w); }
    let share=min(risen,0.94);
    if share<0.004 { return kept; }
    // Of this the flow alone is known. Where it stands nothing starts again.
    var sum=vec4f(0.);
    let pace=length(w.flow);
    let still=1.-smoothstep(0.02,0.06,pace);
    if still>0. { sum+=still*foam_at(w.p.xz,share,w.steps,1.,0.); }
    let calm=1.-smoothstep(FOAM_SHOOTS.x,FOAM_SHOOTS.y,pace/sqrt(max(frame.ripples[2].z,1e-3)*max(w.depth,0.01)));
    // Each step halves the time, and two of them go over into each other. A copy shows
    // most within a third of its time.
    let steps=calm*clamp(log2(0.35*FOAM_PERIOD*pace/FOAM_WAY_M),0.,3.);
    let further=smoothstep(0.2,0.8,fract(steps));
    for(var i=0;i<4;i++) {
        let step=floor(steps)+f32(i/2);
        let period=FOAM_PERIOD*exp2(-step);
        let phase=fract(frame.settings.z/period+0.5*f32(i%2));
        let weight=(1.-still)*select(1.-further,further,i>1)*smoothstep(0.,1.,1.-abs(2.*phase-1.));
        if weight<=0.002 { continue; }
        let gone=(phase-0.5)*period;
        sum+=weight*foam_at(w.p.xz-w.flow*gone+7.3*f32(i%2)+3.1*step,share,w.steps-gone*w.runs,calm,0.);
    }
    return foam_over(kept,sum);
}
// Sunlight from every facet a pixel covers, for a Gaussian slope distribution.
fn water_glint(w:Water,n:vec3f,variance:f32)->vec3f {
    let h=normalize(w.view+frame.sun.xyz);
    let nh=max(dot(n,h),1e-3);
    let nl=max(dot(n,frame.sun.xyz),0.);
    let nv=max(dot(n,w.view),0.05);
    let s=variance+0.00004;
    let tan2=(1.-nh*nh)/(nh*nh);
    let d=exp(-tan2/s)/(3.14159265*s*nh*nh*nh*nh);
    let shade=min(1.,min(2.*nh*nv,2.*nh*nl)/max(dot(w.view,h),1e-3));
    let f=water_fresnel(max(dot(w.view,h),0.));
    return min(d*shade*f/(4.*nv),900.)*frame.insolation.rgb*(w.sun*frame.sun.w);
}
