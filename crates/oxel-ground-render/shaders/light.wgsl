/// Surface kind where an existing style or surface keeps a distinct lighting formula.
const SURFACE_PLAIN: u32 = 0u;
const SURFACE_GROUND: u32 = 1u;
const SURFACE_CROWN: u32 = 2u;
const SURFACE_SKIN: u32 = 3u;
const SURFACE_GLOBE: u32 = 4u;
const SURFACE_TREE: u32 = 5u;    // and whatever else a crowd is of

fn leaf_light() -> vec4f {
    return vec4f(frame.picture.woods_red_through_leaves, frame.picture.woods_green_through_leaves,
                 frame.picture.woods_blue_through_leaves, frame.picture.woods_sun_through_leaves);
}

/// Opaque matter at a point, before light meets it. Roughness is perceptual.
/// Metres between two vertices of the ground there.
fn spacing_at(p:vec3f)->f32 { return max(0.140625,distance(p.xz,frame.focus.xz)*(1./60.)); }
struct Material {
    albedo: vec3f,
    roughness: f32,
    metal: f32,
    porous: f32,      // share of dry crumbs with hollows between them, that mirrors little
    n: vec3f,         // shading normal in world space
    outer: vec3f,     // geometric normal for shadows, occluders, clearcoat and skin
    open: f32,        // share of the sky left open by fine hollows
    sun: f32,         // share of direct sun left open by fine relief or leaves
    emissive: vec3f,  // light of its own, linear radiance
    through: vec3f,   // colour of light let through a thin sheet
    through_sun: f32, // share of direct sun passing through it
    wet: f32,         // share wetted by a film of rain, before snow
    snow: f32,        // share under fresh snow
    film: f32,        // exposed water film on a ground surface
    burst: f32,       // weight of raindrop splash crowns
    coat: f32,        // clearcoat sky reflection share
    ink: f32,         // contour ink share (survey) or ocean share (globe)
    height: f32,      // metres over sea (globe)
    owner: u32,       // baked occluder slot (0..4 on pickup, >= 5 elsewhere)
    kind: u32,        // SURFACE_*
}

fn material(albedo: vec3f, roughness: f32, metal: f32, n: vec3f) -> Material {
    var m: Material;
    m.albedo = albedo;
    m.roughness = roughness;
    m.metal = metal;
    m.n = n;
    m.outer = n;
    m.open = 1.;
    m.sun = 1.;
    m.owner = 9u;
    return m;
}
/// The background has the clouds one by one, all others their mean, below zero.
var<private> sky_clear: f32 = -1.;
/// Clear and overcast radiance for a direction above the horizon.
fn sky_above(ray: vec3f) -> vec3f {
    let y = clamp(ray.y,0.,1.);
    let mu = clamp(dot(ray,frame.solar.xyz), -1.,1.);
    let uv = sqrt(vec2f(0.5*(1.-mu),y));
    let size = vec2f(textureDimensions(clear_sky));
    let clear = textureSampleLevel(clear_sky,optical_sampler,
        (uv*(size-1.)+0.5)/size, 0, 0.).rgb;
    let overcast = frame.cloud.xyz * (3.*(1.+2.*y)/(7.*3.14159265));
    return mix(overcast,clear,select(frame.ambient.w,sky_clear,sky_clear>=0.));
}
/// What shines in from the air between here and something near.
fn haze_above(ray: vec3f) -> vec3f {
    if frame.solar.w==0. { return sky_above(ray); }
    let up=max(ray.y,frame.solar.w);
    let across=normalize(ray.xz+vec2f(1e-6,0.))*sqrt(1.-up*up);
    return sky_above(vec3f(across.x,up,across.y));
}
fn ground_flux()->vec3f {
    // Lambertian lower hemisphere of gravel and snow, some of it in the shade of clouds,
    // see `land` in `deck.rs`.
    let land=mix(vec3f(0.183,0.166,0.144),vec3f(0.83,0.85,0.87),frame.deck[7].z);
    return (frame.ambient.rgb+frame.insolation.rgb*(max(frame.sun.y,0.)*frame.ambient.w))*land;
}
// Real angular moments of luminance times the clamped cosine response.
// The RGB irradiance and the moments are blended before normalisation.
struct Incident {
    first:vec3f,
    second:mat3x3f,
}
fn irradiance_term(uv:vec2f, layer:i32)->vec4f {
    let a=textureSampleLevel(sky_integral,optical_sampler,uv,layer,0.);
    let closed=frame.deck[7].w;
    if closed==0. { return a; }
    return mix(a,textureSampleLevel(sky_integral,optical_sampler,uv,layer+3,0.)*frame.extinction.w,closed);
}
fn incident_uv(n:vec3f)->vec2f {
    var oct=n.xz/max(1.e-8,dot(abs(n),vec3f(1.)));
    if n.y<0. {
        oct=(1.-abs(oct.yx))*select(vec2f(-1.),vec2f(1.),oct>=vec2f(0.));
    }
    let size=vec2f(textureDimensions(sky_integral));
    return ((0.5*oct+0.5)*(size-1.)+0.5)/size;
}
/// Interpolate the five cosine integrals. Even terms describe the mean
/// on opposing walls, odd terms the excess on the side facing bright clouds.
/// A constant sky covers (1 + n.y)/2 of the projected hemisphere.
fn measured_sky(table:vec3f,n:vec3f)->vec3f {
    let weight=frame.sides[0].w;
    if weight<=0. { return table; }
    let x=frame.sides[0].rgb;
    let west=frame.sides[1].rgb;
    let z=frame.sides[2].rgb;
    let north=frame.sides[3].rgb;
    let up=frame.ambient.rgb-frame.table_sky.rgb*(1.-weight);
    let even=(x+west)*(n.x*n.x)+(z+north)*(n.z*n.z);
    let odd=(x-west)*n.x+(z-north)*n.z;
    let sky=max(vec3f(0.),up*(n.y*n.y)+weight*(even+odd));
    return table*(1.-weight)+mix(weight*ground_flux(),sky,saturate(0.5+0.5*n.y));
}
/// Sky irradiance without vehicle aperture blockers, for rough ground whose diffuse
/// occlusion is already traced by the path pass.
fn sky_ambient(n:vec3f)->vec3f {
    let a=irradiance_term(incident_uv(n),0);
    var whole=measured_sky(a.rgb,n);
    if frame.globe.w>0. { whole=globe_irradiance(whole,n); }
    return whole;
}
fn sky_irradiance(p:vec3f,n:vec3f,outer:vec3f,owner:u32)->vec3f {
    let uv=incident_uv(n);
    let layer=0;
    let a=irradiance_term(uv,layer);
    var whole=measured_sky(a.rgb,n);
    if frame.globe.w>0. { whole=globe_irradiance(whole,n); }
    let body=frame.blockers[0].center;
    if body.w==0. || dot(p-body.xyz,p-body.xyz)>144. {return whole;}
    let reciprocal=1./max(1.e-8,dot(a.rgb,vec3f(0.2126,0.7152,0.0722)));
    let b=irradiance_term(uv,layer+1)*reciprocal;
    let c=irradiance_term(uv,layer+2)*reciprocal;
    let second=mat3x3f(vec3f(b.z,c.xy),vec3f(c.x,b.w,c.z),vec3f(c.yz,1.-b.z-b.w));
    let light=Incident(vec3f(a.w*reciprocal,b.xy),second);
    var access=1.;
    for(var id=0u;id<5u;id++) {
        access*=1.-shadow_fraction(p,outer,light,id,id==owner);
    }
    // Light bouncing between the panels never leaves a cavity fully dark.
    return whole*mix(0.16,1.,access);
}
/// Half the width of the sun, rad.
const SUN_WIDE=0.00465045;
fn solar_disc(ray:vec3f) -> vec3f {
    let theta=SUN_WIDE;
    let width=min(theta,0.4452287*frame.focus.w*frame.viewport.w);
    let delta=length(ray-frame.solar.xyz);
    let area=3.14159265*(theta*theta+0.2*width*width);
    // Eyes used to the dusk would see more than the picture can hold.
    return min(frame.insolation.rgb * ((1.-smoothstep(theta-width, theta+width,delta))/area),vec3f(6.5e4));
}
/// On a planet the air gets thinner on the way up, and haze does so soon.
fn transmission(d:vec3f)->vec3f {
    if frame.globe.x==0. { return exp(-frame.extinction.rgb*length(d)); }
    let over=frame.hole.w;
    let molecules=GLOBE_MOLECULES/GLOBE_HEIGHTS.x*globe_thins(over,over+d.y,GLOBE_HEIGHTS.x);
    let specks=globe_specks()/GLOBE_HEIGHTS.y*globe_thins(over,over+d.y,GLOBE_HEIGHTS.y);
    return exp(-(molecules+specks)*length(d));
}
/// Only what is `away` metres and more towards the sun blocks it.
fn cascade_sample(coord:vec3f, layer:i32, away:f32, first:i32) -> f32 {
    // Reverse the light-space scale so the contact bias stays in metres.
    let m = frame.light[layer];
    let z = coord.z - away*length(vec3f(m[0].z,m[1].z,m[2].z));
    if z <= 0. || z >= 1. { return 1.; }
    let texel = frame.settings.w;
    let at = (coord.xy * vec2f(0.5, -0.5) + 0.5) / texel;
    let base = floor(at+0.5);
    let s = at+0.5-base;
    let i = first + layer;
    // Weights that follow the place within a texel, so that no texel shows as a square: a tent
    // three texels wide by four samples (Castano 2013). A wider one loses the shade of leaves.
    let wa = 3.-2.*s;
    let wb = 1.+2.*s;
    let a = (base-0.5+(2.-s)/wa-1.)*texel;
    let b = (base-0.5+s/wb+1.)*texel;
    return (wa.x*wa.y*shadow_tap(vec2f(a.x,a.y),i,z)+wb.x*wa.y*shadow_tap(vec2f(b.x,a.y),i,z)
           +wa.x*wb.y*shadow_tap(vec2f(a.x,b.y),i,z)+wb.x*wb.y*shadow_tap(vec2f(b.x,b.y),i,z))*(1./16.);
}
fn shadow_tap(uv:vec2f, layer:i32, z:f32)->f32 { return textureSampleCompareLevel(shadow_map,shadow_sampler,uv,layer,z); }
const SHADOW_BIAS = array<f32,CASCADES>(0.014,0.075,0.32,1.5);
// Offset along the normal, constant and slope-scaled, in metres.
const SHADOW_LIFT = array<vec2f,CASCADES>(vec2f(0.011,0.027),vec2f(0.066,0.16),vec2f(0.3,0.75),vec2f(1.5,3.4));
/// Optical depth of the haze between a point and the sun, and along the whole
/// ray, and the deviation of its matter along the ray in metres. That matter
/// counts as one round cloud of its true thickness.
fn haze_towards_sun(p:vec3f) -> vec3f {
    if frame.fine.w==0. { return vec3f(0.,0.,1.); }
    var sum=vec3f(0.);
    var scale=0.;
    var rest=1.;
    for (var i=0; i<HAZE_CASCADES; i++) {
        let c=(frame.light[i]*vec4f(p,1.)).xy;
        let share=rest*(1.-smoothstep(0.78,0.96,max(abs(c.x),abs(c.y))));
        if share>0. {
            let t=textureSampleLevel(haze_shade,optical_sampler,c*vec2f(0.5,-0.5)+0.5,i,0.);
            sum+=share*t.xyz*haze_reach(i,vec3f(0.,1.,2.));
        }
        rest-=share;
        if rest<=0. { break; }
    }
    if sum.x<1e-5 { return vec3f(0.,0.,1.); }
    let mean=sum.y/sum.x;
    let spread=sqrt(max(sum.z/sum.x-mean*mean,0.01));
    let s=(dot(p-frame.focus.xyz,frame.sun.xyz)-mean)/spread;
    return vec3f(sum.x*(0.5-0.5*tanh(0.85*s*(1.+0.12*abs(s)))),sum.x,spread);
}
const HAZE_CASCADES = 3;
/// Powers of the radius of a cascade in metres.
fn haze_reach(i:i32, power:vec3f)->vec3f {
    let m=frame.light[i];
    return pow(vec3f(inverseSqrt(m[0].x*m[0].x+m[1].x*m[1].x+m[2].x*m[2].x)),power);
}
/// Share of direct sun reaching a point through clouds, solids and haze. Specks send
/// nearly half of what they stop on within a few degrees of its course, which
/// still lights a surface from the sun's side. Under water it swings around
/// one, as ripples gather and spread the light.
fn visibility_at(p:vec3f, n:vec3f) -> f32 {
    let over = water_down(p);
    return sunlit_under(p,n,over)*sun_dimmed(p,n,over);
}
/// What haze and ripples `over` metres above a point leave of the sun there.
fn sun_dimmed(p:vec3f, n:vec3f, over:f32) -> f32 {
    return exp(-0.55*haze_towards_sun(water_unbent(p,over)).x)*water_focus(p,n,over);
}
/// The same without the haze and the ripples, on land and under water.
fn sunlit_at(p:vec3f, n:vec3f) -> f32 { return sunlit_under(p,n,water_down(p)); }
/// The same with `water_down` of the place.
fn sunlit_under(p:vec3f, n:vec3f, over:f32) -> f32 {
    let open=1.-cloud_shade(p);
    if open<=0. { return 0.; }
    return open*unblocked_at(p,n,over);
}
/// The same for solids alone, from the finest covering cascade. Each one hands
/// over to the next, and the last reaches the horizon. The sun is half a degree wide,
/// so what is far away throws a soft shadow: it comes from a wider map, whose texels
/// blur its edges as much, and the finer ones leave it out (`frame.rs`).
fn unblocked_at(p:vec3f, n:vec3f, over:f32) -> f32 { return unblocked_in(p,n,over,0); }
/// The same by the maps from the `first` one on.
fn unblocked_in(p:vec3f, n:vec3f, over:f32, first:i32) -> f32 {
    let slope = 1. - clamp(dot(n,frame.sun.xyz),0.,1.);
    var result = 0.;
    var rest = 1.;
    var far = 0.;
    for (var i=0; i<CASCADES; i++) {
        let lift = SHADOW_LIFT[i];
        let up = n*(lift.x+lift.y*slope);
        let m = frame.light[i];
        let c = (m*vec4f(water_unbent(p+up,select(0.,over-up.y,over>0.)),1.)).xyz;
        let half = haze_reach(i,vec3f(1.)).x;
        var edge = max(abs(c.x),abs(c.y));
        // It reaches as far to both sides along the light as across it.
        if i<CASCADES-1 { edge=max(edge,abs(c.z/length(vec3f(m[0].z,m[1].z,m[2].z))-(1.+NEAR_BY)*half)/half); }
        let leave = smoothstep(0.78,0.96,edge);
        if result>0. && leave<1. { result *= mix(cascade_sample(c,i,far,first),1.,leave); }
        if rest>0. && leave<1. { result += rest*(1.-leave)*cascade_sample(c,i,SHADOW_BIAS[i],first); }
        rest *= leave;
        if result+rest<=0. { return 0.; }
        far = NEAR_BY*half;
    }
    return result+rest;
}
const NEAR_BY = 1.3;
/// Where a point of a solid lies in the shadow map that is drawn. Whatever throws a
/// shadow goes through here, or its shadow would not bend where it meets water.
fn shadow_clip(p:vec3f) -> vec4f {
    return frame.light[cascade_index.x]*vec4f(water_unbent(p,water_down(p)),1.);
}
fn fresnel_schlick(cos_theta:f32, f0:vec3f)->vec3f {
    return f0+(1.-f0)*pow(clamp(1.-cos_theta,0.,1.),5.);
}
// The body and wheel occupy different depth ranges of the same 3D texture.
// Clamp the filter footprint to each range at the first and last slice.
fn shadow_fraction(p:vec3f, n:vec3f, light:Incident, id:u32, own:bool)->f32 {
    let frame_part=frame.blockers[id];
    let delta=(p-frame_part.center.xyz)*frame_part.center.w;
    let wheel=id!=0u;
    let dist2=dot(delta,delta);
    let extent=select(144.,16.,wheel);
    if dist2>=extent || frame_part.center.w==0. {return 0.;}
    let normal=rotate_frame(n,frame_part.inverse);
    let offset=select(vec3f(0.,0.4,0.),vec3f(0.),wheel);
    let bias=select(0.,select(0.105,0.045,wheel),own);
    let r=rotate_frame(delta,frame_part.inverse)-offset+normal*bias;
    let s=select(vec3f(1.55,1.24,3.10),vec3f(0.31,0.70,0.70),wheel);
    let uvw=0.5+0.5*r*inverseSqrt(r*r+s*s);
    let span=select(104.,52.,wheel);
    let start=select(0.,104.,wheel);
    let uv=vec3f(uvw.xy,(start+clamp(uvw.z*span,0.5,span-0.5))/468.);
    let a=textureSampleLevel(aperture,optical_sampler,uv,0.);
    let b=textureSampleLevel(aperture,optical_sampler,uv+vec3f(0.,0.,1./3.),0.);
    let c=textureSampleLevel(aperture,optical_sampler,uv+vec3f(0.,0.,2./3.),0.).r;
    // Rotate E[omega] and E[omega*omegaᵀ] into this component's frame.
    // The symmetric tensor in the texture has zero trace.
    let q=frame_part.inverse;
    let forward=vec4f(-q.xyz,q.w);
    let x=rotate_frame(vec3f(1.,0.,0.),forward);
    let y=rotate_frame(vec3f(0.,1.,0.),forward);
    let z=cross(x,y);
    let vx=light.second*x;
    let vy=light.second*y;
    let xx=dot(vx,x);
    let yy=dot(vy,y);
    let square=vec3f(xx,yy,1.-xx-yy);
    let mixed=vec3f(dot(vx,y),dot(vx,z),dot(vy,z));
    let linear=(a.gba*255.-128.)*(0.75/127.);
    let coeff=(b*255.-128.)/127.;
    let diag=vec3f(coeff.xy,-coeff.x-coeff.y);
    let pair=vec3f(coeff.zw,(c*255.-128.)/127.);
    let moment=a.r+dot(linear,rotate_frame(light.first,q))+dot(diag,square)+2.*dot(pair,mixed);
    return clamp(moment,0.,1.)*(1.-smoothstep(0.55*extent,extent,dist2));
}
/// Share of the ground that so much ice hides, kg/m2: `opacity` in oxel-soil.
fn snow_hides(ice:f32)->f32 {
    const HALF=0.65437;
    if ice>=23.52 { return 1.; }
    let x=saturate((ice-16.)/7.52);
    return (ice+HALF*x*x*(3.-2.*x))/(ice+HALF);
}
/// Whether what falls straight down gets to a point on a body. `owner` is the occluder
/// that the point is part of, as for `sky_irradiance`.
fn falls_on(p:vec3f, outer:vec3f, owner:u32)->f32 {
    let above=Incident(vec3f(0.,1.,0.),mat3x3f(vec3f(0.),vec3f(0.,1.,0.),vec3f(0.)));
    var open=1.;
    for(var id=0u;id<5u;id++) { open*=1.-shadow_fraction(p,outer,above,id,id==owner); }
    return smoothstep(0.35,0.75,open);
}
/// Share of a point on a body that snow hides, where so much of it lies on a level
/// top under the open sky, kg/m2.
fn snow_on(p:vec3f, outer:vec3f, snow:f32, owner:u32)->f32 {
    // Dry snow rests on slopes up to some 45 degrees.
    let lies=snow*smoothstep(0.6,0.85,outer.y);
    if lies<0.01 { return 0.; }
    return snow_hides(lies*falls_on(p,outer,owner));
}
/// The white of new snow, wherever it lies.
const FRESH_SNOW=vec3f(0.90,0.92,0.94);
/// Share of a face that rain has wetted which looks this far up. It runs down the sides
/// and leaves what looks to the ground.
fn rain_on(up:f32)->f32 { return frame.weather[2].z*smoothstep(-0.5,0.2,up); }
/// Applies a film of rain and fresh snow cover to a material's base values.
fn surface_material(raw: Material) -> Material {
    var m = raw;
    if m.wet > 0. {
        let holes = smoothstep(0.35, 0.8, m.roughness) * (1. - m.metal);
        let film = m.wet * mix(1. - 0.6 * holes, 1., smoothstep(0.9, 0.99, m.outer.y));
        m.albedo *= 1. - 0.35 * m.wet * holes;
        m.roughness = mix(m.roughness, min(m.roughness, 0.12), 0.9 * film);
    }
    if m.snow > 0. {
        m.albedo = mix(m.albedo, FRESH_SNOW, m.snow);
        m.roughness = mix(m.roughness, 0.86, m.snow);
        m.metal *= 1. - m.snow;
    }
    return m;
}
