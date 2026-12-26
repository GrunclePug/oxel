// Clouds on the way to the eye. A ray goes through the box of `deck.wgsl` and gathers
// what drops send its way: light of the sun that turned once, many times or never,
// light of the sky from above and of the land from below. The cells are 100 m wide.
// What is smaller comes from noise that eats into the edges, where the air mixes.

const BILLOWS_STEPS=400;
/// Width of the box in m. Every pattern in it repeats with it.
fn billows_wide()->f32 { return 1./frame.deck[0].z; }
// What a player may turn is in `CloudLook` in `deck.rs`.
/// Clouds are drawn so far away, m. The haze has them there.
fn billows_end()->f32 { return frame.deck[9].y; }
/// `left` steps have to last to the end of the ray.
fn billows_step(t:f32, end:f32, left:i32)->f32 {
    let share=max(frame.deck[9].w,log(max(end/max(t,1000.),1.))/f32(left));
    return max(frame.deck[9].z,share*t);
}
/// How far bulges stand out, around 0: round heaps with creases between them, from
/// `count` sizes of 400 m and less. Smaller ones than `least` would only flicker.
fn billows_bulges(place:vec3f, high:f32, least:f32, count:i32)->f32 {
    let q=vec3f(place.xy*billows_wide(),high);
    var sum=0.;
    var all=0.;
    // One period of it is as wide as the box, so its edges fit.
    var size=400.;
    var weight=1.;
    for(var i=0;i<count;i++) {
        let shows=weight*smoothstep(0.7*least,1.6*least,size);
        all+=weight;
        if shows>0. {
            let period=32.*size;
            // Small ones rise and turn over.
            let at=q/period-vec3f(0.,0.,frame.deck[3].z*f32(i));
            let n=textureSampleLevel(noise_volume,pack_sampler,at+vec3f(0.37,0.11,0.73)*f32(i),0.).w;
            sum+=shows*(1.25*abs(n)-1.);
        }
        size*=0.5;
        weight*=deck_finer();
    }
    return sum/all;
}
/// What a place takes out of a ray, 1/m, where the cells around it have `thick`.
fn billows_thick(thick:f32, place:vec3f, high:f32, least:f32, count:i32)->f32 {
    let full=thick*deck_full();
    if full<=0.02 { return 0.; }
    let bulges=billows_bulges(place,high,least,count);
    let inside=deck_crisp()*full-deck_trims()+deck_ragged()*bulges;
    return deck_dense()*saturate(inside)*smoothstep(0.02,0.2,full);
}
struct Billows {
    light:vec3f,  // of clouds, and of the air before them
    through:f32,  // share of what lies behind them that gets to the eye
}
/// The clouds on a ray that ends at `end`. `dice` is a number of its own for each pixel.
fn billows_on(ray:vec3f, end:f32, dice:f32)->Billows {
    var out=Billows(vec3f(0.),1.);
    if frame.deck[2].w<=0. { return out; }
    var span=deck_span(frame.deck[0].w,ray);
    span.y=min(span.y,min(end,billows_end()));
    if span.x>=span.y { return out; }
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
    for(var i=0;i<BILLOWS_STEPS;i++) {
        if t>=span.y || out.through<0.004 { break; }
        var fine=billows_step(t,span.y,BILLOWS_STEPS-i);
        if slow>0 { fine*=0.25; slow-=1; }
        if first { t+=dice*fine; first=false; }
        let high=deck_height(frame.deck[0].w,ray,t);
        let place=deck_place(ray.xz*t,high);
        let cell=deck_at(place);
        // Empty for two cells around.
        if cell.a<=0.01 {
            t+=max(140.,2.*fine);
            was=0.;
            since=0.;
            continue;
        }
        let thick=billows_thick(cell.r,place,high,0.7*fine,5)*(1.-smoothstep(0.6,1.,t/billows_end()));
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
                depth+=billows_thick(deck_at(there).r,there,up,max(25.,fine),4)*(0.8*away+10.);
            }
            let beyond=deck_at(deck_place(ray.xz*t+sun.xz*190.,high+sun.y*190.));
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
    // The ray gave up there. What is left of it would show the sun.
    out.through=max(out.through-0.004,0.)/0.996;
    far/=seen;
    let clear=deck_clear(frame.deck[0].w,ray,far);
    out.light=out.light*clear+style_sky(vec3f(ray.x,max(ray.y,0.02),ray.z))*((1.-clear)*(1.-out.through));
    return out;
}
/// Before the sky, half as fine as the picture.
@fragment fn billows_fs(f:Fullscreen)->@location(0) vec4f {
    let ray=normalize(unproject(f.uv,0.001)-frame.eye.xyz);
    let clouds=billows_on(ray,billows_end(),pixel_dice(f.clip.xy));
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
