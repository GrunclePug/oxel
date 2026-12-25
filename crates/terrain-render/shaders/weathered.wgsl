// Land takes its weather in turns, a square of 2.25 m at a time. Each vertex knows
// until when it did, and here it comes to the moment that the picture shows, the way
// that land like it went at the stations of the sky (`Tracks::bring` in
// terrain-sky). So whose turn it was does not show, however fast the hours pass.

/// What the stations said at some moments: 8 texels for each, 5 by 5 rises of the
/// ground to +X and +Z, those one moment after the other, and their heights above
/// each other.
@group(0) @binding(22) var stations: texture_3d<f32>;
const STATIONS=vec3f(1./40.,1./120.,1./16.);

/// Clock and place of a moment in the table, oldest first.
fn moment_at(i:i32)->vec2f {
    let two=frame.weather[3+i/2];
    return select(two.xy,two.zw,(i&1)==1);
}
/// The places of the moments before and after a clock, and how far it is between.
fn moment_of(clock:f32)->vec3f {
    let last=i32(frame.weather[1].w)-1;
    var a=moment_at(0);
    var b=a;
    for(var i=1;i<=last;i++) {
        b=moment_at(i);
        if b.x>clock || i==last { break; }
        a=b;
    }
    return vec3f(a.y,b.y,saturate((clock-a.x)/max(b.x-a.x,1e-3)));
}
/// Where ground of some rise and height lies between the stations of a row.
fn station_at(rise:vec2f, height:f32)->vec3f {
    let a=min(abs(rise),vec2f(1.));
    let steps=sign(rise)*select(1.+(a-0.4)/0.6,a/0.4,a<vec2f(0.4));
    let w=frame.weather[1];
    return vec3f(steps+2.5,clamp((height-w.x)*w.y,0.,w.z)+0.5);
}
fn station_says(texel:i32, at:vec3f, m:vec3f)->vec4f {
    let p=at+vec3f(f32(5*texel),0.,0.);
    let a=textureSampleLevel(stations,optical_sampler,(p+vec3f(0.,5.*m.x,0.))*STATIONS,0.);
    if m.z==0. { return a; }
    return mix(a,textureSampleLevel(stations,optical_sampler,(p+vec3f(0.,5.*m.y,0.))*STATIONS,0.),m.z);
}
/// A pack that lay there when the stations began, thinnest first: how much more ice
/// than fell on soil since, below zero where it is gone, and how deep it lies with that.
fn station_pack(k:i32, at:vec3f, m:vec3f)->vec2f {
    let two=station_says(1+k/2,at,m);
    return select(two.xy,two.zw,(k&1)==1);
}
fn weather_part(x:f32, a:f32, b:f32)->f32 {
    return select(0.,saturate((x-a)/max(b-a,1e-6)),b-a>1e-6);
}
fn weathered(v:Post)->Post {
    var a=v;
    // Ground water stands in the top of a bank for a hand's breadth. Where one vertex
    // stands for metres it would shine far around, in triangles.
    a.snow.w=min(a.snow.w,mix(1.,0.98,smoothstep(0.4,1.2,spacing_at(a.point.xyz))));
    let what=frame.weather[0].w;
    let then=a.last.y;
    // Under a roof and below water nothing falls, and the vertex says so.
    if what==0. || then<0. || a.point.w>0.01 { return a; }
    let rise=-a.solid.xz/max(a.solid.y,0.1);
    let at=station_at(rise,a.point.y+frame.phase.z);
    let now=frame.weather[0].xyz;
    let soil=max(a.soil,vec4f(0.));
    let loose=dot(soil,vec4f(1.));
    if what>1. && then<frame.weather[2].x {
        let was=moment_of(then);
        let firm=saturate(max(1.-50.*loose,a.solid.w));
        let lies=1.-smoothstep(1.,1.73,length(rise));
        let old=station_says(0,at,was);
        let late=station_says(0,at,now);
        let x0=lies*mix(old.xy,old.zw,firm);
        let x1=lies*mix(late.xy,late.zw,firm);
        let ice=1000.*a.snow.z;
        var next=max(0.,ice+x1.x-x0.x);
        var depth=select(a.snow.x*x1.y/max(x0.y,1e-9),a.snow.x+x1.y-x0.y,x1.y>=x0.y);
        if ice>max(x0.x,old.x)+0.05 {
            // More than what fell since the stations began. The rest lies between two
            // of their packs.
            let lead=ice-old.x;
            var low0=station_pack(0,at,was);
            var low1=station_pack(0,at,now);
            for(var k=1;k<7;k++) {
                let high0=station_pack(k,at,was);
                let high1=station_pack(k,at,now);
                if lead<=high0.x || k==6 {
                    let s=weather_part(lead,low0.x,high0.x);
                    let y0=mix(low0,high0,s);
                    let y1=mix(low1,high1,s);
                    next=late.x+max(0.,lead+y1.x-y0.x);
                    let had=old.x+mix(max(low0.x,0.),max(high0.x,0.),s);
                    let dense=y0.y*(late.x+mix(max(low1.x,0.),max(high1.x,0.),s));
                    let looser=select(1.,y1.y*had/max(dense,1e-9),dense>1e-9);
                    depth=select(a.snow.x*next/ice*looser,a.snow.x+y1.y-y0.y,y1.y>=y0.y);
                    break;
                }
                low0=high0;
                low1=high1;
            }
        }
        depth=select(0.,max(depth,next/917.),next>0.);
        let lift=depth-a.snow.x;
        a.point.y+=lift;
        // Dry ground beside water has its height above that as a depth below zero.
        if a.point.w<0. { a.point.w=min(0.,a.point.w-lift); }
        a.snow.x=depth;
        a.snow.z=0.001*next;

        let hid=snow_hides(ice);
        let hides=snow_hides(next);
        let had=saturate(a.coverage.y);
        let open=select(1.-had*hides/max(hid,1e-6),(1.-had)*(1.-hides)/max(1.-hid,1e-6),hides>=hid);
        a.coverage.y=saturate(1.-open);
        // The kinds of soil that show. Where snow hid all of it, what lies there.
        let kinds=soil/max(loose,1e-9)*(1.-exp(-0.141586*dot(soil,vec4f(1680.,1590.,1410.,1280.))));
        a.mineral=saturate(open)*mix(a.mineral/max(1.-had,0.05),kinds,smoothstep(0.8,0.95,had));

        let mix_of=select(vec4f(1.,0.,0.,0.),soil/max(loose,1e-9),loose>0.);
        var m0:vec3f;
        var m1:vec3f;
        for(var k=0;k<3;k++) {
            m0[k]=dot(station_says(5+k,at,was),mix_of);
            m1[k]=dot(station_says(5+k,at,now),mix_of);
        }
        let k=select(0,1,a.snow.w>m0.y);
        let s=weather_part(a.snow.w,m0[k],m0[k+1]);
        a.snow.w=saturate(a.snow.w+mix(m1[k],m1[k+1],s)-mix(m0[k],m0[k+1],s));
    }
    // Rain darkens the very top long before the soil below is wet: half a
    // millimetre of drops leaves hardly a dry spot between them.
    var damp=frame.weather[2].y;
    if frame.weather[1].w>0. { damp=max(damp,station_says(4,at,now).z); }
    a.snow.w=max(a.snow.w,1.-exp(-8.*damp));
    return a;
}
