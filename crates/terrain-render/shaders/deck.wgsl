// The clouds over the land, see `deck.rs`: one even layer at the height of their base,
// read from maps around the eye. No depth, no sides. `sky_fs` draws them, and all light
// of the sun comes through them.

/// Cover and thickness where a set of maps has them.
fn deck_at(pair:i32, at:vec2f)->vec2f {
    var sum=vec2f(0.);
    var rest=1.;
    for (var m=0;m<3;m++) {
        let map=frame.deck[pair*3+m];
        if map.z<=0. { continue; }
        let uv=map.xy+at*map.z;
        let out=max(abs(uv.x-0.5),abs(uv.y-0.5));
        let share=rest*(1.-smoothstep(0.38,0.49,out));
        if share>0. {
            sum+=share*textureSampleLevel(cloud_maps,optical_sampler,uv,pair*3+m,0.).rg;
            rest-=share;
        }
    }
    return sum+rest*vec2f(frame.deck[6].w,0.5);
}
/// The same of both sets, metres along x and z from above the eye.
fn deck_seen(level:vec2f)->vec2f {
    // East and north, see `Site::compass`.
    let n=frame.deck[6].yz;
    let at=vec2f(level.y*n.x-level.x*n.y,level.x*n.x+level.y*n.y);
    var seen=vec2f(0.);
    var rest=1.;
    for (var pair=0;pair<2;pair++) {
        let share=max(frame.deck[pair*3].w,max(frame.deck[pair*3+1].w,frame.deck[pair*3+2].w));
        if share>0. {
            seen+=share*deck_at(pair,at);
            rest-=share;
        }
    }
    return seen+max(rest,0.)*vec2f(frame.deck[6].w,0.5);
}
/// Share of the sunlight on its way to a place that clouds hold back, as
/// `Clouds::hides` has it for wheels and plants.
fn cloud_shade(p:vec3f)->f32 {
    let over=frame.deck[7];
    if over.x<=0. { return 0.; }
    let high=max(over.z-(p.y-frame.eye.y),0.);
    // A low sun shines in below their edge from far away.
    let level=p.xz-frame.eye.xz+frame.sun.xz*(high/max(frame.sun.y,0.1));
    return over.x*deck_seen(level).x;
}
