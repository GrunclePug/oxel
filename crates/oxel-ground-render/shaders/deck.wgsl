// The clouds over the land, see `deck.rs`: a box of air that repeats itself. Each cell
// has what it takes out of a ray, 1/m, the optical depth of the clouds between it and
// the sun and between it and the sky, and whether a cloud is near.

/// Metres to the east and north for some along x and z, see `Site::compass`.
fn deck_compass(level:vec2f)->vec2f {
    let n=frame.deck[1].yz;
    return vec2f(level.y*n.x-level.x*n.y,level.x*n.x+level.y*n.y);
}
/// The place in the box above or below a point `level` metres along x and z from the
/// eye, and `high` metres over the land, if all of the land showed the same part of it.
fn deck_place(level:vec2f, high:f32)->vec3f {
    let at=deck_compass(level);
    // Its levels get higher and higher.
    let levels=frame.deck[2].z;
    let k=log(1.+max(high,0.)/frame.deck[2].x)*frame.deck[2].y;
    return vec3f(frame.deck[0].xy+at*frame.deck[0].z,clamp(k,0.5,levels-0.5)/levels);
}
/// Which parts of the box show at a place: how far they are moved, as shares of its width, and
/// how much of each there is. All that lies on the way to the sun has the same ones. See
/// `deck/quilt.rs`.
struct Quilt {
    moved:array<vec2f,3>,
    shares:vec3f,
    // How much of the clouds in the box there are, and how much of as many others between them.
    much:vec2f,
}
const DECK_OTHERS=vec2f(4700.,7900.);
fn quilt_moved(first:vec2i, corner:vec2i, s:vec2f)->vec2f {
    let hexagon=first+corner;
    let by=1664525u;
    var v=vec2u(hexagon&vec2i(65535))*by+1013904223u;
    for(var i=0;i<2;i++) {
        v.x+=v.y*by;
        v.y+=v.x*by;
        v^=v>>vec2u(16u);
    }
    var shift=vec2f(v>>vec2u(16u))*(12800./65536.);
    if frame.deck[15].z<0. {
        // See region in quilt.rs. Use the fraction before adding the
        // integer address, so the shift keeps its precision far from home.
        let d=s-vec2f(corner);
        let offset=vec2f(d.x+0.5*d.y,0.8660254*d.y)/frame.deck[14].w;
        let random=vec2f(v&vec2u(65535u))/65536.;
        let scale=0.42-0.88*random.x*random.x;
        let turn=(random.y-0.5)*0.60;
        let lean=frame.deck[14].xy;
        shift+=(scale*offset+turn*vec2f(-offset.y,offset.x))/(1.+0.70*dot(lean,lean));
    }
    return shift*frame.deck[0].z;
}
/// Its edge is where eddies of 100 and 50 m tear it to: so many times as far from its middle.
fn trail_torn(place:vec3f, high:f32)->f32 {
    let q=vec3f(place.xy/frame.deck[0].z,high)*(1./3200.);
    let wide=textureSampleLevel(noise_volume,pack_sampler,q+vec3f(0.61,0.27,0.),0.).w;
    let fine=textureSampleLevel(noise_volume,pack_sampler,2.*q+vec3f(0.13,0.79,0.),0.).w;
    return clamp(1.+0.3*wide+0.2*fine,0.4,1.9);
}
/// Wind-relative positions in 800 m cubes. Each 8 by 8 tile has four
/// weather intervals along each axis. Its last row and
/// column belong to the next tile too. See deck/store.rs.
fn field_at(p:vec2f)->f32 {
    let tile=floor(p/8.);
    let start=vec2i(0,1024)+(vec2i(tile)&vec2i(63))*5;
    let uv=(vec2f(start)+(p-8.*tile)*0.5+0.5)/vec2f(4096.,2048.);
    return textureSampleLevel(cloud_fields,pack_sampler,uv,0.).r;
}

fn brick_at(key:vec3i)->i32 {
    if key.z<0 || key.z>=16 {return 0;}
    let table=(key.xy&vec2i(511))+vec2i(key.z%8,key.z/8)*512;
    return i32(textureLoad(cloud_fields,table,0).r);
}

/// Signed water deficit in kg/m³. Across a boundary each corner comes
/// from its own cube. Missing neighbours hold undisturbed air.
fn brick_dry(p:vec3f, distance:f32)->f32 {
    // Once the 50 m cells fit inside a pixel the stored mean suffices.
    let row=vec3f(frame.view_proj[0].y,frame.view_proj[1].y,frame.view_proj[2].y);
    let pixels=25.*length(row)*frame.viewport.y;
    let coarse=distance>pixels;
    if coarse {
        let page=abs(brick_at(vec3i(floor(p))));
        if page==0 {return 0.;}
        return textureLoad(cloud_fields,vec2i(319+page,1024),0).r;
    }
    let at=p*16.-0.5;
    let low=vec3i(floor(at));
    let part=fract(at);
    let key=low>>vec3u(4u);
    let first=brick_at(key);
    if first==0 && all((low&vec3i(15))!=vec3i(15)) {return 0.;}
    var dry=0.;
    for(var i=0;i<8;i++) {
        let offset=vec3i(i&1,(i>>1)&1,i>>2);
        let cell=low+offset;
        let cube=cell>>vec3u(4u);
        var page=first;
        if any(key!=cube) {page=brick_at(cube);}
        if page==0 {continue;}
        let weight=select(1.-part,part,offset!=vec3i(0));
        if page<0 {
            dry+=weight.x*weight.y*weight.z*textureLoad(cloud_fields,vec2i(319-page,1024),0).r;
            continue;
        }
        let slot=page-1;
        let base=vec2i(640+256*(slot%13),1024+16*(slot/13));
        let local=cell&vec3i(15);
        dry+=weight.x*weight.y*weight.z*textureLoad(cloud_fields,base+vec2i(local.x+16*local.z,local.y),0).r;
    }
    return dry;
}

/// For a point `level` metres along x and z from the eye, and `high` metres over the land.
fn quilt_at(level:vec2f, high:f32)->Quilt {
    var out:Quilt;
    let sizes=frame.deck[14];
    let at=deck_compass(level)+sizes.xy*(sizes.z-high);
    let map=frame.deck[15];
    var much=0.;
    if map.z<0. {
        // The sun can lean a patch beyond the ring at the horizon.
        // Fade it there instead of showing the opposite side.
        let edge=max(abs(at.x),abs(at.y));
        much=field_at(map.xy-at*map.z)*(1.-smoothstep(192000.,198400.,edge));
    } else {
        much=textureSampleLevel(cloud_fields,pack_sampler,map.xy+at*map.z,0.).r;
    }
    if much<=0. {return out;}
    out.much=vec2f(min(much,1.),max(much-1.,0.));
    let up=at.y*0.577350269;
    let place=frame.deck[13].xy+vec2f(at.x-up,2.*up)*sizes.w;
    let low=floor(place);
    let s=place-low;
    let first=vec2i(frame.deck[13].zw)+vec2i(low);
    // The nearest three, and how near each is.
    let upper=s.x+s.y>=1.;
    let near=select(vec3f(1.-s.x-s.y,s),vec3f(s.x+s.y-1.,1.-s),upper);
    let other=max(near.yzx,near.zxy);
    out.shares=smoothstep(vec3f(-1.),vec3f(0.75),(near-other)/abs(map.w));
    if out.shares.x>0. { out.moved[0]=quilt_moved(first,select(vec2i(0),vec2i(1),upper),s); }
    if out.shares.y>0. { out.moved[1]=quilt_moved(first,select(vec2i(1,0),vec2i(0,1),upper),s); }
    if out.shares.z>0. { out.moved[2]=quilt_moved(first,select(vec2i(0,1),vec2i(1,0),upper),s); }
    return out;
}
/// How much thinner clouds are of which only a share is there. The small ones are gone first.
fn quilt_thins(share:f32)->f32 { return smoothstep(0.,0.15,share)*mix(0.35,1.,share); }
fn quilt_one(all:vec4f, place:vec3f, share:f32)->vec4f {
    let one=textureSampleLevel(cloud_air,pack_sampler,place,0.);
    return vec4f(max(all.r,one.r*quilt_thins(share)),all.gb+one.gb*share,max(all.a,one.a));
}
/// The cell at a place of `deck_place`.
fn deck_at(quilt:Quilt, place:vec3f)->vec4f {
    var all=vec4f(0.);
    for(var i=0;i<3;i++) {
        let share=quilt.shares[i];
        if share<=0. { continue; }
        let there=place+vec3f(quilt.moved[i],0.);
        all=quilt_one(all,there,share*quilt.much.x);
        if quilt.much.y>0. {
            all=quilt_one(all,there+vec3f(DECK_OTHERS*frame.deck[0].z,0.),share*quilt.much.y);
        }
    }
    if frame.deck[15].w<0. && all.r>0. {
        let xy=frame.deck[15].xy+(place.xy-frame.deck[0].xy)*(1./800./frame.deck[0].z);
        let high=frame.deck[2].x*(exp(place.z*frame.deck[2].z/frame.deck[2].y)-1.);
        let dry=brick_dry(vec3f(xy,high/800.),length(vec3f((place.xy-frame.deck[0].xy)/frame.deck[0].z,high-frame.deck[0].w)));
        if dry!=0. {
            let water=pow(all.r/11.2,1.5);
            // The same eddies that fray a live puff keep acting between
            // samples after the cells have taken its heat and water.
            let mixed=dry*exp2(2.5*(1.-trail_torn(place,high)));
            all.r=11.2*pow(max(water-mixed,0.),2./3.);
        }
    }
    return all;
}
/// The same in a copy with wider cells: the share of them that is cloud, and that times its
/// depths below the sun and the sky.
fn deck_wide_at(quilt:Quilt, place:vec3f, copy:f32)->vec3f {
    var all=vec3f(0.);
    for(var i=0;i<3;i++) {
        let share=quilt.shares[i];
        if share<=0. { continue; }
        let there=place+vec3f(quilt.moved[i],0.);
        let one=textureSampleLevel(cloud_air,pack_sampler,there,copy).rgb*(share*quilt.much.x);
        all=vec3f(all.r+one.r-all.r*one.r,all.gb+one.gb);
        if quilt.much.y>0. {
            let next=there+vec3f(DECK_OTHERS*frame.deck[0].z,0.);
            let one=textureSampleLevel(cloud_air,pack_sampler,next,copy).rgb*(share*quilt.much.y);
            all=vec3f(all.r+one.r-all.r*one.r,all.gb+one.gb);
        }
    }
    return all;
}
/// Clouds end so far from the eye, m, and their shadows with them. High above a planet
/// with clouds of its own they hand over to those.
fn deck_far()->f32 { return frame.deck[9].y; }
/// Share of the sunlight on its way to a point that clouds hold back, as
/// `Deck::lit` has it for the eye.
fn cloud_shade(p:vec3f)->f32 {
    if frame.deck[2].w<=0. { return 0.; }
    let high=frame.deck[0].w+p.y-frame.eye.y;
    let drawn=cloud_volume(distance(p,frame.eye.xyz));
    if high>=frame.deck[3].y || drawn<=0. { return 0.; }
    let level=p.xz-frame.eye.xz;
    let depth=deck_at(quilt_at(level,high),deck_place(level,high)).g;
    return drawn*(1.-exp(-frame.deck[3].w*depth));
}

const DECK_EARTH=6.371e6;
// What a player may turn, see `CloudLook` in `deck.rs`.
fn deck_dense()->f32 { return frame.deck[8].x; }
fn deck_full()->f32 { return frame.deck[8].y; }
fn deck_ragged()->f32 { return frame.deck[8].z; }
fn deck_crisp()->f32 { return frame.deck[8].w; }
fn deck_trims()->f32 { return frame.deck[9].x; }
fn deck_forward()->f32 { return frame.deck[10].x; }
fn deck_back()->f32 { return frame.deck[10].y; }
fn deck_leaks()->f32 { return frame.deck[10].z; }
fn deck_sky()->f32 { return frame.deck[10].w; }
fn deck_deepens()->f32 { return frame.deck[11].x; }
fn deck_creases()->f32 { return frame.deck[11].y; }
/// How much of the sky above is behind higher clouds than these.
fn deck_higher()->f32 { return frame.deck[11].z; }
fn deck_finer()->f32 { return frame.deck[11].w; }

/// Height over the land of a place on a ray that begins `here` m above it. The planet
/// falls away.
fn deck_height(here:f32, ray:vec3f, t:f32)->f32 {
    return here+ray.y*t+(1.-ray.y*ray.y)*t*t/(2.*DECK_EARTH);
}
/// Where a ray passes a height, the nearer place first. Never is far away.
fn deck_pass(here:f32, ray:vec3f, high:f32)->vec2f {
    let a=max((1.-ray.y*ray.y)/(2.*DECK_EARTH),1e-12);
    let c=here-high;
    let inside=ray.y*ray.y-4.*a*c;
    if inside<0. { return vec2f(1e9); }
    let q=-0.5*(ray.y+select(-1.,1.,ray.y>=0.)*max(sqrt(inside),1e-9));
    let ends=vec2f(q/a,c/q);
    return vec2f(min(ends.x,ends.y),max(ends.x,ends.y));
}
/// The part of a ray that may have clouds.
fn deck_span(here:f32, ray:vec3f)->vec2f {
    let low=frame.deck[3].x;
    let high=frame.deck[3].y;
    let floor_at=deck_pass(here,ray,low);
    let top_at=deck_pass(here,ray,high);
    if here<low { return vec2f(floor_at.y,top_at.y); }
    let dips=select(1e9,floor_at.x,floor_at.x>0.);
    if here<=high { return vec2f(0.,min(top_at.y,dips)); }
    if top_at.x<=0. || top_at.x>=1e9 { return vec2f(1e9); }
    return vec2f(top_at.x,min(top_at.y,dips));
}

/// Share of light that turns by an angle of cosine `c` (Henyey and Greenstein 1941).
fn deck_turn(c:f32, g:f32)->f32 {
    return 0.0795775*(1.-g*g)/pow(max(1.+g*g-2.*g*c,1e-4),1.5);
}
/// Shares of sunlight that drops send to an eye which sees them at an angle of cosine `c` to
/// the sun, after one turn and after more. Those spread it wider (Wrenninge and others 2013).
fn deck_turns(c:f32)->vec3f {
    let g=deck_forward()*vec3f(1.,0.55,0.55*0.55);
    let on=vec3f(deck_turn(c,g.x),deck_turn(c,g.y),deck_turn(c,g.z));
    let back=vec3f(deck_turn(c,-0.35*g.x),deck_turn(c,-0.35*g.y),deck_turn(c,-0.35*g.z));
    return vec3f(1.,0.88,0.88*0.88)*mix(on,back,deck_back());
}
/// What of that is left behind so much cloud. Light that turned more often gets deeper, and
/// in the end it only leaks through (two streams, as in Stephens 1978).
fn deck_sunlit(turns:vec3f, depth:f32)->f32 {
    return dot(turns,exp(-depth*vec3f(1.,0.4,0.16)))+deck_leaks()/(1.+deck_deepens()*depth);
}

/// Share of light that haze lets through on the way to a cloud. It thins out over 1500 m.
fn deck_clear(from_high:f32, ray:vec3f, far:f32)->vec3f {
    let here=max(from_high,0.);
    let there=max(deck_height(from_high,ray,far),0.);
    let lo=min(here,there);
    let drop=(max(here,there)-lo)/1500.;
    let mean=exp(-lo/1500.)*select((1.-exp(-drop))/drop,1.-0.5*drop,drop<1e-3);
    return exp(-frame.extinction.rgb*(far*mean));
}

const DECK_MIRROR_STEPS=48;
/// So little light from behind a cloud counts as none.
const DECK_MIRROR_LEFT=0.02;
/// What a cell takes out of a ray in a mirror, 1/m: as much as is left of it at the edges,
/// on the whole.
fn deck_soft(thick:f32)->f32 {
    return deck_dense()*saturate(deck_crisp()*thick*deck_full()-0.5*deck_trims());
}
/// Blue between the clouds, as `sky_at` has it, and not the mean of a sky with clouds. Near the
/// horizon there is no telling them apart.
fn sky_between(ray:vec3f)->vec3f {
    let blue=(1.-deck_higher())*smoothstep(0.,0.06,ray.y);
    var light=vec3f(0.);
    if blue<1. { light=(1.-blue)*style_sky(ray); }
    if blue>0. {
        let as_ever=sky_clear;
        sky_clear=1.;
        light+=blue*style_sky(ray);
        sky_clear=as_ever;
    }
    return light;
}
/// Radiance of the sky with its clouds, as water or something shiny at `p` shows it along
/// `ray`. A short walk through the same cells, without their small shapes.
fn sky_mirrored(p:vec3f, ray:vec3f)->vec3f {
    if frame.deck[2].w<=0. || ray.y<=0.005 { return style_sky(ray); }
    let clear=sky_between(ray);
    let off=p-frame.eye.xyz;
    let here=frame.deck[0].w+off.y;
    let span=deck_span(here,ray);
    // Along a flat ray the first clouds hide the rest.
    let end=min(min(span.y,span.x+1.5e4),4e4);
    if span.x>=end { return clear; }
    // Between clouds, and near them. Each cell knows of a cloud that is two cells away.
    let wide=max(260.,(end-span.x)/40.);
    let turns=deck_turns(dot(ray,frame.solar.xyz));
    var light=vec3f(0.);
    var through=1.;
    var far=0.;
    var t=span.x;
    // The last step, m, and what the place before it took and sent.
    var step=0.;
    var was=0.;
    var shone=vec3f(0.);
    for(var i=0;i<DECK_MIRROR_STEPS && t<end && through>DECK_MIRROR_LEFT;i++) {
        let level=off.xz+ray.xz*t;
        let high=deck_height(here,ray,t);
        let place=deck_place(level,high);
        let quilt=quilt_at(level,high);
        var cell=deck_at(quilt,place);
        var takes=deck_soft(cell.r);
        if was<=0. && takes>0. {
            // Back to where it begins, and all steps in it count from there. Those of the
            // way there would show as stacked slices.
            var clear_at=t-step;
            for(var k=0;k<6 && step>0.;k++) {
                let middle=0.5*(clear_at+t);
                let at=deck_at(quilt,deck_place(off.xz+ray.xz*middle,deck_height(here,ray,middle)));
                let some=deck_soft(at.r);
                if some>0. { t=middle; takes=some; cell=at; } else { clear_at=middle; }
            }
            step=0.;
        }
        let shines=frame.deck[4].rgb*deck_sunlit(turns,cell.g)
            +frame.deck[5].rgb*(0.318309886*deck_sky()/(1.+0.3*cell.b))
            +frame.deck[6].rgb*0.08;
        let weight=through*(1.-exp(-0.5*(was+takes)*step));
        light+=weight*0.5*(shone+shines);
        far+=weight*(t-0.5*step);
        through-=weight;
        was=takes;
        shone=shines;
        step=wide;
        if cell.a>0.01 {
            step=max(70.,0.012*t);
        } else if step>100. && deck_wide_at(quilt,place,2.).r>1e-4 {
            // A compressed region can cross 1.46 cells per 100 m.
            step=min(step,select(150.,100.,frame.deck[15].z<0.));
        }
        // Short ones where little light gets through.
        if takes>0. { step=clamp(0.7/takes,10.,step); }
        t+=step;
    }
    through=max(through-DECK_MIRROR_LEFT,0.)/(1.-DECK_MIRROR_LEFT);
    if through>=1. { return clear; }
    let haze=deck_clear(here,ray,far/(1.-through));
    return style_clouds(ray,clear,vec4f(light*haze+clear*((1.-haze)*(1.-through)),through));
}
const DECK_SMEAR_STEPS=10;
/// The walk begins with steps as if it had come this far already, m.
const DECK_SMEAR_FROM=50.;
/// The last of the copies, `COPIES` in `deck.rs`.
const DECK_COPY=4.;
/// How wide the lumps of a cloud are, m. Light gets through between them.
const DECK_LUMPS=40.;
/// What a wide cell takes out of a ray, 1/m, of which a share is cloud.
fn deck_lumpy(share:f32)->f32 { return deck_dense()*share/(1.+DECK_LUMPS*deck_dense()*(1.-share)); }
/// The same for a mirror that spreads each ray by `wide` radians to all sides: a walk through
/// copies of the clouds with wider and wider cells. Nothing in it is left to chance, so it
/// has no grain and stands still in the world.
fn sky_smeared(p:vec3f, ray:vec3f, wide:f32)->vec3f {
    if frame.deck[2].w<=0. || ray.y<=0.005 { return style_sky(ray); }
    let clear=sky_between(ray);
    let off=p-frame.eye.xyz;
    let here=frame.deck[0].w+off.y;
    let span=deck_span(here,ray);
    let end=min(min(span.y,span.x+1.5e4),4e4);
    if span.x>=end { return clear; }
    let turns=deck_turns(dot(ray,frame.solar.xyz));
    let cell=1./(frame.deck[0].z*f32(textureDimensions(cloud_air).x));
    // Each step is longer than the last one, as the cells are.
    let grows=pow((end+DECK_SMEAR_FROM)/(span.x+DECK_SMEAR_FROM),1./f32(DECK_SMEAR_STEPS));
    var light=vec3f(0.);
    var through=1.;
    var far=0.;
    var t=span.x;
    for(var i=0;i<DECK_SMEAR_STEPS && through>DECK_MIRROR_LEFT;i++) {
        let step=(t+DECK_SMEAR_FROM)*(grows-1.);
        let middle=t+0.5*step;
        t+=step;
        // Cells that are as wide as what the ray spreads to, and that no step leaps over.
        let copy=clamp(log2(max(max(1.3*wide*middle,0.3*step)/cell,1.)),1.,DECK_COPY);
        let level=off.xz+ray.xz*middle;
        let high=deck_height(here,ray,middle);
        var place=deck_place(level,high);
        // The volume repeats upwards, too, but the sky does not.
        let rim=0.5*exp2(copy)/frame.deck[2].z;
        place.z=clamp(place.z,rim,1.-rim);
        let some=deck_wide_at(quilt_at(level,high),place,copy);
        if some.r<1e-4 { continue; }
        let takes=deck_lumpy(some.r);
        let depths=some.gb/some.r;
        let weight=through*(1.-exp(-takes*step));
        light+=weight*(frame.deck[4].rgb*deck_sunlit(turns,depths.x)
            +frame.deck[5].rgb*(0.318309886*deck_sky()/(1.+0.3*depths.y))
            +frame.deck[6].rgb*0.08);
        far+=weight*middle;
        through-=weight;
    }
    if through>=1. { return clear; }
    let haze=deck_clear(here,ray,far/(1.-through));
    return style_clouds(ray,clear,vec4f(light*haze+clear*((1.-haze)*(1.-through)),through));
}
/// Slopes of three ripples, towards the eye and across, in the measure of all of them: for a
/// flat look, which meets hardly any that turn away, and for one from above.
const DECK_RIPPLES=array<vec4f,3>(vec4f(0.45,-0.9,1.3,0.),vec4f(1.05,0.9,-0.65,1.1),vec4f(1.75,0.,-0.65,-1.1));
/// The sky as water shows it along `ray`, when the slopes of ripples finer than a pixel vary
/// by `hidden` along each axis, and `gusts` times as much here. Each of them mirrors another
/// part of the sky. Together they smear it, over flat water mostly upwards. As long as the
/// longest of them still show, those break up the picture by themselves. Glass and puddles
/// have none.
fn sky_on_water(p:vec3f, ray:vec3f, hidden:f32, gusts:f32)->vec3f {
    // A slope turns what it mirrors by twice as much.
    let wide=2.*sqrt(hidden*gusts);
    let smears=smoothstep(1e-3,3e-3,hidden);
    let glass=1.-smoothstep(0.,1e-4,hidden);
    var light=vec3f(0.);
    if glass>0. { light=glass*sky_mirrored(p,ray); }
    if glass>=1. { return light; }
    if smears<1. { light+=(1.-smears-glass)*sky_smeared(p,ray,0.55*wide); }
    if smears<=0. { return light; }
    let flat=length(ray.xz);
    let along=select(vec2f(1.,0.),ray.xz/max(flat,1e-4),flat>1e-4);
    let high=asin(clamp(ray.y,0.,1.));
    let steep=smoothstep(0.1,0.5,ray.y);
    for(var i=0;i<3;i++) {
        let one=wide*mix(DECK_RIPPLES[i].xy,DECK_RIPPLES[i].zw,steep);
        let up=clamp(high+one.x,0.02,1.5);
        let way=along+one.y*ray.y/max(cos(up),0.3)*vec2f(-along.y,along.x);
        light+=smears/3.*sky_smeared(p,normalize(vec3f(way.x*cos(up),sin(up),way.y*cos(up))),0.6*wide);
    }
    return light;
}
/// Place in the weather map for a unit direction in the planet's axes.
fn shroud_place(q:vec3f)->vec2f {
    return vec2f(atan2(q.y,q.x)/6.2831853+0.5,clamp(asin(clamp(q.z,-1.,1.))/3.14159265+0.5,0.001,0.999));
}
/// How far a column is above saturation in the local wind chart.
/// Use the same water that feeds the resolved heaps. At the edge of
/// the resident tiles the planetary forecast takes over gradually.
fn shroud_local(level:vec2f, front:f32)->f32 {
    let map=frame.deck[15];
    let mean=frame.deck[1].x;
    if map.z>=0. || frame.deck[2].w<=0. || mean<=0. { return front; }
    let at=deck_compass(level);
    let share=1.-smoothstep(6e4,1.85e5,length(at));
    if share<=0. { return front; }
    // Undo Clouds::at_large. Another layer only adds cover in
    // gaps in the first. At two full layers the chart can no longer
    // distinguish a wet front from one wetter still.
    let copies=field_at(map.xy-at*map.z);
    let cover=mean*(copies-mean*max(copies-1.,0.));
    let full=smoothstep(1.6,2.,copies);
    let local=3.2*(cover-0.48);
    return mix(front,mix(local,max(local,front),full),share);
}
/// Height within a bank. Wet columns grow tall. Eddies still lift
/// the top in a closed layer where the cover can grow no further.
fn shroud_rise(over:vec3f, fine:vec3f)->vec3f {
    return 0.65*smoothstep(vec3f(-0.58),vec3f(2.1),over)
        +0.35*smoothstep(vec3f(-1.5),vec3f(1.5),fine);
}
/// Project both views onto the same column in the wind chart. Far
/// from the air box the weather texture follows the planet again.
fn bank_range(ray:vec3f)->f32 {
    return deck_pass(frame.deck[0].w,ray,0.5*(frame.deck[3].x+frame.deck[3].y)).x;
}
fn bank_up(ray:vec3f, t:f32)->vec3f {
    return normalize(vec3f(ray.x*t,frame.globe.x+frame.globe.y+ray.y*t,ray.z*t));
}
/// The resolved cloud and its distant image share one opacity. If the
/// front pass blocks w*a*cut, the other reflects (1-w)*a of the original
/// beam, out of the 1-w*a*cut left to it. A second alpha fade opens a hole.
fn bank_remainder(cover:f32, weight:f32, cut:f32)->f32 {
    return cover*(1.-weight)/max(1.-cover*weight*cut,1e-6);
}
/// Light passes through the cloud twice on its way back from the land.
fn bank_cut(reflection:f32)->f32 { return reflection*(2.-reflection); }
fn bank_share(ray:vec3f)->f32 {
    // A downward ray sees the whole bank long before the eye needs
    // a texture on the horizon. Near the towers keep tracing the air.
    let above=smoothstep(4.5e3,1.45e4,frame.globe.y);
    return frame.deck[12].z*above*smoothstep(0.06,0.19,-ray.y);
}
/// Cover, reflected share and height left to draw on the planet.
fn shroud_on(p:vec3f, up:vec3f)->vec3f {
    let there=cloud_planet();
    if there<=0. { return vec3f(0.); }
    let ray=normalize(p-frame.eye.xyz);
    var weight=0.;
    var point=p;
    var axis=up;
    if frame.deck[2].w>0. {
        let t=bank_range(ray);
        if t>0. && t<min(1.85e5,distance(p,frame.eye.xyz)) {
            weight=cloud_volume(t);
            if weight>=1. { return vec3f(0.); }
            let along=1.-smoothstep(8e4,1.85e5,t);
            point=mix(p,frame.eye.xyz+t*ray,along);
            axis=normalize(mix(up,bank_up(ray,t),along));
        }
    }
    let bank=bank_column(point,axis);
    let cover=bank_remainder(bank.x,weight,bank_cut(bank.y)*bank_share(ray));
    return vec3f(there*cover,bank.yz);
}
/// Cover, reflection and cloud top in metres, before choosing a resolution.
fn bank_column(p:vec3f, up:vec3f)->vec3f {
    let far=distance(p,frame.eye.xyz);
    let q=rotate_frame(up,vec4f(-frame.planet.xyz,frame.planet.w));
    let at=shroud_place(q);
    let some=mix(textureSampleLevel(cloud_shroud,pack_sampler,at,0,0.),
        textureSampleLevel(cloud_shroud,pack_sampler,at,1,0.),frame.deck[12].w);
    // Project a pixel onto the layer. At the limb the same pixel sees
    // many more clouds. Unresolved cells contribute their mean cover.
    let down=max(abs(dot(normalize(frame.eye.xyz-p),up)),0.08);
    let pixel=0.89*frame.focus.w*frame.viewport.w*far/sqrt(down);
    let flow=mix(textureSampleLevel(cloud_shroud,pack_sampler,at,2,0.).ba,
        textureSampleLevel(cloud_shroud,pack_sampler,at,3,0.).ba,frame.deck[12].w)*80.-40.;
    let east=vec3f(-q.y,q.x,0.)/max(length(q.xy),1e-4);
    let wind=east*flow.x+cross(q,east)*flow.y;
    let along=wind/max(length(wind),12.);
    let broad=6.*some.r-3.;
    // Between the weather map and individual towers, open cells rise
    // at the rim and closed cells in the middle. Zoom may resolve
    // more detail, but it must not change the front itself.
    let groups=1.-smoothstep(2.5e5,1.2e6,far);
    var front=broad;
    if groups>0. { front=mix(broad,shroud_local(p.xz-frame.eye.xz,0.48*broad),groups); }
    // The rising part of a field makes separate heaps. In the stable
    // air of a sheet the same fluctuations mostly change its thickness.
    let broken=mix(0.28,1.,some.a)*(1.-0.65*smoothstep(0.3,1.6,front));
    let sun=rotate_frame(frame.sun.xyz,vec4f(-frame.planet.xyz,frame.planet.w));
    let elevation=dot(q,sun);
    let across=sun-q*elevation;
    // Two points on the ray to the sun, in metres. Compare heights
    // at the scale of a tower and the width of a street. Above the
    // bank the ray quickly clears it, so a steep sun costs less.
    let reach=vec2f(750.,3200.);
    let top=some.b*16000.;
    let relief=clamp(0.55*top,950.,3400.)*mix(0.65,1.,broken);
    let lit=groups>0. && elevation>0.;
    let wide=lit && elevation*reach.y<relief+60.;
    var here=vec2f(0.);
    var gradient=vec3f(0.);
    var next=vec2f(0.);
    var slope=0.;
    let first=3.4e4;
    let amount=mix(mix(0.10,0.38,broken),0.55,groups);
    let fall=mix(mix(0.56,0.85,broken),0.79,groups);
    var size=first;
    var weight=amount;
    var bend=vec3f(0.);
    var fine=0.;
    for(var i=0;i<7;i++) {
        let shows=smoothstep(1.1*pixel,2.8*pixel,size);
        if shows<=0. { break; }
        let place=q*(frame.globe.x/(32.*size))+vec3f(0.37,0.11,0.73)*f32(i)+bend;
        // A short average along the actual flow stretches the wet
        // pockets without unwinding them at a change of wind direction.
        var cell:vec4f;
        var turn=1.;
        if i<2 {
            let d=along*(0.38/32.);
            cell=0.5*(textureSampleLevel(noise_volume,pack_sampler,place+d,0.)
                +textureSampleLevel(noise_volume,pack_sampler,place-d,0.));
            // Contours of the banks leave hollows between rising rims.
            // Averaging along the wind narrows the spread of the noise.
            bend=cell.xyz*(0.065/32.);
            // Continue the waves by their tangent across the street
            // before folding them at the rim of an open cell.
            let along_ray=dot(across,cell.xyz)/size;
            let wave=vec3f(cell.w,cell.w+along_ray*reach);
            let crest=sqrt(wave*wave+0.025);
            let rim=mix(0.83,0.66,length(along))-crest;
            let open=groups*broken;
            turn=mix(1.,-1.6*cell.w/crest.x,open);
            let wet=mix(wave,1.6*rim,vec3f(open));
            cell.w=wet.x;
            next+=weight*shows*wet.yz;
        } else {
            cell=textureSampleLevel(noise_volume,pack_sampler,place,0.);
        }
        fine+=weight*shows*cell.w;
        // Compare each neighbour with this column at the same
        // resolution. The smallest heaps only tilt their own faces.
        if i<=4 { here.x=fine; }
        if i<=3 { here.y=fine; }
        // Smaller ripples roughen the surface. They do not tilt
        // the whole wall towards or away from a grazing beam.
        gradient+=cell.xyz*(turn*weight*shows*smoothstep(300.,1800.,size)/size);
        // The table gives the slope of each bulge as well as its
        // height. The face turned away from the sun sees less light.
        slope+=shows*dot(across,cell.xyz)*min(0.16,180./size)*turn;
        size*=0.43;
        weight*=fall;
    }
    let over=front+fine;
    let blur=mix(0.24+0.30*groups,0.60,smoothstep(1e3,3e4,pixel));
    if over<=-blur { return vec3f(0.); }
    let water=pow(200.,some.g);
    let depth=mix(water,min(water,12.)+2.,groups)*exp(0.65*fine+(0.85+0.38*groups)*clamp(over,-1.5,1.));
    let rise=shroud_rise(vec3f(over,front+here),vec3f(fine,here));
    let high=max(0.,top+groups*relief*(rise.x-0.65));
    var light=clamp(1.-slope*(0.23+0.27*broken),0.42,1.2);
    if lit {
        // Only cloudy pixels need the neighbouring tops. These
        // shorter waves share the bend of the banks above.
        size=first*0.43*0.43;
        weight=amount*fall*fall;
        for(var k=2;k<5;k++) {
            let shows=smoothstep(1.1*pixel,2.8*pixel,size);
            if shows<=0. { break; }
            let place=q*(frame.globe.x/(32.*size))+vec3f(0.37,0.11,0.73)*f32(k)+bend;
            let step=across/(32.*size);
            next.x+=weight*shows*textureSampleLevel(noise_volume,pack_sampler,place+step*reach.x,0.).w;
            if wide && k<4 {
                next.y+=weight*shows*textureSampleLevel(noise_volume,pack_sampler,place+step*reach.y,0.).w;
            }
            size*=0.43;
            weight*=fall;
        }
        let level=p.xz-frame.eye.xz;
        let way=frame.sun.xz-up.xz*elevation;
        var banks=vec2f(shroud_local(level+way*reach.x,0.48*broad),front);
        if wide { banks.y=shroud_local(level+way*reach.y,0.48*broad); }
        let wet=mix(vec2f(broad),banks,vec2f(groups))+next;
        let ahead=shroud_rise(vec3f(0.,wet),vec3f(0.,next)).yz;
        // Only the part of a neighbour above the ray intercepts
        // sunlight. Thin edges transmit more of it and soften the foot.
        let above=relief*(ahead-rise.yz)-reach*elevation;
        let shade=smoothstep(vec2f(-60.),vec2f(240.),above)
            *smoothstep(vec2f(-0.45),vec2f(0.72),wet);
        let shadow=max(shade.x,select(0.,shade.y,wide));
        // The broad shoulders and the smaller billows lean into the
        // sun together. Leave diffuse light on the far side.
        let tilt=gradient-q*dot(q,gradient);
        let normal=normalize(q-0.44*relief*tilt);
        // Measure the change from a level deck. Dividing by the
        // grazing angle would clip the folds to black and white.
        let gain=1.8*(dot(normal,sun)-elevation)-0.32*slope;
        let face=1.+0.58*gain*inverseSqrt(1.+gain*gain);
        let foot=mix(0.46,1.,smoothstep(-0.38,1.42,over));
        let beam=1.-0.62*shadow;
        light=mix(light,face*foot*beam,groups*smoothstep(0.,0.04,elevation));
    }
    // Two streams, as in Stephens 1978.
    let thin=mix(1.,smoothstep(-blur,0.45,over),groups);
    let thick=depth*thin;
    return vec3f(smoothstep(-blur,blur,over),min(light*thick/(thick+13.3),0.98),high);
}
