// Water as something that light passes through, the same for an eye above it
// and one below. Distances are in metres, coefficients per metre for the red,
// green and blue of the display.

/// How a column of water treats light.
struct Medium {
    absorb:vec3f, // taken out of it
    turn:f32,     // turned back by clouds of silt and air, for light from all sides
    veil:f32,     // what clouds take from a picture by bending its light
    lost:vec3f,   // what a picture loses on its way, taken or bent by more than 10 degrees
    fade:vec3f,   // how fast daylight fades with depth, but for what `turn` takes
    shine:vec3f,  // share of the daylight that deep water sends back up between its clouds
}
/// Mean width of the bubbles in stirred water by volume. Most of the air under a
/// breaking wave is in bubbles above 2 mm (Deane and Stokes 2002).
const BUBBLE_M=0.0025;
/// How pale the three classes of suspended grains are, the coarsest first.
const GRAINS_PALE=vec3f(0.90,0.80,0.70);
/// `silt` is the cross section of suspended grains per volume, 3φ/(2D)
/// summed over the three classes of the transport model, `pale` how pale they
/// are, `air` the cross section of bubbles per volume.
///
/// The bands come from daylight on a bed of brown sand, seen through 1 to 8 m
/// of water with the eye's three curves. Pure water after Pope and Fry 1997
/// then takes 0.268, 0.049 and 0.002 per metre of red, green and blue, and
/// sends back half of what it scatters, 0.0045 at 450 nm with the power 4.3 (Morel 1974).
/// The rest can be turned, and is a clear lake over sand at rest. Its dissolved matter takes
/// 0.05 per metre at 440 nm, a little more than Crater Lake (0.03, Boss and others 2007) and a
/// quarter of the clearest of the Pomeranian lakes (0.20, Ocean Science 12, 1013, 2016),
/// and falls by 0.017 per nm. A third of a gram of dust hangs in each cubic metre.
/// Dust scatters 0.5 m² per gram, 6.6 of its cross sections (Babin and others
/// 2003), and takes 0.02 m² per gram at 443 nm, falling by 0.0123 per nm: half
/// of what Babin, Stramski and others 2003 found along coasts, because this
/// dust is mostly quartz. Of the light that particles scatter, 1.8 % goes back
/// and 33 % turns by more than 10 degrees (the mean of Petzold's waters,
/// SIO 72-78).
///
/// Stirred silt takes what makes a thick cloud of it as brown and dark as wet loam,
/// by assumption: 10YR 3/3 in Munsell's book. Of sand it is 10YR 4/3. Bubbles take
/// nothing. Rays traced through a
/// ball of air in water by Snell and Fresnel turn with a mean cosine of 0.69, and
/// 93 % of them by more than 10 degrees. Three quarters of what is missing to one is
/// what they turn back of light from all sides (two streams, Eddington).
fn water_medium(silt:f32, pale:f32, air:f32)->Medium {
    var m:Medium;
    // The dust that never settles is as pale as the hills.
    let dust=frame.picture.water_dust;
    m.absorb=vec3f(0.268,0.049,0.002)+frame.picture.water_dissolved_matter*vec3f(0.002,0.14,0.84)+dust*vec3f(0.010,0.077,0.28)
        +silt*5.*(1.-pale)*vec3f(0.165,0.291,0.684);
    let clear=vec3f(0.0005,0.0010,0.0021);
    // Four thirds of what goes back of a straight ray, so that a thin cloud agrees
    // with Kirk's equation below.
    m.turn=1.33*0.12*silt+0.232*air;
    // Share of the light in the water that goes up again (Kirk 1984, equation 3).
    m.shine=0.33*(dust*0.8*0.12+clear)/(m.absorb+0.33*(clear+0.12*dust));
    let scatter=0.02+6.6*(silt+dust);
    m.veil=0.33*6.6*silt+0.93*air;
    m.lost=m.absorb+vec3f(0.33*(0.02+6.6*dust)+m.veil);
    // Kirk 1984, equations 1 and 11, for the cosine of the sun's rays below.
    let mu=water_sun().y;
    m.fade=sqrt(m.absorb*m.absorb+(0.425*mu-0.19)*scatter*m.absorb)/mu;
    return m;
}
/// Kubelka and Munk 1931, for a cloud with nothing behind it: `turn` and `absorb`
/// times the metres through it. Light from all sides goes twice as far as that.
struct Cloud {
    sent:vec3f, // share of the light from all sides that it sends back
    left:vec3f, // share that gets through, besides what `absorb` takes on the way
}
fn water_cloud(turn:f32, absorb:vec3f)->Cloud {
    let s=max(turn,1e-5);
    // Without any loss all of this would be 0/0.
    let a=1.+2.*max(absorb/s,vec3f(1e-4));
    let b=sqrt(a*a-1.);
    let e=exp(-2.*b*s);
    let whole=1./(a+b-e/(a+b));
    return Cloud((1.-e)*whole,2.*b*exp(2.*absorb-b*s)*whole);
}
/// Light that leaves the water, per daylight on it, when `sent` of what comes down
/// goes up below the surface. The surface mirrors 0.48 of light from all sides
/// back down, and what gets out spreads over 1.777 times the angle.
fn water_out(sent:vec3f)->vec3f { return 0.52*sent/(1.-0.48*sent); }
/// Light in water that goes on in all directions, along a line of sight that rises by
/// `rise`, per light that comes down. `sent` of that goes back up. Far from its surface
/// light spreads around the vertical like an ellipse, 1/(1 - k cos), which holds for
/// matter that scatters to all sides alike (Preisendorfer 1957, SIO 58-42, equation 28).
/// From the side this is within a quarter of that ellipse for any `sent`.
fn water_around(sent:vec3f, rise:f32)->vec3f {
    let up=max(sent,vec3f(1e-6));
    return 2.*up/((1.+up)-(1.-up)*rise);
}
/// Direction to the sun as a fish sees it.
fn water_sun()->vec3f {
    let flat=frame.sun.xz*(1./1.333);
    return vec3f(flat.x,sqrt(max(1.-dot(flat,flat),0.)),flat.y);
}
/// Daylight on a level face just below the surface.
fn water_daylight()->vec3f { return water_shaded(1.); }
/// The same where `sunlit` of the sun arrives that clouds let through to the eye. In
/// water one sees no farther than that holds.
fn water_shaded(sunlit:f32)->vec3f {
    return 0.95*(frame.ambient.rgb+frame.insolation.rgb*(frame.sun.w*max(frame.sun.y,0.)*sunlit*frame.deck[7].y));
}

// The water around the eye as seen from straight above, while the lens is in
// it or close to it: height of its surface over the eye, `silt`, the same
// times `pale`, and metres of air in its bubbles, one above the other. Dry land
// counts as a surface with nothing below, and with -1 m of air.
@group(0) @binding(18) var pool_chart: texture_2d_array<f32>;
fn pool_at(p:vec2f)->vec4f {
    let near=(p-frame.pools[0].xy)*frame.pools[0].z;
    let off=abs(near-0.5);
    let far=smoothstep(0.40,0.47,max(off.x,off.y));
    var sum=vec4f(0.);
    if far<1. { sum=(1.-far)*textureSampleLevel(pool_chart,optical_sampler,near,0,0.); }
    if far>0. {
        let wide=(p-frame.pools[1].xy)*frame.pools[1].z;
        sum+=far*textureSampleLevel(pool_chart,optical_sampler,wide,1,0.);
    }
    sum.x+=frame.pools[0].w-frame.eye.y;
    return sum;
}
/// Wet band left behind by receding water on the near chart: x is pore dampness,
/// y is the glossy surface film that drains sooner.
fn pool_swash(p:vec2f)->vec2f {
    if frame.pools[0].z==0. { return vec2f(0.); }
    let near=(p-frame.pools[0].xy)*frame.pools[0].z;
    let off=abs(near-0.5);
    let fade=1.-smoothstep(0.40,0.47,max(off.x,off.y));
    if fade<=0. { return vec2f(0.); }
    return fade*textureSampleLevel(pool_chart,optical_sampler,near,2,0.).rg;
}
/// The same with the silt and bubbles of the water around it, as far as `reach` metres.
fn pool_about(p:vec2f, reach:f32)->vec4f {
    let here=pool_at(p);
    var sum=vec3f(here.yz,max(here.w,0.));
    for(var i=0;i<4;i++) {
        let q=pool_at(p+reach*vec2f(f32(i&1)*2.-1.,f32(i>>1)*2.-1.));
        sum+=vec3f(q.yz,max(q.w,0.));
    }
    return vec4f(here.x,0.2*sum.xy,select(0.2*sum.z,here.w,here.w<0.));
}
/// Bubbles of that width rise at 0.25 m/s, and stirred water keeps them for 0.55 s.
/// So they thin out downwards by a factor of e on so many metres, and in less water
/// most have come up.
const BUBBLES_HANG_M=0.14;
/// The water on a way from `from` to `to` metres below its surface, on average. A step
/// longer than the bubbles hang down would meet or miss them by chance.
fn pool_between(pool:vec4f, from_m:f32, to_m:f32)->Medium {
    let load=pool_load(pool,from_m,to_m);
    return water_medium(load.x,load.y/max(load.x,1e-6),load.z);
}
/// What it holds there: silt, the same times how pale, and air.
fn pool_load(pool:vec4f, from_m:f32, to_m:f32)->vec3f {
    let a=from_m/BUBBLES_HANG_M;
    let b=to_m/BUBBLES_HANG_M;
    // No bubbles hang in the air.
    let mean=select(abs(exp(-max(a,0.))-exp(-max(b,0.)))/max(abs(a-b),1e-3),exp(-max(a,0.)),abs(a-b)<0.01);
    let air=max(pool.w,0.)*mean/BUBBLES_HANG_M;
    let silt=max(pool.y,0.);
    return vec3f(silt,clamp(pool.z,0.,silt),1.5*air/BUBBLE_M);
}
/// The water `over` metres below its surface.
fn pool_medium(pool:vec4f, over:f32)->Medium { return pool_between(pool,over,over); }
/// Daylight between the clouds of a pool.
struct Lit {
    left:vec3f,   // share that they leave of it, besides what `fade` tells
    upward:vec3f, // share of that which comes back up from below
}
/// The same for a place `over` metres down in a medium of `pool_medium`. Silt reaches
/// half a metre farther down, by assumption.
fn pool_lit(m:Medium, pool:vec4f, over:f32)->Lit {
    let below=0.5;
    let silt=1.33*0.12*max(pool.y,0.);
    // All bubbles, and those below.
    let whole=0.232*1.5*max(pool.w,0.)/BUBBLE_M;
    let under=whole*exp(-over/BUBBLES_HANG_M);
    let down=water_cloud(silt*below+under,m.absorb*below);
    let all=water_cloud(silt*(over+below)+whole,m.absorb*(over+below));
    return Lit(all.left/max(down.left,vec3f(1e-20)),down.sent+m.shine*(1.-down.sent));
}
/// Light finds its way into the shade of a cloud from the parts beside it. Share of
/// the sun that is left in full shade, by assumption.
const CLOUD_SHADE=0.3;
/// Daylight reaching `over` metres below the surface of `pool`, relative to open
/// daylight at the surface. Shared by underwater shading and camera exposure so
/// thick silt cannot blow exposure open while shaded clouds stay clamped.
fn pool_daylight(pool:vec4f, over:f32)->vec3f {
    if over<=0. { return vec3f(1.); }
    let m=pool_medium(pool,over);
    let clear=water_medium(0.,0.,0.);
    let left=exp((clear.fade-m.fade)*over)*pool_lit(m,pool,over).left;
    return exp(-clear.fade*over)*mix(vec3f(frame.picture.water_light_in_clouds),vec3f(1.),left);
}
/// Metres of water over a point, below zero in the air.
fn water_over(p:vec3f)->f32 { return pool_at(p.xz).x-(p.y-frame.eye.y); }
/// How much the chart says about a place: all within it, and nothing at its rim or without one.
fn pool_known(at:vec2f)->f32 {
    if frame.pools[0].z==0. { return 0.; }
    let off=abs((at-frame.pools[1].xy)*frame.pools[1].z-0.5);
    return 1.-smoothstep(0.40,0.48,max(off.x,off.y));
}
/// Metres of water that the sun comes through to a point: none in the air and on dry
/// land, whose bumps are finer than the chart, and none any more at the chart's rim.
fn water_down(p:vec3f)->f32 {
    let known=pool_known(p.xz);
    if known<=0. { return 0.; }
    let pool=pool_at(p.xz);
    return max(pool.x-(p.y-frame.eye.y),0.)*clamp(1.+pool.w,0.,1.)*known;
}
/// A place `over` metres under water, moved to where the sun would light it if its
/// rays went on straight below the surface: onto the same ray, as far from where
/// that comes in. So solids that throw shadows on each other under water, or into
/// it, lie on one straight line there, and the shadow maps hold them like that. At
/// the surface nothing moves.
fn water_unbent(p:vec3f, over:f32)->vec3f {
    let sun=water_sun();
    return p+(sun-frame.sun.xyz)*(max(over,0.)/sun.y);
}

// Sunlight below ripples, in tiles of 9 m that repeat, at four depths: how many
// times the light of a flat surface arrives at a place. One on average.
@group(0) @binding(19) var sun_net: texture_2d_array<f32>;
/// Depth of a layer in metres, 0.25 to 5.
fn net_depth(layer:f32)->f32 { return 0.25*pow(20.,layer*(1./3.)); }
/// The light in a ray that met the surface at `q` and came down `over` metres.
fn net_at(q:vec2f, over:f32)->f32 {
    let uv=(q+frame.fine.xz)*(1./9.);
    let x=clamp(log(max(over,0.01)*4.)*(3./2.995732),0.,3.);
    let i=min(floor(x),2.);
    let a=textureSampleLevel(sun_net,pack_sampler,uv,i32(i),0.).r;
    let b=textureSampleLevel(sun_net,pack_sampler,uv,i32(i)+1,0.).r;
    return mix(1.,mix(a,b,x-i),smoothstep(0.,0.25,over));
}
/// How many times the sunlight of a flat surface arrives at a point `over` metres
/// under water. Waves of the simulation gather it under their crests, and the
/// ripples on them draw a net.
fn water_focus(p:vec3f, n:vec3f, over:f32)->f32 {
    // The net is not drawn far from water.
    if frame.lens.z==0. { return 1.; }
    if over<=0.01 { return 1.; }
    let sun=water_sun();
    var q=p.xz+sun.xz*(over/sun.y);
    // Light bends by a quarter of the slope it meets.
    let k=0.25*over;
    let e=0.2;
    let pool=pool_at(q);
    let h=pool.x;
    let x=vec2f(pool_at(q-vec2f(e,0.)).x,pool_at(q+vec2f(e,0.)).x)-h;
    let z=vec2f(pool_at(q-vec2f(0.,e)).x,pool_at(q+vec2f(0.,e)).x)-h;
    let gather=clamp((1.+k*(x.x+x.y)/(e*e))*(1.+k*(z.x+z.y)/(e*e)),0.4,2.5);
    q-=k*vec2f(x.y-x.x,z.y-z.x)*(0.5/e);
    // Threads narrower than a pixel blend into the mean.
    let way=frame.eye.xyz-p;
    let range=length(way);
    let pixel=range*frame.focus.w*frame.viewport.w/max(abs(dot(n,way))/max(range,1e-4),0.08);
    // Silt turns the light by more than the ripples do.
    let murk=exp(-2.*max(pool.y,0.)*over);
    let net=mix(1.,net_at(q,over),murk*(1.-smoothstep(0.012,0.06,pixel)));
    return net/mix(1.,gather,murk);
}
