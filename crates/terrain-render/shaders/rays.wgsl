// Shadows of the sun, found by rays from each point towards it. The graphics card follows
// them through all that `rays.rs` puts in their way.
@group(0) @binding(25) var casters: acceleration_structure;
const RAYS=true;

// Stop at the first hit, whatever it is, and pass through the back of a triangle.
// The ground has only its upper side. Where it lies a little lower in the picture than
// for rays, since it turns into a coarser level there, they leave it from below.
const RAY_ANY=0x15u;
const RAY_GROUND=1u;
const RAY_THINGS=2u;
fn ray_meets(p:vec3f, way:vec3f, far:f32, what:u32)->bool {
    var ray:ray_query;
    rayQueryInitialize(&ray,casters,RayDesc(RAY_ANY,what,0.,far,p,way));
    rayQueryProceed(&ray);
    return rayQueryGetCommittedIntersection(&ray).kind!=RAY_QUERY_INTERSECTION_NONE;
}
const SUN_RAYS=16;
/// Points that share out a disc of radius 1 evenly, the last at its rim.
fn ray_spread(i:i32, turn:f32)->vec2f {
    let angle=2.3999632*f32(i)+turn;
    return sqrt((f32(i)+0.5)/f32(SUN_RAYS))*vec2f(cos(angle),sin(angle));
}
/// Whether a point shows in the right and in the lower pixel of a block of four, 0 or 1.
fn ray_corner(p:vec3f)->vec2f {
    let c=frame.view_proj*vec4f(p,1.);
    let pixel=floor((c.xy/c.w*vec2f(0.5,-0.5)+0.5)*frame.viewport.xy);
    return pixel-2.*floor(0.5*pixel);
}
/// The mean of a block of four pixels. Each asks for other points of the sun, so together they
/// see it as finely as with four times the rays, and nothing is left to chance: grain would
/// crawl over smooth paint as the eye moves.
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
/// Share of the sun's disc that no solid hides from a point `over` metres under water.
fn sun_seen(p:vec3f, outer:vec3f, lift:f32, over:f32)->f32 {
    // Numbers have fewer places left far from the anchor.
    var at=p+outer*(lift+2e-4*distance(p,frame.eye.xyz));
    if over>0. {
        // The light bends where it comes in.
        let way=water_sun();
        let far=max(over+p.y-at.y,0.)/way.y;
        if ray_meets(at,way,far,RAY_GROUND|RAY_THINGS) { return 0.; }
        at+=way*far;
    }
    // The points of the four pixels of a block lie between each other.
    let turn=0.3926991*dot(ray_corner(p),vec2f(1.,2.));
    let sun=ray_sides(frame.sun.xyz);
    // Far ground has large triangles. Their shadows are as soft as they are wide, or one
    // would see each corner. Shadows of things on it stay as sharp as the sun makes them.
    let coarse=0.5*max(spacing_at(p)-0.2,0.);
    let level=ray_sides(outer);
    let raised=at+outer*(0.2*coarse);
    // Four at the rim see whether it is all in light or all in shade.
    var open=0;
    for(var i=SUN_RAYS-1;i>=0;i--) {
        let off=ray_spread(i,turn);
        let way=normalize(frame.sun.xyz+SUN_WIDE*(off.x*sun[0]+off.y*sun[1]));
        var meets=false;
        if coarse>0. {
            meets=ray_meets(raised+coarse*(off.x*level[0]+off.y*level[1]),way,4e4,RAY_GROUND);
            if !meets { meets=ray_meets(at,way,4e4,RAY_THINGS); }
        } else {
            meets=ray_meets(at,way,4e4,RAY_GROUND|RAY_THINGS);
        }
        open+=select(1,0,meets);
        if i==SUN_RAYS-4 && (open==0 || open==4) { return f32(open)*0.25; }
    }
    return f32(open)/f32(SUN_RAYS);
}
