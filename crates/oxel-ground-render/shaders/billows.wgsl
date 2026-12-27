// Clouds on the way to the eye. A ray goes through the box of `deck.wgsl` and gathers
// what drops send its way: light of the sun that turned once, many times or never,
// light of the sky from above and of the land from below. The cells are 100 m wide.
// What is smaller comes from noise that eats into the edges, where the air mixes.

const BILLOWS_STEPS=400;
/// A ray gives up when so little gets through.
const BILLOWS_LEFT=0.015;
/// Width of the box in m. Every pattern in it repeats with it.
fn billows_wide()->f32 { return 1./frame.deck[0].z; }
// What a player may turn is in `CloudLook` in `deck.rs`.
/// So far away a pixel is as wide as a cell, m, and from there on a ray goes through copies of
/// the clouds with wider ones.
const BILLOWS_WIDE=7e4;
/// `left` steps have to last to the end of the ray.
fn billows_step(t:f32, end:f32, left:i32)->f32 {
    let share=max(frame.deck[9].w,log(max(end/max(t,1000.),1.))/f32(left));
    return max(frame.deck[9].z,share*t);
}
/// How far bulges stand out, around 0: round heaps with creases between them, from
/// `count` sizes of 400 m and less. Smaller ones than `least` would only flicker. `how`
/// the air moves, 0.1 to 1, tells whether they are bulges of air that shoots up or wisps
/// of air that sinks and dries. Below `few` or above `many` nobody cares by how much.
fn billows_bulges(place:vec3f, high:f32, least:f32, count:i32, how:f32, few:f32, many:f32)->f32 {
    let wisps=frame.deck[12].x*(1.-smoothstep(0.1,0.55,how));
    // The least and the most that one of them can be. The noise is in deviations, and the
    // few places beyond 2.5 count as that.
    let ends=mix(vec2f(-1.,2.125),vec2f(-2.125,1.),wisps);
    let finer=deck_finer();
    // Shares of all, which are 1 together.
    var weight=select((1.-finer)/(1.-pow(finer,f32(count))),1./f32(count),finer>0.999);
    let q=vec3f(place.xy*billows_wide(),high);
    var sum=0.;
    var left=1.;
    // One period of it is as wide as the box, so its edges fit.
    var size=400.;
    for(var i=0;i<count;i++) {
        let shows=smoothstep(0.7*least,1.6*least,size);
        // This one is too small, and so are all that follow.
        if shows<=0. || sum+left*ends.y<=few || sum+left*ends.x>=many { break; }
        let period=32.*size;
        // Small ones rise and turn over.
        let at=q/period-vec3f(0.,0.,frame.deck[3].z*f32(i));
        let n=textureSampleLevel(noise_volume,pack_sampler,at+vec3f(0.37,0.11,0.73)*f32(i),0.).w;
        let bulge=1.25*min(abs(n),2.5)-1.;
        sum+=weight*shows*mix(bulge,-bulge,wisps);
        left-=weight;
        size*=0.5;
        weight*=finer;
    }
    return sum;
}
/// What a place takes out of a ray, 1/m, where the cells around it have `thick`.
fn billows_thick(thick:f32, place:vec3f, high:f32, least:f32, count:i32, how:f32)->f32 {
    let full=thick*deck_full();
    if full<=0.02 { return 0.; }
    // Deep within and far out the bulges change nothing.
    let base=deck_crisp()*full-deck_trims();
    let ragged=max(deck_ragged(),1e-3);
    let bulges=billows_bulges(place,high,least,count,how,-base/ragged,(1.-base)/ragged);
    return deck_dense()*saturate(base+ragged*bulges)*smoothstep(0.02,0.2,full);
}
/// What the wakes of engines do at a place on a ray. `groups` are those that it passes, one
/// bit for each.
struct Trail {
    dries:vec2f,  // water that is dried up in a cloud and beside one, kg/m3
    away:f32,     // no puff is nearer than this, m
}
/// Its edge is where eddies of 100 and 50 m tear it to: so many times as far from its middle.
fn trail_torn(place:vec3f, high:f32)->f32 {
    let q=vec3f(place.xy*billows_wide(),high)*(1./3200.);
    let wide=textureSampleLevel(noise_volume,pack_sampler,q+vec3f(0.61,0.27,0.),0.).w;
    let fine=textureSampleLevel(noise_volume,pack_sampler,2.*q+vec3f(0.13,0.79,0.),0.).w;
    return clamp(1.+0.3*wide+0.2*fine,0.4,1.9);
}
fn trail_at(groups:u32, p:vec3f, torn:f32)->Trail {
    var out=Trail(vec2f(0.),1e6);
    let count=u32(frame.deck[12].y);
    var left=groups;
    for(var n=0u;n<16u;n++) {
        if left==0u { break; }
        let group=firstTrailingBit(left);
        left&=left-1u;
        let ball=frame.trail_groups[group];
        let to_ball=distance(p,ball.xyz)-ball.w;
        // Steps that get ever smaller would never come to the ball.
        if to_ball>0. { out.away=min(out.away,max(to_ball,15.)); continue; }
        for(var i=8u*group;i<min(8u*group+8u,count);i++) {
            let a=frame.trail_puffs[2u*i];
            let has=frame.trail_puffs[2u*i+1u];
            var b=a;
            var other=has;
            if has.z>0. && i+1u<count { b=frame.trail_puffs[2u*i+2u]; other=frame.trail_puffs[2u*i+3u]; }
            let way=b.xyz-a.xyz;
            let s=saturate(dot(p-a.xyz,way)/max(dot(way,way),1.));
            let wide=mix(a.w,b.w,s);
            let far=distance(p,a.xyz+way*s);
            out.away=min(out.away,max(max(0.3*wide,4.),0.7*(far-1.9*wide)));
            // Most in the middle, and next to nothing at twice the radius.
            let out_there=far/wide*torn;
            let share=exp(-out_there*out_there);
            let dries=mix(has.xy,other.xy,s)*share;
            out.dries=select(out.dries,dries,abs(dries)>abs(out.dries));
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
/// The clouds on a ray that ends at `end`. `dice` is a number of its own for each pixel.
fn billows_dry(ray:vec3f, end:f32, dice:f32)->Billows {
    var out=Billows(vec3f(0.),1.,1e9);
    if frame.deck[2].w<=0. { return out; }
    var span=deck_span(frame.deck[0].w,ray);
    span.y=min(span.y,min(end,deck_far()));
    if span.x>=span.y || deck_ends(span.x)<=0. { return out; }
    let sun=frame.solar.xyz;
    let turns=deck_turns(dot(ray,sun));
    // Light on a cloud from all sides, for each unit of what it takes.
    let above=frame.deck[5].rgb*(0.318309886*deck_sky());
    let below=frame.deck[6].rgb*0.318309886;
    var t=span.x;
    var seen=0.;
    var far=0.;
    var first=true;
    // What the last sample took, and how far back it is. So each part of the way counts by
    // the mean of its ends, and nobody sees where its steps begin.
    var was=0.;
    var since=0.;
    // So many short steps are left, behind the place where a cloud begins.
    var slow=0;
    // Where it is near the wakes of engines.
    var groups=0u;
    var wakes=vec2f(1e9,0.);
    let here=vec3f(0.,frame.deck[0].w,0.);
    let count=u32(frame.deck[12].y);
    for(var i=0u;i<16u && i*8u<count;i++) {
        let ball=frame.trail_groups[i];
        let to=ball.xyz-here;
        let along=dot(to,ray);
        let half=ball.w*ball.w-dot(to,to)+along*along;
        if half<=0. || along+sqrt(half)<=0. { continue; }
        groups|=1u<<i;
        wakes=vec2f(min(wakes.x,along-sqrt(half)),max(wakes.y,along+sqrt(half)));
    }
    for(var i=0;i<BILLOWS_STEPS;i++) {
        if t>=span.y || out.through<BILLOWS_LEFT { break; }
        var fine=billows_step(t,span.y,BILLOWS_STEPS-i);
        if slow>0 { fine*=0.25; slow-=1; }
        if first { t+=dice*fine; first=false; }
        let high=deck_height(frame.deck[0].w,ray,t);
        let place=deck_place(ray.xz*t,high);
        let quilt=quilt_at(ray.xz*t,high);
        if t>BILLOWS_WIDE*(1.+0.4*dice) {
            // Each cell counts for the step around it, and some are in any cloud.
            fine=min(fine,0.125*(span.y-span.x));
            let some=deck_wide_at(quilt,place,clamp(log2(2.*t/BILLOWS_WIDE),1.,DECK_COPY));
            was=0.;
            since=0.;
            t+=fine;
            if some.r<1e-4 { continue; }
            let depths=some.gb/some.r;
            let passes=exp(-deck_lumpy(some.r)*deck_ends(t)*fine);
            let weight=out.through*(1.-passes);
            out.light+=weight*(frame.deck[4].rgb*deck_sunlit(turns,depths.x)
                +above/(1.+0.3*depths.y)+below*0.25);
            far+=weight*t;
            seen+=weight;
            out.through*=passes;
            continue;
        }
        var cell=deck_at(quilt,place);
        let near=groups!=0u && t>=wakes.x && t<=wakes.y;
        var trail=Trail(vec2f(0.),1e6);
        if near {
            trail=trail_at(groups,vec3f(ray.x*t,high,ray.z*t),trail_torn(place,high));
            fine=min(fine,trail.away);
            if cell.r>0. { cell.r=trail_thick(trail_water(cell.r)-trail.dries.x); }
        }
        // Empty for two cells around.
        if cell.a<=0.01 && trail.dries.y>=-1e-6 {
            var next=t+min(max(140.,2.*fine),trail.away);
            if t<wakes.x { next=min(next,max(wakes.x,t+1.)); }
            t=next;
            was=0.;
            since=0.;
            continue;
        }
        var thick=billows_thick(cell.r,place,high,0.7*fine,7,cell.a);
        if trail.dries.y<-1e-6 && cell.r<=0. {
            let torn=billows_bulges(place,high,0.7*fine,5,0.1,-1.25,4.);
            thick=trail_thick(-trail.dries.y)*saturate(1.+0.8*torn);
        }
        thick*=deck_ends(t);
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
            let step_sun=vec2f(35.,110.);
            var depth=0.;
            for(var k=0;k<2;k++) {
                let away=step_sun[k];
                let up=high+sun.y*away;
                let there=deck_place(ray.xz*t+sun.xz*away,up);
                var full=deck_at(quilt,there).r;
                if near && full>0. {
                    let at=vec3f(ray.x*t+sun.x*away,up,ray.z*t+sun.z*away);
                    full=trail_thick(trail_water(full)-trail_at(groups,at,trail_torn(there,up)).dries.x);
                }
                depth+=billows_thick(full,there,up,max(25.,fine),4,cell.a)*(0.8*away+10.);
            }
            let beyond=deck_at(quilt,deck_place(ray.xz*t+sun.xz*190.,high+sun.y*190.));
            depth+=beyond.g;
            // Creases between the bulges see less of the sky.
            let open=1./((1.+0.3*cell.b)*(1.+deck_creases()*saturate(cell.r*deck_full())));
            let deep=max(high-frame.deck[3].x,0.);
            let sent=frame.deck[4].rgb*deck_sunlit(turns,depth)
                +above*open+below*(0.55*exp(-deep/350.)+0.08);
            let passes=exp(-takes);
            let weight=out.through*(1.-passes);
            out.light+=weight*sent;
            far+=weight*t;
            seen+=weight;
            out.through*=passes;
        }
        t+=fine;
    }
    if seen<=0. { return out; }
    // The ray gave up there. What is left of it would show the sun, and is cloud as well.
    let ends=max(out.through-BILLOWS_LEFT,0.)/(1.-BILLOWS_LEFT);
    out.light*=(1.-ends)/(1.-out.through);
    out.through=ends;
    far/=seen;
    out.far=far;
    let clear=deck_clear(frame.deck[0].w,ray,far);
    out.light=out.light*clear+style_sky(vec3f(ray.x,max(ray.y,0.02),ray.z))*((1.-clear)*(1.-out.through));
    return out;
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
fn billows_on(ray:vec3f, end:f32, dice:f32)->Billows {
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
        let all=rain_at(quilt,place);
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
/// Before the sky, half as fine as the picture.
@fragment fn billows_fs(f:Fullscreen)->@location(0) vec4f {
    let ray=normalize(unproject(f.uv,0.001)-frame.eye.xyz);
    let clouds=billows_on(ray,deck_far(),pixel_dice(f.clip.xy));
    return vec4f(clouds.light,clouds.through);
}
/// Before whatever stands or lies in them or beyond them.
@fragment fn billows_over_fs(f:Fullscreen)->@location(0) vec4f {
    let depth=behind_depth(f.uv);
    if depth<=0. { discard; }
    let to=unproject(f.uv,depth)-frame.eye.xyz;
    let far=length(to);
    let ray=to/far;
    let clouds=billows_on(ray,far,pixel_dice(f.clip.xy));
    // What a look makes of them before black is what they send, and before white it tells
    // how much they let through.
    let drawn=vec4f(clouds.light,clouds.through);
    let black=style_clouds(ray,vec3f(0.),drawn);
    let white=style_clouds(ray,vec3f(1.),drawn);
    return vec4f(black,saturate(dot(white-black,vec3f(1./3.))));
}
