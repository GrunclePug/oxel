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
fn water_radiance(uv:vec2f,point:vec3f) -> vec3f {
    let leg=point-frame.eye.xyz;
    let dist=max(1e-5,length(leg));
    let t=transmission(leg);
    return max(vec3f(0.),(behind_at(uv)-haze_above(leg/dist)*(1.-t))/max(t,vec3f(0.04)));
}

/// Variance of the slope of `noise_at` along one axis, over that of its height.
const NOISE_STEEP=6.7;
/// How much rougher gusts make water in some places than in others: patches some 4 to 40 m
/// wide that come and go, dark where they mirror what is higher up.
fn water_gusts(p:vec3f)->f32 {
    let leg=p-frame.eye.xyz;
    let pixel=dot(leg,leg)*frame.viewport.w/max(abs(leg.y),0.1);
    var sum=0.;
    for(var k=5;k<=8;k++) {
        let seen=smoothstep(0.5,2.,CELL*exp2(f32(k))/pixel);
        if seen>0. { sum+=seen*noise_at(vec3f(p.x,0.,p.z),k,vec3f(0.,0.04*frame.settings.z,9.)).w; }
    }
    return exp(0.35*sum);
}
// Reverse-Z crossing of the reflected ray and the opaque depth field.
// Wide steps only locate a bracket. Never shade from a march tap. `hidden` is the slope
// variance of ripples finer than a pixel.
fn water_reflect(p:vec3f,n:vec3f,ray:vec3f,hidden:f32) -> vec3f {
    // On a steep facet a ray may turn back into water. There is no
    // second interface in the opaque capture. Use the visible horizon,
    // excluding the submerged bed and the below-ground sky.
    let above=vec3f(ray.x,max(ray.y,0.),ray.z);
    let environment=above/max(length(above),1e-6);
    let far_color=sky_on_water(p,environment,hidden,water_gusts(p));
    if frame.settings.y<=1.5 || ray.y<=0. {return far_color;}
    // March close to the surface in small intervals. The near field
    // includes thin silhouettes whose apparent elevation can be much
    // lower than their height above the reflected ray.
    var start=0.;
    var end=0.04;
    var weight=0.;
    var color=vec3f(0.);
    var was_front=true;
    let near=frame.phase.w;
    for (var j=0; j<31 && start<16.; j++) {
        let q=water_project(p+ray*end);
        if q.z<=near || water_visible(q.xy)<=0. {break;}
        let scene=behind_depth(q.xy);
        let front=scene*q.z<near;
        // A nearer silhouette can mask the ray and then uncover a
        // different surface. Resume the search after every rejection.
        if !front && (was_front || scene*(q.z-(end-start))<=near) {
            var lo=start;
            var hi=end;
            for (var i=0; i<6; i++) {
                let mid=(lo+hi)*0.5;
                let v=water_project(p+ray*mid);
                let sample_z=behind_depth(v.xy);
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
            let z=behind_depth(h.xy);
            let sample_p=unproject(h.xy,max(z,1e-9));
            let hit=sample_p-p;
            let along=dot(hit,ray);
            let miss=length(hit-ray*along);
            // Resolve to a few screen pixels and the final depth interval.
            // Suppress jumps at silhouettes and at the finite ray horizon.
            let pixel=h.z*frame.viewport.w;
            // Projected pixels cover a longer depth interval on a
            // receding surface. Limit perpendicular error separately.
            let width=2.*(hi-lo)+3.*pixel;
            let err=max(miss,0.5*abs(along-hi));
            let coverage=(1.-smoothstep(0.4*width,width,err))*
                smoothstep(0.,0.5*pixel,min(hit.y,dot(hit,n)));
            if z>0. && coverage>0. {
                // Fade the observable radiance only once. A solid
                // surface prevents all further intersections behind it.
                let fade=water_visible(h.xy)*smoothstep(0.,0.04,ray.y)*(1.-smoothstep(9.,16.,hi));
                color+=(1.-weight)*coverage*mix(far_color,water_radiance(h.xy,sample_p),fade);
                weight+=(1.-weight)*coverage;
                if weight>=0.999 {break;}
            }
        }
        was_front=front;
        start=end;
        end+=min(0.04+0.23*end,0.24+0.36*max(0.,end-3.8));
    }
    return color+far_color*(1.-weight);
}

// Exact unpolarized dielectric reflectance for air to water.
fn water_fresnel(c:f32) -> f32 {
    let eta=1.333;
    let ct=sqrt(max(0.,1.-(1.-c*c)/(eta*eta)));
    let rs=(c-eta*ct)/(c+eta*ct);
    let rp=(eta*c-ct)/(eta*c+ct);
    return (rs*rs+rp*rp)*0.5;
}


struct Ripples {
    slope:vec2f,
    hidden:f32, // slope variance finer than a pixel
}
/// Height of the ripples of octave `k` on water of this speed, as a share of
/// their width, CELL*2^k.
fn ripple_height(k:i32, speed:f32)->f32 {
    return (0.011+0.05*smoothstep(0.1,2.,speed))*exp2(0.22*f32(k));
}
/// Slope and height of one of two copies of a ripple of height one, as in
/// `noise_at`, at a place in `fine` coordinates.
fn ripple_at(q:vec3f, k:i32, half:i32)->vec4f {
    let l=CELL*exp2(f32(k));
    let drift=vec3f(0.21*f32(half),0.55*frame.settings.z*sqrt(l),0.37);
    return textureSampleLevel(noise_volume,pack_sampler,
        (vec3f(q.x,0.,q.z)/l+drift/max(l,0.05)*0.3+vec3f(7.*f32(k+5),0.,3.))*(1./32.),0.);
}
/// How much each of the two copies shows now. Their squares do not add up to
/// one, so ripples breathe a little.
fn ripple_weight(half:i32)->f32 {
    return 1.-abs(2.*fract(frame.settings.z*(1./RIPPLE_PERIOD)+0.5*f32(half))-1.);
}
const RIPPLE_PERIOD=1.6;
// Wind and current wrinkle the surface. The pattern drifts with the flow and
// restarts out of phase in two copies, so it never stretches or jumps.
fn water_ripples(w:Water)->Ripples {
    let speed=min(length(w.flow),4.);
    let calm=smoothstep(0.004,0.05,w.depth);
    var out=Ripples(vec2f(0.),0.);
    for(var half=0;half<2;half++) {
        let phase=fract(frame.settings.z*(1./RIPPLE_PERIOD)+0.5*f32(half));
        let weight=ripple_weight(half);
        let carried=w.p-vec3f(w.flow.x,0.,w.flow.y)*((phase-0.5)*RIPPLE_PERIOD);
        for(var k=-3;k<=1;k++) {
            let l=CELL*exp2(f32(k));
            // Short waves live on moving water, long ones need open depth.
            let rough=calm*ripple_height(k,speed)*smoothstep(0.,2.5*l,w.depth+0.02);
            let seen=smoothstep(1.4,4.5,l/w.pixel);
            if seen>0. { out.slope+=weight*seen*rough*ripple_at(fine(carried),k,half).xz; }
            out.hidden+=weight*rough*rough*(1.-seen*seen);
        }
    }
    let rings=drops_ring(w.p,w.depth,w.pixel);
    return Ripples(out.slope+rings.slope,out.hidden+rings.hidden);
}
/// Rain leaves less water on the ground than its crumbs are high, by this much as on
/// fields that nobody tills (Zobeck and Onstad 1987).
const CRUMBS_M=0.006;
/// Share of the ground that a film of rain hides: what fills the hollows of a relief of
/// random heights, from half a metre wide down to two centimetres. Beside them it follows
/// the crumbs, and `style_ground` lets it shine.
fn water_stands(p:vec3f, depth:f32, pixel:f32)->f32 {
    let over=depth/max(1e-6,CRUMBS_M*frame.weather[2].z);
    if over>3. { return 1.; }
    let share=1.-exp(-1.73*over);
    var n=0.;
    var known=0.;
    for(var k=2;k>-4;k--) {
        let a=exp2(0.8*f32(k-2));
        let seen=smoothstep(0.7,1.6,CELL*exp2(f32(k))/pixel);
        if seen>0. { n+=a*seen*noise_at(vec3f(p.x,0.,p.z),k,vec3f(0.)).w; }
        known+=a*a*seen*seen;
    }
    const ALL=1.4903;
    known/=ALL;
    let level=0.6*log(max(share,1e-4)/(1.-share));
    let shore=smoothstep(-0.12,0.12,level-n/sqrt(ALL));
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
    let seen=smoothstep(1.4,3.5,RING_M/pixel);
    const LAYERS=4;
    let odds=rate*DROPS_CELL*DROPS_CELL*RING_S/f32(LAYERS);
    if seen>0. {
        let q=fine(p).xz;
        let base=floor(q/DROPS_CELL-0.5);
        for(var layer=0;layer<LAYERS;layer++) { for(var k=0;k<4;k++) {
            let drop=drop_lands(base+vec2f(f32(k&1),f32(k>>1u)),u32(layer),RING_S,odds);
            if drop.w>=1. { continue; }
            let off=q-drop.xy;
            let r=length(off);
            let x=r-RING_MPS*RING_S*drop.z;
            if abs(x)>0.035 { continue; }
            let left=1.-drop.z;
            let steep=RING_STEEP*left*sqrt(left)*smoothstep(0.,0.06,drop.z)*exp(-x*x*(1./(0.014*0.014)));
            out.slope+=(steep*cos(6.2832/RING_M*x)/max(r,1e-4))*off;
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
const FOAM_ENDS_M=0.018;
/// Width of its holes. The last ones are single bubbles, which show close by. All by
/// assumption: beside a swimmer holes are a centimetre to a hand wide.
const FOAM_HOLES_M=vec3f(0.21,0.06,0.016);
/// Metres between two pixels where they are farthest apart, or a mean of both ways.
fn foam_pixel(apart:mat2x2f)->f32 {
    return max(sqrt(abs(determinant(apart))),0.4*sqrt(max(dot(apart[0],apart[0]),dot(apart[1],apart[1]))));
}
/// Share of a net of holes that foam covers at a place, when it covers `share`
/// of the whole. `cell` is the width of the holes in metres. A thread thinner than
/// a pixel, or than its bubbles, does not get wider by that but paler. Also how white
/// its walls are over the clear middle of a cell, from -1 to 1.
fn foam_net(q:vec2f, cell:f32, share:f32, apart:mat2x2f, pixel:f32, seed:f32)->vec2f {
    let seen=smoothstep(3.,8.,cell/pixel);
    if seen<=0. || share>0.995 { return vec2f(share,0.); }
    let b=border_at(q/cell,vec2f(cell),seed);
    // Holes grow from the middle of each cell, at a pace of its own.
    let bare=clamp((1.-share)*(0.6+0.8*b.dice),0.,1.);
    let wall=0.49*cell*(1.-sqrt(bare));
    let blur=2.*length(vec3f(b.toward*apart,0.5*min(FOAM_ENDS_M,0.35*cell)));
    let cover=clamp((min(b.round+0.5*blur,wall)-max(b.round-0.5*blur,-wall))/blur,0.,1.);
    let rim=(0.62-clamp(b.round/(0.3*cell),0.,1.))*(0.5+b.dice);
    return vec2f(mix(share,cover,seen),seen*rim);
}
/// Metres from one raft of foam to the next.
const RAFTS=vec2f(0.6,2.3);
/// Foam at a place on the water it lies on: how much of it is covered, and the
/// slope of its rough top along x and z. At a share of 0.9 it is a closed raft
/// with a few holes, at 0.4 a net, at 0.1 single threads that one sees through. It is
/// `calm` at 1, and torn into streaks at 0. What was churned just now is no net yet: its
/// white is broken, and single bubbles float all over the water between.
fn foam_at(at:vec2f, whole:f32, apart:mat2x2f, calm:f32, churned:f32)->vec3f {
    let pixel=foam_pixel(apart);
    // Small eddies gather it here and leave water bare there. Its odds vary, so
    // that a closed cover stays closed.
    let seen=smoothstep(vec2f(3.),vec2f(8.),RAFTS/pixel);
    let raft=textureSampleLevel(noise_volume,pack_sampler,vec3f(at/RAFTS.x,3.5)*(1./32.),0.);
    let field=textureSampleLevel(noise_volume,pack_sampler,vec3f(at/RAFTS.y,21.5)*(1./32.),0.);
    let turn=textureSampleLevel(noise_volume,pack_sampler,vec3f(at/0.09,0.5)*(1./32.),0.);
    var clumps=raft.w*seen.x+field.w*seen.y;
    var haze=0.;
    if churned>0. {
        let shred=textureSampleLevel(noise_volume,pack_sampler,vec3f(at/0.2,11.5)*(1./32.),0.).w;
        clumps+=churned*(turn.w*smoothstep(3.,8.,0.09/pixel)+0.7*shred*smoothstep(3.,8.,0.2/pixel));
        haze=0.35*churned*whole;
    }
    let rest=(whole-haze)/(1.-haze);
    let odds=rest/(1.-rest)*exp(0.9*clumps);
    let share=odds/(1.+odds);
    // Its threads are bent. More than this would draw round cells into stars.
    let bend=mix(0.05,0.01,calm)*raft.xz+mix(0.003,0.001,calm)*turn.xz;
    let slope=0.05*seen.x*raft.xz+0.1*smoothstep(3.,8.,0.09/pixel)*turn.xz;
    // Little foam is one layer of bubbles, and one sees through them: it lies on more
    // of the water and is paler for it. How much is an assumption. Over their life the
    // whitecaps of the sea send back 22 % of the light, less than half of what dense
    // foam does (Koepke 1984).
    let dense=mix(0.3+0.2*churned,1.,smoothstep(0.,0.6,share));
    // Bubbles burst and leave ever larger holes: first small ones, then those as wide as
    // a hand, and the largest where it is thin and old. Where it runs in streaks no
    // single bubbles show.
    let large=mix(0.5,0.45*(1.-smoothstep(0.03,0.25,share))*(1.-churned),calm);
    let small=mix(0.5,0.55*(1.-large)*(1.-smoothstep(0.4,0.8,share)),calm);
    let part=pow(vec3f(share/dense),vec3f(large,small,1.-large-small));
    let q=at+bend;
    let last=foam_net(q,FOAM_HOLES_M.z,part.z,apart,pixel,21.);
    let cover=dense*foam_net(q,FOAM_HOLES_M.x,part.x,apart,pixel,3.).x*foam_net(q,FOAM_HOLES_M.y,part.y,apart,pixel,11.).x*last.x;
    let net=clamp(cover*(1.+0.8*calm*last.y*sqrt(1.-min(cover,1.))),0.,1.);
    return vec3f(1.-(1.-net)*(1.-haze),slope);
}
// Foam moves with the water under it. Where the flow alone is known, two
// copies start again in turn, so that none is ever stretched far.
const FOAM_PERIOD=2.4;
/// Foam does not follow water that pulls it apart for long. It tears and closes again
/// into round cells, once it was drawn out by about half of its length. By assumption.
const FOAM_TEARS=vec2f(0.4,1.2);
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
fn water_foam(w:Water)->vec3f {
    // Bubbles below the surface, of which a fifth has come up as foam.
    let risen=1.-exp(-0.2*1.5*w.air*max(w.depth,0.)/BUBBLE_M);
    // Some always burst, so that it never closes for good.
    let share=min(1.-(1.-w.foam)*(1.-risen),0.94);
    if share<0.004 { return vec3f(0.); }
    if RAFTS.y<3.*w.pixel { return vec3f(share,0.,0.); }
    var sum=vec3f(0.);
    // Whoever keeps foam in maps knows how far it has come.
    let kept=smoothstep(0.3,0.7,w.foam/max(w.foam+risen,1e-6));
    if kept>0. {
        let torn=smoothstep(FOAM_TEARS.x,FOAM_TEARS.y,w.drawn);
        if torn<1. { sum+=kept*(1.-torn)*foam_at(w.p.xz-w.come,share,w.apart,1.,w.churned); }
        if torn>0. { sum+=kept*torn*foam_at(w.p.xz+5.1,share,w.steps,1.,w.churned); }
    }
    if kept==1. { return sum; }
    // Of all other water the flow alone is known. Where it stands nothing starts again.
    let pace=length(w.flow);
    let still=1.-smoothstep(0.02,0.06,pace);
    if still>0. { sum+=(1.-kept)*still*foam_at(w.p.xz,share,w.steps,1.,0.); }
    let calm=1.-smoothstep(FOAM_SHOOTS.x,FOAM_SHOOTS.y,pace/sqrt(9.81*max(w.depth,0.01)));
    // Each step halves the time, and two of them go over into each other. A copy shows
    // most within a third of its time.
    let steps=calm*clamp(log2(0.35*FOAM_PERIOD*pace/FOAM_WAY_M),0.,3.);
    let further=smoothstep(0.2,0.8,fract(steps));
    for(var i=0;i<4;i++) {
        let step=floor(steps)+f32(i/2);
        let period=FOAM_PERIOD*exp2(-step);
        let phase=fract(frame.settings.z/period+0.5*f32(i%2));
        let weight=(1.-kept)*(1.-still)*select(1.-further,further,i>1)*smoothstep(0.,1.,1.-abs(2.*phase-1.));
        if weight<=0.002 { continue; }
        let gone=(phase-0.5)*period;
        sum+=weight*foam_at(w.p.xz-w.flow*gone+7.3*f32(i%2)+3.1*step,share,w.steps-gone*w.runs,calm,0.);
    }
    return sum;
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
