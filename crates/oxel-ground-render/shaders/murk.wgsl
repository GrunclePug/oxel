// Air and silt in the water: round clouds, and bubbles large enough to be seen
// one by one. What all clouds hold on a line of sight is added up first, half as fine
// as the picture, and each line is then lit once, as one body of water: a colour for
// each cloud would show as patches. An eye below the surface sees them straight. For
// one above it they are drawn where a level surface bends them to, into a picture of
// their own, and the surface lays that over its bed (see `water_clouds`).

struct Murky {
    @location(0) at:vec4f,     // middle, and one standard deviation in metres
    @location(1) load:vec4f,   // cross section per metre in the middle of silt, how pale it is, that of air, metres of water over the middle
    @location(2) bubble:vec4f, // diameter, height over width, how far it swings and its phase
    @location(3) crowd:vec4u,  // bubbles to draw, a number of its own, and the bits of how many metres the middle of the
                               // whole cloud lies over that of what has not come up yet; 0
    @location(4) way:vec3f,    // how far its water has come
}
struct Murk {
    @builtin(position) clip:vec4f,
    @location(0) p:vec3f, // on the line of sight, at the surface for an eye above it
    @location(1) @interpolate(flat) at:vec4f,
    @location(2) @interpolate(flat) load:vec4f, // per metre in its middle: silt, the same times how pale, air, and what the
                                                // sun lights of what they hide
    @location(3) @interpolate(flat) take:vec4f, // per metre in its middle, what it takes of the light and what it turns back;
                                                // elevation of the surface, deviations at which it ends
    @location(4) @interpolate(flat) way:vec4f,    // how far its water has come, and 1 for the mirror image in the surface
    @location(5) @interpolate(flat) column:vec4f, // see `murk_column`
}
/// What the clouds on one line of sight hold together.
struct MurkSums {
    @location(0) load:vec4f,  // `Murk.load` over its metres in front of anything solid
    @location(1) front:vec4f, // where one sees them: metres from the eye, or below the surface for an eye above
                              // it; their depth in metres; share of the daylight that the clouds over them
                              // leave; the share that they hide. Times that share.
    @location(2) order:vec4f, // which of the two lies in front: what silt hides, that times its place, and both of air
}
@group(1) @binding(0) var murk_loads: texture_2d<f32>;
@group(1) @binding(1) var murk_fronts: texture_2d<f32>;
@group(1) @binding(2) var murk_orders: texture_2d<f32>;
// All clouds from above, beside each other as near and as wide as `pool_chart` has the
// water: silt and air in a column, and height over the eye and its square, both times
// what the column turns back.
@group(2) @binding(0) var murk_chart: texture_2d<f32>;

/// Light that a place in water sends along a ray that rises by `up`, as in open
/// water far from everything (see `depths_even`).
fn murk_light(m:Medium, over:f32, up:f32)->vec3f {
    return water_daylight()*exp(-water_medium(0.,0.,0.).fade*max(over,0.))*0.31831*water_around(m.shine,up);
}
/// What an eye in the water gets from light that sets out at `p`.
fn murk_seen(p:vec3f, light:vec3f)->vec3f { return style_depths(depths_even(p,light,1.)); }

/// Where light from `at`, `over` metres below a level surface, comes up to an eye
/// above it.
fn murk_rises(at:vec3f, over:f32)->vec3f {
    let high=frame.eye.y-at.y-over;
    let flat=at.xz-frame.eye.xz;
    let away=length(flat);
    // Snell's law, for the sine of its angle below.
    var least=0.;
    var most=0.7502;
    for(var i=0;i<14;i++) {
        let s=0.5*(least+most);
        let far=high*1.333*s/sqrt(max(1.-1.777*s*s,1e-8))+over*s/sqrt(1.-s*s);
        if far<away { least=s; } else { most=s; }
    }
    let left=over*least/sqrt(1.-least*least);
    return vec3f(at.xz-flat*(left/max(away,1e-6)),at.y+over).xzy;
}
/// Share of a bell curve below `x`, after Lin 1990.
fn murk_share(x:f32)->f32 { return 0.5+0.5*tanh(x*(0.7988+0.03528*x*x)); }
/// Deviations through which its middle would be as dense as the whole of it.
const MURK_THICK=2.5066;
/// Share of the light behind a cloud that it holds back, for `far` metres of what
/// is in its middle.
fn murk_cover(take:vec2f, far:f32)->f32 { return 1.-exp(-take.x*far)/(1.+take.y*far); }
/// It ends where it takes a fiftieth of the light, which is farther out the denser
/// it is.
fn murk_ends(take:vec2f, sigma:f32)->f32 {
    return clamp(sqrt(2.*log(max(125.*sigma*(take.x+take.y),1.))),2.4,4.2);
}
/// Share of the sun over a cloud. Whatever floats above takes it bit by bit.
fn murk_sunlit(at:vec4f)->f32 {
    var sunlit=0.;
    for(var i=0;i<4;i++) {
        let to=at.w*vec2f(f32(i&1)*2.-1.,f32(i>>1)*2.-1.);
        let q=at.xyz+vec3f(to.x,0.,to.y);
        sunlit+=0.25*unblocked_at(q,frame.sun.xyz,water_down(q));
    }
    return sunlit;
}
/// What it holds per metre in its middle, see `Murk.load`.
fn murk_load(m:Murky)->vec4f {
    let hides=water_medium(m.load.x,m.load.y,m.load.z).veil;
    return vec4f(m.load.x,m.load.x*m.load.y,m.load.z,hides*murk_sunlit(m.at));
}
fn murk_corner(corner:u32)->vec2f {
    return vec2f(f32((0x32u>>corner)&1u),f32((0x2cu>>corner)&1u))*2.-1.;
}
const MURK_WEIGHTS=vec3f(0.3,0.5,0.2);

/// Metres of such clouds as one body of water.
struct MurkBody {
    absorb:vec3f, // what the silt takes of light that goes through once
    turn:f32,
    veil:f32,
    sunlit:f32,
}
fn murk_body(load:vec4f)->MurkBody {
    let pale=clamp(load.y/max(load.x,1e-6),0.,1.);
    let clear=water_medium(0.,0.,0.);
    let body=water_medium(load.x,pale,load.z);
    return MurkBody(max(body.absorb-clear.absorb,vec3f(0.)),body.turn,body.veil,clamp(load.w/max(body.veil,1e-6),0.,1.));
}

/// What they send back of the light on them. Silt behind white water is hidden by it, and
/// does not darken it as silt within it does. So the part of the one that lies apart from
/// the other makes a layer of its own behind it, and light goes to and fro between both.
fn murk_sends(load:vec4f, order:vec4f, clear:vec3f, depth:f32)->vec3f {
    let places=order.yw/max(order.xz,vec2f(1e-6));
    var behind=0.;
    // A trace of the other makes no layer.
    let both=smoothstep(0.,0.1,min(order.x,order.z));
    if both>0. { behind=both*smoothstep(0.2,1.,abs(places.x-places.y)/max(depth,0.1)); }
    let silt=places.x>places.y;
    let back=behind*select(vec4f(0.,0.,load.z,0.),vec4f(load.xy,0.,0.),silt);
    let far=0.5*behind*depth;
    let a=murk_body(load-back);
    let b=murk_body(back);
    let taken=array(a.absorb+clear*(depth-far),b.absorb+clear*far);
    let first=water_cloud(a.turn,taken[0]);
    if behind<=0. { return first.sent; }
    let sent=water_cloud(b.turn,taken[1]).sent;
    let through=first.left*exp(-2.*taken[0]);
    return first.sent+through*through*sent/(1.-first.sent*sent);
}

/// All clouds in the column over and under a place, as `murk_chart` has them: silt and
/// air, the height of their middle over the eye, and one deviation from it.
fn murk_column(p:vec3f)->vec4f {
    let most=1.-0.5/f32(textureDimensions(murk_chart).y);
    let near=(p.xz-frame.pools[0].xy)*frame.pools[0].z;
    let off=abs(near-0.5);
    let far=smoothstep(0.40,0.47,max(off.x,off.y));
    var sum=vec4f(0.);
    if far<1. { sum=(1.-far)*textureSampleLevel(murk_chart,optical_sampler,vec2f(0.5*min(near.x,most),near.y),0.); }
    if far>0. {
        let wide=clamp((p.xz-frame.pools[1].xy)*frame.pools[1].z,vec2f(1.-most),vec2f(most));
        sum+=far*textureSampleLevel(murk_chart,optical_sampler,vec2f(0.5+0.5*wide.x,wide.y),0.);
    }
    let turn=max(water_medium(sum.x,0.,sum.y).turn,1e-6);
    let height=sum.z/turn;
    // Half floats leave a thousandth of either square unknown.
    return vec4f(sum.xy,height,sqrt(max(sum.w/turn-height*height,0.0025+0.002*height*height)));
}
/// Share of the daylight that such a column leaves `height` metres over the eye.
fn murk_left(column:vec4f, pale:f32, height:f32)->f32 {
    let above=murk_share((column.z-height)/column.w);
    let body=murk_body(vec4f(column.x,column.x*pale,column.y,0.)*above);
    // Something always takes a little, and `water_cloud` divides by that.
    let absorb=body.absorb+0.001;
    return dot(water_cloud(body.turn,absorb).left*exp(-2.*absorb),MURK_WEIGHTS);
}

/// Each cloud is there twice: the surface mirrors it, or silt that reaches up to it would
/// end there in a straight line.
@vertex fn murk_below_vs(m:Murky, @builtin(vertex_index) vertex:u32)->Murk {
    var out:Murk;
    let corner=vertex%6u;
    let mirrored=f32(vertex/6u);
    let level=m.at.y+m.load.w;
    let at=vec3f(m.at.x,mix(m.at.y,2.*level-m.at.y,mirrored),m.at.z);
    out.clip=vec4f(0.,0.,-1.,1.);
    if mirrored>0. && level<=frame.eye.y { return out; }
    let body=murk_body(vec4f(m.load.x,m.load.x*m.load.y,m.load.z,0.));
    let take=vec2f(dot(body.absorb,MURK_WEIGHTS)+body.veil,0.);
    let ends=murk_ends(take,m.at.w);
    let reach=ends*m.at.w;
    let way=at-frame.eye.xyz;
    let far=max(length(way),1e-3);
    let ray=way/far;
    let side=normalize(cross(ray,vec3f(0.,1.,0.)+vec3f(0.001,0.,0.)));
    let up=cross(side,ray);
    let q=murk_corner(corner);
    if far>1.05*reach {
        out.p=at+reach*far/sqrt(far*far-reach*reach)*(side*q.x+up*q.y);
        out.clip=frame.view_proj*vec4f(out.p,1.);
    } else {
        // Seen from within, it fills the picture.
        out.p=unproject(q*vec2f(0.5,-0.5)+0.5,0.5);
        out.clip=vec4f(q,0.5,1.);
    }
    out.at=vec4f(at,m.at.w);
    out.load=murk_load(m);
    out.column=murk_column(m.at.xyz);
    out.take=vec4f(take,level,ends);
    out.way=vec4f(m.way,mirrored);
    return out;
}
@vertex fn murk_above_vs(m:Murky, @builtin(vertex_index) corner:u32)->Murk {
    var out:Murk;
    out.clip=vec4f(0.,0.,-1.,1.);
    let over=max(m.load.w,0.);
    if frame.eye.y<m.at.y+over+0.01 { return out; }
    let body=murk_body(vec4f(m.load.x,m.load.x*m.load.y,m.load.z,0.));
    let take=vec2f(2.*dot(body.absorb,MURK_WEIGHTS),body.turn);
    let ends=murk_ends(take,m.at.w);
    // A square on the surface that holds all rays that meet the cloud. What lies
    // nearer to the surface or farther comes up nearer or farther away.
    let rises=murk_rises(m.at.xyz,over);
    let dry=rises-frame.eye.xyz;
    let ahead=select(vec2f(1.,0.),normalize(dry.xz),length(dry.xz)>1e-4);
    let q=murk_corner(corner)*ends*m.at.w;
    out.p=rises+vec3f(ahead.x,0.,ahead.y)*(1.5*q.x)+vec3f(-ahead.y,0.,ahead.x)*q.y;
    out.clip=frame.view_proj*vec4f(out.p,1.);
    out.at=m.at;
    out.load=murk_load(m);
    out.take=vec4f(take,m.at.y+over,ends);
    out.way=vec4f(m.way,0.);
    return out;
}
/// Metres of the middle of a cloud on the ray from `origin` that ends after `end`
/// metres, and where on it one sees the cloud. `pixel` is the width of one.
fn murk_through(s:Murk, origin:vec3f, ray:vec3f, start:f32, end:f32, pixel:f32)->vec2f {
    let way=s.at.xyz-origin;
    let along=dot(way,ray);
    let sigma=s.at.w;
    let wide=length(way-ray*along)/sigma;
    if wide>s.take.w { return vec2f(0.); }
    let from_m=murk_share((start-along)/sigma);
    let depth=MURK_THICK*sigma*max(murk_share((end-along)/sigma)-from_m,0.);
    if (s.take.x+s.take.y)*depth*exp(-0.5*pow(max(wide-0.5,0.),2.))<0.004 { return vec2f(0.); }
    // Eddies fold its edge and stretch its inside. They travel with its water.
    let k=clamp(log2(sigma/CELL)-1.,-3.,1.);
    let l=floor(k);
    var place=origin+ray*max(along,start);
    if s.way.w>0. { place.y=2.*s.take.z-place.y; }
    place-=s.way.xyz;
    let torn=mix(noise_at(place,i32(l),vec3f(3.,5.,7.)).w,noise_at(place,i32(l)+1,vec3f(3.,5.,7.)).w,k-l)
        +0.4*noise_at(place,i32(l)-1,vec3f(1.,2.,5.)).w;
    let rough=1.-smoothstep(0.1,0.6,pixel/sigma);
    let fold=max(wide-0.5*rough*torn,0.);
    let dense=exp(-0.5*fold*fold+0.6*rough*torn-0.18*rough)*(1.-smoothstep(0.8*s.take.w,s.take.w,wide));
    // One sees its near side. A place that went by how dense it is would jump with
    // every eddy, and its light with it.
    return vec2f(depth*dense,clamp(along-sigma,start,end));
}
/// Share of a line of sight that goes on below the surface where it meets that from
/// there. Within Snell's window one sees out, and beside it everything twice.
fn murk_mirrors(up:f32)->f32 { return 1.-smoothstep(0.62,0.70,up); }
/// `middle` is the place of its middle, in the terms of `seen_at`.
fn murk_gathered(s:Murk, metres:f32, seen_at:f32, middle:f32, left:f32)->MurkSums {
    let share=murk_cover(s.take.xy,metres);
    // A cloud holds either silt or air.
    let air=select(0.,1.,s.load.z>s.load.x);
    return MurkSums(s.load*metres,vec4f(seen_at,MURK_THICK*s.at.w,left,1.)*share,
        share*vec4f(vec2f(1.,middle)*(1.-air),vec2f(1.,middle)*air));
}
/// The pixel of the picture that a texel of the clouds stands for.
fn murk_pixel(clip:vec2f)->vec2f { return (floor(clip)*2.+0.5)*frame.viewport.zw; }
@fragment fn murk_below_fs(s:Murk)->MurkSums {
    if inspect_material() { discard; }
    let uv=murk_pixel(s.clip.xy);
    let ray=normalize(unproject(uv,0.5)-frame.eye.xyz);
    let z=behind_depth(uv);
    // The part of the line of sight that is in the water and in front of things.
    var end=1e4;
    if z>0. { end=length(unproject(uv,z)-frame.eye.xyz); }
    var start=0.;
    var mirrors=1.;
    let rise=s.take.z-frame.eye.y;
    let up=rise/max(ray.y,1e-4);
    if s.way.w>0. {
        mirrors=murk_mirrors(ray.y);
        if ray.y<=1e-4 || end<up || mirrors<=0. { discard; }
        start=up;
        end=1e4;
    } else if rise>0. { if ray.y>1e-4 { end=min(end,up); } }
    else if ray.y<-1e-4 { start=rise/ray.y; }
    else { discard; }
    if end<=start { discard; }
    var t=murk_through(s,frame.eye.xyz,ray,start,end,dot(s.at.xyz-frame.eye.xyz,ray)*2.*frame.focus.w*frame.viewport.w);
    if t.x<=0. { discard; }
    t.x*=mirrors;
    let height=mix(ray.y*t.y,2.*rise-ray.y*t.y,s.way.w);
    // What hangs over it takes light from it. Each brings its own into the sum: that of
    // one place for all would jump where the nearest of them ends.
    return murk_gathered(s,t.x,t.y,t.y+s.at.w,murk_left(s.column,s.load.y/max(s.load.x,1e-6),height));
}
const POOL_STEPS=16;
/// Silt and bubbles of the pool itself, which is as murky from the bed to its surface,
/// and of their image in that surface, down to a bed 2 m below, by assumption.
@fragment fn murk_pool_fs(f:Fullscreen)->MurkSums {
    if inspect_material() { discard; }
    let uv=murk_pixel(f.clip.xy);
    let ray=normalize(unproject(uv,0.5)-frame.eye.xyz);
    let z=behind_depth(uv);
    var end=400.;
    if z>0. { end=length(unproject(uv,z)-frame.eye.xyz); }
    let rise=pool_at(frame.eye.xz).x;
    var from_m=0.;
    var up=1e4;
    let mirrors=murk_mirrors(ray.y);
    if rise>0. {
        if ray.y>1e-4 { up=rise/ray.y; }
        if end>up { end=up+select(0.,2./max(ray.y,0.02),mirrors>0.); }
    } else if ray.y<-1e-4 { from_m=rise/ray.y; }
    else { discard; }
    let first=from_m;
    let dice=pixel_dice(f.clip.xy);
    var load=vec3f(0.);
    var thick=0.;
    var seen=vec4f(0.); // light, distance, metres of it, and their weight
    var open=0.;        // sun past solids, with the same weight
    var order=vec4f(0.);
    for(var i=1;i<=POOL_STEPS && from_m<end && thick<6.;i++) {
        // They lie closer where they are near, and at places of its own for each pixel.
        // Silt so thick that one step hides all behind it would show as a dome.
        let x=(f32(i)-dice)/f32(POOL_STEPS);
        var to_m=select(min(first+12.*x*sqrt(x),end),end,i==POOL_STEPS);
        let below=from_m<up;
        if below { to_m=min(to_m,up); }
        let long=to_m-from_m;
        let at=from_m+0.5*min(long,2.);
        let q=frame.eye.xyz+ray*at;
        let pool=pool_about(q.xz,min(0.35*long,0.5));
        // Metres below its surface, whose waves mirror a line of sight as well.
        let height=vec3f(at,from_m,to_m)*ray.y;
        let over=abs(pool.x-select(2.*rise-height,height,below));
        if pool.w>=0. {
            var here=pool_load(pool,over.y,over.z);
            here*=select(mirrors,1.,below);
            // Bubbles gather in torn patches, which a long step meets many of.
            let torn=1.-smoothstep(0.1,0.7,long);
            here.z*=exp(torn*(1.3*noise_at(q,0,vec3f(3.,frame.settings.z*0.7,7.)).w-0.8*torn));
            let pale=here.y/max(here.x,1e-6);
            let body=murk_body(vec4f(here,0.));
            let hides=(dot(body.absorb,MURK_WEIGHTS)+body.veil)*long;
            if hides>1e-4 {
                let share=exp(-thick)*(1.-exp(-hides));
                let clear=water_medium(0.,0.,0.);
                let k=pool_medium(pool,over.x);
                let left=pool_lit(k,pool,over.x).left*exp((clear.fade-k.fade)*over.x);
                let p=vec3f(q.x,frame.eye.y+pool.x-over.x,q.z);
                open+=share*unblocked_at(p,frame.sun.xyz,water_down(p));
                seen+=share*vec4f(dot(left,MURK_WEIGHTS)*murk_left(murk_column(q),pale,pool.x-over.x),at,long,1.);
                load+=here*long;
                let air=1.-murk_body(vec4f(here.xy,0.,0.)).veil/max(body.veil,1e-6);
                order+=share*vec4f(vec2f(1.,at)*(1.-air),vec2f(1.,at)*air);
                thick+=hides;
            }
        }
        from_m=to_m;
    }
    if seen.w<1e-3 { discard; }
    open/=seen.w;
    seen/=seen.w;
    let veil=water_medium(load.x,load.y/max(load.x,1e-6),load.z).veil;
    return MurkSums(vec4f(load,veil*open),vec4f(seen.yz,seen.x,1.)*(1.-exp(-thick)),order);
}
@fragment fn murk_above_fs(s:Murk)->MurkSums {
    if inspect_material() { discard; }
    let dry=s.p-frame.eye.xyz;
    let far=length(dry);
    // Water may stand on top of something solid, such as a deck, which hides all
    // below. Beside the edge of it the finer picture still needs the cloud.
    let here=water_project(s.p);
    var open=false;
    for(var i=0;i<4;i++) {
        let to=vec2f(f32(i&1)*5.-2.5,f32(i>>1)*5.-2.5)*frame.viewport.zw;
        open=open || behind_depth(here.xy+to)*here.z<frame.phase.w;
    }
    if !open { discard; }
    let ray=refract(dry/far,vec3f(0.,1.,0.),1./1.333);
    // Something solid ends it where the picture shows that at the depth of the
    // cloud. What stands in front of the surface does not.
    let along=max(dot(s.at.xyz-s.p,ray),0.);
    let q=s.p+ray*along;
    let there=water_project(q);
    let z=behind_depth(there.xy);
    var end=1e4;
    if z>0. && frame.phase.w/z>here.z {
        let way=q-frame.eye.xyz;
        end=along+(frame.phase.w/(z*there.z)-1.)*way.y/ray.y;
    }
    // Something thin, such as a floor, may cross the ray before that.
    for(var i=1;i<4;i++) {
        let t=along*0.25*f32(i);
        let on=water_project(s.p+ray*t);
        let solid=frame.phase.w/max(behind_depth(on.xy),1e-6);
        if solid>here.z && solid<on.z && on.z-solid<0.3+0.3*t { end=min(end,t); break; }
    }
    let t=murk_through(s,s.p,ray,0.,end,far*2.*frame.focus.w*frame.viewport.w);
    if t.x<=0. { discard; }
    let deep=s.take.z-s.p.y-ray.y*t.y;
    return murk_gathered(s,t.x,deep,deep-ray.y*s.at.w,1.);
}

struct MurkLid {
    @builtin(position) clip:vec4f,
    @location(0) q:vec2f,  // deviations from the middle
    @location(1) uv:vec2f, // in its half of the chart
    @location(2) @interpolate(flat) load:vec4f, // see `murk_chart`
}
@vertex fn murk_chart_vs(m:Murky, @builtin(vertex_index) corner:u32)->MurkLid {
    var out:MurkLid;
    let part=corner/6u;
    let pool=frame.pools[part];
    // One that is narrower than a texel is spread over it.
    let texel=2./(f32(textureDimensions(pool_chart).x)*max(pool.z,1e-6));
    let wide=sqrt(m.at.w*m.at.w+0.1*texel*texel);
    out.q=3.*murk_corner(corner%6u);
    out.uv=(m.at.xz+wide*out.q-pool.xy)*pool.z;
    out.clip=vec4f(vec2f(out.uv.x+f32(part)-1.,1.-2.*out.uv.y),0.5,1.);
    if pool.z==0. { out.clip=vec4f(0.,0.,-1.,1.); }
    let column=MURK_THICK*m.at.w*m.at.w*m.at.w/(wide*wide)*m.load.xz;
    let turn=water_medium(column.x,0.,column.y).turn;
    let height=m.at.y-frame.eye.y;
    out.load=vec4f(column,turn*height,turn*(height*height+m.at.w*m.at.w));
    return out;
}
@fragment fn murk_chart_fs(s:MurkLid)->@location(0) vec4f {
    if any(s.uv!=clamp(s.uv,vec2f(0.),vec2f(1.))) { discard; }
    return s.load*exp(-0.5*dot(s.q,s.q));
}
/// Light of all clouds on a line of sight, and the share that they hide, or the share
/// that they let through for an eye above, as `behind_clouds` has it. Below the
/// surface one sees what the water above leaves of the daylight, turned by a level
/// cloud of that thickness: from above what it sends back, and from below all.
@fragment fn murk_lit_below_fs(f:Fullscreen)->@location(0) vec4f {
    let front=textureLoad(murk_fronts,vec2i(f.clip.xy),0);
    if front.a<1e-3 { return vec4f(0.); }
    let load=textureLoad(murk_loads,vec2i(f.clip.xy),0);
    let body=murk_body(load);
    let ray=normalize(unproject(murk_pixel(f.clip.xy),0.5)-frame.eye.xyz);
    let p=frame.eye.xyz+ray*(front.x/front.a);
    let clear=water_medium(0.,0.,0.);
    let cloud=murk_sends(load,textureLoad(murk_orders,vec2i(f.clip.xy),0),clear.absorb,front.y/front.a);
    let sent=cloud+clear.shine*(1.-cloud);
    // Into the shade of a thing light comes from its sides. Under a cloud that comes
    // through as much of the same cloud, so there it gets dark.
    let day=water_shaded(mix(CLOUD_SHADE,1.,body.sunlit))*exp(-clear.fade*abs(water_over(p)))
        *mix(frame.picture.water_light_in_clouds,1.,saturate(front.z/front.a));
    let light=day*0.31831*water_around(sent,ray.y);
    return vec4f(murk_seen(p,light),1.)*front.a;
}
@fragment fn murk_lit_above_fs(f:Fullscreen)->@location(0) vec4f {
    let front=textureLoad(murk_fronts,vec2i(f.clip.xy),0);
    if front.a<1e-3 { return vec4f(0.,0.,0.,1.); }
    let load=textureLoad(murk_loads,vec2i(f.clip.xy),0);
    let body=murk_body(load);
    let dry=normalize(unproject(f.uv,0.5)-frame.eye.xyz);
    let down=sqrt(1.-(1.-dry.y*dry.y)/1.777);
    let clear=water_medium(0.,0.,0.);
    let cloud=murk_sends(load,textureLoad(murk_orders,vec2i(f.clip.xy),0),clear.absorb,front.y/front.a);
    let light=water_shaded(mix(CLOUD_SHADE,1.,body.sunlit))*exp(-(clear.fade+clear.absorb/down)*max(front.x/front.a,0.))
        *0.31831*water_out(cloud);
    // What is not hidden shows itself, so the light is that of the share in front.
    return vec4f(light/max(murk_cover(vec2f(2.*dot(body.absorb,MURK_WEIGHTS),body.turn),1.),1e-4)*front.a,1.-front.a);
}
/// Shafts of sunlight between the eye and whatever ends its sight, dimmed by the clouds
/// that are in the picture already. They are as soft as those.
@fragment fn murk_shafts_fs(f:Fullscreen)->@location(0) vec4f {
    if inspect_material() { discard; }
    let uv=murk_pixel(f.clip.xy);
    let ray=normalize(unproject(uv,0.5)-frame.eye.xyz);
    let z=behind_depth(uv);
    var end=400.;
    if z>0. { end=length(unproject(uv,z)-frame.eye.xyz); }
    let rise=pool_at(frame.eye.xz).x;
    if rise>0. && ray.y>1e-4 { end=min(end,rise/ray.y); }
    beams_dice=pixel_dice(f.clip.xy);
    return vec4f(depths_shafts(frame.eye.xyz+ray*end),0.);
}
/// Lay that over the finer picture from below. At the rim of something solid it takes
/// the texels that end at the same depth. Three by three of them hold as many places
/// of `pixel_dice`.
@fragment fn murk_lay_fs(f:Fullscreen)->@location(0) vec4f {
    let at=vec2i(f.clip.xy);
    let last=vec2i(textureDimensions(behind_clouds))-1;
    let here=1./max(textureLoad(behind_z,at,0),1e-6);
    var sum=vec4f(0.);
    var all=0.;
    for(var i=0;i<16;i++) {
        let texel=at/2+vec2i(i&3,i>>2)-1;
        let wide=saturate(2.-abs(vec2f(texel)-0.5*vec2f(at)));
        let share=wide.x*wide.y;
        if share<=0. || any(texel<vec2i(0)) || any(texel>last) { continue; }
        let there=1./max(textureLoad(behind_z,texel*2,0),1e-6);
        let alike=share/(0.02+abs(there-here)/min(there,here));
        sum+=alike*textureLoad(behind_clouds,texel,0);
        all+=alike;
    }
    return sum/all;
}

struct Bubble {
    @builtin(position) clip:vec4f,
    @location(0) q:vec2f,
    @location(1) @interpolate(flat) ray:vec3f,   // of the line of sight in the water
    @location(2) @interpolate(flat) seen:vec3f,  // from here to the eye: what is left of light,
    @location(3) @interpolate(flat) haze:vec3f,  // and what the water adds
    @location(4) @interpolate(flat) over:vec4f,  // water over it, its share of a pixel, its height over its width as seen,
                                                 // and how flat its lower side is, 0 to 1
    @location(5) @interpolate(flat) up:vec3f,    // along its short axis, across the line of sight
}
/// The largest that stays whole, as `bubble::LARGEST` has it.
const BUBBLE_LARGEST=0.073;
fn bubble_vertex(m:Murky, vertex:u32, above:bool)->Bubble {
    var out:Bubble;
    out.clip=vec4f(0.,0.,-1.,1.);
    let k=vertex/6u;
    if k>=m.crowd.x { return out; }
    let dice=body_dice(m.crowd.y,k);
    let bell=body_bell(dice);
    // A number of its own, or the large ones would all lie on one side.
    let own=body_dice(m.crowd.y^0x9e3779b9u,k);
    let turn=m.bubble.w+6.2831853*own.x;
    let swing=m.bubble.z*vec2f(cos(turn),sin(turn));
    // Those that one sees singly are at the edge, where the cloud no longer hides them.
    // Each rises with the whole cloud and is gone where that takes it to the surface.
    let at=m.at.xyz+vec3f(0.,bitcast<f32>(m.crowd.z),0.)+1.5*m.at.w*bell.xyz+vec3f(swing.x,0.,swing.y);
    let over=m.at.y+m.load.w-at.y;
    // The number of a size falls with its power -10/3 (Deane and Stokes 2002).
    let size=0.6*min(pow(max(1.-own.y,1e-4),-0.4286),4.);
    let d=min(m.bubble.x*size,BUBBLE_LARGEST);
    // Larger ones are flatter, as `bubble::flatness` has it.
    let height=max(1./(1.+(1./m.bubble.y-1.)*pow(d/m.bubble.x,1.514)),0.24);
    if over<0.3*d { return out; }
    // Where it seems to be, and how much nearer than it is.
    var shown=at;
    var closer=1.;
    if above {
        if frame.eye.y<at.y+over+0.01 { return out; }
        shown=murk_rises(at,over);
        let there=water_project(at);
        let hides=frame.phase.w/max(behind_depth(there.xy),1e-9);
        if hides<there.z && hides>water_project(shown).z { return out; }
    }
    let way=shown-frame.eye.xyz;
    let far=length(way);
    if far<2.*LOOSE_NEAR { return out; }
    let ray=way/far;
    out.ray=ray;
    var pixel=far*frame.focus.w*frame.viewport.w;
    if above {
        let path=length(at-shown);
        out.ray=(at-shown)/max(path,1e-6);
        out.seen=exp(-water_medium(0.,0.,0.).absorb*path)*0.52;
        closer=far/(far+0.75*path);
        pixel*=2.;
    } else {
        out.haze=murk_seen(at,vec3f(0.));
        out.seen=murk_seen(at,vec3f(1.))-out.haze;
    }
    // Its short axis points along its way (Ellingsen and Risso 2001), which leans to
    // the side it swings to. How far, 27 degrees at most, is an assumption.
    let lean=0.5*m.bubble.z/(1.6*m.bubble.x);
    let axis=normalize(vec3f(-lean*sin(turn),1.,lean*cos(turn)));
    let seen=dot(axis,ray);
    let up=normalize(axis-ray*seen+vec3f(0.001,0.,0.));
    let side=cross(ray,up);
    out.up=up;
    // One sees its whole width along that axis.
    let through=dot(axis,out.ray);
    let flat=sqrt(mix(height*height,1.,through*through));
    let wide=0.5*d*pow(height,-0.3333)*closer;
    let least=max(wide,0.7*pixel);
    out.q=murk_corner(vertex%6u);
    out.clip=frame.view_proj*vec4f(shown+least*(side*out.q.x+up*out.q.y*flat),1.);
    out.over=vec4f(over,(wide*wide)/(least*least),flat,1.-smoothstep(0.24,0.5,flat));
    return out;
}
@vertex fn bubble_below_vs(m:Murky, @builtin(vertex_index) i:u32)->Bubble { return bubble_vertex(m,i,false); }
@vertex fn bubble_above_vs(m:Murky, @builtin(vertex_index) i:u32)->Bubble { return bubble_vertex(m,i,true); }

/// Air mirrors all light that meets it at more than 48.6 degrees from straight on. On a
/// ball that is farther out than three quarters of its radius, and through the middle
/// one looks as through a weak lens. A flat one mirrors nearly everywhere: the sky with
/// its top and the bed with its foot. A cap is flat below.
@fragment fn bubble_fs(s:Bubble)->@location(0) vec4f {
    if inspect_material() { discard; }
    let low=select(1.,1.-0.6*s.over.w,s.q.y<0.);
    let q=vec2f(s.q.x,s.q.y/low);
    let r2=dot(q,q);
    if r2>1. { discard; }
    let ray=s.ray;
    let up=normalize(s.up-ray*dot(s.up,ray));
    let side=cross(ray,up);
    let n=normalize(side*q.x+up*(q.y/(low*s.over.z))-ray*sqrt(1.-r2));
    let r=reflect(ray,n);
    let m=water_medium(0.,0.,0.);
    // Within Snell's window it shows the sky, and beside it the water.
    let day=water_daylight()*exp(-m.fade*s.over.x)*0.31831;
    let sky=smoothstep(0.6,0.72,r.y);
    var light=mix(murk_light(m,s.over.x,r.y),1.777*day,sky);
    let sun=water_sun();
    light+=day*24.*smoothstep(0.97,0.995,dot(r,sun))*frame.sun.w;
    let rim=smoothstep(0.70,0.78,length(cross(ray,n)));
    let share=mix(0.10,1.,rim)*s.over.y;
    return vec4f((light*s.seen+s.haze)*share,share);
}
