// A planet seen from high above: the air around a ball, and its land and sea far
// beyond the mesh. `globe.w` is the share of all this in the picture. It is zero
// near the ground, where the flat daylight of light.wgsl is as good.

// Optical depths straight up through the air, by channel, as in `column.rs`:
// molecules, specks and ozone, with the heights over which the first two thin
// out by a factor of e.
const GLOBE_MOLECULES=vec3f(0.025622169,0.062343411,0.177148084);
const GLOBE_SPECKS=vec3f(0.05952533,0.08340408,0.11663771);
/// The specks of a clear day, as in `column.rs` too. From high up one looks at many days
/// and places, and most of them are clearer than the one that somebody stands in.
const GLOBE_CLEAR=vec3f(0.02119677,0.02969991,0.04153429);
const GLOBE_OZONE=vec3f(0.015288539,0.009508808,0.);
// Light that the air scatters more than once, over that which it scatters once: in the sky
// over somebody on the ground, and in the air over ground that is black, seen from above.
// Bright ground sends light back up into the air, and that adds `GLOBE_RETURNED` for each
// part of the light that it returns. Both numbers for the way down come from photons
// followed through this air, with the sun at 15 to 58 degrees and land from black to 0.3.
const GLOBE_BOUNCED=vec3f(0.236619976,0.320185077,0.458007077);
const GLOBE_DARK=vec3f(0.09,0.16,0.34);
const GLOBE_RETURNED=3.;
const GLOBE_HEIGHTS=vec2f(8000.,1200.);
const GLOBE_SUN=vec3f(4.4577179,3.9674786,3.8311790);
/// No air above this, in metres.
const GLOBE_TOP=9e4;

/// How much the eye is above the haze, 0 to 1.
fn globe_above()->f32 { return smoothstep(5e3,6e4,frame.globe.y); }
fn globe_specks()->vec3f {
    return mix(GLOBE_SPECKS,GLOBE_CLEAR,globe_above())*mix(1.,frame.picture.planet_haze,globe_above());
}
/// Air on a slanted way out over that straight up. `x` is the distance from the
/// middle over the height by which the air thins, `c` the cosine to straight up
/// (Schueler's fit to Chapman's function).
fn globe_slant(x:f32, c:f32)->f32 {
    let k=sqrt(1.5707963*x);
    if c>=0. { return k/((k-1.)*c+1.); }
    let s=sqrt(max(1.-c*c,1e-6));
    return 2.*sqrt(1.5707963*x*s)*exp(min(x*c*c/(1.+s),40.))-k/((k-1.)*(-c)+1.);
}
/// Share of the sun's light that comes down to a height.
fn globe_sunlight(height:f32, c:f32)->vec3f {
    let r=frame.globe.x+height;
    let thin=exp(-max(height,0.)/GLOBE_HEIGHTS);
    let tau=GLOBE_MOLECULES*(thin.x*globe_slant(r/GLOBE_HEIGHTS.x,c))
        +globe_specks()*(thin.y*globe_slant(r/GLOBE_HEIGHTS.y,c))
        +GLOBE_OZONE*(globe_slant(r/GLOBE_HEIGHTS.x,c)*smoothstep(4e4,1e4,height));
    // The ground is before a sun that is too low, and the planet's shade has a soft rim.
    let lowest=r*sqrt(max(1.-c*c,0.))-frame.globe.x;
    return exp(-tau)*select(1.,saturate((lowest+3e3)/3e3),c<0.);
}
/// Height over the sea of a point on a ray from the eye.
fn globe_height(up:f32, t:f32)->f32 {
    let r=frame.globe.x+frame.globe.y;
    let a=t*(2.*r*up+t);
    return frame.globe.y+a/(sqrt(max(r*r+a,0.))+r);
}
/// What the air on the way to this pixel lies over: the share of light that the ground
/// sends back, and how much the eye looks down at it instead of along it. The light comes
/// from kilometres around, but the ground differs little there.
var<private> globe_below:vec4f;
/// The light that air over black ground sends to an eye high up, in the units of
/// `globe_air`: `up` is the sine of the sun there, `down` how steeply the eye looks at it,
/// and `c` the cosine between the way of the light and the look. Pictures from space
/// stations and satellites have it taken out ("dark object subtraction", Chavez 1988): it
/// only lays a blue veil over all colours.
fn globe_veil(up:f32, down:f32, c:f32)->vec3f {
    let specks=globe_specks();
    let tau=(GLOBE_MOLECULES+specks+GLOBE_OZONE)*(1./max(down,0.05)+1./max(up,0.02));
    let sent=GLOBE_MOLECULES*(0.75*(1.+c*c)+GLOBE_DARK)+specks*(globe_ahead(c)+GLOBE_DARK);
    return GLOBE_SUN*(0.25*0.31830989)*sent*(1.-exp(-tau))/(tau*max(down,0.05))*smoothstep(0.,0.1,up);
}
/// How specks send light on, by the cosine between its old and its new way, over the mean.
fn globe_ahead(c:f32)->f32 {
    let g=vec2f(0.8591544,0.5471887);
    let hg=(1.-g*g)/pow(1.+g*(g-2.*c),vec2f(1.5));
    return 0.13044922*hg.x+0.86955078*hg.y;
}
struct GlobeAir {
    light:vec3f,
    through:vec3f,
}
/// The air on a ray between the eye and `far`: the light it sends to the eye, and
/// the share that it lets through.
fn globe_air(ray:vec3f, far:f32)->GlobeAir {
    let r=frame.globe.x+frame.globe.y;
    let top=frame.globe.x+GLOBE_TOP;
    var span=vec2f(0.,far);
    // Where the ray is in the air at all.
    let b=r*ray.y;
    let inside=b*b-(r-top)*(r+top);
    if inside<=0. { return GlobeAir(vec3f(0.),vec3f(1.)); }
    span=vec2f(max(0.,-b-sqrt(inside)),min(far,-b+sqrt(inside)));
    if span.y<=span.x { return GlobeAir(vec3f(0.),vec3f(1.)); }
    // Dense steps around the lowest point, wide ones up where the air is thin.
    let low=clamp(-b,span.x,span.y);
    let ends=vec2f(-sqrt(low-span.x),sqrt(span.y-low));
    const STEPS=20;
    let ds=(ends.y-ends.x)/f32(STEPS);
    let c=dot(ray,frame.sun.xyz);
    let specks=globe_ahead(c);
    let haze=globe_specks();
    var out=GlobeAir(vec3f(0.),vec3f(1.));
    var before=span.x;
    for(var i=0;i<STEPS;i++) {
        let s=ends.x+ds*f32(i+1);
        let next=clamp(low+sign(s)*s*s,before,span.y);
        let mid=s-0.5*ds;
        let t=clamp(low+sign(mid)*mid*mid,before,next);
        let dt=next-before;
        before=next;
        let h=max(globe_height(ray.y,t),0.);
        let thin=exp(-h/GLOBE_HEIGHTS)/GLOBE_HEIGHTS;
        let air=GLOBE_MOLECULES*thin.x;
        let dust=haze*thin.y;
        let lost=air+dust+GLOBE_OZONE*(max(0.,1.-abs(h-2.5e4)/1.5e4)/1.5e4);
        let up=normalize(vec3f(ray.x*t,r+ray.y*t,ray.z*t));
        let sun=globe_sunlight(h,dot(up,frame.sun.xyz));
        let overhead=max(GLOBE_BOUNCED-(1.-sun)*0.12355905,vec3f(0.));
        let returned=GLOBE_DARK+GLOBE_RETURNED*max(dot(up,frame.sun.xyz),0.)*globe_below.rgb;
        let sent=sun*(air*(0.75*(1.+c*c))+dust*specks+(air+dust)*mix(overhead,returned,globe_below.w));
        let passes=exp(-lost*dt);
        out.light+=out.through*sent*((1.-passes)/max(lost,vec3f(1e-12)));
        out.through*=passes;
    }
    out.light*=GLOBE_SUN*(0.25*0.31830989);
    // The view down gets clear, and towards the rim the air stays blue.
    var share=frame.picture.planet_clear_view*globe_above();
    if share>0. && globe_below.w>0. {
        let at=normalize(vec3f(ray.x*far,r+ray.y*far,ray.z*far));
        let down=-dot(ray,at);
        share*=smoothstep(0.,0.25,down);
        out.light=max(out.light-share*globe_veil(dot(at,frame.sun.xyz),down,c),vec3f(0.));
    }
    return out;
}
/// Light of the whole sky on level ground, where the sun stands at a sine of `c`.
fn globe_daylight(c:f32)->vec3f {
    let day=GLOBE_SUN*vec3f(0.045,0.062,0.105)*smoothstep(-0.12,0.35,c)*(0.35+0.65*saturate(c));
    return 3.14159265*day*0.5;
}
/// What lies in a direction without any mesh there.
fn globe_sky(ray:vec3f)->vec3f {
    let r=frame.globe.x+frame.globe.y;
    let b=r*ray.y;
    let hit=b*b-frame.globe.y*(r+frame.globe.x);
    if ray.y<0. && hit>0. {
        // The ground, for whatever mirrors it.
        let far=-b-sqrt(hit);
        let air=globe_air(ray,far);
        return ground_flux()*0.31830989*air.through+air.light;
    }
    return globe_air(ray,1e8).light;
}
/// Light on a surface high up: the sky thins out, and the ground below shines.
fn globe_irradiance(sky:vec3f, n:vec3f)->vec3f {
    let left=exp(-frame.globe.y/9000.);
    let below=ground_flux()*(0.5-0.5*n.y)*pow(frame.globe.x/(frame.globe.x+frame.globe.y),2.);
    return mix(sky,sky*left+below*(1.-left),frame.globe.w);
}
/// Points of light on the black sky. It turns with the planet, not with the eye.
/// While the sun shines on the eye and on all around it, nobody can see them.
fn globe_stars(ray:vec3f, sky:vec3f)->vec3f {
    if frame.globe.w==0. { return vec3f(0.); }
    let day=globe_sunlight(frame.globe.y,frame.sun.y);
    let dark=(1.-smoothstep(0.004,0.05,max(sky.r,max(sky.g,sky.b))))*(1.-smoothstep(1e-3,0.1,max(day.r,max(day.g,day.b))));
    if dark<=0. { return vec3f(0.); }
    let way=rotate_frame(ray,frame.stars);
    let a=abs(way);
    let axis=select(select(2,1,a.y>a.z),0,a.x>=max(a.y,a.z));
    var face=vec3f(way.yz,way.x);
    if axis==1 { face=vec3f(way.zx,way.y); }
    if axis==2 { face=vec3f(way.xy,way.z); }
    let cells=70.;
    let at=(face.xy/abs(face.z)*0.5+0.5)*cells;
    let cell=floor(at);
    let key=cell+vec2f(131.*f32(axis)+977.*step(0.,face.z),19.);
    let h=fract(sin(vec4f(dot(key,vec2f(127.1,311.7)),dot(key,vec2f(269.5,183.3)),dot(key,vec2f(419.2,371.9)),dot(key,vec2f(73.7,157.3))))*43758.5453);
    // One pixel wide, or what is dim on the way to it.
    let pixel=0.89*frame.focus.w*frame.viewport.w*cells*0.5;
    let off=(at-cell-(0.15+0.7*h.xy))/pixel;
    // Three times as many for each step of 2.5 in brightness.
    let bright=0.06*pow(max(h.z,1e-3),-0.9)*step(h.w,0.8);
    let tint=mix(vec3f(1.,0.78,0.6),vec3f(0.7,0.83,1.),fract(h.w*7.3));
    return tint*(min(bright,3.)*exp(-0.9*dot(off,off))*dark*frame.globe.w);
}
