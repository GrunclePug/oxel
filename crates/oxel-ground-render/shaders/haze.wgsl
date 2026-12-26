// Mist, dust and powder snow as a medium. Puffs from the simulation fill a
// grid of cells that fans out from the eye, the sun lights every cell, and
// light collects along each column of cells once per frame.
struct Puff {
    place:vec4f,  // centre in the mesh frame, standard deviation in metres
    colour:vec4f, // share of light a speck sends on, and 0 dust 1 mist 2 snow
    body:vec4f,   // extinction at the centre in 1/m, albedo of the ground
    drift:vec4f,  // way since launch in metres
}
struct Haze {
    cells:vec4f,  // cells across, down and deep
    tiles:vec4u,  // blocks across, down and deep, and puffs in all
}
const HAZE_NEAR=0.8;
// 1/ln(140/0.8): the grid ends 140 m from the eye.
const HAZE_DEEP=0.19361887;
/// Depth along the view axis to the place in the grid, 0 to 1.
fn haze_slice(w:f32)->f32 {
    return min(log(max(w,1e-6)/HAZE_NEAR)*HAZE_DEEP,1.);
}
/// Light the haze adds on the way to depth `w`, and the share it lets pass.
fn haze_until(uv:vec2f, w:f32)->vec4f {
    let s=haze_slice(w);
    if frame.fine.w<2. || s<=0. { return vec4f(0.,0.,0.,1.); }
    // A cell holds what has gathered up to its far side.
    let cells=f32(textureDimensions(haze_light).z);
    let first=clamp(s*cells,0.,1.);
    let sum=textureSampleLevel(haze_light,haze_sampler,vec3f(uv,s-0.5/cells),0.);
    return mix(vec4f(0.,0.,0.,1.),sum,first);
}
@group(1) @binding(0) var<uniform> haze:Haze;
@group(1) @binding(1) var<storage,read> puffs:array<Puff>;
@group(1) @binding(2) var<storage,read> haze_tiles:array<vec4u>; // place, first and count of its puffs
@group(1) @binding(3) var<storage,read> haze_lists:array<u32>;
@group(1) @binding(4) var haze_fill:texture_storage_3d<rgba16float,write>;
@group(1) @binding(5) var haze_filled:texture_3d<f32>;
@group(1) @binding(6) var haze_sum:texture_storage_3d<rgba16float,write>;
@group(1) @binding(7) var<storage,read> haze_marks:array<u32>;   // blocks in use
@group(1) @binding(8) var haze_cast:texture_storage_2d_array<rgba16float,write>;

/// Share of a Gaussian of unit deviation below `x`.
fn haze_below(x:f32)->f32 {
    return 0.5+0.5*tanh(0.85*x*(1.+0.12*abs(x)));
}
const CAST_WORDS=128u;
var<workgroup> cast_bits:array<atomic<u32>,CAST_WORDS>;
/// Matter along the sun's rays, for `haze_towards_sun`.
@compute @workgroup_size(8,8)
fn haze_shade_cs(@builtin(global_invocation_id) at:vec3u, @builtin(workgroup_id) block:vec3u,
                 @builtin(local_invocation_index) me:u32) {
    let layer=i32(at.z);
    let size=vec2f(textureDimensions(haze_cast));
    let m=frame.light[layer];
    let reach=haze_reach(layer,vec3f(1.)).x;
    let texel=2.*reach/size.x;
    // The puffs that reach any of these 64 texels, in the order of the list,
    // so that the same ones always add up to the same sum. The few past the
    // end of the bits count for all.
    let sorted=min(haze.tiles.w,32u*CAST_WORDS);
    let middle=((vec2f(block.xy)*8.+4.)/size*2.-1.)*vec2f(1.,-1.);
    for(var i=me;i<sorted;i+=64u) {
        let q=puffs[i].place;
        let off=abs((m*vec4f(q.xyz,1.)).xy-middle)*reach;
        if max(off.x,off.y)<3.2*length(vec2f(q.w,0.5*texel))+4.*texel {
            atomicOr(&cast_bits[i>>5u],1u<<(i&31u));
        }
    }
    workgroupBarrier();
    let c=((vec2f(at.xy)+0.5)/size*2.-1.)*vec2f(1.,-1.);
    var sum=vec3f(0.);
    for(var word=0u;word*32u<sorted;word++) {
        var bits=atomicLoad(&cast_bits[word]);
        for(var n=0;n<32 && bits!=0u;n++) {
            sum+=haze_cast_by(word*32u+firstTrailingBit(bits),m,c,reach,texel);
            bits&=bits-1u;
        }
    }
    for(var i=sorted;i<haze.tiles.w;i++) { sum+=haze_cast_by(i,m,c,reach,texel); }
    textureStore(haze_cast,at.xy,at.z,vec4f(sum,0.));
}
/// Matter of a puff over a texel, times powers of its distance to the sun. One
/// that is narrower than a texel is spread over it.
fn haze_cast_by(i:u32, m:mat4x4f, c:vec2f, reach:f32, texel:f32)->vec3f {
    let p=puffs[i];
    let wide=p.place.w*p.place.w+0.25*texel*texel;
    let d=((m*vec4f(p.place.xyz,1.)).xy-c)*reach;
    let d2=dot(d,d)/wide;
    if d2>10. { return vec3f(0.); }
    let depth=p.body.x*p.place.w*2.5066*(p.place.w*p.place.w/wide)*exp(-0.5*d2)*(1.-smoothstep(7.,10.,d2));
    let z=dot(p.place.xyz-frame.focus.xyz,frame.sun.xyz)/reach;
    let s=p.place.w/reach;
    return depth*vec3f(1.,z,z*z+s*s);
}

/// Billows in the air the haze rides on, about as wide as its puffs: how much
/// thicker than usual it is, one on average, and how many metres of the mean
/// thickness they add on the way to the sun. Places `gap` metres apart are
/// asked about them, and what is too small to be met twice stays out, as it
/// would show another pattern from every camera.
fn haze_billows(q:vec3f, width:f32, gap:f32)->vec2f {
    let level=clamp(log2(width/CELL),0.,6.);
    let low=log2(gap/CELL);
    let top=i32(floor(level))+1;
    var sum=vec2f(0.);
    var all=0.;
    var shown=0.;
    for(var k=top;k>top-5;k--) {
        let x=level-f32(k);
        let a=min(1.,1.+x)*min(1.,4.-x)*exp2(-0.5*x);
        all+=a*a;
        let b=a*clamp(f32(k)-low,0.,1.);
        shown+=b*b;
        if b>0. {
            let n=noise_at(q,k,vec3f(9.,2.,5.));
            let ahead=n.w+0.5*dot(n.xyz,frame.sun.xyz);
            sum+=b*vec2f(n.w,0.5*CELL*exp2(f32(k))*ahead);
        }
    }
    sum*=inverseSqrt(all);
    return vec2f(exp(sum.x-0.5*shown/all),sum.y);
}
@compute @workgroup_size(8,8,4)
fn haze_fill_cs(@builtin(workgroup_id) group:vec3u, @builtin(local_invocation_id) cell:vec3u) {
    let tile=haze_tiles[group.x];
    let block=(vec3u(tile.x)>>vec3u(0u,10u,20u))&vec3u(1023u);
    let at=block*vec3u(8u,8u,4u)+cell;
    let uv=(vec2f(at.xy)+0.5)/haze.cells.xy;
    // The part of the ray through the middle of the column that is in here.
    let to=unproject(uv,frame.phase.w)-frame.eye.xyz;
    let slant=length(to);
    let way=to/slant;
    let ends=slant*HAZE_NEAR*exp(vec2f(vec2u(at.z,at.z+1u))/haze.cells.z/HAZE_DEEP);
    let deep=ends.y-ends.x;
    let flat=deep*deep/12.;
    let focal=length(vec3f(frame.view_proj[0].y,frame.view_proj[1].y,frame.view_proj[2].y));
    let across=2./(focal*haze.cells.y*slant);
    var kinds=vec3f(0.);
    var specks=vec3f(0.);
    var ground=vec3f(0.);
    var drift=vec3f(0.);
    var width=0.;
    // First and second moment of the distance to the matter.
    var far=vec2f(0.);
    for(var i=0u;i<tile.z;i++) {
        let puff=puffs[haze_lists[tile.y+i]];
        let s=puff.place.w;
        let c=puff.place.xyz-frame.eye.xyz;
        let mid=dot(c,way);
        // One that is narrower than a cell is spread over it.
        let cell_m=across*max(mid,ends.x);
        let wide=s*s+0.25*cell_m*cell_m;
        let d2=max(dot(c,c)-mid*mid,0.)/wide;
        if d2>10. { continue; }
        // All the matter of the puff between both ends, not a sample of it.
        // It is the same from everywhere, wherever the cells lie.
        let within=haze_below((ends.y-mid)/s)-haze_below((ends.x-mid)/s);
        let e=puff.body.x*2.5066*s*(s*s/wide)*within/deep*exp(-0.5*d2)*(1.-smoothstep(7.,10.,d2));
        let kind=u32(puff.colour.w);
        kinds[kind]+=e;
        if kind!=1u { specks+=puff.colour.rgb*e; }
        ground+=puff.body.yzw*e;
        drift+=puff.drift.xyz*e;
        width+=log2(s)*e;
        let there=clamp((0.5*(ends.x+ends.y)*s*s+mid*flat)/(s*s+flat),ends.x,ends.y);
        far+=e*vec2f(there,there*there+s*s*flat/(s*s+flat));
    }
    let mean=kinds.x+kinds.y+kinds.z;
    if mean<=0. { textureStore(haze_fill,at,vec4f(0.)); return; }
    let one=1./mean;
    far*=one;
    let spread=sqrt(max(far.y-far.x*far.x,0.));
    let p=frame.eye.xyz+way*far.x;
    // Haze rises from the ground. Where the truck hides the ground, as in its
    // cargo bed, little of it gets in.
    let down=Incident(vec3f(0.,-0.6666667,0.),
        mat3x3f(vec3f(0.25,0.,0.),vec3f(0.,0.5,0.),vec3f(0.,0.,0.25)));
    let hidden=shadow_fraction(p,vec3f(0.,-1.,0.),down,0u,false);
    let fade=(1.-smoothstep(0.85,1.,haze_slice(far.x/slant)))*(1.-smoothstep(0.6,0.95,hidden));
    if mean*fade<1e-6 { textureStore(haze_fill,at,vec4f(0.)); return; }
    kinds*=one;
    specks*=one/max(1.-kinds.y,1e-4);
    // Three places that stand for all the matter in here (Gauss). The pattern
    // stays with the air, so puffs that meet share it.
    let gap=max(across*far.x,0.25*deep);
    var open=0.;
    var lumps=vec2f(0.);
    for(var i=-1;i<=1;i++) {
        let q=p+way*(1.342*spread*f32(i));
        let n=select(5.,8.,i==0)/18.*haze_billows(q-drift*one,1.6*exp2(width*one),gap);
        lumps+=n;
        // A shadow's edge can cut through the middle of a deep cell.
        open+=n.x*sunlit_at(q,frame.sun.xyz);
    }
    open/=lumps.x;
    let thick=mean*fade*lumps.x;
    let mu=dot(way,frame.sun.xyz);
    var cloud=haze_towards_sun(p);
    cloud.x=max(cloud.x+mean*fade*lumps.y,0.);
    // How much shorter the way out of the cloud is than the way of the sun.
    // Where two clouds lie behind each other, the part that is here counts.
    var through=0.;
    for(var i=0u;i<tile.z;i++) {
        let puff=puffs[haze_lists[tile.y+i]];
        let away=puff.place.xyz-p;
        through+=puff.body.x*puff.place.w*exp(-0.5*dot(away,away)/(puff.place.w*puff.place.w));
    }
    let short=max(exp2(width*one)/cloud.z,2.5066*fade*through/max(cloud.y,1e-6));
    let turns=haze_turns(kinds,mu,vec3f(cloud.xy,short));
    let once=turns.x;
    let more=turns.y;
    let again=turns.z;
    let sun=frame.insolation.rgb*(frame.sun.w*open);
    // Even light from the sky and the ground. In matter that absorbs nothing
    // it stays the same however thick the cloud is.
    let flux=frame.ambient.rgb+frame.insolation.rgb*(frame.sun.y*mix(0.4*frame.ambient.w,1.,open));
    let even=(frame.ambient.rgb+flux*ground*one)*0.1591549;
    let local_sc=local_lights_scatter(p,way,kinds,again);
    let white=sun*(once+more/(1.-again))+even+local_sc;
    var light=vec3f(0.);
    if kinds.y<1. {
        let left=specks/(1.-again*specks);
        let dull=sun*(specks*once+left*specks*more)+even*left*(1.-again)+local_sc*left*(1.-again);
        light+=style_grain(clamp(dull/max(white,vec3f(1e-9)),vec3f(0.),vec3f(1.)),white*3.14159265)*(1.-kinds.y);
    }
    if kinds.y>0. { light+=style_spray(vec3f(1.),white)*kinds.y; }
    textureStore(haze_fill,at,vec4f(style_air(p,light),thick));
}
@compute @workgroup_size(8,8,1)
fn haze_sum_cs(@builtin(global_invocation_id) column:vec3u) {
    let size=vec3u(haze.cells.xyz);
    if any(column.xy>=size.xy) { return; }
    let uv=(vec2f(column.xy)+0.5)/haze.cells.xy;
    // The point of this column one metre deep.
    let slant=length(unproject(uv,frame.phase.w)-frame.eye.xyz);
    var light=vec3f(0.);
    var clear=1.;
    var last=HAZE_NEAR;
    for(var k=0u;k<size.z;k++) {
        let next=HAZE_NEAR*exp((f32(k)+1.)/haze.cells.z/HAZE_DEEP);
        let block=vec3u(column.xy/8u,k/4u);
        let id=block.x+haze.tiles.x*(block.y+haze.tiles.y*block.z);
        if ((haze_marks[id>>5u]>>(id&31u))&1u)==1u {
            let c=textureLoad(haze_filled,vec3u(column.xy,k),0);
            let pass_on=exp(-c.a*(next-last)*slant);
            light+=clear*(1.-pass_on)*c.rgb;
            clear*=pass_on;
        }
        textureStore(haze_sum,vec3u(column.xy,k),vec4f(light,clear));
        last=next;
    }
}
@fragment fn haze_fs(@builtin(position) at:vec4f)->@location(0) vec4f {
    let uv=at.xy*frame.viewport.zw;
    return haze_until(uv,frame.phase.w/max(behind_depth(uv),1e-9));
}
