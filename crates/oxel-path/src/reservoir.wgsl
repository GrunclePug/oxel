// Solari's hashed world cache and resampling of light samples, see NOTICE.
// The previous table is immutable. A cell is claimed once per draw so
// neither a second writer nor a failed probe can tear a colour.
struct Slot { stamp:atomic<u32>, key:u32, rg:u32, ba:u32 }
@group(0) @binding(14) var<storage,read> past:array<vec4u>;
@group(0) @binding(15) var<storage,read_write> present:array<Slot>;

const CELLS=131072u;
fn cached(p:vec3f,n:vec3f,fresh:vec3f)->vec3f {
    let lod=u32(clamp(floor(log2(1.+distance(p,view.eye)*0.1)),0.,5.));
    let grid=vec3u(vec3i(floor(p*(16./f32(1u<<lod)))));
    let face=pack4x8snorm(vec4f(round(n*4.)*0.25,0.));
    let key=(grid.x*73856093u)^(grid.y*19349663u)^(grid.z*83492791u)^(face*2654435761u)^lod;
    let slot=(key^(key>>16u))&(CELLS-1u);
    let h=past[slot];
    var value=fresh;
    var age=1.;
    if prev.valid!=0u && view.sources.rebased==0u && h.x==prev.frame && h.y==key {
        let ba=unpack2x16float(h.w);
        age=min(ba.y+1.,4.);
        let last=vec3f(unpack2x16float(h.z),ba.x);
        value=mix(last,fresh,1./age);
    }
    let before=atomicLoad(&present[slot].stamp);
    let stamp=prev.frame+1u;
    if before!=stamp && atomicCompareExchangeWeak(&present[slot].stamp,before,stamp).exchanged {
        present[slot].key=key;
        present[slot].rg=pack2x16float(min(value.rg,vec2f(65000.)));
        present[slot].ba=pack2x16float(vec2f(min(value.b,65000.),age));
    }
    return value;
}

// One rotating writer per 4x4 tile. Keep the cosine hemisphere and
// solar disc in their own strata: neither can starve the other at dusk.
// In both parameter domains the proposal is uniform and the cosine is
// already in the mapping. Reuse parameters, never stale visibility.
const NONE=8u;
struct Pick { seed:u32, id:u32, count:u32, penumbra:bool }
struct Choices { pick:Pick, temporal:u32, spatial:u32 }
fn slot_for(pixel:vec2i,size:vec2u)->u32 {
    let tile=vec2u(pixel)/4u;
    return CELLS+tile.y*((size.x+3u)/4u)+tile.x;
}
fn writer_at(pixel:vec2i,size:vec2u,frame:u32)->vec2i {
    return min(probe(pixel,frame),vec2i(size)-1);
}
fn save_pick(pixel:vec2i,size:vec2u,choice:Pick) {
    if all(writer_at(pixel,size,prev.frame)==pixel) {
        let slot=slot_for(pixel,size);
        present[slot].key=choice.seed;
        present[slot].rg=choice.id;
        present[slot].ba=choice.count|(u32(choice.penumbra)<<8u);
    }
}
fn previous_pick(at:vec2i,size:vec2u,z:f32,n:vec3f,actor:u32)->Pick {
    if any(at<vec2i(0)) || any(at>=vec2i(size)) {return Pick();}
    let q=writer_at(at,size,prev.frame-1u);
    let was_size=select(size,(size+vec2u(1u))/2u,HALF);
    let wq=min(select(q,q/2,HALF),vec2i(was_size)-1);
    let old=was[u32(wq.y)*was_size.x+u32(wq.x)];
    if owner_of(old.z)!=actor || abs(unpack2x16float(old.z).x-z)>0.02*z
        || dot(n,old_surface(old).xyz)<0.93 { return Pick(); }
    let h=past[slot_for(at,size)];
    return Pick(h.y,h.z,h.w&255u,(h.w&256u)!=0u);
}

// Split the discrete light integral into disjoint strata. Revisit the
// visible winners from time and space once each. The fresh reservoir
// samples only the remaining lamps. Conditional on any previous choices,
// each lamp still contributes exactly once in expectation. No stale
// inverse probability can amplify a newly revealed spotlight.
fn local_direct(p:vec3f,n:vec3f,choices:Choices,key:u32,what:u32,winner:ptr<function,u32>)->vec3f {
    var light=vec3f(0.);
    var mass=0.;
    var weight=0.;
    var selected=Beam();
    var id=NONE;
    var wide=false;
    let count=min(view.sources.count,8u);
    for(var i=0u;i<8u && i<count;i++) {
        let b=lamp(p,n,i);
        let w=luminance(b.energy);
        if w>0. {
            if i==choices.temporal || i==choices.spatial {
                let value=shine(p,b,what);
                light+=value;
                if dice(key^(0x68cb35u+i))*luminance(light)<luminance(value) { *winner=i; }
            } else {
                mass+=w;
                if dice(key^(0xbcb411u+i))*mass<w {id=i; weight=w; selected=b;}
                let l=view.sources.lights[i];
                let delta=p-l.position.xyz;
                let near=16.*l.intensity.w;
                wide=wide || dot(delta,delta)<near*near;
            }
        }
    }
    if id==NONE {return light;}
    // A nearby extended emitter may span both sides of a blocker. Test
    // each remaining lobe in this case instead of amplifying one sample.
    if wide {
        for(var i=0u;i<8u && i<count;i++) {
            if i!=choices.temporal && i!=choices.spatial {
                let value=shine(p,lamp(p,n,i),what);
                light+=value;
                if dice(key^(0x21c517u+i))*luminance(light)<luminance(value) { *winner=i; }
            }
        }
    } else {
        let value=shine(p,selected,what)*(mass/weight);
        light+=value;
        if dice(key^0x1d249u)*luminance(light)<luminance(value) { *winner=id; }
    }
    return light;
}
fn choose(size:vec2u,at:vec2f,z:f32,n:vec3f,actor:u32,key:u32)->Choices {
    var pick=Pick(key,NONE,1u,false);
    var ids=vec2u(NONE);
    if prev.valid!=0u && z>0. && all(at>=vec2f(0.)) && all(at<vec2f(size)) {
        let here=vec2i(at);
        let side=array<vec2i,4>(vec2i(4,0),vec2i(-4,0),vec2i(0,4),vec2i(0,-4))[u32(dice(key^737u)*4.)];
        for(var i=0u;i<2u;i++) {
            let old=previous_pick(here+side*i32(i),size,z,n,actor);
            if old.count!=0u {
                ids[i]=old.id;
                pick.penumbra=pick.penumbra || old.penumbra;
                pick.count+=1u;
                if dice(key^(0x89713u+i))*f32(pick.count)<1. {pick.seed=old.seed;}
            }
        }
    }
    return Choices(pick,ids.x,ids.y);
}
fn sky_uv(seed:u32)->vec2f {
    return vec2f(dice(seed^0x9833au),dice(seed^0x738c24u));
}
// Rotate each selected sequence independently per receiver to avoid
// repeating one direction across an entire 4x4 tile.
fn rotated(seed:u32,key:u32)->vec2f {
    return fract(sky_uv(seed)+sky_uv(key^0x91d113u));
}
struct Direct { local:vec3f, vis:f32, tag:f32 }
fn primary(p:vec3f,n:vec3f,shade:f32,choices:Choices,key:u32,save:ptr<function,Pick>)->Direct {
    let what=mask(dice(key^0xa5243u));
    var winner=NONE;
    let local=local_direct(p,n,choices,key,what,&winner);
    (*save).id=winner;
    (*save).penumbra=false;
    if shade<=0. || dot(n,view.sun)<=0. || view.sun.y<=0. {return Direct(local,0.,0.5);}
    let uv=rotated(choices.pick.seed^0xa11eu,key);
    // Solid penumbra tiles keep 8 rays; crown penumbras stay at 2 rays because Sun shadow
    // filters them across 32 frames and two spatial passes.
    let count=select(2u,8u,choices.pick.penumbra);
    var seen=0u;
    var solid=false;
    var crown=false;
    for(var i=0u;i<8u && i<count;i++) {
        let r=fract(uv+vec2f(0.61803399,1./f32(count))*f32(i));
        let kind=solar_hit(p,r,mask(dice((key+i)^0x72db58u)));
        seen+=u32(kind==0u);
        solid=solid || kind==1u;
        crown=crown || kind==2u;
    }
    // A solid blocker keeps its own penumbra, also under a crown.
    (*save).penumbra=seen>0u && seen<count && (solid || !crown);
    // Solid blockers stay 1-pixel sharp even under a tree crown.
    let tag=select(select(0.,1.,crown),0.5,solid);
    return Direct(local,f32(seen)/f32(count),tag);
}
