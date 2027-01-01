// Shadows of the sun, found by rays from each point towards it.

/// Stop at the first hit, whatever it is.
const RAY_ANY=5u;
/// The same, but pass through the back of a triangle.
const RAY_OUT=0x15u;
const RAY_GROUND=1u;
/// All rays that ask for things. A thing that turns into another shape is in the way of some
/// of five groups only, and that in the way of the others.
const RAY_THINGS=62u;
// Distant wood for mirrors only. It casts no extra shadow.
const RAY_REFLECTED=64u;
/// Of a plant this is only its core, and the rest is here. Between leaves some of the sun comes
/// through, and a few rays show that as grain that sparkles. So no ray towards the sun asks for
/// them. The shadow maps after the first `CASCADES` have the shade of crowns alone.
const RAY_CROWNS=128u;
/// A ray has met something. What that has with it comes beside this bit.
const RAY_MET=0x80000000u;
/// The ground has this with it, and the number of the piece where its vertices begin.
const RAY_IS_GROUND=1u<<23u;
const RAY_PIECE=(1u<<22u)-1u;
fn ray_group(i:i32)->u32 { return 2u<<u32(i%5); }
const SUN_RAYS=16;
/// Rays start from all of an area with these sides around the point: what the pixel shows, or
/// thin shadows would break into dots and sharp ones into steps.
var<private> ray_wide:array<vec3f,2>;
/// Where each ray goes in the disc of the sun and where it starts in the pixel. Any first few
/// of them share out both evenly: steps of a root of x^5=x+1, after M. Roberts. Every pixel
/// has the same ones, so what they miss is the same from one to the next, and does not crawl.
fn sun_point(i:i32)->vec4f {
    let dice=fract(f32(i)*vec4f(0.8566749,0.7338918,0.6287067,0.5385972)+0.5);
    let angle=6.2831853*dice.x;
    return vec4f(sqrt(dice.y)*vec2f(cos(angle),sin(angle)),dice.zw-0.5);
}
/// Whether a point shows in the right and in the lower pixel of a block of four, 0 or 1.
fn ray_corner(p:vec3f)->vec2f {
    let c=frame.view_proj*vec4f(p,1.);
    let pixel=floor((c.xy/c.w*vec2f(0.5,-0.5)+0.5)*frame.viewport.xy);
    return pixel-2.*floor(0.5*pixel);
}
/// The mean of a block of four pixels.
fn ray_mean(v:f32, p:vec3f)->f32 {
    let side=0.5-ray_corner(p);
    let row=v+dpdxFine(v)*side.x;
    return clamp(row+dpdyFine(row)*side.y,0.,1.);
}
/// Two axes across a way.
fn ray_sides(way:vec3f)->array<vec3f,2> {
    let across=normalize(cross(way,select(vec3f(0.,1.,0.),vec3f(1.,0.,0.),abs(way.y)>0.9)));
    return array<vec3f,2>(across,cross(way,across));
}
/// How many of those rays reach the sun from a point `over` metres under water: those that a
/// pixel sends first, whose place in its block is `first`, or else all others. `apart` is how
/// far the vertices of the ground are from each other, if the point is on it, or 0.
fn sun_rays(p:vec3f, outer:vec3f, lift:f32, over:f32, apart:f32, first:i32, others:bool)->f32 {
    // Numbers have fewer places left far from the anchor.
    var at=p+outer*(lift+2e-4*distance(p,frame.eye.xyz));
    let sun=ray_sides(frame.sun.xyz);
    var open=0.;
    var i=select(first,select(0,1,first==0),others);
    // Triangles stand for round land. Each would lie in the shade of its neighbours under a
    // low sun, and one would see its corners in the shadow of a bank. So the shadow that the
    // ground throws on itself goes over into light within: rays start higher, each by another
    // bit, and what they meet at once does not count. One that is under the ground by then
    // comes out behind the hill, and meets it there.
    // First a ray asks for all. If that meets the ground it asks again like that for the
    // ground, and if that is out of the way for things alone. All in one loop, since each
    // place in a shader that sends rays makes all of it slower.
    var asks=RAY_GROUND|RAY_THINGS;
    // A boot stands in a print that the triangles of the ground do not have, so for things
    // those have only their upper side.
    let how=select(RAY_ANY,RAY_OUT,apart==0.);
    // Under water the light bends where it comes in, so one ray goes up to there before.
    var dives=over>0.;
    let up=water_sun();
    let deep=max(over+p.y-at.y,0.)/up.y;
    var ray:ray_query;
    for(var n=0;n<49 && i<SUN_RAYS;n++) {
        let off=sun_point(i);
        let own=ray_group(i);
        let again=select(0.,apart,asks==RAY_GROUND);
        let start=at+select(off.z*ray_wide[0]+off.w*ray_wide[1]+outer*(0.3*(off.z+0.5)*again),outer*(0.1*apart),dives);
        let way=select(normalize(frame.sun.xyz+SUN_WIDE*(off.x*sun[0]+off.y*sun[1])),up,dives);
        rayQueryInitialize(&ray,casters,RayDesc(how,select(asks&(RAY_GROUND|own),asks,dives),0.5*again,select(4e4,deep,dives),start,way));
        rayQueryProceed(&ray);
        let hit=rayQueryGetCommittedIntersection(&ray);
        let met=select(0u,RAY_MET|hit.instance_custom_data,hit.kind!=RAY_QUERY_INTERSECTION_NONE);
        var done=!dives;
        if dives {
            if met!=0u { return 0.; }
            at+=up*deep;
            dives=false;
        } else if met!=0u {
            if asks==(RAY_GROUND|RAY_THINGS) && apart>0. && (met&RAY_IS_GROUND)!=0u { asks=RAY_GROUND; done=false; }
        } else if asks==RAY_GROUND {
            asks=RAY_THINGS;
            done=false;
        } else {
            open+=1.;
        }
        if done {
            asks=RAY_GROUND|RAY_THINGS;
            if others { i+=1; if i<SUN_FIRST && (i&3)==first { i+=1; } }
            else { i+=4; if i>=SUN_FIRST { break; } }
        }
    }
    return open;
}
/// So many of them see whether a block of four pixels is all in light or all in shade.
const SUN_FIRST=8;
