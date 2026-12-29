// Clouds on the way to the eye. A ray goes through the box of `deck.wgsl` and gathers
// what drops send its way: light of the sun that turned once, many times or never,
// light of the sky from above and of the land from below. The cells are 100 m wide.
// What is smaller comes from noise that eats into the edges, where the air mixes.

@group(3) @binding(0) var cloud_cells: texture_3d<f32>;
@group(3) @binding(1) var cloud_rain: texture_3d<f32>;

const BILLOWS_STEPS=400;
/// A ray gives up when so little gets through.
const BILLOWS_LEFT=0.015;
/// Width of the convection volume in m.
fn billows_wide()->f32 { return 1./frame.deck[0].z; }
// What a player may turn is in `CloudLook` in `deck.rs`.
/// So far away a pixel is as wide as a cell, m, and from there on a ray goes through copies of
/// the clouds with wider ones.
const BILLOWS_WIDE=7e4;
/// `left` steps have to last to the end of the ray.
fn billows_step(t:f32, end:f32, left:i32)->f32 {
    // Above full HD trade some samples along each ray for the extra
    // rays across a cloud. The entry search still takes quarter steps.
    let spacing=clamp(sqrt(frame.viewport.x*frame.viewport.y/2073600.),1.,1.8);
    let share=max(spacing*frame.deck[9].w,log(max(end/max(t,1000.),1.))/f32(left));
    return max(spacing*frame.deck[9].z,share*t);
}
const RELIEF_LIMIT=1.5;
/// A pair of octaves at each fetch, 400 m down to 12.5 m. Keep the
/// displacement of a broad lobe below the width of the mixing layer.
/// Otherwise the cutoff in liquid water makes a smooth skin over it.
fn billows_bulges(place:vec3f, high:f32, least:f32, how:f32)->f32 {
    let wide=billows_wide();
    var p=vec3f(place.xy,high/wide);
    if frame.deck[15].z<0. {
        // The edge noise used to repeat four times inside the convection
        // volume. Turn it on the wind map, with whole cycles at the wrap.
        let xy=(frame.deck[15].xy+(place.xy-frame.deck[0].xy)*(wide/800.))/512.;
        p=vec3f((127.*xy+11.*vec2f(-xy.y,xy.x))*0.25,p.z);
    }
    let top=smoothstep(frame.deck[1].w,frame.deck[1].w+500.,high);
    let wisps=frame.deck[12].x*(1.-smoothstep(0.1,0.55,how))*(1.-0.8*top);
    let finer=deck_finer();
    var size=wide/32.;
    var weight=1.;
    var relief=0.;
    for(var i=0;i<3;i++) {
        if size<=0.65*least { break; }
        let drift=vec3f(0.27,0.53,0.19-frame.deck[3].z)*f32(i+1);
        let q=p*(4.*exp2(2.*f32(i)))+drift;
        let pair=textureSampleLevel(cloud_cells,pack_sampler,q,max(log2(6.*least/size),0.));
        let shows=smoothstep(vec2f(0.65),vec2f(1.6),vec2f(size,0.5*size)/least);
        let round=mix(pair.g,pair.b,wisps)-128./255.;
        let small=pair.a-128./255.;
        relief+=weight*dot(shows,vec2f(round,finer*small));
        size*=0.25;
        weight*=finer*finer;
    }
    return clamp(relief*mix(1.6,2.1,top),-RELIEF_LIMIT,RELIEF_LIMIT);
}
/// What a place takes out of a ray, 1/m, where the cells around it have `thick`.
fn billows_thick(thick:f32, place:vec3f, high:f32, least:f32, how:f32)->f32 {
    let full=thick*deck_full();
    if full<=0.02 { return 0.; }
    let base=deck_crisp()*full-deck_trims();
    let ragged=deck_ragged();
    if base<=-RELIEF_LIMIT*ragged { return 0.; }
    let dense=deck_dense()*smoothstep(0.02,0.2,full);
    if base>=1.+RELIEF_LIMIT*ragged { return dense; }
    if ragged==0. { return dense*saturate(base); }
    let bulges=billows_bulges(place,high,least,how);
    return dense*saturate(base+ragged*bulges);
}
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
/// The water behind a number of `Billows::thick`, kg/m3, and the number behind water.
fn trail_water(thick:f32)->f32 { return pow(max(thick,0.)/11.2,1.5); }
fn trail_thick(water:f32)->f32 { return 11.2*pow(max(water,0.),2./3.); }

struct Billows {
    light:vec3f,  // of clouds, and of the air before them
    through:f32,  // share of what lies behind them that gets to the eye
    far:f32,      // how far away they are, m
}
// Fade each contribution where it lies. A bank leaving the far edge
// must not change the weight or depth of a cloud in front of it.
fn billows_weight(through:f32,passes:f32,t:f32)->f32 {
    let taken=through-max(through*passes,BILLOWS_LEFT);
    return taken*cloud_volume(t)/(1.-BILLOWS_LEFT);
}
/// When looking down on a whole column, the forecast gives its
/// coverage and incident light. The march resolves holes and folds
/// inside that footprint. Do not put a second cloud under the first.
fn bank_resolved(ray:vec3f, end:f32, heaps:Billows, face:f32, sunlit:f32)->Billows {
    let chart=bank_share(ray);
    if chart<=0. { return heaps; }
    let t=bank_range(ray);
    if t<=0. || t>=end { return heaps; }
    let weight=cloud_volume(t);
    let up=bank_up(ray,t);
    let bank=bank_column(frame.eye.xyz+ray*t,up,2.);
    let seen=1.-heaps.through;
    let detail=1.-smoothstep(9e3,6.2e4,t);
    // The march already includes its share of the transition. Its
    // gaps cut through the thinner edges before the core of a bank.
    let wet=saturate(seen/max(weight,1e-5));
    let holes=detail*mix(1.,0.38,smoothstep(0.16,0.74,bank.y));
    let near=1.-smoothstep(1.4e4,3.8e4,t);
    let cover=weight*bank.x*mix(1.,wet,holes);
    let cut=cover*bank_cut(bank.y);
    let local=(1.-chart)*seen;
    let blocked=chart*cut+local;
    if blocked<=1e-6 { return Billows(vec3f(0.),1.,1e9); }
    if cut<=0. { return Billows((1.-chart)*heaps.light,1.-local,heaps.far); }
    let c=dot(up,frame.sun.xyz);
    let beam=GLOBE_SUN*globe_sunlight(bank.z,c)*max(c,0.);
    let white=bank_white(c,bank.z);
    let sky=globe_daylight(c);
    // Use the contrast of the resolved towers before atmospheric haze.
    // Thin edges do not receive the full contrast of an opaque face.
    let crest=smoothstep(0.1,0.85,wet);
    // Most faces point away from the beam. Deepening every shadow
    // would make a whole bank go dark as the eye approaches it.
    let relief=clamp(0.72*(face+0.5),0.,0.24);
    let core_bank=detail*smoothstep(0.16,0.74,bank.y);
    let gap_shade=mix(1.,0.72+0.28*crest,core_bank);
    let folds=(1.+detail*crest*(0.85*face+near*relief+0.08))*gap_shade;
    // The folds already carry the brightness of the resolved cloud.
    // At grazing incidence let the lit faces see the reddened beam
    // and the lee see blue sky. Keep gaps between nearby towers in
    // sky shade instead of popping back to the bright sunlit deck.
    let grazing=smoothstep(0.,0.08,c)*(1.-smoothstep(0.24,0.54,c));
    let trough=mix(1.,crest,core_bank);
    let direct=mix(bank.w*trough,sunlit,crest*detail);
    let incident=beam*direct+sky;
    let level=beam+sky;
    let balanced=incident*sqrt(level.g/max(incident.g,1e-6));
    let sent=bank.y*0.318309886*mix(white*level,balanced,grazing*weight);
    globe_below=vec4f(bank.y*white,smoothstep(0.,0.3,-dot(ray,up)));
    let air=globe_air(ray,min(deck_pass(frame.deck[0].w,ray,0.).x,end));
    globe_below=vec4f(0.);
    let light=cover*sent*folds*air.through+cut*air.light;
    let depth=mix(heaps.far,t,chart*cut/blocked);
    return Billows(mix(heaps.light,light,chart),1.-blocked,depth);
}
/// Only recessed patches inside the dense cloud core (positive base density)
/// are shaded as creases. Outer wisps protruding past the rim stay bright.
fn billows_recess(full:f32, fill:f32, t:f32)->f32 {
    let core=saturate(deck_crisp()*full-deck_trims());
    return core*(1.-fill)*(1.-smoothstep(3e4,BILLOWS_WIDE,t));
}
/// The clouds on a ray that ends at `end`. `dice` is a number of its own for each pixel.
fn billows_dry(ray:vec3f, end:f32, dice:f32)->Billows {
    var out=Billows(vec3f(0.),1.,1e9);
    if frame.deck[2].w<=0. { return out; }
    var span=deck_span(frame.deck[0].w,ray);
    let trail_bounds=trail_bounds_on(ray);
    let groups=trail_bounds.groups;
    let wakes=trail_bounds.span;
    if groups!=0u && wakes.x<end {
        // Smoke may be far below the first cloud. Only a ray passing
        // through the plume needs to visit that part of the atmosphere.
        if span.x>=span.y { span=wakes; }
        else { span=vec2f(min(span.x,wakes.x),max(span.y,wakes.y)); }
        span.x=max(0.,span.x);
    }
    span.y=min(span.y,min(end,deck_far()));
    if cloud_planet()>=1. { span.y=min(span.y,CLOUD_TEXTURE_RANGE); }
    if span.x>=span.y || cloud_volume(span.x)<=0. { return out; }
    let sun=frame.solar.xyz;
    let turns=deck_turns(dot(ray,sun));
    // Light on a cloud from all sides, for each unit of what it takes.
    let above=frame.deck[5].rgb*(0.318309886*deck_sky());
    let below=frame.deck[6].rgb*0.318309886;
    var t=span.x;
    var seen=0.;
    var lit=0.;
    var far=0.;
    var first=true;
    // What the last sample took, and how far back it is. So each part of the way counts by
    // the mean of its ends, and nobody sees where its steps begin.
    var was=0.;
    var since=0.;
    // So many short steps are left, behind the place where a cloud begins.
    var slow=0;
    for(var i=0;i<BILLOWS_STEPS;i++) {
        if t>=span.y || out.through<=BILLOWS_LEFT { break; }
        var fine=billows_step(t,span.y,BILLOWS_STEPS-i);
        if slow>0 { fine*=0.25; slow-=1; }
        if first {
            // The first cloud step can span a whole narrow trail.
            let offset=dice*select(fine,min(fine,0.25),groups!=0u && t+fine>=wakes.x);
            t+=offset;
            since=offset;
            first=false;
        }
        let high=deck_height(frame.deck[0].w,ray,t);
        let place=deck_place(ray.xz*t,high);
        let quilt=quilt_at(ray.xz*t,high);
        if frame.deck[15].z<0. && quilt.much.x==0. && groups==0u {
            // All four columns in this bilinear footprint are empty.
            // The projection towards the sun changes with height. Bound
            // its speed even on a curved path, and stop at the next face.
            let sizes=frame.deck[14];
            let compass=deck_compass(ray.xz);
            let at=compass*t+sizes.xy*(sizes.z-high);
            let p=(frame.deck[15].xy-at*frame.deck[15].z)*0.5;
            let velocity=compass-sizes.xy*(ray.y+(1.-ray.y*ray.y)*t/DECK_EARTH);
            let margin=abs(sizes.xy)*(1.-ray.y*ray.y)*1600./DECK_EARTH;
            let next=(1.-fract(p))/max(velocity+margin,vec2f(1e-5));
            let prev=fract(p)/max(margin-velocity,vec2f(1e-5));
            let to=min(next,prev);
            t+=clamp(1600.*min(to.x,to.y),1.,1600.);
            was=0.;
            since=0.;
            continue;
        }
        if t>BILLOWS_WIDE*(1.+0.4*dice) {
            // Each cell counts for the step around it, and some are in any cloud.
            fine=min(fine,0.125*(span.y-span.x));
            let some=deck_wide_at(quilt,place,clamp(log2(2.*t/BILLOWS_WIDE),1.,DECK_COPY));
            let distance=t;
            was=0.;
            since=0.;
            t+=fine;
            if some.r<1e-4 { continue; }
            let depths=some.gb/some.r;
            let passes=exp(-deck_lumpy(some.r)*fine);
            let weight=billows_weight(out.through,passes,distance);
            let sunlight=deck_sunlit(turns,depths.x);
            lit+=weight*sunlight;
            out.light+=weight*(frame.deck[4].rgb*sunlight
                +above/(1.+0.3*depths.y)+below*0.25);
            far+=weight*distance;
            seen+=weight;
            out.through*=passes;
            continue;
        }
        var cell=deck_at(quilt,place);
        let near=groups!=0u && t>=wakes.x && t<=wakes.y;
        var trail=Trail(vec2f(0.),vec2f(0.),0.,1e6);
        if near {
            trail=trail_at(groups,vec3f(ray.x*t,high,ray.z*t),trail_torn(place,high));
            fine=min(fine,trail.away);
            if cell.r>0. { cell.r=trail_thick(trail_water(cell.r)-trail.dries.x); }
        }
        // Empty for two cells (200 m) around. Keep the skip within that
        // margin so wide steps at high resolution do not leap over thin rims.
        let haze=trail.haze.x+trail.haze.y;
        if cell.a<=0.01 && trail.dries.y>=-1e-6 && haze<=1e-6 {
            var next=t+min(max(140.,min(2.*fine,max(200.,fine))),trail.away);
            if t<wakes.x { next=min(next,max(wakes.x,t+1.)); }
            // Keep the last gap for the entry search. A compressed
            // region can reach the rim in a single empty step.
            since=select(0.,next-t,frame.deck[15].z<0.);
            t=next;
            was=0.;
            continue;
        }
        let foot=2.*frame.focus.w*frame.viewport.w*t;
        let scale=max(0.7*fine,foot);
        var thick=billows_thick(cell.r,place,high,scale,cell.a);
        if trail.dries.y<-1e-6 && cell.r<=0. {
            let torn=billows_bulges(place,high,scale,0.1);
            thick=trail_thick(-trail.dries.y)*clamp(1.+0.8*torn,0.2,1.);
        }
        let fill=saturate(thick/deck_dense());
        thick+=haze;
        if thick>1e-5 && was<=0. && since>0. && slow==0 {
            // Back to where it began.
            t-=0.75*since;
            since*=0.25;
            slow=6;
            continue;
        }
        let takes=0.5*(was+thick)*since;
        was=thick;
        since=fine;
        if takes>1e-5 {
            // The way to the sun: its bulges nearby, and all else from the cells.
            let step_sun=vec3f(16.,54.,128.);
            var depth=0.;
            for(var k=0;k<3;k++) {
                let away=step_sun[k];
                let up=high+sun.y*away;
                let there=deck_place(ray.xz*t+sun.xz*away,up);
                let neighbour=deck_at(quilt,there);
                var full=neighbour.r;
                if near && full>0. {
                    let at=vec3f(ray.x*t+sun.x*away,up,ray.z*t+sun.z*away);
                    full=trail_thick(trail_water(full)-trail_at(groups,at,trail_torn(there,up)).dries.x);
                }
                depth+=billows_thick(full,there,up,max(0.32*away,scale),neighbour.a)*vec3f(30.,56.,90.)[k];
            }
            let beyond=deck_at(quilt,deck_place(ray.xz*t+sun.xz*190.,high+sun.y*190.));
            depth+=beyond.g;
            let recess=billows_recess(cell.r*deck_full(),fill,t);
            let visible=1./(1.+deck_creases()*recess);
            let open=visible/(1.+0.55*cell.b);
            let deep=max(high-frame.deck[3].x,0.);
            let sunlight=deck_sunlit(turns,depth)*visible;
            var sent=frame.deck[4].rgb*sunlight
                +above*open+below*(0.33*exp(-deep/350.)+0.06);
            if haze>0. {
                // Dry grains attenuate with the droplets but return less
                // light. Coarse sand scatters more red than blue.
                let tint=(trail.haze.x*vec3f(0.11,0.112,0.118)
                         +trail.haze.y*vec3f(0.25,0.18,0.105))/haze;
                let shaft=frame.deck[4].rgb*deck_sunlit(turns,depth+trail.shade);
                let diffuse=(above+0.25*below)/(1.+0.45*trail.shade);
                sent=mix(sent,tint*(shaft+diffuse),haze/thick);
            }
            let passes=exp(-takes);
            let weight=billows_weight(out.through,passes,t);
            lit+=weight*sunlight;
            out.light+=weight*sent;
            far+=weight*t;
            seen+=weight;
            out.through*=passes;
        }
        t+=fine;
    }
    if seen<=0. { return bank_resolved(ray,end,Billows(vec3f(0.),1.,1e9),0.,0.); }
    let reference=deck_sunlit(turns,1.);
    let mean=seen*(above.g+frame.deck[4].g*reference);
    let face=(out.light.g-mean)/max(out.light.g+mean,1e-6);
    far/=seen;
    out.through=1.-saturate(seen);
    out.far=far;
    let clear=deck_clear(frame.deck[0].w,ray,far);
    out.light=out.light*clear+style_sky(vec3f(ray.x,max(ray.y,0.02),ray.z))*((1.-clear)*(1.-out.through));
    // The march weights the direct term by how many drops are seen.
    // Compare it with the same phase function at unit optical depth.
    let sunlit=min(2.,lit/max(seen*reference,1e-6));
    return bank_resolved(ray,end,out,face,sunlit);
}

const RAIN_STEPS=32;
/// The end of rain, m. Farther away it is one with the haze.
const RAIN_FAR=5e4;
/// What rain takes out of a ray at a place, 1/m.
fn rain_at(quilt:Quilt, place:vec3f)->f32 {
    var all=0.;
    for(var i=0;i<3;i++) {
        let share=quilt.shares[i]*quilt.much.x;
        if share<=0. { continue; }
        let r=textureSampleLevel(cloud_rain,pack_sampler,place+vec3f(quilt.moved[i],0.),0.).r;
        all+=share*r*r;
    }
    return 6e-3*all;
}
/// Sunlight that drops send back after they mirrored it once or twice within, by the angle
/// from the point across from the sun, in degrees (Descartes 1637). No ray turns by less
/// than at the bow, so there they crowd, and the sky within is brighter than the one
/// outside. The sun is half a degree wide.
fn rain_bow(angle:f32)->vec3f {
    let first=vec3f(42.3,41.6,40.7)-angle;
    let second=angle-vec3f(50.4,51.6,53.2);
    let near=smoothstep(vec3f(-0.35),vec3f(0.35),first)/sqrt(max(first,vec3f(0.))+0.35);
    let wide=smoothstep(vec3f(-0.4),vec3f(0.4),second)/sqrt(max(second,vec3f(0.))+0.6);
    return 0.055*near*smoothstep(0.,30.,angle)+0.018*wide*(1.-smoothstep(60.,90.,angle));
}
/// The same ray through the rain below the clouds.
fn billows_rain(ray:vec3f, end:f32, dice:f32)->Billows {
    let clouds=billows_dry(ray,end,dice);
    if frame.deck[4].w<=0. { return clouds; }
    let here=frame.deck[0].w;
    let top=deck_pass(here,ray,frame.deck[3].y);
    var begins=0.;
    var to=min(min(end,RAIN_FAR),top.y);
    if here>=frame.deck[3].y {
        if top.x<=0. { return clouds; }
        begins=top.x;
    }
    if begins>=to { return clouds; }
    // A shower belongs to the bank above it. Seen from above, the
    // local rain used to show through clear gaps in the weather map.
    // Hand it over with the same column. From below, where drops
    // can drift across the line of sight, keep the whole rain field.
    let shower=mix(1.,smoothstep(0.,0.25,1.-clouds.through),bank_share(ray));
    if shower<=0. { return clouds; }
    let c=dot(ray,frame.solar.xyz);
    let bow=rain_bow(degrees(acos(clamp(-c,-1.,1.))));
    // Of the rain alone.
    var light=vec3f(0.);
    var seen=0.;
    var far=0.;
    var arcs=vec3f(0.);
    // Of all that is before a place on the ray, and before the clouds. The haze has the
    // rain that falls at the eye everywhere, but the bow is made of it, too.
    var through=1.;
    var before=1.;
    var clean=1.;
    var met=false;
    var t=begins;
    for(var i=0;i<RAIN_STEPS && t<to && through>0.02;i++) {
        // Finer nearby, and they last to the end.
        let left=f32(RAIN_STEPS-i);
        var each=max(max(150.,0.04*t),min(t*(pow(to/max(t,1.),1./left)-1.),(to-t)/left));
        each=min(each,to-t);
        if !met && t+each>=clouds.far { each=max(clouds.far-t,1.); }
        let middle=t+dice*each;
        let high=deck_height(here,ray,middle);
        if high<0. { break; }
        let place=deck_place(ray.xz*middle,high);
        let quilt=quilt_at(ray.xz*middle,high);
        let all=shower*rain_at(quilt,place);
        if all>1e-6 {
            let cell=deck_at(quilt,place);
            let sun=exp(-cell.g);
            // Drops send most of the light on nearly the way it came.
            let sent=frame.deck[4].rgb*(deck_turn(c,0.8)*sun+0.05/(1.+deck_deepens()*cell.g))
                +(frame.deck[5].rgb*deck_sky()/(1.+0.3*cell.b)+frame.deck[6].rgb)*0.159154943;
            let passes=exp(-max(all-frame.deck[5].w,0.)*each);
            let weight=through*(1.-passes);
            light+=weight*sent;
            far+=weight*middle;
            seen+=weight;
            through*=passes;
            let whole=exp(-all*each);
            arcs+=(clean*(1.-whole)*sun)*deck_clear(here,ray,middle);
            clean*=whole;
        }
        t+=each;
        if !met && t>=clouds.far {
            met=true;
            before=through;
            through*=clouds.through;
            clean*=clouds.through;
        }
    }
    if !met {
        before=through;
        through*=clouds.through;
    }
    if seen>0. {
        far/=seen;
        let clear=deck_clear(here,ray,far);
        light=light*clear+style_sky(vec3f(ray.x,max(ray.y,0.02),ray.z))*((1.-clear)*seen);
    } else {
        far=1e9;
    }
    light+=arcs*frame.deck[4].rgb*bow;
    return Billows(clouds.light*before+light,through,min(clouds.far,far));
}
/// Thin ice crystals at the jet level. Their long veils follow the weather fronts.
fn ice_light(ray:vec3f, begins:f32, to:f32)->Billows {
    let none=Billows(vec3f(0.),1.,1e9);
    if to<=begins { return none; }
    let far=0.5*(begins+to);
    let radius=frame.globe.x+frame.globe.y;
    let up=normalize(ray*far+vec3f(0.,radius,0.));
    let q=rotate_frame(up,vec4f(-frame.planet.xyz,frame.planet.w));
    let at=shroud_place(q);
    let ice=mix(textureSampleLevel(cloud_shroud,pack_sampler,at,2,0.).rg,
        textureSampleLevel(cloud_shroud,pack_sampler,at,3,0.).rg,frame.deck[12].w);
    if ice.r<0.06 || ice.g<0.004 { return none; }
    let pixel=0.89*frame.viewport.w*frame.focus.w*far/max(abs(dot(ray,up)),0.13);
    let grain=q*vec3f(0.22,0.22,1.)*(frame.globe.x/96000.);
    let blur=max(log2(max(pixel/750.,1.)),0.);
    let broad=textureSampleLevel(noise_volume,pack_sampler,grain,blur);
    let streak=textureSampleLevel(noise_volume,pack_sampler,grain*2.7+0.055*broad.xyz,blur+1.43).w;
    let shows=1.-smoothstep(vec2f(1000.,400.),vec2f(3500.,1350.),vec2f(pixel));
    let noise=dot(clamp(vec2f(broad.w,streak),vec2f(-2.5),vec2f(2.5)),shows*vec2f(0.7,0.3));
    let cloud=noise+6.*ice.r-3.;
    let filled=smoothstep(-0.08,0.85,cloud);
    let depth=filled*ice.g*frame.deck[6].w*min((to-begins)/1000.,4.);
    if depth<=0.001 { return none; }
    let sun_up=dot(up,frame.solar.xyz);
    let gain=mix(frame.gains.w,1.,frame.globe.w);
    let sun=gain*GLOBE_SUN*globe_sunlight(9000.,sun_up);
    let forward=deck_turn(dot(ray,frame.solar.xyz),0.67);
    let sky=mix(frame.ambient.rgb,globe_daylight(sun_up),frame.globe.w);
    let sent=sun*(0.6*forward+0.065)+0.12*sky;
    let through=exp(-depth);
    let clear=deck_clear(frame.globe.y,ray,far);
    let air=style_sky(vec3f(ray.x,max(ray.y,0.02),ray.z));
    return Billows(mix(air,sent,clear)*(1.-through),through,far);
}
fn billows_on(ray:vec3f, end:f32, dice:f32)->Billows {
    let wet=billows_rain(ray,end,dice);
    let span=ice_span(ray,end);
    let near=ice_light(ray,span.x,span.y);
    let far=ice_light(ray,span.z,span.w);
    var out=wet;
    if far.far<wet.far {
        out=Billows(far.light+far.through*wet.light,far.through*wet.through,far.far);
    } else {
        out=Billows(wet.light+wet.through*far.light,wet.through*far.through,wet.far);
    }
    if near.far<out.far {
        return Billows(near.light+near.through*out.light,near.through*out.through,near.far);
    }
    return Billows(out.light+out.through*near.light,out.through*near.through,out.far);
}
/// Temporal reprojection and depth-aware entry points.
struct CloudReproj {
    drift_and_over: vec4f, // world wind drift (x, 0, z), over_land flag in w
    state: vec4f,          // beat, valid, change_boost, camera turn angle (rad)
    half_size: vec4f,      // half-res dimensions (w, h, 1/w, 1/h)
    quarter_size: vec4f,   // quarter-res dimensions (w, h, 1/w, 1/h)
}
@group(1) @binding(0) var cloud_depth: texture_2d<f32>;
@group(1) @binding(1) var<uniform> cloud_reproj: CloudReproj;
@group(2) @binding(0) var cloud_land_depth: texture_depth_2d;

const BILLOWS_SUB = array<vec2i, 4>(vec2i(0, 0), vec2i(1, 1), vec2i(1, 0), vec2i(0, 1));

struct BillowsOut {
    @location(0) color: vec4f,
    @location(1) info: vec4f,
}

fn billows_end_dist(uv: vec2f, z: f32) -> f32 {
    if z <= 0. { return cloud_limit(); }
    return min(length(unproject(uv, z) - frame.eye.xyz), cloud_limit());
}

fn billows_encode_km(z: f32, dist: f32) -> f32 {
    if z <= 0. { return -1.; }
    return clamp(dist * 0.001, 1e-4, 60000.);
}

fn billows_can_hit(ray: vec3f, z: f32, end_dist: f32, over_land: bool) -> bool {
    if z > 0. && !over_land { return false; }
    let ice=ice_span(ray,end_dist);
    if ice.x<ice.y || ice.z<ice.w { return true; }
    if frame.deck[2].w <= 0. { return false; }
    let here = frame.deck[0].w;
    if frame.deck[4].w > 0. {
        let top = deck_pass(here, ray, frame.deck[3].y);
        let begins = select(0., top.x, here >= frame.deck[3].y);
        let to = min(min(end_dist, RAIN_FAR), top.y);
        if (here < frame.deck[3].y || top.x > 0.) && begins < to { return true; }
    }
    let span = deck_span(here, ray);
    let end = min(span.y, min(end_dist, deck_far()));
    if span.x < end && cloud_volume(span.x) > 0. { return true; }
    return trail_bounds_on(ray).span.x < min(end_dist, deck_far());
}

fn billows_dice(h: vec2i, beat: u32) -> f32 {
    let visit = (beat >> 2u) & 63u;
    return fract(pixel_dice(vec2f(h)) + 0.61803399 * f32(visit));
}

/// Quarter-resolution temporal march: marches 1 of 4 half-res sub-pixels per 2x2 block,
/// redirecting off occluded skipped sub-pixels so silhouettes always produce fresh sky samples.
@fragment fn billows_march_fs(f: Fullscreen) -> BillowsOut {
    let q = vec2i(f.clip.xy);
    let half_dim = vec2i(textureDimensions(cloud_depth));
    let half_max = half_dim - 1;
    let over_land = cloud_reproj.drift_and_over.w > 0.5;
    let beat = u32(cloud_reproj.state.x);
    let base_sub = beat & 3u;

    var pick = base_sub;
    var h = min(2 * q + BILLOWS_SUB[pick], half_max);
    var d = textureLoad(cloud_depth, h, 0);
    var uv = (vec2f(h) + 0.5) * cloud_reproj.half_size.zw;
    var ray = normalize(unproject(uv, 0.001) - frame.eye.xyz);
    var end_dist = billows_end_dist(uv, d.x);
    var hits = billows_can_hit(ray, d.x, end_dist, over_land);

    if !hits || (d.x>0. && frame.deck[4].w>0.) {
        for (var k = 1u; k < 4u; k++) {
            if hits && (d.x<=0. || frame.deck[4].w<=0.) { break; }
            let cand_pick = (base_sub + k) & 3u;
            let cand_h = min(2 * q + BILLOWS_SUB[cand_pick], half_max);
            let cand_d = textureLoad(cloud_depth, cand_h, 0);
            if hits && cand_d.x>0. { continue; }
            let cand_uv = (vec2f(cand_h) + 0.5) * cloud_reproj.half_size.zw;
            let cand_ray = normalize(unproject(cand_uv, 0.001) - frame.eye.xyz);
            let cand_dist = billows_end_dist(cand_uv, cand_d.x);
            if billows_can_hit(cand_ray, cand_d.x, cand_dist, over_land) {
                pick = cand_pick;
                h = cand_h;
                d = cand_d;
                uv = cand_uv;
                ray = cand_ray;
                end_dist = cand_dist;
                hits = true;
            }
        }
    }

    let end_km = billows_encode_km(d.x, end_dist);
    if !hits {
        return BillowsOut(vec4f(0., 0., 0., 1.), vec4f(end_km, -1., 0., f32(pick)));
    }
    let clouds = billows_on(ray, end_dist, billows_dice(h, beat));
    let far_km = select(-1., clamp(clouds.far * 0.001, 1e-4, 60000.), clouds.far < 5e5);
    return BillowsOut(vec4f(clouds.light, clouds.through), vec4f(end_km, far_km, 1., f32(pick)));
}

/// Full half-resolution march for frame 0, camera cuts, resize, or major weather/lighting jumps.
@fragment fn billows_full_fs(f: Fullscreen) -> BillowsOut {
    let h = vec2i(f.clip.xy);
    let d = textureLoad(cloud_depth, h, 0);
    let uv = (vec2f(h) + 0.5) * cloud_reproj.half_size.zw;
    let ray = normalize(unproject(uv, 0.001) - frame.eye.xyz);
    let over_land = cloud_reproj.drift_and_over.w > 0.5;
    let end_dist = billows_end_dist(uv, d.x);
    let end_km = billows_encode_km(d.x, end_dist);
    let edge = select(0., 1., (d.x <= 0. && d.y > 0.) || (d.x > 0. && d.y > d.x * 1.15));
    if !billows_can_hit(ray, d.x, end_dist, over_land) {
        return BillowsOut(vec4f(0., 0., 0., 1.), vec4f(end_km, -1., 0., edge));
    }
    let clouds = billows_on(ray, end_dist, pixel_dice(vec2f(h)));
    let far_km = select(-1., clamp(clouds.far * 0.001, 1e-4, 60000.), clouds.far < 5e5);
    return BillowsOut(vec4f(clouds.light, clouds.through), vec4f(end_km, far_km, 1., edge));
}

/// Depth-aware sky cloud upsample from the half-resolution cloud buffer, excluding solid cells
/// so occluded foreground objects never bleed across silhouettes.
fn billows_sky_at(uv: vec2f) -> vec4f {
    let dim = vec2i(textureDimensions(behind));
    let fcoord = uv * vec2f(dim) - 0.5;
    let base = vec2i(floor(fcoord));
    let frac = fcoord - floor(fcoord);
    let last = dim - 1;
    var sum = vec4f(0.);
    var w_sum = 0.;
    for (var k = 0; k < 4; k++) {
        let off = vec2i(k & 1, k >> 1);
        let cell = clamp(base + off, vec2i(0), last);
        let info = textureLoad(behind_clouds, cell, 0);
        if info.x < 0. && info.z > 0. {
            let b = mix(1. - frac, frac, vec2f(off));
            let w = b.x * b.y;
            sum += w * textureLoad(behind, cell, 0);
            w_sum += w;
        }
    }
    if w_sum > 1e-4 {
        return sum / w_sum;
    }
    return textureSampleLevel(behind, behind_sampler, uv, 0.);
}

/// Before whatever stands or lies in them or beyond them: depth-aware bilateral upsample
/// from the half-resolution cloud buffer with a wider 3x3 edge search and cloud-distance
/// gating on thin silhouettes, avoiding any duplicate full-resolution raymarch.
struct VeilSample {
    colour: vec4f,
    km: f32,
}
fn billows_over(f: Fullscreen) -> VeilSample {
    let depth = behind_depth(f.uv);
    if depth <= 0. { discard; }
    let to = unproject(f.uv, depth) - frame.eye.xyz;
    let far = length(to);
    let ray = to / max(far, 1e-6);
    let clamped_far = min(far, cloud_limit());
    if !billows_can_hit(ray, depth, clamped_far, true) { discard; }

    let full_dim=vec2i(textureDimensions(cloud_land_depth));
    let px=clamp(vec2i(f.clip.xy),vec2i(0),full_dim-1);
    let solid=textureLoad(cloud_land_depth,px,0);
    // Water and the outer planet can write a nearer depth after the cloud march.
    // Match the opaque surface that actually limited the stored ray.
    let marched_far=billows_end_dist(f.uv,select(depth,solid,solid>0.));
    let here_km = clamp(marched_far * 0.001, 1e-4, 60000.);
    var km = 0.;
    let dim = vec2i(textureDimensions(behind));
    let fcoord = f.uv * vec2f(dim) - 0.5;
    let base = vec2i(floor(fcoord));
    let frac = fcoord - floor(fcoord);
    let last = dim - 1;
    var sum = vec4f(0.);
    var w_sum = 0.;
    for (var k = 0; k < 4; k++) {
        let off = vec2i(k & 1, k >> 1);
        let cell = clamp(base + off, vec2i(0), last);
        let info = textureLoad(behind_clouds, cell, 0);
        if info.x > 0. {
            let tol = max(0.025, 0.10 * max(here_km, info.x));
            let gap = abs(here_km - info.x);
            if gap <= tol {
                let b = mix(1. - frac, frac, vec2f(off));
                let dw = exp(-3. * (gap / tol) * (gap / tol));
                let w = (b.x * b.y + 1e-3) * dw;
                km += w * max(info.y, 0.);
                sum += w * textureLoad(behind, cell, 0);
                w_sum += w;
            }
        }
    }
    var drawn = vec4f(0., 0., 0., 1.);
    if w_sum > 1e-3 {
        drawn = sum / w_sum;
        km /= w_sum;
    } else {
        // Widen to the 3x3 half-res neighborhood along depth discontinuities (mountain ridges,
        // foreground silhouettes) without re-marching.
        let center = clamp(vec2i(round(fcoord)), vec2i(0), last);
        var best_gap = 1e9;
        var found_solid = false;
        var sky_sum = vec4f(0.);
        var sky_far_sum = 0.;
        var sky_w = 0.;
        for (var dy = -1; dy <= 1; dy++) {
            for (var dx = -1; dx <= 1; dx++) {
                let cell = clamp(center + vec2i(dx, dy), vec2i(0), last);
                let info = textureLoad(behind_clouds, cell, 0);
                let tol = max(0.05, 0.20 * max(here_km, info.x));
                if info.x > 0. {
                    let gap = abs(here_km - info.x);
                    if gap <= tol && gap < best_gap {
                        best_gap = gap;
                        drawn = textureLoad(behind, cell, 0);
                        km = info.y;
                        found_solid = true;
                    }
                } else if info.y > 0. {
                    let c = textureLoad(behind, cell, 0);
                    let w = 1. / (1. + f32(dx * dx + dy * dy));
                    sky_sum += w * c;
                    sky_far_sum += w * info.y;
                    sky_w += w;
                }
            }
        }
        // Isolated 1-pixel thin feature surrounded only by sky cells: gate by cloud distance so
        // foreground branches stay clear while distant ridges behind clouds take the cloud veil.
        if !found_solid && sky_w > 0. {
            let cloud_km = sky_far_sum / sky_w;
            let behind_cloud = smoothstep(0.55 * cloud_km, 1.15 * cloud_km, here_km);
            if behind_cloud > 1e-3 {
                km = cloud_km;
                let sky_c = sky_sum / sky_w;
                drawn = vec4f(sky_c.rgb * behind_cloud, mix(1., sky_c.a, behind_cloud));
            }
        }
    }
    if drawn.a >= 0.9999 && dot(drawn.rgb, vec3f(1.)) <= 1e-6 { discard; }
    // Clip the optical depth to the surface now in view, without another march.
    if clamped_far<marched_far {
        let through=pow(max(drawn.a,1e-5),clamped_far/marched_far);
        drawn=vec4f(drawn.rgb*((1.-through)/max(1.-drawn.a,1e-5)),through);
    }
    // What a look makes of them before black is what they send, and before white it tells
    // how much they let through.
    let black = style_clouds(ray, vec3f(0.), drawn);
    let white = style_clouds(ray, vec3f(1.), drawn);
    return VeilSample(vec4f(black, saturate(dot(white - black, vec3f(1. / 3.)))), km);
}
@fragment fn billows_over_fs(f: Fullscreen) -> @location(0) vec4f {
    return billows_over(f).colour;
}
@fragment fn billows_motion_fs(f: Fullscreen) -> @location(0) vec2f {
    let cloud = billows_over(f);
    if cloud.colour.a > 0.5 { discard; }
    let ray = normalize(unproject(f.uv,0.001)-frame.eye.xyz);
    let p = frame.eye.xyz + ray*(1000.*cloud.km) - frame.cloud_drift.xyz;
    return motion_px(f.clip.xy, p, frame.cloud_drift.w>0. && cloud.km>0.);
}

/// Every reflective material sees the same clouds, including clouds behind
/// the camera. The subpixel sun is handled by the materials' own glints.
@fragment fn mirror_sky_fs(f:Fullscreen)->@location(0) vec4f {
    let q=2.*f.uv-1.;
    // Inverse of the lookup in sky_smeared. Keep every row in the
    // same moving coordinates, even as cloud and camera travel.
    let way=vec3f(0.5*(q.x+q.y),1.-max(abs(q.x),abs(q.y)),0.5*(q.x-q.y));
    let at=frame.mirror_origin;
    let ray=normalize(way-at.xyz*(way.y/max(at.w+at.y,100.)));
    let clouds=billows_on(ray,cloud_limit(),0.5);
    let sky=sky_between(ray);
    let open=select(1.,1.-deck_higher(),frame.deck[2].w>0.);
    let clear=sky+globe_stars(ray,sky)*open;
    let light=style_clouds(ray,clear,vec4f(clouds.light,clouds.through));
    return vec4f(light,1.);
}

@group(1) @binding(0) var mirror_level:texture_2d<f32>;
@group(1) @binding(1) var mirror_sampler:sampler;

/// Separable 1-3-3-1 filter. Its overlapping footprints leave no hard
/// boundaries between blocks of the broader paint reflections.
@fragment fn mirror_filter_fs(f:Fullscreen)->@location(0) vec4f {
    let d=vec2f(0.75)/vec2f(textureDimensions(mirror_level));
    let across=vec2f(d.x,-d.y);
    return 0.25*(textureSampleLevel(mirror_level,mirror_sampler,f.uv+d,0.)+
                 textureSampleLevel(mirror_level,mirror_sampler,f.uv-d,0.)+
                 textureSampleLevel(mirror_level,mirror_sampler,f.uv+across,0.)+
                 textureSampleLevel(mirror_level,mirror_sampler,f.uv-across,0.));
}
