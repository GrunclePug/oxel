// Plants, litter and stones by the ten thousand. They lie on the card tile by tile. Each frame
// it picks those that show by itself, how fine, and how large each of them still is.
struct FloorMaps { fine: vec4f, wide: vec4f, pressed: array<vec4f,2>, under: vec4f, moved: vec4i }
struct FloorPrevious {
    maps: FloorMaps,
    base: vec4f,
    wind: vec4f,
    eye: vec4f, // w = 1 if this floor was drawn
    blasts: array<vec4f,4>,
}
struct FloorView {
    sides: array<vec4f,4>, // of the picture, their normals inwards
    base: vec4f,   // xz of the corner of tile 0, width of a tile, metres of a pixel a metre away
    wind: vec4f,   // m/s along x and z, and how far it has come
    more: vec4f,   // spare, share of all plants that is wanted, metres of detail that count
                   // as one, count of chunks
    previous: FloorPrevious,
    blasts: array<vec4f,4>, // xz where a jet hits, radial speed scale m/s, outer reach m
}
struct FloorKind {
    size: vec4f,   // radius, height, -1 blades, 0 plants, 1 cloths, 2 stiff, 3 stones, its first cut
    reach: vec4f,  // whole up to this distance, gone at this one, m, and the same for its pieces
    look: vec4f,   // roughness, light let through over light sent back, 1 if it throws shadows,
                   // how much wider it may grow for those that went
    dyes: array<vec4f,2>, // colours that its picture is multiplied with, by dice
    lush: vec4f,   // another one where it is always damp, and how much its cuts are
}
struct FloorCut { first:u32, count:u32, base:i32, until:f32 }
struct Picked {
    at: vec4f,     // its foot and its size across
    more: vec4f,   // turn and gust, height, share of pieces left, their spread
    tilt: vec2f,   // rise of the ground along x and z
    bits: u32,     // kind with `FLOOR_FREE` and `FLOOR_EVEN`, colour, open sky, then damp or snow
    bin: u32,      // low 9 bits are the bin, above that the slot in floor_plants
}
const FLOOR_KIND=63u;
/// Nothing presses it, and the ground below it is as good as a plane. Then its corners need not
/// ask the maps.
const FLOOR_FREE=64u;
const FLOOR_EVEN=128u;
const FLOOR_BINS=512u; // for each view: kinds times four cuts
const FLOOR_VIEW=256u;
const FLOOR_ROOM=262144u;
struct FloorCounts {
    all: atomic<u32>,
    spare: array<u32,7>,
    many: array<atomic<u32>,FLOOR_BINS>,
    first: array<u32,FLOOR_BINS>,
    done: array<atomic<u32>,FLOOR_BINS>,
}
struct FloorDraw { count:u32, copies:u32, first:u32, base:i32, begin:u32 }

@group(1) @binding(0) var<uniform> floor_maps: FloorMaps;
@group(1) @binding(1) var<uniform> floor_view: FloorView;
@group(1) @binding(2) var<storage,read> floor_kinds: array<FloorKind>;
@group(1) @binding(3) var floor_ground: texture_2d_array<f32>;
@group(1) @binding(4) var floor_pressed: texture_2d_array<f32>;
@group(1) @binding(5) var<uniform> floor_trodden: array<vec4u,BLOCKS*BLOCKS/128>;
@group(1) @binding(6) var floor_old_ground: texture_2d_array<f32>;
@group(1) @binding(7) var floor_old_pressed: texture_2d_array<f32>;

@group(2) @binding(0) var<storage,read> floor_plants: array<u32>;
@group(2) @binding(1) var<storage,read> floor_chunks: array<vec4i>;
@group(2) @binding(2) var<storage,read> floor_cuts: array<FloorCut>;
@group(2) @binding(3) var<storage,read_write> floor_picked: array<Picked>;
@group(2) @binding(4) var<storage,read_write> floor_order: array<u32>;
@group(2) @binding(5) var<storage,read_write> floor_counts: FloorCounts;
@group(2) @binding(6) var<storage,read_write> floor_draws: array<FloorDraw>;

/// The drawn ground, as `floor_under_fs` has it, between the middles of four texels.
fn floor_lies_on(p:vec2f, maps:FloorMaps, ground:texture_2d_array<f32>)->vec4f {
    var map=maps.fine;
    var layer=0;
    let away=abs(p-map.xy)*map.z;
    if max(away.x,away.y)>0.5*map.w-2. { map=maps.wide; layer=1; }
    let at=(p-map.xy)*map.z+0.5*map.w-0.5;
    let low=floor(at);
    let t=at-low;
    let last=vec2i(i32(map.w)-1);
    if any(low<vec2f(0.)) || any(low>=vec2f(last)) { return vec4f(0.); }
    let i=vec2i(low);
    let a=textureLoad(ground,i,layer,0);
    let b=textureLoad(ground,i+vec2i(1,0),layer,0);
    let c=textureLoad(ground,i+vec2i(0,1),layer,0);
    let d=textureLoad(ground,i+vec2i(1,1),layer,0);
    if max(max(a.w,b.w),max(c.w,d.w))>=0. { return vec4f(0.); }
    return mix(mix(a,b,t.x),mix(c,d,t.x),t.y);
}
fn floor_lies(p:vec2f)->vec4f {
    return floor_lies_on(p,floor_maps,floor_ground);
}
fn floor_press_of(i:vec2i, layer:i32, tex:texture_2d_array<f32>)->vec4f {
    let s=textureLoad(tex,i,layer,0);
    // More than all of it means that something touches it now.
    return vec4f(s.xyz,s.w-2.*floor(0.5*s.w));
}
fn floor_press_in(at:vec2f, layer:i32, tex:texture_2d_array<f32>, tip:bool)->vec4f {
    let low=floor(at);
    let t=at-low;
    let i=vec2i(low);
    let ra=textureLoad(tex,i,layer,0);
    let rb=textureLoad(tex,i+vec2i(1,0),layer,0);
    let rc=textureLoad(tex,i+vec2i(0,1),layer,0);
    let rd=textureLoad(tex,i+vec2i(1,1),layer,0);
    let touched=max(max(ra.w,rb.w),max(rc.w,rd.w))>=2.;
    // A track holds down the plants rooted in it. Only a body that
    // is still there limits the tips of stems rooted alongside.
    if tip && !touched { return vec4f(FREE,0.,0.,0.); }
    let a=vec4f(ra.xyz,ra.w-2.*floor(0.5*ra.w));
    let b=vec4f(rb.xyz,rb.w-2.*floor(0.5*rb.w));
    let c=vec4f(rc.xyz,rc.w-2.*floor(0.5*rc.w));
    let d=vec4f(rd.xyz,rd.w-2.*floor(0.5*rd.w));
    var s=mix(mix(a,b,t.x),mix(c,d,t.x),t.y);
    // Do not smear free space across the sharp rim of a body currently resting on the grass.
    if touched { s.x=min(s.x,min(min(a.x,b.x),min(c.x,d.x))); }
    return s;
}
/// What presses there: how high something may stand, which way it lies, and the share that lies.
fn floor_press_at(p:vec2f, maps:FloorMaps, tex:texture_2d_array<f32>, tip:bool)->vec4f {
    var s=vec4f(FREE,0.,0.,0.);
    let wide=maps.pressed[1];
    let last=0.5*wide.w-1.;
    let q=(p-wide.xy)*wide.z;
    let fine=maps.pressed[0];
    let r=(p-fine.xy)*fine.z;
    // The fine map passes into the wide one on its last metres.
    let near=saturate((0.5*fine.w-2.-max(abs(r.x),abs(r.y)))/48.);
    if near<1. && max(abs(q.x),abs(q.y))<last { s=floor_press_in(q+last+0.5,1,tex,tip); }
    if near>0. { s=mix(s,floor_press_in(r+0.5*fine.w-0.5,0,tex,tip),near); }
    return s;
}
/// Whether anything within a radius may be pressed. A bit answers for its block and for
/// `BLOCK_NEAR` around it, see `crowd_floor_press.wgsl`.
fn floor_pressed_near(p:vec2f, radius:f32)->bool {
    let wide=floor_maps.pressed[1];
    let across=max(i32(ceil(radius/BLOCK_NEAR)),1);
    for(var i=0;i<across*across;i++) {
        let side=(vec2f(vec2i(i%across,i/across))+0.5)*2./f32(across)-1.;
        let block=vec2i(floor((p+side*radius-wide.xy)*wide.z/BLOCK))+BLOCKS/2;
        if any(block<vec2i(0)) || any(block>=vec2i(BLOCKS)) { continue; }
        let word=u32(block.y*BLOCKS+block.x)/32u;
        if ((floor_trodden[word/4u][word%4u]>>u32(block.x%32))&1u)!=0u { return true; }
    }
    return false;
}
/// How high something so tall stands there, m. Of what lies some hold the others up a little.
fn floor_stands(press:vec4f, tall:f32)->f32 {
    let up=1.-saturate(press.w/0.72);
    return min(floor_height(press.x),tall*mix(0.06,1.,up*up));
}
/// Ranks near the edge are on their way out, over so much of those that are left.
const FLOOR_SOFT=0.2;
fn floor_left(keep:f32, rank:f32)->f32 {
    let soft=max(FLOOR_SOFT*keep,1e-4);
    return saturate((keep+soft-rank)/soft);
}
/// The same for the pieces of one. The first ones stay as long as it is there at all.
fn floor_piece(keep:f32, rank:f32)->f32 {
    return select(floor_left(keep,rank),1.,rank<0.005);
}
/// Beyond this the turf alone carries the colour of the plants.
fn floor_end(far:f32)->f32 { return 1.-smoothstep(165.,205.,far); }
/// Share of all that is left at a distance. What stays grows, so that it covers as much.
fn floor_keeps(reach:vec4f, far:f32)->f32 {
    return pow(min(1.,reach.x/max(far,1e-3)),2.)*(1.-smoothstep(0.6*reach.y,reach.y,far));
}
/// Persisted print depression (m) and track mark (0..1) from `@group(0)` imprints.
fn floor_print_at(p:vec2f)->vec2f {
    let whole=frame.picture.ground_prints_distance;
    if frame.imprint.x<=0. || whole<=0. { return vec2f(0.); }
    let off=distance(p,frame.focus.xz);
    let inside=1.-smoothstep(whole,1.145*whole,off);
    if inside<=0. { return vec2f(0.); }
    let v=textureSampleLevel(veils,pack_sampler,(frame.phase.xy+p)*(1./72.),0,0.);
    let bare=1.-v.w;
    if (v.x+v.z)*bare<=0. { return vec2f(0.); }
    let reach=max(0.5*frame.imprint.x-0.5625,1e-3);
    let fine=1.-smoothstep(0.76*reach,0.97*reach,off);
    let q=frame.phase.xy+p;
    var t=vec2f(0.);
    if fine>0. { t+=fine*textureSampleLevel(imprints,pack_sampler,q*(1./36.),0,0.).rg; }
    if fine<1. { t+=(1.-fine)*textureSampleLevel(imprints,pack_sampler,q*(1./72.),1,0.).rg; }
    return t*vec2f(v.x,v.z)*(bare*inside);
}
/// Persisted far track mark (0..1) beyond the near imprint window.
fn floor_track_at(p:vec2f)->f32 {
    let reach=frame.imprint.y;
    if reach<=0. { return 0.; }
    let off=distance(p,frame.focus.xz);
    if off>=0.97*reach { return 0.; }
    let t=textureSampleLevel(tracks,pack_sampler,(frame.phase.xy+p)*(1./144.),0.).r;
    return max(t,0.)*(1.-smoothstep(0.75*reach,0.97*reach,off));
}
fn floor_put(p:Picked) {
    let i=atomicAdd(&floor_counts.all,1u);
    if i>=FLOOR_ROOM { return; }
    floor_picked[i]=p;
    atomicAdd(&floor_counts.many[p.bin%FLOOR_BINS],1u);
}
@compute @workgroup_size(64) fn floor_pick(@builtin(workgroup_id) line_at:vec3u, @builtin(local_invocation_index) own:u32) {
    let line=line_at.x+line_at.y*32768u;
    if line>=u32(floor_view.more.w) { return; }
    let chunk=floor_chunks[line];
    if own>=u32(chunk.w) { return; }
    let wide=floor_view.base.z;
    let corner=floor_view.base.xy+vec2f(chunk.xy)*wide;
    let eye=frame.eye.xyz;
    let place=3u*(u32(chunk.z)+own);
    let a=floor_plants[place];
    let b=floor_plants[place+1u];
    let c=floor_plants[place+2u];
    let at=corner+vec2f(f32(a&0xffffu),f32(a>>16u))*(wide/65536.);
    let number=b&255u;
    let kind=floor_kinds[number];
    let rank=f32(c&0xffffu)/65535./max(floor_view.more.y,1e-3);
    // On a finer screen or in a longer lens as much is lost in a pixel farther away.
    let zoom=floor_view.more.z;
    let flat=distance(at,eye.xz);
    let away=flat*zoom;
    let ends=floor_end(flat);
    let stone=kind.size.z>2.5;
    let blade=kind.size.z<0.;
    let dice=f32(b>>24u)/255.;
    let grown=f32((b>>16u)&255u)*0.01;
    let loose_stone=stone && grown<0.48;
    if loose_stone && flat>68. { return; }
    if !stone && (away>=kind.reach.y || rank>=floor_keeps(kind.reach,away)*ends*(1.+FLOOR_SOFT)) { return; }
    var at_pos=at;
    var lies=floor_lies(at_pos);
    if lies.w>=0. { return; }
    var foot=vec3f(at_pos.x,lies.x,at_pos.y);
    let far=distance(foot,eye);
    let depth=max((frame.view_proj*vec4f(foot,1.)).w,0.1);
    let pixel=floor_view.base.w*depth*min(1.,depth/max(far,0.1));
    let stone_px=2.*kind.size.x*grown/max(pixel,1e-6);
    let stone_lo=select(0.55,1.15,loose_stone);
    let stone_hi=select(1.,2.4,loose_stone);
    if stone && stone_px<stone_lo { return; }
    // Cull distant stones outside the camera frustum before imprint/slope texture fetches.
    if stone && flat>=24. {
        let mid=foot+vec3f(0.,0.5*kind.size.y*grown,0.);
        let rad=kind.size.x*grown*1.2+0.2;
        for(var i=0;i<4;i++) {
            if dot(floor_view.sides[i],vec4f(mid,1.))<=-rad { return; }
        }
    }
    var keep=1.;
    if !stone { keep=floor_keeps(kind.reach,far*zoom)*ends; }
    var pr=vec2f(0.);
    var tr=0.;
    var swept=0.;
    var stone_sink=0.30;
    if stone {
        let disturbed=clamp(-1.-lies.w,0.,1.);
        if loose_stone {
            // Undisturbed 2 cm rolled gravel stays below 0.36; blasts, deep ruts and dug rock sweep stones out.
            swept=smoothstep(0.42,0.85,disturbed+0.12*(dice-0.5));
            if swept>0.85 { return; }
            pr=floor_print_at(at_pos);
            tr=floor_track_at(at_pos);
            if pr.x<-0.002 || pr.y>0.05 {
                let pe=0.08;
                let grad=vec2f(
                    floor_print_at(at_pos+vec2f(pe,0.)).x-floor_print_at(at_pos-vec2f(pe,0.)).x,
                    floor_print_at(at_pos+vec2f(0.,pe)).x-floor_print_at(at_pos-vec2f(0.,pe)).x,
                );
                let gl=length(grad);
                if gl>0.0015 {
                    let push=min(0.15,0.05+1.6*max(0.,-pr.x))*smoothstep(0.05,0.4,max(pr.y,-pr.x*20.));
                    let moved=at_pos+(grad/gl)*push;
                    let moved_lies=floor_lies(moved);
                    // Reject moves onto asphalt, bare rock or torn craters (-1 - lies.w >= 0.42).
                    if moved_lies.w<0. && -1.-moved_lies.w<0.42 {
                        at_pos=moved;
                        lies=moved_lies;
                        pr=floor_print_at(at_pos);
                    }
                }
            }
        }
        let sink_dice=fract(f32((b>>8u)&255u)*0.371+dice*0.618);
        let big_stone=smoothstep(0.24,0.42,grown);
        let base_sink=mix(0.15,mix(0.58,0.42,big_stone),sink_dice);
        let extra_sink=clamp(max(0.,-pr.x)*4.+0.30*max(pr.y,tr)+0.45*swept,0.,0.85);
        stone_sink=clamp(base_sink+extra_sink,0.15,1.);
        if loose_stone && stone_sink>=1. { return; }
        foot=vec3f(at_pos.x,lies.x+pr.x,at_pos.y);
    }
    // Where the ground was torn there is nothing left, but stones (handled above).
    let torn=select(1.-smoothstep(0.15,0.45,-1.-lies.w+0.2*dice),1.,kind.size.z>1.5);
    // What lies there floats away, and what stands drowns as the water closes over it.
    let deep=lies.z/select(max(kind.size.y*grown,0.05),0.08,kind.size.z>0.5);
    let dry=select(1.-smoothstep(0.4,1.2,deep),1.,kind.size.z>1.5);
    // Snow bends soft stems down long before it covers them, so only the tallest look out. It
    // fills moss and litter too, of which no tips pierce it.
    let under=lies.y/max(kind.size.y*grown,0.01);
    // Half-metre prairie grass settles to 10–20 cm as snow accumulates
    // (The Cryosphere 10, 329, 2016). Old stems vary in stiffness.
    // A low cloth catches snow among its shoots and loses its rim first.
    let cloth=kind.size.z>0.5 && kind.size.z<1.5 && kind.size.y<0.16;
    var cover=0.;
    if blade {
        cover=(0.86-0.14*dice)*under/(0.015+0.044*dice+under);
        if under>=1.-cover { return; }
    } else if cloth {
        cover=smoothstep(0.,0.30,under);
    }
    let bent=select(1.-smoothstep(0.25,0.6,under+0.3*(dice-0.5)),1.,blade || kind.size.z>1.5);
    let stays=grown*torn*dry*bent;
    var left=stays*floor_left(keep,rank);
    if stone {
        // A stone keeps its ground even on sparse settings; loose stones fade smoothly into the bed.
        let far_fade=select(1.,1.-smoothstep(48.,68.,flat),loose_stone);
        left=stays*smoothstep(stone_lo,stone_hi,stone_px)*far_fade;
        foot.y=lies.x+pr.x+(0.30-stone_sink)*kind.size.y*left*(1./0.7);
    }
    if left<=0.01 && flat>=30. { return; }
    // Those that stay cover for the others: a cloth for whoever looks down, and what stands also
    // for whoever looks at it from the side.
    let stands=kind.size.z<0.5;
    let gone=1./max(keep,0.01);
    // A vertical sheet gains less projected area from growing wider
    // than a horizontal mat does. Keep the tops of the thinnest leaves
    // in the same pixel. A solid blade already keeps its full height.
    let growth=select(0.7,0.84,stands && !blade);
    let across=left*min(pow(gone,select(0.5,growth,stands)),kind.look.w);
    let margin=min(0.5*left,pixel/max(kind.size.y,0.01));
    let high=left+select(0.,margin*(1.-keep),stands && !blade);
    if stays<=0.01 || lies.y>kind.size.y*grown*bent { return; }
    var p:Picked;
    // Seven bits of moisture above freezing, or of snow load. Both
    // casts of the shadow and both positions use the same bend.
    let weather=select(127u-(c>>25u),127u+u32(round(128.*cover)),cover>0.);
    p.bits=number|((b>>24u)<<8u)|(c&0xff0000u)|(weather<<24u);
    p.tilt=vec2f(0.);

    // How many of its pieces show there, or how fine a stiff thing is.
    let coarse=far*zoom/frame.picture.undergrowth_detail_of_plants;
    var pieces=1.-saturate((coarse-kind.reach.z)/max(kind.reach.w-kind.reach.z,1.));
    var spread=mix(1.15,1.,pieces);
    if blade {
        // As the narrowest blades merge, one curved strip stands
        // for a few neighbours. Keep the height and the arch unchanged.
        let pixels=0.007*grown*frame.picture.undergrowth_detail_of_plants/max(floor_view.base.w*depth,1e-6);
        let share=smoothstep(0.18,1.35,pixels);
        pieces=share*share;
        // The tuft itself also spreads. A broad blade must still be narrow
        // beside its height, even where only five stand for the whole tuft.
        let widest=0.068*kind.size.y*high/max(0.009*across,1e-5);
        spread=clamp(1./(0.16+0.84*pieces),1.,max(widest,1.));
    }
    let first=u32(kind.size.w);
    let last=u32(kind.lush.w)-1u;
    var cut=0u;
    for(var i=0u;i<last;i++) {
        let until=floor_cuts[first+i+1u].until;
        if kind.size.z>1.5 { cut+=u32(pixel>floor_cuts[first+i].until*grown); }
        else if kind.reach.w==0. {
            // An unbroken mat of fallen needles or leaves. Its folds
            // merge, but the picture on the soil keeps its full area.
            cut+=u32(far>30. && pixel>floor_cuts[first+i].until*max(grown,across));
        } else { cut+=u32(pieces*(1.+FLOOR_SOFT)<=until); }
    }
    let middle=foot+vec3f(0.,0.5*kind.size.y*high,0.);
    let radius=max(kind.size.x*across,0.5*kind.size.y*high)*1.2+0.2;
    var seen=left>0.01;
    for(var i=0;i<4;i++) {
        seen=seen && dot(floor_view.sides[i],vec4f(middle,1.))>-radius;
    }
    if !seen && flat>=30. { return; }
    let even=select(far>60.,pieces<=0.2,blade);
    if stone {
        if !loose_stone || flat<22. {
            let e=clamp(0.65*kind.size.x*grown,0.08,0.6);
            let xp=floor_lies(at_pos+vec2f(e,0.));
            let xn=floor_lies(at_pos-vec2f(e,0.));
            let zp=floor_lies(at_pos+vec2f(0.,e));
            let zn=floor_lies(at_pos-vec2f(0.,e));
            if xp.w<0. && xn.w<0. && zp.w<0. && zn.w<0. {
                let keep_tilt=select(1.,1.-smoothstep(18.,22.,flat),loose_stone);
                p.tilt=clamp(vec2f(xp.x-xn.x,zp.x-zn.x)/(2.*e),vec2f(-1.5),vec2f(1.5))*keep_tilt;
                // Drop on convex rut lips and crater rims so stone edges never float.
                foot.y+=min(0.,0.25*(xp.x+xn.x+zp.x+zn.x)-lies.x)*keep_tilt;
            }
        }
    } else if kind.size.z>0.5 || even || (blade && pieces<0.4) {
        let e=clamp(0.5*kind.size.x*grown,0.15,0.8);
        p.bits|=select(0u,FLOOR_EVEN,even);
        let x=floor_lies(at_pos+vec2f(e,0.));
        let z=floor_lies(at_pos+vec2f(0.,e));
        if x.w<0. && z.w<0. { p.tilt=clamp((vec2f(x.x,z.x)-lies.x)/e,vec2f(-1.5),vec2f(1.5)); }
    }
    if stone || !floor_pressed_near(at_pos,kind.size.x*max(across,grown)) { p.bits|=FLOOR_FREE; }
    // All vertices of a plant feel the same gust. Keep it with the
    // plant for its shadow and for the previous frame too. A float
    // holds its 8 bits of turn and 16 bits of wind exactly.
    var turn=f32((b>>8u)&255u);
    if stands {
        let q=at_pos-floor_view.base.xy-floor_view.wind.zw;
        let gust=0.6*floor_waves(q*0.16)+0.4*floor_waves(q*0.47+17.);
        turn+=256.*round(gust*65535.);
    }
    if seen {
        p.at=vec4f(foot,across);
        p.more=vec4f(turn,high,pieces,spread);
        p.bin=number*4u+min(cut,last);
        // Keep the stable slot without changing the stride seen by occlusion.
        p.bin|=(u32(chunk.z)+own)*FLOOR_BINS;
        floor_put(p);
    }
    // Shadows, near by and coarser. They fade in with the size of what throws them.
    let shade_far=select(30.,24.,stone);
    if kind.look.z>0. && flat<shade_far && (!stone || left>0.05) {
        let dark=select(stays,left,stone)*floor_left(1.-smoothstep(10.,shade_far,flat),rank);
        if dark>0.01 {
            p.at=vec4f(foot,dark);
            p.more=vec4f(turn,dark,pieces,spread);
            p.bin=FLOOR_VIEW+number*4u+min(cut+1u+u32(flat>8.)+u32(blade),last);
            floor_put(p);
        }
    }
}
/// Where each bin begins, and what the card shall draw of it.
@compute @workgroup_size(1) fn floor_count() {
    var sum=0u;
    for(var i=0u;i<FLOOR_BINS;i++) {
        floor_counts.first[i]=sum;
        let many=atomicLoad(&floor_counts.many[i]);
        var draw:FloorDraw;
        if many>0u {
            let kind=floor_kinds[(i&(FLOOR_VIEW-1u))/4u];
            let cut=floor_cuts[u32(kind.size.w)+(i&3u)];
            draw=FloorDraw(cut.count,many,cut.first,cut.base,0u);
            // Only the single lane of floor_count writes these totals.
            let slot=select(0u,2u,i>=FLOOR_VIEW);
            floor_counts.spare[slot]+=many;
            floor_counts.spare[slot+1u]+=many*(cut.count/3u);
        }
        floor_draws[i]=draw;
        sum+=many;
    }
}
@compute @workgroup_size(64) fn floor_sort(@builtin(global_invocation_id) id:vec3u) {
    if id.x>=min(atomicLoad(&floor_counts.all),FLOOR_ROOM) { return; }
    let bin=floor_picked[id.x].bin%FLOOR_BINS;
    floor_order[floor_counts.first[bin]+atomicAdd(&floor_counts.done[bin],1u)]=id.x;
}

@group(2) @binding(0) var<storage,read> floor_shown: array<Picked>;
@group(2) @binding(1) var<storage,read> floor_sorted: array<u32>;
@group(2) @binding(2) var<storage,read> floor_firsts: array<u32>; // `FloorCounts` in words
@group(2) @binding(3) var<uniform> floor_bin: vec4u;
@group(2) @binding(4) var floor_pages: texture_2d_array<f32>;
@group(2) @binding(5) var floor_slopes: texture_2d_array<f32>;
@group(2) @binding(6) var floor_sampler: sampler;
@group(2) @binding(7) var<storage,read> floor_slots: array<u32>;
@group(2) @binding(8) var<storage,read> floor_poses: array<Picked>;

// After all views, keep exactly the camera instances left by occlusion. A
// shadow alone does not give a newly visible blade a previous position.
@group(0) @binding(0) var<storage,read> drawn_plants: array<Picked>;
@group(0) @binding(1) var<storage,read> drawn_order: array<u32>;
@group(0) @binding(2) var<storage,read> drawn_firsts: array<u32>;
@group(0) @binding(3) var<storage,read> drawn_bins: array<FloorDraw>;
@group(0) @binding(4) var<storage,read_write> drawn_slots: array<u32>;
@group(0) @binding(5) var<storage,read_write> drawn_poses: array<Picked>;
@compute @workgroup_size(64)
fn floor_remember(@builtin(workgroup_id) group:vec3u, @builtin(local_invocation_index) lane:u32) {
    let bin=group.x;
    let first=drawn_firsts[8u+FLOOR_BINS+bin];
    for(var i=lane;i<drawn_bins[bin].copies;i+=64u) {
        let id=drawn_order[first+i];
        let plant=drawn_plants[id];
        drawn_poses[id]=plant;
        drawn_slots[plant.bin/FLOOR_BINS]=id+1u;
    }
}
struct FloorIn {
    @location(0) place:vec4i,  // in 1/8192 m, and the rank of its piece
    @location(1) foot:vec2i,   // of the piece
    @location(2) uv:vec2f,
    @location(3) normal:vec4f, // and which way the face of its piece looks, over π
    @location(4) dice:vec4u,   // how far it bends, open to the sky, dice of the piece, page
}
struct FloorOut {
    @builtin(position) @invariant clip:vec4f,
    @location(0) p:vec3f,
    @location(1) @interpolate(perspective,centroid) normal:vec3f,
    @location(2) @interpolate(perspective,centroid) uv:vec2f,
    @location(3) @interpolate(perspective,centroid) open:f32,
    @location(4) @interpolate(flat) bits:u32,
    @location(5) @interpolate(flat) page:u32, // and dice of the piece
    @location(6) @interpolate(perspective,centroid) laid:vec2f, // which way it lies, and how flat
    @location(7) previous:vec4f,
}
fn floor_dice(i:vec2i)->f32 {
    var h=bitcast<u32>(i.x)*0x9e3779b1u^bitcast<u32>(i.y)*0x85ebca77u;
    h=(h^(h>>15u))*0x2c1b3c6du;
    h=(h^(h>>12u))*0x297a2d39u;
    return f32((h^(h>>15u))>>8u)*(1./16777216.);
}
/// Even waves from 0 to 1, about so wide.
fn floor_waves(p:vec2f)->f32 {
    let low=floor(p);
    let t=p-low;
    let s=t*t*(3.-2.*t);
    let i=vec2i(low);
    return mix(mix(floor_dice(i),floor_dice(i+vec2i(1,0)),s.x),
               mix(floor_dice(i+vec2i(0,1)),floor_dice(i+vec2i(1,1)),s.x),s.y);
}
/// How much wider a leaf gets that is crushed. One that only bends stays as it is.
const FLOOR_SPREADS=0.75;
struct FloorPlace { p:vec3f, n:vec3f, laid:vec2f }
fn floor_place_at(a:FloorIn, own:Picked, maps:FloorMaps, ground_map:texture_2d_array<f32>,
                  pressure:texture_2d_array<f32>, air:vec4f, blasts:array<vec4f,4>, time:f32, eye:vec3f)->FloorPlace {
    let kind=floor_kinds[own.bits&FLOOR_KIND];
    let angle=f32(u32(own.more.x)&255u)*(6.2831853/256.);
    let turn=vec2f(cos(angle),sin(angle));
    let raw=vec3f(a.place.xyz)*(1./8192.);
    var root=vec2f(a.foot)*(1./8192.);
    let rank=f32(a.place.w)*(1./32767.);
    let plant=kind.size.z<0.5;
    var p=raw;
    let left=floor_piece(own.more.z,rank);
    if plant {
        // A piece shrinks to its foot, and those that stay get wider.
        let arm=raw-vec3f(root.x,0.,root.y);
        if kind.size.z<0. {
            let edge=(a.uv*65535.-32768.)/1048576.;
            p=vec3f(root.x,0.,root.y)+(arm+vec3f(edge.x,0.,edge.y)*(own.more.w-1.))*left;
        } else {
            p=vec3f(root.x,0.,root.y)+arm*vec3f(own.more.w,1.,own.more.w)*left;
        }
    } else {
        p.y*=select(1.,left,rank>0.);
        if rank>0. && left<=0. { return FloorPlace(own.at.xyz,vec3f(0.,1.,0.),vec2f(0.)); }
        root=p.xz;
    }
    let size=vec3f(own.at.w,own.more.y,own.at.w);
    p*=size;
    root*=own.at.w;
    var flat=vec2f(turn.x*p.x-turn.y*p.z,turn.y*p.x+turn.x*p.z);
    let foot=vec2f(turn.x*root.x-turn.y*root.y,turn.y*root.x+turn.x*root.y);
    var n=vec3f(turn.x*a.normal.x-turn.y*a.normal.z,a.normal.y,turn.y*a.normal.x+turn.x*a.normal.z);
    var ground=own.at.y;
    var up=p.y;
    if kind.size.z>1.5 {
        // Extend the buried skirt of a stone so relief hollows below y = 0 never expose its foot.
        if kind.size.z>2.5 && up<0. { up*=1.6; }
        ground+=dot(own.tilt,flat);
        // As far as it leans, its corners go to the side.
        flat-=own.tilt*up*0.7;
        n=normalize(vec3f(n.xz-own.tilt*n.y,n.y+dot(own.tilt,n.xz)).xzy);
        return FloorPlace(vec3f(own.at.x+flat.x,ground+up,own.at.z+flat.y),n,vec2f(0.));
    }
    if (own.bits&FLOOR_EVEN)!=0u {
        ground+=dot(own.tilt,foot);
    } else {
        let lies=floor_lies_on(own.at.xz+foot,maps,ground_map);
        if lies.w<0. {
            ground=lies.x;
            if kind.size.z<0. && own.more.z<0.4 {
                ground=mix(own.at.y+dot(own.tilt,foot),ground,smoothstep(0.2,0.4,own.more.z));
            }
        }
    }
    if !plant { n=normalize(vec3f(n.x-own.tilt.x*n.y,n.y,n.z-own.tilt.y*n.y)); }
    // What touches it lays it over: its stems keep their length.
    let free=(own.bits&FLOOR_FREE)!=0u;
    var press=vec4f(FREE,0.,0.,0.);
    if !free { press=floor_press_at(own.at.xz+foot,maps,pressure,false); }
    let tall=max(kind.size.y*own.more.y,0.01);
    let cover=max(0.,(f32(own.bits>>24u)-127.)*(1./128.));
    let upright=clamp(floor_stands(press,tall)/tall,0.,1.);
    let stands=min(upright,1.-cover);
    var lying=vec2f(0.);
    if plant {
        let laid=sqrt(1.-stands*stands);
        lying=press.yz*(1.-stands);
        if laid>0.05 && tall>0.05 && dot(press.yz,press.yz)>0.01 {
            // It turns on its foot, so that it lies on its face along the way it was pushed.
            let off=atan2(press.z,press.y)-angle-3.1415927*a.normal.w;
            let by=(off-3.1415927*round(off/3.1415927))*laid;
            let arm=flat-foot;
            flat=vec2f(cos(by)*arm.x-sin(by)*arm.y,sin(by)*arm.x+cos(by)*arm.y);
            // Crushed leaves spread, and those of a whole tuft cover the soil like a mat.
            let along=normalize(press.yz);
            let beside=vec2f(-along.y,along.x);
            flat+=foot+beside*(dot(flat,beside)*FLOOR_SPREADS*(1.-stands));
        }
        // Snow bends the tuft in its own direction. A stronger
        // push from a passing tyre still leaves the track facing its way.
        let way=select(press.yz,turn,stands<upright);
        flat+=way*(up*0.85*laid);
        // Without a way to go it is spread to all sides.
        flat+=(flat-foot)*(0.35*laid*(1.-length(way)));
        // That face looks up, and back to where the push came from.
        n=normalize(mix(n,vec3f(-0.25*way.x,1.,-0.25*way.y),0.8*laid));
        // Gusts run across it with the wind, and each piece trembles in them.
        var local_wind=air.xy;
        for (var i=0u; i<4u; i++) {
            let blast=blasts[i];
            if blast.z<=0. { break; }
            let from_hit=own.at.xz-blast.xy;
            let run=length(from_hit);
            let reach=max(blast.w,1.);
            if run<reach {
                let dir=select(vec2f(1.,0.),from_hit/run,run>0.1);
                let core=smoothstep(0.,2.,run);
                let fade=1.-smoothstep(0.5*reach,reach,run);
                let radial=blast.z*core*fade/max(run,2.);
                local_wind+=dir*radial;
            }
        }
        let wind=length(local_wind);
        let bends=f32(a.dice.x)*(1./255.)*left;
        if wind>0.05 && bends>0. {
            let way=local_wind/wind;
            let gust=f32(u32(own.more.x)>>8u)*(1./65535.);
            let blows=wind*(0.35+1.5*gust);
            let pushed=blows*blows/(blows*blows+45.);
            // Flowers and pinnae on one stem share its phase, even
            // when their colours differ.
            let phase=fract(dot(root,vec2f(7.13,13.7)));
            let own_beat=6.2832*(phase+f32((own.bits>>8u)&255u)*0.37);
            let shakes=0.10*pushed*sin(time*(7.+5.*phase)+own_beat)+0.05*min(blows,3.)*0.3*sin(time*2.3+own_beat);
            let blast_flat=saturate((wind-f32(18))/f32(30));
            let out=bends*tall*stands*min(0.75*pushed+shakes+0.25*blast_flat,1.);
            flat+=way*out;
            flat+=vec2f(-way.y,way.x)*bends*tall*stands*0.06*pushed*sin(time*5.1+1.7*own_beat);
            up=max(up-0.5*out*out/tall,0.01*tall);
            up*=mix(1.,0.25,blast_flat*bends);
            n=normalize(mix(n,vec3f(-0.25*way.x,1.,-0.25*way.y),0.5*blast_flat*bends));
            lying=mix(lying,way,blast_flat*bends*stands);
        }
        up*=stands;
        // The tips of a tuft beside a body may arch under it.
        if !free {
            let over=floor_press_at(own.at.xz+flat,maps,pressure,true);
            if over.x<FREE {
                var ceiling_ground=ground;
                let over_lies=floor_lies_on(own.at.xz+flat,maps,ground_map);
                if over_lies.w<0. { ceiling_ground=over_lies.x; }
                let low=floor_stands(over,tall);
                let cap=max(ceiling_ground+low-ground,-0.5);
                if up>cap {
                    // Lay those tips along its underside.
                    let more=saturate(1.-max(low,0.)/max(up,1e-4));
                    flat+=over.yz*(max(up-cap,0.)*0.7);
                    lying=mix(lying,over.yz,more);
                    n=normalize(mix(n,vec3f(-0.25*over.y,1.,-0.25*over.z),0.8*more));
                    up=cap;
                }
            }
        }
    } else {
        up*=mix(1.,upright,step(0.03,tall));
        // Far away the ground and a cloth on it would flicker through each other.
        let over=0.002+min(0.011,0.00015*distance(own.at.xyz,eye));
        up+=over;
        if cover>0. {
            // The lowest shoots at the edge of a clump go under
            // first. Vary that edge in the coordinates of the mat.
            let hollow=fract(dot(raw.xz,vec2f(4.17,2.41))+turn.x);
            let settles=0.041+0.047*hollow-0.031*saturate(raw.y*10.);
            up-=cover*(over+settles);
        }
    }
    return FloorPlace(vec3f(own.at.x+flat.x,ground+up,own.at.z+flat.y),n,lying);
}
fn floor_place(a:FloorIn, own:Picked)->FloorPlace {
    return floor_place_at(a,own,floor_maps,floor_ground,floor_pressed,
                          floor_view.wind,floor_view.blasts,frame.settings.z,frame.eye.xyz);
}
fn floor_own(i:u32)->Picked { return floor_shown[floor_sorted[floor_firsts[8u+FLOOR_BINS+floor_bin.x]+i]]; }
fn floor_corner(a:FloorIn, own:Picked)->FloorOut {
    let at=floor_place(a,own);
    var o:FloorOut;
    o.p=at.p;
    o.normal=at.n;
    o.laid=at.laid;
    o.clip=frame.view_proj*vec4f(at.p,1.);
    o.uv=a.uv;
    o.open=f32(a.dice.y)*(1./255.);
    o.bits=own.bits;
    o.page=(a.dice.w&127u)|(a.dice.z<<8u);
    return o;
}
@vertex fn floor_vs(a:FloorIn, @builtin(instance_index) i:u32)->FloorOut { return floor_corner(a,floor_own(i)); }
@vertex fn floor_gbuf_vs(a:FloorIn, @builtin(instance_index) i:u32)->FloorOut {
    let own=floor_own(i);
    var o=floor_corner(a,own);
    let prev=floor_view.previous;
    if frame.prev_info.x<0.5 || prev.eye.w==0. { return o; }
    let id=floor_slots[own.bin/FLOOR_BINS];
    if id==0u { return o; }
    let old=floor_poses[id-1u];
    if old.bin!=own.bin || floor_piece(old.more.z,f32(a.place.w)/32767.)<=0. { return o; }
    let place=floor_place_at(a,old,prev.maps,floor_old_ground,floor_old_pressed,
                             prev.wind,prev.blasts,frame.prev_info.y,prev.eye.xyz);
    o.previous=vec4f(place.p+frame.previous_origin.xyz,1.);
    return o;
}

struct FloorShade {
    @builtin(position) clip:vec4f,
    @location(0) uv:vec2f,
    @location(1) @interpolate(flat) page:u32,
}
@vertex fn floor_shadow_vs(a:FloorIn, @builtin(instance_index) i:u32)->FloorShade {
    return FloorShade(shadow_clip(floor_place(a,floor_own(i)).p),a.uv,a.dice.w&127u);
}
@fragment fn floor_shadow_fs(s:FloorShade) {
    if textureSample(floor_pages,floor_sampler,s.uv,i32(s.page)).a<0.5 { discard; }
}
@fragment fn floor_solid_shadow_fs() {}
/// How much of a pixel it covers. An edge is as sharp as the pixels, wherever the eye is.
fn floor_covers(s:FloorOut)->f32 {
    let a=textureSample(floor_pages,floor_sampler,s.uv,i32(s.page&255u)).a;
    return saturate((a-0.5)/max(fwidth(a),0.05)+0.5);
}
/// Only the depth. What is hidden behind other blades is never lit after that.
@fragment fn floor_cover_fs(s:FloorOut)->@builtin(sample_mask) u32 {
    let few=(1u<<u32(round(floor_covers(s)*4.)))-1u;
    let turn=(s.page>>10u)&3u;
    let mask=((few<<turn)|(few>>(4u-turn)))&15u;
    if mask==0u { discard; }
    return mask;
}
fn floor_material(s:FloorOut)->Material {
    let kind=floor_kinds[s.bits&FLOOR_KIND];
    let page=i32(s.page&255u);
    let eye=frame.eye.xyz-s.p;
    let far=length(eye);
    let dx=dpdx(s.p); let dy=dpdy(s.p);
    let du=dpdx(s.uv); let dv=dpdy(s.uv);
    var n=normalize(s.normal);
    let outer=n;
    var colour=vec3f(1.);
    if page!=127 {
        // Schüler 2006, for either side of a sheet.
        let across=cross(dy,n); let along=cross(n,dx);
        let right=across*du.x+along*dv.x;
        let down=across*du.y+along*dv.y;
        let side=select(-1.,1.,dot(cross(dx,dy),n)>0.);
        let scale=side*inverseSqrt(max(max(dot(right,right),dot(down,down)),1e-20));
        let leaf=textureSampleGrad(floor_pages,floor_sampler,s.uv,page,du,dv);
        let solid=max(leaf.a,1./255.);
        let slope=clamp((255.*textureSampleGrad(floor_slopes,floor_sampler,s.uv,page,du,dv).xy-128.)/(127.*solid),vec2f(-1.),vec2f(1.));
        let relief=mix(1.,0.35,smoothstep(8.,40.,far));
        n=normalize(n+relief*scale*(slope.x*right-slope.y*down));
        colour=leaf.rgb/solid;
    }
    let tint=f32((s.bits>>8u)&255u)*(1./255.);
    let sky=f32((s.bits>>16u)&255u)*(1./255.);
    let weather=f32(s.bits>>24u)-127.;
    let damp=max(0.,-weather*(1./127.));
    let piece=f32(s.page>>8u)*(1./255.);
    if page==127 {
        colour*=mix(0.78,1.25,piece)*mix(0.85,1.25,s.open);
    }
    if kind.size.z>2.5 {
        // Match the rock of the bed with scanned surface detail and clear dark-to-pale spread.
        let lum=dot(colour,vec3f(0.2126,0.7152,0.0722));
        let grain=clamp(lum*(1./0.095),0.50,1.85);
        let chroma=colour/max(lum,1e-4);
        let spread=smoothstep(0.04,0.96,tint);
        let dark_mid=mix(vec3f(0.20,0.23,0.28),vec3f(0.95,0.93,0.89),smoothstep(0.,0.38,spread));
        let rock_tint=select(
            dark_mid,
            mix(vec3f(0.95,0.93,0.89),vec3f(2.65,2.50,2.24),smoothstep(0.58,1.,spread)),
            spread>0.58
        );
        colour=clamp(MINERAL_STONE*rock_tint*grain*mix(vec3f(1.),chroma,0.22),vec3f(0.015),vec3f(0.68));
        colour*=mix(vec3f(1.),kind.lush.rgb,damp);
    } else {
        colour*=mix(kind.dyes[0].rgb,kind.dyes[1].rgb,saturate(tint+0.35*(piece-0.5)));
        colour*=mix(vec3f(1.),kind.lush.rgb,damp);
    }
    // Chaff, dark seed, pale flowers and reed plumes on opaque stems.
    if page==127 && (s.page>>8u)>=252u {
        let head=array<vec3f,4>(vec3f(.36,.28,.095),vec3f(.085,.035,.009),
                            vec3f(.70,.69,.53),vec3f(.32,.18,.065));
        colour=head[(s.page>>8u)-252u]*mix(.77,1.16,tint);
    }
    var cap=0.;
    if weather>0. {
        let load=weather*(1./128.);
        if kind.size.z<0. {
            let straw=vec3f(0.42,0.30,0.145)*mix(0.6,1.3,tint)*mix(0.65,1.,s.open);
            colour=mix(colour,straw,saturate(1.75*load));
        } else {
            cap=saturate(1.57*load+1.5*(n.y-1.)+0.55*(0.5-tint));
            colour=mix(colour,vec3f(0.76,0.82,0.89),cap);
        }
    }
    // As on a mown lawn: blades that lie away from the eye show it their shiny faces, and those
    // that lie towards it their tips and the shade between them.
    let lying=length(s.laid);
    let away=-dot(s.laid,eye.xz)/max(length(eye.xz),1e-3);
    colour*=1.+select(0.45,1.,away>0.)*away;
    var m=material(colour,mix(kind.look.x,0.42,lying),0.,n);
    if page==127 { m.roughness=mix(m.roughness,0.92,smoothstep(0.02,0.09,far*floor_view.base.w)); }
    m.owner=OCCLUDERS;
    m.kind=SURFACE_TREE;
    m.outer=outer;
    // Between the blades it is dark, but nothing stands around those that lie.
    let open=mix(s.open,1.,lying);
    m.open=mix(mix(0.45,1.,sky)*mix(0.35,1.,open),1.,cap);
    m.wet=rain_on(n.y);
    // Solid litter is weathered wood. A film of rain fills its pores.
    if kind.size.z==2. { m.porous=(1.-m.wet)*(1.-cap); }
    let through=kind.look.y;
    if through>0. {
        m.kind=SURFACE_CROWN;
        m.albedo*=mix(0.55,1.,open);
        let near=1.-smoothstep(12.,40.,far);
        let face=cross(dy,dx);
        let shows=dot(face,eye)*dot(face,frame.sun.xyz);
        let size=length(face)*far*length(face)+1e-20;
        let behind=near*(1.-smoothstep(-0.25,0.1,shows/size));
        m.sun=1.-0.7*behind;
        let past=saturate(dot(-n,frame.sun.xyz))*(1.-behind)+behind;
        let tint=leaf_light();
        m.through=m.albedo*tint.rgb*through;
        m.through_sun=past*tint.w*open;
    }
    return m;
}
@fragment fn floor_fs(s:FloorOut)->@location(0) vec4f {
    return shade_solid(floor_material(s),s.p,1.);
}
/// Depth-only prepass for 1-sample G-buffer undergrowth cutouts.
@fragment fn floor_cover_gbuf_fs(s:FloorOut) {
    if floor_covers(s)<0.5 { discard; }
}
@fragment fn floor_gbuf_fs(s:FloorOut)->GbufferOut {
    return gbuffer_out(floor_material(s),s.p,s.previous.xyz,s.clip.xy,s.previous.w>0.9999,1.);
}

@vertex fn floor_reflected_vs(a:FloorIn,@builtin(instance_index) i:u32)->FloorOut {
    var s=floor_corner(a,floor_own(i));
    let clip=(grass_uv(s.p)-0.5)*vec2f(2.,-2.);
    s.clip=vec4f(clip,0.5+(s.p.y-frame.eye.y)/64.,1.);
    return s;
}
@fragment fn floor_reflected_fs(s:FloorOut)->@location(0) vec4f {
    let m=floor_material(s);
    let page=i32(s.page&255u);
    if page!=127 && textureSampleLevel(floor_pages,floor_sampler,s.uv,page,0.).a<0.5 {discard;}
    return vec4f(m.albedo*m.open,s.p.y-frame.eye.y);
}
