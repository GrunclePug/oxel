// Rain and snow around the eye, see `falls.rs`. Each one is a line as long as it
// falls while a shutter is open, never thinner than a pixel and a half, but fainter then.
// It takes the light that its shadow takes. What all of them take on average is haze, so
// these are the grain in it: where there is no room for N of them, one shows as much as
// N do that lie as chance has it, which is the root of N.
struct FallOut {
    @builtin(position) clip:vec4f,
    @location(0) at:vec2f,            // across and along, -1 to 1
    @location(1) @interpolate(flat) light:vec4f,
    @location(2) @interpolate(flat) round:f32,
}
// Sides of the boxes, and sizes of drops and flakes, m.
const FALL_SIDES=array<f32,3>(4.5,9.,18.);
const FALL_SIZES=array<f32,6>(0.0012,0.0021,0.0034,0.0035,0.0050,0.0065);
/// How much of a box has gone over to the next one at a distance.
fn fall_leaves(which:u32,far:f32)->f32 {
    let reach=0.7*FALL_SIDES[which];
    return smoothstep(0.55*reach,reach,far);
}
/// The shutter time in seconds for water in flight. Reduce it in a storm
/// or when driving through rain so the largest drops travel at most 36 mm.
fn water_exposure()->f32 {
    let past=length(frame.falls[6].xyz-vec3f(0.,frame.falls[2].w,0.));
    return min(1./240.,0.036/max(past,1e-5));
}
@vertex fn fall_vs(@builtin(vertex_index) i:u32, @builtin(instance_index) id:u32)->FallOut {
    let slot=id>>20u;
    let k=id&0xfffffu;
    let which=slot%3u;
    let sort=slot/3u;
    let snow=sort>=3u;
    let side=FALL_SIDES[which];
    let way=frame.falls[sort];
    let air=frame.falls[6];
    let ahead=frame.falls[9];
    let many=frame.falls[7u+sort/3u][sort%3u]*side*side*side;
    let count=min(many,ahead.w);
    let grain=sqrt(max(1.,many/ahead.w));
    // The box lies more before the eye than behind it, so that it reaches farther.
    let corner_of_box=side*(0.25*ahead.xyz-0.5);
    var p=corner_of_box+side*fract(fall_dice(id)+(way.xyz-corner_of_box)/side);
    if snow {
        // Flakes swing about their way.
        let t=frame.settings.z;
        p+=0.08*sin(vec3f(2.3,1.9,2.7)*t+6.2832*fall_dice(~id));
    }
    let far=length(p);
    // From one box to the next the one goes as the other comes.
    var shows=(1.-fall_leaves(which,far))*select(1.,fall_leaves(max(which,1u)-1u,far),which>0u);
    shows*=smoothstep(0.25,0.7,far)*saturate(count-f32(k));
    // A shutter as fast as one picture of a fast screen. Where rain comes with a storm or
    // against a car, it opens for a shorter time, as whoever takes a picture of rain would
    // have it: the same light on a shorter line. An eye that sees many pictures adds them
    // up. It follows flakes, and sees them as dots.
    let v=vec3f(air.x,air.y-way.w,air.z)*select(water_exposure(),0.002,snow);
    let size=FALL_SIZES[sort]*select(1.,frame.falls[11].x,snow);
    let wide=max(size,1.5*air.w*far);
    let ray=p/max(far,1e-3);
    let along=v-ray*dot(v,ray);
    let stretch=length(along);
    let axis=select(vec3f(0.,1.,0.),along/max(stretch,1e-6),stretch>1e-5);
    let across=normalize(cross(ray,axis)+vec3f(1e-7,0.,0.));
    let long=stretch+wide;
    // Its shadow, a circle, over what `fall_fs` leaves of these sides. A flake is half
    // holes.
    let takes=0.7854*select(1./0.54,0.5/0.37,snow)*size*size/(wide*long);
    shows*=min(takes*grain,1.)*transmission(p).g;
    if shows<0.001 || fall_misses(p,way.w) { return FallOut(vec4f(0.,0.,-1.,1.),vec2f(0.),vec4f(0.),0.); }
    let corner=array<vec2f,6>(vec2f(-1.,-1.),vec2f(1.,-1.),vec2f(1.,1.),vec2f(-1.,-1.),vec2f(1.,1.),vec2f(-1.,1.))[i];
    let at=frame.eye.xyz+p+across*(0.5*wide*corner.x)+axis*(0.5*long*corner.y);
    let sky=frame.ambient.rgb;
    let sun=frame.insolation.rgb*(frame.sun.w*max(frame.sun.y,0.)*frame.deck[7].y);
    let light=select(drops_light(),(sky+0.6*sun)*0.29,snow);
    return FallOut(frame.view_proj*vec4f(at,1.),corner,vec4f(light,saturate(shows)),f32(snow));
}
@fragment fn fall_fs(f:FallOut)->@location(0) vec4f {
    let line=(1.-smoothstep(0.35,1.,abs(f.at.x)))*(1.-smoothstep(0.6,1.,abs(f.at.y)));
    let ball=1.-smoothstep(0.35,1.,length(f.at));
    return vec4f(f.light.rgb,f.light.a*mix(line,ball,f.round));
}
