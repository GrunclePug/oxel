// How much of the light of the sky gets to each place that shows, and what comes back from the
// ground and from things instead, found by rays into the scene. It is a factor on that light: one
// in the open, less under a truck or below a wall, more beside snow in the sun.
// A few rays go out from every other pixel along each side. What they find is kept from
// frame to frame where the same place shows again, and smoothed over neighbours that lie in
// one plane. The last pass brings it back to all pixels, where the samples become one.
struct Shelter {
    inv_prev_view_proj:mat4x4f, // back to where things were, in the axes of this frame
    carried:mat4x4f,   // from here to where it was a frame ago, for what moves with the first occluder
    beat:u32,          // counts frames
    keep:f32,          // frames that count together, at most
    known:f32,         // 1 if there is a last frame
    pixel:f32,         // metres that a pixel covers a metre away
}
@group(1) @binding(0) var many:texture_multisampled_2d<f32>;
@group(1) @binding(1) var many_z:texture_depth_multisampled_2d;
@group(1) @binding(2) var kept:texture_2d<f32>;       // factor, and of how many frames
@group(1) @binding(3) var kept_places:texture_2d<u32>; // see `packed`
@group(1) @binding(4) var<uniform> shelter:Shelter;
/// How each thing moved since the last frame, from here to there.
@group(1) @binding(5) var<storage,read> moves:array<mat4x4f>;
@group(2) @binding(0) var<storage,read> laid:array<LaidPost>;

struct ShelterAt { @builtin(position) clip:vec4f }
@vertex fn shelter_vs(@builtin(vertex_index) i:u32)->ShelterAt {
    let uv=vec2f(f32((i<<1u)&2u),f32(i&2u));
    return ShelterAt(vec4f(uv*vec2f(2.,-2.)+vec2f(-1.,1.),0.,1.));
}

/// Where the first of the four samples of a pixel lies in it.
const FIRST_SAMPLE=vec2f(0.375,0.125);
/// A place that shows: how far it is along the view, its normal, and which pixel of the block.
struct Spot { deep:f32, n:vec3f, pick:u32 }
fn packed(s:Spot)->vec2u {
    var oct=s.n.xz/dot(abs(s.n),vec3f(1.));
    if s.n.y<0. { oct=(1.-abs(oct.yx))*select(vec2f(-1.),vec2f(1.),oct>=vec2f(0.)); }
    let q=vec2u(round((0.5*oct+0.5)*32767.));
    return vec2u(bitcast<u32>(s.deep),q.x|(q.y<<15u)|(s.pick<<30u));
}
fn unpacked(v:vec2u)->Spot {
    var oct=vec2f(vec2u(v.y,v.y>>15u)&vec2u(32767u))*(2./32767.)-1.;
    var n=vec3f(oct.x,1.-abs(oct.x)-abs(oct.y),oct.y);
    if n.y<0. {
        let turned=(1.-abs(n.zx))*select(vec2f(-1.),vec2f(1.),n.xz>=vec2f(0.));
        n=vec3f(turned.x,n.y,turned.y);
    }
    return Spot(bitcast<f32>(v.x),normalize(n),v.y>>30u);
}
fn pick_of(i:u32)->vec2i { return vec2i(i32(i&1u),i32(i>>1u)); }
fn place_from(inverse:mat4x4f, pixel:vec2i, deep:f32)->vec3f {
    let uv=(vec2f(pixel)+FIRST_SAMPLE)*frame.viewport.zw;
    let h=inverse*vec4f(uv*vec2f(2.,-2.)+vec2f(-1.,1.),frame.phase.w/deep,1.);
    return h.xyz/h.w;
}
fn spot_place(cell:vec2i, s:Spot)->vec3f { return place_from(frame.inv_view_proj,2*cell+pick_of(s.pick),s.deep); }
/// How far a pixel is along the view, or 0 for the sky and beside the picture.
fn deep_at(pixel:vec2i)->f32 {
    if any(pixel<vec2i(0)) || any(pixel>=vec2i(frame.viewport.xy)) { return 0.; }
    let z=textureLoad(many_z,pixel,0);
    if z<1e-7 { return 0.; }
    return frame.phase.w/z;
}
/// The way from a pixel to the next one on the same surface, from that of two neighbours
/// which lies closest behind it. Along a plane the reciprocal of the depth changes evenly.
/// Nothing if both show the sky.
fn along_surface(p:vec3f, pixel:vec2i, deep:f32, step:vec2i)->vec3f {
    let back=deep_at(pixel-step);
    let on=deep_at(pixel+step);
    if back==0. && on==0. { return vec3f(0.); }
    if on==0. || (back>0. && abs(1./back-1./deep)<abs(1./on-1./deep)) { return p-pixel_place(pixel-step,back); }
    return pixel_place(pixel+step,on)-p;
}
/// Whether the pixels on both sides show something else than this one: the thing here is no
/// wider than the pixel. A neighbour belongs to it if it lies at the same depth, but for a
/// slope of four, or if three pixels in a row lie in one plane.
fn thin(pixel:vec2i, deep:f32, step:vec2i)->bool {
    let own=1./deep;
    // By the reciprocal of the depth, which changes evenly along a plane. The sky has none.
    var off:array<f32,2>;
    for(var i=0;i<2;i++) {
        let way=step*(2*i-1);
        let next=deep_at(pixel+way);
        off[i]=1e9;
        if next>0. {
            off[i]=1./next-own;
            let beyond=deep_at(pixel+2*way);
            if abs(off[i])<4.*shelter.pixel*own || (beyond>0. && abs(1./beyond-1./next-off[i])<shelter.pixel*own) { return false; }
        }
    }
    return abs(off[0]+off[1])>=shelter.pixel*own;
}
fn pixel_place(pixel:vec2i, deep:f32)->vec3f { return place_from(frame.inv_view_proj,pixel,deep); }

/// Two numbers from 0 to 1 that share out a square evenly, over neighbours as over frames:
/// steps of the plastic number along a Hilbert curve, as in Intel's XeGTAO.
fn shelter_dice(pixel:vec2i, i:u32)->vec2f {
    var x=u32(pixel.x)&63u;
    var y=u32(pixel.y)&63u;
    var index=0u;
    for(var side=32u;side>0u;side>>=1u) {
        let right=u32((x&side)>0u);
        let low=u32((y&side)>0u);
        index+=side*side*((3u*right)^low);
        if low==0u {
            if right==1u { x=63u-x; y=63u-y; }
            let t=x;
            x=y;
            y=t;
        }
    }
    let k=index+288u*i;
    return vec2f(vec2u(k*3242174889u,k*2447445414u))/4294967296.;
}
/// Light from this direction where nothing stands in its way.
fn open_from(way:vec3f)->vec3f {
    if way.y<=0. { return ground_flux()*0.318309886; }
    return sky_above(way);
}
/// Rays go so far. Hills beyond hide little of the sky.
const SHELTER_FAR=60.;
const SHELTER_RAYS=2u;
/// Share of the light that a thing sends back which does not show, as matt paint does.
const SENT_BACK=0.16;
/// What a ray wants to know.
const ASKS_AROUND=0u;
const ASKS_SUN=1u;
const ASKS_MIRROR=2u;
/// What each shape has with it, see `Casters::put` in `rays.rs`.
const RAY_MOVES=1023u;
struct Sheltered { @location(0) light:vec4f, @location(1) place:vec2u }
@fragment fn shelter_fs(s:ShelterAt)->Sheltered {
    let cell=vec2i(s.clip.xy);
    let nothing=Sheltered(vec4f(1.,1.,1.,0.),vec2u(0u));
    // By turns the nearest and the farthest of four pixels, so that both sides of an edge
    // are among the neighbours of any pixel there.
    let nearest=((cell.x+cell.y)&1)==0;
    let size=vec2i(frame.viewport.xy);
    var spot=Spot(0.,vec3f(0.),0u);
    for(var i=0u;i<4u;i++) {
        let pixel=2*cell+pick_of(i);
        var deep=0.;
        if all(pixel<size) && solid_share(textureLoad(many,pixel,0).a).y>0. { deep=deep_at(pixel); }
        if deep>0. && (spot.deep==0. || (deep<spot.deep)==nearest) { spot.deep=deep; spot.pick=i; }
    }
    if spot.deep==0. { return nothing; }
    let pixel=2*cell+pick_of(spot.pick);
    let p=pixel_place(pixel,spot.deep);
    let far=distance(p,frame.eye.xyz);
    if far>frame.lens.w { return nothing; }
    let across=along_surface(p,pixel,spot.deep,vec2i(1,0));
    let along=along_surface(p,pixel,spot.deep,vec2i(0,1));
    let sizes=vec2f(dot(across,across),dot(along,along));
    let away=(frame.eye.xyz-p)/max(far,1e-6);
    // The thing that shows here, if it is one.
    let near=0.01+1e-3*far;
    let own=ray_hit(p+away*near,-away,2.*near,RAY_THINGS);
    let thing=own.kind!=RAY_QUERY_INTERSECTION_NONE;
    let slim=vec2<bool>(thing && thin(pixel,spot.deep,vec2i(1,0)),thing && thin(pixel,spot.deep,vec2i(0,1)));
    // A ray without a way never ends on some cards, and takes the whole computer with it.
    if (sizes.x<1e-16 && !slim.x) || (sizes.y<1e-16 && !slim.y) { return nothing; }
    let right=across*inverseSqrt(max(sizes.x,1e-16));
    let up=along*inverseSqrt(max(sizes.y,1e-16));
    // What is as thin as a pixel shows no slope from one side to the other. On the mean it faces
    // the eye. The way to what is behind it would send the rays into the thing itself.
    var n=away;
    if !any(slim) { n=cross(up,right); }
    if slim.x && !slim.y { n=away-up*dot(up,away); }
    if slim.y && !slim.x { n=away-right*dot(right,away); }
    if dot(n,n)<1e-8 { return nothing; }
    n=normalize(n);
    if dot(n,away)<0. { n=-n; }
    spot.n=n;

    // What is lost of the light that would come if nothing were there. So all is exact in
    // the open, whatever the rays.
    let from_p=p+n*(0.004+4e-4*far);
    let sides=ray_sides(n);
    let whole=max(irradiance_term(incident_uv(n),0).rgb*0.318309886,vec3f(1e-9));
    var lost=vec3f(0.);
    // Each goes out, and where it meets something a second one asks from there whether the sun
    // gets to it. Where it went through the top of water a third one asks whether what the
    // water mirrors is the sky. All in one loop, since each place in a shader that sends rays
    // makes all of it slower.
    var i=0u;
    var way=vec3f(0.);
    var met=vec3f(0.);
    var sends=SentBack(vec3f(0.),vec3f(0.));
    // Where the way went through the top of water, and whether the sun gets there.
    var top=Top(vec3f(0.),0.,vec3f(0.));
    var sunny=false;
    var asks=ASKS_AROUND;
    for(var sent=0u;sent<3u*SHELTER_RAYS && i<SHELTER_RAYS;sent++) {
        if asks==ASKS_AROUND {
            let dice=shelter_dice(cell,(shelter.beat%4096u)*SHELTER_RAYS+i);
            let turn=6.2831853*dice.x;
            let wide=sqrt(dice.y);
            way=normalize(sides[0]*(wide*cos(turn))+sides[1]*(wide*sin(turn))+n*sqrt(max(1.-dice.y,1e-4)));
        }
        var from_here=from_p;
        var goes=way;
        var what=RAY_CROWNS|ray_group(i32(shelter.beat+i));
        if asks==ASKS_SUN { from_here=met; goes=frame.sun.xyz; what=RAY_CROWNS|RAY_THINGS; }
        if asks==ASKS_MIRROR { from_here=top.at; goes=vec3f(way.x,-way.y,way.z); }
        let hit=ray_hit(from_here,goes,select(SHELTER_FAR,4e4,asks==ASKS_SUN),RAY_GROUND|what);
        let meets=hit.kind!=RAY_QUERY_INTERSECTION_NONE;
        if asks==ASKS_MIRROR {
            if !meets { lost-=top.mirrors*(sky_above(goes)+select(vec3f(0.),sun_mirrored(goes),sunny)); }
            asks=ASKS_AROUND;
        } else if asks==ASKS_SUN {
            sunny=!meets;
            lost+=open_from(way)-(1.-top.mirrors)*(sends.sky+select(vec3f(0.),sends.sun,sunny));
            asks=select(ASKS_AROUND,ASKS_MIRROR,top.mirrors>0.);
        } else {
            met=from_p+way*hit.t;
            // A flat way through deep water ends nowhere, but it is mirrored the most.
            top=water_on(from_p,way,select(from_p-vec3f(0.,1e4,0.),met,meets),select(400.,hit.t,meets));
            let wet=top.mirrors>0.;
            // The picture has the colours of things, but only while they show. The ground has
            // its own.
            var shown=vec4f(0.);
            if meets && !wet && (hit.instance_custom_data&RAY_IS_GROUND)==0u { shown=shows_at(met,way); }
            if shown.a>0. {
                lost+=open_from(way)-shown.rgb;
            } else if meets || wet {
                sends=SentBack(vec3f(0.),vec3f(0.));
                if meets { sends=sent_back(hit); }
                if wet {
                    sends.sky+=top.sends*frame.ambient.rgb;
                    sends.sun+=top.sends*max(frame.sun.y,0.)*frame.insolation.rgb*frame.ambient.w;
                }
                met=select(met-way*(0.01+1e-3*hit.t),top.at,wet);
                asks=ASKS_SUN;
            }
        }
        if asks==ASKS_AROUND { i++; }
    }
    let now=1.-lost/(f32(SHELTER_RAYS)*whole);

    // Where this place was in the last frame.
    var count=0.;
    var before=vec3f(0.);
    if shelter.known>0. {
        var way=mat4x4f(vec4f(1.,0.,0.,0.),vec4f(0.,1.,0.,0.),vec4f(0.,0.,1.,0.),vec4f(0.,0.,0.,1.));
        if thing {
            way=moves[own.instance_custom_data&RAY_MOVES];
        } else if carried_by_first(p) {
            way=shelter.carried;
        }
        let was=(way*vec4f(p,1.)).xyz;
        let side=(way*vec4f(n,0.)).xyz;
        let c=frame.prev_view_proj*vec4f(was,1.);
        let at=((c.xy/c.w*vec2f(0.5,-0.5)+0.5)*frame.viewport.xy-FIRST_SAMPLE-0.5)*0.5;
        let low=floor(at);
        let part=at-low;
        let cells=vec2i(textureDimensions(kept));
        if c.w>0. && all(at>vec2f(-1.)) && all(at<vec2f(cells)) {
            var sum=0.;
            for(var i=0u;i<4u;i++) {
                let q=vec2i(low)+pick_of(i);
                // Beside the picture there is nothing, and that has no depth.
                let old=unpacked(textureLoad(kept_places,clamp(q,vec2i(0),cells-1),0).xy);
                var same=all(q>=vec2i(0)) && all(q<cells) && old.deep>0. && dot(old.n,side)>=0.7;
                if same {
                    let there=place_from(shelter.inv_prev_view_proj,2*q+pick_of(old.pick),old.deep);
                    same=abs(dot(there-was,side))<=0.01+3e-3*far && distance(there,was)<=0.05+0.03*far;
                }
                if same {
                    let b=mix(1.-part,part,vec2f(pick_of(i)));
                    let w=b.x*b.y+1e-3;
                    sum+=w;
                    let v=textureLoad(kept,q,0);
                    before+=w*v.rgb;
                    count+=w*v.a;
                }
            }
            if sum>0.01 { before/=sum; count/=sum; } else { count=0.; }
        }
    }
    count=min(count,shelter.keep-1.)+1.;
    return Sheltered(vec4f(mix(before,now,1./count),count),packed(spot));
}
/// The most light that something matt and white sends back.
fn white()->vec3f { return 0.318309886*(frame.ambient.rgb+frame.insolation.rgb*(frame.sun.w*frame.ambient.w)); }
/// What a place sends back that does not show, by whether the sun gets there: a thing that turns
/// any side to the sky and to the sun, or the ground with its slope and mean colour.
struct SentBack { sky:vec3f, sun:vec3f }
fn sent_back(hit:RayIntersection)->SentBack {
    let sun=frame.insolation.rgb*frame.ambient.w;
    let what=hit.instance_custom_data;
    if (what&RAY_IS_GROUND)==0u { return SentBack(0.318309886*SENT_BACK*0.5*frame.ambient.rgb,0.318309886*SENT_BACK*0.25*sun); }
    // Two triangles for each of 16 by 16 squares, and 17 by 17 vertices.
    let square=(hit.primitive_index>>1u)&255u;
    let at=((what&RAY_PIECE)+(hit.primitive_index>>9u))*289u+(square>>4u)*17u+(square&15u);
    let first=laid[at];
    let across=laid[at+18u].p-first.p;
    let beside=laid[at+select(17u,1u,(hit.primitive_index&1u)==1u)].p-first.p;
    var n=cross(across,beside);
    n*=select(-1.,1.,n.y>0.)*inverseSqrt(max(dot(n,n),1e-20));
    let root=unpack4x8unorm(first.colour).rgb;
    let matt=0.318309886*root*root;
    return SentBack(matt*(0.5+0.5*n.y)*frame.ambient.rgb,matt*max(dot(n,frame.sun.xyz),0.)*sun);
}
/// The share of light that water mirrors, by the cosine to its normal.
fn water_mirrors(c:f32)->f32 { return fresnel_schlick(c,vec3f(0.02)).x; }
/// Where a way goes down through the top of the water.
struct Top {
    at:vec3f,      // a little above that
    mirrors:f32,   // share of the light that is mirrored there, 0 if there is no water
    sends:vec3f,   // what the water itself sends up of the daylight, but for what is mirrored back
}
/// The water stands as high as at the place `by`, where the way ends in it. Nothing if the way
/// begins in the water, is not `long` enough or leaves the chart of the water.
fn water_on(p:vec3f, way:vec3f, by:vec3f, long:f32)->Top {
    let none=Top(vec3f(0.),0.,vec3f(0.));
    if way.y>=0. { return none; }
    let known=pool_known(by.xz);
    if known<=0. { return none; }
    let pool=pool_at(by.xz);
    let down=(pool.x+frame.eye.y-p.y)/way.y;
    if down<=0. || down>=long { return none; }
    // Silt and bubbles make it pale. Foam that floats is not among them. The bed has the way
    // through the water in its colour already, see `mean_colour`.
    let m=water_medium(pool.y,pool.z/max(pool.y,1e-6),0.);
    let deep=max(pool.x+frame.eye.y-by.y,0.);
    let below=pool_lit(m,pool,0.).upward*(1.-exp(-2.*deep*m.absorb));
    // As in `water_out`: light that leaves the water spreads over 1.777 times the angle.
    let sends=0.318309886*0.95/1.777*below/(1.-0.48*below);
    let share=known*clamp(1.+pool.w,0.,1.);
    return Top(p+way*down+vec3f(0.,0.01,0.),share*water_mirrors(-way.y),share*sends);
}
/// The sun in small waves on the water, as wide as they spread it, seen in the mirror this way:
/// so much more than the share that the water mirrors of the sky there. By Cox and Munk (1954) the squares of their slopes are 0.034 on the mean in a wind of
/// 6 m/s, half of it along each axis, and light turns by twice the slope.
fn sun_mirrored(way:vec3f)->vec3f {
    const SPREAD=4.*0.017;
    let sun=frame.sun.xyz;
    // It meets the side of a wave that lies half way between both.
    let share=water_mirrors(sqrt(max(0.5+0.5*dot(vec3f(-way.x,way.y,-way.z),sun),0.)));
    return frame.insolation.rgb*(frame.ambient.w*share/water_mirrors(way.y)*exp((dot(way,sun)-1.)/SPREAD)/(6.2831853*SPREAD));
}
/// The light of a place in the picture that is just being drawn, where that place shows, and
/// from the side that the ray came `way` to. A thin wall is bright on one side alone.
fn shows_at(p:vec3f, way:vec3f)->vec4f {
    let c=frame.view_proj*vec4f(p,1.);
    if c.w<=0. { return vec4f(0.); }
    let uv=c.xy/c.w*vec2f(0.5,-0.5)+0.5;
    if any(uv<=vec2f(0.)) || any(uv>=vec2f(1.)) { return vec4f(0.); }
    let pixel=vec2i(uv*frame.viewport.xy);
    let deep=deep_at(pixel);
    if abs(deep-c.w)>0.03+0.02*c.w { return vec4f(0.); }
    let there=pixel_place(pixel,deep);
    let level=cross(along_surface(there,pixel,deep,vec2i(0,1)),along_surface(there,pixel,deep,vec2i(1,0)));
    if dot(level,way)*dot(level,frame.eye.xyz-there)>0. { return vec4f(0.); }
    return vec4f(min(textureLoad(many,pixel,0).rgb,white()),1.);
}
/// Whether a place on the ground is so close to the first occluder that its shade moves along.
fn carried_by_first(p:vec3f)->bool {
    let body=frame.blockers[0];
    if body.center.w==0. { return false; }
    let at=rotate_frame((p-body.center.xyz)*body.center.w,body.inverse);
    return all(abs(at)<vec3f(2.2,3.,4.));
}

@fragment fn shelter_soft_1(s:ShelterAt)->@location(0) vec4f { return shelter_soft(vec2i(s.clip.xy),1); }
@fragment fn shelter_soft_2(s:ShelterAt)->@location(0) vec4f { return shelter_soft(vec2i(s.clip.xy),2); }
@fragment fn shelter_soft_4(s:ShelterAt)->@location(0) vec4f { return shelter_soft(vec2i(s.clip.xy),4); }
/// Smooth it over neighbours so many texels away that lie in one plane, the more the fewer
/// rays there were.
fn shelter_soft(cell:vec2i, step:i32)->vec4f {
    let own=textureLoad(kept,cell,0);
    if own.a==0. { return own; }
    let spot=unpacked(textureLoad(kept_places,cell,0).xy);
    let p=spot_place(cell,spot);
    let cells=vec2i(textureDimensions(kept));
    let flat_by=1./(0.004+2e-3*spot.deep);
    // Metres that a texel covers here.
    let texel=2.*spot.deep*shelter.pixel;
    let near_by=1./(0.4+f32(step)*2.*texel);
    // What is darker than its neighbours lies in the shade of something, but after a few rays
    // it may be chance. So that only counts once there were some.
    let sure=saturate((own.a-2.)*0.125);
    let loose=sure/(0.03+1.1/sqrt(own.a*f32(SHELTER_RAYS)));
    var sum=own.rgb*0.25;
    var weight=0.25;
    let bright=dot(own.rgb,vec3f(0.2126,0.7152,0.0722));
    // Not nine turns that skip the middle: NVIDIA's driver 620.85 never leaves such a loop, and
    // the whole card waits for it. So no loop in here has a `continue`.
    for(var j=0;j<8;j++) {
        let i=select(j,j+1,j>=4);
        let off=vec2i(i%3-1,i/3-1);
        let q=cell+off*step;
        var v=vec4f(0.);
        if all(q>=vec2i(0)) && all(q<cells) { v=textureLoad(kept,q,0); }
        if v.a>0. {
            let other=unpacked(textureLoad(kept_places,q,0).xy);
            let gap=spot_place(q,other)-p;
            let alike=pow(saturate(dot(other.n,spot.n)),24.);
            let apart=abs(dot(gap,spot.n))*flat_by+dot(gap,gap)*near_by*near_by
                +abs(dot(v.rgb,vec3f(0.2126,0.7152,0.0722))-bright)*loose;
            let w=0.25*select(1.,0.5,off.x!=0)*select(1.,0.5,off.y!=0)*alike*exp(-apart);
            sum+=w*v.rgb;
            weight+=w;
        }
    }
    return vec4f(sum/weight,own.a);
}

struct Single {
    @location(0) colour:vec4f,
    @builtin(frag_depth) depth:f32,
}
/// The factor for a place of this pixel, from the four texels around it.
fn shelter_for(p:vec3f, far:f32, cells:array<vec2i,4>, part:vec2f)->vec3f {
    var sum=vec3f(0.);
    var weight=0.;
    for(var i=0u;i<4u;i++) {
        let v=textureLoad(kept,cells[i],0);
        if v.a>0. {
            let spot=unpacked(textureLoad(kept_places,cells[i],0).xy);
            let gap=spot_place(cells[i],spot)-p;
            let b=mix(1.-part,part,vec2f(pick_of(i)));
            let w=(b.x*b.y+0.01)/(1e-4+pow(abs(dot(gap,spot.n))/(0.003+1e-3*far),2.)+0.02*dot(gap,gap)/(far*far*1e-4+1e-3));
            sum+=w*v.rgb;
            weight+=w;
        }
    }
    return select(vec3f(1.),sum/weight,weight>0.);
}
/// `resolve_fs` of `resolve.wgsl`, with the light of the sky as it gets there.
@fragment fn shelter_resolve_fs(s:ShelterAt)->Single {
    let pixel=vec2i(s.clip.xy);
    var c:array<vec4f,4>;
    var z:array<f32,4>;
    var most=0.;
    var low=1e9;
    var high=0.;
    for(var i=0;i<4;i++) {
        c[i]=textureLoad(many,pixel,i);
        z[i]=textureLoad(many_z,pixel,i);
        let share=solid_share(c[i].a);
        c[i].a=share.x;
        // What is left of its share is in `most` until the factor is known.
        if share.y>0. { most=max(most,share.y); low=min(low,z[i]); high=max(high,z[i]); }
        shares[i]=share.y;
    }
    if most>0. {
        let at=0.5*(vec2f(pixel)+0.5)-0.5;
        let floor_at=floor(at);
        let last=vec2i(textureDimensions(kept))-1;
        var cells:array<vec2i,4>;
        for(var i=0u;i<4u;i++) { cells[i]=clamp(vec2i(floor_at)+pick_of(i),vec2i(0),last); }
        let uv=(vec2f(pixel)+0.5)*frame.viewport.zw;
        // All four samples of one surface, or each for itself.
        let one=high-low<0.02*high;
        var factor=vec3f(1.);
        if one {
            let p=unproject(uv,high);
            factor=shelter_for(p,distance(p,frame.eye.xyz),cells,at-floor_at);
        }
        for(var i=0;i<4;i++) {
            var own=factor;
            if !one && shares[i]>0. {
                let p=unproject(uv,z[i]);
                own=shelter_for(p,distance(p,frame.eye.xyz),cells,at-floor_at);
            }
            // What has its shade from here wants none from its neighbours in the picture, see
            // `behind_shows`. The brush is above that.
            let shows=select(c[i].a,0.,shares[i]>0. && c[i].a<=1.);
            c[i]=vec4f(c[i].rgb*max(1.-shares[i]*(1.-own),vec3f(0.)),shows);
        }
    }
    var sum=vec4f(0.);
    var brush=0.;
    var depth=0.;
    for(var i=0;i<4;i++) {
        let w=1./(1.+max(c[i].r,max(c[i].g,c[i].b)));
        sum+=vec4f(c[i].rgb*w,w);
        brush+=0.25*c[i].a;
        depth=max(depth,z[i]);
    }
    return Single(vec4f(sum.rgb/sum.w,brush),depth);
}
var<private> shares:array<f32,4>;
