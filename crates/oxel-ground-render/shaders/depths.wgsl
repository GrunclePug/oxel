// The picture from below the surface. It is drawn as if the glass in front of the
// eye were all under water, and the lens decides pixel by pixel whether it or the
// picture from above shows. Both look along the same rays, as through a dome.

/// What a style knows about one line of sight through water.
struct Depths {
    p:vec3f,       // where it ends, or a place far out in open water
    view:vec3f,    // unit vector towards the eye
    range:f32,     // metres of water
    over:f32,      // metres of water above the eye
    seen:vec3f,    // light that sets out from the far end, already lit through the water
    through:vec3f, // share of that which arrives
    glow:vec3f,    // light the water itself adds on the way
    solid:f32,     // 1 on a solid, 0 on the surface from below and in open water
}

struct ChartPoint {
    @builtin(position) clip:vec4f,
    @location(0) land:f32,
    @location(1) load:vec4f,
    @location(2) depth:f32,  // below zero where the surface goes on under dry land
    @location(3) rim:vec2f,
}
@vertex fn chart_vs(c:PostCorner)->ChartPoint {
    let a=post_of(c);
    if cascade_index.x>=2u {
        let tile=frame.mirror_pools[cascade_index.x-2u];
        let xy=(a.point.xz-tile.xy)*tile.z;
        return ChartPoint(vec4f(xy*vec2f(2.,-2.)+vec2f(-1.,1.),0.5,1.),
            a.point.y,vec4f(0.),a.point.w,wet_rim(a,a.point.w,0.));
    }
    let pool=frame.pools[cascade_index.x];
    let uv=(a.point.xz-pool.xy)*pool.z;
    let step=max(CELL,0.012*distance(a.point.xz,frame.focus.xz));
    let wave=wake_at(a.point.xz,false).x+wind_wave_height(a.point.xz,a.point.w,step);
    let depth=a.point.w+wake_lift(wave,a.point.w);
    // The chart has 16 bits, which are 3 cm coarse 40 m from where it counts, and
    // each such step gathered light into a bright line.
    return ChartPoint(vec4f(uv*vec2f(2.,-2.)+vec2f(-1.,1.),0.5,1.),
        a.point.y-frame.pools[0].w,a.sediment,depth,wet_rim(a,depth,frame.pools[0].w));
}
@fragment fn levels_fs(s:ChartPoint)->@location(0) vec4f {
    let height=s.land+s.depth;
    if wet_ends(height,s.depth,s.rim) {return vec4f(0.);}
    // Retain centimetres at altitude in a pair of half floats.
    let high=floor(height/32.);
    return vec4f(high,height-32.*high,min(1.,s.depth),0.);
}
struct ChartWater {
    @location(0) surface: vec4f,
    @location(1) depth: vec4f,
}
@fragment fn chart_fs(s:ChartPoint)->ChartWater {
    let size=max(s.load.yzw,vec3f(0.))*1.5/vec3f(0.00025,0.000056,0.000008);
    // In little water most bubbles have come up, see `water_bubbles`.
    let depth=select(max(s.depth,0.),0.,wet_ends(s.land+s.depth,s.depth,s.rim));
    let air=clamp(s.load.x,0.,1.)*depth*(1.-exp(-depth/BUBBLES_HANG_M));
    // Preserve the sub-texel crossing on the dry side of the bank for the
    // history pass. Negative values still mean no water and no bubbles.
    let dry=select(-1.,clamp(s.depth/max(fwidth(s.depth),1e-5),-1.,-1e-4),s.depth<0.);
    let surface=vec4f(s.land+depth,dot(size,vec3f(1.)),dot(size,GRAINS_PALE),select(dry,air,depth>0.));
    return ChartWater(surface,vec4f(min(1.,depth),0.,0.,0.));
}

@group(1) @binding(0) var<uniform> swash_step: vec4f; // texel shift xz, decay damp, decay film (negative when dry)
@group(1) @binding(1) var swash_now: texture_2d<f32>;
@group(1) @binding(2) var swash_was: texture_2d<f32>;
struct SwashOut {
    @location(0) mem: vec2f,   // full f32 history so high-FPS drying never stalls in f16
    @location(1) shown: vec4f, // f16 layer in pool_chart for linear pool_swash sampling
}
/// Wet band left on a beach where waves or splashes reached, decaying into damp then dry sand.
@fragment fn swash_fs(f:Fullscreen)->SwashOut {
    let size=vec2i(textureDimensions(swash_now));
    let at=vec2i(f.clip.xy);
    let prev_at=at+vec2i(round(swash_step.xy));
    let dry_frame=swash_step.w<0.;
    let decay=vec2f(swash_step.z,abs(swash_step.w));
    var prev=vec2f(0.);
    if all(prev_at>=vec2i(0)) && all(prev_at<size) {
        prev=textureLoad(swash_was,prev_at,0).rg*decay;
    }
    var covered=0.;
    if !dry_frame {
        covered=saturate(1.+textureLoad(swash_now,at,0).w);
    }
    // The present margin and capillary fringe come from the signed mesh in the
    // ground shader. Only show the part of this texel the water has left.
    let next=max(prev,vec2f(covered));
    return SwashOut(next,vec4f(next-covered,0.,0.));
}

const NET_GRID=256.;
const NET_RIM=12.;
struct Beam {
    @builtin(position) clip:vec4f,
    @location(0) start:vec2f, // where it met the surface, in texels
}
/// A square of the surface, let fall along the refracted rays of the sun. The
/// colour is by how much a triangle has shrunk, and folds add up (E. Wallace).
@vertex fn net_vs(@builtin(vertex_index) corner:u32, @builtin(instance_index) row:u32)->Beam {
    let at=(vec2f(f32(corner>>1u),f32(row+(corner&1u)))-NET_RIM)*(9./NET_GRID);
    var slope=vec2f(0.);
    // Finer ripples focus closer than the bed and blur below that.
    for(var k=-2;k<=1;k++) { slope+=ripple_height(k,0.)*ripple_at(vec3f(at.x,0.,at.y),k).xz; }
    let ray=refract(-frame.sun.xyz,normalize(vec3f(-slope.x,1.,-slope.y)),1./1.333);
    let still=water_sun();
    let to=at+net_depth(f32(cascade_index.x))*(still.xz/still.y-ray.xz/ray.y);
    return Beam(vec4f(to*(1./9.)*vec2f(2.,-2.)+vec2f(-1.,1.),0.5,1.),at*(512./9.));
}
@fragment fn net_fs(b:Beam)->@location(0) vec4f {
    let u=dpdx(b.start);
    let v=dpdy(b.start);
    return vec4f(min(abs(u.x*v.y-u.y*v.x),16.),0.,0.,0.);
}

/// Follow a line of sight from the eye to `p`. Shafts of sunlight, silt and bubbles are
/// laid over it, half as fine, see `murk.wgsl`.
fn depths_even(p:vec3f, seen:vec3f, solid:f32)->Depths {
    var d:Depths;
    let way=p-frame.eye.xyz;
    let far=length(way);
    let ray=way/max(far,1e-6);
    let here=pool_at(frame.eye.xz);
    let m=water_medium(0.,0.,0.);
    d.p=p;
    d.view=-ray;
    d.range=far;
    d.over=max(here.x,0.);
    d.solid=solid;
    d.seen=seen;
    // Far from everything the light no longer depends on the distance.
    let even=water_daylight()*exp(-m.fade*d.over)*0.31831*water_around(m.shine,ray.y);
    d.glow=even*(1.-exp(-max(m.lost-m.fade*ray.y,0.15*m.lost)*far));
    d.through=exp(-m.lost*far);
    return d;
}
/// What the shafts of sunlight add on the way to `p`, as the style shows it.
fn depths_shafts(p:vec3f)->vec3f {
    let m=water_medium(0.,0.,0.);
    let d=depths_even(p,vec3f(0.),0.);
    var lit=d;
    lit.glow+=(m.lost-m.absorb)*depths_beams(-d.view,d.range,m);
    return style_depths(lit)-style_depths(d);
}
/// Where in each step one looks for the sun, 0 to 1. The same place for all pixels would
/// show a shadow in the water as panes with straight edges.
var<private> beams_dice:f32=0.5;
/// Sunlight on its way down that turns towards the eye, per share that does:
/// shafts below the ripples, cut by the shadows of whatever floats or stands.
fn depths_beams(ray:vec3f, far:f32, m:Medium)->vec3f {
    let sun=water_sun();
    let slant=sun.xz/sun.y;
    // Samples lie closer where more light comes from.
    let thin=max(min(m.lost.g,m.lost.b),0.02);
    let share=1.-exp(-thin*far);
    let count=select(8,20,frame.settings.y>1.5);
    let each=share/f32(count);
    // Along this line the net passes by, and what passes between two samples
    // blurs.
    let pace=length(ray.xz-slant*ray.y);
    var sum=vec3f(0.);
    for(var i=0;i<count;i++) {
        let left=1.-each*(f32(i)+beams_dice);
        let s=-log(left)/thin;
        let q=frame.eye.xyz+ray*s;
        let over=water_down(q);
        let blur=pace*each/(thin*left);
        let clear=exp(-blur*blur*12.);
        var light=unblocked_at(q,frame.sun.xyz,over);
        if clear>0.01 && light>0. { light*=mix(1.,net_at(q.xz+slant*over,over),clear); }
        sum+=light*exp(-m.lost*(over/sun.y)-(m.lost-thin)*s);
    }
    return sum*(each/thin)*depths_lobe(dot(ray,sun))*frame.insolation.rgb*(frame.sun.w*frame.deck[7].y*frame.sun.y/sun.y);
}
/// Petzold's harbour water beyond 10 degrees, per steradian.
fn depths_lobe(mu:f32)->f32 {
    let g=0.776;
    return (1.-g*g)/(12.5663706*pow(1.+g*g-2.*g*mu,1.5));
}
@fragment fn deep_fs(f:Fullscreen)->@location(0) vec4f {
    let z=behind_depth(f.uv);
    let here=textureLoad(behind,vec2i(f.clip.xy),0);
    if inspect_material() { return here; }
    if z<=0. {
        let ray=normalize(unproject(f.uv,0.001)-frame.eye.xyz);
        return vec4f(style_depths(depths_even(frame.eye.xyz+ray*400.,vec3f(0.),0.)),here.a);
    }
    let p=unproject(f.uv,z);
    let over=max(water_over(p),0.);
    let pool=pool_at(p.xz);
    let d=depths_even(p,here.rgb*pool_daylight(pool,over),1.);
    // See `behind_shows`. The brush is above that.
    return vec4f(style_depths(d),select(here.a*dot(d.through,MURK_WEIGHTS),here.a,here.a>1.));
}
/// The surface from below.
@fragment fn roof_fs(s:Wet)->@location(0) vec4f {
    let dx=dpdx(s.p.xyz);
    let dy=dpdy(s.p.xyz);
    let dn_x=dpdx(s.normal);
    let dn_y=dpdy(s.normal);
    let geo_var=min(0.25*(dot(dn_x,dn_x)+dot(dn_y,dn_y)),0.08);
    let edge=fwidth(s.p.w);
    let level=vec2f(dpdx(s.level),dpdy(s.level));
    let runs=mat2x2f(dpdx(s.flow),dpdy(s.flow));
    let brush=brush_at(s.p.xyz);
    var w=water_seen(s,dx,dy,runs,edge,geo_var,level);
    if wet_ends(s.p.y,s.p.w,s.rim) { discard; }
    wet_here=s;
    // At a flat angle a pixel is far longer than wide. What it is too long for would
    // sparkle in the mirror, and blurs it instead.
    w.pixel=max(w.pixel,0.7*max(length(dx),length(dy)));
    if inspect_material() { return vec4f(vec3f(0.045,0.54,0.96)+w.silt,brush); }
    // No matching motion for the refracted sky above the eye.
    let left=select(brush,0.,frame.picture.upscale!=0u && frame.settings.x==0. && brush<=1.);
    return vec4f(style_depths(depths_even(w.p,style_roof(w),0.)),left);
}

// The lens is a glass a few centimetres in front of the eye, and a dome, so both
// pictures lie in the same places and whatever crosses the line goes on below it.
// Both are finished by now, in the style's colours.
@group(1) @binding(0) var print_above:texture_2d<f32>;
@group(1) @binding(1) var print_below:texture_2d<f32>;
@group(1) @binding(2) var print_sampler:sampler;

/// Width of the bright line in which water ends on the glass, in metres.
const LENS_LINE=0.0008;
/// Seconds until the last drop has run off, as in `depths.rs`.
const LENS_DRY=2.6;

fn above_at(uv:vec2f)->vec3f {
    return textureSampleLevel(print_above,print_sampler,clamp(uv,vec2f(0.),vec2f(1.)),0.).rgb;
}
/// From the eye to a point of the lens.
fn lens_at(uv:vec2f)->vec3f { return unproject(uv,frame.phase.w/frame.lens.x)-frame.eye.xyz; }
/// Metres of water over a point of the lens, below zero in the air, and how much of
/// that neither picture knows. Waves of 7 to 23 cm, too short for the drawn mesh, lap
/// at the glass with the speed that belongs to their length. They repeat every 9 m, as
/// `fine` does. Together they lean as much as water in a light wind (Cox and Munk 1954).
fn lens_over(uv:vec2f)->vec2f {
    if frame.pools[0].z==0. { return vec2f(-1.,0.); }
    let q=lens_at(uv);
    let p=frame.eye.xyz+q;
    let at=fine(p).xz*0.6981317;
    let t=frame.settings.z;
    let chop=0.0020*sin(dot(at,vec2f(31.,25.))-16.6*t)+0.0011*sin(dot(at,vec2f(-22.,66.))-22.*t)
        +0.0005*sin(dot(at,vec2f(-100.,-66.))-29.4*t);
    // An eye that goes fast meets another wave in each picture, and sees none of them.
    let pace=length(vec3f(frame.falls[7].w,0.,frame.falls[8].w)-frame.falls[6].xyz);
    let lap=chop/(1.+0.1*pace*pace);
    // They end at the upper and the lower border, beyond which neither picture has
    // anything to bend in.
    let laps=lap*smoothstep(0.,0.12,min(uv.y,1.-uv.y));
    return vec2f(pool_at(p.xz).x-q.y+laps,laps);
}
/// Metres from the line over which it draws both pictures along.
const LENS_BENDS=0.008;
/// Where in the picture a point ahead of the eye lies.
fn lens_find(q:vec3f)->vec2f {
    let c=frame.view_proj*vec4f(frame.eye.xyz+q,1.);
    return c.xy/max(c.w,1e-4)*vec2f(0.5,-0.5)+0.5;
}
/// Seconds since water last covered this height of the glass, in metres over the
/// eye.
fn lens_age(height:f32)->f32 {
    let x=clamp((height+0.1)*80.-0.5,0.,15.);
    let i=u32(min(floor(x),14.));
    return mix(frame.film[i>>2u][i&3u],frame.film[(i+1u)>>2u][(i+1u)&3u],x-f32(i));
}
fn lens_dice(at:vec2f, layer:u32)->vec4f {
    let q=vec2i(at)+4096;
    return body_dice(u32(q.x)*4u+layer,u32(q.y)+u32(frame.lens.y)*977u);
}
/// Share that a drop covers of a place, `d` in its radii from its middle. No drop
/// on glass is round, and the lens is focused far beyond it, so it has no edge.
fn lens_drop(d:vec2f, turn:f32)->f32 {
    let r2=dot(d,d);
    let lobes=vec2f(d.x*d.x-d.y*d.y,2.*d.x*d.y)/max(r2,1e-6);
    let r=sqrt(r2)*(1.+0.22*dot(lobes,vec2f(cos(turn),sin(turn))));
    return 1.-smoothstep(0.35,1.,r);
}
/// How water that is left on the glass moves the picture there, in metres on the
/// glass, and how much of it runs together. `at` runs along the glass, up its second
/// axis, which rises by `steep` for every metre. All of it follows from the time
/// since the glass came up, so it stands still with the world.
fn lens_film(at:vec2f, height:f32, steep:f32)->vec3f {
    let age=lens_age(height);
    if age>LENS_DRY { return vec3f(0.); }
    // A film on upright glass is a tenth of a millimetre thin after a tenth of a
    // second (Jeffreys 1930). It bends light by its unevenness alone, a third of
    // a degree here, by assumption.
    let run=textureSampleLevel(noise_volume,pack_sampler,
        vec3f(at.x*90.,(at.y+0.25*frame.settings.z)*22.,7.5+frame.lens.y)*(1./32.),0.);
    var out=vec3f(0.00022*exp(-age*7.)*run.xy,0.);
    // Small drops hold and dry where they are.
    let cell=floor(at/0.0075);
    let small=lens_dice(cell,0u);
    if small.x<0.16 {
        let r=0.0003+0.0008*small.y*small.y;
        let middle=(cell+0.5)*0.0075+(small.zw-0.5)*(0.0075-3.*r);
        let old=lens_age(height+(middle.y-at.y)*steep);
        let life=0.6+11.*small.x;
        let left=smoothstep(0.05,0.2,old)*(1.-smoothstep(0.5*life,life,old));
        let d=(at-middle)/(r*(0.4+0.6*left));
        let cover=left*lens_drop(d,40.*small.x);
        out=mix(out,vec3f(-0.006*d,0.6),cover);
    }
    // Large ones are too heavy to hold (Furmidge 1962). They hang for a moment, run
    // down one after the other and leave a track that closes behind them.
    let lane=floor(at.x/0.013);
    let large=lens_dice(vec2f(lane,0.),1u);
    if large.x<0.5 {
        let r=0.0011+0.0009*large.y;
        let top=mix(-0.012,0.036,large.z);
        let old=lens_age(height+(top-at.y)*steep);
        let pace=0.05+0.07*large.y;
        let free=old-0.12-0.8*large.x;
        let low=top-pace*(max(free,0.)-0.1*(1.-exp(-max(free,0.)*10.)));
        // They wind along the same way that their track does.
        let bent=0.0012*(sin(at.y*260.+40.*large.w)+0.5*sin(at.y*610.+90.*large.w));
        let x=at.x-(lane+0.5+0.4*(large.w-0.5))*0.013-bent;
        var d=vec2f(x,at.y-low)/r;
        d.y*=select(1.1,0.6,d.y>0.);
        let there=smoothstep(0.03,0.15,old);
        let cover=there*lens_drop(d,40.*large.w);
        if at.y>low && at.y<top {
            let since=(at.y-low)/pace;
            let wide=0.45*r;
            out.x+=there*0.0005*exp(-since*4.)*(x/wide)*exp(-0.5*x*x/(wide*wide));
        }
        out=mix(out,vec3f(-0.007*d,1.),cover);
    }
    return out;
}
/// The picture from above, which `bends` there, through what is left of the water on
/// the glass.
fn lens_dry(uv:vec2f, bends:vec2f)->vec3f {
    let at=lens_at(uv);
    // Along the glass: level, and up against gravity.
    let axis=normalize(unproject(vec2f(0.5),0.5)-frame.eye.xyz);
    let lifted=vec3f(0.,1.,0.)-axis*axis.y;
    let steep=length(lifted);
    let up=select(normalize(unproject(vec2f(0.5,0.),0.5)-unproject(vec2f(0.5,1.),0.5)),lifted/max(steep,1e-4),steep>0.02);
    let side=cross(axis,up);
    let film=lens_film(vec2f(dot(at,side),dot(at,up)),at.y,steep);
    if all(film==vec3f(0.)) { return above_at(uv+bends); }
    let through=lens_find(at+side*film.x+up*film.y)+bends;
    var sum=above_at(through);
    if film.z<=0.02 { return sum; }
    // A drop holds a wide view, so many pixels run together in one.
    for(var i=1;i<16;i++) {
        let turn=2.39996*f32(i);
        sum+=above_at(through+0.030*film.z*sqrt(f32(i)*(1./15.))*vec2f(cos(turn),1.6*sin(turn)));
    }
    return sum*(1./16.);
}
/// What the lens shows at a pixel, as a linear colour of the display.
fn lens_seen(uv:vec2f)->vec3f {
    let lap=lens_over(uv);
    let over=lap.x;
    // Both pictures end where the drawn water crosses the glass. They go along with the
    // line, or a trough would look along that water from the wrong side.
    let at=lens_find(lens_at(uv)-vec3f(0.,lap.y*exp(-abs(over)/LENS_BENDS),0.));
    let soft=max(length(vec2f(dpdx(over),dpdy(over))),0.00012);
    let under=clamp(over/soft+0.5,0.,1.);
    let wet=clamp((over+LENS_LINE)/soft+0.5,0.,1.);
    var color=vec3f(0.);
    if wet<1. { color=lens_dry(uv,at-uv); }
    if wet>0. {
        let below=textureSampleLevel(print_below,print_sampler,at,0.).rgb;
        // The foot of the water on the glass is a thin prism that gathers the sky.
        let sky=min(1.4*above_at(uv-vec2f(0.,0.3)),vec3f(1.));
        let line=mix(below,sky,0.85*smoothstep(0.35,0.75,-over/LENS_LINE));
        color=mix(color,mix(line,below,under),wet);
    }
    return color;
}
@fragment fn linear_lens_fs(f:Fullscreen)->@location(0) vec4f { return vec4f(lens_seen(f.uv),1.); }
@fragment fn gamma_lens_fs(f:Fullscreen)->@location(0) vec4f {
    return vec4f(displayed(lens_seen(f.uv),f.clip.xy),1.);
}
