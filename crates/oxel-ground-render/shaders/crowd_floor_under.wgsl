// What plants on the ground have to know of it, in maps around the eye: how high the drawn
// ground lies and what happened to it, and how far down whatever touches it presses them.
// This runs with a frame of its own, whose first light looks up from below the ground.
struct FloorMaps {
    fine: vec4f,    // middle xz, texels per metre, texels across
    wide: vec4f,    // the same for the second map
    pressed: array<vec4f,2>, // and for both maps of what is pressed
    under: vec4f,   // height of depth 0, metres for all of the depth, seconds since the last
                    // picture, and in how many crushed plants rise, 0 if there was none
    moved: vec4i,   // texels that the middle of either went on since then
}
struct UnderVertex {
    @builtin(position) clip:vec4f,
    @location(0) lies:vec4f,
}
@vertex fn floor_under_vs(c:PostCorner)->UnderVertex {
    let raw=post_of(c);
    let a=weathered(raw);
    let xy=(raw.point.xz-frame.track.xy)*(frame.track.z/frame.track.w)*vec2f(2.,-2.);
    let snow=max(a.snow.x,0.);
    // Soil that has moved has lost its turf, and so has what lies below soil that came.
    // Where somebody dug down to the rock no soil is left that could say so.
    let rock=1.-smoothstep(0.005,0.03,dot(max(a.soil,vec4f(0.)),vec4f(1.)));
    let torn=max(smoothstep(0.05,0.3,length(a.travel.xyz)),rock);
    return UnderVertex(vec4f(xy,0.5,1.),vec4f(a.point.y-snow,snow,a.point.w,torn));
}
/// Height without its snow, depth of that and of the water over it, m, and below zero where
/// the ground is: -1 whole to -2 torn.
@fragment fn floor_under_fs(v:UnderVertex)->@location(0) vec4f {
    return vec4f(v.lies.xyz,-1.-v.lies.w);
}
