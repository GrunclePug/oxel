const CASCADES = 4;
const MAX_LIGHTS = 8u;
// All positions used for shading share the high precision mesh anchor.
struct Blocker {
    center: vec4f, // hub or body centre and reciprocal metric scale
    inverse: vec4f,
}
struct LocalLight {
    place: vec4f, // anchor-relative position (m), reach (m)
    light: vec4f, // radiant intensity (W/sr), source radius (m)
    aim: vec4f,   // unit beam direction, cos(half-angle) or -2 for omnidirectional
}
struct Frame {
    view_proj: mat4x4f,
    inv_view_proj: mat4x4f,
    prev_view_proj: mat4x4f,
    prev_info: vec4f,  // 1 if previous frame is valid, previous time (s), 1 if planet was drawn last frame, 1 if
                       // rays find how much light of the sky gets to each place, see shelter.wgsl
    prev_planet: vec4f,
    previous_origin: vec4f, // previous anchor in the current frame, elapsed seconds
    sampling: vec4f, // jitter and output pixels per rendered pixel
    cloud_drift:vec4f, // displacement in metres and a valid previous layer
    mirror_origin:vec4f, // eye relative to the drifting sky image, metres
    light: array<mat4x4f,CASCADES>,
    eye: vec4f,
    sun: vec4f,        // direction, unit multiplier (direct irradiance in insolation.rgb)
    phase: vec4f,      // wrapped xz, anchor height, near plane
    viewport: vec4f,   // width, height, reciprocal width, reciprocal height
    insolation: vec4f, // linear colour of direct light past all clouds, exposure as a mean of `gains`
    ambient: vec4f,    // sky irradiance, share of the sky without clouds and of the land in the sun
    sides: array<vec4f,4>, // sky on ±X and ±Z walls, first two w are measurement weight and history cut
    table_sky: vec4f,  // level irradiance of the tables, share of the observer's sky seen by the ground
    dipole: array<vec4f,3>, // analytic scale, along the sun and vertical
    settings: vec4f,   // diagnostic view, detail level, time (s), shadow texel
    fine: vec4f,       // mesh anchor modulo 9 m on each axis, 1 if haze can cast a shadow, 2 with haze in view
    focus: vec4f,      // centre of the finest mesh level, and how much wider a pixel is than with a view
                       // of 48 degrees
    imprint: vec4f,    // reach of prints from the focus or zero without any, reach of distant marks, blur by snow
    brush: vec4f,      // hit xyz, radius or zero
    track: vec4f,      // snapped truck XZ, reciprocal cell size, texture width
    extinction: vec4f, // near-surface extinction by channel, 1/m, scale of the light under clouds in sky_integral
    cloud: vec4f,      // diffuse irradiance of overcast sky, share of the sun's disc behind clouds
    blockers: array<Blocker,5>,
    wakes: array<vec4f,4>,  // corner xz, cells per metre or 0 without one
    churns: array<vec4f,4>, // two for each block: corner xz, cells per metre or 0 without one, rim in metres,
                       // below zero if it goes on beyond the one before. Then cells along its side
    sheets: array<vec4f,2>, // where the anchor lies in the first map of foam in cells, cells per metre, maps
                       // or 0 without foam. Then xz of the eye, how far the first one reaches from there,
                       // and the beat of the foam now
    swells: array<vec4f,3>, // where the anchor lies in the fine and the wide map of waves in cells, cells per
                       // metre or 0 without any, share of the way from their last beat to the next. Then xz
                       // of the eye, and how far the fine one reaches from there
    lens: vec4f,       // the glass in front of the eye: its distance in metres, count of its dives, 1 with a net
                       // of sunlight below ripples or 0, how far from the eye rays find
                       // the shadows of the sun, m, or 0
    film: array<vec4f,4>,   // seconds since water covered it at 16 heights, 12.5 mm apart around the eye's
    pools: array<vec4f,2>,  // corner xz of a chart of the water near the lens, 1/width, height from which it counts
    mirror_pools: array<vec4f,2>, // farther water levels beyond the wave charts, for rays from glass
    globe: vec4f,      // radius of the planet, height of the eye over its sea, 1 if crowns have shadow maps
                       // of their own that are not empty, share of the light high up
    planet: vec4f,     // turns axes of the planet into those here
    stars: vec4f,      // turns axes here into those of the stars
    hole: vec4f,       // middle xz and half the width of the ground mesh, height of the eye
                       // over the land below
    solar: vec4f,      // where the sun stands, also when it has set, while sun is where shadows come from.
                       // Sine of the height in the sky that near haze has its light from after sunset
    gains: vec4f,      // picture gain by colour, then the light gain used in dim air, see exposure.rs
    falls: array<vec4f,12>, // three sizes of drops and three of flakes: how far they came from the eye in m, and
                       // their fall in m/s. Then the air as it goes past the eye in m/s, and the width of a
                       // pixel a metre away. How many of each drop are in a m3, and of each flake, and the
                       // wind along x and z. Then the way ahead, and how many of a size there is room for in a box.
                       // How the eye turns, rad/s. Last how wide flakes are over those of dense snowfall, and the
                       // rain in mm/h, and for how many seconds along x and z ripples ran with the wind
    roofs: array<vec4f,6>,  // boxes that keep them off: middle from the eye and 1 if it is there, half its
                       // sides, and the turn from axes here into its own
    deck: array<vec4f,16>,  // the box of the clouds: where the eye is in it to the east and north as shares,
                       // 1/width, height of the eye over the land. Mean cover, sine and cosine of the way north
                       // from +Z towards +X, height of their base. Two numbers for its levels (deck.wgsl), their
                       // count, and 1 or 0 without any. The lowest and the highest cloud, how far their small
                       // shapes have turned over, and what they hold back of the light behind them. Sunlight
                       // up there, light of the sky above and of the land below (and the ice cloud strength).
                       // Last how much the eye is
                       // under them, the share of the sunlight that they let through to it, how much of the
                       // land is white, and the share of a closed sky in the light of the sky at the eye.
                       // From 8 on how they are drawn, see `CloudLook` and the names in billows.wgsl, and
                       // in 12 how much shreds they leave, the count of puffs below, 1 with the clouds of the
                       // whole planet, and how much of their second map shows. From 13 on where the
                       // eye is among the hexagons of `deck/quilt.rs`, as a share of one and as whole numbers.
                       // How their borders lean to the east and north, m for each m, the height where they do
                       // not, and 1/side. Where the eye is in the map of the clouds at large, 1/width, and how
                       // wide the seams are as a share
    trail_groups: array<vec4f,16>, // balls around each 8 of the puffs that engines left: middle, and radius
    trail_puffs: array<vec4f,256>, // where they are, metres from the eye along x and z and height over the
                       // land, and their radius. Then how much water they can take up in a cloud and beside
                       // one, kg/m3, and 1 if the next one belongs to the same row
    weather: array<vec4f,15>, // places in the table of the moments before and after the one that shows, and
                       // how far it is between, 0 without weather, 1 for damp ground alone. Height of the lowest
                       // stations, rows per metre, rows less one, count of moments. Then the clock that
                       // shows, the damp of all land under weather by hand, the share of things that is wet with
                       // rain, and of land under single drops, and in the end the clock and the place of two moments each, see weathered.wgsl
    lights_info: vec4u, // count of active local lights in x
    lights: array<LocalLight,MAX_LIGHTS>,
    ripples: array<vec4f,3>, // drift xz in m of ripple octaves -3..=1, then gravity (m/s^2) and sqrt(g/g0)
    wind_waves: array<vec4f,16>, // [kx, kz, amplitude, phase_at_anchor] for fetch-limited WindSea
    wind_meta: array<vec4f,4>,   // [u10, fetch_ramp, dir_x, dir_z], [active, var_u, var_c, cutoff_m], [lee_ox, lee_oz, 1/lee_w, side], [drift_u, time_s, 0, 0]
    wind_gusts: array<vec4f,2>,  // 8 f64-anchored phases of oxel_sky::wind::GUSTS
    lee_grid: array<vec4u,64>,   // 32x32 packed u8 upwind lee-shelter grid
    afar: array<vec4f,20>,       // low corner, texel width and reach in m (zero when absent), then image origin and box centre
    tuning: array<vec4f,8>, // free parameters of the active style
    picture: Picture,       // numbers that a player can turn, by name, see picture.rs
}
@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var shadow_map: texture_depth_2d_array;
@group(0) @binding(2) var shadow_sampler: sampler_comparison;
// The active style's own periodic texture layers.
@group(0) @binding(3) var packs: texture_2d_array<f32>;
@group(0) @binding(4) var pack_sampler: sampler;
@group(0) @binding(5) var rough_reflectance: texture_2d<f32>;
@group(0) @binding(6) var optical_sampler: sampler;
@group(0) @binding(8) var clear_sky: texture_2d_array<f32>;
@group(0) @binding(9) var aperture: texture_3d<f32>;
@group(0) @binding(10) var sky_integral: texture_2d_array<f32>;
@group(0) @binding(11) var noise_volume: texture_3d<f32>;
@group(0) @binding(12) var<uniform> cascade_index: vec4u;
// Height and darker face of the prints, in a fine map of 36 m and one of 72 m with
// texels twice as wide.
@group(0) @binding(13) var imprints: texture_2d_array<f32>;
// Haze along the sun's rays: optical depth, and its first two moments of the
// height towards the sun in radii of the cascade.
@group(0) @binding(14) var haze_shade: texture_2d_array<f32>;
// Fine water of boats and wheels: height, share under foam, and that times how far
// the foam has come along x and z.
@group(0) @binding(20) var churn_tops: texture_2d_array<f32>;
// Foam that lies on the water of the world, in maps each twice as wide as the one
// before: share under foam, that times how far it has come along x and z, and how milky
// bubbles make the water. Two more, in the cells of the first two, hold the share under
// foam that was churned just now, how far the water carries it along x and z in a beat,
// in m, and at which beat it last did so. The last two hold by how much its share changes
// in a beat, and at which one it was so.
@group(0) @binding(23) var foam_maps: texture_2d_array<f32>;
// Waves that run on over the water of the world: height at their last beat and at
// the next one.
@group(0) @binding(24) var swell_maps: texture_2d_array<f32>;
// Clouds over the land, see deck.wgsl.
@group(0) @binding(21) var cloud_air: texture_3d<f32>;
@group(0) @binding(26) var reflected_sky: texture_2d<f32>;
@group(0) @binding(27) var cloud_fields: texture_2d<f32>;
@group(0) @binding(28) var cloud_shroud: texture_2d_array<f32>;
// Bindings 18 and 19 are the chart of the water around the lens and the
// sunlight below ripples, see pool.wgsl.
// Waves of boats: height, its slope along x and z.
@group(0) @binding(15) var wakes: texture_2d_array<f32>;
// What lies on the prints, and how far they go below and above the ground. One
// texel for each cell of the ground.
@group(0) @binding(16) var veils: texture_2d_array<f32>;
// How dark and rough tracks are from afar, above zero on the ground and below on snow.
@group(0) @binding(17) var tracks: texture_2d<f32>;
// How far land looks, four images for each box, see afar.wgsl.
@group(0) @binding(32) var afar_images: texture_2d_array<f32>;
fn rotate_frame(v:vec3f, q:vec4f)->vec3f {
    let t=2.*cross(q.xyz,v);
    return v + q.w*t + cross(q.xyz,t);
}
/// A vertex of the ground as rays meet it: where, and its mean colour, see `laid_cs`.
struct LaidPost { p:vec3f, colour:u32 }
/// Loose bodies and drops end this many metres ahead of the eye. One of them would
/// fill the picture.
const LOOSE_NEAR=0.09;
fn inspect_material()->bool {return frame.settings.x==1. || frame.settings.x==2.;}

/// Mean colours of dry gravel, sand, loam and mud, wherever they lie or fly: pale tan sand and
/// brown loam, not orange (USGS Spectral Library 7, Kokaly et al. 2017). `haze.rs` has the same.
const MINERAL_STONE=vec3f(0.183,0.166,0.144);
const MINERAL_SAND=vec3f(0.44,0.345,0.235);
const MINERAL_DIRT=vec3f(0.185,0.125,0.078);
const MINERAL_MUD=vec3f(0.098,0.066,0.044);
// Projected area fractions, gravel through mud, shared by the loose
// material on a tyre, an airborne clast and an ensemble of grains.
fn mineral_albedo(area:vec4f, wet:f32)->vec3f {
    let soil=area.x*MINERAL_STONE+area.y*MINERAL_SAND+area.z*MINERAL_DIRT+area.w*MINERAL_MUD;
    return soil*mix(vec3f(1.),vec3f(0.41,0.37,0.34),clamp(wet,0.,1.));
}

fn unproject(uv: vec2f, depth: f32) -> vec3f {
    let h = frame.inv_view_proj * vec4f(uv * vec2f(2,-2) + vec2f(-1,1), depth, 1);
    return h.xyz / h.w;
}

/// World coordinates that repeat every 2304 m. Use them for detail wider than
/// 0.3 m. Any wavelength dividing 2304 m crosses every map seam unbroken.
fn coarse(q:vec3f)->vec3f { return q+frame.phase.xzy; }
/// World coordinates that repeat every 9 m, for detail finer than that.
fn fine(q:vec3f)->vec3f { return q+frame.fine.xyz; }

/// Distances to both sides of a sphere at this height. Use the product of the
/// roots for the near side so that looking along the horizon loses no precision.
fn ice_pass(ray:vec3f, high:f32)->vec2f {
    let radius=frame.globe.x+frame.globe.y;
    let shell=frame.globe.x+high;
    let b=radius*ray.y;
    let c=(frame.globe.y-high)*(radius+shell);
    let square=b*b-c;
    if square<=0. { return vec2f(1e9,-1e9); }
    let root=-b-select(-sqrt(square),sqrt(square),b>=0.);
    let other=c/root;
    return vec2f(min(root,other),max(root,other));
}
/// The near and far parts of the shell, clipped at the surface in view.
fn ice_span(ray:vec3f, end:f32)->vec4f {
    if frame.deck[6].w<=0. || frame.globe.x<=0. { return vec4f(0.); }
    let outer=ice_pass(ray,9500.);
    let inner=ice_pass(ray,8500.);
    let begins=max(0.,outer.x);
    let to=min(end,outer.y);
    if to<=begins { return vec4f(0.); }
    // At the inner tangent the gap shrinks to a point. Both samples survive
    // across that point, so the ice does not jump tens of kilometres sideways.
    let tangent=-(frame.globe.x+frame.globe.y)*ray.y;
    let gaps=select(vec2f(tangent),inner,inner.x<inner.y);
    return vec4f(begins,clamp(gaps,vec2f(begins),vec2f(to)),to);
}
const CLOUD_TEXTURE_RANGE=7.5e4;
fn cloud_planet()->f32 {
    return frame.deck[12].z*smoothstep(8e3,2e4,frame.globe.y);
}
/// At a distance individual heaps become texture within a bank. The
/// volume, its shadows and the planet material share this one transition.
/// A world without a weather map still draws to the full local range.
fn cloud_volume(t:f32)->f32 {
    let sky=cloud_planet();
    let local=1.-smoothstep(0.6,1.,t/frame.deck[9].y);
    return local*(1.-sky*smoothstep(2.5e4,CLOUD_TEXTURE_RANGE,t));
}
/// How far a cloud ray is allowed to look even when there is no local deck.
fn cloud_limit()->f32 {
    return select(frame.deck[9].y,1e9,frame.deck[6].w>0. && frame.globe.x>0.);
}

/// Depth tolerance in km for both reprojection and the final blend.
/// Even the usual 10% match can put a thin rail behind a whole plume.
/// Once both faces lie four deviations beyond the visible dust, they
/// see the same cloud. Keep the wider filter there so the sparse grid
/// of freshly marched rays does not show on a smooth bank of dust.
fn cloud_depth_tolerance(a:f32,b:f32,layer:vec2f)->f32 {
    let far=max(a,b);
    if layer.y>0. && min(a,b)<=layer.x+4.*layer.y {
        return max(0.00005,0.005*far);
    }
    let least=select(0.025,0.0005,frame.deck[12].y>0.);
    return max(least,0.10*far);
}

/// A surface missing from the reduced depth map cuts a neighbouring
/// ray short. Fit a uniform slab to the march's transmission and the
/// mean and variance of the visible dust. In optical depth x, the
/// contribution is exp(-x) up to the far side of the slab.
fn plume_fraction(km:f32,info:vec4f,through:f32)->f32 {
    if info.x>0. && km>=info.x { return 1.; }
    let z=(km-info.y)/max(info.w,0.0001);
    // As the optical thickness tends to zero the distribution becomes
    // uniform, with standard deviation 1/sqrt(12) of the slab width.
    if through>0.96 { return saturate(0.5+0.288675*z); }
    let left=max(through,1e-5);
    let out=1.-left;
    let length_per_share=-log(left)/out;
    let mean=1.-left*length_per_share;
    let deviation=sqrt(max(0.,1.-left*length_per_share*length_per_share));
    return saturate((1.-exp(-max(0.,mean+deviation*z)))/out);
}

// The same bounds decide which rays to march and which to reproject.
struct TrailBounds {
    groups:u32,
    span:vec2f,
}
fn trail_bounds_on(ray:vec3f)->TrailBounds {
    var groups=0u;
    var wakes=vec2f(1e9,0.);
    let here=vec3f(0.,frame.deck[0].w,0.);
    let count=u32(frame.deck[12].y);
    for(var i=0u;i<16u && i*8u<count;i++) {
        let ball=frame.trail_groups[i];
        let to=ball.xyz-here;
        let along=dot(to,ray);
        let half=ball.w*ball.w-dot(to,to)+along*along;
        if half<=0. || along+sqrt(half)<=0. { continue; }
        groups|=1u<<i;
        wakes=vec2f(min(wakes.x,along-sqrt(half)),max(wakes.y,along+sqrt(half)));
    }
    return TrailBounds(groups,wakes);
}

// A 512-wide map covering sixteen metres. Snap in world space so a
// change of mesh anchor does not move the blades between texels.
fn grass_uv(p:vec3f)->vec2f {
    let centre=floor(fine(frame.eye.xyz).xz*32.)/32.;
    return (fine(p).xz-centre)/16.+0.5;
}
