// The clouds over the land, see `deck.rs`: a box of air that repeats itself. Each cell
// has what it takes out of a ray, 1/m, the optical depth of the clouds between it and
// the sun and between it and the sky, and whether a cloud is near.

/// The place in the box above or below a point `level` metres along x and z from the
/// eye, and `high` metres over the land.
fn deck_place(level:vec2f, high:f32)->vec3f {
    // East and north, see `Site::compass`.
    let n=frame.deck[1].yz;
    let at=vec2f(level.y*n.x-level.x*n.y,level.x*n.x+level.y*n.y);
    // Its levels get higher and higher.
    let levels=frame.deck[2].z;
    let k=log(1.+max(high,0.)/frame.deck[2].x)*frame.deck[2].y;
    return vec3f(frame.deck[0].xy+at*frame.deck[0].z,clamp(k,0.5,levels-0.5)/levels);
}
fn deck_at(place:vec3f)->vec4f { return textureSampleLevel(cloud_air,pack_sampler,place,0.); }
/// Share of the sunlight on its way to a point that clouds hold back, as
/// `Deck::lit` has it for the eye.
fn cloud_shade(p:vec3f)->f32 {
    if frame.deck[2].w<=0. { return 0.; }
    let high=frame.deck[0].w+p.y-frame.eye.y;
    // Clouds are drawn so far from the eye, see `billows_on`, and their shadows end with them.
    // From an orbit the same few covered the whole planet.
    let drawn=1.-smoothstep(0.6,1.,length(p-frame.eye.xyz)/frame.deck[9].y);
    if high>=frame.deck[3].y || drawn<=0. { return 0.; }
    let depth=deck_at(deck_place(p.xz-frame.eye.xz,high)).g;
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
    let rise=(there-here)/1500.;
    let mean=exp(-here/1500.)*select((1.-exp(-rise))/rise,1.-0.5*rise,abs(rise)<1e-3);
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
        let place=deck_place(off.xz+ray.xz*t,deck_height(here,ray,t));
        var cell=deck_at(place);
        var takes=deck_soft(cell.r);
        if was<=0. && takes>0. {
            // Back to where it begins, and all steps in it count from there. Those of the
            // way there would show as stacked slices.
            var clear_at=t-step;
            for(var k=0;k<6 && step>0.;k++) {
                let middle=0.5*(clear_at+t);
                let at=deck_at(deck_place(off.xz+ray.xz*middle,deck_height(here,ray,middle)));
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
        } else if step>150. && textureSampleLevel(cloud_air,pack_sampler,place,2.).r>1e-4 {
            // A cloud whose rim a wide step would leap over, here and there.
            step=150.;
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
        var place=deck_place(off.xz+ray.xz*middle,deck_height(here,ray,middle));
        // The volume repeats upwards, too, but the sky does not.
        let rim=0.5*exp2(copy)/frame.deck[2].z;
        place.z=clamp(place.z,rim,1.-rim);
        let some=textureSampleLevel(cloud_air,pack_sampler,place,copy).rgb;
        if some.r<1e-4 { continue; }
        let takes=deck_dense()*some.r/(1.+DECK_LUMPS*deck_dense()*(1.-some.r));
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
